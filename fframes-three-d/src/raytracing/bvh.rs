//! A flat bounding volume hierarchy. A branch points past its subtree, so
//! tracing a ray needs no traversal stack, even in a compute shader.

use glam::Vec3;

use crate::Aabb;
use crate::render::prepare::World;

const BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const MAX_DEPTH: u32 = 48;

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
            bvh.build_node(&mut primitives, 0);
        }
        bvh
    }

    fn build_node(&mut self, primitives: &mut [Primitive], depth: u32) {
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
            self.build_node(left, depth + 1);
            self.build_node(right, depth + 1);
            self.nodes[index].end = self.nodes.len() as u32;
        } else {
            let node = &mut self.nodes[index];
            node.first = self.order.len() as u32;
            self.order.extend(primitives.iter().map(|p| p.index));
            node.end = self.order.len() as u32;
        }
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
