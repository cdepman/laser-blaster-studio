//! What the red light follows: the outer edges of what a job engraves, few and simple enough that
//! a lap is quick.
use crate::flat::{Layer, Pt};

/// Width of a pixel, mm.
const CELL: f64 = 0.05;
/// Empty pixels around the card. More than any gap that is closed.
const PAD: usize = 24;
/// How far a line may leave the true edge, mm, for shapes and for photos.
const LOOSE: (f64, f64) = (0.1, 0.3);
/// Gaps in photos up to twice this are closed, mm. Their dots have no edge of their own.
const PHOTO_GAP: f64 = 1.0;
/// Shapes smaller than this are specks, mm.
const SPECK: f64 = 0.8;
/// Letters up to this height may become a box around their line, mm.
const LETTER: f64 = 6.5;
/// The longest lap, seconds. Slower than this and the light no longer reads as one picture.
pub const LONGEST: f64 = 0.6;

/// One time around everything. The light moves at 2000 mm/s, in steps of up to 2 mm that cost 0.07 ms each.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lap {
    pub lit: f64,
    /// Between shapes, with the light off.
    pub dark: f64,
    pub seconds: f64,
}

pub fn lap(shapes: &[Vec<Pt>]) -> Lap {
    let far = |a: Pt, b: Pt| (a.0 - b.0).hypot(a.1 - b.1);
    let (mut l, mut moves) = (Lap::default(), 0.0);
    for (i, s) in shapes.iter().enumerate() {
        for w in s.windows(2) {
            let d = far(w[0], w[1]);
            l.lit += d;
            moves += (d / 2.0).ceil().max(1.0);
        }
        let before = &shapes[(i + shapes.len() - 1) % shapes.len()];
        l.dark += far(before[before.len() - 1], s[0]);
        moves += 1.0;
    }
    l.seconds = (l.lit + l.dark) / 2000.0 + moves * 7e-5;
    l
}

struct Mask {
    nx: usize,
    ny: usize,
    on: Vec<bool>,
}

impl Mask {
    fn new<'a>(layers: impl Iterator<Item = &'a Layer>, size: (f64, f64)) -> Self {
        let cells = |mm: f64| (mm / CELL).ceil() as usize + 2 * PAD;
        let (nx, ny) = (cells(size.0), cells(size.1));
        let mut on = vec![false; nx * ny];
        for (a, b) in layers.flat_map(|l| &l.runs) {
            let n = ((b.0 - a.0).hypot(b.1 - a.1) / (0.8 * CELL)).ceil().max(1.0);
            for i in 0..=n as usize {
                let t = i as f64 / n;
                let x = (size.0 / 2.0 + a.0 + t * (b.0 - a.0)) / CELL + PAD as f64;
                let y = (size.1 / 2.0 - a.1 - t * (b.1 - a.1)) / CELL + PAD as f64;
                if x >= 0.0 && y >= 0.0 && (x as usize) < nx && (y as usize) < ny {
                    on[y as usize * nx + x as usize] = true;
                }
            }
        }
        Self { nx, ny, on }
    }

    /// Every pixel within `r` mm of one that is `from`.
    fn near(&self, from: bool, r: f64) -> Vec<bool> {
        let reach = r / CELL;
        let n = reach as usize;
        // How far away the nearest one is in the same column, then across each row.
        let mut up = vec![u16::MAX; self.on.len()];
        for x in 0..self.nx {
            for down in [true, false] {
                let mut d = u16::MAX;
                for k in 0..self.ny {
                    let i = (if down { k } else { self.ny - 1 - k }) * self.nx + x;
                    d = if self.on[i] == from { 0 } else { d.saturating_add(1) };
                    up[i] = up[i].min(d);
                }
            }
        }
        let tall: Vec<u16> = (0..=n).map(|dx| (reach * reach - (dx * dx) as f64).max(0.0).sqrt() as u16).collect();
        let mut out = vec![false; self.on.len()];
        for y in 0..self.ny {
            let row = &up[y * self.nx..][..self.nx];
            for x in 0..self.nx {
                out[y * self.nx + x] = row[x] == 0
                    || (0..=n).any(|dx| x >= dx && row[x - dx] <= tall[dx] || x + dx < self.nx && row[x + dx] <= tall[dx]);
            }
        }
        out
    }

    /// Close gaps up to `2 * r` mm wide.
    fn close(&mut self, r: f64) {
        self.on = self.near(true, r);
        self.on = self.near(false, r).into_iter().map(|gone| !gone).collect();
    }
}

