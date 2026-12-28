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

// Shade a coarse grid and blend between its points. For smooth fields only: edges get soft.
pub fn soft_layer(
    key: impl ToString,
    w: usize,
    h: usize,
    step: usize,
    x: f64,
    y: f64,
    shade: impl Fn(f32, f32) -> [u8; 4],
) -> Node {
    let step = step.max(1);
    let (across, down) = (w.div_ceil(step) + 1, h.div_ceil(step) + 1);
    let grid: Vec<[f32; 4]> = (0..across * down)
        .map(|n| shade((n % across * step) as f32, (n / across * step) as f32).map(f32::from))
        .collect();
    let mix = |a: [f32; 4], b: [f32; 4], k: f32| [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * k);
    let mut bytes = vec![0; w * h * 4];
    let mut row = vec![[0.0; 4]; across];
    for (py, line) in bytes.chunks_exact_mut(w * 4).enumerate() {
        let top = py / step * across;
        let k = (py % step) as f32 / step as f32;
        for (n, cell) in row.iter_mut().enumerate() {
            *cell = mix(grid[top + n], grid[top + across + n], k);
        }
        for (px, pixel) in line.chunks_exact_mut(4).enumerate() {
            let n = px / step;
            let color = mix(row[n], row[n + 1], (px % step) as f32 / step as f32);
            pixel.copy_from_slice(&color.map(|v| (v + 0.5) as u8));
        }
    }
    rgba_layer(key, w, h, &bytes, x, y)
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
