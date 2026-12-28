// Thin helpers over the official compile-time macro. All children own their data.
pub type Node = Svgr<'static>;

pub fn rect(x: f64, y: f64, w: f64, h: f64, r: f64, color: &str) -> Node {
    svgr!(<rect x={x} y={y} width={w} height={h} rx={r} fill={color.to_string()}/>)
}

pub fn dot(x: f64, y: f64, r: f64, color: &str) -> Node {
    svgr!(<circle cx={x} cy={y} r={r} fill={color.to_string()}/>)
}

pub fn path(d: impl ToString, color: &str) -> Node {
    svgr!(<path d={d.to_string()} fill={color.to_string()}/>)
}

pub fn label(x: f64, y: f64, px: f64, text: impl ToString, color: &str) -> Node {
    svgr!(
        <text x={x} y={y} font-family="DM Sans" font-weight="500" font-size={px}
            text-anchor="middle" fill={color.to_string()}>{text.to_string()}</text>
    )
}

pub fn poly(points: &[(f64, f64)], color: &str) -> Node {
    use std::fmt::Write;
    let mut d = String::new();
    for (j, (x, y)) in points.iter().enumerate() {
        let _ = write!(d, "{}{x:.2} {y:.2}", if j == 0 { 'M' } else { 'L' });
    }
    d.push('Z');
    path(d, color)
}

pub fn rgba_layer(key: impl ToString, w: usize, h: usize, rgba: &[u8], x: f64, y: f64) -> Node {
    use fframes::media::PreloadedImageData;
    let pic = std::sync::Arc::new(PreloadedImageData::new(
        key.to_string(),
        w as u32,
        h as u32,
        rgba,
    ));
    svgr!(<image x={x} y={y} width={w} height={h} href={pic}/>)
}

// Supply time-invariant SVG children only. Keep changing objects outside.
pub fn backdrop(ctx: &FFramesContext<'_, '_>, make: impl FnOnce() -> Vec<Node>) -> Node {
    static PAPER: std::sync::OnceLock<fframes::media::ImageData<'static>> =
        std::sync::OnceLock::new();
    let img = PAPER.get_or_init(|| {
        let art = make();
        let scene = svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={WIDTH} height={HEIGHT}>{art}</svg>
        );
        ctx.render_svgr(scene, WIDTH as u32, HEIGHT as u32)
            .expect("CPU rasterization required")
    });
    svgr!(<image x="0" y="0" width={WIDTH} height={HEIGHT} href={img.href()}/>)
}
