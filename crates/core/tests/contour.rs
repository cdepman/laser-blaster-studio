use lightbeam_core::contour::{lap, shapes, LONGEST};
use lightbeam_core::flat::*;

type Shapes = Vec<Vec<(f64, f64)>>;

/// Art on a black card, in mm right and down from its top left.
fn plan_of(body: &str) -> Job {
    let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="53.98mm" height="85.6mm" viewBox="0 0 53.98 85.6"><rect width="53.98" height="85.6"/>{body}</svg>"##);
    let p = Page::new(&svg, None, &Fonts::system()).unwrap();
    let r = Recipe { speed: 2000.0, power: 30.0, khz: 60.0, ns: 100, pitch: 0.05, passes: 1, turn: 0.0, clean_every: 0 };
    let parts = Parts::new(&p, CARD, Mark::Light, Style::Mixed).unwrap();
    plan_parts(&p, &parts, CARD, Recipe { pitch: 0.03, passes: 2, turn: 90.0, ..r }, r, Mark::Light, 0.065).unwrap()
}

/// Shapes that are closed and on the card, with corners from its top left.
fn traced(j: &Job) -> Shapes {
    let all = shapes(&j.layers, (j.width, j.height));
    let l = lap(&all);
    assert!(all.len() == 1 || l.seconds <= LONGEST, "{l:?}");
    for s in &all {
        assert!(s.len() > 2 && s[0] == s[s.len() - 1]);
        assert!(s.iter().all(|p| p.0.abs() <= j.width / 2.0 && p.1.abs() <= j.height / 2.0));
    }
    all.into_iter().map(|s| s.into_iter().map(|p| (p.0 + j.width / 2.0, j.height / 2.0 - p.1)).collect()).collect()
}

/// Left, top, right and bottom.
fn bounds(s: &[(f64, f64)]) -> [f64; 4] {
    s.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}

fn is_at(s: &[(f64, f64)], want: [f64; 4]) -> bool {
    bounds(s).iter().zip(want).all(|(a, b)| (a - b).abs() < 0.12)
}

/// The most that any point along the shapes is from a line of the plan, mm.
fn stray(j: &Job, all: &Shapes) -> f64 {
    let runs: Vec<_> = j.layers.iter().flat_map(|l| &l.runs).map(|r| {
        let at = |p: (f64, f64)| (p.0 + j.width / 2.0, j.height / 2.0 - p.1);
        (at(r.0), at(r.1))
    }).collect();
    let mut worst = 0.0f64;
    for w in all.iter().flat_map(|s| s.windows(2)) {
        for k in 0..8 {
            let t = k as f64 / 8.0;
            let q = (w[0].0 + t * (w[1].0 - w[0].0), w[0].1 + t * (w[1].1 - w[0].1));
            worst = worst.max(runs.iter().map(|(a, b)| {
                let (x, y) = (b.0 - a.0, b.1 - a.1);
                let u = (((q.0 - a.0) * x + (q.1 - a.1) * y) / (x * x + y * y).max(1e-12)).clamp(0.0, 1.0);
                (q.0 - a.0 - u * x).hypot(q.1 - a.1 - u * y)
            }).fold(f64::MAX, f64::min));
        }
    }
    worst
}

const FRAME: &str = r##"<rect x="3" y="3" width="47.98" height="79.6" rx="2" fill="none" stroke="#fff" stroke-width="0.5"/>"##;

#[test]
fn a_frame_is_traced_once_and_so_is_each_thing_in_it() {
    // A ring with a dot in it, a striped grey patch, a speck and a triangle, all off the middle.
    let j = plan_of(&format!(
        r##"{FRAME}<circle cx="18" cy="24" r="9" fill="none" stroke="#fff" stroke-width="1"/><circle cx="18" cy="24" r="4" fill="#fff"/>
        <rect x="32" y="20" width="12" height="8" fill="#777"/><circle cx="30" cy="50" r="0.2" fill="#fff"/><path d="M10 60h20l-10 12z" fill="#fff"/>"##
    ));
    let all = traced(&j);
    assert_eq!(all.len(), 4, "{:?}", all.iter().map(|s| bounds(s)).collect::<Vec<_>>());
    for want in [[2.75, 2.75, 51.23, 82.85], [8.5, 14.5, 27.5, 33.5], [32.0, 20.0, 44.0, 28.0], [10.0, 60.0, 30.0, 72.0]] {
        assert!(all.iter().any(|s| is_at(s, want)), "nothing at {want:?}");
    }
    assert!(is_at(&all[0], [2.75, 2.75, 51.23, 82.85]), "the largest comes first");
    // The corners of a striped patch are a little barer than the rest.
    assert!(stray(&j, &all) < 0.25, "{}", stray(&j, &all));
    let points: Vec<_> = all.iter().map(|s| s.len()).collect();
    assert!(points.iter().sum::<usize>() < 200, "{points:?}");
}

