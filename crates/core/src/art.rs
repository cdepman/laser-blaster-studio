//! Load SVG artwork as shapes to fill and thin lines to trace.

use crate::scan::{Region, P2};
use crate::Result;
use usvg::tiny_skia_path::{Path, PathSegment, Point};

#[derive(Debug, Clone)]
pub struct Art {
    pub width: f64,
    pub height: f64,
    pub regions: Vec<Region>,
    /// Strokes too thin to fill: traced once along their centre.
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub path: Vec<P2>,
    /// How many regions were drawn before this line. Later light ones cover it.
    pub after: usize,
}

/// `thin` is the stroke width, in SVG units, below which a stroke is a single trace.
/// `tol` is the allowed deviation when curves are flattened, in SVG units.
pub fn load(svg: &str, thin: f64, tol: f64) -> Result<Art> {
    let doc = usvg::roxmltree::Document::parse_with_options(
        svg,
        usvg::roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )?;
    let has = |name: &str| doc.descendants().any(|n| n.is_element() && n.tag_name().name() == name);
    if has("text") {
        return Err("the SVG has live text; convert it to outlines first".into());
    }
    if has("image") {
        return Err("the SVG has an embedded image; only vector artwork can be engraved".into());
    }
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())?;
    let mut art = Art {
        width: tree.size().width() as f64,
        height: tree.size().height() as f64,
        regions: vec![],
        lines: vec![],
    };
    walk(tree.root(), &mut art, thin, tol)?;
    if art.regions.iter().all(|r| !r.engrave) && art.lines.is_empty() {
        return Err("the SVG has nothing dark to engrave".into());
    }
    Ok(art)
}

/// Page size of an SVG without reading its shapes.
pub fn size(svg: &str) -> Result<(f64, f64)> {
    let t = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())?;
    Ok((t.size().width() as f64, t.size().height() as f64))
}

fn dark(p: &usvg::Paint) -> bool {
    match p {
        usvg::Paint::Color(c) => 0.299 * c.red as f64 + 0.587 * c.green as f64 + 0.114 * (c.blue as f64) < 128.0,
        _ => true,
    }
}

/// Less than half opaque counts as not there: it neither engraves nor clears.
fn shows(o: usvg::Opacity) -> bool {
    o.get() >= 0.5
}

/// A clip that cuts nothing off, such as the page-sized ones drawing programs add.
fn clip_is_idle(g: &usvg::Group) -> bool {
    let Some(clip) = g.clip_path() else { return true };
    let [usvg::Node::Path(p)] = clip.root().children() else { return false };
    let t = g.abs_transform().pre_concat(clip.transform()).pre_concat(p.abs_transform());
    let (Some(all), Some(path)) = (g.abs_bounding_box(), p.data().clone().transform(t)) else { return false };
    let b = path.bounds();
    // Only a plain upright rectangle fills its own bounds.
    let boxy = path.points().iter().all(|q| {
        ((q.x - b.left()).abs() < 1e-3 || (q.x - b.right()).abs() < 1e-3)
            && ((q.y - b.top()).abs() < 1e-3 || (q.y - b.bottom()).abs() < 1e-3)
    });
    // A triangle in the corners passes that too, so all four must be there.
    let corners = [(b.left(), b.top()), (b.right(), b.top()), (b.right(), b.bottom()), (b.left(), b.bottom())]
        .iter()
        .filter(|c| path.points().iter().any(|q| (q.x - c.0).abs() < 1e-3 && (q.y - c.1).abs() < 1e-3))
        .count();
    clip.clip_path().is_none()
        && boxy
        && corners == 4
        && path.points().len() <= 5
        && !path.segments().any(|s| matches!(s, PathSegment::QuadTo(..) | PathSegment::CubicTo(..)))
        && b.left() <= all.left() + 1e-3
        && b.top() <= all.top() + 1e-3
        && b.right() >= all.right() - 1e-3
        && b.bottom() >= all.bottom() - 1e-3
}

