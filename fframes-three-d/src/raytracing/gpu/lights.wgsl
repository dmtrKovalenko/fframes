// One mesh light sample drawn in proportion to emitted power, with the
// complementary power weight applied to a path that hits the same light.
fn share(pdf: f32, alternative: f32) -> f32 {
    return 1./(1.+sq(alternative/max(pdf,1e-25)));
}

fn sample_emitter(rng: ptr<function,Rng>) -> vec4u {
    let value = random(rng);
    var low = 0u;
    var high = cfg.options.y;
    while low<high {
        let mid = low+(high-low)/2u;
        let cdf = bitcast<f32>(texels[cfg.options.z+mid*5u]);
        if cdf<=value { low = mid+1u; } else { high = mid; }
    }
    let i = cfg.options.z+min(low,cfg.options.y-1u)*5u;
    return vec4u(texels[i+1u],texels[i+2u],texels[i+3u],texels[i+4u]);
}

fn area_light(p: vec3f, s: Surface, receive: bool, rng: ptr<function,Rng>, can_bounce: bool) -> vec4f {
    let tri = sample_emitter(rng);
    let a = vertices[tri.x];
    let b = vertices[tri.y];
    let c = vertices[tri.z];
    let m = materials[tri.w];
    let x = sqrt(random(rng));
    let y = random(rng)*x;
    let w = vec3f(1.-x,x-y,y);
    let d = a.pos_u.xyz*w.x+b.pos_u.xyz*w.y+c.pos_u.xyz*w.z-p;
    let distance = length(d);
    let empty = vec4f(0,0,0,1);
    if distance<=1e-7 { return empty; }
    let dir = d/distance;
    let n = normalize_or(cross(b.pos_u.xyz-a.pos_u.xyz,c.pos_u.xyz-a.pos_u.xyz),vec3f(0));
    let facing = -dot(n,dir);
    let cosine = abs(facing);
    if cosine<=1e-6 || !accepts(m,facing>0.,false) { return empty; }
    let response = direct(s,dir,true);
    if vmax(response)<=0. { return empty; }
    var radiance = m.emission.rgb;
    if m.maps.y!=NONE {
        var fp = Footprint();
        fp.uv = uv(a)*w.x+uv(b)*w.y+uv(c)*w.z;
        radiance *= sample_map(m.maps.y,fp).rgb;
    }
    var visible = vec3f(1);
    if receive {
        var shadow = secondary(p,s,dir,distance);
        shadow.t_max -= (4.*shadow.t_min+1e-6*distance)/cosine;
        visible = transmittance(shadow);
    }
    let pdf = m.through.w*distance*distance/cosine;
    var balance = 1.;
    if can_bounce { balance = share(pdf,density(s,dir)); }
    return vec4f(response*radiance*visible*(balance/pdf),vmax(visible));
}
