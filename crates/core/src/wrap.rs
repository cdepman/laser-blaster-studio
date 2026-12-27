//! Lay flat artwork around a turned object.
//!
//! The full height of the SVG is always one full turn, so the top edge meets the
//! bottom edge at every radius. Only the lengthwise fit differs between modes.

use crate::art::{Art, Line};
use crate::profile::Profile;
use crate::scan::{self, Region, P2};
use crate::Result;
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Shrink lengthwise along with the circumference: circles stay circles.
    Proportional,
    /// Keep lengths along the case true: shapes get narrower toward the neck.
    TrueLength,
}

#[derive(Debug, Clone)]
pub struct Wrap {
    pub z0: f64,
    pub z1: f64,
    pub fit: Fit,
    /// (z, distance along the surface, proportional coordinate)
    table: Vec<(f64, f64, f64)>,
    r0: f64,
}

impl Wrap {
    pub fn new(p: &Profile, z0: f64, z1: f64, fit: Fit) -> Result<Self> {
        if !(z0 >= 0.0 && z1 > z0 && z1 <= p.length() + 1e-9) {
            return Err(format!("artwork zone {z0} to {z1} mm does not fit on a {:.1} mm object", p.length()).into());
        }
        let n = ((z1 - z0) / 0.02).ceil() as usize;
        let mut zs: Vec<f64> = (0..=n).map(|i| z0 + (z1 - z0) * i as f64 / n as f64).collect();
        zs.extend(p.points().iter().map(|q| q.0).filter(|z| *z > z0 && *z < z1));
        zs.sort_by(f64::total_cmp);
        let mut table = vec![(z0, 0.0, 0.0)];
        for w in zs.windows(2) {
            let (ra, rb) = (p.radius(w[0]), p.radius(w[1]));
            let ds = (w[1] - w[0]).hypot(rb - ra);
            let l = table[table.len() - 1];
            table.push((w[1], l.1 + ds, l.2 + ds / ((ra + rb) / 2.0)));
        }
        Ok(Self { z0, z1, fit, table, r0: p.radius(z0) })
    }

    pub fn surface_length(&self) -> f64 {
        self.table[self.table.len() - 1].1
    }

    /// Flat page size in mm (length, height), true to size at the head end.
    pub fn page(&self) -> (f64, f64) {
        let last = self.table[self.table.len() - 1];
        let w = match self.fit {
            Fit::Proportional => last.2 * self.r0,
            Fit::TrueLength => last.1,
        };
        (w, TAU * self.r0)
    }

    fn lookup(&self, key: fn(&(f64, f64, f64)) -> f64, v: f64, get: fn(&(f64, f64, f64)) -> f64) -> f64 {
        let i = self.table.partition_point(|t| key(t) < v).clamp(1, self.table.len() - 1);
        let (a, b) = (&self.table[i - 1], &self.table[i]);
        let f = if key(b) > key(a) { (v - key(a)) / (key(b) - key(a)) } else { 0.0 };
        get(a) + f * (get(b) - get(a))
    }

    /// Fraction along the page to distance along the surface.
    pub fn s_of_page(&self, f: f64) -> f64 {
        let last = self.table[self.table.len() - 1];
        match self.fit {
            Fit::TrueLength => f * last.1,
            Fit::Proportional => self.lookup(|t| t.2, f * last.2, |t| t.1),
        }
    }

    pub fn z_of_s(&self, s: f64) -> f64 {
        self.lookup(|t| t.1, s, |t| t.0)
    }

    pub fn s_of_z(&self, z: f64) -> f64 {
        self.lookup(|t| t.0, z, |t| t.1)
    }

    /// Where along the page (0 to 1) a position on the object falls.
    pub fn page_of_z(&self, z: f64) -> f64 {
        let last = self.table[self.table.len() - 1];
        match self.fit {
            Fit::TrueLength => self.s_of_z(z) / last.1,
            Fit::Proportional => self.lookup(|t| t.0, z, |t| t.2) / last.2,
        }
    }