fn walk(g: &usvg::Group, art: &mut Art, thin: f64, tol: f64) -> Result<()> {
    if g.id().to_lowercase().starts_with("guides") || !shows(g.opacity()) {
        return Ok(());
    }
    if g.mask().is_some() || !clip_is_idle(g) {
        return Err("the SVG has a mask or clipping path; apply it to the shapes first (in Illustrator: Pathfinder, Crop)".into());
    }
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => walk(g, art, thin, tol)?,
            usvg::Node::Path(p) if p.is_visible() => {
                let t = p.abs_transform();
                if let Some(f) = p.fill().filter(|f| shows(f.opacity())) {
                    if let Some(path) = p.data().clone().transform(t) {
                        art.regions.push(Region {
                            contours: flatten(&path, tol),
                            even_odd: f.rule() == usvg::FillRule::EvenOdd,
                            engrave: dark(f.paint()),
                        });
                    }
                }
                if let Some(s) = p.stroke().filter(|s| shows(s.opacity())) {
                    let pen = s.to_tiny_skia();
                    let dashed = pen.dash.as_ref().and_then(|d| p.data().dash(d, 1.0));
                    let data = dashed.as_ref().unwrap_or(p.data());
                    let scale = ((t.sx * t.sy - t.kx * t.ky).abs() as f64).sqrt();
                    let wide = s.width().get() as f64 * scale >= thin;
                    if wide || !dark(s.paint()) {
                        let outline = data.stroke(&pen, scale.max(1.0) as f32 * 4.0);
                        if let Some(path) = outline.and_then(|o| o.transform(t)) {
                            art.regions.push(Region {
                                contours: flatten(&path, tol),
                                even_odd: false,
                                engrave: dark(s.paint()),
                            });
                        }
                    } else if let Some(path) = data.clone().transform(t) {
                        let after = art.regions.len();
                        art.lines.extend(flatten(&path, tol).into_iter().map(|path| Line { path, after }));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn flatten(path: &Path, tol: f64) -> Vec<Vec<P2>> {
    let q = |p: Point| (p.x as f64, p.y as f64);
    let (mut out, mut cur): (Vec<Vec<P2>>, Vec<P2>) = (vec![], vec![]);
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                out.push(std::mem::take(&mut cur));
                cur.push(q(p));
            }
            PathSegment::LineTo(p) => cur.push(q(p)),
            PathSegment::QuadTo(b, c) => {
                let (a, b, c) = (cur[cur.len() - 1], q(b), q(c));
                let bend = (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
                let n = (bend / (4.0 * tol)).sqrt().ceil().clamp(1.0, 500.0) as usize;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let w = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
                    cur.push((w[0] * a.0 + w[1] * b.0 + w[2] * c.0, w[0] * a.1 + w[1] * b.1 + w[2] * c.1));
                }
            }
            PathSegment::CubicTo(b, c, d) => {
                let (a, b, c, d) = (cur[cur.len() - 1], q(b), q(c), q(d));
                let bend = ((a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1))
                    .max((b.0 - 2.0 * c.0 + d.0).hypot(b.1 - 2.0 * c.1 + d.1));
                let n = (0.75 * bend / tol).sqrt().ceil().clamp(1.0, 500.0) as usize;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let s = 1.0 - t;
                    let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
                    cur.push((
                        w[0] * a.0 + w[1] * b.0 + w[2] * c.0 + w[3] * d.0,
                        w[0] * a.1 + w[1] * b.1 + w[2] * c.1 + w[3] * d.1,
                    ));
                }
            }
            PathSegment::Close => {
                if let Some(&first) = cur.first() {
                    cur.push(first);
                    out.push(std::mem::take(&mut cur));
                    cur.push(first);
                }
            }
        }
    }
    out.push(cur);
    out.retain(|c| c.len() > 1);
    out
}
