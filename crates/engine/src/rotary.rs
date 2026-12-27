//! A casing job on the rotary, for the app to show and play. Like a casing, a run is a type of its own, and nothing that
//! moves the laser or the rotary takes one.
use crate::casing::{text, LbLayout};
use crate::guard;
use lightbeam_core::rotary::{STOP, Loop, Missing, Moment, Run, Setup, Size};
use std::ffi::c_char;
use std::ptr::null_mut;

pub struct LbRun(Run);

/// What has been measured. 0 is not measured yet.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbRotary {
    pub pivot: f64,
    pub base: f64,
    pub shoulder: f64,
    pub neck: f64,
    pub length: f64,
    pub steps: u32,
    pub looped_steps: u32,
    pub looped_turns: u32,
    /// 1 turns the way the plan does, and -1 the other way.
    pub way: i32,
}

impl From<LbRotary> for Setup {
    fn from(s: LbRotary) -> Self {
        let sizes = [s.base, s.shoulder, s.neck, s.length];
        Setup {
            steps_per_turn: (s.steps != 0).then_some(s.steps),
            looped: (s.looped_turns != 0).then_some(Loop { steps: s.looped_steps, turns: s.looped_turns }),
            reversed: (s.way != 0).then_some(s.way < 0),
            beam_pivot: (s.pivot != 0.0).then_some(s.pivot),
            // All four or none: half a case can't be planned.
            size: sizes.iter().all(|v| *v != 0.0).then_some(Size { base: s.base, shoulder: s.shoulder, neck: s.neck, length: s.length }),
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbRunInfo {
    pub seconds: f64,
    pub burning: f64,
    pub turning: f64,
    pub stage_count: usize,
    pub stop_count: usize,
    /// Seconds one stop may take. A guess, and not in the others.
    pub stop: f64,
    pub passes: u32,
    pub turns: u32,
    pub missing: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbStage {
    pub z0: f64,
    pub z1: f64,
    pub lower: f64,
    pub start: f64,
    pub end: f64,
    /// Where it begins and ends along the skin, from 0 to 1.
    pub skin0: f64,
    pub skin1: f64,
    pub strips: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbHalt {
    pub at: f64,
    /// How far to lower the lens. 0 is a stop to clean.
    pub lower: f64,
    pub zone: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbMoment {
    pub part: f64,
    pub turned: f64,
    /// Where strip 0 of this pass begins, in turns from the seam.
    pub first: f64,
    pub zone: u32,
    pub pass: u32,
    pub strip: u32,
    pub is_turning: bool,
}

fn bit(m: &Missing) -> u32 {
    match m {
        Missing::Steps => 1,
        Missing::Loop => 2,
        Missing::Way => 4,
        Missing::Pivot => 8,
        Missing::Size => 16,
    }
}

/// # Safety
/// `svg` points to `len` bytes, `layout` and `setup` to their kinds, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_run_new(svg: *const u8, len: usize, layout: *const LbLayout, setup: *const LbRotary, passes: u32, clean: u32, error: *mut *mut c_char) -> *mut LbRun {
    let made = guard(error, || {
        let svg = text(svg, len)?;
        let (l, s) = (*layout.as_ref().ok_or("nothing to plan")?, *setup.as_ref().ok_or("nothing to plan with")?);
        Ok(LbRun(Run::new(svg, &l.into(), &s.into(), passes, clean).map_err(|e| e.to_string())?))
    });
    made.map_or(null_mut(), |r| Box::into_raw(Box::new(r)))
}

/// # Safety
/// `r` is null or came from `lb_run_new`, and is freed once.
#[no_mangle]
pub unsafe extern "C" fn lb_run_free(r: *mut LbRun) {
    if !r.is_null() {
        drop(Box::from_raw(r));
    }
}

/// # Safety
/// For this and the rest, `r` is null or live, and every other pointer is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_run_info(r: *const LbRun) -> LbRunInfo {
    let Some(LbRun(r)) = r.as_ref() else { return LbRunInfo { missing: 31, ..Default::default() } };
    LbRunInfo {
        seconds: r.seconds, burning: r.burning, turning: r.turning, stage_count: r.stages.len(), stop_count: r.stops.len(), stop: STOP,
        passes: r.plan.recipe.passes, turns: r.turns, missing: r.missing.iter().map(bit).sum(),
    }
}

/// # Safety
/// As `lb_run_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_run_stage(r: *const LbRun, i: usize, out: *mut LbStage) -> bool {
    let (Some(LbRun(r)), Some(out)) = (r.as_ref(), out.as_mut()) else { return false };
    let Some(s) = r.stages.get(i) else { return false };
    let (w, all) = (&r.wrap, r.wrap.surface_length());
    *out = LbStage { z0: s.z0, z1: s.z1, lower: s.lower, start: s.start, end: s.end, skin0: w.s_of_z(s.z0) / all, skin1: w.s_of_z(s.z1) / all, strips: s.strips as u32 };
    true
}

/// # Safety
/// As `lb_run_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_run_halt(r: *const LbRun, i: usize, out: *mut LbHalt) -> bool {
    let (Some(LbRun(r)), Some(out)) = (r.as_ref(), out.as_mut()) else { return false };
    let Some(s) = r.stops.get(i) else { return false };
    *out = LbHalt { at: s.at, lower: s.lower, zone: s.zone as u32 };
    true
}

/// # Safety
/// As `lb_run_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_run_at(r: *const LbRun, t: f64, out: *mut LbMoment) -> bool {
    let (Some(LbRun(r)), Some(out)) = (r.as_ref(), out.as_mut()) else { return false };
    let Some(m) = r.at(t) else { return false };
    let first = r.plan.strip_phase(m.zone, m.pass) / std::f64::consts::TAU;
    *out = LbMoment { part: m.part, turned: m.turned, first, zone: m.zone as u32, pass: m.pass, strip: m.strip as u32, is_turning: m.is_turning };
    true
}

/// # Safety
/// As `lb_run_info`; `m` came from `lb_run_at`.
#[no_mangle]
pub unsafe extern "C" fn lb_run_passes(r: *const LbRun, m: *const LbMoment, z: f64, turn: f64) -> u32 {
    let (Some(LbRun(r)), Some(m)) = (r.as_ref(), m.as_ref()) else { return 0 };
    let at = Moment { zone: m.zone as usize, pass: m.pass, strip: m.strip as usize, part: m.part, turned: m.turned, is_turning: m.is_turning };
    if at.zone >= r.stages.len() { 0 } else { r.passes_at(&at, z, turn.rem_euclid(1.0) * std::f64::consts::TAU) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::casing::lb_casing_start;

    #[test]
    fn a_run_goes_through_the_app_boundary() {
        let svg = include_bytes!("../../../app/Resources/Casing sample.svg");
        let (mut l, mut e, mut s) = (LbLayout::default(), null_mut(), LbRotary::default());
        unsafe {
            assert!(lb_casing_start(svg.as_ptr(), svg.len(), &mut l, &mut e));
            let r = lb_run_new(svg.as_ptr(), svg.len(), &l, &s, 2, 1, &mut e);
            assert!(!r.is_null() && e.is_null());
            let i = lb_run_info(r);
            assert_eq!((i.stage_count, i.passes, i.turns, i.missing), (2, 2, 6, 31));
            let mut h = LbHalt::default();
            assert!(i.stop_count == 3 && lb_run_halt(r, 0, &mut h) && h.lower == 0.0 && lb_run_halt(r, 1, &mut h) && h.lower > 1.0 && h.zone == 1);
            assert!(!lb_run_halt(r, 3, &mut h));
            let (mut a, mut b) = (LbStage::default(), LbStage::default());
            assert!(lb_run_stage(r, 0, &mut a) && lb_run_stage(r, 1, &mut b) && !lb_run_stage(r, 2, &mut b));
            assert!(a.skin0 == 0.0 && (b.skin1 - 1.0).abs() < 1e-9 && a.skin1 == b.skin0 && b.end == i.seconds);
            let mut m = LbMoment::default();
            assert!(lb_run_at(r, i.seconds, &mut m) && lb_run_passes(r, &m, 50.0, 0.3) == 2 && lb_run_passes(r, &m, 90.0, -0.3) == 2);
            assert!(lb_run_at(r, 0.0, &mut m) && lb_run_passes(r, &m, 50.0, 0.3) == 0);
            lb_run_free(r);
            // Three of four sizes are not a size.
            s = LbRotary { steps: 3200, looped_steps: 3200, looped_turns: 6, way: -1, pivot: 205.0, base: 20.3, shoulder: 18.1, neck: 14.2, length: 0.0 };
            let r = lb_run_new(svg.as_ptr(), svg.len(), &l, &s, 2, 1, &mut e);
            assert_eq!(lb_run_info(r).missing, 16);
            lb_run_free(r);
            s.length = 99.0;
            let r = lb_run_new(svg.as_ptr(), svg.len(), &l, &s, 2, 1, &mut e);
            assert_eq!(lb_run_info(r).missing, 0);
            lb_run_free(r);
            assert!(lb_run_new(svg.as_ptr(), svg.len(), &l, &s, 0, 0, &mut e).is_null() && !e.is_null());
            crate::lb_free_text(e);
            assert_eq!(lb_run_info(std::ptr::null()).missing, 31);
        }
    }
}
