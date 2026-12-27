//! Engrave with the main beam. THIS FIRES THE LASER.
//!
//! The order of commands follows MeerK40t's driver for the same board (MIT licence).
//! `engrave` is the only way in. It leaves the beam off on success, failure and Ctrl-C.
//! The board draws from its own memory, so work goes out in batches of a few seconds, each
//! finished before the next is sent. If this program or the cable dies, the beam stops at the
//! end of the batch.

use crate::red::{gap, load_lens, speed_units, words, Facing, BUSY, LIST_LEN, READY};
use crate::lens::{Lens, REACH, UNITS_PER_MM};
use crate::Link;
use std::time::{Duration, Instant};

/// A straight line with the beam on, (right, away) in mm from the lens centre.
pub type Run = ((f64, f64), (f64, f64));

#[derive(Debug, Clone)]
pub struct Step {
    /// mm/s
    pub speed: f64,
    /// Percent.
    pub power: f64,
    pub khz: f64,
    pub ns: u16,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub units_per_mm: f64,
    pub facing: Facing,
    /// Speed between lines, mm/s.
    pub travel: f64,
    /// Wait after a line starts before the beam comes on, and after it ends before it goes off.
    /// The mirrors trail behind the commands by about this long. Microseconds.
    pub on_delay: u16,
    pub off_delay: u16,
    /// Lens correction, if there is a file for it.
    pub lens: Option<Lens>,
}

impl Default for Settings {
    /// Delays are MeerK40t's defaults. They have not been tuned on the B6.
    fn default() -> Self {
        Self { units_per_mm: UNITS_PER_MM, facing: Facing::AwayRight, travel: 4000.0, on_delay: 100, off_delay: 100, lens: None }
    }
}

/// Commands the board acts on at once and answers.
const VERSION: [u16; 5] = [0x07, 0, 0, 0, 0];
const LASER_OFF: [u16; 5] = [0x02, 0, 0, 0, 0];
const LASER_SIGNAL_OFF: [u16; 5] = [0x0E, 0, 0, 0, 0];
const LASER_ON: [u16; 5] = [0x04, 0, 0, 0, 0];
const AMPLIFIER_OFF: [u16; 5] = [0x33, 0, 0, 0, 0];
const AMPLIFIER_ON: [u16; 5] = [0x33, 1, 0, 0, 0];
const PORTS_OFF: [u16; 5] = [0x21, 0, 0, 0, 0];
const LASER_PORT: [u16; 5] = [0x21, 1, 0, 0, 0];
const LIST_RUN: [u16; 5] = [0x05, 0, 0, 0, 0];
const LIST_RESET: [u16; 5] = [0x12, 0, 0, 0, 0];
const LIST_CLOSE: [u16; 5] = [0x19, 0, 0, 0, 0];
const LIST_STOP: [u16; 5] = [0x1F, 0, 0, 0, 0];

/// Before the lens table is loaded, with the laser disabled.
const CLEAR: [[u16; 5]; 5] = [
    AMPLIFIER_OFF,
    LASER_OFF,
    PORTS_OFF,
    [0x40, 0, 0, 0, 0],            // reset
    [0x15, 0, 0, 0, 0],            // no lens correction table
];

const SET_UP: [[u16; 5]; 10] = [
    LASER_ON,                      // accept laser commands; nothing fires without the amplifier
    [0x16, 0, 0, 0, 0],            // control mode
    [0x1B, 1, 0, 0, 0],            // fiber laser
    [0x17, 1, 0, 0, 0],            // delay mode
    [0x1C, 1, 0, 0, 0],            // timing mode
    [0x1D, 2000, 20, 0, 0],        // standby
    [0x1A, 200, 0, 0, 0],          // first pulse
    [0x2E, 0xFFB, 1, 409, 100],    // first pulse
    AMPLIFIER_OFF,
    LIST_RESET,
];

const SHUT_DOWN: [[u16; 5]; 6] = [LIST_STOP, AMPLIFIER_OFF, LASER_OFF, LASER_SIGNAL_OFF, LIST_RESET, PORTS_OFF];

