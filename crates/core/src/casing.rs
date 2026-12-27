//! Artwork placed around a cartridge case: which part of it is used, how often the art repeats, and
//! where it sits. The wrapping itself is `wrap`, and what is drawn here is read from the same shapes
//! that `plan` engraves.

use crate::art::{self, Art, Line};
use crate::check::{fine, join, Spot};
use crate::plan;
use crate::preview;
use crate::profile::Profile;
use crate::scan::{Index, Region, P2};
use crate::wrap::{Fit, Seam, Wrap, Wrapped};
use crate::Result;
use std::f64::consts::TAU;

/// Clear of the extractor groove, and of the mouth. The same as the `lightbeam casing` commands.
const HEAD: f64 = 8.0;
const MOUTH: f64 = 2.3;
/// Lines and gaps narrower than this may not survive on brass, mm. An estimate until a real test.
pub const FINEST: f64 = 0.2;
/// Neighbouring repeats overlap by this, mm, so that rounding can't leave a hairline between them.
const LAP: f64 = 1e-6;

/// Where the body ends and the neck begins, mm from the head.
pub fn corners(p: &Profile) -> (f64, f64) {
    let q = p.points();
    (q[q.len().saturating_sub(3)].0, q[q.len() - 2].0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The body, shoulder and neck, or only the body.
    pub whole: bool,
    /// The pattern is the dark parts of the art, or the light ones.
    pub dark: bool,
    /// Cut everything in the area but the pattern, which stays raised.
    pub away: bool,
    /// How many times the art goes around.
    pub repeats: u32,
    /// Repeat it along the case too, over the whole area.
    pub fill: bool,
    /// 1 makes each repeat touch the next one. Smaller leaves a gap.
    pub size: f64,
    /// From the middle of the area toward the mouth, mm on the flat page.
    pub along: f64,
    /// Around the case, in turns.
    pub around: f64,
}

impl Default for Layout {
    fn default() -> Self {
        Self { whole: true, dark: true, away: false, repeats: 1, fill: false, size: 1.0, along: 0.0, around: 0.0 }
    }
}

pub fn wrap(p: &Profile, whole: bool) -> Result<Wrap> {
    Wrap::new(p, HEAD, if whole { p.length() - MOUTH } else { corners(p).0 }, Fit::Proportional)
}

/// Artwork on the case.
pub struct Casing {
    pub profile: Profile,
    pub wrap: Wrap,
    pub wrapped: Wrapped,
    pub seam: Seam,
    /// Lines and gaps that end up too fine, on the flat page in mm.
    pub spots: Vec<Spot>,
    /// The first position along the case with something too fine on it, mm from the head.
    pub fine_from: Option<f64>,
    /// The size of one repeat on the flat page, mm.
    pub tile: (f64, f64),
    /// The part of the area that is engraved, from 0 to 1.
    pub share: f64,
    /// Some of the art is past the ends of the area, where it is cut off.
    pub cut: bool,
    index: Index,
    spot: f64,
}

/// Loads art that will be `height` mm tall. What it marks to engrave is what the laser cuts.
fn load(svg: &str, height: f64, l: &Layout, spot: f64) -> Result<Art> {
    let unit = art::size(svg)?.1 / height;
    if l.dark && !l.away {
        return art::load(svg, spot * 1.5 * unit, 0.005 * unit);
    }
    // Every stroke becomes a shape here, so that what is cut and what is left can trade places.
    let mut a = match art::load(svg, 0.0, 0.005 * unit) {
        Err(e) if !l.dark && e.to_string().contains("nothing dark") => {
            // Only light art. It loads with something dark far off the page.
            use usvg::roxmltree::{Document, ParsingOptions};
            let root = Document::parse_with_options(svg, ParsingOptions { allow_dtd: true, ..Default::default() })?.root_element().range();
            // After the page there may be comments, with tags of their own. A page that is one closed tag has no art at all.
            let end = root.start + svg[root].rfind("</").ok_or("this SVG is empty")?;
            art::load(&format!("{}<path xmlns='http://www.w3.org/2000/svg' fill='#000' d='M-9e5 -9e5h1v1z'/>{}", &svg[..end], &svg[end..]), 0.0, 0.005 * unit)?
        }
        a => a?,
    };
    if a.regions.iter().all(|r| r.engrave != l.dark) {
        return Err(format!("the SVG has nothing {} to engrave", if l.dark { "dark" } else { "light" }).into());
    }
    a.regions.iter_mut().for_each(|r| r.engrave = (r.engrave == l.dark) != l.away);
    Ok(a)
}

/// Where a segment crosses the edges of a page, as fractions of it, with its end.
fn crossings(a: P2, b: P2, (w, h): (f64, f64)) -> Vec<f64> {
    let mut t = vec![1.0];
    for (from, to, far) in [(a.0, b.0, w), (a.1, b.1, h)] {
        if from != to {
            t.extend([0.0, far].map(|e| (e - from) / (to - from)).into_iter().filter(|t| *t > 0.0 && *t < 1.0));
        }
    }
    t.sort_by(f64::total_cmp);
    t
}

fn at(a: P2, b: P2, t: f64) -> P2 {
    if t == 1.0 { b } else { (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)) }
}