/// A connected area of marks, or of the bare space between them.
struct Area {
    mark: bool,
    /// The area around it.
    parent: usize,
    first: usize,
    count: usize,
    lo: (usize, usize),
    hi: (usize, usize),
}

/// Areas in order of their first pixel, so a parent comes before what it holds. The first is the space around it all.
fn areas(m: &Mask) -> (Vec<Area>, Vec<u32>) {
    let (mut of, mut all, mut todo) = (vec![u32::MAX; m.on.len()], Vec::<Area>::new(), vec![]);
    for first in 0..m.on.len() {
        if of[first] != u32::MAX {
            continue;
        }
        let (id, mark) = (all.len() as u32, m.on[first]);
        let at = (first % m.nx, first / m.nx);
        // What lies above the first pixel of an area is around it.
        let parent = if first < m.nx { 0 } else { of[first - m.nx] as usize };
        let mut a = Area { mark, parent, first, count: 0, lo: at, hi: at };
        of[first] = id;
        todo.push(first);
        while let Some(i) = todo.pop() {
            let (x, y) = (i % m.nx, i / m.nx);
            a.count += 1;
            a.lo = (a.lo.0.min(x), a.lo.1.min(y));
            a.hi = (a.hi.0.max(x), a.hi.1.max(y));
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                // Marks also touch at their corners. Space does not.
                if !mark && dx != 0 && dy != 0 {
                    continue;
                }
                let (u, v) = (x as i32 + dx, y as i32 + dy);
                if u < 0 || v < 0 || u >= m.nx as i32 || v >= m.ny as i32 {
                    continue;
                }
                let j = v as usize * m.nx + u as usize;
                if of[j] == u32::MAX && m.on[j] == mark {
                    of[j] = id;
                    todo.push(j);
                }
            }
        }
        all.push(a);
    }
    (all, of)
}

/// Around the outside of an area, clockwise, as the middles of its pixels' sides, in pixels.
fn edge(m: &Mask, of: &[u32], id: usize, a: &Area) -> Vec<Pt> {
    let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x < m.nx as i32 && y < m.ny as i32 && of[y as usize * m.nx + x as usize] == id as u32;
    let start = ((a.first % m.nx) as i32, (a.first / m.nx) as i32);
    let (mut p, mut d, mut out) = (start, (1, 0), vec![]);
    loop {
        out.push((p.0 as f64 + d.0 as f64 / 2.0, p.1 as f64 + d.1 as f64 / 2.0));
        p = (p.0 + d.0, p.1 + d.1);
        // The pixels ahead, on either side of the way.
        let ahead = |side: i32| {
            let (rx, ry) = (-d.1 * side, d.0 * side);
            inside(p.0 + (d.0 + rx - 1) / 2, p.1 + (d.1 + ry - 1) / 2)
        };
        let (left, right) = (ahead(-1), ahead(1));
        let turn = if a.mark { if left { -1 } else if right { 0 } else { 1 } } else if !right { 1 } else if left { -1 } else { 0 };
        d = match turn { 1 => (-d.1, d.0), -1 => (d.1, -d.0), _ => d };
        if p == start && d == (1, 0) {
            return out;
        }
    }
}

