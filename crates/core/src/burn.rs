//! What a card will look like after some or all of a job: every pulse, and how much dye it takes off.
//!
//! The dye goes at a threshold, so strength matters far more than the total energy. The numbers
//! are fitted to four results in LightBurn on these cards: 100 ns, 60 kHz, 30%, 2000 mm/s marks
//! white as crossed 0.03 mm lines and as single 0.07 mm lines; 200 ns, 45 kHz, 12%, 750 mm/s
//! hardly marks; 15% at 3000 mm/s is too weak. It is an estimate until the test card is engraved.
use crate::flat::{Run, PULSES, WARM};
use std::sync::Arc;

/// Average power of the laser at 100%, in watts.
const WATTS: f64 = 60.0;
/// How far from the middle of a pulse its strength falls to 1/e2, mm.
const REACH: f64 = 0.08;
/// The strength of a pulse that takes off all but 1/e of the dye: uJ over ns to the power `SPREAD`.
const STRONG: f64 = 4.3;
/// Between 1, where only peak power counts, and 0.5, where heat soaks in as it does in thick metal.
const SPREAD: f64 = 0.75;
/// How sharp the threshold is.
const SHARP: f64 = 6.0;

/// How the laser is set, and how fast it moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beam {
    pub speed: f64,
    pub power: f64,
    pub khz: f64,
    pub ns: u16,
}

impl Beam {
    /// What the middle of one pulse does, as the power of e that the dye is divided by.
    fn bite(&self) -> f64 {
        // Below its lowest rate for full power, the source gives the same pulse less often.
        let full = PULSES.iter().find(|p| p.0 == self.ns).map_or(self.khz, |p| p.1);
        let energy = WATTS / self.khz.max(full) * 1000.0 * self.power / 100.0;
        (energy / (self.ns as f64).powf(SPREAD) / STRONG).powf(SHARP)
    }

    /// Distance between pulses, mm.
    fn step(&self) -> f64 {
        self.speed / (self.khz * 1000.0)
    }

    /// How much of the dye a filled area loses, from 0 to 1.
    pub fn removes(&self, pitch: f64, passes: usize) -> f64 {
        let area = std::f64::consts::PI * REACH * REACH / (2.0 * SHARP);
        1.0 - (-self.bite() * area / (self.step() * pitch) * passes as f64).exp()
    }
}

/// One line of a job, and when the laser draws it.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    pub run: Run,
    pub beam: usize,
    pub start: f64,
    pub end: f64,
}

/// Everything the laser does, in order.
#[derive(Debug, Clone, Default)]
pub struct Path {
    pub beams: Vec<Beam>,
    pub lines: Vec<Line>,
    pub seconds: f64,
}

impl Path {
    /// `travel` is the speed between lines in mm/s, and `pause` what each line costs on top.
    /// The times are then stretched to add up to `seconds`.
    pub fn new<'a>(steps: impl Iterator<Item = (Beam, &'a [Run])>, travel: f64, pause: f64, seconds: f64) -> Self {
        let (mut out, mut t, mut at) = (Self { seconds, ..Self::default() }, 0.0, None);
        let far = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
        for (beam, runs) in steps {
            for &run in runs {
                t += at.map_or(0.0, |at| far(at, run.0)) / travel + pause;
                let start = t;
                t += far(run.0, run.1) / beam.speed;
                out.lines.push(Line { run, beam: out.beams.len(), start, end: t });
                at = Some(run.1);
            }
            out.beams.push(beam);
        }
        let k = if t > 0.0 { seconds / t } else { 1.0 };
        out.lines.iter_mut().for_each(|l| (l.start, l.end) = (l.start * k, l.end * k));
        out
    }

    /// Where the laser is at `t`.
    pub fn at(&self, t: f64) -> Option<(f64, f64)> {
        let l = self.lines.get(self.lines.partition_point(|l| l.end < t).min(self.lines.len().checked_sub(1)?))?;
        let f = ((t - l.start) / (l.end - l.start).max(1e-9)).clamp(0.0, 1.0);
        Some((l.run.0 .0 + f * (l.run.1 .0 - l.run.0 .0), l.run.0 .1 + f * (l.run.1 .1 - l.run.0 .1)))
    }
}

/// A pulse as pixels, for each of a few places within the pixel it lands on.
struct Stamp {
    /// Pixels to each side of the middle one.
    r: usize,
    v: Vec<f32>,
    /// Distance between stamps, mm. Pulses closer than a pixel are taken together.
    step: f64,
    /// How far the beam moves before it marks, mm.
    lost: f64,
}

const PLACES: usize = 4;

/// Part of a card while it is being engraved.
pub struct Burn {
    path: Arc<Path>,
    /// Left and top edge, in mm from the middle of the card, and the width of a fine pixel.
    corner: (f64, f64),
    px: f64,
    /// Size of the picture. The marks are worked out on pixels half as wide.
    pub size: (usize, usize),
    nx: usize,
    ny: usize,
    marks: Vec<f32>,
    stamps: Vec<Stamp>,
    /// The time shown, the next line, and how many pulses of it are done.
    t: f64,
    next: usize,
    done: usize,
}

