//! Turn wrapped artwork into rotary moves and mirror paths.
//!
//! A job is split three ways: focus zones along the case, passes for depth, and
//! narrow strips around the case with one rotary move each. Strip edges shift on
//! every pass so the joins never stack into a visible ridge.

use crate::art::Line;
use crate::profile::Profile;
use crate::scan::{Index, P2};
use crate::wrap::{Wrap, Wrapped};
use crate::Result;
use std::f64::consts::TAU;

#[derive(Debug, Clone)]
pub struct Machine {
    /// Height of the point the beam appears to swing from, above the focal plane.
    /// Placeholder until measured on the machine.
    pub beam_pivot: f64,
    /// Side of the square the lens can reach.
    pub field: f64,
    /// Rotary motor steps in one turn. Placeholder until the R5 is tested.
    pub steps_per_turn: u32,
}

impl Default for Machine {
    fn default() -> Self {
        Self { beam_pivot: 210.0, field: 150.0, steps_per_turn: 12_800 }
    }
}

#[derive(Debug, Clone)]
pub struct Recipe {
    /// Width of a single beam trace.
    pub spot: f64,
    /// Gap between neighbouring fill traces.
    pub spacing: f64,
    /// Widest strip engraved between rotary moves.
    pub strip: f64,
    /// How far the surface may sit above or below best focus.
    pub focus_range: f64,
    pub passes: u32,
}

impl Default for Recipe {
    fn default() -> Self {
        Self { spot: 0.05, spacing: 0.03, strip: 1.0, focus_range: 1.1, passes: 1 }
    }
}

/// A stretch of the case engraved at one lens height.
#[derive(Debug, Clone)]
pub struct Zone {
    pub z0: f64,
    pub z1: f64,
    /// Best-focus height above the rotary axis.
    pub focus: f64,
    pub strips: usize,
}

#[derive(Debug, Clone)]
pub struct Mark {
    /// Mirror path on the focal plane: (along the case, across it), from the lens centre.
    pub path: Vec<P2>,
    /// Where each point is meant to land: (z, theta).
    pub target: Vec<P2>,
}

#[derive(Debug, Clone)]
pub struct Strip {
    /// Rotary position in motor steps from the start.
    pub steps: i64,
    pub marks: Vec<Mark>,
}

pub struct Plan {
    pub profile: Profile,
    pub machine: Machine,
    pub recipe: Recipe,
    pub zones: Vec<Zone>,
    /// Position on the case under the lens centre.
    pub centre: f64,
    wrap: Wrap,
    index: Index,
    lines: Vec<Line>,
}

impl Plan {
    pub fn new(profile: &Profile, wrap: &Wrap, art: &Wrapped, machine: Machine, recipe: Recipe) -> Result<Self> {
        let r = &recipe;
        for (what, v) in [
            ("spot", r.spot),
            ("spacing", r.spacing),
            ("strip width", r.strip),
            ("focus range", r.focus_range),
            ("beam pivot", machine.beam_pivot),
            ("field", machine.field),
        ] {
            if !(v > 0.0 && v.is_finite()) {
                return Err(format!("{what} must be greater than zero").into());
            }
        }
        if r.passes == 0 || machine.steps_per_turn == 0 {
            return Err("passes and steps per turn must be at least 1".into());
        }
        if machine.beam_pivot <= r.focus_range {
            return Err("the beam pivot must be higher than the focus range".into());
        }
        let (rmin, _) = profile.radius_range(wrap.z0, wrap.z1);
        if r.strip > rmin {
            return Err(format!("a {} mm strip is too wide for a {rmin:.1} mm radius", r.strip).into());
        }
        if wrap.z1 - wrap.z0 > machine.field {
            return Err("the artwork is longer than the lens can reach".into());
        }
        let zones = zones(profile, wrap.z0, wrap.z1, &recipe)?;
        Ok(Self {
            centre: (wrap.z0 + wrap.z1) / 2.0,
            profile: profile.clone(),
            zones,
            wrap: wrap.clone(),
            index: Index::new(&art.regions, 0.0, wrap.surface_length()),
            lines: art.lines.clone(),
            machine,
            recipe,
        })
    }

    pub fn strip_angle(&self, zone: usize) -> f64 {
        TAU / self.zones[zone].strips as f64
    }

