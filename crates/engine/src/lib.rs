//! What the Mac app links to. Plain C functions over the planner and the board driver; the header
//! is app/Sources/CLightBeam/include/lightbeam.h. There is deliberately no command or address that a script could use to
//! fire: only the app's own window calls `lb_engrave`.
mod casing;
mod desk;
mod rotary;

use lightbeam_board::{fire, lens::Lens, red};
use lightbeam_core::burn::{self, Beam, Burn};
use lightbeam_core::contour;
use lightbeam_core::check::{self, Report, Spot};
use lightbeam_core::flat::{self, Fonts, Mark, Parts, Recipe, Style};
use lightbeam_core::overlay::{Clear, Facts, Item, Overlay, Verb};
use lightbeam_core::silver;
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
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
pub struct LbRecipe {
    pub speed: f64,
    pub power: f64,
    pub khz: f64,
    pub pitch: f64,
    pub turn: f64,
    pub ns: u16,
    pub passes: u16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LbSetup {
    /// For shapes, and for even greys, which become spaced lines.
    pub solid: LbRecipe,
    /// For photos and fades, which become dots.
    pub photo: LbRecipe,
    /// 0 lets each part of the art decide, 1 draws it all as shapes, 2 as dots.
    pub style: u8,
    pub mark_dark: bool,
    /// The card is silver, so `solid` and `photo` darken it: always one pass, on lines as fine as the mirrors can place.
    pub silver: bool,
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
    pub spots: *const LbSpot,
    pub spot_count: usize,
    pub edge: f64,
    pub linked: bool,
    /// The page around a card was left out.
    pub cropped: bool,
    /// Which recipes the job uses.
    pub solid: bool,
    pub photo: bool,
    /// How much of the dye a filled area should lose, from 0 to 1. An estimate.
    pub strength: f64,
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

/// One piece of text over the art, as outlines in mm, right and down from the middle of the card.
#[repr(C)]
pub struct LbText {
    /// 0 starts a line at the next point, 1 draws a straight one to it, 2 and 3 curves with 2 and 3
    /// points, and 4 closes it, with none.
    pub verbs: *const u8,
    pub verb_count: usize,
    /// Right and down, in turn: two numbers a point.
    pub points: *const f64,
    pub point_count: usize,
    /// The corners of its box, in order, for clear space of that shape.
    pub corners: [f64; 8],
    /// 0 lets the art decide, 1 is none, 2 an outline and 3 a box, `clear_mm` wide.
    pub clear: u8,
    pub clear_mm: f64,
    /// Added to the width of every stroke, mm.
    pub thicker: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbTextFacts {
    /// It lies over a photo or a fade.
    pub over_photo: bool,
    /// It lies on art that is engraved too, with no clear space, so it can't be read.
    pub lost: bool,
    /// It has strokes, or gaps, too narrow to engrave cleanly.
    pub thin: bool,
    pub tight: bool,
    /// What to add to `thicker` to make every stroke wide enough, mm.
    pub add: f64,
}

/// One square of the test card.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LbCell {
    pub recipe: LbRecipe,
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
    cropped: bool,
    solid: bool,
    photo: bool,
    steps: Vec<fire::Step>,
    seconds: f64,
    page: (f64, f64),
    size: (f64, f64),
    /// The same steps with their times, for pictures.
    path: Arc<burn::Path>,
    strength: f64,
    texts: Vec<Facts>,
    /// For a silver card, whose lines have to land on whole steps of the mirrors.
    silver: bool,
    /// What the red light follows, in the same mm as the lines: right and away from the middle.
    shapes: Vec<Vec<flat::Pt>>,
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

/// The page in an SVG, and the size of the card it goes on.
fn open(svg: &[u8]) -> Result<(flat::Page, (f64, f64), &str), Fail> {
    let text = std::str::from_utf8(svg).map_err(|_| "this SVG is not plain text; export it again")?;
    let page = flat::Page::new(text, None, fonts()).map_err(|e| {
        let e = e.to_string();
        // Our own message about a missing font is worth reading; a parser's is not.
        if e.contains("font") { e } else { "this file isn't a working SVG. Export it again from your design program".into() }
    })?.crop_to_card();
    let own = page.size();
    let size = if own.0 > own.1 { (flat::CARD.1, flat::CARD.0) } else { flat::CARD };
    Ok((page, size, text))
}

fn plan(svg: &[u8], s: &LbSetup, texts: Vec<Item>) -> Result<LbJob, Fail> {
    let m = flat::material(if s.silver { "silver-card" } else { "color-card" }).map_err(|e| e.to_string())?;
    let (page, size, _) = open(svg)?;
    let own = page.size();
    let mut over = Overlay::new(texts);
    let recipe = |r: LbRecipe| Recipe {
        speed: r.speed, power: r.power, khz: r.khz, ns: r.ns, pitch: r.pitch, passes: r.passes.into(), turn: r.turn, clean_every: 0,
    };
    let style = match s.style { 1 => Style::Shapes, 2 => Style::Dots, _ => Style::Mixed };
    let mark = if s.mark_dark { Mark::Dark } else { Mark::Light };
    let parts = Parts::new(&page, size, mark, style).map_err(|e| e.to_string())?;
    let (facts, thin) = if over.is_empty() { Default::default() } else { parts.settle(&page, &mut over, size, mark, FINEST).map_err(|e| e.to_string())? };
    let (mut lines, mut dots) = (recipe(s.solid), recipe(s.photo));
    if s.silver {
        (lines, dots) = (silver::rows(lines, false).map_err(|e| e.to_string())?, silver::rows(dots, true).map_err(|e| e.to_string())?);
    }
    let job = flat::plan_with(&page, &parts, &over, size, lines, dots, mark, m.spot).map_err(|e| e.to_string())?;
    let fine = if s.silver { Some(silver::fill(&job, &recipe(s.solid), &recipe(s.photo)).map_err(|e| e.to_string())?) } else { None };
    let mut report = check::look(&page, Some(&parts), Some(&over), size, mark, FINEST).map_err(|e| e.to_string())?;
    report.spots.extend(thin);
    let (solid, photo) = (parts.has_solid() || !over.is_empty(), parts.has_photo());
    let removes = |used: bool, r: LbRecipe| {
        if used { Beam { speed: r.speed, power: r.power, khz: r.khz, ns: r.ns }.removes(r.pitch, r.passes.into()) } else { 1.0 }
    };
    // How dark silver gets isn't known until its test card is engraved.
    let strength = if s.silver { 1.0 } else { removes(solid, s.solid).min(removes(photo, s.photo)) };
    Ok(LbJob { linked: page.linked, cropped: page.cropped(), solid, photo, strength, texts: facts, silver: s.silver, ..finish(job, fine, own, report)? })
}

/// `fine` is what the laser draws, if that is not `job` itself. Pictures are made from `job`.
fn finish(job: flat::Job, fine: Option<flat::Job>, page: (f64, f64), report: Report) -> Result<LbJob, Fail> {
    let size = (job.width, job.height);
    let shapes = contour::shapes(&job.layers, size);
    let steps = |job: flat::Job| -> Vec<_> {
        job.layers.into_iter()
            .map(|l| fire::Step { speed: l.recipe.speed, power: l.recipe.power, khz: l.recipe.khz, ns: l.recipe.ns, runs: l.runs })
            .collect()
    };
    let (shown, fine) = (steps(job), fine.map(steps));
    let s = fire::Settings::default();
    let seconds = fire::seconds(fine.as_ref().unwrap_or(&shown), &s)?;
    let beam = |s: &fire::Step| Beam { speed: s.speed, power: s.power, khz: s.khz, ns: s.ns };
    // Each line waits for the mirrors to settle, then for the beam to come on and go off.
    let pause = 8e-5 + (s.on_delay + s.off_delay) as f64 * 1e-6;
    let path = Arc::new(burn::Path::new(shown.iter().map(|s| (beam(s), &s.runs[..])), s.travel, pause, seconds));
    let spots = report.spots.iter().map(|&Spot { x, y, w, h, gap }| LbSpot { x, y, w, h, gap }).collect();
    let steps = fine.unwrap_or(shown);
    Ok(LbJob { spots, edge: report.edge, linked: false, cropped: false, solid: true, photo: true, steps, seconds, page, size, path, strength: 1.0, texts: vec![], silver: false, shapes })
}

fn grid() -> Result<flat::TestGrid, Fail> {
    Ok(flat::test_grid(flat::material("color-card").map_err(|e| e.to_string())?))
}

/// The test card.
/// # Safety
/// `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_test_card(error: *mut *mut c_char) -> *mut LbJob {
    let job = guard(error, || {
        let g = grid()?;
        let job = g.plan(None, fonts(), g.material.spot).map_err(|e| e.to_string())?;
        finish(job, None, g.size, Report::default())
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

/// The test card for silver.
/// # Safety
/// `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_silver_card(error: *mut *mut c_char) -> *mut LbJob {
    let job = guard(error, || {
        // The test card has every line of its squares, and no photo.
        Ok(LbJob { silver: true, photo: false, ..finish(silver::test_card(fonts()).map_err(|e| e.to_string())?, None, flat::CARD, Report::default())? })
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

/// Square `i` of the test card for silver. False past the last one.
/// # Safety
/// `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_silver_cell(i: usize, out: *mut LbCell) -> bool {
    let (Some(c), Some(out)) = (silver::test_cells().into_iter().nth(i), out.as_mut()) else { return false };
    let side = silver::side();
    *out = cell(&c, LbSpot { x: flat::CARD.0 / 2.0 + c.at.0 - side / 2.0, y: flat::CARD.1 / 2.0 - c.at.1 - side / 2.0, w: side, h: side, gap: false });
    true
}

fn cell(c: &flat::Cell, area: LbSpot) -> LbCell {
    let r = c.recipe;
    let mut name = [0; 4];
    for (to, from) in name.iter_mut().zip(c.name.bytes().take(3)) {
        *to = from as c_char;
    }
    LbCell { recipe: LbRecipe { speed: r.speed, power: r.power, khz: r.khz, pitch: r.pitch, turn: r.turn, ns: r.ns, passes: r.passes as u16 }, area, name }
}

/// Square `i` of the test card. False past the last one.
/// # Safety
/// `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_test_cell(i: usize, out: *mut LbCell) -> bool {
    let Ok(g) = grid() else { return false };
    let Some(out) = out.as_mut() else { return false };
    let Some(c) = g.cells.get(i) else { return false };
    // The square and its label above it.
    let area = LbSpot {
        x: g.size.0 / 2.0 + c.at.0 - g.cell / 2.0, y: g.size.1 / 2.0 - c.at.1 - g.cell / 2.0 - 2.2, w: g.cell, h: g.cell + 3.2, gap: false,
    };
    *out = cell(c, area);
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
        plan(std::slice::from_raw_parts(svg, len), &*setup, vec![])
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

/// The same with text over the art, last on top.
/// # Safety
/// As `lb_plan`; `texts` points to `count` texts, whose own pointers match their counts.
#[no_mangle]
pub unsafe extern "C" fn lb_plan_text(
    svg: *const u8, len: usize, setup: *const LbSetup, texts: *const LbText, count: usize, error: *mut *mut c_char,
) -> *mut LbJob {
    let job = guard(error, || {
        if svg.is_null() || setup.is_null() || texts.is_null() && count > 0 {
            return Err("nothing to plan".into());
        }
        let texts = if count == 0 { &[] } else { std::slice::from_raw_parts(texts, count) };
        plan(std::slice::from_raw_parts(svg, len), &*setup, texts.iter().map(|t| item(t)).collect::<Result<_, _>>()?)
    });
    job.map_or(std::ptr::null_mut(), |j| Box::into_raw(Box::new(j)))
}

unsafe fn item(t: &LbText) -> Result<Item, Fail> {
    if t.verbs.is_null() || t.points.is_null() {
        return Err("the text has no outlines".into());
    }
    let verbs = std::slice::from_raw_parts(t.verbs, t.verb_count).iter().map(|v| match v {
        0 => Ok(Verb::Move), 1 => Ok(Verb::Line), 2 => Ok(Verb::Quad), 3 => Ok(Verb::Cubic), 4 => Ok(Verb::Close),
        _ => Err("the outline of the text is damaged"),
    });
    let numbers = t.point_count.checked_mul(2).ok_or("the text has too many points")?;
    let points: Vec<_> = std::slice::from_raw_parts(t.points, numbers).chunks(2).map(|p| (p[0], p[1])).collect();
    let c = t.corners;
    let clear = match t.clear { 0 => Clear::Auto, 2 => Clear::Outline(t.clear_mm), 3 => Clear::Box(t.clear_mm), _ => Clear::Off };
    Ok(Item::new(&verbs.collect::<Result<Vec<_>, _>>()?, &points, [(c[0], c[1]), (c[2], c[3]), (c[4], c[5]), (c[6], c[7])], clear, t.thicker)?)
}

/// What the plan found out about text `i`. False past the last one.
/// # Safety
/// `job` is null or came from a plan here and has not been freed, and `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_text_facts(job: *const LbJob, i: usize, out: *mut LbTextFacts) -> bool {
    let (Some(j), Some(out)) = (job.as_ref(), out.as_mut()) else { return false };
    let Some(&Facts { over_photo, lost, thin, tight, add }) = j.texts.get(i) else { return false };
    *out = LbTextFacts { over_photo, lost, thin, tight, add };
    true
}

/// Corner `i` of closed shape `shape` that `lb_red_art` traces, in mm from the card's top left. False
/// past the last corner, which is the first one again, and past the last shape.
/// # Safety
/// As `lb_text_facts`; `x` and `y` are writable.
#[no_mangle]
pub unsafe extern "C" fn lb_outline(job: *const LbJob, shape: usize, i: usize, x: *mut f64, y: *mut f64) -> bool {
    let (Some(j), Some(x), Some(y)) = (job.as_ref(), x.as_mut(), y.as_mut()) else { return false };
    let Some(p) = j.shapes.get(shape).and_then(|s| s.get(i)) else { return false };
    (*x, *y) = (j.size.0 / 2.0 + p.0, j.size.1 / 2.0 - p.1);
    true
}

/// The size of the card some artwork goes on, mm. False if the artwork can't be read.
/// # Safety
/// `svg` points to `len` bytes, and `width` and `height` are writable.
#[no_mangle]
pub unsafe extern "C" fn lb_card_size(svg: *const u8, len: usize, width: *mut f64, height: *mut f64) -> bool {
    let (Some(w), Some(h)) = (width.as_mut(), height.as_mut()) else { return false };
    if svg.is_null() {
        return false;
    }
    let Ok(Ok((_, size, _))) = catch_unwind(AssertUnwindSafe(|| open(std::slice::from_raw_parts(svg, len)))) else { return false };
    (*w, *h) = size;
    true
}

/// The size of an upright card, mm.
/// # Safety
/// `width` and `height` are null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_card(width: *mut f64, height: *mut f64) {
    let (Some(w), Some(h)) = (width.as_mut(), height.as_mut()) else { return };
    (*w, *h) = flat::CARD;
}

/// The radius of the corners of an object this big, mm. 0 if they are square.
#[no_mangle]
pub extern "C" fn lb_corner(width: f64, height: f64) -> f64 {
    flat::corner((width, height))
}

/// The SVG with `group`, some SVG in mm right and down from the middle of the card, drawn over it.
/// Free the result with `lb_free_text`.
/// # Safety
/// `svg` and `group` point to `len` and `group_len` bytes, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_svg_with(svg: *const u8, len: usize, group: *const u8, group_len: usize, error: *mut *mut c_char) -> *mut c_char {
    let out = guard(error, || {
        if svg.is_null() || group.is_null() {
            return Err("nothing to export".into());
        }
        let (page, size, text) = open(std::slice::from_raw_parts(svg, len))?;
        let group = std::str::from_utf8(std::slice::from_raw_parts(group, group_len))?;
        Ok(CString::new(page.add_to(text, group, size).map_err(|e| e.to_string())?)?)
    });
    out.map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// `job` is null, which gives all zeros, or came from `lb_plan` and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn lb_info(job: *const LbJob) -> LbInfo {
    let Some(j) = job.as_ref() else { return std::mem::zeroed() };
    let k = flat::fit(j.page, j.size);
    LbInfo {
        seconds: j.seconds,
        page_w: j.page.0,
        page_h: j.page.1,
        width: j.size.0,
        height: j.size.1,
        fitted_w: j.page.0 * k,
        fitted_h: j.page.1 * k,
        lines: j.steps.iter().map(|s| s.runs.len()).sum(),
        spots: j.spots.as_ptr(),
        spot_count: j.spots.len(),
        edge: j.edge,
        linked: j.linked,
        cropped: j.cropped,
        solid: j.solid,
        photo: j.photo,
        strength: j.strength,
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

/// A picture of part of the card during the job, `px` mm a pixel, with its top left corner at
/// (`left`, `top`) mm from that of the card. Null if the numbers make no sense.
/// # Safety
/// `job` is null or came from `lb_plan` or `lb_test_card` and has not been freed. The picture may outlive it.
#[no_mangle]
pub unsafe extern "C" fn lb_burn_new(job: *const LbJob, left: f64, top: f64, width: usize, height: usize, px: f64) -> *mut Burn {
    let burn = catch_unwind(AssertUnwindSafe(|| {
        let j = job.as_ref()?;
        let ok = (1..=4000).contains(&width) && (1..=4000).contains(&height) && (0.005..=1.0).contains(&px) && left.is_finite() && top.is_finite();
        ok.then(|| Burn::new(j.path.clone(), (left - j.size.0 / 2.0, j.size.1 / 2.0 - top), (width, height), px))
    }));
    burn.ok().flatten().map_or(std::ptr::null_mut(), |b| Box::into_raw(Box::new(b)))
}

/// Draw the card as it looks `seconds` into the job. Quickest when going forward.
/// # Safety
/// `burn` came from `lb_burn_new` and is used by one thread at a time, `card` and `mark` point to three
/// bytes each, and `out` to 4 bytes for each pixel.
#[no_mangle]
pub unsafe extern "C" fn lb_burn_draw(burn: *mut Burn, seconds: f64, card: *const u8, mark: *const u8, out: *mut u8) -> bool {
    let (Some(b), Some(card), Some(mark)) = (burn.as_mut(), card.cast::<[u8; 3]>().as_ref(), mark.cast::<[u8; 3]>().as_ref()) else { return false };
    if out.is_null() || !seconds.is_finite() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        b.to(seconds);
        b.picture(*card, *mark, std::slice::from_raw_parts_mut(out, b.size.0 * b.size.1 * 4));
    }))
    .is_ok()
}

/// # Safety
/// `burn` came from `lb_burn_new`, is freed once, and is not being drawn.
#[no_mangle]
pub unsafe extern "C" fn lb_burn_free(burn: *mut Burn) {
    if !burn.is_null() {
        drop(Box::from_raw(burn));
    }
}

/// Where the laser is `seconds` into the job, in mm from the top left of the card.
/// # Safety
/// `job` came from `lb_plan` or `lb_test_card` and has not been freed, and `x` and `y` are writable.
#[no_mangle]
pub unsafe extern "C" fn lb_burn_at(job: *const LbJob, seconds: f64, x: *mut f64, y: *mut f64) -> bool {
    let (Some(j), Some(x), Some(y)) = (job.as_ref(), x.as_mut(), y.as_mut()) else { return false };
    let Some(p) = j.path.at(seconds) else { return false };
    (*x, *y) = (j.size.0 / 2.0 + p.0, j.size.1 / 2.0 - p.1);
    true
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

/// Red light only, around and around closed shapes, dark between them: mm right and away from the middle.
unsafe fn red_light(shapes: &[Vec<flat::Pt>], seconds: f64, lens: *const c_char, stop: *const LbStop) -> Result<(), Fail> {
    let stop = stop.as_ref().ok_or("no way to stop was given")?;
    if !(seconds > 0.0 && seconds <= 600.0) {
        return Err("the red light runs for up to 600 seconds".into());
    }
    let lens = load(lens)?;
    let _one = take_board()?;
    let s = red::Settings { units_per_mm: lens.units_per_mm, lens: Some(lens), ..Default::default() };
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    red::trace(shapes, &s, || stop.0.load(Ordering::Relaxed) || Instant::now() >= until)?;
    Ok(())
}

/// The red light around the shapes a job would engrave.
/// # Safety
/// As `lb_red_card`; `job` is live for the whole call.
#[no_mangle]
pub unsafe extern "C" fn lb_red_art(
    job: *const LbJob, seconds: f64, lens: *const c_char, stop: *const LbStop, error: *mut *mut c_char,
) -> bool {
    guard(error, || {
        let shapes = job.as_ref().map(|j| &j.shapes[..]).filter(|s| !s.is_empty());
        red_light(shapes.ok_or("there is nothing to trace")?, seconds, lens, stop)
    })
    .is_some()
}

/// # Safety
/// `lens` is a C string, `stop` is live for the whole call, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_red_card(
    width: f64, height: f64, seconds: f64, lens: *const c_char, stop: *const LbStop, error: *mut *mut c_char,
) -> bool {
    guard(error, || {
        if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) {
            return Err("the outline has no size".into());
        }
        red_light(&[flat::outline((width, height))], seconds, lens, stop)
    })
    .is_some()
}

/// Mirror units per mm for a job. The planner put silver's lines on whole steps, so those are engraved at its
/// own scale. The lens file must be made for the same one, to within half a step across a card.
fn scale(job: &LbJob, lens: &Lens) -> Result<f64, Fail> {
    if !job.silver {
        return Ok(lens.units_per_mm);
    }
    if job.photo {
        return Err("photos and fades can't be engraved on silver yet".into());
    }
    let own = 1.0 / silver::STEP;
    if (lens.units_per_mm - own).abs() * flat::CARD.1 / 2.0 > 0.5 {
        return Err("this lens file is for another lens than the one silver cards are planned for".into());
    }
    Ok(own)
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
        let units_per_mm = scale(job, &lens)?;
        let _one = take_board()?;
        let s = fire::Settings { units_per_mm, lens: Some(lens), ..Default::default() };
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

    const SHAPES: LbRecipe = LbRecipe { speed: 2000.0, power: 30.0, khz: 60.0, pitch: 0.03, turn: 90.0, ns: 100, passes: 2 };
    const SETUP: LbSetup = LbSetup {
        solid: SHAPES, photo: LbRecipe { pitch: 0.05, turn: 0.0, passes: 1, ..SHAPES }, style: 0, mark_dark: false, silver: false,
    };

    fn said(e: *mut c_char) -> String {
        assert!(!e.is_null());
        let s = unsafe { CStr::from_ptr(e) }.to_str().unwrap().to_string();
        unsafe { lb_free_text(e) };
        s
    }

    #[test]
    fn the_driver_and_the_planner_agree_on_pulses() {
        assert!(flat::PULSES.iter().map(|p| (p.0, p.2)).eq(fire::MOST_KHZ));
    }

    #[test]
    fn plans_a_card_that_lies_on_its_side() {
        let art = br##"<svg xmlns="http://www.w3.org/2000/svg" width="83.82mm" height="53.34mm" viewBox="0 0 83.82 53.34"><rect width="83.82" height="53.34"/><rect x="30" y="20" width="10" height="10" fill="#fff"/></svg>"##;
        let mut e = null_mut();
        unsafe {
            let job = lb_plan(art.as_ptr(), art.len(), &SETUP, &mut e);
            assert!(!job.is_null() && e.is_null());
            let i = lb_info(job);
            assert_eq!((i.width, i.height), (flat::CARD.1, flat::CARD.0));
            // Art made for the old card size keeps its size.
            assert!((i.fitted_w - 83.82).abs() < 0.01);
            assert!((600..740).contains(&i.lines), "{}", i.lines); // 10 mm at 0.03 mm, twice.
            assert!(i.seconds > 1.0 && i.strength > 0.99);
            assert!(i.spot_count == 0 && (i.edge - 20.32).abs() < 0.1);
            let (mut x, mut y) = (0.0, 0.0);
            assert!(lb_burn_at(job, i.seconds, &mut x, &mut y) && (30.79..40.99).contains(&x) && (20.22..30.42).contains(&y));

            // 14 mm from 2 mm outside the square, which the bigger card moved by (0.89, 0.32): it starts 20 pixels in and is 100 wide.
            const CARD: [u8; 3] = [22, 54, 122];
            let burn = lb_burn_new(job, 28.89, 18.32, 140, 140, 0.1);
            assert!(!burn.is_null());
            let mut out = vec![0u8; 140 * 140 * 4];
            let mut look = |t: f64| {
                assert!(lb_burn_draw(burn, t, CARD.as_ptr(), [214, 214, 210].as_ptr(), out.as_mut_ptr()));
                assert!(out.chunks(4).all(|p| p[3] == 255));
                let at = |x: usize, y: usize| out[(y * 140 + x) * 4];
                (out.chunks(4).all(|p| p[..3] == CARD), at(70, 40), at(70, 100), at(4, 4))
            };
            assert!(look(0.0).0);
            // The first of the two passes goes down the square.
            let (_, top, bottom, _) = look(i.seconds / 4.0);
            assert!(top > 200 && bottom == CARD[0], "{top} {bottom}");
            lb_free_job(job);
            let (_, top, bottom, corner) = look(i.seconds);
            assert!(top > 200 && bottom > 200 && corner == CARD[0], "{top} {bottom} {corner}");
            lb_burn_free(burn);
            assert!(lb_burn_new(std::ptr::null(), 0.0, 0.0, 10, 10, 0.1).is_null());
            assert_eq!(lb_info(std::ptr::null()).lines, 0);
        }
    }

    #[test]
    fn shapes_and_photos_each_get_their_own_settings() {
        let shape = r##"<rect x="5" y="5" width="12" height="12" fill="#fff"/>"##;
        let fade = r##"<linearGradient id="g"><stop stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient><rect x="10" y="40" width="30" height="30" fill="url(#g)"/>"##;
        // Whether each recipe is used, the power of each step, and the strength.
        let look = |art: &str, style: u8| unsafe {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="53.34mm" height="83.82mm" viewBox="0 0 53.34 83.82"><rect width="53.34" height="83.82"/>{art}</svg>"##);
            let mut e = null_mut();
            let setup = LbSetup { photo: LbRecipe { power: 5.0, ..SETUP.photo }, style, ..SETUP };
            let job = lb_plan(svg.as_ptr(), svg.len(), &setup, &mut e);
            assert!(!job.is_null());
            let i = lb_info(job);
            let out = (i.solid, i.photo, (*job).steps.iter().map(|s| s.power).collect::<Vec<_>>(), i.strength);
            lb_free_job(job);
            out
        };
        let (solid, photo, powers, strength) = look(shape, 0);
        assert!(solid && !photo && powers == [30.0, 30.0] && strength > 0.7, "{powers:?} {strength}");
        let (solid, photo, powers, strength) = look(fade, 0);
        assert!(!solid && photo && powers == [5.0] && strength < 0.7, "{powers:?} {strength}");
        let both = format!("{shape}{fade}");
        let (solid, photo, powers, strength) = look(&both, 0);
        assert!(solid && photo && powers == [30.0, 30.0, 5.0] && strength < 0.7, "{powers:?} {strength}");
        let (solid, photo, powers, strength) = look(&both, 1);
        assert!(solid && !photo && powers == [30.0, 30.0] && strength > 0.7, "{powers:?} {strength}");
        let (solid, photo, powers, strength) = look(&both, 2);
        assert!(!solid && photo && powers == [5.0] && strength < 0.7, "{powers:?} {strength}");
    }

    #[test]
    fn text_is_planned_over_art_and_on_its_own() {
        let verbs = [0u8, 1, 1, 1, 4];
        let points = [-5.0, -2.0, 5.0, -2.0, 5.0, 2.0, -5.0, 2.0];
        let text = |clear: u8, verbs: &[u8]| LbText {
            verbs: verbs.as_ptr(), verb_count: verbs.len(), points: points.as_ptr(), point_count: 4, corners: points, clear, clear_mm: 0.4, thicker: 0.0,
        };
        let blank = br#"<svg xmlns="http://www.w3.org/2000/svg" width="53.34mm" height="83.82mm" viewBox="0 0 53.34 83.82"/>"#;
        let fade = br##"<svg xmlns="http://www.w3.org/2000/svg" width="53.34mm" height="83.82mm" viewBox="0 0 53.34 83.82"><linearGradient id="g"><stop stop-color="#222"/><stop offset="1" stop-color="#fff"/></linearGradient><rect width="53.34" height="83.82" fill="url(#g)"/></svg>"##;
        let mut e = null_mut();
        unsafe {
            // Nothing on a blank card, until it has text.
            assert!(lb_plan(blank.as_ptr(), blank.len(), &SETUP, &mut e).is_null());
            said(e);
            e = null_mut();
            for style in 0..3 {
                for mark_dark in [false, true] {
                    let setup = LbSetup { style, mark_dark, ..SETUP };
                    let job = lb_plan_text(blank.as_ptr(), blank.len(), &setup, &text(0, &verbs), 1, &mut e);
                    assert!(!job.is_null());
                    let i = lb_info(job);
                    assert!(i.solid && (460..475).contains(&i.lines) && i.spot_count == 0, "{}", i.lines);
                    lb_free_job(job);
                }
            }
            let job = lb_plan_text(fade.as_ptr(), fade.len(), &SETUP, [text(0, &verbs), text(1, &verbs)].as_ptr(), 2, &mut e);
            let mut f = LbTextFacts::default();
            assert!(lb_text_facts(job, 0, &mut f) && f.over_photo && !f.lost);
            assert!(lb_text_facts(job, 1, &mut f) && f.over_photo && f.lost);
            assert!(!lb_text_facts(job, 2, &mut f));
            assert!(lb_info(job).solid && lb_info(job).photo);
            lb_free_job(job);
            // Outlines that don't add up are refused, not guessed at.
            assert!(lb_plan_text(blank.as_ptr(), blank.len(), &SETUP, &text(0, &[0, 3, 3, 4]), 1, &mut e).is_null());
            assert!(said(e).contains("outline"));
            let group = b"<path d='M0 0h1v1z'/>";
            e = null_mut();
            let out = lb_svg_with(blank.as_ptr(), blank.len(), group.as_ptr(), group.len(), &mut e);
            assert!(said(out).ends_with("</g></svg>"));
        }
    }

    #[test]
    fn the_outline_is_where_the_art_is() {
        // 12 by 6 mm in one corner of a card on its side.
        let art = br##"<svg xmlns="http://www.w3.org/2000/svg" width="85.6mm" height="53.98mm" viewBox="0 0 85.6 53.98"><rect width="85.6" height="53.98"/><rect x="60" y="7" width="12" height="6" fill="#fff"/></svg>"##;
        let mut e = null_mut();
        unsafe {
            let job = lb_plan(art.as_ptr(), art.len(), &SETUP, &mut e);
            let (mut x, mut y, mut all) = (0.0, 0.0, vec![]);
            while lb_outline(job, 0, all.len(), &mut x, &mut y) {
                all.push((x, y));
            }
            assert!(all.len() < 20 && all[0] == all[all.len() - 1], "{all:?}");
            for (want, got) in [
                (60.0, all.iter().map(|p| p.0).fold(f64::MAX, f64::min)), (72.0, all.iter().map(|p| p.0).fold(f64::MIN, f64::max)),
                (7.0, all.iter().map(|p| p.1).fold(f64::MAX, f64::min)), (13.0, all.iter().map(|p| p.1).fold(f64::MIN, f64::max)),
            ] {
                assert!((want - got).abs() < 0.1, "{want} {got}");
            }
            assert!(!lb_outline(job, 1, 0, &mut x, &mut y));
            lb_free_job(job);
            assert!(!lb_outline(std::ptr::null(), 0, 0, &mut x, &mut y));
        }
    }

    #[test]
    fn test_card_squares_carry_their_settings() {
        let mut e = null_mut();
        unsafe {
            let job = lb_test_card(&mut e);
            assert!(!job.is_null());
            assert_eq!((lb_info(job).width, lb_info(job).height), flat::CARD);
            lb_free_job(job);
            let mut c: LbCell = std::mem::zeroed();
            assert!(lb_test_cell(10, &mut c));
            assert_eq!(CStr::from_ptr(c.name.as_ptr()).to_str().unwrap(), "C3");
            assert_eq!((c.recipe.khz, c.recipe.pitch), (105.0, 0.05));
            assert!(!lb_test_cell(20, &mut c));
        }
    }

    #[test]
    fn silver_is_drawn_dark_on_whole_steps() {
        assert_eq!(silver::STEP, 1.0 / lightbeam_board::lens::UNITS_PER_MM);
        let mut e = null_mut();
        unsafe {
            let job = lb_silver_card(&mut e);
            let j = job.as_ref().unwrap();
            let long: f64 = j.steps.iter().flat_map(|s| &s.runs).map(|(a, b)| (b.0 - a.0).abs()).sum();
            println!("silver test card: {:.0} s, {} lines, {:.1} m", j.seconds, lb_info(job).lines, long / 1000.0);
            assert!((40.0..90.0).contains(&j.seconds));
            lb_free_job(job);
            let mut c: LbCell = std::mem::zeroed();
            assert!(lb_silver_cell(7, &mut c) && CStr::from_ptr(c.name.as_ptr()).to_str().unwrap() == "C2");
            assert_eq!((c.recipe.ns, c.recipe.khz, c.recipe.power, c.recipe.pitch), (9, 250.0, 45.0, silver::STEP));
            assert!(lb_silver_cell(29, &mut c) && !lb_silver_cell(30, &mut c));

            // A dark square with a fade beside it, on a light card.
            let art = br##"<svg xmlns="http://www.w3.org/2000/svg" width="53.98mm" height="85.6mm" viewBox="0 0 53.98 85.6"><rect width="53.98" height="85.6" fill="#fff"/><rect x="10" y="20" width="10" height="10"/><linearGradient id="g"><stop stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient><rect x="10" y="50" width="20" height="10" fill="url(#g)"/></svg>"##;
            let r = LbRecipe { speed: 1500.0, power: 45.0, khz: 200.0, pitch: 0.0024, turn: 90.0, ns: 9, passes: 2 };
            let job = lb_plan(art.as_ptr(), art.len(), &LbSetup { solid: r, photo: r, style: 0, mark_dark: true, silver: true }, &mut e);
            assert!(!job.is_null(), "{}", said(e));
            let j = &*job;
            assert!(j.solid && j.photo && j.steps.len() == 2 && j.strength == 1.0);
            assert!((4100..4200).contains(&j.steps[0].runs.len()), "{}", j.steps[0].runs.len()); // 10 mm, once.
            for (a, b) in j.steps.iter().flat_map(|s| &s.runs) {
                let u = a.1 / silver::STEP;
                assert!(a.1 == b.1 && (u - u.round()).abs() < 1e-6);
            }
            lb_free_job(job);
        }
    }

    #[test]
    fn silver_refuses_greys_photos_and_other_lenses() {
        let r = LbRecipe { speed: 1500.0, power: 45.0, khz: 200.0, pitch: 0.0024, turn: 0.0, ns: 9, passes: 1 };
        let plan = |art: &str, style: u8| unsafe {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="53.98mm" height="85.6mm" viewBox="0 0 53.98 85.6"><rect x="5" y="5" width="6" height="6"/>{art}</svg>"##);
            let mut e = null_mut();
            let job = lb_plan(svg.as_ptr(), svg.len(), &LbSetup { solid: r, photo: r, style, mark_dark: true, silver: true }, &mut e);
            if job.is_null() { Err(said(e)) } else { Ok(Box::from_raw(job)) }
        };
        for style in 0..2 {
            assert!(plan(r##"<rect x="20" y="30" width="10" height="10" fill="#808080"/>"##, style).is_err_and(|e| e.contains("greys")));
        }
        let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../jcz150.cor");
        let Ok(mut lens) = Lens::load(&real) else { return println!("no lens file here, so its scale was not checked") };
        let shape = plan("", 0).unwrap();
        // Every step across a card lands on the next whole one, with the scale that is used.
        for units in [scale(&shape, &lens).unwrap(), lens.units_per_mm] {
            let at = |k: i32| (32768.0 + k as f64 * silver::STEP * units).round() as i32;
            assert!((-17809..17809).all(|k| at(k + 1) - at(k) == 1), "{units}");
        }
        let fade = r##"<linearGradient id="g"><stop stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient><rect x="10" y="50" width="20" height="10" fill="url(#g)"/>"##;
        assert!(scale(&plan(fade, 0).unwrap(), &lens).is_err_and(|e| e.to_string().contains("photos")));
        lens.units_per_mm *= 1.001;
        assert!(scale(&shape, &lens).is_err_and(|e| e.to_string().contains("another lens")));
    }

    #[test]
    fn explains_bad_artwork_and_settings() {
        let mut e = null_mut();
        unsafe {
            assert!(lb_plan(b"hello".as_ptr(), 5, &SETUP, &mut e).is_null());
            assert!(!said(e).is_empty());
            let art = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9" fill="white"/></svg>"#;
            e = null_mut();
            assert!(lb_plan(art.as_ptr(), art.len(), &LbSetup { solid: LbRecipe { power: 130.0, ..SHAPES }, ..SETUP }, &mut e).is_null());
            assert!(!said(e).is_empty());
        }
    }

    #[test]
    fn never_reaches_the_board_without_a_lens_file() {
        let stop = lb_stop_new();
        for lens in [None, Some(c"/nowhere/none.cor")] {
            let mut e = null_mut();
            unsafe {
                assert!(!lb_red_card(flat::CARD.0, flat::CARD.1, 1.0, lens.map_or(std::ptr::null(), |l| l.as_ptr()), stop, &mut e));
                assert!(said(e).contains(if lens.is_some() { "none.cor" } else { "lens file" }));
            }
        }
        // An outline of the art takes the same way, and there has to be some art.
        let mut e = null_mut();
        unsafe {
            assert!(!lb_red_art(std::ptr::null(), 1.0, c"/nowhere/none.cor".as_ptr(), stop, &mut e));
            assert!(said(e).contains("nothing to trace"));
            let job = lb_test_card(&mut e);
            assert!(!lb_red_art(job, 1.0, c"/nowhere/none.cor".as_ptr(), stop, &mut e));
            assert!(said(e).contains("none.cor"));
            lb_free_job(job);
        }
        let mut e = null_mut();
        unsafe { assert!(!lb_red_card(f64::NAN, flat::CARD.1, 1.0, std::ptr::null(), stop, &mut e)) };
        assert!(said(e).contains("no size"));
        unsafe { lb_stop_free(stop) };
    }
}