/// Cut art to its own page. What is outside collapses onto the edge, which leaves the inside as it was.
fn trim(a: Art) -> Art {
    let page = (a.width, a.height);
    let hold = |p: P2| (p.0.clamp(0.0, page.0), p.1.clamp(0.0, page.1));
    let within = |p: &P2| p.0 >= 0.0 && p.0 <= page.0 && p.1 >= 0.0 && p.1 <= page.1;
    let outline = |c: Vec<P2>| -> Vec<P2> {
        if c.iter().all(within) {
            return c;
        }
        let n = c.len();
        (0..n).flat_map(|i| { let (a, b) = (c[i], c[(i + 1) % n]); crossings(a, b, page).into_iter().map(move |t| hold(at(a, b, t))) }).collect()
    };
    let cut = |l: Line| -> Vec<Line> {
        let (mut out, mut run): (Vec<Line>, Vec<P2>) = (vec![], vec![]);
        for s in l.path.windows(2) {
            let mut last = 0.0;
            for t in crossings(s[0], s[1], page) {
                if within(&at(s[0], s[1], (last + t) / 2.0)) {
                    if run.is_empty() {
                        run.push(hold(at(s[0], s[1], last)));
                    }
                    run.push(hold(at(s[0], s[1], t)));
                } else if !run.is_empty() {
                    out.push(Line { path: std::mem::take(&mut run), after: l.after });
                }
                last = t;
            }
        }
        out.push(Line { path: run, after: l.after });
        out.retain(|l| l.path.len() > 1);
        out
    };
    Art {
        regions: a.regions.into_iter().map(|r| Region { contours: r.contours.into_iter().map(outline).collect(), ..r }).collect(),
        lines: a.lines.into_iter().flat_map(cut).collect(),
        ..a
    }
}

/// How the repeats lie on the flat page: the size of one with its gap, the left end of the middle one, and the first and last along the case.
fn grid(tile: (f64, f64), page: (f64, f64), l: &Layout) -> ((f64, f64), f64, (i64, i64)) {
    let tall = page.1 / l.repeats as f64;
    let cell = (tall * tile.0 / tile.1, tall);
    let left = (page.0 - cell.0) / 2.0 + l.along;
    let ends = if l.fill { ((-left / cell.0).floor() as i64, ((page.0 - left) / cell.0).ceil() as i64 - 1) } else { (0, 0) };
    (cell, left, ends)
}

