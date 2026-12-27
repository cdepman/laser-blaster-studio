//! Measures the rotary: draws with the red light and turns a little at a time, with the laser disabled throughout.
//!
//! NOT TRIED ON THE HARDWARE YET. The only caller is the app's "Measure the rotary" window, from a button that a person
//! holds. The command line tool has nothing for it.
//!
//! `Now` holds every message this module can send, besides the lens table. It has no command that enables the laser, turns
//! its amplifier on or runs a list, and none that sends the rotary to look for its origin: the R5 is not known to have a
//! switch there, and without one it might turn for good.
//! The light is off while the rotary turns.
//!
//! The commands are from galvoplotter and MeerK40t, both MIT. What they leave open:
//! - The board is told where to go, not how far. Where it thinks it is at the start is not known, so the first move is
//!   tiny and slow, has little time, and a person says what it did before there is another.
//! - Whether the stop command stops the rotary. So each move is short enough to wait for.
//! - Whether positions past 16 bits work. The first one is again a tiny, slow move that a person has to confirm.

use crate::lens::{Lens, REACH, UNITS_PER_MM};
use crate::red::{gap, load_lens, words, Facing, BUSY};
use crate::{Found, Link};
use std::time::{Duration, Instant};

/// How a position is written. The two are the same up to `PROVEN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form {
    /// 32 bits, low word first, as in galvoplotter.
    #[default]
    Wide,
    /// 16 bits and a direction, as in MeerK40t.
    Short,
}

/// Positions past this need the wide form to be right, which has not been seen on a real R5. They are refused until a
/// person has watched `Order::Cross` in the same session.
pub const PROVEN: u32 = 0xFFFF;
/// Steps of the first move: from half a degree to eleven, by what owners of the R5 report for a turn.
pub const FIRST: u32 = 100;
/// The longest single move, in steps. Longer turns are made of these.
pub const MOST: u32 = 500;
/// And for a gentle turn.
const FEW: u32 = 20;
/// The wide form's top bit is a direction.
const FARTHEST: u32 = i32::MAX as u32;
/// The red light goes off by itself after this long without an order.
const IDLE: Duration = Duration::from_secs(600);
/// The output that the red light is on, as in `red`.
const RED: u16 = 1 << 8;

/// Slowest and fastest, in steps a second.
const SLOW: (u16, u16) = (100, 200);
const FULL: (u16, u16) = (100, 5000);
/// From slowest to fastest.
const RAMP_MS: u16 = 100;
/// The axis is moving.
const AXIS: u16 = 0x40;
/// Past the time a move should take. Then something is wrong.
const LATE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Now {
    Version,
    LaserDisable,
    AmplifierOff,
    LaserSignalOff,
    Red(bool),
    Reset,
    PlainField,
    ControlMode,
    FiberMode,
    DelayMode,
    Timing,
    Goto { x: u16, y: u16, distance: u16 },
    ListReset,
    ListStop,
    Speeds(u16, u16),
    Ramp(u16),
    MoveTo(u32, Form),
    Position,
}

impl Now {
    fn packet(self) -> [u8; 12] {
        words(match self {
            Now::Version => [0x07, 0, 0, 0, 0],
            Now::LaserDisable => [0x02, 0, 0, 0, 0],
            Now::AmplifierOff => [0x33, 0, 0, 0, 0],
            Now::LaserSignalOff => [0x0E, 0, 0, 0, 0],
            Now::Red(on) => [0x21, if on { RED } else { 0 }, 0, 0, 0],
            Now::Reset => [0x40, 0, 0, 0, 0],
            Now::PlainField => [0x15, 0, 0, 0, 0],
            Now::ControlMode => [0x16, 0, 0, 0, 0],
            Now::FiberMode => [0x1B, 1, 0, 0, 0],
            Now::DelayMode => [0x17, 1, 0, 0, 0],
            Now::Timing => [0x1C, 1, 0, 0, 0],
            Now::Goto { x, y, distance } => [0x0D, x, y, 0, distance],
            Now::ListReset => [0x12, 0, 0, 0, 0],
            Now::ListStop => [0x1F, 0, 0, 0, 0],
            Now::Speeds(slowest, fastest) => [0x26, slowest, fastest, 0, 0],
            Now::Ramp(ms) => [0x27, ms, 0, 0, 0],
            // Never a direction: it only goes forward. The top bit of a wide position is one too, and `FARTHEST` keeps clear of it.
            Now::MoveTo(to, Form::Wide) => [0x29, to as u16, (to >> 16) as u16, 0, 0],
            Now::MoveTo(to, Form::Short) => [0x29, to as u16, 0, 0, 0],
            Now::Position => [0x2A, 0, 0, 0, 0],
        })
    }
}

/// What a person saw the chuck do on a first move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saw {
    /// It turned a little, once, and stopped.
    ALittle,
    Nothing,
    /// It turned further than that, or back, or not smoothly.
    TooMuch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Draw this shape, over and over. None is dark.
    Show(Option<usize>),
    /// Turn, for as long as the button is held. The first one is always `FIRST` slow steps, and `Saw` has to follow it.
    Turn { steps: u32, gentle: bool },
    /// `FIRST` slow steps past `PROVEN`, from there. `Saw` has to follow it too.
    Cross,
    Saw(Saw),
    Finish,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Set up, with the laser disabled. Nothing has moved.
    Ready { reading: [u16; 4] },
    /// On the way, after each short move.
    At(u32),
    Moved(Moved),
    /// The board stopped answering, or wouldn't stop. Comes before the last tries to switch off, which can take seconds.
    Lost,
}

