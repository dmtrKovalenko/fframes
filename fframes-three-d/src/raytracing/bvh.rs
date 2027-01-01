//! A flat bounding volume hierarchy. A branch points past its subtree, so
//! tracing a ray needs no traversal stack, even in a compute shader.

use glam::Vec3;

use crate::Aabb;
use crate::render::prepare::World;

const BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const MAX_DEPTH: u32 = 48;
/// Both halves of a split build in parallel from this number of triangles on. Smaller halves
/// do not pay for a thread.
const PARALLEL_SIZE: usize = 8192;

#[derive(Default)]
pub(super) struct Bvh {
    pub nodes: Vec<Node>,
    /// Indices into the original triangle stream, in leaf order.
    pub order: Vec<u32>,
}

pub(super) struct Node {
    pub bounds: Aabb,
    /// First primitive in a leaf, or `u32::MAX` for a branch.
    pub first: u32,
    /// Exclusive end of a leaf, or the next node after a branch.
    pub end: u32,
}

#[derive(Clone, Copy)]
struct Primitive {
    bounds: Aabb,
    center: Vec3,
    index: u32,
}

#[derive(Clone, Copy, Default)]
struct Bin {
    bounds: Aabb,
    count: usize,
}

impl Bin {
    fn add(&mut self, bounds: Aabb, count: usize) {
        self.bounds = self.bounds.union(bounds);
        self.count += count;
    }

    fn cost(&self) -> f32 {
        if self.count == 0 {
            return 0.;
        }
        let s = self.bounds.size();
        (s.x * s.y + s.y * s.z + s.z * s.x) * self.count as f32
    }
}

impl Bvh {
    pub fn build(world: &World<'_>) -> Self {
        let mut primitives = Vec::with_capacity(world.tris.len());
        for (i, tri) in world.tris.iter().enumerate() {
            let points = tri.v.map(|v| world.streams.pos[v as usize]);
            if points.iter().all(|p| p.is_finite()) {
                let bounds = Aabb::from_points(points);
                primitives.push(Primitive {
                    bounds,
                    center: bounds.center(),
                    index: i as u32,
                });
            }
        }
        let mut bvh = Self::default();
        if !primitives.is_empty() {
            bvh.nodes.reserve(primitives.len().div_ceil(LEAF_SIZE) * 2);
            bvh.order.reserve(primitives.len());
            let threads = std::thread::available_parallelism().map_or(1, usize::from);
            bvh.build_node(&mut primitives, 0, threads);
        }
        bvh
    }

    /// Uses up to `threads` threads of its own. The rays of a rayon loop build the tree on
    /// first use, and a worker that waits in `rayon::join` can start another of these rays,
    /// which would then wait for the tree on the same thread forever.
    fn build_node(&mut self, primitives: &mut [Primitive], depth: u32, threads: usize) {
        let mut total = Bin::default();
        let mut centers = Aabb::EMPTY;
        for p in primitives.iter() {
            total.add(p.bounds, 1);
            centers.extend(p.center);
        }
        let index = self.nodes.len();
        // Expand a planar box by one representable value to include grazing rays.
        let bounds = Aabb {
            min: total.bounds.min.map(f32::next_down),
            max: total.bounds.max.map(f32::next_up),
        };
        self.nodes.push(Node {
            bounds,
            first: u32::MAX,
            end: 0,
        });
        if primitives.len() > LEAF_SIZE
            && depth < MAX_DEPTH
            && let Some(pivot) = split(primitives, centers, total.cost())
        {
            let (left, right) = primitives.split_at_mut(pivot);
            if threads > 1 && left.len().min(right.len()) >= PARALLEL_SIZE {
                let mut other = Self::default();
                std::thread::scope(|scope| {
                    scope.spawn(|| other.build_node(right, depth + 1, threads / 2));
                    self.build_node(left, depth + 1, threads.div_ceil(2));
                });
                self.append(other);
            } else {
                self.build_node(left, depth + 1, threads);
                self.build_node(right, depth + 1, threads);
            }
            self.nodes[index].end = self.nodes.len() as u32;
        } else {
            let node = &mut self.nodes[index];
            node.first = self.order.len() as u32;
            self.order.extend(primitives.iter().map(|p| p.index));
            node.end = self.order.len() as u32;
        }
    }

