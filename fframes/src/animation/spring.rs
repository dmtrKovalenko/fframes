// The gap from 1.0 to the previous f32 is EPSILON / 2. A residual below
// EPSILON / 4 rounds away on either side of 1.0. Leave a factor of two for rounding.
const REST_THRESHOLD: f64 = f32::EPSILON as f64 / 8.0;
// For critical damping the residual is (1 + x) exp(-x), x = decay * seconds.
// It decreases to 2.69e-8 at 20.5, below EPSILON / 4. At 20 it is still 4.33e-8.
const CRITICAL_REST: f64 = 20.5;

/// A unit step spring with zero initial velocity.
#[derive(Clone, Copy, Debug)]
pub struct SpringRuntime {
    decay: f64,
    frequency: f64,
}

impl SpringRuntime {
    /// Negative damping is treated as zero. Non-finite parameters or non-positive
    /// mass or stiffness give an immediate transition to the target.
    pub fn new(mass: f32, stiffness: f32, damping: f32) -> Self {
        if !mass.is_finite()
            || !stiffness.is_finite()
            || !damping.is_finite()
            || mass <= 0.0
            || stiffness <= 0.0
        {
            return Self {
                decay: f64::INFINITY,
                frequency: 0.0,
            };
        }

        // Form the rates in f64 so even extreme finite f32 inputs cannot overflow
        // stiffness / mass, or lose the oscillation just below critical damping.
        let mass = f64::from(mass);
        let omega_squared = f64::from(stiffness) / mass;
        let decay = f64::from(damping.max(0.0)) / (2.0 * mass);
        let frequency_squared = omega_squared - decay * decay;
        if frequency_squared > 0.0 {
            Self {
                decay,
                frequency: frequency_squared.sqrt(),
            }
        } else {
            // Preserve the existing critically damped curve for overdamped inputs.
            Self {
                decay: omega_squared.sqrt(),
                frequency: 0.0,
            }
        }
    }

    /// Progress at the given elapsed time in seconds, including any overshoot.
    pub fn solve(&self, t: &f32) -> f32 {
        if self.decay.is_infinite() || (*t == f32::INFINITY && self.decay > 0.0) {
            return 1.0;
        }
        let seconds = f64::from(*t);
        let x = self.decay * seconds;
        let amplitude = if self.frequency == 0.0 {
            1.0 + x
        } else {
            let (sin, cos) = (self.frequency * seconds).sin_cos();
            cos + self.decay / self.frequency * sin
        };
        (1.0 - amplitude * (-x).exp()) as f32
    }

    /// Seconds after which progress rounds to exactly 1.0, infinite without damping.
    pub fn get_duration(&self) -> f32 {
        self.settling_time(REST_THRESHOLD, CRITICAL_REST)
    }

    /// Stop once every remaining displacement rounds to the target integer.
    pub(crate) fn integer_duration(&self, distance: u64) -> f32 {
        if distance == 0 {
            return 0.0;
        }

        // Leave one ulp around 1 for solve's f32 rounding and half-pixel ties.
        // At large distances, use the ordinary guarantee of exact unit progress.
        let threshold = 0.5 / distance as f64 - f64::from(f32::EPSILON);
        if threshold <= REST_THRESHOLD {
            return self.get_duration();
        }

        // To bound (1+x) exp(-x) by threshold we need x >= L + ln(1+x).
        // The tangent at L bounds the concave logarithm from above. Solving
        // that linear inequality gives a conservative time without iteration.
        let l = -threshold.ln();
        let critical = l + l.ln_1p() * (1.0 + 1.0 / l);
        self.settling_time(threshold, critical.min(CRITICAL_REST))
    }

    fn settling_time(&self, threshold: f64, critical: f64) -> f32 {
        if self.decay == 0.0 {
            return f32::INFINITY;
        }
        if self.decay.is_infinite() {
            return 0.0;
        }

        let rest = if self.frequency == 0.0 {
            critical
        } else {
            // |cos(wt) + (decay / w) sin(wt)| <= hypot(1, decay / w).
            // Near critical damping that bound diverges. Since |sin(wt)| <= wt,
            // the critical envelope (1 + x) exp(-x) also bounds this spring.
            let amplitude = 1.0_f64.hypot(self.decay / self.frequency);
            (amplitude / threshold).ln().min(critical)
        };
        // Round up even for subnormal durations, where one f32 step can
        // represent a significant part of the animation.
        let seconds = rest / self.decay;
        let duration = seconds as f32;
        if f64::from(duration) < seconds {
            duration.next_up()
        } else {
            duration
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_rests_at_its_duration() {
        for (mass, stiffness, damping) in [
            // Distinct presets used by the example videos.
            (0.3, 90.0, 26.0),
            (0.4, 70.0, 16.0),
            (0.45, 130.0, 20.0),
            (0.6, 300.0, 26.0),
            (0.8, 100.0, 16.0),
            (0.85, 80.0, 16.0),
            (1.0, 100.0, 16.0),
            (1.0, 140.0, 16.0),
            (1.0, 140.0, 20.0),
            (1.0, 150.0, 18.0),
            (1.0, 180.0, 20.0),
            (1.0, 190.0, 14.0),
            (1.0, 220.0, 26.0),
            (1.0, 240.0, 26.0),
            (1.45, 130.0, 20.0),
            (1.6, 300.0, 26.0),
            (1.6, 400.0, 26.0),
            (1.85, 130.0, 16.0),
            (4.0, 30.0, 25.0),
            (4.0, 80.0, 55.0),
            // Slow, near-critical, critical, overdamped and rounding regressions.
            (1.0, 4.0, 0.5),
            (1.0, 10.0, 1.0),
            (1.0, 100.0, 19.999),
            (1.0, 100.0, 20.0),
            (1.0, 100.0, 40.0),
            (1.0, 6682.8057, 53.126_278),
        ] {
            let spring = SpringRuntime::new(mass, stiffness, damping);
            let duration = spring.get_duration();

            for step in 0..100 {
                let seconds = duration * (1.0 + step as f32 / 100.0);
                assert_eq!(
                    spring.solve(&seconds),
                    1.0,
                    "mass={mass}, stiffness={stiffness}, damping={damping}, seconds={seconds}"
                );
            }
        }
    }

    #[test]
    fn undamped_spring_never_rests() {
        for damping in [0.0, -0.0] {
            assert_eq!(
                SpringRuntime::new(1.0, 100.0, damping).get_duration(),
                f32::INFINITY
            );
        }
    }
}