/// A turn that is over: all of it, or as far as the button was held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    /// Where the rotary was sent, in steps from where it began.
    pub to: u32,
    /// Whether the board ever said that it was moving. A short move can be over before it is asked.
    pub was_seen: bool,
    pub seconds: f64,
    /// The board's own answer about the position. Only to learn from: the order of its words is not known.
    pub reading: [u16; 4],
}

/// The person's side.
pub struct Person<'a> {
    pub order: &'a dyn Fn() -> Option<Order>,
    /// The button is down. Letting go ends a turn after the short move that is under way, so that its place is still known.
    pub holds: &'a dyn Fn() -> bool,
    /// Ends everything at once.
    pub stops: &'a dyn Fn() -> bool,
    pub tell: &'a dyn Fn(Event),
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub form: Form,
    /// Without this the rotary is never told to move, and only the light works.
    pub turns: bool,
    pub lens: Option<Lens>,
}

/// TURNS THE ROTARY, and draws `shapes` (mm right and away from the lens centre) with the red light. The laser stays
/// disabled. Runs until `Finish`, a stop, or a problem, and returns the last status. Nothing moves without an order.
pub fn measure(shapes: &[Vec<Vec<(f64, f64)>>], s: &Settings, p: &Person) -> Result<(Found, u16), String> {
    let shapes = shapes.iter().map(|s2| dots(s2, s.lens.as_ref())).collect::<Result<Vec<_>, _>>()?;
    let (found, link) = crate::open()?;
    Ok((found, Session::new(link, s.form, s.turns).run(&shapes, s.lens.as_ref(), p)?))
}

type Dots = Vec<Vec<(u16, u16)>>;

/// Lines as dots 2 mm apart. Each is sent alone, so no list has to run while the rotary may be told to turn.
fn dots(lines: &[Vec<(f64, f64)>], lens: Option<&Lens>) -> Result<Dots, String> {
    let scale = lens.map_or(UNITS_PER_MM, |l| l.units_per_mm);
    let unit = |v: f64| {
        let u = (32768.0 + v * scale).round();
        if v.abs() <= REACH && (0.0..=65535.0).contains(&u) { Ok(u as u16) } else { Err(format!("{v:.1} mm from centre is outside the lens field")) }
    };
    let dot = |p: (f64, f64)| {
        let m = Facing::AwayRight.to_mirrors(p);
        Ok::<_, String>((unit(m.0)?, unit(m.1)?))
    };
    if lines.iter().flatten().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
        return Err("a shape has a point that is nowhere".into());
    }
    lines.iter().filter(|l| l.len() > 1).map(|l| {
        let mut out = vec![dot(l[0])?];
        for w in l.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let n = (dx.hypot(dy) / 2.0).ceil().clamp(1.0, 200.0);
            for i in 1..=n as usize {
                let f = i as f64 / n;
                out.push(dot((w[0].0 + f * dx, w[0].1 + f * dy))?);
            }
        }
        Ok(out)
    }).collect()
}

const SHUTDOWN: [Now; 6] = [Now::ListStop, Now::AmplifierOff, Now::LaserSignalOff, Now::ListReset, Now::Red(false), Now::LaserDisable];
const STOPPED: &str = "stopped";

/// How far a person has confirmed that the rotary does as it is told.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Trust {
    Nothing,
    /// A first move was made, and nobody has said what it did.
    Asked,
    Moves,
}

struct Session<L: Link> {
    link: L,
    form: Form,
    turns: bool,
    trust: Trust,
    at: u32,
    /// The farthest position allowed.
    limit: u32,
    mirrors: (u16, u16),
    /// The board is ours to stop: set once it was found idle, cleared once it is off.
    started: bool,
    /// A command got no answer.
    lost: bool,
    warned: bool,
}

impl<L: Link> Drop for Session<L> {
    fn drop(&mut self) {
        // If the shutdown itself failed, or something panicked, try every command once more.
        if self.started {
            for c in SHUTDOWN {
                let _ = self.now(c);
            }
        }
    }
}

impl<L: Link> Session<L> {
    fn new(link: L, form: Form, turns: bool) -> Self {
        Self { link, form, turns, trust: Trust::Nothing, at: 0, limit: PROVEN, mirrors: (32768, 32768), started: false, lost: false, warned: false }
    }

    fn ask(&mut self, c: Now) -> Result<[u16; 4], String> {
        let r = self.link.send(&c.packet()).and_then(|_| self.link.receive().map_err(|e| format!("{c:?}: {e}")));
        self.lost |= r.is_err();
        r
    }

    fn now(&mut self, c: Now) -> Result<u16, String> {
        Ok(self.ask(c)?[3])
    }

    fn run(mut self, shapes: &[Dots], lens: Option<&Lens>, p: &Person) -> Result<u16, String> {
        let result = self.set_up(lens, p).and_then(|reading| {
            (p.tell)(Event::Ready { reading });
            self.serve(shapes, p)
        });
        if !self.started {
            return Err(result.err().unwrap_or("the board was never started".into()));
        }
        // A session for the light never told the rotary anything.
        let (look, rests) = if self.turns {
            ("The rotary may still be turning: switch the laser off", "The board says the rotary has stopped")
        } else {
            ("The red light may still be on: switch the laser off", "The red light is off")
        };
        if self.lost {
            self.warn(p);
        }
        let off = self.shut_down(p);
        if off.is_err() {
            self.warn(p);
        }
        match (result, off) {
            (Ok(()), Ok(status)) => Ok(status),
            (Err(e), Ok(_)) => Err(format!("{e}. {rests}")),
            (Ok(_), Err(x)) => Err(format!("{x}. {look}")),
            (Err(e), Err(x)) => Err(format!("{e}; then {x}. {look}")),
        }
    }