    /// Adds a subtree that was built on its own, as if it had been built here.
    fn append(&mut self, other: Self) {
        let (nodes, order) = (self.nodes.len() as u32, self.order.len() as u32);
        self.nodes.extend(other.nodes.into_iter().map(|mut node| {
            if node.first == u32::MAX {
                node.end += nodes;
            } else {
                node.first += order;
                node.end += order;
            }
            node
        }));
        self.order.extend(other.order);
    }
}

/// Use the surface area heuristic along the longest centroid axis. Prefix and
/// suffix bounds make the search independent of the number of candidate cuts.
fn split(primitives: &mut [Primitive], centers: Aabb, mut best: f32) -> Option<usize> {
    let axis = centers.size().max_position();
    let length = centers.size()[axis];
    if length <= 0.0 || !length.is_finite() {
        return None;
    }
    let scale = BINS as f32 / length;
    let bin =
        |p: &Primitive| (((p.center[axis] - centers.min[axis]) * scale) as usize).min(BINS - 1);
    let mut bins = [Bin::default(); BINS];
    for p in primitives.iter() {
        bins[bin(p)].add(p.bounds, 1);
    }
    let mut right_cost = [0.; BINS];
    let mut right = Bin::default();
    for i in (1..BINS).rev() {
        right.add(bins[i].bounds, bins[i].count);
        right_cost[i] = right.cost();
    }
    let mut left = Bin::default();
    let mut boundary = None;
    for i in 1..BINS {
        left.add(bins[i - 1].bounds, bins[i - 1].count);
        let cost = left.cost() + right_cost[i];
        if cost < best && left.count > 0 && left.count < primitives.len() {
            boundary = Some(i);
            best = cost;
        }
    }
    let boundary = boundary?;
    let mut pivot = 0;
    for i in 0..primitives.len() {
        if bin(&primitives[i]) < boundary {
            primitives.swap(pivot, i);
            pivot += 1;
        }
    }
    Some(pivot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every branch must point past its own subtree, or a ray skips triangles.
    fn check(bvh: &Bvh, index: usize, next_leaf: &mut u32) -> usize {
        let node = &bvh.nodes[index];
        if node.first != u32::MAX {
            assert_eq!(node.first, *next_leaf);
            *next_leaf = node.end;
            return index + 1;
        }
        let right = check(bvh, index + 1, next_leaf);
        let end = check(bvh, right, next_leaf);
        assert_eq!(node.end as usize, end);
        end
    }

    #[test]
    fn subtrees_built_in_parallel_form_one_tree() {
        let count = PARALLEL_SIZE as u32 * 9;
        let mut primitives: Vec<_> = (0..count)
            .map(|index| {
                let place = |step: u32| (index.wrapping_mul(step) % 1009) as f32;
                let center = Vec3::new(place(7919), place(104_729), place(31));
                Primitive {
                    bounds: Aabb::from_points([center, center + Vec3::ONE]),
                    center,
                    index,
                }
            })
            .collect();
        let mut serial = Bvh::default();
        serial.build_node(&mut primitives.clone(), 0, 1);
        let mut bvh = Bvh::default();
        bvh.build_node(&mut primitives, 0, 5);

        let mut leaves = 0;
        assert_eq!(check(&bvh, 0, &mut leaves), bvh.nodes.len());
        assert_eq!(leaves, count);
        assert_eq!(bvh.order, serial.order);
        for (a, b) in bvh.nodes.iter().zip(&serial.nodes) {
            assert_eq!((a.bounds, a.first, a.end), (b.bounds, b.first, b.end));
        }
    }
}
