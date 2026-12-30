// W holds the refractive index. X,Y,Z are absorption coefficients per meter.
fn medium(id: u32, channel: u32) -> vec4f {
    if id == NONE { return vec4f(0.,0.,0.,1.); }
    let m = materials[id];
    let n = m.glass.w+(f32(channel)-1.)*0.5*m.factors.y;
    return vec4f(m.glass.xyz,clamp(n,1.,4.));
}

fn segment(stack: vec4u, draw: u32, front: bool, distance: f32, channel: u32) -> vec4f {
    let current = medium(stack.x,channel);
    if materials[draw].glass.w==0. {
        return vec4f(exp(-current.xyz*distance),0.);
    }
    let glass = medium(draw,channel);
    if front { return vec4f(exp(-current.xyz*distance),current.w/glass.w); }
    let prev = medium(select(stack.x,stack.y,stack.x==draw),channel);
    return vec4f(exp(-glass.xyz*distance),glass.w/prev.w);
}

fn cross_boundary(stack: vec4u, draw: u32, front: bool) -> vec4u {
    if front { return vec4u(draw,stack.xyz); }
    if stack.x==draw { return vec4u(stack.yzw,NONE); }
    return stack;
}

// Unpolarized reflectance and the cosine of the transmitted angle.
fn interface_fresnel(eta: f32, cosine: f32) -> vec2f {
    let a = clamp(cosine,0.,1.);
    if eta==1. { return vec2f(0.,a); }
    let sin2 = sq(eta)*(1.-a*a);
    if sin2>=1. { return vec2f(1.,0.); }
    let b = sqrt(1.-sin2);
    let rs = (eta*a-b)/(eta*a+b);
    let rp = (a-eta*b)/(a+eta*b);
    return vec2f(0.5*(rs*rs+rp*rp),b);
}

fn glass_scatter(s: Surface, rng: ptr<function,Rng>) -> Scatter {
    let n = s.normal;
    let v = s.view;
    let nv = max(dot(n,v),1e-5);
    let x = tangent(n);
    let y = cross(n,x);
    let a = sq(s.roughness);
    let h = visible_normal(vec3f(dot(v,x),dot(v,y),nv),a,disk(rng));
    let half_vector = x*h.x+y*h.y+n*h.z;
    let cosine = clamp(dot(v,half_vector),0.,1.);
    let boundary = interface_fresnel(s.eta,cosine);
    let reflected = random(rng)<boundary.x;
    var dir: vec3f;
    var scale = 1.;
    if reflected {
        dir = reflect(-v,half_vector);
    } else {
        dir = -v*s.eta+half_vector*(s.eta*cosine-boundary.y);
        scale = s.eta*s.eta;
    }
    if reflected!=(dot(dir,s.face)>0.) || reflected!=(dot(dir,n)>0.) {return Scatter();}
    let nl = max(abs(dot(n,dir)),1e-5);
    let gv = sqrt(1.+a*a*(1./(nv*nv)-1.));
    let gl = sqrt(1.+a*a*(1./(nl*nl)-1.));
    return Scatter(normalize_or(dir,-v),vec3f(scale*(1.+gv)/(gv+gl)));
}

// Straight shadow segments collect surface tint and Beer absorption.
fn transmittance(input_ray: Ray) -> vec3f {
    var ray = input_ray;
    var stack = vec4u(NONE);
    var weight = vec3f(1);
    var last = ray.t_min;
    for (var i=0u; i<24u; i++) {
        let hit = intersect(ray,true);
        if hit.triangle==NONE {
            return weight*exp(-medium(stack.x,1u).xyz*(ray.t_max-last));
        }
        if cfg.options.x==0u { return vec3f(0); }
        let tri = triangles[hit.triangle];
        let m = materials[tri.w];
        let seg = segment(stack,tri.w,hit.front,hit.t-last,1u);
        weight *= seg.rgb;
        last = hit.t;
        ray.t_min = next_distance(hit.t);
        if (m.state.z & ADD)!=0u || m.state.x==3u {continue;}
        let s = evaluate(hit,tri,m,-ray.dir,0.);
        var through = transmitted(s,dot(s.normal,s.view));
        if seg.w>0. {
            let reflection = interface_fresnel(seg.w,dot(s.normal,s.view)).x;
            if hit.front && stack.w!=NONE {return vec3f(0);}
            stack = cross_boundary(stack,tri.w,hit.front);
            through = select(vec3f(1),s.base,hit.front)*(1.-reflection);
        }
        weight *= mix(vec3f(1),through,s.opacity);
        if vmax(weight)<=0. {return vec3f(0);}
    }
    return vec3f(0);
}
