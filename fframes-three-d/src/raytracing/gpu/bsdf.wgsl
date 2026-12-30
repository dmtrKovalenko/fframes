// Material evaluation and visible normal sampling mirror bsdf.rs.
struct Surface {
    base: vec3f,
    through: vec3f,
    emission: vec3f,
    irradiance: vec3f,
    opacity: f32,
    occlusion: f32,
    face: vec3f,
    epsilon: f32, // offset of secondary rays, see cpu.rs
    normal: vec3f,
    view: vec3f,
    metalness: f32,
    roughness: f32,
    coat: f32,
    coat_roughness: f32,
    eta: f32,
    axis: vec3f,
    aspect: f32,
    sheen: vec4f,
}

fn uv(v: Vertex) -> vec2f { return vec2f(v.pos_u.w, v.normal_v.w); }

fn footprint(a: Vertex, b: Vertex, c: Vertex, w: vec3f, view: vec3f, n: vec3f, diameter: f32) -> Footprint {
    let e1 = b.pos_u.xyz-a.pos_u.xyz;
    let e2 = c.pos_u.xyz-a.pos_u.xyz;
    let d1 = uv(b)-uv(a);
    let d2 = uv(c)-uv(a);
    let orient = sign(d1.x*d2.y-d1.y*d2.x);
    let du = (e1*d2.y-e2*d1.y)*orient;
    let dv = (e2*d1.x-e1*d2.x)*orient;
    let cp = cross(e1,e2);
    let scale = diameter/max(dot(cp,cp),1e-30);
    let u = cross(e2,cp)*scale;
    let v = cross(cp,e1)*scale;
    let x = normalize_or(cross(n,view),tangent(n));
    let y = cross(n,x)/max(abs(dot(n,view)),0.01);
    return Footprint(uv(a)*w.x+uv(b)*w.y+uv(c)*w.z, d1*dot(u,x)+d2*dot(v,x),
                     d1*dot(u,y)+d2*dot(v,y), du, dv);
}

fn evaluate(hit: Hit, tri: vec4u, m: Material, view: vec3f, diameter: f32) -> Surface {
    let a = vertices[tri.x];
    let b = vertices[tri.y];
    let c = vertices[tri.z];
    let w = hit.weights;
    let geo = normalize_or(cross(b.pos_u.xyz-a.pos_u.xyz,c.pos_u.xyz-a.pos_u.xyz),view);
    let face = select(-geo,geo,hit.front);
    let fp = footprint(a,b,c,w,view,geo,diameter);
    let tint = a.color*w.x+b.color*w.y+c.color*w.z;
    let front = sample_map(m.maps.x,fp);
    var back = front;
    if m.back_map!=NONE {back = sample_map(m.back_map,fp);}
    let base = m.base*tint*select(back,front,hit.front);
    let mr = sample_map(m.maps.z,fp);
    var normal = normalize_or(a.normal_v.xyz*w.x+b.normal_v.xyz*w.y+c.normal_v.xyz*w.z,geo);
    if (m.state.z & FLAT) != 0u { normal = geo; }
    var variance = 0.;
    if m.maps.w != NONE {
        let texel = sample_map(m.maps.w,fp).xyz * 2.-1.;
        variance = clamp((0.986-dot(texel,texel))*0.3*sq(m.factors.x),0.,0.04);
        let t = normalize_or(fp.du-normal*dot(normal,fp.du),vec3f(0));
        let side = normalize_or(fp.dv-normal*dot(normal,fp.dv),vec3f(0));
        normal = normalize_or((t*texel.x-side*texel.y)*m.factors.x+normal*texel.z,normal);
    }
    if dot(normal,face)<0. { normal = -normal; }
    if dot(normal,view)<=0. { normal = face; }
    let opacity = select(1.,clamp(base.w,0.,1.), (m.state.z & BLEND)!=0u);
    var params = clamp(m.surface*vec4f(mr.z,mr.y,1.,1.),vec4f(0),vec4f(1));
    if variance>0. {
        params.y = sqrt(sqrt(min(sq(sq(params.y))+variance,1.)));
        params.w = sqrt(sqrt(min(sq(sq(params.w))+variance,1.)));
    }
    let pigment = select(m.back.rgb,m.front,hit.front);
    let inks = sqrt(max(front.rgb*back.rgb,vec3f(0)));
    let through = m.through.rgb*(m.base.rgb*tint.rgb)*inks*(1.-params.x);
    var axis = tangent(normal);
    if m.factors.z>0. {
        let t = normalize_or(fp.du-normal*dot(normal,fp.du),axis);
        axis = t*cos(m.factors.w)+cross(normal,t)*sin(m.factors.w);
    }
    let extent = max(vmax(abs(a.pos_u.xyz)),max(vmax(abs(b.pos_u.xyz)),vmax(abs(c.pos_u.xyz))));
    let epsilon = 9.536743e-7*max(extent,0.1);
    return Surface(base.rgb*pigment,through,m.emission.rgb*sample_map(m.maps.y,fp).rgb,
                   irradiance_map(m.light_map,fp),opacity,
                   sample_map(m.state.w,fp).x,face,epsilon,normal,view,params.x,params.y,params.z,params.w,0.,
                   axis,sqrt(1.-0.9*m.factors.z),vec4f(m.sheen.rgb*(1.-params.x),m.sheen.w));
}