/// The whole flat page, one full turn tall, with every repeat of the art on it.
fn place(tile: &Art, page: (f64, f64), l: &Layout, around: f64) -> Art {
    let (n, size) = (l.repeats as i64, l.size);
    let (cell, left, ends) = grid((tile.width, tile.height), page, l);
    let shift = around.rem_euclid(1.0) * n as f64;
    let mut spots = vec![];
    // One more turn above, for the art that comes back in at the top.
    for i in -n..n {
        if (i as f64 + 1.0 + shift) * cell.1 > 0.0 && (i as f64 + shift) * cell.1 < page.1 {
            spots.extend((ends.0..=ends.1).map(|j| (j as f64, i as f64)).filter(|s| left + (s.0 + 1.0) * cell.0 > 0.0 && left + s.0 * cell.0 < page.0));
        }
    }
    // Worked out the same way from either side, so that repeats meet exactly.
    let on = |v: f64, long: f64, i: f64, cell: f64| {
        if size < 1.0 {
            (i + (1.0 - size) / 2.0 + v / long * size) * cell
        } else if v <= 0.0 {
            i * cell - LAP
        } else if v >= long {
            (i + 1.0) * cell + LAP
        } else {
            (i + v / long) * cell
        }
    };
    let put = |p: &P2, s: (f64, f64)| (left + on(p.0, tile.width, s.0, cell.0), on(p.1, tile.height, s.1 + shift, cell.1));
    let mut out = Art { width: page.0, height: page.1, regions: vec![], lines: vec![] };
    if l.away {
        // The whole area, which the pattern then clears again.
        let (a, b) = ((-1.0, -1.0), (page.0 + 1.0, page.1 + 1.0));
        out.regions.push(Region { contours: vec![vec![a, (b.0, a.1), b, (a.0, b.1)]], even_odd: false, engrave: true });
    }
    // Repeats never lie over each other, so each shape and all its copies are one.
    let mut first = vec![];
    for r in &tile.regions {
        first.push(out.regions.len());
        let copy = |s: &(f64, f64)| r.contours.iter().map(|c| c.iter().map(|p| put(p, *s)).collect()).collect::<Vec<Vec<P2>>>();
        if r.even_odd {
            out.regions.extend(spots.iter().map(|s| Region { contours: copy(s), ..r.clone() }));
        } else {
            out.regions.push(Region { contours: spots.iter().flat_map(copy).collect(), ..r.clone() });
        }
    }
    first.push(out.regions.len());
    for s in &spots {
        out.lines.extend(tile.lines.iter().map(|t| Line { path: t.path.iter().map(|p| put(p, *s)).collect(), after: first[t.after] }));
    }
    out
}

impl Casing {
    pub fn new(svg: &str, l: &Layout) -> Result<Self> {
        Self::on(Profile::bmg50(), svg, l)
    }

    /// The same on a case of another size.
    pub fn on(profile: Profile, svg: &str, l: &Layout) -> Result<Self> {
        if !(1..=200).contains(&l.repeats) || !(l.size > 0.0 && l.size <= 1.0) || !l.along.is_finite() || !l.around.is_finite() {
            return Err("these numbers don't fit on a casing".into());
        }
        let spot = plan::Recipe::default().spot;
        let wrap = wrap(&profile, l.whole)?;
        let page = wrap.page();
        let own = art::size(svg)?;
        let (cell, left, ends) = grid(own, page, l);
        let size = l.size;
        // Each repeat costs time, and thousands of them would be dust.
        if (ends.1 - ends.0 + 1) * l.repeats as i64 > 4000 {
            return Err("that is more repeats than fit on a casing. Use fewer around".into());
        }
        let tile = trim(load(svg, cell.1 * size, l, spot)?);
        let wrapped = wrap.apply(&place(&tile, page, l, l.around));
        // The repeats join at the page's edges when nothing is turned, which is where the seam check looks.
        let seam = if l.around.rem_euclid(1.0) == 0.0 { wrapped.seam() } else { wrap.apply(&place(&tile, page, l, 0.0)).seam() };
        let index = Index::new(&wrapped.regions, 0.0, wrap.surface_length());
        let gap = cell.0 * (1.0 - size) / 2.0;
        let cut = !l.fill && (left + gap < -0.05 || left + cell.0 - gap > page.0 + 0.05);
        let mut c = Self { profile, wrap, wrapped, seam, spots: vec![], fine_from: None, tile: (cell.0 * size, cell.1 * size), share: 0.0, cut, index, spot };
        c.look();
        if c.share == 0.0 && c.wrapped.lines.is_empty() || l.away && c.share > 0.9999 {
            return Err("the art is off the casing, so there is nothing to engrave".into());
        }
        Ok(c)
    }