/// The highest pulse rate the laser takes at each pulse length, in kHz. From JPT's manual, and
/// the same as the planner's table. Checked here too, as the last step before the laser.
pub const MOST_KHZ: [(u16, f64); 16] = [
    (2, 4000.0), (4, 4000.0), (6, 4000.0), (9, 4000.0), (13, 3000.0), (20, 3000.0), (30, 3000.0), (45, 2000.0),
    (60, 2000.0), (80, 2000.0), (100, 1000.0), (150, 1000.0), (200, 1000.0), (250, 900.0), (350, 600.0), (500, 500.0),
];

/// Commands that run in order from the board's own memory.
const END: [u16; 5] = [0x8002, 0, 0, 0, 0];

/// Time to settle after a jump, in the board's 10 us units. The red light test's 0.07 ms per
/// move matches the short one. The long one is what ComMarker's own files use.
const SETTLE: u16 = 8;
const SETTLE_LONG: u16 = 50;
/// Jumps longer than this, in mm, get the long one.
const LONG: f64 = 5.0;

/// Most work the board may hold, in seconds.
const BATCH: f64 = 4.0;

/// List entries for the board to run on its own, and the seconds they should take.
#[derive(Default)]
struct Batch {
    list: Vec<[u16; 5]>,
    seconds: f64,
}

impl Batch {
    fn add(&mut self, entry: [u16; 5], seconds: f64) {
        self.list.push(entry);
        self.seconds += seconds;
    }
}

fn batches(steps: &[Step], s: &Settings) -> Result<Vec<Batch>, String> {
    let sane = s.units_per_mm > 0.0 && s.units_per_mm.is_finite() && s.travel >= 50.0 && s.travel <= 5000.0;
    if !sane || s.on_delay > 1000 || s.off_delay > 1000 {
        return Err("the machine settings are out of range".into());
    }
    let unit = |v: f64| {
        let u = (32768.0 + v * s.units_per_mm).round();
        if (0.0..=65535.0).contains(&u) && v.abs() <= REACH { Ok(u as u16) } else { Err(format!("{v:.1} mm from centre is outside the lens field")) }
    };
    let place = |p: (f64, f64)| -> Result<(u16, u16), String> {
        let (x, y) = s.facing.to_mirrors(p);
        Ok((unit(x)?, unit(y)?))
    };
    let mut out: Vec<Batch> = vec![];
    // Unknown until the first jump: the red light or another program may have left the mirrors anywhere.
    let mut at: Option<(u16, u16)> = None;
    for step in steps.iter().filter(|t| !t.runs.is_empty()) {
        let ok = (10.0..=8000.0).contains(&step.speed)
            && (step.power * 40.95).round() >= 1.0 // The board's smallest power.
            && step.power <= 100.0
            && MOST_KHZ.iter().any(|&(ns, most)| ns == step.ns && (1.0..=most).contains(&step.khz));
        if !ok {
            return Err(format!("settings out of range: {} mm/s, {}%, {} kHz, {} ns", step.speed, step.power, step.khz, step.ns));
        }
        let laser = [
            [0x8026, step.ns, 0, 0, 0],
            [0x801B, (20000.0 / step.khz).round() as u16, 0, 0, 0],
            [0x8012, (step.power * 40.95).round() as u16, 0, 0, 0],
            [0x800C, speed_units(step.speed, s.units_per_mm), 0, 0, 0],
        ];
        let mut settle = 0;
        if let Some(b) = out.last_mut() {
            laser.iter().for_each(|&e| b.add(e, 0.0));
        }
        for &(a, b) in &step.runs {
            let (a, b) = (place(a)?, place(b)?);
            if a == b {
                continue;
            }
            if out.last().is_none_or(|b| b.seconds > BATCH) {
                let mut new = Batch::default();
                new.add([0x8051, 0, 0, 0, 0], 0.0);
                new.add([0x8004, 800, 0, 0, 0], 0.008); // let the amplifier open
                new.add([0x8011, 1, 0, 0, 0], 0.0);
                new.add([0x8006, speed_units(s.travel, s.units_per_mm), 0, 0, 0], 0.0);
                new.add([0x8007, s.on_delay, 0, 0, 0], 0.0);
                new.add([0x8008, s.off_delay, 0, 0, 0], 0.0);
                new.add([0x800F, 100, 0, 0, 0], 0.0);
                laser.iter().for_each(|&e| new.add(e, 0.0));
                settle = 0;
                at = None; // So every batch starts with the beam off and a jump, wherever the mirrors are.
                out.push(new);
            }
            let batch = out.last_mut().unwrap();
            if at != Some(a) {
                // From an unknown place, allow time for the longest jump.
                let d = at.map_or(u16::MAX, |at| gap(at, a));
                let mm = d as f64 / s.units_per_mm;
                let want = if mm > LONG { SETTLE_LONG } else { SETTLE };
                if want != settle {
                    batch.add([0x800D, want, 0, 0, 0], 0.0);
                    settle = want;
                }
                batch.add([0x8001, a.0, a.1, 0, d], mm / s.travel + want as f64 * 1e-5);
            }
            // A list entry can't hold a longer distance than 65535, so corner to corner takes two.
            let mid = |p: u16, q: u16| ((p as u32 + q as u32) / 2) as u16;
            let half = (gap(a, b) == u16::MAX).then(|| (mid(a.0, b.0), mid(a.1, b.1)));
            let mut from = a;
            for to in half.into_iter().chain([b]) {
                let d = gap(from, to);
                batch.add([0x8005, to.0, to.1, 0, d], d as f64 / s.units_per_mm / step.speed);
                from = to;
            }
            batch.seconds += (s.on_delay + s.off_delay) as f64 * 1e-6;
            at = Some(b);
        }
    }
    if out.is_empty() {
        return Err("there is nothing to engrave".into());
    }
    out.iter_mut().for_each(|b| b.add(END, 0.0));
    Ok(out)
}

