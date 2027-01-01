@group(0) @binding(3) var<storage, read> nodes: array<Node>;

// Traverse the same stackless hierarchy as the CPU. Shear triangle vertices
// into the ray's coordinate frame before evaluating their shared edge functions.
fn edge(a: vec2f, b: vec2f) -> f32 {
    // A fused multiply-add can round the two orientations of a shared edge
    // to the same sign. Make both zero within the product rounding error.
    let x = a.x*b.y;
    let y = a.y*b.x;
    let difference = x-y;
    return select(difference, 0., abs(difference) <= 1.1920929e-7 * (abs(x)+abs(y)));
}

fn intersect(ray: Ray, shadow: bool) -> Hit {
    var hit = Hit(NONE, ray.t_max, vec3f(0), false);
    let parallel = abs(ray.dir) < vec3f(1e-30);
    let inv = 1.0 / select(ray.dir, vec3f(1), parallel);
    let d = abs(ray.dir);
    let z = select(select(0u,1u,d.y>d.x),2u,d.z>max(d.x,d.y));
    let x = (z+1u)%3u;
    let y = (z+2u)%3u;
    let shear = vec2f(ray.dir[x],ray.dir[y]) * inv[z];
    var i = 0u;
    while i < cfg.counts.x {
        let node = nodes[i];
        let a = (node.low-ray.origin)*inv;
        let b = (node.high-ray.origin)*inv;
        let lo = select(min(a,b), vec3f(-FAR), parallel);
        let hi = select(max(a,b), vec3f(FAR), parallel);
        let outside = any(select(vec3<bool>(false), parallel, ray.origin < node.low)) ||
                      any(select(vec3<bool>(false), parallel, ray.origin > node.high));
        let missed = outside || max(ray.t_min, vmax(lo)) > min(hit.t, vmin(hi)*1.0000005);
        i += 1u;
        if node.first == NONE {
            if missed { i = node.end; }
            continue;
        }
        if missed { continue; }
        for (var j = node.first; j < node.end; j++) {
            let tri = triangles[j];
            let p = vertices[tri.x].pos_u.xyz - ray.origin;
            let q = vertices[tri.y].pos_u.xyz - ray.origin;
            let r = vertices[tri.z].pos_u.xyz - ray.origin;
            let v0 = vec2f(p[x],p[y]) - shear*p[z];
            let v1 = vec2f(q[x],q[y]) - shear*q[z];
            let v2 = vec2f(r[x],r[y]) - shear*r[z];
            let e = vec3f(edge(v1,v2),edge(v2,v0),edge(v0,v1));
            if vmin(e) < 0.0 && vmax(e) > 0.0 { continue; }
            let det = e.x+e.y+e.z;
            let front = det*inv[z] < 0.0;
            if det == 0.0 || !accepts(materials[tri.w],front,shadow) { continue; }
            let weights = e/det;
            let t = dot(weights,vec3f(p[z],q[z],r[z])) * inv[z];
            if t >= ray.t_min && t <= hit.t {
                hit = Hit(j,t,weights,front);
                if shadow && (materials[tri.w].state.z & SOLID) != 0u { return hit; }
            }
        }
    }
    return hit;
}
