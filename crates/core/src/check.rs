//! Finds parts of flat artwork too fine for the laser to draw cleanly.
use crate::flat::{Mark, Page};
use crate::Result;

/// Pixel size of the check, mm.
const PX: f64 = 0.04;
/// A corner always loses a little to a round brush. Less than this, in square mm, is only that.
const CORNER: f64 = 0.08;

/// A box around a spot, in mm from the top left of the piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// A gap that may close up, not a line that may break.
    pub gap: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub spots: Vec<Spot>,
    /// Smallest distance from a mark to the edge, mm.
    pub edge: f64,
}

/// Look for lines and gaps narrower than `limit` mm. Greys count as marked from half tone up.
pub fn check(page: &Page, size: (f64, f64), mark: Mark, limit: f64) -> Result<Report> {
    if !(limit > 0.0 && limit.is_finite()) {
        return Err("the smallest detail must be more than 0 mm".into());
    }
    let (nx, ny, v) = page.marks(size, PX, mark)?;
    let mut edge = f64::MAX;
    for (i, _) in v.iter().enumerate().filter(|(_, m)| **m) {
        let (x, y) = (i % nx, i / nx);
        edge = edge.min(x.min(y).min(nx - 1 - x).min(ny - 1 - y) as f64 * PX);
    }
    let gaps: Vec<bool> = v.iter().map(|m| !m).collect();
    let mut found = vec![];
    for (set, gap) in [(&v, false), (&gaps, true)] {
        // What a round brush of the smallest size cannot reach from inside the shape.
        let r = (limit / 2.0 / PX) as f32;
        let inside = distance(set, nx, ny, false);
        let core: Vec<bool> = inside.iter().map(|d| *d >= r).collect();
        let reach = distance(&core, nx, ny, true);
        let lost: Vec<bool> = set.iter().zip(&reach).map(|(m, d)| *m && *d > r + 1.0).collect();
        found.extend(groups(&lost, nx, ny).into_iter().map(|g| (g.0, Spot { gap, ..g.1 })));
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    Ok(Report { spots: join(found.into_iter().map(|f| f.1).collect()), edge })
}

/// One box for spots within a millimetre of each other, such as the letters of a line of text.
fn join(spots: Vec<Spot>) -> Vec<Spot> {
    let near = |a: &Spot, b: &Spot| a.x < b.x + b.w + 1.0 && b.x < a.x + a.w + 1.0 && a.y < b.y + b.h + 1.0 && b.y < a.y + a.h + 1.0;
    let mut out: Vec<Spot> = vec![];
    for mut s in spots {
        // A box that grows may reach others, so look again until it reaches none.
        while let Some(i) = out.iter().position(|o| near(o, &s)) {
            let o = out.swap_remove(i);
            let (x, y) = (s.x.min(o.x), s.y.min(o.y));
            let (w, h) = ((s.x + s.w).max(o.x + o.w) - x, (s.y + s.h).max(o.y + o.h) - y);
            s = Spot { x, y, w, h, gap: s.gap && o.gap };
        }
        out.push(s);
    }
    out
}

/// Distance in pixels to the nearest pixel outside `set`, or with `to` the nearest one in it
/// (Felzenszwalb and Huttenlocher). Beyond the page is not outside.
fn distance(set: &[bool], nx: usize, ny: usize, to: bool) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut d: Vec<f32> = set.iter().map(|m| if *m == to { 0.0 } else { FAR }).collect();
    let mut line = vec![];
    let mut out = vec![0f32; nx.max(ny)];
    for y in 0..ny {
        let row = &mut d[y * nx..(y + 1) * nx];
        line.clear();
        line.extend_from_slice(row);
        lower(&line, &mut out);
        row.copy_from_slice(&out[..nx]);
    }
    for x in 0..nx {
        line.clear();
        line.extend((0..ny).map(|y| d[y * nx + x]));
        lower(&line, &mut out);
        for y in 0..ny {
            d[y * nx + x] = out[y];
        }
    }
    d.iter_mut().for_each(|v| *v = v.sqrt());
    d
}