fn diffuse(s: Surface) -> vec3f {
    return select(s.base*(1.-s.metalness),vec3f(0),s.eta>0.);
}

fn schlick(cosine: f32) -> f32 {
    let k = 1.-clamp(cosine,0.,1.);
    return k*sq(sq(k));
}

fn fresnel(s: Surface, cosine: f32) -> vec3f {
    return mix(mix(vec3f(0.04),s.base,s.metalness),vec3f(1),schlick(cosine));
}

fn coat_fresnel(s: Surface, cosine: f32) -> f32 {
    return s.coat*(0.04+0.96*schlick(cosine));
}

fn lobe(nh: f32, nl: f32, nv: f32, roughness: f32) -> f32 {
    let a2 = sq(sq(max(roughness,0.045)));
    let distribution = a2/(PI*sq(nh*nh*(a2-1.)+1.));
    let gv = nl*sqrt(nv*nv*(1.-a2)+a2);
    let gl = nv*sqrt(nl*nl*(1.-a2)+a2);
    return distribution * 0.5/max(gv+gl,1e-6);
}

fn widths(s: Surface, alpha: f32) -> vec2f {
    return vec2f(alpha/s.aspect,alpha*s.aspect);
}

fn slope2(s: Surface, dir: vec3f, width: vec2f) -> f32 {
    let uv = vec2f(dot(s.axis,dir),dot(cross(s.normal,s.axis),dir))*width;
    return dot(uv,uv);
}

fn masking_ratio(s: Surface, l: vec3f, width: vec2f) -> f32 {
    let nv = max(abs(dot(s.normal,s.view)),1e-5);
    let nl = max(abs(dot(s.normal,l)),1e-5);
    let gv = sqrt(1.+slope2(s,s.view,width)/sq(nv));
    let gl = sqrt(1.+slope2(s,l,width)/sq(nl));
    return (1.+gv)/(gv+gl);
}

fn specular(s: Surface, h: vec3f, l: vec3f, nh: f32, nl: f32, nv: f32) -> f32 {
    if s.aspect==1. { return lobe(nh,nl,nv,s.roughness); }
    let width = widths(s,sq(max(s.roughness,0.045)));
    let v = sqrt(slope2(s,s.view,width)+sq(nv));
    let u = sqrt(slope2(s,l,width)+sq(nl));
    let area = slope2(s,h,1./width)+sq(nh);
    let d = 1./(PI*width.x*width.y*sq(area));
    return d*0.5/max(nl*v+nv*u,1e-6);
}

fn fibers(s: Surface, nh: f32, nl: f32, nv: f32) -> vec3f {
    if all(s.sheen.rgb==vec3f(0)) { return vec3f(0); }
    let inverse = 1./sq(s.sheen.w);
    let d = (2.+inverse)*pow(max(1.-nh*nh,0.),0.5*inverse)/(2.*PI);
    return s.sheen.rgb*(d/max(4.*(nl+nv-nl*nv),1e-5));
}

fn transmitted(s: Surface, cosine: f32) -> vec3f {
    let a = 0.96*(1.-schlick(cosine));
    let b = 0.96*(1.-schlick(dot(s.normal,s.view)));
    return s.through*sqrt(a*b);
}

const SMOOTH = 0.045;

fn direct(s: Surface, l: vec3f, area: bool) -> vec3f {
    let nl = dot(s.normal,l);
    if nl < 0. && dot(s.face,l)<0. {
        return transmitted(s,-nl)*(-nl/PI);
    }
    if nl <= 0. || dot(s.face,l) <= 0. { return vec3f(0); }
    let nv = max(dot(s.normal,s.view),1e-5);
    let h = normalize_or(l+s.view,s.normal);
    let nh = clamp(dot(s.normal,h),0.,1.);
    let vh = dot(s.view,h);
    let spec = select(specular(s,h,l,nh,nl,nv),0.,area && s.roughness<SMOOTH);
    if s.eta>0. {
        return vec3f(interface_fresnel(s.eta,vh).x*spec*nl);
    }
    let f = fresnel(s,vh);
    let coat = coat_fresnel(s,vh);
    let base = diffuse(s)*(1.-f)/PI + f*spec + fibers(s,nh,nl,nv);
    let top = select(coat*lobe(nh,nl,nv,s.coat_roughness),0.,area && s.coat_roughness<SMOOTH);
    return (base*(1.-coat)+top)*nl;
}

