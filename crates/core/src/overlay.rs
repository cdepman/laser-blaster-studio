//! Text laid over the artwork: outlines in mm, right and down from the middle of the object. They
//! are always filled shapes, whatever the art under them is, and they are always marked.

use crate::check::{self, Spot};
use crate::Result;
use resvg::tiny_skia::{FillRule, LineCap, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};

/// What to keep bare around one piece of text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clear {
    /// An outline of 0.4 mm if the text lies over a photo or a fade, or nothing.
    Auto,
    Off,
    /// This far around each letter, mm.
    Outline(f64),
    /// The whole box, and this far around it, mm.
    Box(f64),
}

pub const CLEAR: f64 = 0.4;

/// One piece of text.
pub struct Item {
    /// The letters as drawn, already with their added thickness.
    letters: Vec<Path>,
    outline: Path,
    corners: [(f64, f64); 4],
    clear: Clear,
    thicker: f64,
}

/// What is known about one piece of text on its object.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Facts {
    /// It lies over a photo or a fade.
    pub over_photo: bool,
    /// Most of it lies on art that is marked too, so without clear space it is lost.
    pub lost: bool,
    /// Strokes, or gaps, too narrow to engrave cleanly.
    pub thin: bool,
    pub tight: bool,
    /// What to add to the thickness so that every stroke is wide enough, mm.
    pub add: f64,
}

/// Pieces of a path, as a drawing program gives them. Each takes 1, 1, 2, 3 and 0 points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Verb {
    Move = 0,
    Line = 1,
    Quad = 2,
    Cubic = 3,
    Close = 4,
}

/// Curves are split as finely as this many pixels to the mm needs.
const FINE: f32 = 100.0;

