//! Drawings of the simulated result: four turns of the case and the unrolled surface.

use crate::plan::Plan;
use crate::sim::{Reality, Sim};
use crate::wrap::Wrap;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

/// Draws where the beam actually lands in the first pass, not where it was asked to go.
pub fn svg(plan: &Plan, real: &Reality) -> String {
    let sim = Sim::new(plan, real.clone());
    let mut landed: Vec<Vec<(f64, f64)>> = vec![];
    for zone in 0..plan.zones.len() {
        for strip in plan.pass(zone, 0) {
            for m in &strip.marks {
                // A miss breaks the line rather than being drawn across.
                let hits: Vec<_> = m.path.iter().map(|a| sim.land(zone, *a, strip.steps).map(|h| (h.z, h.theta))).collect();
                landed.extend(hits.split(|h| h.is_none()).map(|run| run.iter().flatten().copied().collect::<Vec<_>>()));
            }
        }
    }

    let p = &plan.profile.grown(real.diameter_error);
    let (len, r) = (p.length(), p.max_radius());
    let (row, flat) = (2.0 * r + 6.0, TAU * r);
    let (w, h) = (len + 20.0, 4.0 * row + flat + 14.0);
    let mut o = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w:.1}mm' height='{h:.1}mm' viewBox='0 0 {w:.2} {h:.2}' \
         font-family='Helvetica, Arial, sans-serif' font-size='2.6'><rect width='100%' height='100%' fill='#17191c'/>\
         <defs><linearGradient id='b' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='#6b5320'/>\
         <stop offset='.35' stop-color='#ddbb63'/><stop offset='.5' stop-color='#ecd28a'/><stop offset='1' stop-color='#57431a'/></linearGradient></defs>"
    );
    let outline = |f: f64, y: f64| {
        let top = p.points().iter().map(|q| (q.0, y - q.1 * f));
        let low = p.points().iter().rev().map(|q| (q.0, y + q.1 * f));
        top.chain(low).map(|q| format!("{:.2},{:.2}", q.0, q.1)).collect::<Vec<_>>().join(" ")
    };
    let stroke = plan.recipe.spacing.max(0.04) * 1.15;
    for k in 0..4 {
        let (turn, y) = (k as f64 * FRAC_PI_2, 4.0 + r + k as f64 * row);
        let _ = write!(o, "<g transform='translate(14 0)'><polygon points='{}' fill='url(#b)'/><text x='-12' y='{y:.1}' fill='#cfd4d9'>{}°</text><path fill='none' stroke='#241803' stroke-width='{stroke:.3}' d='", outline(1.0, y), k * 90);
        for m in &landed {
            let mut pen = false;
            for (z, t) in m {
                if (t - turn).cos() > 0.0 {
                    let _ = write!(o, "{}{z:.2} {:.2}", if pen { 'L' } else { 'M' }, y + p.radius(*z) * (t - turn).sin());
                    pen = true;
                } else {
                    pen = false;
                }
            }
        }
        o.push_str("'/></g>");
    }
    let y = 4.0 * row + 8.0 + flat / 2.0;
    let _ = write!(o, "<g transform='translate(14 0)'><polygon points='{}' fill='#30353b'/><path fill='none' stroke='#ecd28a' stroke-width='{stroke:.3}' d='", outline(TAU / 2.0, y));
    for m in &landed {
        let Some(first) = m.first() else { continue };
        let base = (first.1 / TAU).floor() * TAU + TAU / 2.0;
        for (i, (z, t)) in m.iter().enumerate() {
            let _ = write!(o, "{}{z:.2} {:.2}", if i == 0 { 'M' } else { 'L' }, y + p.radius(*z) * (t - base));
        }
    }
    o.push_str("'/>");
    for z in &plan.zones[1..] {
        let e = p.radius(z.z0) * TAU / 2.0;
        let _ = write!(o, "<path d='M{0:.2} {1:.2}V{2:.2}' stroke='#7db7ff' stroke-width='.3' stroke-dasharray='1.5 1'/>", z.z0, y - e, y + e);
    }
    o.push_str("</g></svg>\n");
    o
}

/// Blank page at true size for drawing or plotting artwork, with guides in light grey.
/// Anything in the group called "guides" is ignored. Other light shapes clear whatever
/// dark artwork lies under them.
pub fn template(p: &crate::profile::Profile, wrap: &Wrap) -> String {
    let (w, h) = wrap.page();
    let mut o = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w:.3}mm' height='{h:.3}mm' viewBox='0 0 {w:.3} {h:.3}'>\n\
         <!-- Top edge meets bottom edge around the case. Left is the head end, right is the mouth.\n     \
         Dark shapes are engraved. Light shapes clear dark ones under them. The guides group is ignored. -->\n\
         <g id='guides' fill='none' stroke='#d0d0d0' stroke-width='0.2'>\n<rect width='{w:.3}' height='{h:.3}'/>\n"
    );
    let corners: Vec<_> = p.points().iter().filter(|q| q.0 > wrap.z0 && q.0 < wrap.z1).collect();
    // An imported model can have hundreds of points; only a few are worth a guide.
    for q in corners.iter().filter(|_| corners.len() <= 12) {
        let x = wrap.page_of_z(q.0) * w;
        let _ = writeln!(o, "<path d='M{x:.3} 0V{h:.3}'/>");
    }
    for k in 1..4 {
        let _ = writeln!(o, "<path d='M0 {0:.3}H{w:.3}' stroke-dasharray='1 2'/>", h * k as f64 / 4.0);
    }
    o.push_str("</g>\n<g id='artwork'>\n</g>\n</svg>\n");
    o
}
