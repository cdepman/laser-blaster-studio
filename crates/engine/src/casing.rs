//! Cartridge cases, for the app to show. A case is a type of its own: nothing here makes an `LbJob`, which is all that
//! the calls that move the laser take.
use crate::{guard, Fail, LbSpot};
use lightbeam_core::casing::{self, Casing, Layout};
use lightbeam_core::profile::Profile;
use std::ffi::{c_char, CString};
use std::ptr::null_mut;

pub struct LbCasing(Casing);

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbLayout {
    pub size: f64,
    pub along: f64,
    pub around: f64,
    pub repeats: u32,
    pub whole: bool,
    pub dark: bool,
    pub away: bool,
    pub fill: bool,
}

impl From<LbLayout> for Layout {
    fn from(l: LbLayout) -> Self {
        Layout { whole: l.whole, dark: l.dark, away: l.away, repeats: l.repeats, fill: l.fill, size: l.size, along: l.along, around: l.around }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LbCasingInfo {
    pub page_w: f64,
    pub page_h: f64,
    pub z0: f64,
    pub z1: f64,
    pub body: f64,
    pub neck: f64,
    pub tile_w: f64,
    pub tile_h: f64,
    pub share: f64,
    pub fine_from: f64,
    pub spot_count: usize,
    pub cut: bool,
    pub meets: bool,
}

pub(crate) unsafe fn text<'a>(svg: *const u8, len: usize) -> Result<&'a str, Fail> {
    if svg.is_null() {
        return Err("there is no art".into());
    }
    std::str::from_utf8(std::slice::from_raw_parts(svg, len)).map_err(|_| "this SVG is not plain text; export it again".into())
}

/// # Safety
/// `svg` points to `len` bytes, `out` is writable, and `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_start(svg: *const u8, len: usize, out: *mut LbLayout, error: *mut *mut c_char) -> bool {
    guard(error, || {
        let l = casing::start(text(svg, len)?).map_err(|e| e.to_string())?;
        let out = out.as_mut().ok_or("nowhere to put it")?;
        *out = LbLayout { size: l.size, along: l.along, around: l.around, repeats: l.repeats, fill: l.fill, whole: l.whole, dark: l.dark, away: l.away };
        Ok(())
    })
    .is_some()
}

/// # Safety
/// As `lb_casing_start`; `layout` points to a layout.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_new(svg: *const u8, len: usize, layout: *const LbLayout, error: *mut *mut c_char) -> *mut LbCasing {
    let made = guard(error, || {
        let svg = text(svg, len)?;
        let l = *layout.as_ref().ok_or("nothing to plan")?;
        Ok(LbCasing(Casing::new(svg, &l.into()).map_err(|e| e.to_string())?))
    });
    made.map_or(null_mut(), |c| Box::into_raw(Box::new(c)))
}

/// # Safety
/// `c` is null or came from `lb_casing_new`, and is freed once.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_free(c: *mut LbCasing) {
    if !c.is_null() {
        drop(Box::from_raw(c));
    }
}

/// # Safety
/// For this and the rest, `c` is null or live, and every other pointer is writable.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_info(c: *const LbCasing) -> LbCasingInfo {
    let Some(LbCasing(c)) = c.as_ref() else { return Default::default() };
    let (page, (body, neck)) = (c.wrap.page(), casing::corners(&c.profile));
    LbCasingInfo {
        page_w: page.0, page_h: page.1, z0: c.wrap.z0, z1: c.wrap.z1, body, neck, tile_w: c.tile.0, tile_h: c.tile.1,
        share: c.share, fine_from: c.fine_from.unwrap_or(-1.0), spot_count: c.spots.len(), cut: c.cut, meets: c.seam.is_clean(),
    }
}

/// # Safety
/// As `lb_casing_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_spot(c: *const LbCasing, i: usize, out: *mut LbSpot) -> bool {
    let (Some(s), Some(out)) = (c.as_ref().and_then(|c| c.0.spots.get(i)), out.as_mut()) else { return false };
    *out = LbSpot { x: s.x, y: s.y, w: s.w, h: s.h, gap: s.gap };
    true
}

/// # Safety
/// As `lb_casing_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_at(c: *const LbCasing, x: f64, y: f64, z: *mut f64, turn: *mut f64) -> bool {
    let (Some(LbCasing(c)), Some(z), Some(turn)) = (c.as_ref(), z.as_mut(), turn.as_mut()) else { return false };
    let at = c.at(x.clamp(0.0, 1.0), y);
    (*z, *turn) = (at.0, at.1 / std::f64::consts::TAU);
    true
}

/// # Safety
/// As `lb_casing_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_page(c: *const LbCasing, z: f64) -> f64 {
    c.as_ref().map_or(0.0, |c| c.0.wrap.page_of_z(z))
}