    /// Angle where strip 0 begins on a given pass.
    pub fn strip_phase(&self, zone: usize, pass: u32) -> f64 {
        (pass as f64 * 0.618_033_988_75).fract() * self.strip_angle(zone)
    }

    /// Nearest whole motor step to the middle of a strip.
    pub fn strip_steps(&self, zone: usize, pass: u32, strip: i64) -> i64 {
        let mid = self.strip_phase(zone, pass) + (strip as f64 + 0.5) * self.strip_angle(zone);
        ((pass as f64 + mid / TAU) * self.machine.steps_per_turn as f64).round() as i64
    }

    pub fn turn_of(&self, steps: i64) -> f64 {
        steps as f64 / self.machine.steps_per_turn as f64 * TAU
    }

    /// Mirror position that puts the beam on a surface point, allowing for its height:
    /// the beam arrives tilted, so a point above the focal plane needs a wider swing.
    pub fn aim(&self, zone: usize, z: f64, theta: f64, steps: i64) -> P2 {
        let phi = theta - self.turn_of(steps);
        let r = self.profile.radius(z);
        let d = self.machine.beam_pivot;
        let k = d / (d - (r * phi.cos() - self.zones[zone].focus));
        ((z - self.centre) * k, r * phi.sin() * k)
    }

    /// Everything engraved in one pass over one focus zone.
    pub fn pass(&self, zone: usize, pass: u32) -> Vec<Strip> {
        let (zn, w, phase) = (&self.zones[zone], self.strip_angle(zone), self.strip_phase(zone, pass));
        let mut strips: Vec<Strip> = (0..zn.strips)
            .map(|i| Strip { steps: self.strip_steps(zone, pass, i as i64), marks: vec![] })
            .collect();
        let mut put = |theta_mid: f64, target: Vec<P2>| {
            let i = ((theta_mid - phase) / w).floor() as i64;
            let n = zn.strips as i64;
            let shift = (pass as i64 - i.div_euclid(n)) as f64 * TAU;
            let s = &mut strips[i.rem_euclid(n) as usize];
            let steps = s.steps;
            let path = target.iter().map(|p| self.aim(zone, p.0, p.1 + shift, steps)).collect();
            s.marks.push(Mark { path, target });
        };

        // Fill traces run around the case, so their spacing is true at every radius.
        // Later passes land between earlier ones.
        let (s0, s1) = (self.wrap.s_of_z(zn.z0), self.wrap.s_of_z(zn.z1));
        let nudge = [0.0, 0.5, 0.25, 0.75][pass as usize % 4];
        let first = (s0 / self.recipe.spacing - nudge).ceil().max(0.0) as usize;
        for k in first.. {
            let s = (k as f64 + nudge) * self.recipe.spacing;
            if s >= s1 {
                break;
            }
            let z = self.wrap.z_of_s(s);
            let r = self.profile.radius(z);
            let inset = self.recipe.spot / 2.0 / r;
            for (a, b) in self.index.coverage(s) {
                // Pull in by half a beam at real edges only. Fill that runs through the
                // seam continues on the other side, so it must reach the page edge.
                let a = if a > 0.0 { a + inset } else { 0.0 };
                let b = if b < TAU { b - inset } else { TAU };
                let mut t = a;
                while t < b {
                    let edge = phase + (((t - phase) / w + 1e-9).floor() + 1.0) * w;
                    let e = edge.min(b);
                    let n = ((e - t) * r / 0.2).ceil().max(1.0) as usize;
                    let mut pts: Vec<P2> = (0..=n).map(|i| (z, t + (e - t) * i as f64 / n as f64)).collect();
                    if k % 2 == 1 {
                        pts.reverse();
                    }
                    put((t + e) / 2.0, pts);
                    t = e;
                }
            }
        }

        for line in &self.lines {
            let mut run: (i64, Vec<P2>) = (i64::MIN, vec![]);
            let mut flush = |run: &mut (i64, Vec<P2>)| {
                if run.1.len() > 1 {
                    let mid = phase + (run.0 as f64 + 0.5) * w;
                    put(mid, std::mem::take(&mut run.1));
                }
                run.1.clear();
            };
            let masked = line.after < self.index.len();
            let step = if masked { 0.05 } else { 0.2 };
            for seg in line.path.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let at = |t: f64| (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                // Keep to this zone and to one turn, as the fill does: anything past the
                // top or bottom edge would land on artwork from the other side.
                let mut keep = (0.0f64, 1.0f64);
                for (from, to, lo, hi) in [(a.0, b.0, s0, s1), (a.1, b.1, 0.0, TAU)] {
                    if from == to {
                        if from < lo || from > hi {
                            keep.1 = -1.0;
                        }
                    } else {
                        let (t0, t1) = ((lo - from) / (to - from), (hi - from) / (to - from));
                        keep = (keep.0.max(t0.min(t1)), keep.1.min(t0.max(t1)));
                    }
                }
                if keep.1 <= keep.0 {
                    flush(&mut run);
                    continue;
                }
                let (c, d) = (at(keep.0), at(keep.1));
                let n = ((d.0 - c.0).hypot((d.1 - c.1) * zn.focus) / step).ceil().max(1.0);
                let mut cuts: Vec<f64> = (0..=n as usize).map(|i| keep.0 + (keep.1 - keep.0) * i as f64 / n).collect();
                if a.1 != b.1 {
                    let (lo, hi) = ((c.1.min(d.1) - phase) / w, (c.1.max(d.1) - phase) / w);
                    cuts.extend((lo.ceil() as i64..=hi.floor() as i64).map(|i| (phase + i as f64 * w - a.1) / (b.1 - a.1)));
                }
                if keep.0 > 0.0 {
                    flush(&mut run);
                }
                cuts.retain(|t| (keep.0..=keep.1).contains(t));
                cuts.sort_by(f64::total_cmp);
                for c in cuts.windows(2).filter(|c| c[1] - c[0] > 1e-9) {
                    let m = at((c[0] + c[1]) / 2.0);
                    if masked && self.index.cleared(m, line.after) {
                        flush(&mut run);
                        continue;
                    }
                    let key = ((m.1 - phase) / w).floor() as i64;
                    if key != run.0 {
                        flush(&mut run);
                        run.0 = key;
                    }
                    let q = |p: P2| (self.wrap.z_of_s(p.0), p.1);
                    if run.1.is_empty() {
                        run.1.push(q(at(c[0])));
                    }
                    run.1.push(q(at(c[1])));
                }
            }
            flush(&mut run);
        }
        strips
    }
}

