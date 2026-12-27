//! Dark marks on a silver card. It has no dye to remove: very short pulses, on lines far closer than
//! the beam is wide, turn the surface itself grey or black.
//!
//! Lines this close have to lie on whole steps of the mirrors, or rounding would draw some twice and
//! skip others. The art is worked out on a wider grid, and every row of that is filled with fine lines.
use crate::flat::{self, Cell, Fonts, Job, Layer, Mark, Page, Pt, Recipe, Run, Tone, CARD};
use crate::Result;

/// The smallest move of the mirrors with the B6's 150 mm lens, mm. Silver jobs are engraved at exactly this scale:
/// the engine refuses a lens file made for another one.
pub const STEP: f64 = 157.5 / 65536.0;
/// Rows of the grid that shapes and photos are worked out on, in steps.
const ROW: usize = 4;
const DOT: usize = 20;
/// Why some art is refused.
pub const GREYS: &str = "flat greys can't be engraved on silver yet. Make them black or white in the design";

/// How far apart the lines of a recipe are, in whole steps.
pub fn steps(r: &Recipe) -> usize {
    (r.pitch / STEP).round().clamp(1.0, 400.0) as usize
}

/// The recipe to plan art with, for `fill` to turn into fine lines. One pass, all lines level.
pub fn rows(r: Recipe, photo: bool) -> Result<Recipe> {
    if !(r.pitch >= 0.002 && r.pitch <= 1.0) {
        return Err("line spacing must be between 0.002 and 1".into());
    }
    let p = steps(&r);
    let n = if photo { (DOT as f64 / p as f64).round().max(1.0) as usize } else { ROW.div_ceil(p) };
    let out = Recipe { pitch: (n * p) as f64 * STEP, passes: 1, turn: 0.0, clean_every: 0, ..r };
    out.check()?;
    Ok(out)
}

/// The job with every row filled with lines as far apart as `solid`, or for photos `photo`, says.
/// Only for level rows, which is all that `rows` gives. Flat greys are drawn at a slant, so they are refused.
pub fn fill(job: &Job, solid: &Recipe, photo: &Recipe) -> Result<Job> {
    let half = job.height / 2.0;
    let fine = |l: &Layer| {
        if l.runs.iter().any(|(a, b)| a.1 != b.1) {
            return Err(GREYS.into());
        }
        let p = steps(if l.photo { photo } else { solid }) as i64;
        let n = ((l.recipe.pitch / STEP).round() as i64 / p).max(1);
        let mut runs = Vec::with_capacity(l.runs.len() * n as usize);
        for &(a, b) in &l.runs {
            // Rows lie on whole or half steps. A quarter makes all of them round the same way.
            let first = (a.1 / STEP - ((n - 1) * p) as f64 / 2.0 + 0.25).floor() as i64;
            for k in 0..n {
                let y = (first + k * p) as f64 * STEP;
                // The outer lines of a row on the edge would be past it.
                if y.abs() > half {
                    continue;
                }
                runs.push(if k % 2 == 0 { ((a.0, y), (b.0, y)) } else { ((b.0, y), (a.0, y)) });
            }
        }
        Ok(Layer { recipe: Recipe { pitch: p as f64 * STEP, ..l.recipe }, runs, photo: l.photo })
    };
    let out = Job { width: job.width, height: job.height, layers: job.layers.iter().map(fine).collect::<Result<_>>()? };
    agree(job, &out)?;
    Ok(out)
}

/// Pictures are made from `shown` and the laser draws `drawn`. Refuses them unless, layer by layer, they
/// cover as much of the card, in the same place.
pub fn agree(shown: &Job, drawn: &Job) -> Result<()> {
    let look = |l: &Layer| {
        let long: f64 = l.runs.iter().map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum();
        let ends = l.runs.iter().flat_map(|r| [r.0, r.1]);
        let side = |f: fn(&Pt) -> f64| ends.clone().map(|q| f(&q)).fold(f64::MIN, f64::max);
        (long * l.recipe.pitch, [side(|q| q.0), side(|q| -q.0), side(|q| q.1), side(|q| -q.1)])
    };
    let same = shown.layers.len() == drawn.layers.len()
        && shown.layers.iter().zip(&drawn.layers).all(|(a, b)| {
            let ((ink, box_a), (laid, box_b)) = (look(a), look(b));
            // Rows are up to 0.05 mm apart, and half of one can be past the edge.
            (ink - laid).abs() <= 0.02 * ink + 0.05 && box_a.iter().zip(box_b).all(|(p, q)| (p - q).abs() < 0.06)
        });
    if same { Ok(()) } else { Err("the picture and the laser's path don't match, so this can't be engraved".into()) }
}

/// Side of a test square, in steps: 2.3 mm. Every spacing on the card divides it. Small, because the card is thin and these settings are hot.
const SIDE: i64 = 960;
/// Between the middles of squares, mm.
const APART: Pt = (8.0, 10.0);
/// The middle of square C3 and the one below it, from that of the card, mm. The labels are to the left and above.
const MIDDLE: Pt = (2.5, -1.5);