fn visible_normal(v: vec3f, width: vec2f, point: vec2f) -> vec3f {
    if all(width == vec2f(0)) { return vec3f(0,0,1); }
    let stretch = vec3f(width,1.);
    let view = normalize(v*stretch);
    let t = normalize_or(vec3f(-view.y,view.x,0.),vec3f(1,0,0));
    let side = cross(view,t);
    let blend = 0.5*(1.+view.z);
    let y = mix(sqrt(max(1.-sq(point.x),0.)),point.y,blend);
    let z = sqrt(max(1.-sq(point.x)-sq(y),0.));
    let h = t*point.x + side*y + view*z;
    return normalize_or(stretch*vec3f(h.xy,max(0.,h.z)),vec3f(0,0,1));
}

fn specular_chance(s: Surface, nv: f32) -> f32 {
    let f = fresnel(s,nv);
    let spec = vmax(f);
    return spec/max(spec+vmax(diffuse(s)*(1.-f)+s.sheen.rgb),1e-6);
}

fn ggx_pdf(s: Surface, h: vec3f, nv: f32, width: vec2f) -> f32 {
    let area = slope2(s,h,1./width)+sq(dot(s.normal,h));
    let v = sqrt(slope2(s,s.view,width)+sq(nv));
    return 0.5/(PI*width.x*width.y*sq(area)*(nv+v));
}

fn density(s: Surface, l: vec3f) -> f32 {
    let nl = dot(s.normal,l);
    let t = vmax(s.through);
    let trans = select(0.,clamp(t,0.05,0.95),t>0.);
    if nl<=0. { return trans*(-nl/PI); }
    let nv = max(dot(s.normal,s.view),1e-5);
    let h = normalize_or(s.view+l,s.normal);
    var base = 0.;
    if s.roughness>=SMOOTH { base = ggx_pdf(s,h,nv,widths(s,sq(s.roughness))); }
    if s.eta>0. { return interface_fresnel(s.eta,dot(s.view,h)).x*base; }
    let coat = coat_fresnel(s,nv);
    let p = specular_chance(s,nv);
    var pdf = (1.-coat)*((1.-p)*nl/PI+p*base);
    if coat>0. && s.coat_roughness>=SMOOTH {
        pdf += coat*ggx_pdf(s,h,nv,vec2f(sq(s.coat_roughness)));
    }
    return pdf*(1.-trans);
}

struct Scatter { dir: vec3f, weight: vec3f, specular_only: bool }

fn scatter(s: Surface, rng: ptr<function,Rng>, primary: bool) -> Scatter {
    if s.eta>0. { return glass_scatter(s,rng,primary); }
    if vmax(s.through)>0. {
        let p = clamp(vmax(s.through),0.05,0.95);
        if choice(rng,primary)<p {
            let point = disk(rng);
            let cosine = sqrt(max(0.,1.-dot(point,point)));
            let x = tangent(s.normal);
            let y = cross(s.normal,x);
            let dir = x*point.x+y*point.y-s.normal*cosine;
            if dot(dir,s.face)>=0. {return Scatter();}
            return Scatter(dir,transmitted(s,cosine)/p,false);
        }
        let reflected = reflection(s,rng);
        return Scatter(reflected.dir,reflected.weight/(1.-p),reflected.specular_only);
    }
    return reflection(s,rng);
}

fn reflection(s: Surface, rng: ptr<function,Rng>) -> Scatter {
    let n = s.normal;
    let v = s.view;
    let nv = max(dot(n,v),1e-5);
    let coat = coat_fresnel(s,nv);
    let p = specular_chance(s,nv);
    let selection = random(rng);
    let point = disk(rng);
    let x = s.axis;
    let y = cross(n,x);
    let is_coat = selection<coat;
    let is_specular = selection<coat+(1.-coat)*p;
    var dir: vec3f;
    var weight: vec3f;
    if is_coat || is_specular {
        let a = sq(select(s.roughness,s.coat_roughness,is_coat));
        let local = vec3f(dot(v,x),dot(v,y),nv);
        let width = select(widths(s,a),vec2f(a),is_coat);
        let h = visible_normal(local,width,point);
        let half_vector = x*h.x+y*h.y+n*h.z;
        dir = reflect(-v,half_vector);
        let nl = dot(n,dir);
        if nl <= 0. { return Scatter(); }
        let vh = dot(v,half_vector);
        let fc = coat_fresnel(s,vh);
        if is_coat {
            weight = vec3f(fc/coat);
        } else {
            weight = fresnel(s,vh)*((1.-fc)/((1.-coat)*p));
        }
        weight *= masking_ratio(s,dir,width);
    } else {
        let z = sqrt(max(1.-dot(point,point),0.));
        dir = x*point.x+y*point.y+n*z;
        let h = normalize_or(v+dir,n);
        let vh = dot(v,h);
        let scale = (1.-coat_fresnel(s,vh))/((1.-coat)*(1.-p));
        weight = (diffuse(s)*(1.-fresnel(s,vh))+fibers(s,dot(n,h),z,nv)*PI)*scale;
    }
    if dot(dir,s.face)<=0. { return Scatter(); }
    let specular_only = (is_coat || is_specular) && select(s.roughness,s.coat_roughness,is_coat)<SMOOTH;
    return Scatter(dir,weight,specular_only);
}
