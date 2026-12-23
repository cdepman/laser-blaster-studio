//! Independent check of a plan: trace every beam back onto the case and see where it lands.
//!
//! The planner works from surface to mirrors. This works from mirrors to surface, so a
//! mistake in one shows up as a miss in the other. `Reality` lets the machine and the
//! case differ from what the plan assumed.

use crate::plan::{Plan, Strip};
use crate::profile::Profile;
use crate::scan::P2;
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Default)]
pub struct Reality {
    /// The case is this much wider than measured.
    pub diameter_error: f64,
    /// The rotary axis sits this far to the side of the lens centre.
    pub off_centre: f64,
    /// The rotary axis sits this much higher than assumed.
    pub height_error: f64,
    /// The case wobbles in the chuck by this much.
    pub runout: f64,
    /// Real motor steps per turn, if different.
    pub steps_per_turn: Option<f64>,
    /// Real beam pivot height, if different.
    pub beam_pivot: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub z: f64,
    pub theta: f64,
    /// Surface height relative to best focus.
    pub defocus: f64,
    /// Angle between the beam and straight-down-the-surface-normal.
    pub incidence: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub points: usize,
    pub misses: usize,
    pub max_error: f64,
    pub max_defocus: f64,
    pub max_incidence: f64,
    /// Widest gap or overlap where two neighbouring strips meet, the seam included.
    pub max_join: f64,
    /// Total length engraved.
    pub mark_length: f64,
    pub strips: usize,
    pub max_reach: f64,
}

pub struct Sim<'a> {
    plan: &'a Plan,
    real: Reality,
    shape: Profile,
}

impl<'a> Sim<'a> {
    pub fn new(plan: &'a Plan, real: Reality) -> Self {
        Self { shape: plan.profile.grown(real.diameter_error), plan, real }
    }

    pub fn land(&self, zone: usize, aim: P2, steps: i64) -> Option<Hit> {
        let r = &self.real;
        let turn = steps as f64 / r.steps_per_turn.unwrap_or(self.plan.machine.steps_per_turn as f64) * TAU;
        let (cy, ch) = (r.off_centre + r.runout * turn.sin(), r.height_error + r.runout * turn.cos());
        let focus = self.plan.zones[zone].focus;
        let d = r.beam_pivot.unwrap_or(self.plan.machine.beam_pivot);
        let at = |h: f64| {
            let k = (d - (h - focus)) / d;
            (aim.0 * k + self.plan.centre, aim.1 * k, h)
        };
        let clear = |h: f64| {
            let (z, y, h) = at(h);
            (y - cy).hypot(h - ch) - self.shape.radius(z)
        };
        let (mut hi, floor) = (self.shape.max_radius() + ch.abs() + cy.abs() + 0.5, ch);
        let mut lo = hi - 0.05;
        while clear(lo) > 0.0 {
            hi = lo;
            lo -= 0.05;
            if lo < floor {
                return None;
            }
        }
        for _ in 0..50 {
            let m = (hi + lo) / 2.0;
            if clear(m) > 0.0 {
                hi = m
            } else {
                lo = m
            }
        }
        let (z, y, h) = at(lo);
        if z < 0.0 || z > self.shape.length() {
            return None;
        }
        let phi = (y - cy).atan2(h - ch);
        // Beam direction against the outward normal of the surface.
        let (bx, by, bh) = (-aim.0, -aim.1, d);
        let sl = self.shape.slope(z);
        let dot = -sl * bx + phi.sin() * by + phi.cos() * bh;
        let cos = dot / ((1.0 + sl * sl).sqrt() * (bx * bx + by * by + bh * bh).sqrt());
        Some(Hit { z, theta: phi + turn, defocus: h - focus, incidence: cos.clamp(-1.0, 1.0).acos() })
    }

    fn miss_distance(&self, h: &Hit, z: f64, theta: f64) -> f64 {
        let dt = (h.theta - theta + PI).rem_euclid(TAU) - PI;
        (h.z - z).hypot(dt * self.shape.radius(z))
    }

    pub fn check_strips(&self, zone: usize, strips: &[Strip], rep: &mut Report) {
        for s in strips.iter().filter(|s| !s.marks.is_empty()) {
            rep.strips += 1;
            for m in &s.marks {
                for (aim, want) in m.path.iter().zip(&m.target) {
                    rep.points += 1;
                    rep.max_reach = rep.max_reach.max(aim.0.abs()).max(aim.1.abs());
                    match self.land(zone, *aim, s.steps) {
                        Some(h) => {
                            rep.max_error = rep.max_error.max(self.miss_distance(&h, want.0, want.1));
                            rep.max_defocus = rep.max_defocus.max(h.defocus.abs());
                            rep.max_incidence = rep.max_incidence.max(h.incidence);
                        }
                        None => rep.misses += 1,
                    }
                }
                rep.mark_length += m
                    .target
                    .windows(2)
                    .map(|w| {
                        let (ra, rb) = (self.plan.profile.radius(w[0].0), self.plan.profile.radius(w[1].0));
                        (w[1].0 - w[0].0).hypot(rb - ra).hypot((w[1].1 - w[0].1) * (ra + rb) / 2.0)
                    })
                    .sum::<f64>();
            }
        }
    }

    /// Aim at every strip edge from both sides and measure how far apart the beams land.
    pub fn check_joins(&self, zone: usize, pass: u32, rep: &mut Report) {
        let (p, zn) = (self.plan, &self.plan.zones[zone]);
        let (w, n) = (p.strip_angle(zone), zn.strips as i64);
        for i in 0..n {
            let edge = pass as f64 * TAU + p.strip_phase(zone, pass) + (i + 1) as f64 * w;
            let left = p.strip_steps(zone, pass, i);
            // After the last strip comes the first one again, engraved a full turn earlier.
            let (right, back) = if i + 1 == n { (p.strip_steps(zone, pass, 0), TAU) } else { (p.strip_steps(zone, pass, i + 1), 0.0) };
            for k in 0..=6 {
                let z = zn.z0 + (zn.z1 - zn.z0) * (0.001 + 0.998 * k as f64 / 6.0);
                let a = self.land(zone, p.aim(zone, z, edge, left), left);
                let b = self.land(zone, p.aim(zone, z, edge - back, right), right);
                match (a, b) {
                    (Some(a), Some(b)) => rep.max_join = rep.max_join.max(self.miss_distance(&a, b.z, b.theta)),
                    _ => rep.misses += 1,
                }
            }
        }
    }

    /// Check up to four passes. Fill traces repeat after that.
    pub fn run(&self) -> Report {
        let mut rep = Report::default();
        for zone in 0..self.plan.zones.len() {
            for pass in 0..self.plan.recipe.passes.min(4) {
                self.check_strips(zone, &self.plan.pass(zone, pass), &mut rep);
                self.check_joins(zone, pass, &mut rep);
            }
        }
        rep
    }
}
