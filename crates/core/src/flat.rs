//! Flat stock: turn any SVG into straight laser runs.
//!
//! The page is drawn to pixels as wide as the line spacing, so text, pictures and gradients
//! all work. Tone comes from how many dots there are, never from changing the power.
//! Positions are (right, away) in mm from the middle of the page.

use crate::check::Spot;
use crate::overlay::{Facts, Laid, Overlay, Under};
use crate::Result;
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, Mutex};

/// A color card, which is the size of a credit card (ISO 7810 ID-1), mm.
pub const CARD: (f64, f64) = (53.98, 85.6);
/// Radius of a card's corners, mm.
pub const CARD_CORNER: f64 = 3.18;
/// The size this program took a card to be at first. Art made for it is not enlarged.
const OLD_CARD: (f64, f64) = (53.34, 83.82);

/// Whether a size is `card`, either way up, within `slack` mm.
fn is_card(size: (f64, f64), card: (f64, f64), slack: f64) -> bool {
    let is = |w: f64, h: f64| (w - card.0).abs() < slack && (h - card.1).abs() < slack;
    is(size.0, size.1) || is(size.1, size.0)
}

/// How much art of `own` mm is enlarged to go on an object of `size`: as far as fits, with its shape
/// kept. Art made for the old card size stays as it is on a card.
pub fn fit(own: (f64, f64), size: (f64, f64)) -> f64 {
    let k = (size.0 / own.0).min(size.1 / own.1);
    // The other way up it would not fit.
    if k >= 1.0 && is_card(size, CARD, 0.01) && is_card(own, OLD_CARD, 0.05) { 1.0 } else { k }
}

/// The radius of the corners of an object this big: a card's, either way up, or none for anything else.
pub fn corner(size: (f64, f64)) -> f64 {
    if is_card(size, CARD, 0.01) { CARD_CORNER } else { 0.0 }
}

