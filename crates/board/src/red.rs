//! Trace shapes with the red pointer light.
//!
//! The engraving beam needs three things: the laser enabled, its amplifier on, and a
//! mark command. This module turns the first two off and does not contain the third.
//! `Now` and `Queued` are the only messages it can send.

use crate::lens::{Lens, REACH, UNITS_PER_MM};
use crate::{Found, Link};
use std::time::{Duration, Instant};

/// Commands the board acts on at once and answers.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Now {
    Version,
    Position,
    LaserDisable,
    AmplifierOff,
    LaserSignalOff,
    Reset,
    /// Use no lens correction table.
    PlainField,
    ControlMode,
    FiberMode,
    DelayMode,
    Timing,
    RedLight(bool),
    Goto { x: u16, y: u16, distance: u16 },
    ListReset,
    ListClose,
    ListRun,
    ListStop,
}

/// Commands that run in order from the board's own memory.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Queued {
    Jump { x: u16, y: u16, distance: u16 },
    End,
    JumpSpeed(u16),
    JumpDelay(u16),
    RedLight(bool),
}

const RED: u16 = 1 << 8;
pub(crate) const LIST_LEN: usize = 256;
pub(crate) const READY: u16 = 0x20;
pub(crate) const BUSY: u16 = 0x04;

pub(crate) fn words(w: [u16; 5]) -> [u8; 12] {
    let mut p = [0; 12];
    for (i, v) in w.iter().enumerate() {
        p[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
    }
    p
}

impl Now {
    fn packet(self) -> [u8; 12] {
        words(match self {
            Now::Version => [0x07, 0, 0, 0, 0],
            Now::Position => [0x0C, 0, 0, 0, 0],
            Now::LaserDisable => [0x02, 0, 0, 0, 0],
            Now::AmplifierOff => [0x33, 0, 0, 0, 0],
            Now::LaserSignalOff => [0x0E, 0, 0, 0, 0],
            Now::Reset => [0x40, 0, 0, 0, 0],
            Now::PlainField => [0x15, 0, 0, 0, 0],
            Now::ControlMode => [0x16, 0, 0, 0, 0],
            Now::FiberMode => [0x1B, 1, 0, 0, 0],
            Now::DelayMode => [0x17, 1, 0, 0, 0],
            Now::Timing => [0x1C, 1, 0, 0, 0],
            Now::RedLight(on) => [0x21, if on { RED } else { 0 }, 0, 0, 0],
            Now::Goto { x, y, distance } => [0x0D, x, y, 0, distance],
            Now::ListReset => [0x12, 0, 0, 0, 0],
            Now::ListClose => [0x19, 0, 0, 0, 0],
            Now::ListRun => [0x05, 0, 0, 0, 0],
            Now::ListStop => [0x1F, 0, 0, 0, 0],
        })
    }
}

impl Queued {
    fn packet(self) -> [u8; 12] {
        words(match self {
            Queued::Jump { x, y, distance } => [0x8001, x, y, 0, distance],
            Queued::End => [0x8002, 0, 0, 0, 0],
            Queued::JumpSpeed(v) => [0x8006, v, 0, 0, 0],
            Queued::JumpDelay(v) => [0x800D, v, 0, 0, 0],
            Queued::RedLight(on) => [0x8011, if on { RED } else { 0 }, 0, 0, 0],
        })
    }
}

/// How shapes are fed to the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Load paths into the board's memory. Smooth and fast.
    List,
    /// Send every point over USB. Slower, but avoids the board's list handling.
    Direct,
}

#[derive(Debug, Clone)]
pub struct Settings {
    /// Mirror units per millimetre. The full swing is 65536 units.
    pub units_per_mm: f64,
    /// Tracing speed in mm/s, for `Method::List`.
    pub speed: f64,
    pub method: Method,
    pub facing: Facing,
    /// Lens correction, if there is a file for it.
    pub lens: Option<Lens>,
}

/// How the mirrors' axes sit for a person facing the machine.
///
/// Shapes are given as (right, away). `AwayRight` is what the B6 test square showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    /// Send shapes as they are.
    Raw,
    /// First axis points away, second axis points left.
    AwayLeft,
    /// First axis points away, second axis points right.
    AwayRight,
}

