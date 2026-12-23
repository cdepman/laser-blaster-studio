//! What the Mac app links to. Plain C functions over the planner and the board driver; the header
//! is app/Sources/CLightBeam/include/lightbeam.h. There is deliberately no command or address that a script could use to
//! fire: only the app's own window calls `lb_engrave`.
use lightbeam_board::{fire, lens::Lens, red};
use lightbeam_core::check::{self, Report, Spot};
use lightbeam_core::flat::{self, Fonts, Mark, Recipe, Tone};
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant};

type Fail = Box<dyn std::error::Error + Send + Sync>;

/// One conversation with the board at a time.
static BOARD: Mutex<()> = Mutex::new(());

fn take_board() -> Result<MutexGuard<'static, ()>, Fail> {
    match BOARD.try_lock() {
        Ok(g) => Ok(g),
        // The driver shuts the laser off when it panics, and checks the board is idle before it starts.
        Err(TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(TryLockError::WouldBlock) => Err("the laser is busy".into()),
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LbSetup {
    pub speed: f64,
    pub power: f64,
    pub khz: f64,
    pub pitch: f64,
    pub turn: f64,
    pub ns: u16,
    pub passes: u16,
    pub dots: bool,
    pub mark_dark: bool,
    pub card: [u8; 3],
}

#[repr(C)]
pub struct LbInfo {
    pub seconds: f64,
    pub page_w: f64,
    pub page_h: f64,
    pub width: f64,
    pub height: f64,
    pub fitted_w: f64,
    pub fitted_h: f64,
    pub lines: usize,
    pub png: *const u8,
    pub png_len: usize,
    pub spots: *const LbSpot,
    pub spot_count: usize,
    pub edge: f64,
    pub linked: bool,
}

/// A box in mm from the top left of the card.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LbSpot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub gap: bool,
}

/// One square of the test card.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LbCell {
    pub setup: LbSetup,
    pub area: LbSpot,
    /// Such as "C3", ending in a zero.
    pub name: [c_char; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LbPulse {
    pub ns: u16,
    /// The lowest rate that gives full power, and the highest allowed.
    pub full_khz: f64,
    pub max_khz: f64,
}

pub struct LbJob {
    spots: Vec<LbSpot>,
    edge: f64,
    linked: bool,
    steps: Vec<fire::Step>,
    seconds: f64,
    page: (f64, f64),
    size: (f64, f64),
    png: Vec<u8>,
}

pub struct LbStop(AtomicBool);

/// Run `f`, turning an error or a panic into text for the app.
fn guard<T>(error: *mut *mut c_char, f: impl FnOnce() -> Result<T, Fail>) -> Option<T> {
    let why = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => return Some(v),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "something went wrong inside the program".into(),
    };
    if !error.is_null() {
        let text = CString::new(why.replace('\0', " ")).unwrap_or_default();
        unsafe { *error = text.into_raw() };
    }
    None
}

/// # Safety
/// `text` came from an `error` argument here, and is freed once.
#[no_mangle]
pub unsafe extern "C" fn lb_free_text(text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

/// Lines and gaps under 0.25 mm may fail on these cards. A little is allowed for rounding.
const FINEST: f64 = 0.22;

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(Fonts::system)
}

fn plan(svg: &[u8], s: &LbSetup) -> Result<LbJob, Fail> {
    let m = flat::material("color-card").map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(svg).map_err(|_| "this SVG is not plain text; export it again")?;
    let page = flat::Page::new(text, None, fonts()).map_err(|e| {
        let e = e.to_string();
        // Our own message about a missing font is worth reading; a parser's is not.
        if e.contains("font") { e } else { "this file isn't a working SVG. Export it again from your design program".into() }
    })?;
    let own = page.size();
    let size = if own.0 > own.1 { (flat::CARD.1, flat::CARD.0) } else { flat::CARD };
    let recipe = Recipe {
        speed: s.speed, power: s.power, khz: s.khz, ns: s.ns, pitch: s.pitch, passes: s.passes.into(), turn: s.turn, clean_every: 0,
    };
    let tone = if s.dots { Tone::Dots } else { Tone::Solid };
    let mark = if s.mark_dark { Mark::Dark } else { Mark::Light };
    let job = flat::plan(&page, size, recipe, tone, mark, m.spot).map_err(|e| e.to_string())?;
    // Greys are meant to be fine dots, so only solid art is checked for detail.
    let report = check::check(&page, size, mark, FINEST).map_err(|e| e.to_string())?;
    let report = if s.dots { Report { spots: vec![], ..report } } else { report };
    Ok(LbJob { linked: page.linked, ..finish(job, s.card, own, report)? })
}

fn finish(job: flat::Job, card: [u8; 3], page: (f64, f64), report: Report) -> Result<LbJob, Fail> {
    let m = flat::material("color-card").map_err(|e| e.to_string())?;
    let png = flat::preview(&job, m.spot, (card, m.colours.1)).map_err(|e| e.to_string())?;
    let size = (job.width, job.height);
    let steps: Vec<_> = job.layers.into_iter()
        .map(|l| fire::Step { speed: l.recipe.speed, power: l.recipe.power, khz: l.recipe.khz, ns: l.recipe.ns, runs: l.runs })
        .collect();
    let seconds = fire::seconds(&steps, &fire::Settings::default())?;
    let spots = report.spots.iter().map(|&Spot { x, y, w, h, gap }| LbSpot { x, y, w, h, gap }).collect();
    Ok(LbJob { spots, edge: report.edge, linked: false, steps, seconds, page, size, png })
}

fn grid() -> Result<flat::TestGrid, Fail> {
    Ok(flat::test_grid(flat::material("color-card").map_err(|e| e.to_string())?))
}

/// The test card, in the colour of `card`.
/// # Safety
/// `card` points to three bytes, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_test_card(card: *const u8, error: *mut *mut c_char) -> *mut LbJob {
    let job = guard(error, || {
        let card = card.cast::<[u8; 3]>().as_ref().ok_or("no card colour")?;
        let g = grid()?;
        let job = g.plan(None, fonts(), g.material.spot).map_err(|e| e.to_string())?;
        finish(job, *card, g.size, Report::default())
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

/// Square `i` of the test card. False past the last one.
/// # Safety
/// `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_test_cell(i: usize, out: *mut LbCell) -> bool {
    let Ok(g) = grid() else { return false };
    let Some(out) = out.as_mut() else { return false };
    let Some(c) = g.cells.get(i) else { return false };
    let r = c.recipe;
    let mut name = [0; 4];
    for (to, from) in name.iter_mut().zip(c.name.bytes().take(3)) {
        *to = from as c_char;
    }
    let setup = LbSetup {
        speed: r.speed, power: r.power, khz: r.khz, pitch: r.pitch, turn: r.turn, ns: r.ns, passes: r.passes as u16,
        dots: true, mark_dark: false, card: [0; 3],
    };
    // The square and its label above it.
    let area = LbSpot {
        x: g.size.0 / 2.0 + c.at.0 - g.cell / 2.0, y: g.size.1 / 2.0 - c.at.1 - g.cell / 2.0 - 2.2, w: g.cell, h: g.cell + 3.2, gap: false,
    };
    *out = LbCell { setup, area, name };
    true
}

/// Pulse length `i` the laser offers. False past the last one.
/// # Safety
/// `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_pulse(i: usize, out: *mut LbPulse) -> bool {
    let Some(&(ns, full_khz, max_khz)) = flat::PULSES.get(i) else { return false };
    let Some(out) = out.as_mut() else { return false };
    *out = LbPulse { ns, full_khz, max_khz };
    true
}

/// # Safety
/// `svg` points to `len` bytes, `setup` to a setup, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_plan(svg: *const u8, len: usize, setup: *const LbSetup, error: *mut *mut c_char) -> *mut LbJob {
    let job = guard(error, || {
        if svg.is_null() || setup.is_null() {
            return Err("nothing to plan".into());
        }
        plan(std::slice::from_raw_parts(svg, len), &*setup)
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

/// # Safety
/// `job` came from `lb_plan` and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn lb_info(job: *const LbJob) -> LbInfo {
    let j = &*job;
    let k = (j.size.0 / j.page.0).min(j.size.1 / j.page.1);
    LbInfo {
        seconds: j.seconds,
        page_w: j.page.0,
        page_h: j.page.1,
        width: j.size.0,
        height: j.size.1,
        fitted_w: j.page.0 * k,
        fitted_h: j.page.1 * k,
        lines: j.steps.iter().map(|s| s.runs.len()).sum(),
        png: j.png.as_ptr(),
        png_len: j.png.len(),
        spots: j.spots.as_ptr(),
        spot_count: j.spots.len(),
        edge: j.edge,
        linked: j.linked,
    }
}

/// # Safety
/// `job` came from `lb_plan`, is freed once, and is not being engraved.
#[no_mangle]
pub unsafe extern "C" fn lb_free_job(job: *mut LbJob) {
    if !job.is_null() {
        drop(Box::from_raw(job));
    }
}

#[no_mangle]
pub extern "C" fn lb_stop_new() -> *mut LbStop {
    Box::into_raw(Box::new(LbStop(AtomicBool::new(false))))
}

/// # Safety
/// `stop` came from `lb_stop_new` and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn lb_stop(stop: *mut LbStop) {
    if let Some(s) = stop.as_ref() {
        s.0.store(true, Ordering::Relaxed);
    }
}

/// # Safety
/// `stop` came from `lb_stop_new`, is freed once, and no run is using it.
#[no_mangle]
pub unsafe extern "C" fn lb_stop_free(stop: *mut LbStop) {
    if !stop.is_null() {
        drop(Box::from_raw(stop));
    }
}

#[no_mangle]
pub extern "C" fn lb_connected() -> bool {
    catch_unwind(lightbeam_board::connected).unwrap_or(false)
}

/// The app never works without the lens file: marks would land in the wrong place.
unsafe fn load(lens: *const c_char) -> Result<Lens, Fail> {
    if lens.is_null() {
        return Err("the lens file is missing".into());
    }
    Ok(Lens::load(Path::new(CStr::from_ptr(lens).to_str()?))?)
}

/// # Safety
/// `lens` is a C string, `stop` is live for the whole call, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_red_card(
    width: f64, height: f64, seconds: f64, lens: *const c_char, stop: *const LbStop, error: *mut *mut c_char,
) -> bool {
    guard(error, || {
        let stop = stop.as_ref().ok_or("no way to stop was given")?;
        if !(seconds > 0.0 && seconds <= 600.0) {
            return Err("the red light runs for up to 600 seconds".into());
        }
        if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) {
            return Err("the outline has no size".into());
        }
        let lens = load(lens)?;
        let _one = take_board()?;
        let (x, y) = (width / 2.0, height / 2.0);
        let s = red::Settings { units_per_mm: lens.units_per_mm, lens: Some(lens), ..Default::default() };
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        let card = vec![(-x, -y), (x, -y), (x, y), (-x, y), (-x, -y)];
        red::trace(&[card], &s, || stop.0.load(Ordering::Relaxed) || Instant::now() >= until)?;
        Ok(())
    })
    .is_some()
}

