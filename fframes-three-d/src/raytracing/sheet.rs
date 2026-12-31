//! Finite, diffusely scattering layers. Compose the layers before reducing
//! their spectra to the linear RGB used by the renderer.

use glam::Vec3;

use crate::Rgb;

/// Samples of a smooth visible spectrum, ordered from short to long wavelengths.
/// Use [`Self::CENTERS_NM`] for the effective centers of the eight bands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spectrum(pub [f32; 8]);

impl Spectrum {
    /// Approximate centers of the fitted sensitivity bands, in nanometers.
    pub const CENTERS_NM: [f32; 8] = [
        435.84, 466.54, 495.97, 527.01, 554.31, 580.95, 607.45, 642.99,
    ];

    /// The same value in every band.
    pub const fn uniform(value: f32) -> Self {
        Self([value; 8])
    }

    /// Samples a smooth function of wavelength in nanometers.
    pub fn from_fn(f: impl Fn(f32) -> f32) -> Self {
        Self(Self::CENTERS_NM.map(f))
    }

    /// Approximate linear sRGB of a reflectance or transmittance under daylight.
    /// Negative components are possible for out-of-gamut spectra. The sheet
    /// conversion bounds these when building the final material.
    pub fn daylight(self) -> Rgb {
        // Each row folds the D65 illumination and the XYZ-to-linear-sRGB
        // transform into an eight-band observer fit. A white diffuser gives
        // (1,1,1). The fit is for broad pigment spectra, not narrow lines.
        const RESPONSE: [[f32; 8]; 3] = [
            [
                0.076_177_7,
                -0.018_550_8,
                -0.199_546_2,
                -0.272_387,
                0.032_634_6,
                0.367_390_6,
                0.637_137_5,
                0.377_143_6,
            ],
            [
                -0.070_855_8,
                -0.018_039_1,
                0.177_889_1,
                0.427_694_8,
                0.359_274_3,
                0.168_050_9,
                -0.008_290_7,
                -0.035_723_5,
            ],
            [
                0.532_886_8,
                0.527_391,
                0.065_346_7,
                -0.034_739,
                -0.045_756_2,
                -0.029_633,
                -0.012_331,
                -0.003_165_3,
            ],
        ];
        let rgb = RESPONSE.map(|row| row.into_iter().zip(self.0).map(|(a, b)| a * b).sum());
        Rgb(Vec3::from_array(rgb))
    }
}

/// Spectral reflectance from either side of a thin layer and reciprocal
/// transmission through it. Coefficients represent fractions of linear power.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let dye = SheetLayer::dye(Spectrum::from_fn(|nm| if nm < 510. { 0.7 } else { 0.05 }));
/// let stock = SheetLayer::diffuse(Spectrum::uniform(0.08), Spectrum::uniform(2.5));
/// let finish = Optics::sheet(dye.then(stock));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SheetLayer {
    pub front: Spectrum,
    pub back: Spectrum,
    pub through: Spectrum,
}

impl SheetLayer {
    /// A filter with an optical depth per band. Light passes through without
    /// internal scattering or surface reflection.
    pub fn dye(depth: Spectrum) -> Self {
        Self {
            front: Spectrum::default(),
            back: Spectrum::default(),
            through: Spectrum(depth.0.map(|a| (-a.max(0.)).exp())),
        }
    }

    /// Finite Kubelka–Munk layer. Both `absorption` and `scattering` are
    /// coefficients multiplied by the thickness, so both are dimensionless.
    /// The exponential form remains stable for very dark and very thin layers.
    pub fn diffuse(absorption: Spectrum, scattering: Spectrum) -> Self {
        let mut layer = Self::dye(Spectrum::default());
        for i in 0..8 {
            let k = f64::from(absorption.0[i].max(0.));
            let s = f64::from(scattering.0[i].max(0.));
            let z = (k * (k + 2. * s)).sqrt();
            let exp = (-z).exp();
            let v = if z == 0. {
                1.
            } else {
                -(-2. * z).exp_m1() / (2. * z)
            };
            let denominator = f64::midpoint(1., exp * exp) + (k + s) * v;
            let reflection = (s * v / denominator) as f32;
            layer.front.0[i] = reflection;
            layer.back.0[i] = reflection;
            layer.through.0[i] = (exp / denominator) as f32;
        }
        layer
    }

    /// Places `next` behind this layer. The geometric series includes repeated
    /// internal reflections between the two facing surfaces.
    pub fn then(self, next: Self) -> Self {
        let mut result = self;
        for i in 0..8 {
            let a = self.through.0[i];
            let b = next.through.0[i];
            let k = 1. / (1. - self.back.0[i] * next.front.0[i]).max(1e-12);
            result.front.0[i] = self.front.0[i] + a * a * next.front.0[i] * k;
            result.back.0[i] = next.back.0[i] + b * b * self.back.0[i] * k;
            result.through.0[i] = a * b * k;
        }
        result
    }
}

/// A sheet with distinct front and reverse reflectance and one transmission
/// color. Its light scatters into both hemispheres. Suitable for paper,
/// leaves, fabric or the shade of a lamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub front: Rgb,
    pub back: Rgb,
    pub through: Rgb,
}

impl Sheet {
    /// Keeps the transmitted fraction and bounds the reflected fraction on
    /// each side so that their sum cannot exceed one in any channel.
    pub fn new(front: impl Into<Rgb>, back: impl Into<Rgb>, through: impl Into<Rgb>) -> Self {
        let through = through.into().0.clamp(Vec3::ZERO, Vec3::ONE);
        let bound = |c: Rgb| Rgb(c.0.clamp(Vec3::ZERO, Vec3::ONE - through));
        Self {
            front: bound(front.into()),
            back: bound(back.into()),
            through: Rgb(through),
        }
    }
}

impl From<SheetLayer> for Sheet {
    fn from(layer: SheetLayer) -> Self {
        Self::new(
            layer.front.daylight(),
            layer.back.daylight(),
            layer.through.daylight(),
        )
    }
}