    /// Laser off, then the board's modes and the lens. Returns where the board thinks the rotary is.
    fn set_up(&mut self, lens: Option<&Lens>, p: &Person) -> Result<[u16; 4], String> {
        if self.now(Now::Version)? & (BUSY | AXIS) != 0 {
            return Err("the board is busy with another job".into());
        }
        self.started = true;
        // As `red` sets it up.
        for c in [
            Now::LaserDisable, Now::AmplifierOff, Now::LaserSignalOff, Now::Red(false), Now::Reset, Now::LaserDisable, Now::AmplifierOff,
            Now::PlainField, Now::ControlMode, Now::FiberMode, Now::DelayMode, Now::Timing, Now::ListReset,
        ] {
            self.now(c)?;
        }
        std::thread::sleep(Duration::from_millis(50));
        if let Some(lens) = lens {
            load_lens(&mut Until(&mut self.link, p.stops), lens)?;
        }
        if self.turns {
            self.now(Now::Speeds(SLOW.0, SLOW.1))?;
            self.now(Now::Ramp(RAMP_MS))?;
        }
        self.ask(Now::Position)
    }

    fn serve(&mut self, shapes: &[Dots], p: &Person) -> Result<(), String> {
        let (mut shown, mut last) = (None, Instant::now());
        loop {
            if (p.stops)() {
                return Err(STOPPED.into());
            }
            let Some(order) = (p.order)() else {
                if last.elapsed() > IDLE {
                    return Err("nothing happened for 10 minutes".into());
                }
                match shown {
                    Some(i) => self.draw(&shapes[i], p)?,
                    None => std::thread::sleep(Duration::from_millis(5)),
                }
                continue;
            };
            last = Instant::now();
            match order {
                Order::Show(i) if i.is_none_or(|i| i < shapes.len()) => shown = i,
                Order::Show(_) => return Err("there is no such shape".into()),
                Order::Finish => return Ok(()),
                Order::Turn { .. } | Order::Cross if !self.turns => return Err("this is only for the red light".into()),
                Order::Turn { .. } | Order::Cross if self.trust == Trust::Asked => return Err("nobody has said yet what the first turn did".into()),
                Order::Turn { .. } if self.trust == Trust::Nothing => self.first(p)?,
                Order::Turn { steps, gentle } => {
                    let m = self.go(steps, FULL, if gentle { FEW } else { MOST }, p)?;
                    (p.tell)(Event::Moved(m));
                }
                Order::Cross => {
                    if self.trust != Trust::Moves || self.at != PROVEN || self.form != Form::Wide {
                        return Err(format!("only the wide form can go past {PROVEN} steps, and only from there"));
                    }
                    self.limit = PROVEN + FIRST;
                    self.now(Now::Speeds(SLOW.0, SLOW.1))?;
                    self.first(p)?;
                    if self.trust == Trust::Moves {
                        // Let go before it moved, so everything is as it was.
                        self.limit = PROVEN;
                        self.now(Now::Speeds(FULL.0, FULL.1))?;
                    }
                }
                Order::Saw(_) if self.trust != Trust::Asked => return Err("there was no first turn to ask about".into()),
                Order::Saw(Saw::Nothing) => return Err("the rotary didn't turn".into()),
                Order::Saw(Saw::TooMuch) => return Err("the rotary didn't do as it was told".into()),
                Order::Saw(Saw::ALittle) => {
                    self.trust = Trust::Moves;
                    if self.at > PROVEN {
                        self.limit = FARTHEST;
                    }
                    self.now(Now::Speeds(FULL.0, FULL.1))?;
                }
            }
        }
    }

    /// A tiny, slow move whose outcome isn't known. All or nothing: it is one short move.
    fn first(&mut self, p: &Person) -> Result<(), String> {
        let from = self.at;
        let m = self.go(FIRST, SLOW, MOST, p)?;
        if self.at > from {
            self.trust = Trust::Asked;
        }
        (p.tell)(Event::Moved(m));
        Ok(())
    }

    /// Once over a shape, dark in between and at the end.
    fn draw(&mut self, lines: &Dots, p: &Person) -> Result<(), String> {
        for line in lines {
            for (i, &(x, y)) in line.iter().enumerate() {
                if (p.stops)() {
                    return Err(STOPPED.into());
                }
                self.now(Now::Goto { x, y, distance: gap(self.mirrors, (x, y)) })?;
                self.mirrors = (x, y);
                if i == 0 {
                    self.now(Now::Red(true))?;
                }
            }
            self.now(Now::Red(false))?;
        }
        Ok(())
    }

    /// Goes on by some steps, or up to the limit, in short moves, and waits for each.
    fn go(&mut self, steps: u32, speeds: (u16, u16), most: u32, p: &Person) -> Result<Moved, String> {
        let end = self.at.saturating_add(steps).min(self.limit);
        let (began, mut was_seen) = (Instant::now(), false);
        while self.at < end && (p.holds)() {
            if (p.stops)() {
                return Err(STOPPED.into());
            }
            let by = most.min(end - self.at);
            self.now(Now::MoveTo(self.at + by, self.form))?;
            self.at += by;
            was_seen |= self.wait(by, speeds, p.stops)?;
            (p.tell)(Event::At(self.at));
        }
        let seconds = began.elapsed().as_secs_f64();
        Ok(Moved { to: self.at, was_seen, seconds, reading: self.ask(Now::Position)? })
    }

