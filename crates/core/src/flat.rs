//! Flat stock: turn any SVG into straight laser runs.
//!
//! The page is drawn to pixels as wide as the line spacing, so text, pictures and gradients
//! all work. Tone comes from how many dots there are, never from changing the power.
//! Positions are (right, away) in mm from the middle of the page.

use crate::Result;
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, Mutex};

pub const CARD: (f64, f64) = (53.34, 83.82);

/// What the laser does in one pass. Which settings suit a metal is found with a test grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    /// mm/s
    pub speed: f64,
    /// Percent of full power.
    pub power: f64,
    pub khz: f64,
    /// Pulse length.
    pub ns: u16,
    /// Distance between lines, mm.
    pub pitch: f64,
    pub passes: usize,
    /// Degrees the lines turn on each pass, so grooves do not build up.
    pub turn: f64,
    /// A light, fast pass after this many passes, to clear melted metal. 0 for never.
    pub clean_every: usize,
}

/// Pulse length in ns, lowest rate for full power and highest rate in kHz, from JPT's manual
/// for the YDFLP-60-M7-M-R. Below the lowest rate the source gives less power than asked.
pub const PULSES: [(u16, f64, f64); 16] = [
    (2, 1950.0, 4000.0),
    (4, 1350.0, 4000.0),
    (6, 975.0, 4000.0),
    (9, 600.0, 4000.0),
    (13, 412.0, 3000.0),
    (20, 225.0, 3000.0),
    (30, 187.0, 3000.0),
    (45, 150.0, 2000.0),
    (60, 135.0, 2000.0),
    (80, 112.0, 2000.0),
    (100, 105.0, 1000.0),
    (150, 57.0, 1000.0),
    (200, 45.0, 1000.0),
    (250, 42.0, 900.0),
    (350, 40.0, 600.0),
    (500, 30.0, 500.0),
];

impl Recipe {
    pub fn check(&self) -> Result<()> {
        let Some(&(_, _, max)) = PULSES.iter().find(|p| p.0 == self.ns) else {
            let all: Vec<_> = PULSES.iter().map(|p| p.0.to_string()).collect();
            return Err(format!("the laser has no {} ns pulse; use one of {}", self.ns, all.join(", ")).into());
        };
        let bad = |what: &str, lo: f64, hi: f64| Err(format!("{what} must be between {lo} and {hi}").into());
        if !(self.khz >= 1.0 && self.khz <= max) {
            return bad(&format!("pulse rate at {} ns", self.ns), 1.0, max);
        }
        if !(self.speed >= 10.0 && self.speed <= 8000.0) {
            return bad("speed", 10.0, 8000.0);
        }
        if !(self.power > 0.0 && self.power <= 100.0) {
            return bad("power", 0.0, 100.0);
        }
        if !(self.pitch >= 0.005 && self.pitch <= 1.0) {
            return bad("line spacing", 0.005, 1.0);
        }
        if !(1..=500).contains(&self.passes) {
            return bad("passes", 1.0, 500.0);
        }
        if !self.turn.is_finite() {
            return Err("the turn between passes must be a number".into());
        }
        Ok(())
    }

    /// The lowest rate that still gives full power, if this recipe is below it.
    pub fn below_full_power(&self) -> Option<f64> {
        PULSES.iter().find(|p| p.0 == self.ns && self.khz < p.1).map(|p| p.1)
    }