    /// Finds what is too fine. The page shrinks toward the mouth, so each part has its own limit on it.
    fn look(&mut self) {
        const PX: f64 = 0.05;
        let page = self.wrap.page();
        let (nx, ny) = ((page.0 / PX) as usize, (page.1 / PX) as usize);
        let marks: Vec<bool> = self.flat(nx, ny, false).iter().map(|v| *v > 127).collect();
        let (z0, z1) = (self.wrap.z0, self.wrap.z1);
        // By the metal's own area, which shrinks both ways toward the mouth.
        let (mut on, mut all) = (0.0, 0.0);
        for x in 0..nx {
            let r = self.profile.radius(self.at((x as f64 + 0.5) / nx as f64, 0.0).0);
            on += r * r * (0..ny).filter(|y| marks[y * nx + x]).count() as f64;
            all += r * r * ny as f64;
        }
        self.share = on / all;
        let (body, neck) = corners(&self.profile);
        let mut stops = vec![z0, (z0 + body) / 2.0, body, (body + neck) / 2.0, neck, z1];
        stops.retain(|z| *z <= z1);
        stops.dedup();
        for s in stops.windows(2) {
            let (r, _) = self.profile.radius_range(s[0], s[1]);
            let shrink = r / self.profile.radius(z0);
            // A little room on both sides, so that nothing is lost where two parts meet.
            let x = |z: f64| self.wrap.page_of_z(z) * nx as f64;
            let (a, b) = ((x(s[0]) - 12.0).max(0.0) as usize, ((x(s[1]) + 12.0) as usize).min(nx));
            let (from, to) = (x(s[0]) as usize, x(s[1]) as usize);
            let part: Vec<bool> = marks.chunks(nx).flat_map(|row| &row[a..b]).copied().collect();
            let w = b - a;
            let skip = |i: usize| !(from..to).contains(&(i % w + a));
            // Counted in whole pixels, everything looks up to one pixel wider than it is.
            let found = fine(&part, (w, ny), PX, FINEST / shrink + PX, 0.06 / (shrink * shrink), &skip);
            if self.fine_from.is_none() {
                self.fine_from = found.iter().map(|f| self.at(((f.x + a as f64 * PX) / page.0).clamp(0.0, 1.0), 0.0).0).min_by(f64::total_cmp);
            }
            self.spots.extend(found.into_iter().map(|f| Spot { x: f.x + a as f64 * PX, ..f }));
        }
        self.spots = join(std::mem::take(&mut self.spots));
    }