/// The edge of an object around the middle, for the red light. It ends where it starts.
pub fn outline(size: (f64, f64)) -> Vec<(f64, f64)> {
    let (x, y, r) = (size.0 / 2.0, size.1 / 2.0, corner(size));
    // Few points, because each one costs the mirrors time and a slow lap flickers.
    let n = if r > 0.0 { 6 } else { 1 };
    let mut out = vec![];
    for (i, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
        for k in 0..n {
            let a = (180.0 + 90.0 * (i as f64 + k as f64 / (n - 1).max(1) as f64)).to_radians();
            out.push((sx * (x - r) + r * a.cos(), sy * (y - r) + r * a.sin()));
        }
    }
    out.push(out[0]);
    out
}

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
    /// Made of dots, for a photo or a fade.
    pub photo: bool,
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
    /// The part to use, in the tree's units.
    view: usvg::Rect,
    /// The card drawn on a larger page, when `view` is only that. Nothing outside it is marked.
    card: Option<tiny_skia::Path>,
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
    let root = doc.root_element().range();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let r = n.range();
        if r.start < from {
            continue; // Inside guides that are already gone.
        }
        let named = n.attributes().any(|a| (a.name() == "id" || a.name() == "label") && is_guides(a.value()));
        // Elements that came from an entity point to the file's head, which has to stay whole.
        if named && r.start > root.start && r.end < root.end && svg[r.clone()].starts_with('<') {
            out.push_str(&svg[from..r.start]);
            from = r.end;
        } else if matches!(n.tag_name().name(), "image" | "feImage") {
            linked |= n.attributes().filter(|a| a.name() == "href").map(|a| a.value().trim()).any(|link| {
                !link.is_empty() && !link.starts_with('#') && !link.to_lowercase().starts_with("data:")
            });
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
        let whole = usvg::Rect::from_xywh(0.0, 0.0, tree.size().width(), tree.size().height()).ok_or("the page is empty")?;
        Ok(Self { view: whole, card: None, tree, linked })
    }

    /// If this is a picture of a card on a larger page, keep only the card. For card jobs alone: on
    /// other stock, a panel of a card's shape is just part of the art.
    pub fn crop_to_card(mut self) -> Self {
        if !card_shaped(self.view) {
            self.card = find_card(self.tree.root(), self.view);
            self.view = self.card.as_ref().map_or(self.view, |c| c.bounds());
        }
        self
    }

    /// Whether the page around a card was left out.
    pub fn cropped(&self) -> bool {
        self.card.is_some()
    }

    /// The SVG's own size in mm, or that of the card drawn in it.
    pub fn size(&self) -> (f64, f64) {
        let s = self.view;
        (s.width() as f64 * 25.4 / 96.0, s.height() as f64 * 25.4 / 96.0)
    }

    /// Size in mm of one of the page's units on an object of `size`.
    fn scale(&self, size: (f64, f64)) -> f64 {
        fit(self.size(), size) * 25.4 / 96.0
    }

    /// How much of each pixel to mark, 0 to 1. The page goes in the middle of `size`, as `fit` says. The pixel rows run at `angle` degrees.
    fn coverage(&self, size: (f64, f64), pitch: f64, angle: f64, mark: Mark) -> Result<Grid> {
        let (sin, cos) = angle.to_radians().sin_cos();
        let across = (size.0 * cos).abs() + (size.1 * sin).abs();
        let down = (size.0 * sin).abs() + (size.1 * cos).abs();
        let (nx, ny) = ((across / pitch).round().max(1.0), (down / pitch).round().max(1.0));
        if nx * ny > 200e6 {
            return Err("the job is too large for this line spacing; use a smaller size or wider spacing".into());
        }
        let mut grid = Grid { nx: nx as usize, ny: ny as usize, pitch, sin, cos, v: vec![] };
        let page = self.view;
        let fit = self.scale(size);
        // Page units, centred, to mm, turned, to pixels.
        let k = fit / pitch;
        let t = tiny_skia::Transform::from_row(
            (k * cos) as f32, (k * sin) as f32, (k * -sin) as f32, (k * cos) as f32, (nx / 2.0) as f32, (ny / 2.0) as f32,
        )
        .pre_translate(-page.x() - page.width() / 2.0, -page.y() - page.height() / 2.0);
        let mut px = tiny_skia::Pixmap::new(grid.nx as u32, grid.ny as u32).ok_or("the page is empty")?;
        px.fill(if mark == Mark::Dark { tiny_skia::Color::WHITE } else { tiny_skia::Color::BLACK });
        resvg::render(&self.tree, t, &mut px.as_mut());
        let card = match &self.card {
            Some(path) => {
                let mut m = tiny_skia::Mask::new(grid.nx as u32, grid.ny as u32).ok_or("the page is empty")?;
                m.fill_path(path, tiny_skia::FillRule::Winding, true, t);
                Some(m)
            }
            None => None,
        };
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
                if at.0.abs() > hw || at.1.abs() > hh || card.as_ref().is_some_and(|m| m.data()[i] < 128) {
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
    /// The SVG `svg` with `group` drawn last. The group is in mm, right and down from the middle of a
    /// `size` object that the page is fitted to, as when it is planned. `self` is the page made from it.
    pub fn add_to(&self, svg: &str, group: &str, size: (f64, f64)) -> Result<String> {
        use usvg::roxmltree::{Document, ParsingOptions};
        let doc = Document::parse_with_options(svg, ParsingOptions { allow_dtd: true, ..Default::default() })?;
        let root = doc.root_element();
        let r = root.range();
        let first = root.first_child().map_or(r.end, |c| c.range().start);
        let open = svg[r.start..first].trim_end();
        // An empty page may be one closed tag.
        let (open, closed) = match open.strip_suffix("/>") {
            Some(o) if first == r.end => (format!("{o}>"), true),
            _ if first == r.end => (open[..open.rfind("</").ok_or("this SVG has no end")?].to_string(), false),
            _ => (open.to_string(), false),
        };
        let name = open[1..].split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("svg").to_string();
        let end = format!("</{name}>");
        // Where a square of the file's own units lands says how those relate to the page's.
        let probe = format!(r##"{}{open}<path xmlns="http://www.w3.org/2000/svg" d="M0 0h1v1h-1z" style="fill:#000;stroke:none"/>{end}"##, &svg[..r.start]);
        let tree = usvg::Tree::from_str(&probe, &usvg::Options::default(), &usvg::Resolvers::default())?;
        fn find(g: &usvg::Group) -> Option<usvg::Transform> {
            g.children().iter().find_map(|n| match n {
                usvg::Node::Group(g) => find(g),
                usvg::Node::Path(p) => Some(p.abs_transform()),
                _ => None,
            })
        }
        let unit = find(tree.root()).and_then(|t| t.invert()).ok_or("this SVG's page has no size")?;
        let v = self.view;
        let fit = self.scale(size) as f32;
        let t = usvg::Transform::from_row(1.0 / fit, 0.0, 0.0, 1.0 / fit, v.x() + v.width() / 2.0, v.y() + v.height() / 2.0).post_concat(unit);
        let group = format!(
            r##"<g xmlns="http://www.w3.org/2000/svg" transform="matrix({} {} {} {} {} {})">{group}</g>"##, t.sx, t.ky, t.kx, t.sy, t.tx, t.ty
        );
        Ok(if closed || first == r.end {
            format!("{}{open}{group}{end}{}", &svg[..r.start], &svg[r.end..])
        } else {
            let at = r.start + svg[r.clone()].rfind("</").ok_or("this SVG has no end")?;
            format!("{}{group}{}", &svg[..at], &svg[at..])
        })
    }

    /// Which pixels to mark, `px` mm wide, in rows from the top left: (columns, rows, pixels).
    pub(crate) fn marks(&self, size: (f64, f64), px: f64, mark: Mark) -> Result<(usize, usize, Vec<bool>)> {
        let g = self.coverage(size, px, 0.0, mark)?;
        Ok((g.nx, g.ny, g.v.iter().map(|v| *v >= 0.5).collect()))
    }
}

/// Within about a percent of a card's shape, upright or on its side.
fn card_shaped(r: usvg::Rect) -> bool {
    let (long, short) = (r.width().max(r.height()) as f64, r.width().min(r.height()) as f64);
    (long / short / (CARD.1 / CARD.0) - 1.0).abs() < 0.012
}

/// A filled card shape that takes up most of the page, as in a preview of a card on a background.
fn find_card(g: &usvg::Group, page: usvg::Rect) -> Option<tiny_skia::Path> {
    g.children().iter().find_map(|n| match n {
        usvg::Node::Group(g) => find_card(g, page),
        usvg::Node::Path(p) if p.fill().is_some() && p.is_visible() => {
            let path = p.data().clone().transform(p.abs_transform())?;
            let b = path.bounds();
            let inside = b.left() >= page.left() - 0.01 && b.top() >= page.top() - 0.01 && b.right() <= page.right() + 0.01 && b.bottom() <= page.bottom() + 0.01;
            let most = b.width() * b.height() > 0.6 * page.width() * page.height();
            (inside && most && card_shaped(b)).then_some(path)
        }
        _ => None,
    })
}

/// Brightness in even steps for the eye.
fn key(v: f32) -> u8 {
    (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
}

/// How the art is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Shapes are filled, even greys become spaced lines, and photos and fades become dots.
    Mixed,
    /// Every point is marked or left alone, apart from even greys.
    Shapes,
    /// Everything is dots, except bare ground and full white.
    Dots,
}

#[derive(Debug, Clone, Copy)]
struct Grey {
    key: f64,
    /// How much of the surface to mark, from 0 to 1.
    cover: f64,
}

/// What each part of a piece of art is.
pub struct Parts {
    greys: Vec<Grey>,
    /// Brightness that counts as full white.
    top: f32,
    nx: usize,
    ny: usize,
    /// 0 for shapes and ground, 1 for photos and fades, 2 and up for each of `greys`, and `FULL`.
    kind: Vec<u8>,
    /// Whether anything is filled, apart from the greys.
    filled: bool,
    photo: bool,
}

/// Pixel size of `Parts`, mm.
const PART: f64 = 0.05;
const PHOTO: u8 = 1;
/// Marked all over, whatever its grey.
const FULL: u8 = 255;

impl Parts {
    pub fn new(page: &Page, size: (f64, f64), mark: Mark, style: Style) -> Result<Self> {
        let g = page.coverage(size, PART, 0.0, mark)?;
        let (nx, ny) = (g.nx, g.ny);
        let keys: Vec<u8> = g.v.iter().map(|v| key(*v)).collect();
        // The middles of 3 by 3 squares of one brightness, give or take a little grain. The soft
        // edge of a shape is too thin to hold one.
        let mut even = vec![false; nx * ny];
        let mut area = [0usize; 256];
        for j in 1..ny.max(2) - 1 {
            for i in 1..nx.max(2) - 1 {
                let (mut lo, mut hi) = (255, 0);
                for y in j - 1..=j + 1 {
                    for k in &keys[y * nx + i - 1..=y * nx + i + 1] {
                        (lo, hi) = (lo.min(*k), hi.max(*k));
                    }
                }
                if hi - lo <= 3 {
                    even[j * nx + i] = true;
                    area[keys[j * nx + i] as usize] += 1;
                }
            }
        }
        // One tone of flat art is a narrow peak, also where a fade elsewhere runs through the same tones.
        let small = (0.2 / (PART * PART)) as usize;
        let sum = |from: i32, to: i32| (from.max(0)..to.min(256)).map(|k| area[k as usize]).sum::<usize>();
        let mut tones: Vec<(usize, usize, f64)> = vec![];
        let mut order: Vec<i32> = (0..256).collect();
        order.sort_by_key(|k| std::cmp::Reverse(area[*k as usize]));
        for k in order {
            let (peak, beside) = (sum(k - 2, k + 3), sum(k - 8, k - 2) + sum(k + 3, k + 9));
            let taken = tones.iter().any(|t| (t.0 as i32 - 2..t.1 as i32 + 2).contains(&k));
            if !taken && peak >= small && peak > beside {
                let mean = (k - 2..k + 3).filter(|i| (0..256).contains(i)).map(|i| i as usize * area[i as usize]).sum::<usize>() as f64 / peak as f64;
                tones.push(((k - 4).max(0) as usize, (k + 5) as usize, mean));
            }
        }
        tones.sort_by(|a, b| a.2.total_cmp(&b.2));
        let light = |k: f64| (k / 255.0).powf(2.2);
        // The brightest tone, or in a photo the brightest that more than a speck of it reaches. Art that
        // is all but black has nothing to mark.
        let mut count = [0usize; 256];
        keys.iter().for_each(|k| count[*k as usize] += 1);
        let mut left = small;
        let peak = (0..256).rev().find(|k| { left = left.saturating_sub(count[*k]); left == 0 }).unwrap_or(255).max(1);
        let top = light(tones.last().map_or(peak as f64, |t| t.2.max(peak as f64))).max(0.1);
        let mut greys: Vec<Grey> = tones.iter().map(|t| Grey { key: t.2, cover: light(t.2) / top }).filter(|g| g.cover > 0.05 && g.cover < 0.85).collect();

        let mut kind = vec![0u8; nx * ny];
        if style == Style::Dots {
            kind.fill(PHOTO);
            return Ok(Self { greys: vec![], top: top as f32, nx, ny, kind, filled: false, photo: true });
        }
        let tone = |k: u8| tones.iter().position(|t| (t.0..t.1).contains(&(k as usize)));
        let flat: Vec<bool> = even.iter().zip(&keys).map(|(e, k)| *e && tone(*k).is_some()).collect();
        if style == Style::Mixed {
            // Flat art is even tones and the thin edges between them. Where much is neither, it is a photo or a fade.
            let known = spread(&flat, nx, ny, 2);
            let full = key(top as f32 * 0.9);
            let odd: Vec<bool> = known.iter().zip(&keys).map(|(e, k)| !*e && *k > 12 && *k < full).collect();
            let odd = share(&odd, nx, ny, (0.5 / PART) as usize, 0.3);
            // The share is taken over a square, so it reaches past the edge by about half of one. Even
            // parts keep their own kind right up to it, and dots draw thin edges as well as lines do.
            let near = spread(&odd, nx, ny, (0.3 / PART) as usize);
            let own = spread(&flat, nx, ny, 1);
            for i in 0..kind.len() {
                if near[i] && !own[i] {
                    kind[i] = PHOTO;
                }
            }
            tidy_parts(&mut kind, nx, ny);
            // A patch of one tone is a shape after all. Its tone was lost among those of a photo elsewhere.
            patches(&mut kind, nx, ny, |a, b| (a == PHOTO) == (b == PHOTO), |kind, patch| {
                if kind[patch[0]] != PHOTO {
                    return;
                }
                let mut sorted: Vec<u8> = patch.iter().map(|p| keys[*p]).collect();
                sorted.sort_unstable();
                let middle = sorted[sorted.len() / 2];
                let same = sorted.iter().filter(|k| k.abs_diff(middle) < 5).count();
                if same * 100 < sorted.len() * 85 || greys.len() > 200 {
                    return;
                }
                let cover = light(middle as f64) / top;
                let mut to = 0;
                if cover > 0.05 && cover < 0.85 {
                    let n = greys.iter().position(|g| (g.key - middle as f64).abs() < 6.0).unwrap_or(greys.len());
                    if n == greys.len() {
                        greys.push(Grey { key: middle as f64, cover });
                    }
                    to = 2 + n as u8;
                }
                for p in patch {
                    kind[*p] = if to == 0 || keys[*p].abs_diff(middle) < 20 { to } else { 0 };
                }
            });
        }
        for (n, grey) in greys.iter().enumerate() {
            let its: Vec<bool> = flat.iter().zip(&keys).map(|(f, k)| *f && (*k as f64 - grey.key).abs() < 6.0).collect();
            for (k, its) in kind.iter_mut().zip(spread(&its, nx, ny, 1)) {
                if its && *k == 0 {
                    *k = 2 + n as u8;
                }
            }
        }
        if style == Style::Mixed {
            let half = key(top as f32 * 0.5);
            blend_parts(&mut kind, &keys, half, nx, ny);
            // A photo's own edge may lie a little past a pixel's, and solid lines must not trace it.
            let photo: Vec<bool> = kind.iter().map(|k| *k == PHOTO).collect();
            let past = spread(&photo, nx, ny, 1);
            for i in 0..kind.len() {
                if past[i] && kind[i] == 0 && keys[i] <= half {
                    kind[i] = PHOTO;
                }
            }
        }
        thin_greys(&mut kind, &g.v, top as f32, nx, ny);
        // Its brightest half is what a shape's lines cover.
        let filled = kind.iter().zip(&g.v).any(|(k, v)| *k == FULL || *k == 0 && *v > 0.5 * top as f32);
        let photo = kind.contains(&PHOTO);
        Ok(Self { greys, top: top as f32, nx, ny, kind, filled, photo })
    }

    /// The kind at a point, (right, away) in mm from the middle.
    fn at(&self, p: Pt) -> u8 {
        let i = (p.0 / PART + self.nx as f64 / 2.0).floor().clamp(0.0, self.nx as f64 - 1.0) as usize;
        let j = (self.ny as f64 / 2.0 - p.1 / PART).floor().clamp(0.0, self.ny as f64 - 1.0) as usize;
        self.kind[j * self.nx + i]
    }

    pub fn has_photo(&self) -> bool {
        self.photo
    }

    pub fn has_solid(&self) -> bool {
        self.filled || self.kind.iter().any(|k| *k > PHOTO)
    }

    /// Settle what each piece of text needs on this art, and find what is too fine in it: facts for
    /// each, and spots in mm from the top left.
    pub fn settle(&self, page: &Page, over: &mut Overlay, size: (f64, f64), mark: Mark, limit: f64) -> Result<(Vec<Facts>, Vec<Spot>)> {
        let g = page.coverage(size, PART, 0.0, mark)?;
        over.settle(size, (self.nx, self.ny), PART, limit, &|i| match self.kind[i] {
            PHOTO if g.v[i] > 0.02 * self.top => Under::Photo,
            0 if g.v[i] > 0.5 * self.top => Under::Marked,
            0 | PHOTO => Under::Bare,
            _ => Under::Marked,
        })
    }

    /// Whether a point, in mm from the top left, is in a photo or a fade.
    pub fn is_photo(&self, x: f64, y: f64) -> bool {
        self.at((x - self.nx as f64 * PART / 2.0, self.ny as f64 * PART / 2.0 - y)) == PHOTO
    }
}

/// Everything within `r` pixels of the set, by square.
fn spread(set: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    share(set, nx, ny, r, 0.0)
}

/// Where more than `part` of the square reaching `r` pixels each way is in the set.
fn share(set: &[bool], nx: usize, ny: usize, r: usize, part: f64) -> Vec<bool> {
    let mut sum = vec![0u32; (nx + 1) * (ny + 1)];
    for j in 0..ny {
        let mut row = 0;
        for i in 0..nx {
            row += set[j * nx + i] as u32;
            sum[(j + 1) * (nx + 1) + i + 1] = sum[j * (nx + 1) + i + 1] + row;
        }
    }
    let mut out = vec![false; nx * ny];
    for j in 0..ny {
        let (y0, y1) = (j.saturating_sub(r), (j + r + 1).min(ny));
        for i in 0..nx {
            let (x0, x1) = (i.saturating_sub(r), (i + r + 1).min(nx));
            let n = sum[y1 * (nx + 1) + x1] + sum[y0 * (nx + 1) + x0] - sum[y0 * (nx + 1) + x1] - sum[y1 * (nx + 1) + x0];
            out[j * nx + i] = n as f64 > part * ((y1 - y0) * (x1 - x0)) as f64;
        }
    }
    out
}

/// Call `f` with every patch of touching pixels that are the same.
fn patches(kind: &mut [u8], nx: usize, ny: usize, same: impl Fn(u8, u8) -> bool, mut f: impl FnMut(&mut [u8], &[usize])) {
    let mut seen = vec![false; kind.len()];
    let mut patch = vec![];
    for i in 0..kind.len() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        patch.clear();
        patch.push(i);
        let mut n = 0;
        while n < patch.len() {
            for q in around(patch[n], 1, nx, ny).into_iter().flatten() {
                if !seen[q] && same(kind[i], kind[q]) {
                    seen[q] = true;
                    patch.push(q);
                }
            }
            n += 1;
        }
        f(kind, &patch);
    }
}

/// The pixels `r` to each side of `p`.
fn around(p: usize, r: usize, nx: usize, ny: usize) -> [Option<usize>; 4] {
    let (x, y) = (p % nx, p / nx);
    [(x >= r).then(|| p - r), (x + r < nx).then_some(p + r), (y >= r).then(|| p - r * nx), (y + r < ny).then_some(p + r * nx)]
}

/// Patches of photo under 2 square mm are only busy corners of flat art.
fn tidy_parts(kind: &mut [u8], nx: usize, ny: usize) {
    patches(kind, nx, ny, |a, b| (a == PHOTO) == (b == PHOTO), |kind, patch| {
        if kind[patch[0]] == PHOTO && patch.len() as f64 * PART * PART < 2.0 {
            patch.iter().for_each(|p| kind[*p] = 0);
        }
    });
}

/// A photo has even parts too, such as a bright sky. Those melt into the rest, where a shape on top
/// of a photo has a hard edge. Specks also belong to the photo. Ground that reaches the edge of the
/// card stays ground, though a dark photo may melt into it.
fn blend_parts(kind: &mut [u8], keys: &[u8], half: u8, nx: usize, ny: usize) {
    // Shapes and the ground around them are told apart here, or they would be one patch.
    const SHAPE: u8 = 254;
    kind.iter_mut().zip(keys).filter(|(k, key)| **k == 0 && **key > half).for_each(|(k, _)| *k = SHAPE);
    patches(kind, nx, ny, |a, b| a == b, |kind, patch| {
        let edge = |p: &usize| around(*p, 1, nx, ny).contains(&None);
        if kind[patch[0]] == PHOTO || kind[patch[0]] == 0 && patch.iter().any(edge) {
            return;
        }
        let grey = (2..SHAPE).contains(&kind[patch[0]]);
        let (mut soft, mut hard, mut touches) = (0, 0, false);
        for p in patch {
            let mut beside = around(*p, 1, nx, ny).into_iter().flatten().map(|q| kind[q]).filter(|k| *k != kind[*p]);
            let Some(beside) = beside.next() else { continue };
            // An even grey among greys is part of the photo, however sharp its edge.
            if beside != PHOTO {
                let sharp = around(*p, 4, nx, ny).into_iter().flatten().any(|q| kind[q] != kind[*p] && keys[*p].abs_diff(keys[q]) >= 32);
                hard += (grey && sharp) as usize * 2;
                continue;
            }
            touches = true;
            for q in around(*p, 4, nx, ny).into_iter().flatten().filter(|q| kind[*q] == PHOTO) {
                if grey || keys[*p].abs_diff(keys[q]) < 32 { soft += 1 } else { hard += 1 }
            }
        }
        // Teeth are bright patches with dark along some of their sides. Unlike a drawn shape, they are
        // not all one tone, and a good part of their edge is soft.
        let lit = kind[patch[0]] == SHAPE && soft * 5 > soft + hard && {
            let mut count = [0usize; 256];
            let inner = |p: &&usize| around(**p, 1, nx, ny).into_iter().flatten().all(|q| kind[q] == SHAPE);
            patch.iter().filter(inner).for_each(|p| count[keys[*p] as usize] += 1);
            count.iter().max().unwrap() * 10 < count.iter().sum::<usize>() * 9
        };
        if soft > hard || lit || touches && patch.len() < 20 {
            patch.iter().for_each(|p| kind[*p] = PHOTO);
        }
    });
    kind.iter_mut().filter(|k| **k == SHAPE).for_each(|k| *k = 0);
}

/// Grey lines and letters too thin to be drawn as spaced lines are marked all over, or they would
/// break up or be lost.
fn thin_greys(kind: &mut [u8], v: &[f32], top: f32, nx: usize, ny: usize) {
    const THIN: u8 = 254;
    patches(kind, nx, ny, |a, b| a == b, |kind, patch| {
        let k = kind[patch[0]];
        // The middle of a square of 0.6 mm. Its sides are not enough: the middle of a thin cross has those.
        let wide = |p: &usize| {
            let (x, y) = (p % nx, p / nx);
            kind[*p] == k && (y.saturating_sub(6)..(y + 7).min(ny)).all(|y| kind[y * nx + x.saturating_sub(6)..y * nx + (x + 7).min(nx)].iter().all(|q| *q == k))
        };
        if (2..THIN).contains(&k) && !patch.iter().any(wide) {
            patch.iter().for_each(|p| kind[*p] = 0);
        }
    });
    kind.iter_mut().zip(v).filter(|(k, v)| **k == 0 && **v > 0.08 * top).for_each(|(k, _)| *k = THIN);
    patches(kind, nx, ny, |a, b| a == b, |kind, patch| {
        if kind[patch[0]] != THIN {
            return;
        }
        let most = patch.iter().map(|p| v[*p]).fold(0.0, f32::max);
        // Otherwise it is a shape, or the soft edge of something.
        let alone = !patch.iter().flat_map(|p| around(*p, 1, nx, ny)).flatten().any(|q| kind[q] != THIN && kind[q] != 0);
        let thin = most < 0.6 * top && patch.len() > 8 && alone;
        patch.iter().for_each(|p| kind[*p] = if thin && v[*p] > 0.5 * most { FULL } else { 0 });
    });
}

/// Plan art of any kind as one job: `solid` for shapes and even greys, `photo` for the rest.
/// For cards, so without cleaning passes.
pub fn plan_parts(page: &Page, parts: &Parts, size: (f64, f64), solid: Recipe, photo: Recipe, mark: Mark, spot: f64) -> Result<Job> {
    plan_with(page, parts, &Overlay::default(), size, solid, photo, mark, spot)
}

/// The same with text over the art. The text is filled with the `solid` lines, in one go with the
/// art's own shapes, so nothing is marked twice where they meet.
#[allow(clippy::too_many_arguments)]
pub fn plan_with(page: &Page, parts: &Parts, over: &Overlay, size: (f64, f64), solid: Recipe, photo: Recipe, mark: Mark, spot: f64) -> Result<Job> {
    solid.check()?;
    photo.check()?;
    let sized = |v: f64| v > 0.0 && v.is_finite();
    if !(sized(size.0) && sized(size.1) && spot > 0.0 && spot <= 1.0) {
        return Err("the size or the spot is out of range".into());
    }
    let mut layers: Vec<Layer> = vec![];
    let passes = |layers: &mut Vec<Layer>, r: Recipe, draw: &dyn Fn(&mut Grid) -> Result<()>| -> Result<()> {
        let first = layers.len();
        for i in 0..r.passes {
            if r.turn == 0.0 && i > 0 {
                layers.push(layers[first].clone());
                continue;
            }
            let mut g = page.coverage(size, r.pitch, r.turn * i as f64, mark)?;
            draw(&mut g)?;
            layers.push(Layer { recipe: Recipe { passes: 1, ..r }, runs: g.runs(spot, size), photo: false });
        }
        Ok(())
    };
    let each = |g: &mut Grid, f: &dyn Fn(u8, usize, f32) -> f32| {
        for i in 0..g.v.len() {
            g.v[i] = f(parts.at(g.at(i % g.nx, i / g.nx)), i / g.nx, g.v[i]);
        }
    };
    // Art gives way to letters and their clear space.
    let hide = |g: &mut Grid, to: f32| -> Result<()> {
        if !over.is_empty() {
            let Laid { letters, bare } = over.lay((g.nx, g.ny), g.from_mm())?;
            (0..g.v.len()).filter(|i| bare[*i] || letters[*i] >= 0.5).for_each(|i| g.v[i] = to);
        }
        Ok(())
    };
    if parts.filled || !over.is_empty() {
        passes(&mut layers, solid, &|g| {
            each(g, &|kind, _, v| match kind { 0 => v / parts.top, FULL => 1.0, _ => 0.0 });
            if !over.is_empty() {
                let Laid { letters, bare } = over.lay((g.nx, g.ny), g.from_mm())?;
                for i in 0..g.v.len() {
                    g.v[i] = letters[i].max(if bare[i] { 0.0 } else { g.v[i] });
                }
            }
            Ok(())
        })?;
    }
    // Once, at a slant, so the lines never run along a straight edge.
    for (n, grey) in parts.greys.iter().enumerate() {
        let apart = spot / grey.cover;
        let fine = (apart / 0.03).ceil();
        let mut g = page.coverage(size, apart / fine, 45.0, mark)?;
        each(&mut g, &|kind, row, _| if kind == 2 + n as u8 && row % fine as usize == 0 { 1.0 } else { 0.0 });
        hide(&mut g, 0.0)?;
        layers.push(Layer { recipe: Recipe { passes: 1, pitch: apart, turn: 0.0, ..solid }, runs: g.runs(spot, size), photo: false });
    }
    if parts.photo {
        let dash = Dash::new(photo.speed, photo.pitch, spot);
        let table = dot_table(photo.pitch, spot, dash);
        let first = layers.len();
        passes(&mut layers, photo, &|g| {
            each(g, &|kind, _, v| {
                // Nearly black is black, or it leaves stray dots. The brightest tone is full white.
                let v = ((v / parts.top - 0.01) / 0.97).clamp(0.0, 1.0);
                if kind != PHOTO {
                    // What the other layers mark is not marked again by the end of a dash.
                    return if kind != 0 || v >= 0.5 { Grid::SHUT } else { 0.0 };
                }
                let x = v * 255.0;
                let i = (x as usize).min(254);
                table[i] + (x - i as f32) * (table[i + 1] - table[i])
            });
            hide(g, Grid::SHUT)?;
            g.shut_beyond(size);
            g.dither(dash);
            Ok(())
        })?;
        layers[first..].iter_mut().for_each(|l| l.photo = true);
    }
    layers.retain(|l| !l.runs.is_empty());
    if layers.is_empty() {
        let (this, other) = if mark == Mark::Dark { ("dark", "light") } else { ("light", "dark") };
        return Err(format!("the artwork has nothing {this} to mark; try --mark {other}").into());
    }
    Ok(Job { width: size.0, height: size.1, layers })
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

/// How long the beam is on before it marks, in seconds. Fitted to a photo of the first card
/// engraved, where anything from 30 to 75 us fits nearly as well.
pub const WARM: f64 = 50e-6;
/// How much a dash or a gap likes to go on. More makes longer dashes and less grain.
const STAY: f32 = 0.4;

/// What shading is made of: dashes long enough to outlast the start of the line, which leaves no mark.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Dash {
    /// Shortest dash and shortest gap, in pixels.
    on: usize,
    off: usize,
    /// What the start of a line loses, mm.
    lost: f64,
}

impl Dash {
    fn new(speed: f64, pitch: f64, spot: f64) -> Self {
        let lost = speed * WARM;
        let pixels = |mm: f64| ((mm / pitch - 1e-6).ceil() as usize).max(1);
        Self { on: pixels(spot + 1.8 * lost), off: pixels(1.5 * lost), lost }
    }
}

/// An even spread from 0 to 1, always the same for the same pixel.
fn noise(i: u32, j: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ j.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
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
    /// From mm, right and down from the middle, to pixels.
    fn from_mm(&self) -> tiny_skia::Transform {
        let k = 1.0 / self.pitch;
        tiny_skia::Transform::from_row(
            (k * self.cos) as f32, (k * self.sin) as f32, (k * -self.sin) as f32, (k * self.cos) as f32,
            self.nx as f32 / 2.0, self.ny as f32 / 2.0,
        )
    }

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

    /// The part of row `j` that lies on the object, round corners included, in mm along the row.
    /// It ends before it starts if there is none.
    fn on_object(&self, j: usize, size: (f64, f64)) -> (f64, f64) {
        let (p, r) = (self.place(0.0, j), corner(size));
        let (w, h) = (size.0 / 2.0, size.1 / 2.0);
        const NONE: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);
        let between = |p: f64, d: f64, half: f64| {
            if d.abs() < 1e-12 {
                return if p.abs() <= half + 1e-9 { (NONE.1, NONE.0) } else { NONE };
            }
            let (a, b) = ((-half - p) / d, (half - p) / d);
            (a.min(b), a.max(b))
        };
        let upright = |w: f64, h: f64| {
            let (x, y) = (between(p.0, self.cos, w), between(p.1, self.sin, h));
            (x.0.max(y.0), x.1.min(y.1))
        };
        let disc = |x: f64, y: f64| {
            let (x, y) = (x - p.0, y - p.1);
            let (mid, off) = (x * self.cos + y * self.sin, y * self.cos - x * self.sin);
            let half = (r * r - off * off).sqrt();
            if half.is_nan() { NONE } else { (mid - half, mid + half) }
        };
        // Two boxes and four discs make up the object, and no line leaves it twice.
        let (x, y) = (w - r, h - r);
        [upright(w, y), upright(x, h), disc(x, y), disc(-x, y), disc(x, -y), disc(-x, -y)]
            .into_iter()
            .filter(|p| p.0 <= p.1)
            .fold(NONE, |a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Runs over the marked pixels, held in by half a spot at each end so edges land true. Every
    /// line comes from here, and none leaves the object.
    fn runs(&self, spot: f64, size: (f64, f64)) -> Vec<Run> {
        let mut out = vec![];
        for j in 0..self.ny {
            let row = &self.v[j * self.nx..(j + 1) * self.nx];
            let on = self.on_object(j, size);
            let marked = |i: usize| row[i] >= 0.5 && Self::within(on, (i as f64 + 0.5) * self.pitch);
            let mut i = 0;
            while i < self.nx {
                if !marked(i) {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < self.nx && marked(i) {
                    i += 1;
                }
                let mid = (start + i) as f64 / 2.0 * self.pitch;
                let half = (((i - start) as f64 * self.pitch - spot) / 2.0).max(self.pitch / 2.0);
                out.push((self.place((mid - half).max(on.0), j), self.place((mid + half).min(on.1), j)));
            }
        }
        out
    }

    fn within(on: (f64, f64), x: f64) -> bool {
        x >= on.0 - 1e-9 && x <= on.1 + 1e-9
    }

    /// The value of a pixel that shading must stay out of.
    const SHUT: f32 = -1.0;

    /// Rows run past the edge and the round corners of the object. Dashes must not.
    fn shut_beyond(&mut self, size: (f64, f64)) {
        for j in 0..self.ny {
            let on = self.on_object(j, size);
            for i in (0..self.nx).filter(|i| !Self::within(on, (*i as f64 + 0.5) * self.pitch)) {
                self.v[j * self.nx + i] = Self::SHUT;
            }
        }
    }

    /// Replace greys by dashes, carrying each pixel's rounding error to its neighbours. A dash that
    /// has begun is finished, but not into `SHUT` pixels. One that comes to bare ground too short is
    /// made longer at its start, and only runs on into the ground where the art itself is too narrow.
    fn dither(&mut self, dash: Dash) {
        let nx = self.nx;
        let mut next = vec![0f32; nx + 2];
        for j in 0..self.ny {
            let mut here = std::mem::replace(&mut next, vec![0.0; nx + 2]);
            let ltr = j % 2 == 0;
            let asked = self.v[j * nx..(j + 1) * nx].to_vec();
            // Whether the beam is on, and for how many pixels it has been so.
            let (mut on, mut held) = (false, dash.off);
            // Take back the last `held` pixels before the `n`th: a dash cut too short to mark.
            let cut = |row: &mut [f32], n: usize, held: usize| (n - held..n).for_each(|n| row[if ltr { n } else { nx - 1 - n }] = 0.0);
            for n in 0..nx {
                let i = if ltr { n } else { nx - 1 - n };
                let want = self.v[j * nx + i];
                if want < 0.0 {
                    if on && held < dash.on {
                        cut(&mut self.v[j * nx..(j + 1) * nx], n, held);
                    }
                    self.v[j * nx + i] = 0.0;
                    (on, held) = (false, dash.off);
                    continue;
                }
                let ground = want <= 1e-5;
                if ground && on {
                    for n in (0..n - held).rev() {
                        let i = if ltr { n } else { nx - 1 - n };
                        if held >= dash.on || asked[i] <= 1e-5 {
                            break;
                        }
                        if self.v[j * nx + i] >= 0.5 {
                            // It has met the dash before.
                            held = dash.on;
                            break;
                        }
                        self.v[j * nx + i] = 1.0;
                        // The next row makes up for it.
                        next[i + 1] -= 1.0;
                        held += 1;
                    }
                }
                let must = held < if on { dash.on } else { dash.off };
                // Bare ground and solids stay clean: no stray dots.
                if ground && !(on && must) || want >= 0.999 && (on || !must) {
                    self.v[j * nx + i] = if ground { 0.0 } else { 1.0 };
                    held = if on != ground { held + 1 } else { 1 };
                    on = !ground;
                    continue;
                }
                let v = want + here[i + 1];
                // Without strong noise, the gaps of even tones line up from row to row as stripes.
                let least = 0.5 + 1.2 * (noise(i as u32, j as u32) - 0.5) + if on { -STAY } else { STAY };
                let dot = if must { on } else { v >= least };
                held = if dot == on { held + 1 } else { 1 };
                on = dot;
                let dot = if dot { 1.0 } else { 0.0 };
                self.v[j * nx + i] = dot;
                let e = (v - dot).clamp(-3.0, 3.0);
                let (fwd, back) = if ltr { (i + 2, i) } else { (i, i + 2) };
                here[fwd] += e * 7.0 / 16.0;
                next[back] += e * 3.0 / 16.0;
                next[i + 1] += e * 5.0 / 16.0;
                next[fwd] += e / 16.0;
            }
            if on && held < dash.on.min(nx) {
                cut(&mut self.v[j * nx..(j + 1) * nx], nx, held);
            }
        }
    }
}

/// Dashes spread wider than their pixels and lose their start. Find how many to place so each tone
/// comes out right, by drawing small patches and measuring what marks. Entry `i` answers for a tone of i/255.
fn dot_table(pitch: f64, spot: f64, dash: Dash) -> Arc<Vec<f32>> {
    // Measured once for each spacing and dash, since a grid asks for the same one many times.
    type Known = ((f64, f64, Dash), Arc<Vec<f32>>);
    static KNOWN: Mutex<Vec<Known>> = Mutex::new(vec![]);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = known.iter().find(|k| k.0 == (pitch, spot, dash)) {
        return k.1.clone();
    }
    let table = Arc::new(measure_dots(pitch, spot, dash));
    known.push(((pitch, spot, dash), table.clone()));
    table
}

fn measure_dots(pitch: f64, spot: f64, dash: Dash) -> Vec<f32> {
    // Room for many dashes, however fine the pixels are. A quick laser and fine lines need the most: 1256.
    let nx = (8 * dash.on.max(dash.off)).clamp(96, 1280);
    let ny = ((16.0 * spot / pitch).ceil() as usize).clamp(96, 1280);
    let measured: Vec<(f64, f64)> = (0..=32)
        .map(|i| {
            let p = i as f64 / 32.0;
            let mut g = Grid { nx, ny, pitch, sin: 0.0, cos: 1.0, v: vec![p as f32; nx * ny] };
            g.dither(dash);
            let size = (nx as f64 * pitch, ny as f64 * pitch);
            let mut plate = Plate::new(size, (pitch / 10.0).max(spot / 25.0));
            // Only what is left of each line after its start.
            let runs = g.runs(spot, size).into_iter().filter_map(|(a, b)| {
                let long = (b.0 - a.0).hypot(b.1 - a.1);
                let f = dash.lost / long;
                (long > dash.lost).then(|| ((a.0 + f * (b.0 - a.0), a.1 + f * (b.1 - a.1)), b))
            });
            plate.burn(&runs.collect::<Vec<_>>(), spot);
            (plate.v.iter().filter(|&&m| m).count() as f64 / plate.v.len() as f64, p)
        })
        .collect();
    // If even half the pixels leave no mark, there is nothing to go by.
    if measured[16].0 <= 0.0 {
        return (0..256).map(|t| t as f32 / 255.0).collect();
    }
    // The dashes at the edge of a patch are cut short, so even a solid one is not marked all over.
    let all = measured.last().map_or(1.0, |m| m.0);
    (0..256)
        .map(|t| {
            let want = t as f64 / 255.0 * all;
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
            let dash = Dash::new(r.speed, r.pitch, spot);
            let table = dot_table(r.pitch, spot, dash);
            g.v.iter_mut().for_each(|v| {
                let x = v.clamp(0.0, 1.0) * 255.0;
                let i = (x as usize).min(254);
                *v = table[i] + (x - i as f32) * (table[i + 1] - table[i]);
            });
            g.shut_beyond(size);
            g.dither(dash);
        }
        Ok(Layer { recipe: Recipe { passes: 1, ..r }, runs: g.runs(spot, size), photo: tone == Tone::Dots })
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

/// How solid art on color cards is drawn: twice, the second time crossing the first.
const CROSSED: (usize, f64) = (2, 90.0);

impl TestGrid {
    /// The settings for the solid half of a square.
    pub fn solid(&self, c: &Cell) -> Recipe {
        if self.material.mark == Mark::Light {
            Recipe { passes: CROSSED.0, turn: CROSSED.1, ..c.recipe }
        } else {
            c.recipe
        }
    }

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
            let solid = format!(
                r##"<rect width="90" height="46" fill="{ink}"/><path d="M0 77h90M0 80h90M0 83h90M0 87h90" stroke="{ink}" stroke-width="1"/>"##
            );
            let page = |body: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 90">{body}</svg>"##);
            let label = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 26"><text x="0" y="24" font-family="sans-serif" font-weight="bold" font-size="28" fill="{ink}">{}</text></svg>"##,
                c.name
            );
            let mut add = |svg: &str, size: (f64, f64), r: Recipe, tone: Tone, at: Pt| -> Result<()> {
                let part = plan(&Page::new(svg, None, fonts)?, size, r, tone, m.mark, spot)?;
                let shift = |p: Pt| (p.0 + at.0, p.1 + at.1);
                job.layers.extend(part.layers.into_iter().map(|l| Layer {
                    recipe: l.recipe,
                    photo: l.photo,
                    runs: l.runs.into_iter().map(|(a, b)| (shift(a), shift(b))).collect(),
                }));
                Ok(())
            };
            // Labels use the material's own settings, so they read the same everywhere.
            let writing = Recipe { passes: m.recipe.passes.min(2), clean_every: 0, ..m.recipe };
            add(&label, (self.cell, 2.6), writing, Tone::Solid, (c.at.0, c.at.1 + self.cell / 2.0 + 0.9))?;
            let (size, at) = ((self.cell, self.cell), (c.at.0, c.at.1 - 1.0));
            if m.mark == Mark::Light {
                // Each half is drawn as real art of its kind is, so the pick holds for real cards.
                add(&page(&solid), size, self.solid(c), Tone::Solid, at)?;
                add(&page(&detail), size, c.recipe, m.tone, at)?;
            } else {
                add(&page(&(solid + &detail)), size, c.recipe, m.tone, at)?;
            }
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
        // Either link may be the one another program draws.
        assert!(look(r##"<image xmlns:x="http://www.w3.org/1999/xlink" href="data:image/png;base64," x:href="a.png"/>"##).1);
        // Guides that exist only as an entity: cutting them would cut the file's head.
        let entity = r##"<!DOCTYPE svg [<!ENTITY e '<g id="guides"><rect width="2" height="2"/></g>'>]><svg xmlns="http://www.w3.org/2000/svg" width="9mm" height="9mm">&e;<rect width="1" height="1"/></svg>"##;
        assert_eq!(tidy(entity).0, entity);
    }

    #[test]
    fn even_tones_have_no_stripes() {
        const N: usize = 240;
        for tone in [0.4, 0.5, 0.6] {
            let mut g = Grid { nx: N, ny: N, pitch: 0.05, sin: 0.0, cos: 1.0, v: vec![tone; N * N] };
            g.dither(Dash::new(2000.0, 0.05, 0.065));
            // Each row without its ends, as the difference from the mean.
            let mean = g.v.iter().sum::<f32>() as f64 / (N * N) as f64;
            assert!((mean - tone as f64).abs() < 0.01, "{tone}: {mean:.3}");
            let at = |i: usize, j: usize| g.v[j * N + i] as f64 - mean;
            // How alike rows 16 apart are: 1 if they are the same, 0 if they have nothing in common.
            // Weak noise gave 0.2 to 0.7 here, and strong noise no more than 0.02.
            let sum = |f: &dyn Fn(usize, usize) -> f64| (0..N - 16).flat_map(|j| (20..N - 20).map(move |i| (i, j))).map(|(i, j)| f(i, j)).sum::<f64>();
            let alike = sum(&|i, j| at(i, j) * at(i, j + 16)) / sum(&|i, j| at(i, j).powi(2));
            assert!(alike.abs() < 0.12, "{tone}: {alike:.3}");
        }
    }

    #[test]
    fn greys_are_measured_well_with_fine_lines_and_a_quick_laser() {
        for (speed, pitch) in [(2000.0, 0.05), (4000.0, 0.01), (8000.0, 0.005)] {
            let dash = Dash::new(speed, pitch, 0.065);
            let t = measure_dots(pitch, 0.065, dash);
            assert!(t[0] == 0.0 && t[255] == 1.0 && t.windows(2).all(|p| p[0] <= p[1]), "{speed} {pitch}: {t:?}");
            // Lines this close overlap, so it takes fewer of them, but never next to none or all.
            assert!((0.05..0.75).contains(&t[128]) && t[230] < 0.98 && t[128] - t[64] > 0.02, "{speed} {pitch}: {} {} {}", t[64], t[128], t[230]);
        }
        // A laser that is off its mark before it starts to mark anything must not turn grey into white.
        let t = measure_dots(0.05, 0.065, Dash { lost: 100.0, ..Dash::new(2000.0, 0.05, 0.065) });
        assert!((t[128] - 128.0 / 255.0).abs() < 1e-6);
    }
}