    fn cleaning() -> Self {
        Self { speed: 3000.0, power: 20.0, khz: 100.0, ns: 200, pitch: 0.025, passes: 1, turn: 0.0, clean_every: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Greys become fine dots.
    Dots,
    /// Every point is either marked fully or left alone. For depth.
    Solid,
}

/// Which part of the artwork the laser marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    pub name: &'static str,
    pub recipe: Recipe,
    pub tone: Tone,
    pub mark: Mark,
    /// Width of one laser line, mm. An estimate until it is measured on the metal.
    pub spot: f64,
    /// Preview colours of the bare surface and of the mark.
    pub colours: ([u8; 3], [u8; 3]),
}

/// Starting points. Only the colour card's laser values are proven, in LightBurn.
pub const MATERIALS: [Material; 3] = [
    // What owners of 60 W MOPAs with a 150 mm lens report for deep brass (omglaser.com).
    Material {
        name: "brass",
        recipe: Recipe { speed: 2000.0, power: 90.0, khz: 45.0, ns: 200, pitch: 0.025, passes: 10, turn: 37.0, clean_every: 10 },
        tone: Tone::Solid,
        mark: Mark::Dark,
        spot: 0.05,
        colours: ([205, 164, 84], [86, 58, 26]),
    },
    // Proven on blue, black and red cards on this laser, with 0.03 mm crossed lines for solids
    // and 0.07 mm for photos. The spacing here is between the two and is not proven.
    Material {
        name: "color-card",
        recipe: Recipe { speed: 2000.0, power: 30.0, khz: 60.0, ns: 100, pitch: 0.05, passes: 1, turn: 0.0, clean_every: 0 },
        tone: Tone::Dots,
        mark: Mark::Light,
        spot: 0.065,
        colours: ([24, 25, 29], [214, 214, 210]),
    },
    // ComMarker's black on anodized: 500 mm/s, 100%, 30 kHz, 10 ns, 0.01 mm. 9 ns is the nearest pulse.
    Material {
        name: "silver-card",
        recipe: Recipe { speed: 500.0, power: 100.0, khz: 30.0, ns: 9, pitch: 0.02, passes: 1, turn: 0.0, clean_every: 0 },
        tone: Tone::Dots,
        mark: Mark::Dark,
        spot: 0.05,
        colours: ([200, 202, 205], [48, 47, 46]),
    },
];

pub fn material(name: &str) -> Result<Material> {
    MATERIALS.iter().find(|m| m.name == name).copied().ok_or_else(|| {
        let all: Vec<_> = MATERIALS.iter().map(|m| m.name).collect();
        format!("unknown material '{name}'; use {}", all.join(", ")).into()
    })
}

pub type Pt = (f64, f64);

/// Laser on from the first point to the second.
pub type Run = (Pt, Pt);

/// One pass over one piece of art.
#[derive(Debug, Clone)]
pub struct Layer {
    pub recipe: Recipe,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub width: f64,
    pub height: f64,
    pub layers: Vec<Layer>,
}

/// Artwork ready to draw at any size and angle.
pub struct Page {
    tree: usvg::Tree,
    /// It has a picture that is linked, not embedded.
    pub linked: bool,
}

pub struct Fonts(Arc<usvg::fontdb::Database>);

impl Fonts {
    pub fn system() -> Self {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        let has = |db: &usvg::fontdb::Database, name: &str| db.faces().any(|f| f.families.iter().any(|x| x.0 == name));
        let pick = |names: &[&str]| names.iter().find(|n| has(&db, n)).map(|n| n.to_string());
        let sans = pick(&["Helvetica", "Arial", "Inter", "DejaVu Sans"]);
        let serif = pick(&["Times New Roman", "Times", "DejaVu Serif"]);
        let mono = pick(&["Menlo", "Courier New", "DejaVu Sans Mono"]);
        if let Some(n) = sans {
            db.set_sans_serif_family(n);
        }
        if let Some(n) = serif {
            db.set_serif_family(n);
        }
        if let Some(n) = mono {
            db.set_monospace_family(n);
        }
        Self(Arc::new(db))
    }