fn grown(path: &Path, by: f64) -> Option<Path> {
    let s = Stroke { width: 2.0 * by as f32, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
    path.stroke(&s, FINE)
}

impl Item {
    /// `thicker` is added to the width of every stroke. `corners` are those of its box, for `Clear::Box`.
    pub fn new(verbs: &[Verb], points: &[(f64, f64)], corners: [(f64, f64); 4], clear: Clear, thicker: f64) -> Result<Self> {
        let mut b = PathBuilder::new();
        let mut left = points.iter();
        let mut next = || -> Result<(f32, f32)> {
            let p = left.next().ok_or("the outline of the text is cut short")?;
            if !(p.0.abs() < 1000.0 && p.1.abs() < 1000.0) {
                return Err("the text is too far away".into());
            }
            Ok((p.0 as f32, p.1 as f32))
        };
        for v in verbs {
            match v {
                Verb::Move => { let a = next()?; b.move_to(a.0, a.1) }
                Verb::Line => { let a = next()?; b.line_to(a.0, a.1) }
                Verb::Quad => { let (a, c) = (next()?, next()?); b.quad_to(a.0, a.1, c.0, c.1) }
                Verb::Cubic => { let (a, c, d) = (next()?, next()?, next()?); b.cubic_to(a.0, a.1, c.0, c.1, d.0, d.1) }
                Verb::Close => b.close(),
            }
        }
        let wide = match clear { Clear::Outline(w) | Clear::Box(w) => w, _ => 0.0 };
        if !((0.0..=20.0).contains(&wide) && (0.0..=5.0).contains(&thicker)) || corners.iter().any(|c| !(c.0.abs() < 1000.0 && c.1.abs() < 1000.0)) {
            return Err("the clear space or the thickness of the text is out of range".into());
        }
        let outline = b.finish().ok_or("the text has no outlines")?;
        let mut letters = vec![outline.clone()];
        letters.extend(if thicker > 0.0 { grown(&outline, thicker / 2.0) } else { None });
        Ok(Self { letters, outline, corners, clear, thicker })
    }

    /// The shapes to keep bare.
    fn space(&self, clear: Clear) -> Vec<Path> {
        match clear {
            Clear::Auto | Clear::Off => vec![],
            Clear::Outline(w) => self.letters.iter().cloned().chain(grown(&self.outline, w + self.thicker / 2.0)).collect(),
            Clear::Box(w) => {
                let mut b = PathBuilder::new();
                for (i, c) in self.corners.iter().enumerate() {
                    if i == 0 { b.move_to(c.0 as f32, c.1 as f32) } else { b.line_to(c.0 as f32, c.1 as f32) }
                }
                b.close();
                let Some(p) = b.finish() else { return vec![] };
                let around = if w > 0.0 { grown(&p, w) } else { None };
                std::iter::once(p).chain(around).collect()
            }
        }
    }

    /// Strokes and gaps under `limit` mm, looked for in the letters alone. A little thicker by `add`.
    fn fine(&self, limit: f64, add: f64, size: (f64, f64)) -> Result<Vec<Spot>> {
        // Fine enough to tell a 0.25 mm stroke from a 0.22 mm one.
        const PX: f64 = 0.02;
        let mut shapes = self.letters.clone();
        shapes.extend(if add > 0.0 { grown(&self.outline, (self.thicker + add) / 2.0) } else { None });
        let mut b = shapes[0].bounds();
        for s in &shapes[1..] {
            let o = s.bounds();
            b = resvg::tiny_skia::Rect::from_ltrb(b.left().min(o.left()), b.top().min(o.top()), b.right().max(o.right()), b.bottom().max(o.bottom())).unwrap_or(b);
        }
        // Only the part on the object matters, with room around it.
        let hold = |v: f32, half: f64| (v as f64).clamp(-half - 1.0, half + 1.0);
        let (x, y) = (hold(b.left(), size.0 / 2.0) - 0.5, hold(b.top(), size.1 / 2.0) - 0.5);
        let (w, h) = (hold(b.right(), size.0 / 2.0) + 0.5 - x, hold(b.bottom(), size.1 / 2.0) + 0.5 - y);
        let (nx, ny) = ((w / PX).ceil() as usize, (h / PX).ceil() as usize);
        let k = (1.0 / PX) as f32;
        let v = mask(&shapes, (nx, ny), Transform::from_row(k, 0.0, 0.0, k, (-x / PX) as f32, (-y / PX) as f32))?;
        let set: Vec<bool> = v.iter().map(|v| *v >= 0.5).collect();
        let mut found = check::fine(&set, (nx, ny), PX, limit, 0.05, &|_| false);
        for s in &mut found {
            (s.x, s.y) = (s.x + x + size.0 / 2.0, s.y + y + size.1 / 2.0);
        }
        Ok(found)
    }
}

/// How much of each pixel the shapes cover together, 0 to 1.
fn mask(shapes: &[Path], n: (usize, usize), t: Transform) -> Result<Vec<f32>> {
    let mut m = Mask::new(n.0 as u32, n.1 as u32).ok_or("the object is empty")?;
    for s in shapes {
        m.fill_path(s, FillRule::Winding, true, t);
    }
    Ok(m.data().iter().map(|v| *v as f32 / 255.0).collect())
}

/// All the text on an object.
#[derive(Default)]
pub struct Overlay {
    items: Vec<Item>,
}

/// The overlay on one grid of pixels.
pub(crate) struct Laid {
    /// How much of each pixel is letter.
    pub letters: Vec<f32>,
    /// Pixels to keep free of art: all that the clear space touches, so no dot reaches into it.
    pub bare: Vec<bool>,
}

impl Overlay {
    pub fn new(items: Vec<Item>) -> Self {
        Self { items }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// `t` turns mm into pixels.
    pub(crate) fn lay(&self, n: (usize, usize), t: Transform) -> Result<Laid> {
        let letters: Vec<Path> = self.items.iter().flat_map(|i| i.letters.iter().cloned()).collect();
        let space: Vec<Path> = self.items.iter().flat_map(|i| i.space(i.clear)).collect();
        let bare = if space.is_empty() { vec![false; n.0 * n.1] } else { mask(&space, n, t)?.iter().map(|v| *v > 0.0).collect() };
        Ok(Laid { letters: mask(&letters, n, t)?, bare })
    }

    /// Decide what `Clear::Auto` means here, and find what will not come out well. `art` says how a
    /// pixel of the art is marked, in rows from the top left, `px` mm wide.
    pub(crate) fn settle(&mut self, size: (f64, f64), n: (usize, usize), px: f64, limit: f64, art: &dyn Fn(usize) -> Under) -> Result<(Vec<Facts>, Vec<Spot>)> {
        let k = (1.0 / px) as f32;
        let t = Transform::from_row(k, 0.0, 0.0, k, n.0 as f32 / 2.0, n.1 as f32 / 2.0);
        let (mut facts, mut spots) = (vec![], vec![]);
        for item in &mut self.items {
            let near = mask(&item.space(Clear::Outline(CLEAR)), n, t)?;
            let (mut all, mut photo, mut marked) = (0, 0, 0);
            for i in (0..near.len()).filter(|i| near[*i] >= 0.5) {
                all += 1;
                match art(i) {
                    Under::Photo => photo += 1,
                    Under::Marked => marked += 1,
                    Under::Bare => {}
                }
            }
            let over_photo = photo * 100 > all;
            if item.clear == Clear::Auto {
                item.clear = if over_photo { Clear::Outline(CLEAR) } else { Clear::Off };
            }
            let found = item.fine(limit, 0.0, size)?;
            let (thin, tight) = (found.iter().any(|s| !s.gap), found.iter().any(|s| s.gap));
            let mut add = 0.0;
            if thin {
                // The least that makes every stroke a full 0.25 mm wide.
                let (mut lo, mut hi) = (0, 25);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if item.fine(0.25, mid as f64 / 100.0, size)?.iter().any(|s| !s.gap) { lo = mid + 1 } else { hi = mid }
                }
                add = lo as f64 / 100.0;
            }
            let lost = item.clear == Clear::Off && (photo + marked) * 2 > all;
            facts.push(Facts { over_photo, lost, thin, tight, add });
            spots.extend(found);
        }
        Ok((facts, spots))
    }

    /// Whether a point, in mm from the middle, right and down, is text or its clear space.
    pub(crate) fn cover(&self, n: (usize, usize), px: f64) -> Result<Vec<bool>> {
        let k = (1.0 / px) as f32;
        let laid = self.lay(n, Transform::from_row(k, 0.0, 0.0, k, n.0 as f32 / 2.0, n.1 as f32 / 2.0))?;
        Ok(laid.letters.iter().zip(&laid.bare).map(|(l, b)| *b || *l >= 0.5).collect())
    }
}

/// What the art does under a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Under {
    Bare,
    Marked,
    Photo,
}
