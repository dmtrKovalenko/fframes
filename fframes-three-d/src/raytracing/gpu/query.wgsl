@group(0) @binding(3) var scene: acceleration_structure;

// Test the winding in world space. This convention is shared by the CPU,
// Metal and Vulkan, independent of the device's front-face convention.
fn front_facing(tri: vec4u, dir: vec3f) -> bool {
    let a = vertices[tri.x].pos_u.xyz;
    let b = vertices[tri.y].pos_u.xyz;
    let c = vertices[tri.z].pos_u.xyz;
    return dot(cross(b-a, c-a), dir) < 0.;
}

fn intersect(ray: Ray, shadow: bool) -> Hit {
    let miss = Hit(NONE,ray.t_max,vec3f(0),false);
    if cfg.counts.x == 0u || ray.t_min > ray.t_max { return miss; }
    let flags = select(RAY_FLAG_NONE,RAY_FLAG_TERMINATE_ON_FIRST_HIT,shadow && cfg.options.x == 0u);
    var q: ray_query;
    rayQueryInitialize(&q,scene,RayDesc(flags,0xffu,ray.t_min,ray.t_max,ray.origin,ray.dir));
    while rayQueryProceed(&q) {
        let candidate = rayQueryGetCandidateIntersection(&q);
        if candidate.kind == RAY_QUERY_INTERSECTION_TRIANGLE {
            let tri = triangles[candidate.primitive_index];
            if accepts(materials[tri.w],front_facing(tri,ray.dir),shadow) {
                rayQueryConfirmIntersection(&q);
            }
        }
    }
    let hit = rayQueryGetCommittedIntersection(&q);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE { return miss; }
    let uv = hit.barycentrics;
    let front = front_facing(triangles[hit.primitive_index],ray.dir);
    return Hit(hit.primitive_index,hit.t,vec3f(1.-uv.x-uv.y,uv),front);
}