#[test]
fn a_background_shows_what_is_cut_out_of_it() {
    let j = plan_of(r##"<rect width="53.98" height="85.6" fill="#fff"/><circle cx="20" cy="30" r="10"/><circle cx="20" cy="30" r="5" fill="#fff"/>"##);
    let all = traced(&j);
    assert_eq!(all.len(), 2);
    assert!(is_at(&all[1], [10.0, 20.0, 30.0, 40.0]) && stray(&j, &all) < 0.2);
}

#[test]
fn a_photo_gets_one_outline() {
    let fade = r##"<radialGradient id="g"><stop stop-color="#fff"/><stop offset="1" stop-color="#555"/></radialGradient><ellipse cx="30" cy="40" rx="14" ry="20" fill="url(#g)"/>"##;
    let j = plan_of(&format!("{FRAME}{fade}"));
    assert!(j.layers.iter().any(|l| l.photo));
    let all = traced(&j);
    assert_eq!(all.len(), 2);
    let b = bounds(&all[1]);
    assert!([16.0, 20.0, 44.0, 60.0].iter().zip(b).all(|(a, b)| (a - b).abs() < 0.8), "{b:?}");
}

#[test]
fn too_much_becomes_boxes_around_lines_and_then_loses_the_smallest() {
    // Eight lines of 20 small letters.
    let letters: String = (0..160).map(|i| format!(r##"<path d="M{} {}h.4v1h.8v-1h.4v1.6h-1.6z" fill="#fff"/>"##, 6 + i % 20 * 2, 10 + i / 20 * 5)).collect();
    let j = plan_of(&format!("{FRAME}{letters}"));
    let all = traced(&j);
    assert_eq!(all.len(), 9);
    assert!(all.iter().any(|s| is_at(s, [6.0, 10.0, 45.6, 11.6])));
    // Forty rings that are no text.
    let rings: String = (0..40).map(|i| format!(r##"<circle cx="{}" cy="{}" r="{}" fill="#fff"/>"##, 9 + i % 5 * 9, 8 + i / 5 * 10, 2.2 + i as f64 * 0.05)).collect();
    let all = traced(&plan_of(&format!("{FRAME}{rings}")));
    assert!((5..41).contains(&all.len()) && is_at(&all[0], [2.75, 2.75, 51.23, 82.85]));
    let least = all.iter().map(|s| bounds(s)).map(|b| b[2] - b[0]).fold(f64::MAX, f64::min);
    assert!(least > 5.0, "a small one was kept before a large one: {least}");
}

#[test]
fn nothing_gives_nothing_and_one_line_is_enough() {
    assert!(shapes(&[], CARD).is_empty());
    let one = Layer { recipe: MATERIALS[0].recipe, runs: vec![((-3.0, 2.0), (4.0, 2.0))], photo: false };
    let all = shapes(&[one.clone()], CARD);
    assert_eq!(all.len(), 1);
    let b = bounds(&all[0]);
    assert!((b[0] + 3.0).abs() < 0.1 && (b[2] - 4.0).abs() < 0.1 && b[3] - b[1] < 0.2 && all[0][0] == all[0][all[0].len() - 1]);
    // Even a speck, when there is nothing else.
    assert_eq!(shapes(&[Layer { runs: vec![((1.0, 1.0), (1.1, 1.0))], ..one }], CARD).len(), 1);
}

#[test]
fn lines_off_the_card_do_no_harm() {
    let r = Recipe { speed: 2000.0, power: 30.0, khz: 60.0, ns: 100, pitch: 0.05, passes: 1, turn: 0.0, clean_every: 0 };
    // Bands that reach past every side, so the first rows of the mask hold marks and bare space in turn.
    let runs = (-1200..1200).flat_map(|i| {
        let y = i as f64 * 0.05;
        [((-60.0, y), (-5.0, y)), ((5.0, y), (60.0, y))]
    });
    let l = Layer { recipe: r, runs: runs.collect(), photo: false };
    let all = shapes(&[l], CARD);
    assert!(all.iter().flatten().all(|p| p.0.is_finite() && p.1.is_finite()));
}