/// Fewer points, none of the dropped ones more than `loose` from the line. Closed: the first comes last again.
fn simplify(p: &[Pt], loose: f64) -> Vec<Pt> {
    let far = |a: Pt, b: Pt| (a.0 - b.0).hypot(a.1 - b.1);
    let most = |from: Pt| (0..p.len()).max_by(|&a, &b| far(p[a], from).total_cmp(&far(p[b], from))).unwrap_or(0);
    // Two points that are far apart are both real corners.
    let a = most(p[0]);
    let p: Vec<Pt> = (0..=p.len()).map(|i| p[(a + i) % p.len()]).collect();
    let b = (0..p.len()).max_by(|&i, &j| far(p[i], p[0]).total_cmp(&far(p[j], p[0]))).unwrap_or(0);
    let mut keep = vec![false; p.len()];
    for i in [0, b, p.len() - 1] {
        keep[i] = true;
    }
    let mut todo = vec![(0, b), (b, p.len() - 1)];
    while let Some((i, j)) = todo.pop() {
        let (x, y) = (p[j].0 - p[i].0, p[j].1 - p[i].1);
        let off = |q: Pt| {
            let t = (((q.0 - p[i].0) * x + (q.1 - p[i].1) * y) / (x * x + y * y).max(1e-12)).clamp(0.0, 1.0);
            far(q, (p[i].0 + t * x, p[i].1 + t * y))
        };
        let Some(k) = (i + 1..j).max_by(|&a, &b| off(p[a]).total_cmp(&off(p[b]))) else { continue };
        if off(p[k]) > loose {
            keep[k] = true;
            todo.extend([(i, k), (k, j)]);
        }
    }
    p.into_iter().zip(keep).filter(|k| k.1).map(|k| k.0).collect()
}

struct Shape {
    points: Vec<Pt>,
    lo: Pt,
    hi: Pt,
}

impl Shape {
    fn new(points: Vec<Pt>) -> Self {
        let fold = |f: fn(f64, f64) -> f64, from: f64| points.iter().fold((from, from), |m, p| (f(m.0, p.0), f(m.1, p.1)));
        Self { lo: fold(f64::min, f64::MAX), hi: fold(f64::max, f64::MIN), points }
    }
    fn width(&self) -> f64 {
        self.hi.0 - self.lo.0
    }
    fn height(&self) -> f64 {
        self.hi.1 - self.lo.1
    }
    fn size(&self) -> f64 {
        self.width().hypot(self.height())
    }
}

/// Lines of small letters, as places in `all`. The smallest letters come first.
fn lines(all: &[Shape]) -> Vec<Vec<usize>> {
    let mut left: Vec<usize> = (0..all.len()).filter(|&i| all[i].height() <= LETTER).collect();
    left.sort_by(|&a, &b| all[a].lo.0.total_cmp(&all[b].lo.0));
    let mut out: Vec<Vec<usize>> = vec![];
    for i in left {
        let s = &all[i];
        let fits = |l: &&mut Vec<usize>| {
            let (mut lo, mut hi, mut end) = (f64::MAX, f64::MIN, f64::MIN);
            for &k in l.iter() {
                (lo, hi, end) = (lo.min(all[k].lo.1), hi.max(all[k].hi.1), end.max(all[k].hi.0));
            }
            let shared = s.hi.1.min(hi) - s.lo.1.max(lo);
            shared > 0.5 * s.height().min(hi - lo) && s.lo.0 - end < 1.5 * s.height().max(hi - lo)
        };
        match out.iter_mut().find(fits) {
            Some(l) => l.push(i),
            None => out.push(vec![i]),
        }
    }
    out.retain(|l| l.len() > 2);
    let tall = |l: &Vec<usize>| l.iter().map(|&i| all[i].height()).fold(0.0, f64::max);
    out.sort_by(|a, b| tall(a).total_cmp(&tall(b)));
    out
}

/// Start with the largest, then always go to the nearest point that is left.
fn order(mut all: Vec<Shape>) -> Vec<Vec<Pt>> {
    all.sort_by(|a, b| b.size().total_cmp(&a.size()));
    let mut left: Vec<Vec<Pt>> = all.into_iter().map(|s| s.points).collect();
    let mut out: Vec<Vec<Pt>> = vec![];
    while !left.is_empty() {
        let (mut best, mut near) = ((0, 0), f64::MAX);
        if let Some(at) = out.last().map(|s| s[0]) {
            for (i, s) in left.iter().enumerate() {
                for (k, p) in s.iter().enumerate() {
                    let d = (p.0 - at.0).hypot(p.1 - at.1);
                    if d < near {
                        (best, near) = ((i, k), d);
                    }
                }
            }
        }
        let mut s = left.remove(best.0);
        s.pop();
        let n = s.len();
        s.rotate_left(best.1 % n);
        s.push(s[0]);
        out.push(s);
    }
    out
}

