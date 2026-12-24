const REST_THRESHOLD: f32 = f32::EPSILON / 8.0;
const CRITICALLY_DAMPED_REST: f32 = 20.5;

#[derive(Clone, Copy, Debug)]
pub struct SpringRuntime {
    pub(crate) m_zeta: f32,
    pub(crate) w0: f32,
    pub(crate) wd: f32,
    pub(crate) a: f32,
    pub(crate) b: f32,
}

impl SpringRuntime {
    pub fn new(mass: f32, stiffness: f32, damping: f32) -> SpringRuntime {
        let m_zeta = damping / (2.0 * libm::sqrtf(stiffness * mass));
        let m_w0 = libm::sqrtf(stiffness / mass);

        if m_zeta < 1.0 {
            let m_wd = m_w0 * libm::sqrtf(1.0 - m_zeta * m_zeta);
            // Under-damped
            SpringRuntime {
                m_zeta,
                w0: m_w0,
                wd: m_wd,
                a: 1.0,
                b: (m_zeta * m_w0) / m_wd,
            }
        } else {
            // Critically damped (ignoring over-damped case for now).
            SpringRuntime {
                m_zeta,
                w0: m_w0,
                wd: 0.0,
                a: 1.0,
                b: m_w0,
            }
        }
    }

    pub fn solve(&self, t: &f32) -> f32 {
        let progress = if self.m_zeta < 1.0 {
            // Under-damped
            libm::expf(-t * self.m_zeta * self.w0)
                * (self.a * libm::cosf(self.wd * t) + self.b * libm::sinf(self.wd * t))
        } else {
            // Critically damped
            (self.a + self.b * t) * libm::expf(-t * self.w0)
        };

        // Map range from [1..0] to [0..1].
        1.0 - progress
    }

    /// Seconds until the spring rests at its target, infinite for a spring without damping.
    pub fn get_duration(&self) -> f32 {
        if self.m_zeta <= 0.0 {
            f32::INFINITY
        } else if self.m_zeta < 1.0 {
            let amplitude = libm::hypotf(self.a, self.b);
            libm::logf(amplitude / REST_THRESHOLD) / (self.m_zeta * self.w0)
        } else {
            CRITICALLY_DAMPED_REST / self.w0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_rests_at_its_duration() {
        for (mass, stiffness, damping) in [
            (1.0, 180.0, 20.0),
            (1.85, 130.0, 16.0),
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