/// # Safety
/// As `lb_casing_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_skin_z(c: *const LbCasing, f: f64) -> f64 {
    c.as_ref().map_or(0.0, |c| c.0.wrap.z_of_s(f.clamp(0.0, 1.0) * c.0.wrap.surface_length()))
}

/// # Safety
/// As `lb_casing_info`.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_marked(c: *const LbCasing, z: f64, turn: f64) -> bool {
    c.as_ref().is_some_and(|c| c.0.marked(z, turn.rem_euclid(1.0) * std::f64::consts::TAU))
}

/// # Safety
/// As `lb_casing_info`; `out` holds `w * h` bytes.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_draw(c: *const LbCasing, skin: bool, w: usize, h: usize, out: *mut u8) -> bool {
    guard(null_mut(), || {
        let c = &c.as_ref().ok_or("nothing to draw")?.0;
        if out.is_null() || !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return Err("nowhere to draw".into());
        }
        let v = if skin { c.skin(w, h) } else { c.flat(w, h, true) };
        std::slice::from_raw_parts_mut(out, w * h).copy_from_slice(&v);
        Ok(())
    })
    .is_some()
}

/// # Safety
/// `skin` holds `w * h` bytes and `out` four times that.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_relief(skin: *const u8, w: usize, h: usize, strength: f32, out: *mut u8) -> bool {
    guard(null_mut(), || {
        if skin.is_null() || out.is_null() || !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return Err("nowhere to draw".into());
        }
        let v = casing::relief(std::slice::from_raw_parts(skin, w * h), w, h, strength);
        std::slice::from_raw_parts_mut(out, w * h * 4).copy_from_slice(&v);
        Ok(())
    })
    .is_some()
}

/// # Safety
/// `z` and `r` are writable.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_point(i: usize, z: *mut f64, r: *mut f64) -> bool {
    let (p, Some(z), Some(r)) = (Profile::bmg50(), z.as_mut(), r.as_mut()) else { return false };
    let Some(q) = p.points().get(i) else { return false };
    (*z, *r) = *q;
    true
}

#[no_mangle]
pub extern "C" fn lb_casing_radius(z: f64) -> f64 {
    Profile::bmg50().radius(z)
}

/// Free the result with `lb_free_text`.
/// # Safety
/// `error` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn lb_casing_template(whole: bool, error: *mut *mut c_char) -> *mut c_char {
    guard(error, || Ok(CString::new(casing::template(whole).map_err(|e| e.to_string())?)?)).map_or(null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_casing_goes_through_the_app_boundary() {
        let svg = include_bytes!("../../../app/Resources/Casing sample.svg");
        let (mut l, mut e) = (LbLayout::default(), null_mut());
        unsafe {
            assert!(lb_casing_start(svg.as_ptr(), svg.len(), &mut l, &mut e) && e.is_null());
            assert_eq!((l.repeats, l.fill, l.whole), (4, true, true));
            let c = lb_casing_new(svg.as_ptr(), svg.len(), &l, &mut e);
            let i = lb_casing_info(c);
            assert!(i.meets && !i.cut && i.spot_count == 0 && i.fine_from < 0.0 && (i.page_w - 101.15).abs() < 0.01 && (0.2..0.8).contains(&i.share), "{i:?}");
            let (mut z, mut t) = (0.0, 0.0);
            for n in 0..500 {
                let (x, y) = ((n as f64 * 0.618).fract(), (n as f64 * 0.414).fract());
                assert!(lb_casing_at(c, x, y, &mut z, &mut t) && (lb_casing_page(c, z) - x).abs() < 1e-9 && (t - y).abs() < 1e-12);
            }
            let (w, h) = (300, 200);
            let (mut skin, mut out) = (vec![0u8; w * h], vec![0u8; w * h * 4]);
            assert!(lb_casing_draw(c, true, w, h, skin.as_mut_ptr()) && skin.contains(&255) && skin.contains(&0));
            assert!(lb_casing_relief(skin.as_ptr(), w, h, 1.0, out.as_mut_ptr()) && out.chunks(4).all(|p| p[2] > 127 && p[3] == 255));
            assert!(!lb_casing_draw(c, true, 0, h, skin.as_mut_ptr()));
            lb_casing_free(c);
            l.repeats = 0;
            assert!(lb_casing_new(svg.as_ptr(), svg.len(), &l, &mut e).is_null() && !e.is_null());
            crate::lb_free_text(e);
            assert_eq!(lb_casing_info(std::ptr::null()).page_w, 0.0);
            let t = lb_casing_template(true, null_mut());
            assert!(!t.is_null());
            crate::lb_free_text(t);
        }
    }
}
