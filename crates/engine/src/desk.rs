//! Measuring the rotary: what the app's window and a session with the board tell each other. Red light and rotary only.
//! The laser stays disabled, and nothing here takes a job.
use crate::rotary::LbRotary;
use crate::{guard, load, take_board};
use lightbeam_board::rotary::{measure, Event, Form, Order, Person, Saw, Settings, FIRST, PROVEN};
use lightbeam_core::rotary::{beam_pivot, steps_per_turn, Setup};
use std::ffi::{c_char, c_void};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// One session. The window's side can be called from any thread while `lb_desk_run` blocks another.
pub struct LbDesk {
    stops: AtomicBool,
    holds: AtomicBool,
    orders: Mutex<VecDeque<Order>>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbDeskEvent {
    /// 0 is ready, 1 on the way, 2 a turn that is over, 3 the board is lost and may still be turning it.
    pub kind: u32,
    /// Steps from where it began.
    pub at: u32,
    pub seconds: f64,
    pub was_seen: bool,
    /// The board's own answer about the position.
    pub reading: [u16; 4],
}

#[no_mangle]
pub static LB_DESK_FIRST: u32 = FIRST;
#[no_mangle]
pub static LB_DESK_PROVEN: u32 = PROVEN;

#[no_mangle]
pub extern "C" fn lb_desk_new() -> *mut LbDesk {
    Box::into_raw(Box::new(LbDesk { stops: AtomicBool::new(false), holds: AtomicBool::new(false), orders: Mutex::default() }))
}

/// # Safety
/// `d` came from `lb_desk_new`, is freed once, and no run is using it.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_free(d: *mut LbDesk) {
    if !d.is_null() {
        drop(Box::from_raw(d));
    }
}

/// # Safety
/// For this and the rest, `d` is null or live.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_stop(d: *const LbDesk) {
    if let Some(d) = d.as_ref() {
        d.holds.store(false, Ordering::SeqCst);
        d.stops.store(true, Ordering::SeqCst);
    }
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_hold(d: *const LbDesk, down: bool) {
    if let Some(d) = d.as_ref() {
        d.holds.store(down, Ordering::SeqCst);
    }
}

unsafe fn put(d: *const LbDesk, o: Order) {
    if let Some(d) = d.as_ref() {
        d.orders.lock().unwrap_or_else(|p| p.into_inner()).push_back(o);
    }
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_show(d: *const LbDesk, shape: i32) {
    put(d, Order::Show(usize::try_from(shape).ok()));
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_turn(d: *const LbDesk, steps: u32, gentle: bool) {
    put(d, Order::Turn { steps, gentle });
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_cross(d: *const LbDesk) {
    put(d, Order::Cross);
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_saw(d: *const LbDesk, what: u8) {
    put(d, Order::Saw(match what {
        1 => Saw::ALittle,
        0 => Saw::Nothing,
        _ => Saw::TooMuch,
    }));
}

/// # Safety
/// As `lb_desk_stop`.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_finish(d: *const LbDesk) {
    put(d, Order::Finish);
}

/// TURNS THE ROTARY and draws with the red light. Blocks until the session is over.
/// # Safety
/// `d` is live for the whole call, `setup` is readable, `lens` is a C string, `context` suits `tell`, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_run(
    d: *const LbDesk, setup: *const LbRotary, turns: bool, lens: *const c_char,
    tell: Option<extern "C" fn(LbDeskEvent, *mut c_void)>, context: *mut c_void, error: *mut *mut c_char,
) -> bool {
    guard(error, || {
        let d = d.as_ref().ok_or("no way to stop was given")?;
        let setup: Setup = (*setup.as_ref().ok_or("nothing to measure with")?).into();
        let s = setup.shapes()?;
        let lens = load(lens)?;
        let _one = take_board()?;
        let told = |e| {
            let e = match e {
                Event::Ready { reading } => LbDeskEvent { reading, ..Default::default() },
                Event::At(at) => LbDeskEvent { kind: 1, at, ..Default::default() },
                Event::Moved(m) => LbDeskEvent { kind: 2, at: m.to, seconds: m.seconds, was_seen: m.was_seen, reading: m.reading },
                Event::Lost => LbDeskEvent { kind: 3, ..Default::default() },
            };
            if let Some(tell) = tell {
                tell(e, context);
            }
        };
        let p = Person {
            order: &|| d.orders.lock().unwrap_or_else(|p| p.into_inner()).pop_front(),
            holds: &|| d.holds.load(Ordering::SeqCst),
            stops: &|| d.stops.load(Ordering::SeqCst),
            tell: &told,
        };
        measure(&[s.line, s.outline, s.ruler], &Settings { form: Form::Wide, turns, lens: Some(lens) }, &p)?;
        Ok(())
    })
    .is_some()
}

/// Steps per turn from a mark that came back to the line `turns` times after `sent` steps. `likely` is 0 if the reading
/// can't tell yet.
/// # Safety
/// The rest are null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_steps(sent: u32, turns: u32, diameter: f64, measured: *mut f64, off: *mut f64, likely: *mut u32) -> bool {
    let (Ok(s), Some(m), Some(o), Some(l)) = (steps_per_turn(sent, turns, 0.0, diameter), measured.as_mut(), off.as_mut(), likely.as_mut()) else { return false };
    (*m, *o, *l) = (s.measured, s.error, s.likely.unwrap_or(0));
    true
}

/// The beam pivot from the length of a line at the focus height, and on a block this thick.
/// # Safety
/// The rest are null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_desk_pivot(block: f64, low: f64, high: f64, pivot: *mut f64, off: *mut f64) -> bool {
    let (Ok(r), Some(p), Some(o)) = (beam_pivot(block, low, high), pivot.as_mut(), off.as_mut()) else { return false };
    (*p, *o) = r;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    // None of these gives a real lens file, so none can get as far as the board.
    #[test]
    fn a_session_needs_a_lens_and_takes_orders_in_turn() {
        let (d, s, mut e) = (lb_desk_new(), LbRotary::default(), null_mut());
        unsafe {
            for lens in [std::ptr::null(), c"/nowhere/none.cor".as_ptr()] {
                assert!(!lb_desk_run(d, &s, true, lens, None, null_mut(), &mut e) && !e.is_null());
                crate::lb_free_text(e);
                e = null_mut();
            }
            assert!(!lb_desk_run(std::ptr::null(), &s, true, std::ptr::null(), None, null_mut(), null_mut()));
            lb_desk_turn(d, 700, true);
            lb_desk_show(d, -1);
            assert!((*d).orders.lock().unwrap().iter().eq(&[Order::Turn { steps: 700, gentle: true }, Order::Show(None)]));
            lb_desk_hold(d, true);
            lb_desk_stop(d);
            assert!(!(*d).holds.load(Ordering::SeqCst) && (*d).stops.load(Ordering::SeqCst));
            lb_desk_free(d);
        }
    }

    #[test]
    fn the_sums() {
        let (mut m, mut o, mut l) = (0.0, 0.0, 0);
        unsafe {
            assert!(lb_desk_steps(12_810, 1, 19.6, &mut m, &mut o, &mut l) && l == 0 && o > 20.0);
            assert!(lb_desk_steps(64_020, 5, 19.6, &mut m, &mut o, &mut l) && l == 12_800);
            assert!(!lb_desk_steps(100, 0, 19.6, &mut m, &mut o, &mut l));
            assert!(lb_desk_pivot(30.0, 100.0, 85.714, &mut m, &mut o) && (m - 210.0).abs() < 0.1);
            assert!(!lb_desk_pivot(30.0, 85.0, 100.0, &mut m, &mut o));
        }
    }
}