/// Closed shapes in mm, right and away from the middle, in the order to draw them. Empty if nothing is engraved.
pub fn shapes(layers: &[Layer], size: (f64, f64)) -> Vec<Vec<Pt>> {
    let mut mask = Mask::new(layers.iter().filter(|l| !l.photo), size);
    // Even greys are spaced lines.
    let apart = layers.iter().filter(|l| !l.photo).map(|l| l.recipe.pitch).fold(0.0, f64::max);
    mask.close((0.75 * apart).clamp(0.12, 0.5));
    let mut dots = Mask::new(layers.iter().filter(|l| l.photo), size);
    if dots.on.contains(&true) {
        dots.close(PHOTO_GAP);
        // Leave out crumbs beside the subject.
        let (all, of) = areas(&dots);
        let most = all.iter().filter(|a| a.mark).map(|a| a.count).max().unwrap_or(0);
        for (i, on) in dots.on.iter_mut().enumerate() {
            *on &= all[of[i] as usize].count * 20 >= most;
            mask.on[i] |= *on;
        }
    }
    let (all, of) = areas(&mask);
    let has_dots = {
        let mut has = vec![false; all.len()];
        (0..of.len()).filter(|&i| dots.on[i]).for_each(|i| has[of[i] as usize] = true);
        has
    };
    let marks = || all.iter().filter(|a| a.mark);
    let Some(x0) = marks().map(|a| a.lo.0).min() else { return vec![] };
    let (x1, y0, y1) = (marks().map(|a| a.hi.0).max().unwrap_or(0), marks().map(|a| a.lo.1).min().unwrap_or(0), marks().map(|a| a.hi.1).max().unwrap_or(0));
    // Something that goes around nearly everything is a frame or a background: what is in it counts too.
    let around = |a: &Area| a.mark && 10 * (a.hi.0 - a.lo.0) >= 8 * (x1 - x0) && 10 * (a.hi.1 - a.lo.1) >= 8 * (y1 - y0);
    let thin = |a: &Area| 3 * a.count < (a.hi.0 - a.lo.0) * (a.hi.1 - a.lo.1);
    let mut open = vec![false; all.len()];
    open[0] = true;
    let mut found = vec![];
    for (id, a) in all.iter().enumerate().skip(1) {
        if !open[a.parent] {
            continue;
        }
        let frame = a.mark && around(a) && thin(a);
        // A hole in a background is drawn itself. One in a frame only holds what is drawn.
        open[id] = if a.mark { around(a) } else { thin(&all[a.parent]) };
        if a.mark || !thin(&all[a.parent]) {
            let mm = |p: Pt| {
                let on = |v: f64, size: f64| ((v - PAD as f64) * CELL).clamp(0.0, size) - size / 2.0;
                (on(p.0, size.0), -on(p.1, size.1))
            };
            let points: Vec<Pt> = edge(&mask, &of, id, a).into_iter().map(mm).collect();
            let loose = if has_dots[id] && !frame { LOOSE.1 } else { LOOSE.0 };
            found.push(Shape::new(simplify(&points, loose)));
        }
    }
    if found.iter().any(|s| s.size() >= SPECK) {
        found.retain(|s| s.size() >= SPECK);
    }
    let long = |all: &[Shape]| lap(&order(all.iter().map(|s| Shape::new(s.points.clone())).collect())).seconds > LONGEST;
    while long(&found) {
        let Some(line) = lines(&found).into_iter().next() else { break };
        let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for &i in &line {
            lo = (lo.0.min(found[i].lo.0), lo.1.min(found[i].lo.1));
            hi = (hi.0.max(found[i].hi.0), hi.1.max(found[i].hi.1));
        }
        let mut i = 0;
        found.retain(|_| (!line.contains(&i), i += 1).0);
        found.push(Shape::new(vec![lo, (hi.0, lo.1), hi, (lo.0, hi.1), lo]));
    }
    found.sort_by(|a, b| b.size().total_cmp(&a.size()));
    while found.len() > 1 && long(&found) {
        found.pop();
    }
    order(found)
}
