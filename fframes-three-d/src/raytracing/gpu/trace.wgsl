fn secondary(p: vec3f, s: Surface, dir: vec3f, distance: f32) -> Ray {
    let offset = select(-s.epsilon,s.epsilon,dot(s.face,dir)>=0.);
    return Ray(p+s.face*offset, s.epsilon*0.25, dir, distance-s.epsilon);
}

fn attenuation(dist: f32, cutoff: f32, decay: f32) -> f32 {
    let d = max(0.01,dist);
    var value = 1./select(pow(d,decay),d*d,decay==2.);
    if cutoff>0. { value *= sq(clamp(1.-sq(sq(dist/cutoff)),0.,1.)); }
    return value;
}

// RGB stores the light and W the visibility used by a shadow catcher.
fn lighting(p: vec3f, s: Surface, receive: bool, rng: ptr<function,Rng>, can_bounce: bool) -> vec4f {
    let ambient = s.irradiance+cfg.ambient.rgb+mix(cfg.ground.rgb,cfg.sky.rgb,s.normal.y*0.5+0.5);
    let back = cfg.ambient.rgb+mix(cfg.sky.rgb,cfg.ground.rgb,s.normal.y*0.5+0.5);
    var light = (diffuse(s)*ambient+transmitted(s,1.)*back)*(s.occlusion/PI);
    var visibility = 1.;
    for (var i=0u; i<cfg.counts.y; i++) {
        let source = lights[i];
        var incident = source.color.rgb;
        var dir = -source.direction.xyz;
        var distance = FAR;
        var strength = source.direction.w;
        if source.color.w>0. {
            let d = source.position.xyz-p;
            distance = length(d);
            dir = d/max(distance,1e-6);
            incident *= attenuation(distance,source.position.w,source.params.x);
            if source.color.w==2. {
                let cosine = dot(-dir,source.direction.xyz);
                let t = clamp((cosine-source.params.y)/max(source.params.z-source.params.y,1e-6),0.,1.);
                incident *= t*t*(3.-2.*t);
            }
            strength = 1.;
        } else if strength>0. && cfg.options.w!=0u {
            let x = tangent(dir);
            let point = disk(rng)*bitcast<f32>(cfg.options.w);
            dir = normalize(dir+x*point.x+cross(dir,x)*point.y);
        }
        if (dot(s.face,dir)<=0. && vmax(s.through)==0.) || vmax(incident)<=0. { continue; }
        if receive && strength>0. {
            let attenuation_rgb = mix(vec3f(1),transmittance(secondary(p,s,dir,distance)),strength);
            incident *= attenuation_rgb;
            visibility *= vmax(attenuation_rgb);
        }
        light += direct(s,dir,false)*incident;
    }
    if cfg.options.y!=0u {
        let area = area_light(p,s,receive,rng,can_bounce);
        light += area.rgb;
        visibility *= area.w;
    }
    return vec4f(light,visibility);
}

fn background(dir: vec3f) -> vec4f {
    if cfg.background.w<0. { return vec4f(environment(dir,cfg.background.x),1.); }
    return cfg.background;
}

fn next_distance(t: f32) -> f32 { return bitcast<f32>(bitcast<u32>(t)+1u); }