    /// The place on the case under a point of the flat page, both from 0 to 1: (mm from the head, angle).
    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        (self.wrap.z_of_s(self.wrap.s_of_page(x)), y * TAU)
    }

    /// Whether a place on the case is engraved, by the shapes the planner uses.
    pub fn marked(&self, z: f64, theta: f64) -> bool {
        self.index.coverage(self.wrap.s_of_z(z)).iter().any(|s| s.0 <= theta && theta < s.1)
    }

    /// How much of each pixel is engraved, from 0 to 255. Across is the flat page.
    pub fn flat(&self, w: usize, h: usize, lines: bool) -> Vec<u8> {
        self.draw(w, h, lines, |f| self.wrap.s_of_page(f), |s| self.wrap.page_of_z(self.wrap.z_of_s(s)))
    }

    /// The same, but across is the distance along the metal, as the skin of a solid model needs it.
    pub fn skin(&self, w: usize, h: usize) -> Vec<u8> {
        let l = self.wrap.surface_length();
        self.draw(w, h, true, |f| f * l, |s| s / l)
    }

    fn draw(&self, w: usize, h: usize, lines: bool, s_of: impl Fn(f64) -> f64, x_of: impl Fn(f64) -> f64) -> Vec<u8> {
        const SUB: usize = 3;
        let mut out = vec![0f32; w * h];
        for x in 0..w {
            for k in 0..SUB {
                for (a, b) in self.index.coverage(s_of((x as f64 + (k as f64 + 0.5) / SUB as f64) / w as f64)) {
                    let (a, b) = (a.max(0.0) / TAU * h as f64, b.min(TAU) / TAU * h as f64);
                    for y in a as usize..(b.ceil().max(0.0) as usize).min(h) {
                        out[y * w + x] += ((b.min(y as f64 + 1.0) - a.max(y as f64)) as f32 / SUB as f32).max(0.0);
                    }
                }
            }
        }
        for l in self.wrapped.lines.iter().filter(|_| lines) {
            let masked = l.after < self.index.len();
            for s in l.path.windows(2) {
                let (p, q) = ((x_of(s[0].0) * w as f64, s[0].1 / TAU * h as f64), (x_of(s[1].0) * w as f64, s[1].1 / TAU * h as f64));
                let n = ((q.0 - p.0).hypot(q.1 - p.1) * 2.0).ceil().max(1.0) as usize;
                for i in 0..=n {
                    let t = i as f64 / n as f64;
                    let m = at(s[0], s[1], t);
                    if !(0.0..=TAU).contains(&m.1) || masked && self.index.cleared(m, l.after) {
                        continue;
                    }
                    // As wide as the beam on the case, and never under a pixel, so that it shows.
                    let r = self.profile.radius(self.wrap.z_of_s(m.0));
                    let (rx, ry) = ((self.spot / 2.0 * w as f64 / self.wrap.surface_length()).max(0.6), (self.spot / 2.0 / (TAU * r) * h as f64).max(0.6));
                    let c = at(p, q, t);
                    for y in (c.1 - ry - 1.0).floor() as i64..=(c.1 + ry + 1.0) as i64 {
                        for x in (c.0 - rx - 1.0).floor().max(0.0) as i64..=((c.0 + rx + 1.0) as i64).min(w as i64 - 1) {
                            let d = ((x as f64 + 0.5 - c.0) / rx).hypot((y as f64 + 0.5 - c.1) / ry);
                            let v = ((1.0 - d) * rx.min(ry) + 0.5).clamp(0.0, 1.0) as f32;
                            let o = &mut out[y.rem_euclid(h as i64) as usize * w + x as usize];
                            *o = o.max(v);
                        }
                    }
                }
            }
        }
        out.into_iter().map(|v| (v.min(1.0) * 255.0).round() as u8).collect()
    }
}

/// How a skin catches the light, as if its marks were cut in: 4 bytes a pixel, for a normal map.
/// The depth is only an illustration.
pub fn relief(skin: &[u8], w: usize, h: usize, strength: f32) -> Vec<u8> {
    // Soften the walls, or they would be thinner than a pixel.
    let row = |v: &[f32], y: usize, x: usize| (v[y * w + x.saturating_sub(1)] + 2.0 * v[y * w + x] + v[y * w + (x + 1).min(w - 1)]) / 4.0;
    let col = |v: &[f32], y: usize, x: usize| (v[(y + h - 1) % h * w + x] + 2.0 * v[y * w + x] + v[(y + 1) % h * w + x]) / 4.0;
    let mut v: Vec<f32> = skin.iter().map(|m| *m as f32 / 255.0).collect();
    for _ in 0..2 {
        v = (0..w * h).map(|i| row(&v, i / w, i % w)).collect();
        v = (0..w * h).map(|i| col(&v, i / w, i % w)).collect();
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            // Marks go down, so the surface leans toward them.
            let dx = (v[y * w + (x + 1).min(w - 1)] - v[y * w + x.saturating_sub(1)]) * strength;
            let dy = (v[(y + 1) % h * w + x] - v[(y + h - 1) % h * w + x]) * strength;
            let n = (dx * dx + dy * dy + 1.0).sqrt();
            out.extend([dx / n, dy / n, 1.0 / n].map(|c| ((c * 0.5 + 0.5) * 255.0).round() as u8));
            out.push(255);
        }
    }
    out
}

