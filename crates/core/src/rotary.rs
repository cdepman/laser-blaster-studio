//! A whole casing job on the rotary, in order and with times: every turn, every strip, and the stop to
//! change the lens height. Only a plan to look at. Nothing here can reach the laser.

use crate::casing::{Casing, Layout};
use crate::flat;
use crate::plan::{Machine, Plan, Recipe, Strip};
use crate::profile::Profile;
use crate::sim::{Reality, Report, Sim};
use crate::wrap::Wrap;
use crate::Result;
use std::f64::consts::TAU;

/// How well a person can read a line against a mark, mm.
const READING: f64 = 0.3;
/// Stepper motors have 200 full steps, and drivers split those evenly.
const FULL_STEPS: f64 = 200.0;
/// The board takes a position as 31 bits and a direction.
const FARTHEST: i64 = i32::MAX as i64;
pub const MOST_PASSES: u32 = 100;

/// Calipers on the case in your hand, mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub base: f64,
    pub shoulder: f64,
    pub neck: f64,
    pub length: f64,
}

/// A line that came back onto itself, with these steps per turn and after this many turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loop {
    pub steps: u32,
    pub turns: u32,
}

/// What has been measured on the real machine. Nothing is, to begin with.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Setup {
    pub steps_per_turn: Option<u32>,
    pub looped: Option<Loop>,
    /// The rotary turns the other way than the plan does.
    pub reversed: Option<bool>,
    pub beam_pivot: Option<f64>,
    pub size: Option<Size>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Steps,
    Loop,
    Way,
    Pivot,
    Size,
}

impl Setup {
    /// What still has to be measured before a job of this many turns may ever be engraved.
    pub fn missing(&self, turns: u32) -> Vec<Missing> {
        let looped = self.looped.is_some_and(|l| Some(l.steps) == self.steps_per_turn && l.turns >= turns);
        [
            (self.steps_per_turn.is_some(), Missing::Steps),
            (looped, Missing::Loop),
            (self.reversed.is_some(), Missing::Way),
            (self.beam_pivot.is_some(), Missing::Pivot),
            (self.size.is_some(), Missing::Size),
        ]
        .into_iter()
        .filter(|m| !m.0)
        .map(|m| m.1)
        .collect()
    }

    /// Measured numbers, and assumed ones where there are none.
    fn machine(&self) -> Result<Machine> {
        let d = Machine::default();
        let m = Machine { steps_per_turn: self.steps_per_turn.unwrap_or(d.steps_per_turn), beam_pivot: self.beam_pivot.unwrap_or(d.beam_pivot), ..d };
        if !(200..=1_000_000).contains(&m.steps_per_turn) {
            return Err("steps per turn must be from 200 to 1,000,000".into());
        }
        if !(100.0..=500.0).contains(&m.beam_pivot) {
            return Err("the beam pivot must be from 100 to 500 mm".into());
        }
        Ok(m)
    }

