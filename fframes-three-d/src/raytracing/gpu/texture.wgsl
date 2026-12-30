// The texel buffer packs independently sized chains. Decode colors to linear
// before interpolation. Panorama levels use three floats per HDR pixel.
fn texel(info: vec4u, x: u32, y: u32, hdr: bool) -> vec4f {
    let index = y * info.y + x;
    if hdr {
        let start = info.x + index * 3u;
        return vec4f(bitcast<vec3f>(vec3u(texels[start],texels[start+1u],texels[start+2u])),1.);
    }
    let rgba = texels[info.x + index];
    if (info.w >> 31u) == 0u { return unpack4x8unorm(rgba); }
    let rgb = vec3u(texels[rgba & 255u], texels[(rgba>>8u) & 255u], texels[(rgba>>16u) & 255u]);
    return vec4f(bitcast<vec3f>(rgb), f32(rgba >> 24u) / 255.);
}

fn bilinear(level: u32, uv: vec2f, hdr: bool) -> vec4f {
    let info = levels[level].info;
    let size = vec2f(info.yz);
    let p = uv * size - 0.5;
    let y = select(p.y,clamp(p.y,0.,size.y-1.),hdr);
    let cell = vec2f(p.x,y);
    let frac = fract(cell);
    let ij = vec2i(floor(cell)) % vec2i(info.yz);
    let a = vec2u(ij + vec2i(info.yz)) % info.yz;
    let b = (a+1u) % info.yz;
    let y1 = select(b.y, min(a.y+1u,info.z-1u), hdr);
    let top = mix(texel(info,a.x,a.y,hdr), texel(info,b.x,a.y,hdr), frac.x);
    let bottom = mix(texel(info,a.x,y1,hdr), texel(info,b.x,y1,hdr), frac.x);
    return mix(top,bottom,frac.y);
}

fn trilinear(index: u32, uv: vec2f, lod: f32, hdr: bool) -> vec4f {
    let last = (levels[index].info.w & 0x7fffffffu) - 1u;
    let level = clamp(lod, 0., f32(last));
    let lo = u32(level);
    let a = bilinear(index + lo, uv, hdr);
    if lo == last || fract(level) < 0.001 { return a; }
    return mix(a, bilinear(index + lo + 1u, uv, hdr), fract(level));
}

struct Footprint { uv: vec2f, dx: vec2f, dy: vec2f, du: vec3f, dv: vec3f }

fn sample_map(index: u32, fp: Footprint) -> vec4f {
    if index == NONE { return vec4f(1); }
    let level = levels[index];
    let size = vec2f(level.info.yz) * level.transform.xy;
    let x = length(fp.dx * size);
    let y = length(fp.dy * size);
    let axis = select(fp.dy, fp.dx, x >= y);
    let count = clamp(ceil(max(x,y) / max(min(x,y),1e-6)), 1., 8.);
    let lod = log2(max(max(x,y) / count,1e-6));
    var color = vec4f(0);
    for (var i=0u; i<u32(count); i++) {
        let t = (f32(i)+0.5)/count-0.5;
        let uv = (fp.uv+t*axis)*level.transform.xy + level.transform.zw;
        color += trilinear(index,uv,lod,false);
    }
    return color/count;
}

fn light_texel(index: u32, coord: vec2f) -> vec3f {
    // The panorama sampler wraps in U. Clamp light maps to their texel centers.
    let edge = 0.5/vec2f(levels[index].info.yz);
    return bilinear(index,clamp(coord,edge,1.-edge),true).rgb;
}

fn irradiance_map(index: u32, fp: Footprint) -> vec3f {
    if index==NONE { return vec3f(0); }
    let layer = levels[index];
    let extent = vec2f(layer.info.yz)*layer.transform.xy;
    let du = fp.dx*extent;
    let dv = fp.dy*extent;
    let area = max(dot(du,du),dot(dv,dv));
    let last = layer.info.w-1u;
    let lod = min(0.5*log2(max(1.,area)),f32(last));
    let coord = fp.uv*layer.transform.xy+layer.transform.zw;
    let i = u32(lod);
    let a = light_texel(index+i,coord);
    if i==last || fract(lod)<0.001 { return a; }
    return mix(a,light_texel(index+i+1u,coord),fract(lod));
}

fn environment(direction: vec3f, roughness: f32) -> vec3f {
    let env = cfg.environment;
    if env.z == 0. { return vec3f(0); }
    let d = vec3f(direction.x*env.y + direction.z*env.x, direction.y,
                  direction.z*env.y - direction.x*env.x);
    if cfg.counts.w != NONE {
        let n = normalize_or(d, vec3f(0,1,0));
        let uv = vec2f(atan2(n.z,n.x)/TAU + 0.5, 0.5-asin(clamp(n.y,-1.,1.))/PI);
        let lod = sqrt(clamp(roughness,0.,1.)) * f32(levels[cfg.counts.w].info.w-1u);
        return trilinear(cfg.counts.w,uv,lod,true).rgb * env.z;
    }
    let blur = sq(roughness)*1.4;
    let soft = blur+0.015;
    let width = 0.08 + blur*0.6;
    let pole = select(cfg.floor_color.rgb,cfg.zenith.rgb,d.y >= 0.);
    let scale = select(width,width+0.35,d.y >= 0.);
    var color = mix(cfg.horizon.rgb,pole,smoothstep(0.,scale,abs(d.y)));
    for (var j=0u; j<cfg.counts.z; j++) {
        let b = lights[cfg.counts.y+j];
        let cosine = dot(d,b.direction.xyz);
        if cosine <= -0.2 { continue; }
        let half_size = vec2f(b.position.w,b.axis.w);
        let uv = vec2f(dot(d,b.position.xyz),dot(d,b.axis.xyz));
        let angle = abs(atan2(uv,vec2f(cosine)));
        let inside = 1. - smoothstep(half_size-soft*0.5,half_size+soft,angle);
        let energy = half_size / (half_size+soft*0.75);
        color += b.color.rgb * inside.x * inside.y * energy.x * energy.y;
    }
    return color * env.z;
}