fn radiance(primary: Ray, rng: ptr<function,Rng>) -> vec4f {
    var ray = primary;
    var cone = select(vec2f(0.,cfg.lens.z),vec2f(cfg.lens.z,0.),cfg.origin.w!=0.);
    var color = vec3f(0);
    var weight = vec3f(1);
    var coverage = 0.;
    var depth = 0u;
    var scatter_pdf = 0.;
    var env_intensity = 1.;
    var media = vec4u(NONE);
    var dispersed = false;
    let channel = ((*rng).pixel%3u + (*rng).index%3u)%3u;
    var last = 0.;
    for (var i=0u; i<=cfg.samples.z+24u; i++) {
        let hit = intersect(ray,false);
        if hit.triangle == NONE {
            if depth == 0u {
                let bg = background(ray.dir);
                color += weight*bg.rgb;
                coverage += (1.-coverage)*bg.w;
            } else {
                color += weight*environment(ray.dir,0.)*env_intensity;
            }
            break;
        }
        let tri = triangles[hit.triangle];
        let p = hit.weights.x*vertices[tri.x].pos_u.xyz
              + hit.weights.y*vertices[tri.y].pos_u.xyz
              + hit.weights.z*vertices[tri.z].pos_u.xyz;
        let m = materials[tri.w];
        let diameter = cone.x+hit.t*cone.y;
        var s = evaluate(hit,tri,m,-ray.dir,diameter);
        let seg = segment(media,tri.w,hit.front,hit.t-last,channel);
        last = hit.t;
        weight *= seg.rgb;
        s.eta = seg.w;
        if m.through.w>0. && scatter_pdf>0. {
            let cosine = max(abs(dot(s.face,ray.dir)),1e-6);
            s.emission *= share(scatter_pdf,m.through.w*hit.t*hit.t/cosine);
        }
        let additive = (m.state.z & ADD)!=0u;
        let receive = (m.state.z & RECEIVE)!=0u;
        var alpha = s.opacity;
        var bounce = false;
        var light: vec3f;
        if m.state.x == 1u {
            light = s.base+s.emission;
        } else if m.state.x == 2u {
            light = s.normal*0.5+0.5;
        } else if m.state.x == 3u {
            alpha *= 1.-lighting(p,s,receive,rng,false).w;
            light = vec3f(0);
        } else {
            if !additive && alpha<1. {
                if random(rng)>=alpha {
                    ray.t_min = next_distance(hit.t);
                    continue;
                }
                alpha = 1.;
            }
            if s.eta>0. && !dispersed && m.factors.y!=0. {
                var mask = vec3f(0);
                mask[channel] = 3.;
                weight *= mask;
                dispersed = true;
            }
            bounce = !additive;
            light = lighting(p,s,receive,rng,bounce && depth<cfg.samples.z).rgb+s.emission;
        }
        var transmission = 1.;
        if (m.state.z & FOG)!=0u && m.state.x!=3u && cfg.fog.x!=0. {
            var f = clamp((hit.t-cfg.fog.y)/max(cfg.fog.z-cfg.fog.y,1e-6),0.,1.);
            if cfg.fog.x==2. { f = 1.-exp(-sq(cfg.fog.y*hit.t)); }
            transmission = 1.-f;
            light = select(mix(light,cfg.fog_color.rgb,f),light*transmission,additive);
        }
        color += weight*light*alpha;
        if !additive {
            if depth==0u { coverage += (1.-coverage)*alpha; }
            if !bounce { weight *= 1.-alpha; }
        }
        if vmax(weight)<=0. { break; }
        if !bounce {
            ray.t_min = next_distance(hit.t);
            continue;
        }
        if depth==cfg.samples.z { break; }
        let next = scatter(s,rng,depth==0u);
        scatter_pdf = 0.;
        if !next.specular_only && cfg.options.y!=0u { scatter_pdf = density(s,next.dir); }
        if s.eta>0. && dot(next.dir,s.face)<0. {
            if hit.front && media.w!=NONE {break;}
            media = cross_boundary(media,tri.w,hit.front);
            if hit.front {weight *= s.base;}
        }
        weight *= next.weight*(transmission*s.occlusion);
        if vmax(weight)<=0. { break; }
        if depth>=3u {
            let survival = clamp(vmax(weight),0.05,0.95);
            if random(rng)>=survival { break; }
            weight /= survival;
        }
        env_intensity = m.emission.w;
        last = 0.;
        cone.x = diameter;
        ray = secondary(p,s,next.dir,FAR);
        depth++;
    }
    return vec4f(clamp(color,vec3f(0.),vec3f(30000.)),coverage);
}

// Clip radiance against the off-axis stop, but keep the alpha coverage
// from the same camera ray for composition over a different background.
struct Exposure { ray: Ray, clipped: bool }

fn aperture(rng: ptr<function,Rng>) -> vec2f {
    let n = cfg.aperture.x;
    let aspect = vec2f(cfg.aperture.z,1.);
    if n<3. { return disk(rng)*aspect; }
    let radius = sqrt(random(rng));
    let sector = n*random(rng);
    let angle = cfg.aperture.y+(TAU/n)*floor(sector);
    let a = vec2f(cos(angle),sin(angle));
    let b = vec2f(cos(angle+TAU/n),sin(angle+TAU/n));
    return mix(a,b,fract(sector))*radius*aspect;
}

fn camera_ray(pixel: vec2u, rng: ptr<function,Rng>) -> Exposure {
    let jx = random(rng);
    let jy = random(rng);
    let jitter = select(vec2f(0.5),vec2f(jx,jy),cfg.up.w!=0.);
    let uv = (vec2f(pixel)+jitter)/vec2f(cfg.size.xy);
    let pupil = aperture(rng);
    let plane = ((uv-0.5)*vec2f(2.,-2.)-cfg.frame.zw)*cfg.frame.xy;
    let offset = plane.x*cfg.right.xyz+plane.y*cfg.up.xyz;
    if cfg.origin.w!=0. {
        return Exposure(Ray(cfg.origin.xyz+offset,cfg.lens.x,cfg.forward.xyz,cfg.lens.y),false);
    }
    let lens = (pupil.x*cfg.right.xyz+pupil.y*cfg.up.xyz)*cfg.forward.w;
    let direction = normalize(cfg.forward.xyz+offset-lens/cfg.right.w);
    let clip = cfg.lens.xy/dot(direction,cfg.forward.xyz);
    var clipped = false;
    if cfg.forward.w>0. && cfg.aperture.w>0. {
        let gate = pupil/vec2f(cfg.aperture.z,1.)+plane*(cfg.aperture.w/length(cfg.frame.xy));
        clipped = dot(gate,gate)>1.;
    }
    return Exposure(Ray(cfg.origin.xyz+lens,clip.x,direction,clip.y),clipped);
}

@compute @workgroup_size(8,8,1)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    if id.x>=cfg.size.x || id.y>=cfg.size.w { return; }
    let pixel = vec2u(id.x,id.y+cfg.size.z);
    let key = scramble((pixel.y*cfg.size.x+pixel.x)^scramble(cfg.samples.w));
    var sum = vec4f(0);
    for (var i=0u; i<cfg.samples.y; i++) {
        var rng = Rng(key,cfg.samples.x+i,0u);
        let exposure = camera_ray(pixel,&rng);
        let light = radiance(exposure.ray,&rng);
        sum += select(light,vec4f(0.,0.,0.,light.w),exposure.clipped);
    }
    let index = id.y*cfg.size.x+id.x;
    if cfg.lens.w>0. { sum += output[index]*cfg.lens.w; }
    output[index] = sum/(cfg.lens.w+f32(cfg.samples.y));
}