impl Burn {
    /// A `size` pixel picture of the part from `corner` (right, away), its top left, `px` mm a pixel.
    pub fn new(path: Arc<Path>, corner: (f64, f64), size: (usize, usize), px: f64) -> Self {
        let px = px / 2.0;
        let stamps = path.beams.iter().map(|b| {
            let many = (0.7 * px / b.step()).ceil().max(1.0);
            let r = (REACH * 1.1 / px).ceil() as usize;
            let (w, bite) = (2 * r + 1, b.bite() * many);
            let mut v = Vec::with_capacity(PLACES * PLACES * w * w);
            for k in 0..PLACES * PLACES {
                let off = |k: usize| (k as f64 + 0.5) / PLACES as f64 - 0.5;
                for i in 0..w * w {
                    let (x, y) = ((i % w) as f64 - r as f64 - off(k % PLACES), (i / w) as f64 - r as f64 - off(k / PLACES));
                    v.push((bite * (-2.0 * SHARP * (x * x + y * y) * px * px / (REACH * REACH)).exp()) as f32);
                }
            }
            Stamp { r, v, step: b.step() * many, lost: b.speed * WARM }
        });
        let (nx, ny) = (size.0 * 2, size.1 * 2);
        Self { stamps: stamps.collect(), corner, px, size, nx, ny, marks: vec![0.0; nx * ny], t: 0.0, next: 0, done: 0, path }
    }

    /// Go to `t` seconds into the job, forward or back.
    pub fn to(&mut self, t: f64) {
        if t < self.t {
            self.marks.fill(0.0);
            (self.next, self.done) = (0, 0);
        }
        self.t = t;
        let path = self.path.clone();
        while let Some(l) = path.lines.get(self.next).filter(|l| l.start < t) {
            let (a, b) = l.run;
            let long = (b.0 - a.0).hypot(b.1 - a.1);
            let (step, lost) = (self.stamps[l.beam].step, self.stamps[l.beam].lost);
            let all = (long / step).floor() as usize + 1;
            let upto = if t >= l.end { all } else { (((t - l.start) / (l.end - l.start) * all as f64) as usize).min(all) };
            // Is any of the line in the picture?
            let edge = REACH * 1.1;
            let (right, bottom) = (self.corner.0 + self.nx as f64 * self.px, self.corner.1 - self.ny as f64 * self.px);
            let near = a.0.max(b.0) > self.corner.0 - edge && a.0.min(b.0) < right + edge && a.1.min(b.1) < self.corner.1 + edge && a.1.max(b.1) > bottom - edge;
            if near {
                let d = if long > 0.0 { ((b.0 - a.0) / long * step, (b.1 - a.1) / long * step) } else { (0.0, 0.0) };
                // Centred on the line, so short ones land where they should.
                let from = (long - (all - 1) as f64 * step) / 2.0 / step;
                for i in self.done..upto {
                    let k = i as f64 + from;
                    if k * step < lost {
                        continue;
                    }
                    self.pulse(l.beam, (a.0 + k * d.0 - self.corner.0) / self.px, (self.corner.1 - a.1 - k * d.1) / self.px);
                }
            }
            if t < l.end {
                self.done = upto;
                break;
            }
            self.next += 1;
            self.done = 0;
        }
    }

    fn pulse(&mut self, beam: usize, x: f64, y: f64) {
        let s = &self.stamps[beam];
        let (r, w) = (s.r as isize, 2 * s.r + 1);
        let (cx, cy) = (x.floor(), y.floor());
        let place = |f: f64| ((f * PLACES as f64) as usize).min(PLACES - 1);
        let k = place(y - cy) * PLACES + place(x - cx);
        let stamp = &s.v[k * w * w..(k + 1) * w * w];
        let (left, top) = (cx as isize - r, cy as isize - r);
        let (i0, i1) = ((-left).clamp(0, w as isize) as usize, (self.nx as isize - left).clamp(0, w as isize) as usize);
        if i0 >= i1 {
            return;
        }
        for j in 0..w {
            let y = top + j as isize;
            if y < 0 || y >= self.ny as isize {
                continue;
            }
            let at = y as usize * self.nx + (left + i0 as isize) as usize;
            self.marks[at..at + i1 - i0].iter_mut().zip(&stamp[j * w + i0..j * w + i1]).for_each(|(m, s)| *m += s);
        }
    }

    /// The picture as red, green, blue and alpha bytes, from the colour of the card to that of
    /// bare metal.
    pub fn picture(&self, card: [u8; 3], bare: [u8; 3], out: &mut [u8]) {
        const FINE: f32 = 64.0;
        // How much dye is gone, for each amount of marking.
        let gone: Vec<f32> = (0..513).map(|i| 1.0 - (-(i as f32) / FINE).exp()).collect();
        // Mix as light does, not as numbers do.
        let mix: Vec<[u8; 4]> = (0..1025).map(|i| {
            let f = i as f64 / 1024.0;
            let c = |k: usize| {
                let (a, b) = ((card[k] as f64).powf(2.2), (bare[k] as f64).powf(2.2));
                (a + f * (b - a)).powf(1.0 / 2.2).round() as u8
            };
            [c(0), c(1), c(2), 255]
        }).collect();
        for (y, row) in out.chunks_exact_mut(self.size.0 * 4).take(self.size.1).enumerate() {
            let (a, b) = (&self.marks[2 * y * self.nx..][..self.nx], &self.marks[(2 * y + 1) * self.nx..][..self.nx]);
            for ((p, a), b) in row.chunks_exact_mut(4).zip(a.chunks_exact(2)).zip(b.chunks_exact(2)) {
                let f: f32 = [a[0], a[1], b[0], b[1]].iter().map(|m| gone[((m * FINE) as usize).min(512)]).sum();
                p.copy_from_slice(&mix[((f * 256.0) as usize).min(1024)]);
            }
        }
    }
}