/// About how long a job takes. The overhead per line is a guess until a real job is timed.
pub fn seconds(steps: &[Step], s: &Settings) -> Result<f64, String> {
    Ok(batches(steps, s)?.iter().map(|b| b.seconds).sum())
}

/// Engrave every step in order. `progress` gets (seconds since the start, seconds expected).
/// Returns how long it really took. An early stop is an error.
pub fn engrave(steps: &[Step], s: &Settings, stop: impl Fn() -> bool, progress: impl FnMut(f64, f64)) -> Result<f64, String> {
    let job = batches(steps, s)?; // Refuse a bad job before touching the board.
    let (_, link) = crate::open()?;
    Beam { link, started: false, rest: Duration::from_millis(100) }.run(&job, s.lens.as_ref(), stop, progress)
}

struct Beam<L: Link> {
    link: L,
    /// The board is ours to stop: set once it was found idle, cleared once it is off.
    started: bool,
    /// How long the board must be idle before a batch counts as finished, so a slow start or a
    /// gap between lists doesn't.
    rest: Duration,
}

impl<L: Link> Drop for Beam<L> {
    fn drop(&mut self) {
        // Reached only if the board answers but will not stop, or after a panic.
        if self.started {
            for c in SHUT_DOWN {
                let _ = self.now(c);
            }
        }
    }
}

impl<L: Link> Beam<L> {
    fn now(&mut self, c: [u16; 5]) -> Result<u16, String> {
        self.link.send(&words(c))?;
        Ok(self.link.receive().map_err(|e| format!("command {:#04x}: {e}", c[0]))?[3])
    }

    fn run(mut self, job: &[Batch], lens: Option<&Lens>, stop: impl Fn() -> bool, progress: impl FnMut(f64, f64)) -> Result<f64, String> {
        if self.now(VERSION)? & BUSY != 0 {
            return Err("the board is busy with another job".into());
        }
        self.started = true;
        let result = self.draw(job, lens, stop, progress);
        match (result, self.shut_down()) {
            (Ok(t), Ok(())) => Ok(t),
            (Err(e), Ok(())) => Err(format!("{e}. The board has stopped and the beam is off")),
            (Ok(_), Err(x)) => Err(format!("{x}. THE BEAM MAY STILL BE ON: switch the laser off")),
            (Err(e), Err(x)) => Err(format!("{e}; then {x}. THE BEAM MAY STILL BE ON: switch the laser off")),
        }
    }

