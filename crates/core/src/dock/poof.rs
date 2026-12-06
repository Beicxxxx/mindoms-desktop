//! The removal "poof" (DK-30): a small cloud that bursts where an icon was dragged off the
//! Dock and fades out. Procedural and original: soft puffs drift outward and up while the
//! icon itself shrinks away. All lengths are in icon sizes, relative to the drop point.

/// One puff of the cloud at a moment of the animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puff {
    pub dx: f32,
    pub dy: f32,
    pub radius: f32,
    pub alpha: f32,
}

/// Fixed shape of the cloud: (angle in turns, distance factor, size factor). Uneven on
/// purpose so the cloud does not look like a ring.
const SHAPE: [(f32, f32, f32); 9] = [
    (0.02, 1.00, 1.00),
    (0.13, 0.80, 0.85),
    (0.24, 1.05, 0.95),
    (0.35, 0.75, 0.80),
    (0.47, 0.95, 1.05),
    (0.58, 0.85, 0.90),
    (0.69, 1.10, 0.85),
    (0.80, 0.70, 1.00),
    (0.91, 0.95, 0.90),
];

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// How much of the dragged icon is still drawn: (scale, opacity). It is gone by 25 %.
pub fn icon_at(t: f32) -> (f32, f32) {
    let k = (t / 0.25).clamp(0.0, 1.0);
    (1.0 - 0.4 * k, 1.0 - k)
}

/// The cloud at progress `t` (0 = drop, 1 = gone). Empty outside 0..1.
pub fn puffs_at(t: f32) -> Vec<Puff> {
    if !(0.0..1.0).contains(&t) {
        return Vec::new();
    }
    let spread = ease_out(t);
    // Fade in quickly, hold, then fade out.
    let alpha = if t < 0.12 {
        t / 0.12
    } else {
        (1.0 - (t - 0.12) / 0.88).powf(1.6)
    } * 0.9;
    // A central puff fills the middle early on.
    let mut v = vec![Puff {
        dx: 0.0,
        dy: -0.08 * spread,
        radius: 0.30 * (1.0 - 0.5 * t),
        alpha: alpha * (1.0 - t),
    }];
    for (turn, dist, size) in SHAPE {
        let a = turn * std::f32::consts::TAU;
        let d = (0.12 + 0.36 * spread) * dist;
        v.push(Puff {
            dx: a.cos() * d,
            dy: a.sin() * d - 0.15 * spread,
            radius: (0.16 + 0.14 * spread) * size,
            alpha,
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_small_and_ends_gone() {
        assert!(puffs_at(-0.1).is_empty());
        assert!(puffs_at(1.0).is_empty());
        let start = puffs_at(0.0);
        assert!(start.iter().all(|p| p.alpha == 0.0));
        let mid = puffs_at(0.5);
        let late = puffs_at(0.95);
        assert!(mid[1].alpha > late[1].alpha);
        assert!(late.iter().all(|p| p.alpha < 0.05));
        // The cloud spreads out over time.
        let reach = |v: &[Puff]| v.iter().map(|p| p.dx.hypot(p.dy)).fold(0.0, f32::max);
        assert!(reach(&mid) > reach(&start));
        // It stays within about one icon of the drop point.
        for t in [0.1, 0.4, 0.8, 0.99] {
            for p in puffs_at(t) {
                assert!(p.dx.hypot(p.dy) + p.radius < 1.0);
            }
        }
    }

    #[test]
    fn icon_shrinks_away() {
        assert_eq!(icon_at(0.0), (1.0, 1.0));
        assert_eq!(icon_at(0.25).1, 0.0);
        assert!(icon_at(0.1).0 < 1.0);
    }
}