/// The test card for silver: rows are kinds of pulse and columns their power. The last row keeps
/// both and spreads the lines, for greys. From what Trotec and owners of JPT lasers report for black
/// on aluminum, with the nearest pulses this laser has.
pub fn test_cells() -> Vec<Cell> {
    let recipe = |ns: u16, khz: f64, speed: f64, power: f64, p: usize| Recipe {
        speed, power, khz, ns, pitch: p as f64 * STEP, passes: 1, turn: 0.0, clean_every: 0,
    };
    let mut out = vec![];
    for j in 0..6 {
        for i in 0..5 {
            let power = [20.0, 30.0, 45.0, 60.0, 80.0][i];
            let r = match j {
                0 => recipe(9, 200.0, 1500.0, power, 1),
                1 => recipe(9, 250.0, 1200.0, power, 1),
                2 => recipe(6, 540.0, 1000.0, power, 1),
                3 => recipe(9, 625.0, 1000.0, power, 1),
                4 => recipe(4, 430.0, 1000.0, power, 2),
                _ => recipe(9, 200.0, 1500.0, 45.0, [2, 3, 4, 6, 8][i]),
            };
            let at = (MIDDLE.0 + (i as f64 - 2.0) * APART.0, MIDDLE.1 + (2.5 - j as f64) * APART.1);
            out.push(Cell { name: format!("{}{}", (b'A' + i as u8) as char, j + 1), recipe: r, at: (whole(at.0) as f64 * STEP, whole(at.1) as f64 * STEP) });
        }
    }
    out
}

/// Side of a test square, mm.
pub fn side() -> f64 {
    SIDE as f64 * STEP
}

fn whole(mm: f64) -> i64 {
    (mm / STEP).round() as i64
}

/// The squares in the order they are drawn. Each is far from the one before, and at least four
/// others come between neighbours, so the card can take the heat away.
fn order(n: usize) -> impl Iterator<Item = usize> {
    (0..n).map(move |i| i * 7 % n)
}

/// Plan the whole test card.
pub fn test_card(fonts: &Fonts) -> Result<Job> {
    let cells = test_cells();
    let mut job = Job { width: CARD.0, height: CARD.1, layers: vec![] };
    // One setting for every label, so they can be read even if some squares fail.
    let ink = cells.iter().find(|c| c.name == "C2").ok_or("the test card has no labels")?.recipe;
    let mut label = Layer { recipe: ink, runs: vec![], photo: false };
    let mut write = |s: &str, at: Pt| -> Result<()> {
        const SIZE: Pt = (3.0, 3.0);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 30"><text x="15" y="23" text-anchor="middle" font-family="sans-serif" font-weight="bold" font-size="22">{s}</text></svg>"##
        );
        let part = flat::plan(&Page::new(&svg, None, fonts)?, SIZE, rows(ink, false)?, Tone::Solid, Mark::Dark, 0.05)?;
        let to = (whole(at.0) as f64 * STEP, whole(at.1) as f64 * STEP);
        let shift = |q: Pt| (q.0 + to.0, q.1 + to.1);
        label.runs.extend(fill(&part, &ink, &ink)?.layers.iter().flat_map(|l| &l.runs).map(|r| (shift(r.0), shift(r.1))));
        Ok(())
    };
    for i in 0..5 {
        write(&cells[i].name[..1], (cells[i].at.0, cells[i].at.1 + 5.0))?;
    }
    for c in cells.iter().step_by(5) {
        write(&c.name[1..], (c.at.0 - 5.0, c.at.1))?;
    }
    job.layers.push(label);
    for c in order(cells.len()).map(|i| &cells[i]) {
        let (x, y, p) = (whole(c.at.0), whole(c.at.1), steps(&c.recipe) as i64);
        let at = |x: i64, y: i64| (x as f64 * STEP, y as f64 * STEP);
        let runs = (0..SIDE / p).map(|k| -> Run {
            let y = y + SIDE / 2 - k * p;
            let (a, b) = (at(x - SIDE / 2, y), at(x + SIDE / 2, y));
            if k % 2 == 0 { (a, b) } else { (b, a) }
        });
        job.layers.push(Layer { recipe: c.recipe, runs: runs.collect(), photo: false });
    }
    Ok(job)
}

/// The most energy a job can put out, in joules: as if every percent were a percent of 60 W, and
/// with the beam on for `extra` seconds more at each line. Below its full-power rate it gives less.
pub fn most_joules(job: &Job, extra: f64) -> f64 {
    job.layers.iter().map(|l| {
        let long: f64 = l.runs.iter().map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum();
        (long / l.recipe.speed + extra * l.runs.len() as f64) * 60.0 * l.recipe.power / 100.0
    }).sum()
}