impl Facing {
    pub(crate) fn to_mirrors(self, (right, away): (f64, f64)) -> (f64, f64) {
        match self {
            Facing::Raw => (right, away),
            Facing::AwayLeft => (away, -right),
            Facing::AwayRight => (away, right),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self { units_per_mm: UNITS_PER_MM, speed: 2000.0, method: Method::List, facing: Facing::AwayRight, lens: None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Traced {
    /// Laps sent, not drawn: the B6 board queues about 637 lists ahead of the mirrors.
    pub loops: usize,
    /// Lists sent, and how many went out before the board first said to wait.
    pub lists: usize,
    pub lists_before_wait: usize,
    pub first_status: u16,
    /// Read after the shutdown commands. The board has stopped.
    pub last_status: u16,
}

/// One timed burst: `lists` full lists of red light moves, each `step` mm long.
#[derive(Debug, Clone, Copy)]
pub struct Burst {
    pub speed: f64,
    pub step: f64,
    pub lists: usize,
}

#[derive(Debug, Clone)]
pub struct Timed {
    /// Seconds the burst should take at the speed asked for.
    pub expected: f64,
    /// Seconds from the run command until the board was last busy. None if it was never seen
    /// busy, or never stopped being busy.
    pub idle_after: Option<f64>,
    /// Seconds from the run command until the reported position last changed.
    pub moved_until: f64,
    pub last_status: u16,
    /// Seconds from the start until each list was handed over.
    pub handed_over: Vec<f64>,
    /// Raw replies to the position query, with the time since the run command.
    pub positions: Vec<(f64, [u16; 4])>,
}

/// Moves in each list. The rest are settings, the light, and at least one end mark.
/// Even, so each list ends where the next begins and no move has zero length.
const MOVES: usize = LIST_LEN - 6;

/// Trace a line back and forth and time it, handing over each result as it comes.
pub fn time(bursts: &[Burst], units_per_mm: f64, stop: impl Fn() -> bool, done: impl FnMut(&Burst, &Timed)) -> Result<(), String> {
    let ok = |b: &Burst| (50.0..=5000.0).contains(&b.speed) && (0.1..=50.0).contains(&b.step) && b.lists > 0;
    // Each move has to be at least one mirror unit and stay inside the field.
    let fits = |b: &Burst| (1.0..=65535.0).contains(&(b.step * units_per_mm).round());
    if bursts.is_empty() || !bursts.iter().all(|b| ok(b) && fits(b)) {
        return Err("timing settings are out of range".into());
    }
    let (_, link) = crate::open()?;
    Session::new(link).time(bursts, units_per_mm, stop, done)
}

type Pt = (u16, u16);

/// Trace `shapes` (mm from the lens centre) over and over until `stop` says so.
pub fn trace(shapes: &[Vec<(f64, f64)>], s: &Settings, stop: impl Fn() -> bool) -> Result<(Found, Traced), String> {
    let path = to_units(shapes, s)?; // Refuse a bad shape before touching the board.
    let (found, link) = crate::open()?;
    Ok((found, Session::new(link).run(&path, s, stop)?))
}

/// Convert to mirror units, splitting long lines so both methods draw them straight.
fn to_units(shapes: &[Vec<(f64, f64)>], s: &Settings) -> Result<Vec<Vec<Pt>>, String> {
    if !(s.units_per_mm > 0.0 && s.units_per_mm.is_finite() && s.speed >= 50.0 && s.speed <= 5000.0) {
        return Err("scale must be positive and speed between 50 and 5000 mm/s".into());
    }
    let unit = |v: f64| -> Result<u16, String> {
        let u = (32768.0 + v * s.units_per_mm).round();
        if (0.0..=65535.0).contains(&u) && v.abs() <= REACH {
            Ok(u as u16)
        } else {
            Err(format!("{v:.1} mm from centre is outside the lens field"))
        }
    };
    let mut out = vec![];
    for shape in shapes.iter().filter(|p| p.len() > 1) {
        let shape: Vec<_> = shape.iter().map(|&p| s.facing.to_mirrors(p)).collect();
        let ends = shape.iter().map(|p| Ok((unit(p.0)?, unit(p.1)?))).collect::<Result<Vec<Pt>, String>>()?;
        let mut line = vec![ends[0]];
        for w in shape.windows(2) {
            let n = ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1) / 2.0).ceil().max(1.0);
            for i in 1..=n as usize {
                let f = i as f64 / n;
                line.push((unit(w[0].0 + f * (w[1].0 - w[0].0))?, unit(w[0].1 + f * (w[1].1 - w[0].1))?));
            }
        }
        out.push(line);
    }
    if out.is_empty() {
        return Err("there is nothing to trace".into());
    }
    Ok(out)
}

/// The board counts speed in mirror units per 1.28 ms, timed on the B6 at 100 to 4000 mm/s.
/// Each move adds about 0.07 ms on top.
pub(crate) fn speed_units(mm_per_s: f64, units_per_mm: f64) -> u16 {
    (mm_per_s * units_per_mm * 1.28 / 1000.0).round().clamp(1.0, 65535.0) as u16
}

/// Fill the board's correction table.
pub(crate) fn load_lens(link: &mut impl Link, lens: &Lens) -> Result<(), String> {
    link.send(&words([0x15, 1, 0, 0, 0]))?;
    link.receive().map_err(|e| format!("lens correction: {e}"))?;
    lens.lines().try_for_each(|l| link.send(&words(l)))
}

pub(crate) fn gap(a: Pt, b: Pt) -> u16 {
    (a.0 as f64 - b.0 as f64).hypot(a.1 as f64 - b.1 as f64).min(65535.0) as u16
}

const SHUTDOWN: [Now; 5] =
    [Now::ListStop, Now::AmplifierOff, Now::ListReset, Now::RedLight(false), Now::LaserDisable];

struct Session<L: Link> {
    link: L,
    /// The board is ours to stop: set once it was found idle, cleared once it is off.
    started: bool,
    running: bool,
    /// When the board was first told to run this job.
    ran: Option<Instant>,
    lists: usize,
    lists_before_wait: Option<usize>,
}

impl<L: Link> Drop for Session<L> {
    fn drop(&mut self) {
        // If the shutdown itself failed, try every command once more.
        if self.started {
            for c in SHUTDOWN {
                let _ = self.now(c);
            }
        }
    }
}

impl<L: Link> Session<L> {
    fn new(link: L) -> Self {
        Self { link, started: false, running: false, ran: None, lists: 0, lists_before_wait: None }
    }

    fn now(&mut self, c: Now) -> Result<u16, String> {
        self.link.send(&c.packet())?;
        Ok(self.link.receive().map_err(|e| format!("{c:?}: {e}"))?[3])
    }

    /// Laser off, then the board's modes, then an empty list.
    fn set_up(&mut self) -> Result<u16, String> {
        let first_status = self.now(Now::Version)?;
        if first_status & BUSY != 0 {
            return Err("the board is busy with another job".into());
        }
        self.started = true;
        for c in [
            Now::LaserDisable,
            Now::AmplifierOff,
            Now::LaserSignalOff,
            Now::RedLight(false),
            Now::Reset,
            Now::LaserDisable,
            Now::AmplifierOff,
            Now::PlainField,
            Now::ControlMode,
            Now::FiberMode,
            Now::DelayMode,
            Now::Timing,
            Now::ListReset,
        ] {
            self.now(c)?;
        }
        std::thread::sleep(Duration::from_millis(50));
        Ok(first_status)
    }

    fn time(mut self, bursts: &[Burst], units_per_mm: f64, stop: impl Fn() -> bool, mut done: impl FnMut(&Burst, &Timed)) -> Result<(), String> {
        let result = (|| {
            self.set_up()?;
            for b in bursts {
                let t = self.burst(b, units_per_mm, &stop)?;
                done(b, &t);
            }
            Ok(())
        })();
        self.finish(result).map(|_| ())
    }

    /// Shut down after success or failure alike, and say whether the board confirmed it.
    fn finish<T>(&mut self, result: Result<T, String>) -> Result<(T, u16), String> {
        if !self.started {
            return Err(result.err().unwrap_or("the board was never started".into()));
        }
        match (result, self.shut_down()) {
            (Ok(t), Ok(status)) => Ok((t, status)),
            (Err(e), Ok(_)) => Err(format!("{e}. The board has stopped and accepted the light-off command")),
            (Ok(_), Err(x)) => Err(format!("{x}. The red light may still be on: switch the laser off")),
            (Err(e), Err(x)) => Err(format!("{e}; then {x}. The red light may still be on: switch the laser off")),
        }
    }

    fn burst(&mut self, b: &Burst, units_per_mm: f64, stop: &impl Fn() -> bool) -> Result<Timed, String> {
        const STOPPED: &str = "stopped before the timing finished";
        // Move between two points either side of the centre, `step` apart.
        let d = (b.step * units_per_mm).round() as u16;
        let ends = [32768 - d / 2, 32768 - d / 2 + d];
        self.now(Now::ListStop)?;
        self.wait_idle()?;
        self.now(Now::ListReset)?;
        (self.lists, self.running, self.ran) = (0, false, None);
        self.now(Now::Goto { x: ends[0], y: 32768, distance: 0xFFFF })?;
        let mut list = vec![Queued::JumpSpeed(speed_units(b.speed, units_per_mm)), Queued::JumpDelay(8), Queued::RedLight(true)];
        list.extend((1..=MOVES).map(|i| Queued::Jump { x: ends[i % 2], y: 32768, distance: d }));
        list.push(Queued::RedLight(false));
        let expected = b.step * (MOVES * b.lists) as f64 / b.speed;

        let start = Instant::now();
        let (mut handed_over, mut positions) = (vec![], vec![]);
        for i in 1..=b.lists {
            if !self.wait_ready(stop)? {
                return Err(STOPPED.into());
            }
            // Only the last list ends the job. An unfilled slot is an end mark, so the
            // others repeat a setting to fill up.
            let mut part = list.clone();
            if i < b.lists {
                part.resize(LIST_LEN, Queued::JumpDelay(8));
            }
            self.send_list(&part)?;
            self.lists += 1;
            handed_over.push(start.elapsed().as_secs_f64());
            if i >= 3 || i == b.lists {
                self.start_list()?;
            }
        }
        let ran = self.ran.unwrap_or(start);
        let (mut last_busy, mut moved_until) = (None, 0.0);
        let began = ran.elapsed().as_secs_f64();
        let (idle_after, last_status) = loop {
            let status = self.now(Now::Version)?;
            let t = ran.elapsed().as_secs_f64();
            if status & BUSY != 0 {
                last_busy = Some(t);
            } else if t - last_busy.unwrap_or(began) > 0.1 {
                // Idle for 100 ms, so not just a gap between lists. None if it was never seen busy.
                break (last_busy, status);
            }
            if stop() {
                return Err(STOPPED.into());
            }
            if t > expected * 3.0 + 3.0 {
                break (None, status);
            }
            self.link.send(&Now::Position.packet())?;
            let at = self.link.receive().map_err(|e| format!("Position: {e}"))?;
            if positions.last().is_some_and(|p: &(f64, [u16; 4])| p.1[..3] != at[..3]) {
                moved_until = t;
            }
            positions.push((t, at));
            std::thread::sleep(Duration::from_millis(2));
        };
        Ok(Timed { expected, idle_after, moved_until, last_status, handed_over, positions })
    }

    fn run(mut self, path: &[Vec<Pt>], s: &Settings, stop: impl Fn() -> bool) -> Result<Traced, String> {
        let result = (|| {
            let first_status = self.set_up()?;
            if let Some(lens) = &s.lens {
                load_lens(&mut self.link, lens)?;
            }
            let loops = match s.method {
                Method::List => self.by_list(path, s, &stop)?,
                Method::Direct => self.by_point(path, &stop)?,
            };
            Ok((loops, first_status))
        })();
        let ((loops, first_status), last_status) = self.finish(result)?;
        let lists_before_wait = self.lists_before_wait.unwrap_or(self.lists);
        Ok(Traced { loops, lists: self.lists, lists_before_wait, first_status, last_status })
    }

    /// Switch everything off, with every command acknowledged, and wait for the board to stop.
    fn shut_down(&mut self) -> Result<u16, String> {
        // Send every command even if one fails, and report the first failure.
        let failed = SHUTDOWN.map(|c| self.now(c)).into_iter().find_map(|r| r.err());
        let status = self.wait_idle();
        if let Some(e) = failed {
            return Err(e);
        }
        let status = status?;
        self.started = false;
        Ok(status)
    }

    fn wait_idle(&mut self) -> Result<u16, String> {
        let start = Instant::now();
        loop {
            let status = self.now(Now::Version)?;
            if status & BUSY == 0 {
                return Ok(status);
            }
            if start.elapsed() > Duration::from_secs(2) {
                return Err(format!("the board is still busy after the stop command (status {status:04x})"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn by_point(&mut self, path: &[Vec<Pt>], stop: &impl Fn() -> bool) -> Result<usize, String> {
        let (mut at, mut loops) = ((32768, 32768), 0);
        loop {
            for line in path {
                for (i, &p) in line.iter().enumerate() {
                    if stop() {
                        return Ok(loops);
                    }
                    self.now(Now::Goto { x: p.0, y: p.1, distance: gap(at, p) })?;
                    at = p;
                    if i == 0 {
                        self.now(Now::RedLight(true))?;
                    }
                }
                self.now(Now::RedLight(false))?;
            }
            loops += 1;
        }
    }

    fn by_list(&mut self, path: &[Vec<Pt>], s: &Settings, stop: &impl Fn() -> bool) -> Result<usize, String> {
        let speed = speed_units(s.speed, s.units_per_mm);
        let mut list = vec![Queued::JumpSpeed(speed), Queued::JumpDelay(8)];
        let (mut at, mut loops) = ((32768, 32768), 0);
        loop {
            for line in path {
                for (i, &p) in line.iter().enumerate() {
                    let jump = Queued::Jump { x: p.0, y: p.1, distance: gap(at, p) };
                    at = p;
                    list.push(jump);
                    if i == 0 {
                        list.push(Queued::RedLight(true));
                    }
                }
                list.push(Queued::RedLight(false));
            }
            loops += 1;
            while list.len() >= LIST_LEN {
                let rest = list.split_off(LIST_LEN);
                if !self.wait_ready(stop)? {
                    return Ok(loops - 1);
                }
                self.send_list(&list)?;
                list = rest;
                self.lists += 1;
                if self.lists > 2 {
                    self.start_list()?;
                }
            }
        }
    }

    fn start_list(&mut self) -> Result<(), String> {
        if !self.running {
            self.now(Now::ListRun)?;
            self.running = true;
            self.ran.get_or_insert_with(Instant::now);
        }
        Ok(())
    }

    /// False if asked to stop while waiting.
    fn wait_ready(&mut self, stop: &impl Fn() -> bool) -> Result<bool, String> {
        let start = Instant::now();
        loop {
            if stop() {
                return Ok(false);
            }
            let status = self.now(Now::Version)?;
            // If it ran out of path and stopped, the next list has to start it again.
            self.running &= status & BUSY != 0;
            if status & READY != 0 {
                return Ok(true);
            }
            self.lists_before_wait.get_or_insert(self.lists);
            // A board with little memory may need to start drawing before it takes more.
            if self.lists > 0 && start.elapsed() > Duration::from_millis(200) {
                self.start_list()?;
            }
            // A full list of 2 mm steps takes 10 s at 50 mm/s.
            if start.elapsed() > Duration::from_secs(60) {
                return Err(format!("the board stopped accepting paths (status {status:04x}); try --method direct"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn send_list(&mut self, list: &[Queued]) -> Result<(), String> {
        let mut bytes = Vec::with_capacity(LIST_LEN * 12);
        for i in 0..LIST_LEN {
            bytes.extend(list.get(i).copied().unwrap_or(Queued::End).packet());
        }
        self.link.send(&bytes)?;
        self.now(Now::ListClose).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    /// Stands in for the board. Refuses anything that could lead to the engraving beam.
    struct Fake {
        replies: VecDeque<[u16; 4]>,
        red: bool,
        lit: Vec<Pt>,
        dark: Vec<Pt>,
        waiting: usize,
        running: bool,
        last_now: Vec<u16>,
        ignores_stop: bool,
        never_idle: bool,
        /// Status queries each list lasts for.
        slow: usize,
        polls: usize,
        /// Lists that carried an end mark.
        ends: usize,
        room: usize,
        fail_after: Option<usize>,
        sent: usize,
        lens: usize,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                replies: VecDeque::new(),
                red: false,
                lit: vec![],
                dark: vec![],
                waiting: 0,
                running: false,
                last_now: vec![],
                ignores_stop: false,
                never_idle: false,
                slow: 1,
                polls: 0,
                ends: 0,
                room: 4,
                fail_after: None,
                sent: 0,
                lens: 0,
            }
        }
    }

    impl Fake {
        fn port(&mut self, bits: u16) {
            assert!(bits == 0 || bits == RED, "output {bits:#x} is not the red light");
            self.red = bits == RED;
        }
        fn moved(&mut self, x: u16, y: u16) {
            if self.red { self.lit.push((x, y)) } else { self.dark.push((x, y)) }
        }
        fn take(&mut self, w: [u16; 6]) {
            match w[0] {
                0x8001 => self.moved(w[1], w[2]),
                0x8002 => {}
                0x8006 | 0x800D => assert!(w[1] > 0),
                0x8011 => self.port(w[1]),
                op => panic!("queued command {op:#x} is not allowed"),
            }
        }
    }

    impl Link for Rc<RefCell<Fake>> {
        fn send(&mut self, b: &[u8]) -> Result<(), String> {
            let mut f = self.borrow_mut();
            f.sent += 1;
            if f.fail_after.is_some_and(|n| f.sent == n) {
                return Err("unplugged".into());
            }
            let cmds: Vec<[u16; 6]> = b
                .chunks_exact(12)
                .map(|c| std::array::from_fn(|i| u16::from_le_bytes([c[i * 2], c[i * 2 + 1]])))
                .collect();
            if b.len() == 12 {
                let w = cmds[0];
                if w[0] == 0x10 {
                    f.lens += 1; // The board does not answer these.
                    return Ok(());
                }
                match w[0] {
                    0x02 | 0x07 | 0x0C | 0x0E | 0x12 | 0x15 | 0x16 | 0x17 | 0x19 | 0x1B | 0x1C | 0x40 => {}
                    0x05 => f.running = true,
                    0x1F => f.running = f.ignores_stop && f.running,
                    0x0D => f.moved(w[1], w[2]),
                    0x21 => f.port(w[1]),
                    0x33 => assert_eq!(w[1], 0, "the amplifier must stay off"),
                    op => panic!("command {op:#x} is not allowed"),
                }
                f.last_now.push(w[0]);
                if f.running && f.waiting > 0 && w[0] == 0x07 {
                    f.polls += 1;
                    f.waiting -= (f.polls % f.slow == 0) as usize;
                    f.running = f.waiting > 0 || f.ignores_stop || f.never_idle;
                }
                let ready = if f.waiting < f.room { READY } else { 0 };
                let busy = if f.running { BUSY } else { 0 };
                f.replies.push_back([0, 0x8423, 9, 0x200 | ready | busy]);
            } else {
                assert_eq!(b.len(), 3072);
                assert!(f.waiting < f.room, "sent a list while the board was not ready");
                f.waiting += 1;
                f.ends += cmds.iter().any(|c| c[0] == 0x8002) as usize;
                cmds.into_iter().for_each(|c| f.take(c));
            }
            Ok(())
        }
        fn receive(&mut self) -> Result<[u16; 4], String> {
            self.borrow_mut().replies.pop_front().ok_or("no reply".into())
        }
    }

    fn square() -> Vec<Vec<(f64, f64)>> {
        vec![vec![(-25.0, -25.0), (25.0, -25.0), (25.0, 25.0), (-25.0, 25.0), (-25.0, -25.0)], vec![(0.0, 0.0), (25.0, 0.0)]]
    }

    fn drive(method: Method, polls: usize, fail_after: Option<usize>) -> (Rc<RefCell<Fake>>, Result<Traced, String>) {
        let s = Settings { method, ..Default::default() };
        let f = Rc::new(RefCell::new(Fake { fail_after, ..Default::default() }));
        let left = Cell::new(polls);
        let stop = || {
            left.set(left.get().saturating_sub(1));
            left.get() == 0
        };
        let r = Session::new(f.clone()).run(&to_units(&square(), &s).unwrap(), &s, stop);
        (f, r)
    }

    #[test]
    fn both_methods_light_the_whole_square_and_go_dark_between_shapes() {
        for m in [Method::List, Method::Direct] {
            let (f, r) = drive(m, 1000, None);
            assert!(r.unwrap().loops > 1);
            let f = f.borrow();
            let d = (25.0 * UNITS_PER_MM).round() as u16;
            let (lo, hi) = (32768 - d, 32768 + d);
            for corner in [(hi, lo), (hi, hi), (lo, hi), (lo, lo)] {
                assert!(f.lit.contains(&corner), "{m:?} missed {corner:?}");
            }
            assert!(f.dark.contains(&(32768, 32768)));
            assert!(f.lit.iter().all(|p| (lo..=hi).contains(&p.0) && (lo..=hi).contains(&p.1)));
        }
    }

    #[test]
    fn always_ends_with_everything_off() {
        let runs = [(Method::List, 50, None), (Method::Direct, 50, None), (Method::List, 500, Some(30)), (Method::Direct, 500, Some(30))];
        for (m, polls, fail) in runs {
            let (f, r) = drive(m, polls, fail);
            assert_eq!(r.is_err(), fail.is_some());
            let f = f.borrow();
            assert!(f.last_now.ends_with(&[0x1F, 0x33, 0x12, 0x21, 0x02, 0x07]));
            assert!(!f.red);
        }
    }

    #[test]
    fn a_board_that_keeps_running_is_reported() {
        let f = Rc::new(RefCell::new(Fake { ignores_stop: true, ..Default::default() }));
        let left = Cell::new(500);
        let stop = || {
            left.set(left.get() - 1);
            left.get() == 0
        };
        let s = Settings::default();
        let r = Session::new(f.clone()).run(&to_units(&square(), &s).unwrap(), &s, stop);
        assert!(r.unwrap_err().contains("still busy"));
    }

    #[test]
    fn another_job_is_left_alone() {
        let f = Rc::new(RefCell::new(Fake { running: true, ..Default::default() }));
        let s = Settings::default();
        let r = Session::new(f.clone()).run(&to_units(&square(), &s).unwrap(), &s, || false);
        assert!(r.unwrap_err().contains("another job"));
        assert_eq!(f.borrow().last_now, [0x07], "only the status may be asked");
    }

    #[test]
    fn a_board_that_holds_one_list_still_draws() {
        let f = Rc::new(RefCell::new(Fake { room: 1, ..Default::default() }));
        let left = Cell::new(2000);
        let stop = || {
            left.set(left.get() - 1);
            left.get() == 0
        };
        let s = Settings::default();
        let t = Session::new(f.clone()).run(&to_units(&square(), &s).unwrap(), &s, stop).unwrap();
        assert!(t.lists > 3, "{t:?}");
    }

    #[test]
    fn speed_matches_what_was_timed_on_the_b6() {
        // 436 units took 1.28 ms, so 1000 mm/s at 436.9 units/mm needs 559.
        assert_eq!(speed_units(1000.0, 436.9), 559);
    }

    #[test]
    fn facing_turns_right_and_away_into_mirror_axes() {
        let at = |facing, p| {
            let s = Settings { units_per_mm: 100.0, facing, ..Default::default() };
            *to_units(&[vec![(0.0, 0.0), p]], &s).unwrap()[0].last().unwrap()
        };
        let (right, away, mid) = ((10.0, 0.0), (0.0, 10.0), 32768);
        for f in [Facing::AwayLeft, Facing::AwayRight] {
            assert_eq!(at(f, away), (mid + 1000, mid));
        }
        assert_eq!(at(Facing::AwayLeft, right), (mid, mid - 1000));
        assert_eq!(at(Facing::AwayRight, right), (mid, mid + 1000));
    }

    #[test]
    fn timing_ends_each_job_and_leaves_everything_off() {
        let f = Rc::new(RefCell::new(Fake { slow: 3, ..Default::default() }));
        let bursts = [Burst { speed: 1000.0, step: 1.0, lists: 1 }, Burst { speed: 1000.0, step: 40.0, lists: 6 }];
        let mut got = vec![];
        Session::new(f.clone()).time(&bursts, 436.9, || false, |_, t| got.push(t.clone())).unwrap();
        assert!((got[0].expected - 0.25).abs() < 1e-9);
        assert!(got.iter().all(|t| t.idle_after.is_some_and(|t| t > 0.0)));
        assert_eq!(got[1].handed_over.len(), 6);
        let f = f.borrow();
        assert_eq!((f.lit.len(), f.ends), (7 * MOVES, 2));
        assert!(f.lit[MOVES..].windows(2).all(|w| w[0] != w[1]), "a move went nowhere");
        assert!(f.last_now.ends_with(&[0x1F, 0x33, 0x12, 0x21, 0x02, 0x07]));
        assert!(!f.red);
    }

    #[test]
    fn a_failed_shutdown_command_does_not_skip_the_rest() {
        // The stop command itself is the one that gets lost.
        let f = Rc::new(RefCell::new(Fake { fail_after: Some(1), red: true, ..Default::default() }));
        let mut s = Session::new(f.clone());
        s.started = true;
        assert_eq!(s.shut_down().unwrap_err(), "unplugged");
        assert_eq!(f.borrow().last_now, [0x33, 0x12, 0x21, 0x02, 0x07]);
        assert!(!f.borrow().red && s.started, "off, but not confirmed");
    }

    #[test]
    fn a_burst_never_seen_busy_is_not_reported_as_taking_no_time() {
        let mut got = vec![];
        let burst = Burst { speed: 1000.0, step: 1.0, lists: 1 };
        Session::new(Rc::new(RefCell::new(Fake::default()))).time(&[burst], 436.9, || false, |_, t| got.push(t.clone())).unwrap();
        assert!(got[0].idle_after.is_none());
    }

    #[test]
    fn a_lens_correction_is_loaded_before_drawing() {
        let f = Rc::new(RefCell::new(Fake::default()));
        let s = Settings { lens: Some(crate::lens::tests::sample()), ..Default::default() };
        let left = Cell::new(500);
        let stop = || {
            left.set(left.get() - 1);
            left.get() == 0
        };
        Session::new(f.clone()).run(&to_units(&square(), &s).unwrap(), &s, stop).unwrap();
        assert_eq!(f.borrow().lens, 65 * 65);
        assert!(!f.borrow().lit.is_empty());
    }

    #[test]
    fn timing_refuses_bursts_it_cannot_draw() {
        let b = Burst { speed: 1000.0, step: 1.0, lists: 1 };
        for (bursts, units) in [(vec![], 436.9), (vec![b], 0.4), (vec![Burst { step: 50.0, ..b }], 2000.0), (vec![b], f64::NAN)] {
            assert!(time(&bursts, units, || false, |_, _| {}).unwrap_err().contains("out of range"));
        }
    }

    #[test]
    fn a_board_that_never_goes_idle_still_gives_results() {
        // Without an end mark the real board stayed busy, so the fake does too.
        let f = Rc::new(RefCell::new(Fake { never_idle: true, ..Default::default() }));
        let mut got = vec![];
        let burst = Burst { speed: 5000.0, step: 0.1, lists: 1 };
        Session::new(f.clone()).time(&[burst], 436.9, || false, |_, t| got.push(t.clone())).unwrap();
        assert!(got[0].idle_after.is_none() && got[0].positions.len() > 10);
        assert!(!f.borrow().red);
    }

    #[test]
    fn laser_is_disabled_before_anything_moves() {
        let (f, _) = drive(Method::Direct, 50, None);
        let ops = &f.borrow().last_now;
        assert_eq!(ops[..3], [0x07, 0x02, 0x33]);
    }

    #[test]
    fn shapes_outside_the_lens_are_refused() {
        let s = Settings::default();
        assert!(to_units(&[vec![(0.0, 0.0), (76.0, 0.0)]], &s).is_err());
        assert!(to_units(&[vec![(0.0, 0.0), (f64::NAN, 0.0)]], &s).is_err());
        assert!(to_units(&[vec![(0.0, 0.0), (1e308, 1e308)]], &s).is_err());
        assert!(to_units(&[], &s).is_err());
    }
}