    fn profile(&self) -> Result<Profile> {
        self.size.map_or_else(|| Ok(Profile::bmg50()), |s| Profile::bmg50_measured(s.base, s.shoulder, s.neck, s.length))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steps {
    pub measured: f64,
    /// The reading alone can be off by this many steps.
    pub error: f64,
    /// The round count that is close by, if the reading is good enough to tell. More turns make it better.
    pub likely: Option<u32>,
}

/// Steps per turn from a line of red light and a mark on a round part. The rotary was sent `sent` steps. The mark came
/// past the line `turns` times, and stopped `past` mm beyond it, or short of it if less than 0.
pub fn steps_per_turn(sent: u32, turns: u32, past: f64, diameter: f64) -> Result<Steps> {
    let around = diameter * std::f64::consts::PI;
    if sent == 0 || !(diameter > 1.0 && diameter.is_finite()) || !(past.abs() <= around / 2.0) {
        return Err("these numbers don't describe a turn".into());
    }
    let turned = turns as f64 + past / around;
    if turned < 0.5 {
        return Err("send enough steps for at least one turn".into());
    }
    let measured = sent as f64 / turned;
    let error = measured * READING / around / turned;
    let near = (measured / FULL_STEPS).round() * FULL_STEPS;
    // A loose reading would be near some round number whatever the motor is.
    let alone = (FULL_STEPS..=1e6).contains(&near) && error <= FULL_STEPS / 10.0 && (measured - near).abs() <= error;
    Ok(Steps { measured, error, likely: alone.then_some(near as u32) })
}

/// The beam pivot from one shape of red light, drawn at the height of best focus and again on a block `block` mm thick.
/// It gets smaller there. Returns the pivot and how far off the readings can make it, mm.
pub fn beam_pivot(block: f64, low: f64, high: f64) -> Result<(f64, f64)> {
    if !(block > 0.0 && high > 0.0 && low > high && low.is_finite()) {
        return Err("the shape must be smaller on the block than below it".into());
    }
    let d = block * low / (low - high);
    Ok((d, d * READING / (low - high)))
}

/// Length of the line that is drawn to find the beam pivot, mm.
pub const RULER: f64 = 100.0;

/// What the red light draws while measuring, in mm right and away from the lens centre. The head is to the left, and the lens
/// is at its focus height over the top of the body.
pub struct Shapes {
    /// Along the top of the case.
    pub line: Vec<Vec<(f64, f64)>>,
    /// The same, and where the light grazes both sides of the case.
    pub outline: Vec<Vec<(f64, f64)>>,
    /// `RULER` long, with a tick at each end.
    pub ruler: Vec<Vec<(f64, f64)>>,
}

impl Setup {
    pub fn shapes(&self) -> Result<Shapes> {
        let (p, d) = (self.profile()?, self.machine()?.beam_pivot);
        let mid = p.length() / 2.0;
        // The top of the body, halfway along.
        let focus = p.radius(mid);
        let edge = |side: f64| -> Vec<(f64, f64)> {
            p.points().iter().map(|&(z, r)| {
                // A line from the pivot that just touches a circle of radius r around the axis.
                let sin = r / (d + focus);
                ((z - mid) * d / (d + focus - r * sin), side * d * (sin / (1.0 - sin * sin).sqrt()))
            }).collect()
        };
        let line = vec![(-40.0, 0.0), (40.0, 0.0)];
        let h = RULER / 2.0;
        Ok(Shapes {
            outline: vec![line.clone(), edge(1.0), edge(-1.0)],
            line: vec![line],
            ruler: vec![vec![(-h, -4.0), (-h, 4.0)], vec![(-h, 0.0), (h, 0.0)], vec![(h, 4.0), (h, -4.0)]],
        })
    }
}

/// Speeds of the rotary's motor, in steps. The board's own defaults in ComMarker's EZCAD files.
#[derive(Debug, Clone, Copy)]
pub struct Motor {
    pub slowest: f64,
    pub fastest: f64,
    /// Seconds from one to the other.
    pub ramp: f64,
}

impl Default for Motor {
    fn default() -> Self {
        Self { slowest: 100.0, fastest: 5000.0, ramp: 0.1 }
    }
}

impl Motor {
    /// Speeds up, runs, and slows down.
    pub fn seconds(&self, steps: i64) -> f64 {
        let (n, a) = (steps.unsigned_abs() as f64, (self.fastest - self.slowest) / self.ramp);
        let ramps = (self.slowest + self.fastest) * self.ramp;
        if n >= ramps {
            return 2.0 * self.ramp + (n - ramps) / self.fastest;
        }
        // Never gets to full speed.
        2.0 * ((self.slowest * self.slowest + a * n).sqrt() - self.slowest) / a
    }
}

/// How long the rest takes. Guesses until a real job is timed.
const TRAVEL: f64 = 4000.0;
/// For each line: the mirrors settle, and the beam goes on and off.
const LINE: f64 = 0.0004;
/// For each turn of the rotary: the case comes to rest, and the board starts its next list.
const REST: f64 = 0.08;

/// One turn of the rotary and the strip engraved after it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub zone: usize,
    pub pass: u32,
    pub strip: usize,
    /// Where the rotary goes, in steps from the start. Only ever forward.
    pub steps: i64,
    /// Seconds from the start: the turn begins, the beam starts, the beam is done.
    pub turn: f64,
    pub fire: f64,
    pub end: f64,
}

/// Everything engraved at one lens height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    pub z0: f64,
    pub z1: f64,
    pub strips: usize,
    /// How far the lens goes down before it, mm. The job stops there until a person says it is done.
    pub lower: f64,
    pub start: f64,
    pub end: f64,
}

/// Where the job waits for a person. Nothing turns or burns until they go on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// Seconds from the start, without the stops themselves.
    pub at: f64,
    pub zone: usize,
    /// How far to lower the lens, mm. 0 is a stop to clean the case.
    pub lower: f64,
}

/// How long a stop takes, in seconds. A guess.
pub const STOP: f64 = 60.0;

/// What the machine is doing at some moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    pub zone: usize,
    pub pass: u32,
    pub strip: usize,
    /// How much of the strip is done, from 0 to 1.
    pub part: f64,
    /// Turns since the start.
    pub turned: f64,
    pub is_turning: bool,
}

pub struct Run {
    pub plan: Plan,
    pub wrap: Wrap,
    pub stages: Vec<Stage>,
    pub cuts: Vec<Cut>,
    pub stops: Vec<Stop>,
    /// Without the stops.
    pub seconds: f64,
    /// Turns the rotary makes for the longest part between two stops, and in all.
    pub turns: u32,
    /// Traced back from the mirrors to the case.
    pub check: Report,
    pub missing: Vec<Missing>,
    /// Of the parts of the time: beam on, turning.
    pub burning: f64,
    pub turning: f64,
}

/// Seconds to engrave a strip, and of those with the beam on.
fn time(s: &Strip, speed: f64) -> (f64, f64) {
    let far = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
    let (mut t, mut on, mut at) = (0.0, 0.0, None);
    for m in &s.marks {
        let long = m.path.windows(2).map(|w| far(w[0], w[1])).sum::<f64>() / speed;
        t += at.map_or(0.0, |a| far(a, m.path[0])) / TRAVEL + LINE + long;
        on += long;
        at = m.path.last().copied();
    }
    (t, on)
}