    /// Artwork in surface coordinates: (distance along the surface, angle).
    pub fn apply(&self, art: &Art) -> Wrapped {
        let (w, h) = (art.width, art.height);
        let step = w / (self.page().0 / 0.2).max(1.0);
        let put = |p: P2| (self.s_of_page((p.0 / w).clamp(0.0, 1.0)), p.1 / h * TAU);
        // Points along a segment, always including where it crosses either end of the page.
        // Off the page only the ends matter: they collapse onto the page edge.
        let along = |a: P2, b: P2| -> Vec<P2> {
            let d = b.0 - a.0;
            let mut cuts = vec![1.0];
            if d != 0.0 {
                let (t0, t1) = (-a.0 / d, (w - a.0) / d);
                let (lo, hi) = (t0.min(t1).clamp(0.0, 1.0), t0.max(t1).clamp(0.0, 1.0));
                let n = ((hi - lo) * d.abs() / step).ceil().max(1.0) as usize;
                cuts.extend((0..=n).map(|i| lo + (hi - lo) * i as f64 / n as f64));
                cuts.sort_by(f64::total_cmp);
                cuts.dedup();
            }
            cuts.into_iter().filter(|t| *t > 0.0).map(|t| (a.0 + t * d, a.1 + t * (b.1 - a.1))).collect()
        };
        let outline = |c: &Vec<P2>| -> Vec<P2> {
            let rest = c.windows(2).flat_map(|s| along(s[0], s[1]));
            std::iter::once(c[0]).chain(rest).map(put).collect()
        };
        // Lines are cut off at the page ends, which can leave several pieces.
        let on = |x: f64| (-1e-9 * w..=w * (1.0 + 1e-9)).contains(&x);
        let trace = |l: &Line| -> Vec<Line> {
            let mut out: Vec<Vec<P2>> = vec![vec![]];
            let mut last = l.path[0];
            for s in l.path.windows(2) {
                for q in along(s[0], s[1]) {
                    if on((last.0 + q.0) / 2.0) {
                        let piece = out.last_mut().expect("starts with one piece");
                        if piece.is_empty() {
                            piece.push(put(last));
                        }
                        piece.push(put(q));
                    } else if out.last().is_some_and(|p| !p.is_empty()) {
                        out.push(vec![]);
                    }
                    last = q;
                }
            }
            out.retain(|p| p.len() > 1);
            out.into_iter().map(|path| Line { path, after: l.after }).collect()
        };
        Wrapped {
            regions: art
                .regions
                .iter()
                .map(|r| Region { contours: r.contours.iter().map(outline).collect(), ..r.clone() })
                .collect(),
            lines: art.lines.iter().flat_map(trace).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Wrapped {
    pub regions: Vec<Region>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone)]
pub struct Seam {
    /// Length of the seam where one side is engraved and the other is not.
    pub filled_mismatch: f64,
    /// Largest jump between lines that reach the seam from each side.
    pub line_jump: f64,
    /// Lines that reach the seam with nothing opposite.
    pub loose_ends: usize,
}

impl Seam {
    pub fn is_clean(&self) -> bool {
        self.filled_mismatch < 0.1 && self.line_jump < 0.05 && self.loose_ends == 0
    }
}

impl Wrapped {
    /// Compare the artwork on either side of the seam.
    pub fn seam(&self) -> Seam {
        let flip = |r: &Region| Region {
            contours: r.contours.iter().map(|c| c.iter().map(|p| (p.1, p.0)).collect()).collect(),
            ..r.clone()
        };
        let turned: Vec<Region> = self.regions.iter().map(flip).collect();
        let e = 1e-4;
        let index = scan::Index::new(&turned, 0.0, TAU);
        let filled_mismatch = scan::difference_length(&index.coverage(e), &index.coverage(TAU - e));

        let ends = |at: f64| -> Vec<f64> {
            let mut v: Vec<f64> = self
                .lines
                .iter()
                .flat_map(|l| l.path.windows(2))
                .filter(|w| (w[0].1 <= at) != (w[1].1 <= at))
                .map(|w| w[0].0 + (at - w[0].1) / (w[1].1 - w[0].1) * (w[1].0 - w[0].0))
                .collect();
            v.sort_by(f64::total_cmp);
            v
        };
        let (a, b) = (ends(e), ends(TAU - e));
        let (mut line_jump, mut loose_ends) = (0f64, 0);
        for (from, to) in [(&a, &b), (&b, &a)] {
            for x in from {
                match to.iter().map(|y| (x - y).abs()).min_by(f64::total_cmp) {
                    Some(d) if d < 1.0 => line_jump = line_jump.max(d),
                    _ => loose_ends += 1,
                }
            }
        }
        Seam { filled_mismatch, line_jump, loose_ends }
    }
}
