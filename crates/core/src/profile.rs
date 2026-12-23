//! The outline of a turned object: radius as a function of distance from the head.

use crate::Result;

#[derive(Debug, Clone)]
pub struct Profile {
    pub name: String,
    /// (z, r), z rising from 0.
    pts: Vec<(f64, f64)>,
    /// Thin walls worth warning about: (z from, z to, wall thickness).
    pub walls: Vec<(f64, f64, f64)>,
}

impl Profile {
    pub fn new(name: impl Into<String>, pts: Vec<(f64, f64)>) -> Result<Self> {
        if pts.len() < 2 {
            return Err("an outline needs at least two points".into());
        }
        if pts.iter().any(|p| !p.0.is_finite() || !p.1.is_finite() || p.1 <= 0.0) {
            return Err("every radius in an outline must be a positive number".into());
        }
        if pts[0].0 != 0.0 || pts.windows(2).any(|w| w[1].0 <= w[0].0) {
            return Err("outline points must start at 0 and run from the head to the mouth without repeats".into());
        }
        Ok(Self { name: name.into(), pts, walls: vec![] })
    }

    /// .50 BMG from the CIP drawing (maximum cartridge dimensions).
    /// The extractor groove is simplified; artwork never goes there.
    /// Neck wall: (14.22 neck - 12.98 bullet) / 2.
    pub fn bmg50() -> Self {
        let pts = vec![
            (0.0, 10.21),
            (2.26, 10.21),
            (2.27, 8.635),
            (5.6, 8.635),
            (6.23, 10.21),
            (76.34, 9.07),
            (83.30, 7.11),
            (99.31, 7.11),
        ];
        let mut p = Self::new(".50 BMG", pts).expect("built-in outline is valid");
        p.walls.push((83.30, 99.31, 0.62));
        p
    }

    /// Re-fit the built-in case to caliper readings of the one in your hand.
    pub fn bmg50_measured(base_d: f64, shoulder_d: f64, neck_d: f64, length: f64) -> Result<Self> {
        let limits = [
            ("base", base_d, 20.42),
            ("shoulder", shoulder_d, 18.14),
            ("neck", neck_d, 14.22),
            ("length", length, 99.31),
        ];
        for (what, got, nominal) in limits {
            if !((got - nominal).abs() <= 1.0) {
                return Err(format!(
                    "{what} of {got} mm is more than 1 mm from the drawing's {nominal} mm; check the reading"
                )
                .into());
            }
        }
        let mut p = Self::bmg50();
        p.name = ".50 BMG, measured".into();
        p.pts[0].1 = base_d / 2.0;
        p.pts[1].1 = base_d / 2.0;
        p.pts[4].1 = base_d / 2.0;
        p.pts[5].1 = shoulder_d / 2.0;
        p.pts[6].1 = neck_d / 2.0;
        p.pts[7] = (length, neck_d / 2.0);
        p.walls[0].1 = length;
        Ok(p)
    }

    pub fn points(&self) -> &[(f64, f64)] {
        &self.pts
    }

    pub fn length(&self) -> f64 {
        self.pts[self.pts.len() - 1].0
    }

    pub fn radius(&self, z: f64) -> f64 {
        let i = self.pts.partition_point(|p| p.0 < z);
        if i == 0 {
            return self.pts[0].1;
        }
        if i == self.pts.len() {
            return self.pts[i - 1].1;
        }
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        a.1 + (b.1 - a.1) * (z - a.0) / (b.0 - a.0)
    }

    /// dr/dz just after `z`.
    pub fn slope(&self, z: f64) -> f64 {
        let i = self.pts.partition_point(|p| p.0 <= z).clamp(1, self.pts.len() - 1);
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        (b.1 - a.1) / (b.0 - a.0)
    }

    /// (min, max) radius between two positions, corners included.
    pub fn radius_range(&self, z0: f64, z1: f64) -> (f64, f64) {
        let ends = [self.radius(z0), self.radius(z1)];
        let mid = self.pts.iter().filter(|p| p.0 > z0 && p.0 < z1).map(|p| p.1);
        ends.into_iter()
            .chain(mid)
            .fold((f64::MAX, f64::MIN), |(lo, hi), r| (lo.min(r), hi.max(r)))
    }

    pub fn max_radius(&self) -> f64 {
        self.pts.iter().map(|p| p.1).fold(0.0, f64::max)
    }

    /// Same outline with every diameter changed by `delta` mm.
    pub fn grown(&self, delta: f64) -> Self {
        let mut p = self.clone();
        p.pts.iter_mut().for_each(|q| q.1 = (q.1 + delta / 2.0).max(1e-3));
        p
    }
}