    /// Waits until a move is over. Never less than it should take, because the board may be late to say that it began.
    fn wait(&mut self, steps: u32, speeds: (u16, u16), stop: &dyn Fn() -> bool) -> Result<bool, String> {
        let should = Duration::from_secs_f64(steps as f64 / speeds.1 as f64 + 2.0 * RAMP_MS as f64 / 1000.0);
        let (start, mut was_seen, mut rest) = (Instant::now(), false, 0);
        loop {
            if stop() {
                return Err(STOPPED.into());
            }
            let (status, t) = (self.now(Now::Version)?, start.elapsed());
            was_seen |= status & AXIS != 0;
            rest = if status & (AXIS | BUSY) == 0 { rest + 1 } else { 0 };
            // Twice in a row, so not a gap.
            if t >= should && rest >= 2 {
                return Ok(was_seen);
            }
            if t > should + LATE {
                return Err(format!("the rotary is still turning after {:.1} seconds, and should have been done after {:.1}", t.as_secs_f64(), should.as_secs_f64()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Tells the person at once that the board can't be trusted to stop. What comes after can take seconds.
    fn warn(&mut self, p: &Person) {
        if !std::mem::replace(&mut self.warned, true) {
            (p.tell)(Event::Lost);
        }
    }

    /// Sends every command even if one fails, and waits for the rotary to stop. As in `fire`.
    fn shut_down(&mut self, p: &Person) -> Result<u16, String> {
        let mut failed = vec![];
        for c in SHUTDOWN {
            if let Err(e) = self.now(c) {
                self.warn(p);
                failed.push((c, e));
            }
        }
        // One lost message is worth a second try. If none got through, trying again only takes time.
        if failed.len() < SHUTDOWN.len() {
            failed.retain_mut(|(c, e)| self.now(*c).map_err(|again| *e = again).is_err());
        }
        if let Some((_, e)) = failed.pop() {
            self.started = false; // Both tries are used up.
            return Err(e);
        }
        let (start, mut rest) = (Instant::now(), 0);
        loop {
            let status = self.now(Now::Version).inspect_err(|_| self.started = false)?;
            // More than once, in case a late reply from before the stop is still on its way.
            rest = if status & (AXIS | BUSY) == 0 { rest + 1 } else { 0 };
            if rest >= 3 {
                self.started = false;
                return Ok(status);
            }
            if start.elapsed() > Duration::from_secs(1) {
                let what = if self.turns { "the rotary is still turning" } else { "the board is still busy" };
                return Err(format!("{what} after the stop command (status {status:04x})"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Passes commands on until the person stops it, for the seconds that the lens takes.
struct Until<'a, L: Link>(&'a mut L, &'a dyn Fn() -> bool);

impl<L: Link> Link for Until<'_, L> {
    fn send(&mut self, b: &[u8]) -> Result<(), String> {
        if (self.1)() { Err(STOPPED.into()) } else { self.0.send(b) }
    }
    fn receive(&mut self) -> Result<[u16; 4], String> {
        self.0.receive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    /// Stands in for the board and the rotary, in real time. Refuses anything that could lead to the beam.
    struct Fake {
        replies: VecDeque<[u16; 4]>,
        sent: Vec<[u16; 5]>,
        fail_at: Option<usize>,
        silent_at: Option<usize>,
        /// From this command on nothing gets through, and each try takes a while to fail.
        dead_from: Option<usize>,
        /// Says once that it is at rest while it still turns.
        slips: bool,
        slip: bool,
        /// Where the board thinks it is.
        at: i64,
        until: Option<Instant>,
        fastest: f64,
        /// How late the moving bit comes on. None is never.
        late: Option<Duration>,
        began: Instant,
        stops: bool,
        jammed: bool,
        busy: bool,
        /// Reads positions the way MeerK40t writes them.
        short: bool,
        red: bool,
        mirrors: (u16, u16),
        lit: Vec<(u16, u16)>,
        enabled: bool,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                replies: VecDeque::new(), sent: vec![], fail_at: None, silent_at: None, dead_from: None, slips: false, slip: false, at: 0, until: None, fastest: 0.0, late: Some(Duration::ZERO),
                began: Instant::now(), stops: true, jammed: false, busy: false, short: false, red: false, mirrors: (0, 0), lit: vec![], enabled: true,
            }
        }
    }

    const DEAD: Duration = Duration::from_millis(20);
    type Board = Rc<RefCell<Fake>>;

    impl Link for Board {
        fn send(&mut self, b: &[u8]) -> Result<(), String> {
            let mut f = self.borrow_mut();
            assert_eq!(b.len(), 12, "only single commands");
            let w: [u16; 6] = std::array::from_fn(|i| u16::from_le_bytes([b[i * 2], b[i * 2 + 1]]));
            f.sent.push([w[0], w[1], w[2], w[3], w[4]]);
            if f.dead_from.is_some_and(|n| f.sent.len() >= n) {
                std::thread::sleep(DEAD);
                return Err("unplugged".into());
            }
            if f.fail_at == Some(f.sent.len()) {
                return Err("unplugged".into());
            }
            let moving = f.jammed && f.until.is_some() || f.until.is_some_and(|u| Instant::now() < u);
            match w[0] {
                0x07 | 0x0E | 0x40 | 0x12 | 0x2A | 0x15 | 0x16 | 0x17 | 0x1B | 0x1C => {}
                0x02 => f.enabled = false,
                0x0D => {
                    assert!(!f.enabled && !moving, "the mirrors move only with the laser disabled and the rotary at rest");
                    f.mirrors = (w[1], w[2]);
                    if f.red {
                        f.lit.push((w[1], w[2]));
                    }
                }
                0x33 => assert_eq!(w[1], 0, "the amplifier must stay off"),
                0x21 => {
                    assert!(w[1] == 0 || w[1] == RED && !f.enabled && !moving, "only the red light, and only at rest");
                    f.red = w[1] == RED;
                    if f.red {
                        let at = f.mirrors;
                        f.lit.push(at);
                    }
                }
                0x1F => {
                    if f.slips {
                        (f.until, f.slip) = (Some(Instant::now() + Duration::from_millis(100)), true);
                    } else if f.stops {
                        (f.until, f.jammed) = (None, false);
                    }
                }
                0x26 => {
                    assert!(0 < w[1] && w[1] <= w[2] && w[2] <= 5000);
                    f.fastest = w[2] as f64;
                }
                0x27 => assert_eq!(w[1], 100),
                0x29 => {
                    assert!(!moving && !f.enabled && !f.red, "told to turn while turning, or with a light on");
                    let to = if f.short {
                        if w[2] != 0 { -(w[1] as i64) } else { w[1] as i64 }
                    } else {
                        w[1] as i64 | (w[2] as i64) << 16
                    };
                    let long = (to - f.at).abs() as f64 / f.fastest;
                    f.began = Instant::now();
                    (f.at, f.until) = (to, Some(f.began + Duration::from_secs_f64(long)));
                }
                op => panic!("command {op:#x} is not allowed"),
            }
            let seen = f.until.is_some_and(|u| f.jammed || Instant::now() < u) && f.late.is_some_and(|l| f.began.elapsed() >= l);
            let seen = seen && !(w[0] == 0x07 && std::mem::take(&mut f.slip));
            let status = 0x220 | if seen { AXIS } else { 0 } | if f.busy { BUSY } else { 0 };
            if f.silent_at != Some(f.sent.len()) {
                let at = f.at;
                f.replies.push_back([0, at as u16, (at >> 16) as u16, status]);
            }
            Ok(())
        }

        fn receive(&mut self) -> Result<[u16; 4], String> {
            self.borrow_mut().replies.pop_front().ok_or("no reply".into())
        }
    }

    fn board(f: Fake) -> Board {
        Rc::new(RefCell::new(f))
    }

    const LINE: &[&[(f64, f64)]] = &[&[(-10.0, 0.0), (10.0, 0.0)], &[(0.0, 5.0), (0.0, 7.0)]];

    fn shapes() -> Vec<Dots> {
        vec![dots(&LINE.iter().map(|l| l.to_vec()).collect::<Vec<_>>(), None).unwrap()]
    }

    struct Turned {
        events: Vec<Event>,
        end: Result<u16, String>,
    }

    impl Turned {
        fn moves(&self) -> Vec<Moved> {
            self.events.iter().filter_map(|e| if let Event::Moved(m) = e { Some(*m) } else { None }).collect()
        }
        fn why(&self) -> &str {
            self.end.as_ref().unwrap_err()
        }
    }

    fn with(b: &Board, form: Form, orders: &[Order], holds: &dyn Fn() -> bool, stops: &dyn Fn() -> bool) -> Turned {
        let (orders, events) = (RefCell::new(orders.iter().copied()), RefCell::new(vec![]));
        let p = Person { order: &|| orders.borrow_mut().next().or(Some(Order::Finish)), holds, stops, tell: &|e| events.borrow_mut().push(e) };
        let end = Session::new(b.clone(), form, true).run(&shapes(), None, &p);
        Turned { events: events.into_inner(), end }
    }

    /// The first move, what was seen, and more turns.
    fn run(b: &Board, form: Form, saw: Saw, turns: &[u32], stops: impl Fn() -> bool) -> Turned {
        let mut orders = vec![turn(1), Order::Saw(saw)];
        orders.extend(turns.iter().map(|n| turn(*n)));
        with(b, form, &orders, &|| true, &stops)
    }

    fn turn(steps: u32) -> Order {
        Order::Turn { steps, gentle: false }
    }

    fn moves(b: &Board) -> Vec<u32> {
        b.borrow().sent.iter().filter(|w| w[0] == 0x29).map(|w| w[1] as u32 | (w[2] as u32) << 16).collect()
    }

    /// Every way out has to end like this.
    fn is_off(b: &Board) -> bool {
        let f = b.borrow();
        let ops: Vec<u16> = f.sent.iter().map(|w| w[0]).filter(|op| *op != 0x07).collect();
        ops.ends_with(&[0x1F, 0x33, 0x0E, 0x12, 0x21, 0x02])
    }

    #[test]
    fn both_forms_of_a_position() {
        for form in [Form::Wide, Form::Short] {
            for to in [1, 100, PROVEN] {
                assert_eq!(Now::MoveTo(to, form).packet(), words([0x29, to as u16, 0, 0, 0]));
            }
        }
        // They part beyond what is allowed: the short one starts again from nothing.
        assert_eq!(Now::MoveTo(280_000, Form::Wide).packet(), words([0x29, 17_856, 4, 0, 0]));
        assert_eq!(Now::MoveTo(65_636, Form::Short).packet(), words([0x29, 100, 0, 0, 0]));
        assert_eq!(Form::default(), Form::Wide);
    }

    #[test]
    fn the_first_move_is_small_and_slow_and_the_rest_wait_for_a_person() {
        for (form, short) in [(Form::Wide, false), (Form::Short, true)] {
            let b = board(Fake { short, ..Default::default() });
            let t = run(&b, form, Saw::ALittle, &[1200, 7], || false);
            assert!(matches!(t.events[0], Event::Ready { reading: [_, 0, 0, _] }));
            let last_status = t.end.clone().unwrap();
            let moved = t.moves();
            assert_eq!(moves(&b), [100, 600, 1100, 1300, 1307]);
            assert_eq!(moved.iter().map(|m| m.to).collect::<Vec<_>>(), [100, 1300, 1307]);
            assert!(moved[0].was_seen && moved[1].was_seen && last_status & AXIS == 0);
            assert_eq!(moved[1].reading[1], 1300);
            let f = b.borrow();
            let of = |op| f.sent.iter().position(|w| w[0] == op).unwrap();
            assert_eq!(f.sent[of(0x26)], [0x26, 100, 200, 0, 0]);
            assert!(of(0x02) < of(0x29) && of(0x33) < of(0x29) && of(0x2A) < of(0x29));
            // Full speed only after the first.
            let fast = f.sent.iter().position(|w| *w == [0x26, 100, 5000, 0, 0]).unwrap();
            assert_eq!(f.sent[..fast].iter().filter(|w| w[0] == 0x29).count(), 1);
            drop(f);
            assert!(is_off(&b));
        }
        for saw in [Saw::Nothing, Saw::TooMuch] {
            let b = board(Fake::default());
            assert!(run(&b, Form::Wide, saw, &[500], || false).end.is_err());
            assert_eq!(moves(&b), [100]);
            assert!(is_off(&b));
        }
    }

    #[test]
    fn a_board_that_starts_somewhere_else_is_cut_short() {
        // It believes it is 30000 steps along, so the first small move is a long way back.
        for stops in [true, false] {
            let b = board(Fake { at: 30_000, stops, ..Default::default() });
            let start = Instant::now();
            let t = run(&b, Form::Wide, Saw::ALittle, &[500], || false);
            let e = t.why();
            assert!(e.contains("still turning after 1."), "{e}");
            assert_eq!(e.contains("switch the laser off"), !stops, "{e}");
            assert_eq!(moves(&b), [100]);
            assert!(is_off(&b) && start.elapsed() < Duration::from_secs(4));
        }
    }

    /// A session that is already some way along, with the first move confirmed.
    fn along(b: &Board, form: Form, at: u32) -> Session<Board> {
        b.borrow_mut().at = at as i64;
        b.borrow_mut().fastest = 5000.0;
        b.borrow_mut().enabled = false;
        let mut s = Session::new(b.clone(), form, true);
        (s.at, s.trust, s.started) = (at, Trust::Moves, true);
        s
    }

    fn go(s: &mut Session<Board>, orders: &[Order]) -> (Result<(), String>, Vec<Moved>) {
        let (orders, moved) = (RefCell::new(orders.iter().copied()), RefCell::new(vec![]));
        let tell = |e| if let Event::Moved(m) = e { moved.borrow_mut().push(m) };
        let r = s.serve(&shapes(), &Person { order: &|| orders.borrow_mut().next().or(Some(Order::Finish)), holds: &|| true, stops: &|| false, tell: &tell });
        (r, moved.into_inner())
    }

    #[test]
    fn going_past_16_bits_takes_a_confirmed_small_move() {
        let b = board(Fake::default());
        let mut s = along(&b, Form::Wide, PROVEN - 600);
        let (r, moved) = go(&mut s, &[turn(5000), turn(5000), Order::Cross, Order::Saw(Saw::ALittle), turn(700)]);
        r.unwrap();
        // It halts at the limit, and stays there until it is told to cross.
        assert_eq!(moved.iter().map(|m| m.to).collect::<Vec<_>>(), [PROVEN, PROVEN, PROVEN + 100, PROVEN + 800]);
        assert_eq!(b.borrow().at, PROVEN as i64 + 800);
        let slow = b.borrow().sent.iter().rposition(|w| *w == [0x26, 100, 200, 0, 0]).unwrap();
        assert_eq!(b.borrow().sent[slow + 1], [0x29, 99, 1, 0, 0]);

        // Without a word about it, or from elsewhere, or in the short form: no.
        for (form, at, orders) in [
            (Form::Wide, PROVEN, vec![Order::Cross, turn(500)]),
            (Form::Wide, PROVEN, vec![Order::Cross, Order::Saw(Saw::TooMuch), turn(500)]),
            (Form::Wide, PROVEN - 1, vec![Order::Cross]),
            (Form::Short, PROVEN, vec![Order::Cross]),
        ] {
            let b = board(Fake::default());
            let (r, _) = go(&mut along(&b, form, at), &orders);
            assert!(r.is_err() && b.borrow().at <= PROVEN as i64 + 100);
        }
        // A board that only reads 16 bits turns back instead. It is cut short.
        let b = board(Fake { short: true, ..Default::default() });
        let (r, _) = go(&mut along(&b, Form::Wide, PROVEN), &[Order::Cross, Order::Saw(Saw::ALittle)]);
        assert!(r.unwrap_err().contains("still turning"));
    }

    #[test]
    fn nothing_longer_runs_before_the_first_move_is_confirmed() {
        for orders in [vec![turn(5000), turn(5000)], vec![turn(1), Order::Cross], vec![Order::Saw(Saw::ALittle)], vec![Order::Cross]] {
            let b = board(Fake::default());
            assert!(with(&b, Form::Wide, &orders, &|| true, &|| false).end.is_err());
            assert!(moves(&b).iter().all(|m| *m == FIRST) && moves(&b).len() <= 1 && is_off(&b));
        }
    }

    #[test]
    fn letting_go_ends_a_turn_and_keeps_the_place() {
        let b = board(Fake::default());
        assert!(with(&b, Form::Wide, &[turn(1)], &|| false, &|| false).moves()[0].to == 0 && moves(&b).is_empty());
        // Let go during the third move. The next turn goes on from there.
        let (seen, b2) = (b.clone(), board(Fake::default()));
        drop(seen);
        let watch = b2.clone();
        let t = with(&b2, Form::Wide, &[turn(1), Order::Saw(Saw::ALittle), turn(5000), Order::Turn { steps: 50, gentle: true }], &|| !(3..5).contains(&moves(&watch).len()) || watch.borrow().sent.last().unwrap()[0] == 0x2A, &|| false);
        assert!(t.end.is_ok());
        assert_eq!(moves(&b2), [100, 600, 1100, 1120, 1140, 1150][..moves(&b2).len()]);
        assert_eq!(t.moves()[1].to, 1100);
        assert!(is_off(&b2));
    }

    #[test]
    fn the_red_light_draws_only_while_nothing_turns() {
        let b = board(Fake::default());
        let (n, seen) = (std::cell::Cell::new(0), b.clone());
        let orders = [Some(Order::Show(Some(0))), None, None, Some(turn(1)), Some(Order::Saw(Saw::ALittle)), Some(turn(600)), None, Some(Order::Show(None)), None, Some(Order::Finish)];
        let dark = std::cell::Cell::new(0);
        let p = Person {
            order: &|| {
                n.set(n.get() + 1);
                if n.get() == 9 {
                    dark.set(seen.borrow().lit.len());
                }
                orders[n.get() - 1]
            },
            holds: &|| true, stops: &|| false, tell: &|_| {},
        };
        Session::new(b.clone(), Form::Wide, true).run(&shapes(), None, &p).unwrap();
        let f = b.borrow();
        // Along the case is the second mirror, and dots are 2 mm apart: 11 and 2 of them, three times over.
        assert_eq!((f.lit.len(), dark.get()), (39, 39));
        assert_eq!((f.lit[0], f.lit[10]), ((32768, 28607), (32768, 36929)));
        assert!(!f.red);
        drop(f);
        assert!(is_off(&b));
        assert!(dots(&[vec![(0.0, 0.0), (90.0, 0.0)]], None).is_err() && dots(&[vec![(0.0, 0.0), (f64::NAN, 0.0)]], None).is_err());
    }

    #[test]
    fn a_session_for_the_light_never_turns() {
        for o in [turn(1), Order::Cross] {
            let b = board(Fake::default());
            let p = Person { order: &|| Some(o), holds: &|| true, stops: &|| false, tell: &|_| {} };
            assert!(Session::new(b.clone(), Form::Wide, false).run(&shapes(), None, &p).is_err());
            assert!(moves(&b).is_empty() && is_off(&b));
            assert!(!b.borrow().sent.iter().any(|w| (0x26..0x2A).contains(&w[0])));
        }
    }

    #[test]
    fn stop_works_before_during_and_between_moves() {
        let b = board(Fake::default());
        assert!(run(&b, Form::Wide, Saw::ALittle, &[], || true).why().starts_with("stopped"));
        assert!(moves(&b).is_empty() && is_off(&b));

        // As soon as the board has been told to make its third move.
        let b = board(Fake::default());
        let seen = b.clone();
        let t = run(&b, Form::Wide, Saw::ALittle, &[5000], || moves(&seen).len() == 3);
        assert_eq!(t.why(), "stopped. The board says the rotary has stopped");
        assert_eq!(moves(&b), [100, 600, 1100]);
        assert!(is_off(&b));

        // And in the middle of a drawing.
        let b = board(Fake::default());
        let seen = b.clone();
        let first = std::cell::Cell::new(true);
        let p = Person { order: &|| first.replace(false).then_some(Order::Show(Some(0))), holds: &|| true, stops: &|| seen.borrow().lit.len() == 5, tell: &|_| {} };
        assert!(Session::new(b.clone(), Form::Wide, false).run(&shapes(), None, &p).is_err());
        assert!(b.borrow().lit.len() == 5 && is_off(&b));
    }

    #[test]
    fn a_late_or_missing_bit_still_waits_for_the_move() {
        for late in [Some(Duration::from_millis(60)), None] {
            let b = board(Fake { late, ..Default::default() }); // The fake refuses a move during a move.
            let t = run(&b, Form::Wide, Saw::ALittle, &[1000], || false);
            assert!(t.end.is_ok());
            assert_eq!(t.moves()[1].was_seen, late.is_some());
        }
    }

    #[test]
    fn a_rotary_that_never_stops_is_reported() {
        let b = board(Fake { jammed: true, stops: false, ..Default::default() });
        let t = run(&b, Form::Wide, Saw::ALittle, &[500], || false);
        let e = t.why();
        assert!(e.contains("switch the laser off"), "{e}");
        assert_eq!(moves(&b), [100]);
    }

    #[test]
    fn a_busy_board_is_left_alone() {
        let b = board(Fake { busy: true, ..Default::default() });
        assert!(run(&b, Form::Wide, Saw::ALittle, &[], || false).end.is_err());
        assert_eq!(b.borrow().sent, [[0x07, 0, 0, 0, 0]]);
    }

    #[test]
    fn every_failure_switches_everything_off() {
        // The set-up, some of the drawing and the first move: a lost cable once, and a missing reply, at each command.
        std::thread::scope(|s| {
            for n in 1..=36 {
                s.spawn(move || {
                    for f in [Fake { fail_at: Some(n), ..Default::default() }, Fake { silent_at: Some(n), ..Default::default() }] {
                        let b = board(f);
                        let k = std::cell::Cell::new(0);
                        let orders = [Some(Order::Show(Some(0))), None, Some(turn(1)), Some(Order::Finish)];
                        let p = Person { order: &|| { k.set(k.get() + 1); orders[k.get() - 1] }, holds: &|| true, stops: &|| false, tell: &|_| {} };
                        assert!(Session::new(b.clone(), Form::Wide, true).run(&shapes(), None, &p).is_err());
                        assert!(if n == 1 { b.borrow().sent.len() == 1 } else { is_off(&b) }, "command {n}");
                    }
                });
            }
        });
    }

    #[test]
    fn a_dead_cable_is_reported_soon() {
        // It dies in the middle of the third move.
        let b = board(Fake::default());
        let (seen, died, warned) = (b.clone(), std::cell::Cell::new(0), std::cell::Cell::new(0));
        let stops = || {
            if moves(&seen).len() == 3 && died.get() == 0 {
                died.set(seen.borrow().sent.len());
                seen.borrow_mut().dead_from = Some(died.get());
            }
            false
        };
        let orders = RefCell::new(vec![turn(5000), Order::Saw(Saw::ALittle), turn(1)]);
        let p = Person { order: &|| orders.borrow_mut().pop(), holds: &|| true, stops: &stops, tell: &|e| if e == Event::Lost { warned.set(seen.borrow().sent.len()) } };
        let t = Turned { events: vec![], end: Session::new(b.clone(), Form::Wide, true).run(&shapes(), None, &p) };
        assert!(t.why().contains("switch the laser off"), "{}", t.why());
        let tries = b.borrow().sent.len() - died.get();
        assert_eq!(tries, 7, "the one that failed, and each of the six stops once");
        // The warning comes after the first of them.
        assert_eq!(warned.get(), died.get() + 1);

        // With a good cable nobody is warned, and a single lost message is sent again.
        let b = board(Fake::default());
        assert!(!run(&b, Form::Wide, Saw::ALittle, &[], || false).events.contains(&Event::Lost));
    }

    #[test]
    fn a_dead_cable_in_a_session_for_the_light_says_nothing_of_the_rotary() {
        let b = board(Fake { dead_from: Some(25), ..Default::default() });
        let n = std::cell::Cell::new(0);
        let p = Person { order: &|| { n.set(n.get() + 1); (n.get() == 1).then_some(Order::Show(Some(0))) }, holds: &|| true, stops: &|| false, tell: &|_| {} };
        let e = Session::new(b.clone(), Form::Wide, false).run(&shapes(), None, &p).unwrap_err();
        assert!(e.contains("switch the laser off") && !e.contains("rotary"), "{e}");
        let stopped = Session::new(board(Fake::default()), Form::Wide, false).run(&shapes(), None, &Person { stops: &|| true, ..p }).unwrap_err();
        assert!(stopped.starts_with("stopped") && !stopped.contains("rotary"), "{stopped}");
    }

    #[test]
    fn one_look_at_rest_is_not_enough() {
        let b = board(Fake { slips: true, ..Default::default() });
        let seen = b.clone();
        let t = run(&b, Form::Wide, Saw::ALittle, &[5000], || moves(&seen).len() == 3);
        assert_eq!(t.why(), "stopped. The board says the rotary has stopped");
        assert!(b.borrow().until.is_some_and(|u| Instant::now() >= u), "it was still turning");
    }

    #[test]
    fn a_stop_gets_through_while_the_lens_is_sent() {
        let b = board(Fake::default());
        let n = std::cell::Cell::new(0);
        let stops = || { n.set(n.get() + 1); n.get() > 3 };
        let mut link = b.clone();
        let mut u = Until(&mut link, &stops);
        assert_eq!((0..9).map(|_| u.send(&Now::Version.packet()).is_ok()).filter(|ok| *ok).count(), 3);
    }

    #[test]
    fn letting_go_of_the_second_tiny_move_changes_nothing() {
        let b = board(Fake::default());
        let mut s = along(&b, Form::Wide, PROVEN);
        let n = std::cell::Cell::new(0);
        let orders = [Order::Cross, turn(5000), Order::Finish];
        let p = Person { order: &|| { n.set(n.get() + 1); Some(orders[n.get() - 1]) }, holds: &|| n.get() != 1, stops: &|| false, tell: &|_| {} };
        s.serve(&shapes(), &p).unwrap();
        assert!(moves(&b).is_empty() && (s.at, s.limit) == (PROVEN, PROVEN));
        assert_eq!(b.borrow().fastest, 5000.0);
    }

    #[test]
    fn a_panic_switches_everything_off() {
        let b = board(Fake::default());
        let run = std::panic::AssertUnwindSafe(|| Session::new(b.clone(), Form::Wide, true).run(&shapes(), None, &Person { order: &|| Some(turn(1)), holds: &|| true, stops: &|| false, tell: &|e| if matches!(e, Event::Moved(_)) { panic!("on purpose") } }));
        assert!(std::panic::catch_unwind(run).is_err());
        assert!(is_off(&b));
    }
}