impl Run {
    /// Stops to clean the case each time `clean` passes are done and more follow on the same part. 0 never does.
    pub fn new(svg: &str, layout: &Layout, setup: &Setup, passes: u32, clean: u32) -> Result<Self> {
        if !(1..=MOST_PASSES).contains(&passes) {
            return Err(format!("passes must be from 1 to {MOST_PASSES}").into());
        }
        let brass = flat::material("brass")?;
        let c = Casing::on(setup.profile()?, svg, layout)?;
        let recipe = Recipe { spot: brass.spot, spacing: brass.recipe.pitch, passes, ..Default::default() };
        let plan = Plan::new(&c.profile, &c.wrap, &c.wrapped, setup.machine()?, recipe)?;
        let (spt, motor) = (plan.machine.steps_per_turn as i64, Motor::default());
        // A little more than a turn for each pass, because the strips shift. Whole turns, so that the next part lines up.
        let each = passes as i64 + 1;
        let turns = each * plan.zones.len() as i64;
        if turns * spt > FARTHEST {
            return Err("that is more turning than the board can count. Use fewer passes".into());
        }

        let (mut cuts, mut stages, mut stops, mut check) = (vec![], vec![], vec![], Report::default());
        let (mut t, mut at, mut burning, mut turning) = (0.0, 0, 0.0, 0.0);
        let sim = Sim::new(&plan, Reality::default());
        for (zone, z) in plan.zones.iter().enumerate() {
            let start = t;
            let lower = if zone > 0 { plan.zones[zone - 1].focus - z.focus } else { 0.0 };
            if zone > 0 {
                stops.push(Stop { at: start, zone, lower });
            }
            // The lines are the same again every four passes. Only where the strips begin changes, which hardly counts.
            let mut times = vec![];
            for pass in 0..passes.min(4) {
                let strips = plan.pass(zone, pass);
                sim.check_strips(zone, &strips, &mut check);
                sim.check_joins(zone, pass, &mut check);
                times.push(strips.iter().map(|s| time(s, brass.recipe.speed)).collect::<Vec<_>>());
            }
            sim.check_joins(zone, passes - 1, &mut check);
            for pass in 0..passes {
                if clean > 0 && pass > 0 && pass % clean == 0 {
                    stops.push(Stop { at: t, zone, lower: 0.0 });
                }
                for (strip, (long, on)) in times[pass as usize % 4].iter().enumerate().filter(|s| s.1 .0 > 0.0) {
                    let steps = zone as i64 * each * spt + plan.strip_steps(zone, pass, strip as i64);
                    let go = motor.seconds(steps - at);
                    let fire = t + go + REST;
                    cuts.push(Cut { zone, pass, strip, steps, turn: t, fire, end: fire + long });
                    (t, at) = (fire + long, steps);
                    (burning, turning) = (burning + on, turning + go);
                }
            }
            stages.push(Stage { z0: z.z0, z1: z.z1, strips: z.strips, lower, start, end: t });
        }
        if check.misses > 0 || check.max_error > 0.01 || check.max_join > 0.01 || check.max_reach > plan.machine.field / 2.0 {
            return Err(format!("the plan doesn't check out: {} points miss the case, and others land up to {:.2} mm off", check.misses, check.max_error.max(check.max_join)).into());
        }
        Ok(Self { wrap: c.wrap, missing: setup.missing(turns as u32), turns: turns as u32, stages, cuts, stops, seconds: t, check, plan, burning, turning })
    }

    pub fn at(&self, t: f64) -> Option<Moment> {
        let i = self.cuts.partition_point(|c| c.end <= t).min(self.cuts.len().checked_sub(1)?);
        let (c, from) = (&self.cuts[i], if i > 0 { self.cuts[i - 1].steps } else { 0 });
        let go = ((t - c.turn) / (c.fire - REST - c.turn).max(1e-9)).clamp(0.0, 1.0);
        let spt = self.plan.machine.steps_per_turn as f64;
        Some(Moment {
            zone: c.zone,
            pass: c.pass,
            strip: c.strip,
            part: ((t - c.fire) / (c.end - c.fire).max(1e-9)).clamp(0.0, 1.0),
            turned: (from as f64 + (c.steps - from) as f64 * go) / spt,
            is_turning: t < c.fire,
        })
    }

    /// How many passes a place on the case has had at that moment. Lines in a strip are drawn from the head on.
    pub fn passes_at(&self, m: &Moment, z: f64, theta: f64) -> u32 {
        let zone = self.stages.iter().rposition(|s| z >= s.z0).unwrap_or(0);
        if zone != m.zone {
            return if zone < m.zone { self.plan.recipe.passes } else { 0 };
        }
        let strip = ((theta - self.plan.strip_phase(zone, m.pass)).rem_euclid(TAU) / self.plan.strip_angle(zone)) as usize;
        let s = &self.stages[zone];
        let done = strip < m.strip || strip == m.strip && z < s.z0 + (s.z1 - s.z0) * m.part;
        m.pass + done as u32
    }
}