/// Lower envelope of the parabolas standing on `f`.
fn lower(f: &[f32], out: &mut [f32]) {
    let mut at: Vec<usize> = Vec::with_capacity(f.len());
    let mut from: Vec<f64> = Vec::with_capacity(f.len());
    let h = |q: usize| f[q] as f64 + (q * q) as f64;
    for q in 0..f.len() {
        loop {
            let Some(&p) = at.last() else {
                at.push(q);
                from.push(f64::MIN);
                break;
            };
            let s = (h(q) - h(p)) / (2.0 * (q - p) as f64);
            if s > *from.last().unwrap_or(&f64::MIN) {
                at.push(q);
                from.push(s);
                break;
            }
            at.pop();
            from.pop();
        }
    }
    let mut k = 0;
    for (q, o) in out.iter_mut().enumerate().take(f.len()) {
        while k + 1 < at.len() && from[k + 1] < q as f64 {
            k += 1;
        }
        let d = q as f64 - at[k] as f64;
        *o = (d * d) as f32 + f[at[k]];
    }
}

/// Connected patches big enough to matter, with their area in pixels.
fn groups(set: &[bool], nx: usize, ny: usize) -> Vec<(usize, Spot)> {
    let mut seen = vec![false; set.len()];
    let (mut out, mut todo) = (vec![], vec![]);
    for i in 0..set.len() {
        if !set[i] || seen[i] {
            continue;
        }
        seen[i] = true;
        todo.push(i);
        let (mut n, mut x0, mut y0, mut x1, mut y1) = (0, nx, ny, 0, 0);
        while let Some(p) = todo.pop() {
            let (x, y) = (p % nx, p / nx);
            n += 1;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for b in y.saturating_sub(1)..(y + 2).min(ny) {
                for a in x.saturating_sub(1)..(x + 2).min(nx) {
                    let q = b * nx + a;
                    if set[q] && !seen[q] {
                        seen[q] = true;
                        todo.push(q);
                    }
                }
            }
        }
        if n as f64 * PX * PX >= CORNER {
            let mm = |v: usize| v as f64 * PX;
            out.push((n, Spot { x: mm(x0), y: mm(y0), w: mm(x1 + 1 - x0), h: mm(y1 + 1 - y0), gap: false }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flat::Fonts;

    fn look(art: &str) -> Report {
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect width="40" height="40"/>{art}</svg>"##);
        check(&Page::new(&svg, None, &Fonts::system()).unwrap(), (40.0, 40.0), Mark::Light, 0.22).unwrap()
    }

    #[test]
    fn finds_thin_lines_and_gaps_and_leaves_the_rest() {
        let r = look(r##"<g stroke="#fff" fill="none"><path d="M5 5L30 12" stroke-width=".12"/><path d="M5 9L30 16" stroke-width=".3"/></g>
            <path d="M5 20h12v6h-12zM17.14 20h12v6h-12z" fill="#fff"/><path d="M20 30l4 7h-8z" fill="#fff"/>"##);
        assert_eq!(r.spots.len(), 2, "{:?}", r.spots);
        let line = r.spots.iter().find(|s| !s.gap).unwrap();
        assert!((line.x - 5.0).abs() < 0.3 && (line.w - 25.0).abs() < 0.6, "{line:?}");
        let gap = r.spots.iter().find(|s| s.gap).unwrap();
        assert!((gap.x - 17.0).abs() < 0.1 && (gap.h - 6.0).abs() < 0.4, "{gap:?}");
        let text = look(r##"<text x="8" y="20" font-family="sans-serif" font-size="1.6" fill="#fff">very small words</text>"##);
        assert_eq!(text.spots.len(), 1, "{:?}", text.spots);
        assert!((r.edge - 3.0).abs() < 0.1, "{}", r.edge);
    }
}