/// A good first layout for some art: which part it was drawn for, light or dark, and small enough to fit.
pub fn start(svg: &str) -> Result<Layout> {
    let p = Profile::bmg50();
    let own = art::size(svg)?;
    let shape = own.0 / own.1;
    let is = |page: (f64, f64)| (shape / (page.0 / page.1) - 1.0).abs() < 0.01;
    let (body, whole) = (wrap(&p, false)?.page(), wrap(&p, true)?.page());
    let mut l = Layout { whole: !is(body), ..Default::default() };
    // The loader measures in pixels, 96 to an inch.
    let mm = 25.4 / 96.0;
    let times = (whole.1 / (own.1 * mm)).round();
    if times >= 2.0 && own.0 * mm < whole.0 / 2.0 {
        // A small tile covers everything, at about the size it was drawn.
        (l.repeats, l.fill) = (times.min(40.0) as u32, true);
    } else if !is(body) && !is(whole) {
        l.size = ((whole.0 / whole.1 / shape).min(1.0) * 100.0).floor().max(1.0) / 100.0;
    }
    // Card art is light on dark, and engraving its background would cover the whole case. What runs along the edges is the background.
    let light = Layout { dark: false, ..l };
    l.dark = load(svg, own.1, &light, 0.0).is_err() || load(svg, own.1, &Layout { dark: true, ..l }, 0.0).is_ok_and(|a| edges(&a) < 0.75);
    Ok(l)
}

/// How much of the art's outer edge is engraved, from 0 to 1.
fn edges(a: &Art) -> f64 {
    let index = Index::new(&a.regions, 0.0, a.width);
    let (near, h) = (0.005, a.height);
    let ends: f64 = [near, 1.0 - near].iter().map(|x| index.coverage(x * a.width).iter().map(|s| (s.1.min(h) - s.0.max(0.0)).max(0.0) / h).sum::<f64>()).sum();
    let sides: usize = (0..200).map(|i| {
        let spans = index.coverage((i as f64 + 0.5) / 200.0 * a.width);
        [near, 1.0 - near].iter().filter(|y| spans.iter().any(|s| s.0 <= *y * h && *y * h < s.1)).count()
    }).sum();
    (ends + sides as f64 / 200.0) / 4.0
}

/// Letters of plain strokes on a 4 x 6 grid. A template can't have live text: it would have to be outlined first.
fn letter(c: char) -> &'static str {
    match c {
        'B' => "M0 0V6H3L4 5V4L3 3H0H3L4 2V1L3 0Z",
        'C' => "M4 1L3 0H1L0 1V5L1 6H3L4 5",
        'D' => "M0 0V6H2L4 4V2L2 0Z",
        'E' => "M4 0H0V6H4M0 3H3",
        'H' => "M0 0V6M4 0V6M0 3H4",
        'K' => "M0 0V6M4 0L0 3L4 6",
        'L' => "M0 0V6H4",
        'N' => "M0 6V0L4 6V0",
        'O' => "M1 0H3L4 1V5L3 6H1L0 5V1Z",
        'R' => "M0 6V0H3L4 1V2L3 3H0H2L4 6",
        'S' => "M4 1L3 0H1L0 1V2L1 3H3L4 4V5L3 6H1L0 5",
        'U' => "M0 0V5L1 6H3L4 5V0",
        'Y' => "M0 0L2 3L4 0M2 3V6",
        _ => "",
    }
}

/// A blank page for the case at true size, with its parts drawn and named. The guides are never engraved.
pub fn template(whole: bool) -> Result<String> {
    let p = Profile::bmg50();
    let w = wrap(&p, whole)?;
    let page = w.page();
    let (body, neck) = corners(&p);
    let mut names = String::new();
    for (name, from, to) in [("BODY", w.z0, body), ("SHOULDER", body, neck), ("NECK", neck, w.z1)] {
        if to > w.z1 + 1e-9 || from >= to {
            continue;
        }
        let (a, b) = (w.page_of_z(from) * page.0, w.page_of_z(to) * page.0);
        let k = ((b - a - 1.0) / (name.len() as f64 * 5.5)).min(0.4);
        let left = (a + b) / 2.0 - (name.len() as f64 * 5.5 - 1.5) * k / 2.0;
        for (i, c) in name.chars().enumerate() {
            names += &format!("<path transform='translate({:.3} 1.5) scale({k:.4})' stroke-width='0.5' d='{}'/>\n", left + i as f64 * 5.5 * k, letter(c));
        }
    }
    let t = preview::template(&p, &w);
    let end = t.find("</g>").ok_or("the template has no guides")?;
    Ok(format!("{}{names}{}", &t[..end], &t[end..]))
}
