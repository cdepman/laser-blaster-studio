//! Interval arithmetic along scan lines: the basis for hatching and seam checks.

pub type P2 = (f64, f64);
pub type Spans = Vec<(f64, f64)>;

#[derive(Debug, Clone)]
pub struct Region {
    pub contours: Vec<Vec<P2>>,
    pub even_odd: bool,
    /// Dark artwork is engraved. Light artwork on top of it clears it again.
    pub engrave: bool,
}

/// Regions with their edges sorted into bins, so each scan line only visits edges near it.
pub struct Index {
    lo: f64,
    hi: f64,
    regions: Vec<(bool, bool, Vec<Vec<(P2, P2)>>)>,
}

const BIN: f64 = 0.25;

impl Index {
    /// Scan lines from `lo` to `hi`. Edges wholly outside that range are dropped.
    pub fn new(regions: &[Region], lo: f64, hi: f64) -> Self {
        let bins = ((hi - lo).max(0.0) / BIN) as usize + 1;
        let regions = regions
            .iter()
            .map(|r| {
                let mut b = vec![vec![]; bins];
                for c in &r.contours {
                    for i in 0..c.len() {
                        let (p, q) = (c[i], c[(i + 1) % c.len()]);
                        if p.0 != q.0 && p.0.max(q.0) >= lo && p.0.min(q.0) <= hi {
                            let k = |v: f64| ((v.clamp(lo, hi) - lo) / BIN) as usize;
                            for bin in &mut b[k(p.0.min(q.0))..=k(p.0.max(q.0))] {
                                bin.push((p, q));
                            }
                        }
                    }
                }
                (r.even_odd, r.engrave, b)
            })
            .collect();
        Self { lo, hi, regions }
    }

    /// Number of regions, engraved or not.
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// Spans to engrave along the line `first = at`, all regions combined in drawing order.
    pub fn coverage(&self, at: f64) -> Spans {
        let mut acc: Spans = vec![];
        if !(self.lo..=self.hi).contains(&at) {
            return acc;
        }
        let k = ((at - self.lo) / BIN) as usize;
        for (even_odd, engrave, bins) in &self.regions {
            let Some(edges) = bins.get(k).filter(|e| !e.is_empty()) else { continue };
            let s = inside(edges, *even_odd, at);
            if *engrave {
                acc.extend(s);
                acc = union(acc);
            } else {
                acc = subtract(&acc, &s);
            }
        }
        acc
    }

    /// Whether light artwork drawn after the first `after` regions covers a point.
    /// Dark artwork drawn later still does not bring a thin line back: it fills instead.
    pub fn cleared(&self, p: P2, after: usize) -> bool {
        if !(self.lo..=self.hi).contains(&p.0) {
            return false;
        }
        let k = ((p.0 - self.lo) / BIN) as usize;
        self.regions.iter().skip(after).filter(|r| !r.1).any(|(even_odd, _, bins)| {
            bins.get(k).is_some_and(|e| inside(e, *even_odd, p.0).iter().any(|s| s.0 < p.1 && p.1 < s.1))
        })
    }
}

fn inside(edges: &[(P2, P2)], even_odd: bool, at: f64) -> Spans {
    let mut hits: Vec<(f64, i32)> = vec![];
    for (a, b) in edges {
        if (a.0 <= at) != (b.0 <= at) {
            let f = (at - a.0) / (b.0 - a.0);
            hits.push((a.1 + f * (b.1 - a.1), if b.0 > a.0 { 1 } else { -1 }));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut wind, mut out) = (0, vec![]);
    for (i, h) in hits.iter().enumerate() {
        wind += if even_odd { 1 } else { h.1 };
        let on = if even_odd { wind % 2 != 0 } else { wind != 0 };
        if on && i + 1 < hits.len() {
            out.push((h.0, hits[i + 1].0));
        }
    }
    union(out)
}

pub fn union(mut s: Spans) -> Spans {
    s.retain(|x| x.1 > x.0);
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Spans = vec![];
    for x in s {
        match out.last_mut() {
            Some(l) if x.0 <= l.1 => l.1 = l.1.max(x.1),
            _ => out.push(x),
        }
    }
    out
}

pub fn subtract(a: &Spans, b: &Spans) -> Spans {
    let mut out = a.clone();
    for cut in b {
        out = out
            .into_iter()
            .flat_map(|s| [(s.0, s.1.min(cut.0)), (s.0.max(cut.1), s.1)])
            .filter(|s| s.1 > s.0)
            .collect();
    }
    out
}

/// Total length covered by exactly one of the two.
pub fn difference_length(a: &Spans, b: &Spans) -> f64 {
    let len = |s: &Spans| s.iter().map(|x| x.1 - x.0).sum::<f64>();
    len(&subtract(a, b)) + len(&subtract(b, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f64, b: f64, engrave: bool) -> Region {
        Region { contours: vec![vec![(a, a), (b, a), (b, b), (a, b)]], even_odd: false, engrave }
    }

    #[test]
    fn light_on_dark_leaves_a_hole() {
        let r = [square(0.0, 10.0, true), square(4.0, 6.0, false)];
        assert_eq!(Index::new(&r, 0.0, 10.0).coverage(5.0), vec![(0.0, 4.0), (6.0, 10.0)]);
        assert_eq!(Index::new(&r, 0.0, 10.0).coverage(1.0), vec![(0.0, 10.0)]);
    }

    #[test]
    fn overlapping_shapes_are_engraved_once() {
        let r = [square(0.0, 6.0, true), square(4.0, 10.0, true)];
        assert_eq!(Index::new(&r, 0.0, 10.0).coverage(5.0), vec![(0.0, 10.0)]);
    }
}