/// Split the case into as few lens heights as focus allows, preferring its real corners.
fn zones(p: &Profile, z0: f64, z1: f64, recipe: &Recipe) -> Result<Vec<Zone>> {
    let (rmin, _) = p.radius_range(z0, z1);
    let sag = |r: f64| r * (1.0 - (recipe.strip / 2.0 / r).cos());
    let room = 2.0 * recipe.focus_range;
    let span = |a: f64, b: f64| {
        let (lo, hi) = p.radius_range(a, b);
        hi - lo + sag(lo)
    };
    if sag(rmin) >= room / 2.0 {
        return Err(format!("strips this wide cannot stay in focus on a {rmin:.1} mm radius").into());
    }
    let mut stops = vec![z0];
    for w in p.points().windows(2) {
        let (a, b) = (w[0].0.max(z0), w[1].0.min(z1));
        if b - a > 1e-9 {
            // A single slope too tall for one setting is divided evenly.
            let (lo, hi) = p.radius_range(a, b);
            let n = ((hi - lo) / (room - sag(lo))).ceil().max(1.0) as usize;
            stops.extend((1..=n).map(|i| a + (b - a) * i as f64 / n as f64));
        }
    }
    let mut out: Vec<(f64, f64)> = vec![];
    for w in stops.windows(2) {
        match out.last_mut() {
            Some(l) if span(l.0, w[1]) <= room + 1e-9 => l.1 = w[1],
            _ => out.push((w[0], w[1])),
        }
    }
    Ok(out
        .into_iter()
        .map(|(a, b)| {
            let (lo, hi) = p.radius_range(a, b);
            Zone { z0: a, z1: b, focus: (hi + lo - sag(lo)) / 2.0, strips: (TAU * hi / recipe.strip).ceil() as usize }
        })
        .collect())
}