    fn has(&self, family: &usvg::FontFamily) -> bool {
        match family {
            usvg::FontFamily::Named(n) => self.0.faces().any(|f| f.families.iter().any(|x| x.0.eq_ignore_ascii_case(n))),
            _ => !self.0.is_empty(),
        }
    }
}

/// Leaves out the template's guides, and says if any picture left is linked. Drawing programs keep
/// a layer's name as its id or as inkscape:label, and may add a number to it.
fn tidy(svg: &str) -> (std::borrow::Cow<'_, str>, bool) {
    use usvg::roxmltree::{Document, ParsingOptions};
    // The real parser reports what is wrong with a broken file.
    let Ok(doc) = Document::parse_with_options(svg, ParsingOptions { allow_dtd: true, ..Default::default() }) else {
        return (svg.into(), false);
    };
    let is_guides = |n: &str| n.to_lowercase().strip_prefix("guides").is_some_and(|rest| !rest.contains(char::is_alphabetic));
    let (mut out, mut from, mut linked) = (String::new(), 0, false);
    for n in doc.descendants().filter(|n| n.is_element()) {
        let r = n.range();
        if r.start < from {
            continue; // Inside guides that are already gone.
        }
        let named = n.attributes().any(|a| (a.name() == "id" || a.name() == "label") && is_guides(a.value()));
        // Elements that came from an entity point somewhere else in the file.
        if named && n != doc.root_element() && svg[r.clone()].starts_with('<') {
            out.push_str(&svg[from..r.start]);
            from = r.end;
        } else if matches!(n.tag_name().name(), "image" | "feImage") {
            let link = n.attributes().find(|a| a.name() == "href").map_or("", |a| a.value().trim());
            linked |= !link.is_empty() && !link.starts_with('#') && !link.to_lowercase().starts_with("data:");
        }
    }
    if from == 0 {
        return (svg.into(), linked);
    }
    out.push_str(&svg[from..]);
    (out.into(), linked)
}

impl Page {
    /// `folder` is where pictures linked from the SVG are looked up.
    pub fn new(svg: &str, folder: Option<&std::path::Path>, fonts: &Fonts) -> Result<Self> {
        let opt = usvg::Options { resources_dir: folder.map(Into::into), font_family: "serif".into(), ..Default::default() };
        let db = fonts.0.clone();
        let font = usvg::FontdbResolver::new(move || db);
        let (svg, linked) = tidy(svg);
        let tree = usvg::Tree::from_str(&svg, &opt, &usvg::Resolvers { font: &font, ..Default::default() })?;
        let mut missing = vec![];
        missing_fonts(tree.root(), fonts, &mut missing);
        if let Some(f) = missing.first() {
            return Err(format!("the SVG uses the font {f}, which is not installed; install it or convert the text to outlines").into());
        }
        Ok(Self { tree, linked })
    }

    /// The SVG's own size in mm.
    pub fn size(&self) -> (f64, f64) {
        let s = self.tree.size();
        (s.width() as f64 * 25.4 / 96.0, s.height() as f64 * 25.4 / 96.0)
    }

    /// How much of each pixel to mark, 0 to 1. The page fits inside `size`, centred, with its
    /// shape kept. The pixel rows run at `angle` degrees.
    fn coverage(&self, size: (f64, f64), pitch: f64, angle: f64, mark: Mark) -> Result<Grid> {
        let (sin, cos) = angle.to_radians().sin_cos();
        let across = (size.0 * cos).abs() + (size.1 * sin).abs();
        let down = (size.0 * sin).abs() + (size.1 * cos).abs();
        let (nx, ny) = ((across / pitch).round().max(1.0), (down / pitch).round().max(1.0));
        if nx * ny > 200e6 {
            return Err("the job is too large for this line spacing; use a smaller size or wider spacing".into());
        }
        let mut grid = Grid { nx: nx as usize, ny: ny as usize, pitch, sin, cos, v: vec![] };
        let page = self.tree.size();
        let fit = (size.0 / page.width() as f64).min(size.1 / page.height() as f64);
        // Page units, centred, to mm, turned, to pixels.
        let k = fit / pitch;
        let t = tiny_skia::Transform::from_row(
            (k * cos) as f32, (k * sin) as f32, (k * -sin) as f32, (k * cos) as f32, (nx / 2.0) as f32, (ny / 2.0) as f32,
        )
        .pre_translate(-page.width() / 2.0, -page.height() / 2.0);
        let mut px = tiny_skia::Pixmap::new(grid.nx as u32, grid.ny as u32).ok_or("the page is empty")?;
        px.fill(if mark == Mark::Dark { tiny_skia::Color::WHITE } else { tiny_skia::Color::BLACK });
        resvg::render(&self.tree, t, &mut px.as_mut());
        let linear: Vec<f32> = (0..256)
            .map(|v| v as f32 / 255.0)
            .map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
            .collect();
        let (hw, hh) = (page.width() as f64 * fit / 2.0, page.height() as f64 * fit / 2.0);
        grid.v = px
            .pixels()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let at = grid.at(i % grid.nx, i / grid.nx);
                if at.0.abs() > hw || at.1.abs() > hh {
                    return 0.0;
                }
                let l = 0.2126 * linear[p.red() as usize] + 0.7152 * linear[p.green() as usize] + 0.0722 * linear[p.blue() as usize];
                if mark == Mark::Dark { 1.0 - l } else { l }
            })
            .collect();
        Ok(grid)
    }
}