/// FIRES THE ENGRAVING LASER.
/// # Safety
/// As `lb_red_card`; `job` is live for the whole call and `context` suits `progress`.
#[no_mangle]
pub unsafe extern "C" fn lb_engrave(
    job: *const LbJob, lens: *const c_char, stop: *const LbStop,
    progress: Option<extern "C" fn(f64, f64, *mut c_void)>, context: *mut c_void, error: *mut *mut c_char,
) -> bool {
    guard(error, || {
        let job = job.as_ref().ok_or("nothing to engrave")?;
        let stop = stop.as_ref().ok_or("no way to stop was given")?;
        let lens = load(lens)?;
        let _one = take_board()?;
        let s = fire::Settings { units_per_mm: lens.units_per_mm, lens: Some(lens), ..Default::default() };
        fire::engrave(&job.steps, &s, || stop.0.load(Ordering::Relaxed), |done, total| {
            if let Some(p) = progress {
                p(done, total, context);
            }
        })?;
        Ok(())
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    const SOLID: LbSetup = LbSetup {
        speed: 2000.0, power: 30.0, khz: 60.0, pitch: 0.03, turn: 90.0, ns: 100, passes: 2, dots: false, mark_dark: false, card: [22, 54, 122],
    };

    fn said(e: *mut c_char) -> String {
        assert!(!e.is_null());
        let s = unsafe { CStr::from_ptr(e) }.to_str().unwrap().to_string();
        unsafe { lb_free_text(e) };
        s
    }

    #[test]
    fn plans_a_card_that_lies_on_its_side() {
        let art = br##"<svg xmlns="http://www.w3.org/2000/svg" width="83.82mm" height="53.34mm" viewBox="0 0 83.82 53.34"><rect width="83.82" height="53.34"/><rect x="30" y="20" width="10" height="10" fill="#fff"/></svg>"##;
        let mut e = null_mut();
        unsafe {
            let job = lb_plan(art.as_ptr(), art.len(), &SOLID, &mut e);
            assert!(!job.is_null() && e.is_null());
            let i = lb_info(job);
            assert_eq!((i.width, i.height), (83.82, 53.34));
            assert!((i.fitted_w - 83.82).abs() < 0.01);
            assert!((600..740).contains(&i.lines), "{}", i.lines); // 10 mm at 0.03 mm, twice.
            assert!(i.seconds > 1.0 && std::slice::from_raw_parts(i.png, i.png_len).starts_with(b"\x89PNG"));
            assert!(i.spot_count == 0 && (i.edge - 20.0).abs() < 0.1);
            lb_free_job(job);
        }
    }

    #[test]
    fn test_card_squares_carry_their_settings() {
        let mut e = null_mut();
        unsafe {
            let job = lb_test_card([22u8, 54, 122].as_ptr(), &mut e);
            assert!(!job.is_null());
            assert_eq!((lb_info(job).width, lb_info(job).height), flat::CARD);
            lb_free_job(job);
            let mut c: LbCell = std::mem::zeroed();
            assert!(lb_test_cell(10, &mut c));
            assert_eq!(CStr::from_ptr(c.name.as_ptr()).to_str().unwrap(), "C3");
            assert_eq!((c.setup.khz, c.setup.pitch), (105.0, 0.05));
            assert!(!lb_test_cell(20, &mut c));
        }
    }

    #[test]
    fn explains_bad_artwork_and_settings() {
        let mut e = null_mut();
        unsafe {
            assert!(lb_plan(b"hello".as_ptr(), 5, &SOLID, &mut e).is_null());
            assert!(!said(e).is_empty());
            let art = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9" fill="white"/></svg>"#;
            e = null_mut();
            assert!(lb_plan(art.as_ptr(), art.len(), &LbSetup { power: 130.0, ..SOLID }, &mut e).is_null());
            assert!(!said(e).is_empty());
        }
    }

    #[test]
    fn never_reaches_the_board_without_a_lens_file() {
        let stop = lb_stop_new();
        for lens in [None, Some(c"/nowhere/none.cor")] {
            let mut e = null_mut();
            unsafe {
                assert!(!lb_red_card(53.34, 83.82, 1.0, lens.map_or(std::ptr::null(), |l| l.as_ptr()), stop, &mut e));
                assert!(said(e).contains(if lens.is_some() { "none.cor" } else { "lens file" }));
            }
        }
        let mut e = null_mut();
        unsafe { assert!(!lb_red_card(f64::NAN, 83.82, 1.0, std::ptr::null(), stop, &mut e)) };
        assert!(said(e).contains("no size"));
        unsafe { lb_stop_free(stop) };
    }
}