    fn draw(&mut self, job: &[Batch], lens: Option<&Lens>, stop: impl Fn() -> bool, mut progress: impl FnMut(f64, f64)) -> Result<f64, String> {
        const STOPPED: &str = "stopped before the end";
        const EARLY: &str = "the board stopped in the middle of the job";
        for c in CLEAR {
            self.now(c)?;
        }
        if let Some(lens) = lens {
            load_lens(&mut self.link, lens)?;
        }
        if stop() {
            return Err(STOPPED.into());
        }
        for c in SET_UP {
            self.now(c)?;
        }
        std::thread::sleep(Duration::from_millis(50));
        if stop() {
            return Err(STOPPED.into());
        }
        self.now(LASER_PORT)?;
        self.now(AMPLIFIER_ON)?;

        let total: f64 = job.iter().map(|b| b.seconds).sum();
        let start = Instant::now();
        for batch in job {
            self.now(LIST_RESET)?;
            let (mut running, mut seen_busy) = (false, false);
            for part in batch.list.chunks(LIST_LEN) {
                let waiting = Instant::now();
                loop {
                    if stop() {
                        return Err(STOPPED.into());
                    }
                    let status = self.now(VERSION)?;
                    // Each batch ends with its own end mark, so stopping before that means something
                    // else stopped it. Never start the beam again by itself.
                    if seen_busy && status & BUSY == 0 {
                        return Err(EARLY.into());
                    }
                    seen_busy |= status & BUSY != 0;
                    if seen_busy {
                        progress(start.elapsed().as_secs_f64(), total);
                    }
                    if status & READY != 0 {
                        break;
                    }
                    if waiting.elapsed() > Duration::from_secs(30) {
                        return Err(format!("the board stopped accepting work (status {status:04x})"));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                let mut bytes = Vec::with_capacity(LIST_LEN * 12);
                for i in 0..LIST_LEN {
                    bytes.extend(words(part.get(i).copied().unwrap_or(END)));
                }
                self.link.send(&bytes)?;
                self.now(LIST_CLOSE)?;
                if !running {
                    seen_busy = self.now(LIST_RUN)? & BUSY != 0;
                    running = true;
                }
            }
            let sent = Instant::now();
            let (mut idle, mut last_busy) = (0, sent);
            while idle < 4 || last_busy.elapsed() < self.rest {
                if stop() {
                    return Err(STOPPED.into());
                }
                let busy = self.now(VERSION)? & BUSY != 0;
                seen_busy |= busy;
                idle = if busy { 0 } else { idle + 1 };
                if busy {
                    last_busy = Instant::now();
                }
                if sent.elapsed().as_secs_f64() > batch.seconds * 4.0 + 10.0 {
                    return Err("the board took far longer than expected".into());
                }
                // Only a board that was seen at work counts as started.
                if seen_busy {
                    progress(start.elapsed().as_secs_f64(), total);
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            // Work this long can't come and go between two looks.
            if !seen_busy && batch.seconds > 0.2 {
                return Err("the board did not start the job".into());
            }
        }
        Ok(start.elapsed().as_secs_f64())
    }

    /// Switch everything off, with every command acknowledged, and wait for the board to stop.
    fn shut_down(&mut self) -> Result<(), String> {
        // Try every command even if one fails: any of the first three stops the beam.
        let mut failed: Vec<_> = SHUT_DOWN.into_iter().filter_map(|c| self.now(c).err().map(|e| (c, e))).collect();
        // One lost message is worth a second try. If none got through, the person has to know now.
        if failed.len() < SHUT_DOWN.len() {
            failed.retain_mut(|(c, e)| self.now(*c).map_err(|again| *e = again).is_err());
        }
        if let Some((_, e)) = failed.pop() {
            self.started = false; // Both tries are used up, so don't repeat them before the warning.
            return Err(e);
        }
        let (start, mut idle) = (Instant::now(), 0);
        // More than once, in case a late reply from before the stop is still on its way.
        while idle < 3 {
            // Every command got through once, and a lost board won't take them again. The warning can't wait.
            let status = self.now(VERSION).inspect_err(|_| self.started = false)?;
            idle = if status & BUSY == 0 { idle + 1 } else { 0 };
            if start.elapsed() > Duration::from_secs(2) {
                return Err("the board is still busy after the stop command".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.started = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    /// Stands in for the board and keeps what the beam would have drawn.
    #[derive(Default)]
    struct Fake {
        replies: VecDeque<[u16; 4]>,
        amplifier: bool,
        enabled: bool,
        port: u16,
        lists: VecDeque<Vec<[u16; 6]>>,
        running: bool,
        /// Seen an end mark, so the board may go idle.
        ended: bool,
        /// None until a jump: a line from there would burn a stray mark.
        at: Option<(u16, u16)>,
        quits_after: Option<usize>,
        asleep: bool,
        /// ns, period, power, speed
        laser: [u16; 4],
        burned: Vec<((u16, u16), (u16, u16), [u16; 4])>,
        most_waiting: usize,
        fail_after: Option<usize>,
        stuck: bool,
        sent: usize,
        lens: usize,
        /// Unplugged after this many messages.
        gone_after: Option<usize>,
    }

    impl Fake {
        fn draw(&mut self, w: [u16; 6]) {
            match w[0] {
                0x8001 => self.at = Some((w[1], w[2])),
                0x8005 => {
                    assert!(self.amplifier && self.enabled && self.port == 1, "marking without being ready");
                    assert!(self.laser.iter().all(|&v| v > 0), "marking before the laser is set: {:?}", self.laser);
                    let (a, b) = (self.at.expect("the beam came on before a jump"), (w[1], w[2]));
                    assert_eq!(w[4], gap(a, b), "wrong distance");
                    self.burned.push((a, b, self.laser));
                    self.at = Some(b);
                }
                0x8002 => self.ended = true,
                0x8026 => self.laser[0] = w[1],
                0x801B => self.laser[1] = w[1],
                0x8012 => self.laser[2] = w[1],
                0x800C => self.laser[3] = w[1],
                0x8011 => self.port = w[1],
                0x8004 | 0x8006 | 0x8007 | 0x8008 | 0x800D | 0x800F | 0x8051 => {}
                op => panic!("queued command {op:#x} is not expected"),
            }
        }
        fn dark(&self) -> bool {
            !self.amplifier && !self.enabled && self.port == 0 && !self.running
        }
    }

    impl Link for Rc<RefCell<Fake>> {
        fn send(&mut self, b: &[u8]) -> Result<(), String> {
            let mut f = self.borrow_mut();
            f.sent += 1;
            if f.gone_after.is_some_and(|n| f.sent > n) {
                return Err("unplugged".into());
            }
            if f.fail_after == Some(f.sent) {
                return Err("glitch".into());
            }
            let cmds: Vec<[u16; 6]> =
                b.chunks_exact(12).map(|c| std::array::from_fn(|i| u16::from_le_bytes([c[i * 2], c[i * 2 + 1]]))).collect();
            if b.len() != 12 {
                assert_eq!(b.len(), 3072);
                f.lists.push_back(cmds);
                f.most_waiting = f.most_waiting.max(f.lists.len());
                return Ok(());
            }
            let w = cmds[0];
            if w[0] == 0x10 {
                assert!(!f.amplifier && !f.enabled, "lens table loaded with the laser enabled");
                f.lens += 1; // The board does not answer these.
                return Ok(());
            }
            match w[0] {
                0x02 => f.enabled = false,
                0x04 => f.enabled = true,
                0x05 => (f.running, f.ended, f.at) = (!f.asleep, false, None),
                0x12 => {
                    assert!(!f.running || f.stuck, "list memory cleared while drawing");
                    f.lists.clear();
                }
                0x1F => (f.running, _) = (f.stuck, f.lists.clear()),
                0x21 => f.port = w[1],
                0x33 => f.amplifier = w[1] == 1,
                0x07 => {
                    if f.running {
                        if let Some(l) = f.lists.pop_front() {
                            for c in l {
                                f.draw(c);
                                if f.ended {
                                    break;
                                }
                            }
                        }
                        // Like the real board: busy until it meets an end mark.
                        f.running = !f.ended || f.stuck;
                        if f.quits_after.is_some_and(|n| f.burned.len() > n) {
                            f.running = false;
                        }
                    }
                }
                0x0E | 0x15..=0x1D | 0x2E | 0x40 => {}
                op => panic!("command {op:#x} is not expected"),
            }
            let busy = if f.running { BUSY } else { 0 };
            f.replies.push_back([0, 0, 0, READY | busy]);
            Ok(())
        }
        fn receive(&mut self) -> Result<[u16; 4], String> {
            self.borrow_mut().replies.pop_front().ok_or("no reply".into())
        }
    }

    fn steps() -> Vec<Step> {
        let line = |i: usize| ((-20.0, i as f64 * 0.05), (20.0, i as f64 * 0.05));
        vec![
            Step { speed: 1000.0, power: 90.0, khz: 45.0, ns: 200, runs: (0..400).map(line).collect() },
            Step { speed: 4000.0, power: 30.0, khz: 75.0, ns: 100, runs: (0..100).map(line).collect() },
        ]
    }

    fn go(f: Fake, stop_after: usize) -> (Rc<RefCell<Fake>>, Result<f64, String>) {
        let f = Rc::new(RefCell::new(f));
        let left = Cell::new(stop_after);
        let stop = || {
            left.set(left.get().saturating_sub(1));
            left.get() == 0
        };
        let job = batches(&steps(), &Settings::default()).unwrap();
        let r = Beam { link: f.clone(), started: false, rest: Duration::ZERO }.run(&job, Some(&crate::lens::tests::sample()), stop, |_, _| {});
        (f, r)
    }

    #[test]
    fn draws_every_line_once_with_its_own_settings_then_goes_dark() {
        let (f, r) = go(Fake::default(), usize::MAX);
        r.unwrap();
        let f = f.borrow();
        assert_eq!((f.burned.len(), f.lens), (500, 65 * 65));
        // Right is the second mirror axis on the B6.
        let half = (20.0 * UNITS_PER_MM).round() as u16;
        assert_eq!((f.burned[0].0, f.burned[0].1), ((32768, 32768 - half), (32768, 32768 + half)));
        assert_eq!(f.burned[0].2, [200, 444, 3686, 533]);
        assert_eq!(f.burned[499].2, [100, 267, 1229, 2130]);
        assert!(f.dark());
    }

    #[test]
    fn the_board_never_holds_more_than_a_few_seconds() {
        let job = batches(&steps(), &Settings::default()).unwrap();
        assert!(job.len() > 3);
        assert!(job.iter().all(|b| b.seconds < BATCH + 0.2 && *b.list.last().unwrap() == END));
        let (f, _) = go(Fake::default(), usize::MAX);
        assert!(f.borrow().most_waiting <= 2);
    }

    #[test]
    fn stopping_or_a_lost_message_at_any_point_leaves_it_dark() {
        let total = go(Fake::default(), usize::MAX).0.borrow().sent;
        assert!(total > 60);
        let mut checks = 0;
        for n in 1.. {
            let (f, r) = go(Fake::default(), n);
            assert!(f.borrow().dark(), "stopped at check {n}");
            if r.is_ok() {
                break;
            }
            checks = n;
        }
        assert!(checks > 20);
        // The first message only asks whether the board is free.
        // Every early and late message, and a few from the middle of the lens table.
        for n in (2..40).chain((40..total - 200).step_by(400)).chain(total - 200..total) {
            let (f, r) = go(Fake { fail_after: Some(n), ..Default::default() }, usize::MAX);
            // One lost while shutting down is sent again, so the finished job still counts.
            let closing = n > total - SHUT_DOWN.len() - 3;
            assert!((r.is_err() || closing) && f.borrow().dark(), "message {n} lost");
        }
    }

    #[test]
    fn a_board_that_will_not_stop_is_reported() {
        let (_, r) = go(Fake { stuck: true, ..Default::default() }, 30);
        assert!(r.unwrap_err().contains("MAY STILL BE ON"));
    }

    #[test]
    fn a_board_that_quits_early_or_never_starts_is_not_started_again() {
        // Short lines, so one batch takes several lists.
        let line = |i: usize| ((0.0, i as f64 * 0.05), (1.0, i as f64 * 0.05));
        let job = [Step { speed: 1000.0, power: 30.0, khz: 60.0, ns: 100, runs: (0..1000).map(line).collect() }];
        let f = Rc::new(RefCell::new(Fake { quits_after: Some(10), ..Default::default() }));
        let r = Beam { link: f.clone(), started: false, rest: Duration::ZERO }.run(&batches(&job, &Settings::default()).unwrap(), None, || false, |_, _| {});
        assert!(r.unwrap_err().contains("in the middle") && f.borrow().dark());
        assert!(f.borrow().burned.len() < 200);
        let (f, r) = go(Fake { asleep: true, ..Default::default() }, usize::MAX);
        assert!(r.unwrap_err().contains("did not start") && f.borrow().dark());
    }

    #[test]
    fn a_job_that_starts_at_the_centre_still_jumps_there_first() {
        let one = [Step { speed: 1000.0, power: 30.0, khz: 60.0, ns: 100, runs: vec![((0.0, 0.0), (5.0, 0.0))] }];
        let list = &batches(&one, &Settings::default()).unwrap()[0].list;
        let (jump, mark) = (list.iter().position(|c| c[0] == 0x8001), list.iter().position(|c| c[0] == 0x8005));
        assert_eq!(list[jump.unwrap()][1..3], [32768, 32768]);
        assert!(jump < mark);
    }

    #[test]
    fn a_line_from_corner_to_corner_keeps_its_length() {
        let one = [Step { speed: 1000.0, power: 30.0, khz: 60.0, ns: 100, runs: vec![((-75.0, -75.0), (75.0, 75.0))] }];
        let list = &batches(&one, &Settings::default()).unwrap()[0].list;
        let length: f64 = list.iter().filter(|c| c[0] == 0x8005).map(|c| c[4] as f64 / UNITS_PER_MM).sum();
        assert!((length - 150.0 * 2f64.sqrt()).abs() < 0.02, "{length}");
    }

    #[test]
    fn when_the_cable_goes_the_warning_does_not_wait_for_a_second_try() {
        let (f, r) = go(Fake { gone_after: Some(4250), ..Default::default() }, usize::MAX);
        assert!(r.unwrap_err().contains("MAY STILL BE ON"));
        // The message that failed, then each shutdown command once.
        assert_eq!(f.borrow().sent, 4250 + 1 + SHUT_DOWN.len());
        // Unplugged after the shutdown commands, while waiting for the board to stop.
        let total = go(Fake::default(), usize::MAX).0.borrow().sent;
        let (f, r) = go(Fake { gone_after: Some(total - 2), ..Default::default() }, usize::MAX);
        assert!(r.unwrap_err().contains("MAY STILL BE ON"));
        assert_eq!(f.borrow().sent, total - 1);
    }

    #[test]
    fn progress_is_only_reported_once_the_board_was_seen_at_work() {
        let count = |f: Fake| {
            let n = Cell::new(0);
            let job = batches(&steps(), &Settings::default()).unwrap();
            let _ = Beam { link: Rc::new(RefCell::new(f)), started: false, rest: Duration::ZERO }.run(&job, None, || false, |_, _| n.set(n.get() + 1));
            n.get()
        };
        assert_eq!(count(Fake { asleep: true, ..Default::default() }), 0);
        assert!(count(Fake::default()) > 0);
    }

    #[test]
    fn another_job_is_left_alone() {
        let (f, r) = go(Fake { running: true, stuck: true, ..Default::default() }, usize::MAX);
        assert!(r.unwrap_err().contains("another job"));
        assert_eq!(f.borrow().sent, 1);
    }

    #[test]
    fn bad_jobs_are_refused_before_the_board_is_touched() {
        let s = Settings::default();
        let with = |f: fn(&mut Step)| {
            let mut t = steps();
            f(&mut t[0]);
            batches(&t, &s).err().unwrap()
        };
        assert!(with(|t| t.power = 101.0).contains("out of range"));
        assert!(with(|t| (t.ns, t.khz) = (500, 600.0)).contains("out of range"));
        assert!(with(|t| t.ns = 101).contains("out of range"));
        assert!(with(|t| t.power = 0.01).contains("out of range"));
        assert!(with(|t| t.speed = f64::NAN).contains("out of range"));
        assert!(with(|t| t.runs.push(((0.0, 0.0), (90.0, 0.0)))).contains("outside the lens field"));
        assert!(batches(&[], &s).err().unwrap().contains("nothing to engrave"));
    }
}