impl Page {
    /// Which pixels to mark, `px` mm wide, in rows from the top left: (columns, rows, pixels).
    pub(crate) fn marks(&self, size: (f64, f64), px: f64, mark: Mark) -> Result<(usize, usize, Vec<bool>)> {
        let g = self.coverage(size, px, 0.0, mark)?;
        Ok((g.nx, g.ny, g.v.iter().map(|v| *v >= 0.5).collect()))
    }
}

fn missing_fonts(g: &usvg::Group, fonts: &Fonts, out: &mut Vec<String>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => missing_fonts(g, fonts, out),
            usvg::Node::Text(t) => {
                for s in t.chunks().iter().flat_map(|c| c.spans()) {
                    let names = s.font().families();
                    if !names.iter().any(|f| fonts.has(f)) {
                        out.push(names.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(", "));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Square pixels, `pitch` wide, whose rows run at an angle across the page.
struct Grid {
    nx: usize,
    ny: usize,
    pitch: f64,
    sin: f64,
    cos: f64,
    v: Vec<f32>,
}

impl Grid {
    /// Middle of a pixel, as (right, away).
    fn at(&self, i: usize, j: usize) -> Pt {
        self.place((i as f64 + 0.5) * self.pitch, j)
    }

    /// A point `x` mm along row `j`.
    fn place(&self, x: f64, j: usize) -> Pt {
        let u = x - self.nx as f64 * self.pitch / 2.0;
        let v = (self.ny as f64 / 2.0 - j as f64 - 0.5) * self.pitch;
        (u * self.cos - v * self.sin, u * self.sin + v * self.cos)
    }

    /// Runs over the marked pixels, held in by half a spot at each end so edges land true.
    fn runs(&self, spot: f64) -> Vec<Run> {
        let mut out = vec![];
        for j in 0..self.ny {
            let row = &self.v[j * self.nx..(j + 1) * self.nx];
            let mut i = 0;
            while i < self.nx {
                if row[i] < 0.5 {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < self.nx && row[i] >= 0.5 {
                    i += 1;
                }
                let mid = (start + i) as f64 / 2.0 * self.pitch;
                let half = (((i - start) as f64 * self.pitch - spot) / 2.0).max(self.pitch / 2.0);
                out.push((self.place(mid - half, j), self.place(mid + half, j)));
            }
        }
        out
    }

    /// Replace greys by dots, carrying each pixel's rounding error to its neighbours.
    fn dither(&mut self) {
        let nx = self.nx;
        let mut next = vec![0f32; nx + 2];
        for j in 0..self.ny {
            let mut here = std::mem::replace(&mut next, vec![0.0; nx + 2]);
            let ltr = j % 2 == 0;
            for n in 0..nx {
                let i = if ltr { n } else { nx - 1 - n };
                let want = self.v[j * nx + i];
                // Bare ground and solids stay clean: no stray dots.
                if want <= 1e-5 || want >= 0.999 {
                    self.v[j * nx + i] = want.round();
                    continue;
                }
                let v = want + here[i + 1];
                // A little noise breaks up the worm patterns this method is known for.
                let noise = ((i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D) >> 16;
                let dot = if v >= 0.3 + 0.4 * (noise as f32 / 65536.0) { 1.0 } else { 0.0 };
                self.v[j * nx + i] = dot;
                let e = v - dot;
                let (fwd, back) = if ltr { (i + 2, i) } else { (i, i + 2) };
                here[fwd] += e * 7.0 / 16.0;
                next[back] += e * 3.0 / 16.0;
                next[i + 1] += e * 5.0 / 16.0;
                next[fwd] += e / 16.0;
            }
        }
    }
}

/// Dots spread wider than their pixels. Find how many to place so each tone comes out right,
/// by dotting small patches and measuring them. Entry `i` answers for a tone of i/255.
fn dot_table(pitch: f64, spot: f64) -> Arc<Vec<f32>> {
    // Measured once for each spacing, since a grid asks for the same one many times.
    static KNOWN: Mutex<Vec<((f64, f64), Arc<Vec<f32>>)>> = Mutex::new(vec![]);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = known.iter().find(|k| k.0 == (pitch, spot)) {
        return k.1.clone();
    }
    let table = Arc::new(measure_dots(pitch, spot));
    known.push(((pitch, spot), table.clone()));
    table
}

fn measure_dots(pitch: f64, spot: f64) -> Vec<f32> {
    const N: usize = 96;
    let measured: Vec<(f64, f64)> = (0..=32)
        .map(|i| {
            let p = i as f64 / 32.0;
            let mut g = Grid { nx: N, ny: N, pitch, sin: 0.0, cos: 1.0, v: vec![p as f32; N * N] };
            g.dither();
            let side = N as f64 * pitch;
            let mut plate = Plate::new((side, side), pitch / 10.0);
            plate.burn(&g.runs(spot), spot);
            (plate.v.iter().filter(|&&m| m).count() as f64 / plate.v.len() as f64, p)
        })
        .collect();
    (0..256)
        .map(|t| {
            let want = t as f64 / 255.0;
            // Solid stays solid even where fewer dots would already cover it.
            if t == 255 {
                return 1.0;
            }
            let k = measured.partition_point(|m| m.0 < want).clamp(1, measured.len() - 1);
            let (a, b) = (measured[k - 1], measured[k]);
            let f = if b.0 > a.0 { ((want - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
            (a.1 + f * (b.1 - a.1)) as f32
        })
        .collect()
}

/// Plan every pass. `spot` is the width of one laser line in mm.
pub fn plan(page: &Page, size: (f64, f64), r: Recipe, tone: Tone, mark: Mark, spot: f64) -> Result<Job> {
    r.check()?;
    if !(size.0 > 0.0 && size.1 > 0.0 && size.0.is_finite() && size.1.is_finite()) {
        return Err("the size must be more than zero".into());
    }
    if !(spot > 0.0 && spot <= 1.0) {
        return Err("the spot must be between 0 and 1 mm".into());
    }
    let pass = |r: Recipe, angle: f64, tone: Tone| -> Result<Layer> {
        let mut g = page.coverage(size, r.pitch, angle, mark)?;
        if tone == Tone::Dots {
            let table = dot_table(r.pitch, spot);
            g.v.iter_mut().for_each(|v| {
                let x = v.clamp(0.0, 1.0) * 255.0;
                let i = (x as usize).min(254);
                *v = table[i] + (x - i as f32) * (table[i + 1] - table[i]);
            });
            g.dither();
        }
        Ok(Layer { recipe: Recipe { passes: 1, ..r }, runs: g.runs(spot) })
    };
    let mut layers: Vec<Layer> = vec![];
    for i in 0..r.passes {
        let again = r.turn == 0.0 && i > 0;
        layers.push(if again { layers[0].clone() } else { pass(r, r.turn * i as f64, tone)? });
        if layers[0].runs.is_empty() {
            let (this, other) = if mark == Mark::Dark { ("dark", "light") } else { ("light", "dark") };
            return Err(format!("the artwork has nothing {this} to mark; try --mark {other}").into());
        }
        if r.clean_every > 0 && ((i + 1) % r.clean_every == 0 || i + 1 == r.passes) {
            layers.push(pass(Recipe::cleaning(), r.turn * i as f64 + 90.0, Tone::Solid)?);
        }
    }
    Ok(Job { width: size.0, height: size.1, layers })
}

/// Pixels the beam has touched.
struct Plate {
    nx: usize,
    ny: usize,
    px: f64,
    v: Vec<bool>,
}

impl Plate {
    fn new(size: (f64, f64), px: f64) -> Self {
        let (nx, ny) = ((size.0 / px).round() as usize, (size.1 / px).round() as usize);
        Self { nx, ny, px, v: vec![false; nx * ny] }
    }

    fn burn(&mut self, runs: &[Run], spot: f64) {
        let r = spot / 2.0 / self.px;
        for &(a, b) in runs {
            let to = |p: Pt| (p.0 / self.px + self.nx as f64 / 2.0, self.ny as f64 / 2.0 - p.1 / self.px);
            let (a, b) = (to(a), to(b));
            let n = ((b.0 - a.0).hypot(b.1 - a.1) / (r * 0.5).max(0.5)).ceil().max(1.0);
            for s in 0..=n as usize {
                let f = s as f64 / n;
                let c = (a.0 + f * (b.0 - a.0), a.1 + f * (b.1 - a.1));
                for y in (c.1 - r).floor().max(0.0) as usize..((c.1 + r).ceil().max(0.0) as usize).min(self.ny) {
                    for x in (c.0 - r).floor().max(0.0) as usize..((c.0 + r).ceil().max(0.0) as usize).min(self.nx) {
                        if (x as f64 + 0.5 - c.0).hypot(y as f64 + 0.5 - c.1) <= r {
                            self.v[y * self.nx + x] = true;
                        }
                    }
                }
            }
        }
    }
}

/// Draw where the beam goes as a PNG, in the material's colours. It shows placement and tone,
/// not how deep or how dark the metal will turn out.
pub fn preview(job: &Job, spot: f64, colours: ([u8; 3], [u8; 3])) -> Result<Vec<u8>> {
    const FINE: usize = 3;
    // About 1400 pixels on the long side.
    let px = job.width.max(job.height) / 1400.0;
    let mut plate = Plate::new((job.width, job.height), px / FINE as f64);
    // Passes repeat the same art, so a few show all of it.
    let mut seen: Vec<Recipe> = vec![];
    for l in &job.layers {
        if seen.iter().filter(|r| **r == l.recipe).count() < 40 {
            seen.push(l.recipe);
            plate.burn(&l.runs, spot);
        }
    }
    let (w, h) = (plate.nx / FINE, plate.ny / FINE);
    let mut out = tiny_skia::Pixmap::new(w as u32, h as u32).ok_or("the page is empty")?;
    for y in 0..h {
        for x in 0..w {
            let hit = (0..FINE * FINE).filter(|k| plate.v[(y * FINE + k / FINE) * plate.nx + x * FINE + k % FINE]).count();
            let f = hit as f64 / (FINE * FINE) as f64;
            // Mix as light does, not as numbers do.
            let mix = |i: usize| {
                let (a, b) = ((colours.0[i] as f64).powf(2.2), (colours.1[i] as f64).powf(2.2));
                (a + f * (b - a)).powf(1.0 / 2.2).round() as u8
            };
            out.pixels_mut()[y * w + x] = tiny_skia::PremultipliedColorU8::from_rgba(mix(0), mix(1), mix(2), 255).ok_or("bad colour")?;
        }
    }
    Ok(out.encode_png()?)
}

/// One square of a test grid.
#[derive(Debug, Clone)]
pub struct Cell {
    pub name: String,
    pub recipe: Recipe,
    /// Middle of the square, (right, away) in mm.
    pub at: Pt,
}

#[derive(Debug, Clone)]
pub struct TestGrid {
    pub material: Material,
    pub size: (f64, f64),
    pub cell: f64,
    pub cells: Vec<Cell>,
    /// What each column and row changes, for the printed key.
    pub columns: Vec<String>,
    pub rows: Vec<String>,
}

/// A grid of small squares that answers one question for each material.
/// Columns are A, B, C and rows are 1, 2, 3, starting at the far left.
pub fn test_grid(m: Material) -> TestGrid {
    type Change = Box<dyn Fn(&mut Recipe)>;
    let (mut columns, mut rows): (Vec<(String, Change)>, Vec<(String, Change)>) = (vec![], vec![]);
    if m.name == "brass" {
        for (ns, khz, speed) in [(100, 105.0, 2000.0), (200, 45.0, 2000.0), (200, 45.0, 1000.0), (350, 40.0, 1500.0), (500, 30.0, 1000.0)] {
            columns.push((format!("{ns} ns at {khz} kHz, {speed} mm/s"), Box::new(move |r| (r.ns, r.khz, r.speed) = (ns, khz, speed))));
        }
        for n in [5, 10, 20, 40] {
            rows.push((format!("{n} passes"), Box::new(move |r| r.passes = n)));
        }
    } else if m.mark == Mark::Light {
        for p in [0.07, 0.06, 0.05, 0.04] {
            columns.push((format!("lines {p} mm apart"), Box::new(move |r| r.pitch = p)));
        }
        // The first row is the proven setting. The others put more pulses in each dot, or
        // shorter ones that heat less.
        let ways = [(100, 60.0, 30.0, 2000.0), (100, 60.0, 30.0, 1200.0), (100, 105.0, 30.0, 2000.0), (200, 110.0, 50.0, 1100.0), (20, 225.0, 30.0, 2000.0)];
        for (ns, khz, power, speed) in ways {
            rows.push((
                format!("{ns} ns at {khz} kHz, {power}% power, {speed} mm/s"),
                Box::new(move |r| (r.ns, r.khz, r.power, r.speed) = (ns, khz, power, speed)),
            ));
        }
    } else {
        for s in [250.0, 500.0, 1000.0, 2000.0] {
            columns.push((format!("{s} mm/s"), Box::new(move |r| r.speed = s)));
        }
        for (ns, khz, power) in [(9, 30.0, 100.0), (9, 600.0, 40.0), (6, 975.0, 40.0), (4, 1350.0, 40.0), (20, 225.0, 40.0)] {
            rows.push((format!("{ns} ns at {khz} kHz, {power}% power"), Box::new(move |r| (r.ns, r.khz, r.power) = (ns, khz, power))));
        }
    }
    let (cell, step) = (9.0, (12.0, 14.5));
    let size = if m.name == "brass" { (columns.len() as f64 * step.0 + 4.0, rows.len() as f64 * step.1 + 3.0) } else { CARD };
    let mut cells = vec![];
    for (j, row) in rows.iter().enumerate() {
        for (i, col) in columns.iter().enumerate() {
            let mut recipe = m.recipe;
            (col.1)(&mut recipe);
            (row.1)(&mut recipe);
            cells.push(Cell {
                name: format!("{}{}", (b'A' + i as u8) as char, j + 1),
                recipe,
                at: ((i as f64 - (columns.len() - 1) as f64 / 2.0) * step.0, ((rows.len() - 1) as f64 / 2.0 - j as f64) * step.1),
            });
        }
    }
    TestGrid { material: m, size, cell, cells, columns: columns.into_iter().map(|c| c.0).collect(), rows: rows.into_iter().map(|r| r.0).collect() }
}

impl TestGrid {
    /// Plan the whole grid, or only the named square.
    pub fn plan(&self, only: Option<&str>, fonts: &Fonts, spot: f64) -> Result<Job> {
        let m = self.material;
        if only.is_some_and(|n| !self.cells.iter().any(|c| c.name.eq_ignore_ascii_case(n))) {
            return Err(format!("there is no square '{}'; they run from A1 to {}", only.unwrap_or(""), self.cells.last().map_or("", |c| &c.name)).into());
        }
        let mut job = Job { width: self.size.0, height: self.size.1, layers: vec![] };
        let (ink, ground) = if m.mark == Mark::Dark { ("#000", "#fff") } else { ("#fff", "#000") };
        for c in self.cells.iter().filter(|c| only.is_none_or(|n| c.name.eq_ignore_ascii_case(n))) {
            // A solid half to feel or judge for tone, then fine detail.
            let detail = if m.tone == Tone::Dots {
                format!(
                    r##"<defs><linearGradient id="g"><stop stop-color="{ground}"/><stop offset="1" stop-color="{ink}"/></linearGradient></defs>
                    <rect y="50" width="90" height="22" fill="url(#g)"/>"##
                )
            } else {
                format!(r##"<circle cx="13" cy="61" r="10" fill="{ink}"/><circle cx="13" cy="61" r="5" fill="{ground}"/><path d="M30 71 41 51 52 71Z" fill="{ink}"/><path d="M60 51h2v20h-2zM66 51h3v20h-3zM74 51h5v20h-5z" fill="{ink}"/>"##)
            };
            let art = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 90"><rect width="90" height="46" fill="{ink}"/>{detail}
                <path d="M0 77h90M0 80h90M0 83h90M0 87h90" stroke="{ink}" stroke-width="1"/></svg>"##
            );
            let label = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 26"><text x="0" y="24" font-family="sans-serif" font-weight="bold" font-size="28" fill="{ink}">{}</text></svg>"##,
                c.name
            );
            let mut add = |svg: &str, size: (f64, f64), r: Recipe, at: Pt| -> Result<()> {
                let part = plan(&Page::new(svg, None, fonts)?, size, r, m.tone, m.mark, spot)?;
                let shift = |p: Pt| (p.0 + at.0, p.1 + at.1);
                job.layers.extend(part.layers.into_iter().map(|l| Layer {
                    recipe: l.recipe,
                    runs: l.runs.into_iter().map(|(a, b)| (shift(a), shift(b))).collect(),
                }));
                Ok(())
            };
            // Labels use the material's own settings, so they read the same everywhere.
            let writing = Recipe { passes: m.recipe.passes.min(2), clean_every: 0, ..m.recipe };
            add(&label, (self.cell, 2.6), writing, (c.at.0, c.at.1 + self.cell / 2.0 + 0.9))?;
            add(&art, (self.cell, self.cell), c.recipe, (c.at.0, c.at.1 - 1.0))?;
        }
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_are_left_out_and_linked_pictures_noticed() {
        let look = |body: &str| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="9mm" height="9mm">{body}</svg>"##);
            let (text, linked) = tidy(&svg);
            assert!(Page::new(&svg, None, &Fonts::system()).is_ok());
            (text.matches("<rect").count(), linked)
        };
        for name in [r#"id="guides""#, r#"id="Guides_1_""#, r#"id="layer2" inkscape:label="guides""#] {
            assert_eq!(look(&format!(r#"<rect width="1" height="1"/><g {name}><g><rect width="2" height="2"/></g><image href="a.png"/></g><rect/>"#)), (2, false));
        }
        assert_eq!(look(r#"<g id="guidestar"><rect width="1" height="1"/></g>"#), (1, false));
        assert!(!look(r##"<!-- <image href="a.png"/> --><image href="data:image/png;base64,"/>"##).1);
        assert!(look(r##"<image href="a.png"/>"##).1);
        assert!(look(r##"<filter id="f"><feImage href="a.png"/></filter>"##).1);
    }
}
