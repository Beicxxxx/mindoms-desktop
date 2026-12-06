//! Magnification (DK-12) and time-based smoothing.

/// Scale factor of an icon whose centre is `distance` slots from the pointer.
/// `1 + (max − 1) · cos²(d / R · 90°)` inside radius `R`, 1 outside.
pub fn scale_at(distance: f32, radius: f32, max_scale: f32) -> f32 {
    let d = distance.abs();
    if radius <= 0.0 || d >= radius {
        return 1.0;
    }
    let c = (d / radius * std::f32::consts::FRAC_PI_2).cos();
    1.0 + (max_scale - 1.0) * c * c
}

/// Exponential approach toward a target, independent of frame rate.
///
/// `time_constant` is chosen so the value is within 5 % of the target after `settle` seconds
/// (three time constants): DK-12 asks for about 0.15 s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smoother {
    pub value: f32,
    time_constant: f32,
}

impl Smoother {
    pub fn new(value: f32, settle_seconds: f32) -> Self {
        Self {
            value,
            time_constant: (settle_seconds / 3.0).max(1e-4),
        }
    }

    /// Advance by `dt` seconds toward `target`. Returns whether the value is still moving.
    pub fn step(&mut self, target: f32, dt: f32) -> bool {
        let k = 1.0 - (-dt.max(0.0) / self.time_constant).exp();
        self.value += (target - self.value) * k;
        if (target - self.value).abs() < 1e-3 {
            self.value = target;
            false
        } else {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula() {
        assert!((scale_at(0.0, 3.0, 2.0) - 2.0).abs() < 1e-6);
        assert_eq!(scale_at(3.0, 3.0, 2.0), 1.0);
        assert_eq!(scale_at(-5.0, 3.0, 2.0), 1.0);
        // Continuous and monotonic between (DK-12b).
        let mut prev = scale_at(0.0, 3.0, 2.0);
        for i in 1..=300 {
            let s = scale_at(i as f32 * 0.01, 3.0, 2.0);
            assert!(s <= prev + 1e-6);
            assert!(prev - s < 0.01);
            prev = s;
        }
    }

    // DK-12a: settle time is the same at 60 Hz and 144 Hz.
    #[test]
    fn frame_rate_independent() {
        let settle = |hz: f32| {
            let mut s = Smoother::new(0.0, 0.15);
            let dt = 1.0 / hz;
            let mut t = 0.0;
            while s.value < 0.95 {
                s.step(1.0, dt);
                t += dt;
            }
            t
        };
        let a = settle(60.0);
        let b = settle(144.0);
        assert!((0.12..=0.2).contains(&a), "{a}");
        assert!((0.12..=0.2).contains(&b), "{b}");
        assert!((a - b).abs() < 0.02);
    }
}
