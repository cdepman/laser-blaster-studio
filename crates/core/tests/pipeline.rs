use lightbeam_core::{art, mesh, plan::*, preview, profile::Profile, sim::*, wrap::*};
use std::f64::consts::TAU;

const PATTERN: &str = include_str!("../../../art/test-pattern.svg");

fn full_wrap(p: &Profile, fit: Fit) -> Wrap {
    Wrap::new(p, 8.0, 97.0, fit).unwrap()
}

fn page(w: &Wrap, body: &str) -> art::Art {
    let (pw, ph) = w.page();
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{pw}' height='{ph}' viewBox='0 0 {pw} {ph}'>{body}</svg>");
    art::load(&svg, 0.075, 0.005).unwrap()
}

fn job(p: &Profile, passes: u32) -> Plan {
    let w = full_wrap(p, Fit::Proportional);
    let a = art::load(PATTERN, 0.075 * 96.0 / 25.4, 0.02).unwrap();
    // Coarse fill keeps the tests quick; spacing does not affect accuracy.
    let r = Recipe { spacing: 0.4, passes, ..Default::default() };
    Plan::new(p, &w, &w.apply(&a), Machine::default(), r).unwrap()
}

/// Triangulated copy of an outline, tipped over and moved, as a scan or CAD export might be.
fn tilted_model(p: &Profile) -> Vec<[[f64; 3]; 3]> {
    let n = 256;
    let (s, c) = (0.6f64.sin(), 0.6f64.cos());
    let put = |z: f64, r: f64, k: usize| {
        let a = k as f64 / n as f64 * TAU;
        let (x, y) = (r * a.cos(), r * a.sin());
        [x + 40.0, y * c - z * s - 7.0, y * s + z * c + 3.0]
    };
    let mut t = vec![];
    for w in p.points().windows(2) {
        for k in 0..n {
            let (a, b) = (put(w[0].0, w[0].1, k), put(w[0].0, w[0].1, k + 1));
            let (d, e) = (put(w[1].0, w[1].1, k), put(w[1].0, w[1].1, k + 1));
            t.push([a, b, e]);
            t.push([a, e, d]);
        }
    }
    for (z, r) in [p.points()[0], p.points()[p.points().len() - 1]] {
        for k in 0..n {
            t.push([put(z, 0.0, 0), put(z, r, k), put(z, r, k + 1)]);
        }
    }
    t
}

#[test]
fn casing_matches_the_drawing() {
    let p = Profile::bmg50();
    assert_eq!(p.radius(76.34) * 2.0, 18.14);
    assert_eq!(p.radius(90.0) * 2.0, 14.22);
    assert!((p.radius(79.82) - 8.09).abs() < 0.001);
}

#[test]
fn nonsense_measurements_are_refused() {
    assert!(Profile::bmg50_measured(20.35, 18.1, 14.15, 99.1).is_ok());
    assert!(Profile::bmg50_measured(20.35, 18.1, 41.5, 99.1).is_err());
    assert!(Profile::bmg50_measured(f64::NAN, 18.1, 14.15, 99.1).is_err());
}

#[test]
fn a_tilted_3d_model_gives_back_the_same_outline() {
    let p = Profile::bmg50();
    let got = mesh::to_profile("scan", &tilted_model(&p), 1.0).unwrap();
    assert!((got.profile.length() - p.length()).abs() < 0.02, "length {}", got.profile.length());
    assert!(got.out_of_round < 0.02, "out of round {}", got.out_of_round);
    for i in 0..990 {
        let z = i as f64 / 10.0 + 0.05;
        // Skip the vertical groove walls, where a tiny shift in z is a large change in radius.
        if (z - 2.26).abs() < 0.1 || (5.5..6.4).contains(&z) {
            continue;
        }
        let e = (got.profile.radius(z) - p.radius(z)).abs();
        assert!(e < 0.02, "radius off by {e} at {z}");
    }
}

#[test]
fn binary_stl_and_obj_agree() {
    let tris = tilted_model(&Profile::bmg50());
    let mut stl = vec![0u8; 80];
    stl.extend((tris.len() as u32).to_le_bytes());
    let mut obj = String::new();
    for (i, t) in tris.iter().enumerate() {
        stl.extend([0u8; 12]);
        for v in t {
            v.iter().for_each(|c| stl.extend((*c as f32).to_le_bytes()));
            obj += &format!("v {} {} {}\n", v[0], v[1], v[2]);
        }
        stl.extend([0u8; 2]);
        obj += &format!("f {}/1 {}/1 {}/1\n", i * 3 + 1, i * 3 + 2, i * 3 + 3);
    }
    let (a, b) = (mesh::parse_stl(&stl).unwrap(), mesh::parse_obj(&obj).unwrap());
    assert_eq!(a.len(), b.len());
    assert!((a[100][1][2] - b[100][1][2]).abs() < 1e-4);
}

#[test]
fn proportional_fit_keeps_circles_round_on_the_neck() {
    let p = Profile::bmg50();
    let w = full_wrap(&p, Fit::Proportional);
    let (pw, ph) = w.page();
    let x = w.page_of_z(90.0) * pw;
    let a = page(&w, &format!("<circle cx='{x}' cy='{}' r='2'/>", ph / 2.0));
    let c = &w.apply(&a).regions[0].contours[0];
    let ext = |f: fn(&(f64, f64)) -> f64| c.iter().map(f).fold(f64::MIN, f64::max) - c.iter().map(f).fold(f64::MAX, f64::min);
    let (long, around) = (ext(|q| q.0), ext(|q| q.1) * p.radius(90.0));
    assert!((long / around - 1.0).abs() < 0.01, "{long} x {around}");
}

#[test]
fn seam_check_tells_good_from_bad() {
    let p = Profile::bmg50();
    let w = full_wrap(&p, Fit::TrueLength);
    let h = w.page().1;
    let good = page(&w, &format!("<rect x='10' y='-1' width='5' height='3'/><rect x='10' y='{}' width='5' height='3'/>", h - 1.0));
    assert!(w.apply(&good).seam().is_clean());
    let bad = page(&w, "<rect x='10' y='-1' width='5' height='3'/>");
    let s = w.apply(&bad).seam();
    assert!((s.filled_mismatch - 5.0).abs() < 0.02 && !s.is_clean());
    let step = page(&w, &format!("<polyline points='20,0 20.3,{h}' fill='none' stroke='#000' stroke-width='.02'/>"));
    assert!((w.apply(&step).seam().line_jump - 0.3).abs() < 0.01);
}

#[test]
fn whole_case_needs_two_lens_heights_split_at_the_shoulder() {
    let j = job(&Profile::bmg50(), 1);
    assert_eq!(j.zones.len(), 2);
    assert_eq!(j.zones[0].z1, 76.34);
    assert!((j.zones[0].focus - j.zones[1].focus - 1.54).abs() < 0.03);
}

#[test]
fn beam_lands_where_planned_and_strips_meet() {
    let j = job(&Profile::bmg50(), 3);
    let r = Sim::new(&j, Reality::default()).run();
    assert_eq!(r.misses, 0);
    assert!(r.points > 10_000);
    assert!(r.max_error < 1e-3, "landing error {}", r.max_error);
    assert!(r.max_join < 1e-3, "join {}", r.max_join);
    assert!(r.max_defocus <= j.recipe.focus_range + 1e-6);
}

#[test]
fn simulator_notices_a_wrong_setup() {
    let j = job(&Profile::bmg50(), 1);
    let off = Sim::new(&j, Reality { off_centre: 0.1, ..Default::default() }).run();
    assert!((0.05..0.15).contains(&off.max_error));
    // 1% of a turn at the base is 0.64 mm, and all of it shows up at the seam.
    let steps = Sim::new(&j, Reality { steps_per_turn: Some(12_928.0), ..Default::default() }).run();
    assert!((0.55..0.70).contains(&steps.max_join), "{}", steps.max_join);
}

#[test]
fn strips_cover_the_fill_once_and_only_once() {
    let p = Profile::bmg50();
    let w = Wrap::new(&p, 10.0, 70.0, Fit::TrueLength).unwrap();
    let (pw, ph) = w.page();
    let a = page(&w, &format!("<rect y='-1' width='{pw}' height='{}'/>", ph + 2.0));
    let r = Recipe { spacing: 1.0, ..Default::default() };
    let j = Plan::new(&p, &w, &w.apply(&a), Machine::default(), r).unwrap();
    for pass in 0..5 {
        let mut turn = std::collections::BTreeMap::<i64, f64>::new();
        for m in j.pass(0, pass).iter().flat_map(|s| &s.marks) {
            let (a, b) = (m.target[0], m.target[m.target.len() - 1]);
            *turn.entry((a.0 * 1000.0).round() as i64).or_default() += (b.1 - a.1).abs();
        }
        assert!(turn.len() >= 59);
        for (z, t) in turn {
            assert!((t - TAU).abs() < 1e-6, "pass {pass}, z {z}: {t} rad");
        }
    }
}

#[test]
fn rotary_only_ever_turns_forward() {
    let j = job(&Profile::bmg50(), 4);
    for zone in 0..j.zones.len() {
        let steps: Vec<i64> = (0..4).flat_map(|p| j.pass(zone, p)).map(|s| s.steps).collect();
        assert!(steps.windows(2).all(|w| w[1] > w[0]));
    }
}

#[test]
fn template_guides_are_not_engraved() {
    let p = Profile::bmg50();
    let t = preview::template(&p, &full_wrap(&p, Fit::Proportional));
    assert!(art::load(&t, 0.3, 0.02).unwrap_err().to_string().contains("nothing dark"));
}

#[test]
fn live_text_is_refused_with_a_reason() {
    let e = art::load("<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'><text>a</text></svg>", 0.1, 0.01);
    assert!(e.unwrap_err().to_string().contains("outlines"));
}

fn plan_for(body: &str, passes: u32) -> Plan {
    let p = Profile::bmg50();
    let w = Wrap::new(&p, 10.0, 70.0, Fit::TrueLength).unwrap();
    let a = page(&w, body);
    let r = Recipe { spacing: 0.2, passes, ..Default::default() };
    Plan::new(&p, &w, &w.apply(&a), Machine::default(), r).unwrap()
}

/// Length engraved along and around the case in the first pass, with the angles reached.
fn traced(j: &Plan) -> (f64, f64, f64, f64) {
    let (mut along, mut around, mut lo, mut hi) = (0.0, 0.0, f64::MAX, f64::MIN);
    for m in (0..j.zones.len()).flat_map(|z| j.pass(z, 0)).flat_map(|s| s.marks) {
        for w in m.target.windows(2) {
            along += (w[1].0 - w[0].0).abs();
            around += (w[1].1 - w[0].1).abs();
        }
        lo = m.target.iter().map(|p| p.1).fold(lo, f64::min);
        hi = m.target.iter().map(|p| p.1).fold(hi, f64::max);
    }
    (along, around, lo, hi)
}

const THIN: &str = "fill='none' stroke='#000' stroke-width='.02'";

#[test]
fn thin_lines_past_the_seam_are_engraved_once() {
    // Drawn two pages tall, as a repeating motif would be, plus one absurdly far away.
    let j = plan_for(&format!("<path d='M20 -64V128M30 -1e7V1e7M40 -9V-3M10 90H50' {THIN}/>"), 1);
    let (along, around, lo, hi) = traced(&j);
    assert!((around - 2.0 * TAU).abs() < 1e-3, "{around}");
    assert!(along < 1e-6 && lo > -1e-9 && hi < TAU + 1e-9);
}

#[test]
fn lines_past_the_ends_of_the_page_are_cut_off() {
    let j = plan_for(&format!("<path d='M-500 10H500M-5 -5V60' {THIN}/>"), 1);
    let (along, around, ..) = traced(&j);
    let z = j.zones[0].z1 - j.zones[0].z0;
    assert!((along - z).abs() < 0.01, "{along} of {z}");
    assert!(around < 1e-6, "a line left of the page must not land on its edge");
}

#[test]
fn shapes_crossing_the_page_end_keep_their_slope() {
    let p = Profile::bmg50();
    let w = Wrap::new(&p, 10.0, 70.0, Fit::TrueLength).unwrap();
    let a = page(&w, "<path d='M-10 0L10 20V40H-10Z'/>");
    let ix = lightbeam_core::scan::Index::new(&w.apply(&a).regions, 0.0, w.surface_length());
    let h = w.page().1;
    for s in [0.01, 0.07, 1.0, 9.0] {
        let got = ix.coverage(s)[0].0 / TAU * h;
        assert!((got - (s + 10.0)).abs() < 1e-3, "{got} at {s}");
    }
}

#[test]
fn guides_on_top_do_not_cut_the_artwork() {
    let bar = "<rect x='10' y='10' width='20' height='5'/>";
    let line = "stroke='#d0d0d0' stroke-width='.2' d='M0 12H60'";
    let clean = traced(&plan_for(bar, 1)).1;
    let guided = traced(&plan_for(&format!("{bar}<g id='guides'><path {line}/></g>"), 1)).1;
    let cleared = traced(&plan_for(&format!("{bar}<path {line}/>"), 1)).1;
    assert_eq!(clean, guided);
    assert!(cleared < clean * 0.97);
}

#[test]
fn invisible_artwork_is_left_out() {
    let load = |b: &str| art::load(&format!("<svg xmlns='http://www.w3.org/2000/svg' width='50' height='50'>{b}</svg>"), 0.1, 0.01);
    for hidden in ["opacity='0'", "fill-opacity='0.1'"] {
        assert!(load(&format!("<rect width='9' height='9' {hidden}/>")).is_err(), "{hidden}");
        assert!(load(&format!("<g {hidden}><rect width='9' height='9'/></g>")).is_err(), "{hidden} on a group");
    }
    let clip = |w: u32, t: &str| load(&format!(
        "<clipPath id='c'><rect width='{w}' height='{w}'/></clipPath><g {t}><g clip-path='url(#c)'><rect x='2' y='2' width='9' height='9'/></g></g>"
    ));
    assert!(clip(5, "").unwrap_err().to_string().contains("clipping"));
    assert_eq!(clip(50, "").unwrap().regions.len(), 1);
    assert_eq!(clip(12, "transform='translate(20 20)'").unwrap().regions.len(), 1);
    assert!(clip(10, "transform='scale(2)'").is_err());
}

#[test]
fn a_light_shape_covers_thin_lines_drawn_before_it() {
    let line = format!("<path d='M10 20H50' {THIN}/>");
    let patch = "<rect x='20' y='15' width='10' height='10' fill='#fff'/>";
    let over = traced(&plan_for(&format!("{line}{patch}"), 1)).0;
    let under = traced(&plan_for(&format!("{patch}{line}"), 1)).0;
    assert!((under - 40.0).abs() < 0.01 && (over - 30.0).abs() < 0.12, "{under} {over}");
}

#[test]
fn dashes_stay_dashes() {
    let thin = traced(&plan_for(&format!("<path d='M10 20H50' stroke-dasharray='2 2' {THIN}/>"), 1)).0;
    assert!((thin - 20.0).abs() < 0.01, "{thin}");
    let wide = |dash: &str| traced(&plan_for(&format!("<path d='M10 20H50' stroke='#000' stroke-width='2' {dash}/>"), 1)).1;
    let f = wide("stroke-dasharray='2 2'") / wide("");
    assert!((f - 0.5).abs() < 0.05, "{f}");
}

#[test]
fn text_is_found_by_element_not_by_spelling() {
    let doc = |b: &str| format!("<svg xmlns='http://www.w3.org/2000/svg' xmlns:s='http://www.w3.org/2000/svg' width='9' height='9'>{b}</svg>");
    assert!(art::load(&doc("<!-- <text --><rect width='5' height='5'/>"), 0.1, 0.01).is_ok());
    assert!(art::load(&doc("<rect width='5' height='5'/><s:text>a</s:text>"), 0.1, 0.01).is_err());
}

#[test]
fn slope_is_exact_at_corners_and_ends() {
    let p = Profile::new("cone", vec![(0.0, 5.0), (10.0, 6.0), (20.0, 4.0)]).unwrap();
    for (z, want) in [(0.0, 0.1), (5.0, 0.1), (10.0, -0.2), (20.0, -0.2)] {
        assert!((p.slope(z) - want).abs() < 1e-12, "at {z}");
    }
    assert!(Profile::new("step", vec![(0.0, 5.0), (5.0, 5.0), (5.0, 3.0), (9.0, 3.0)]).is_err());
    assert!(Profile::new("late", vec![(1.0, 5.0), (5.0, 5.0)]).is_err());
}

#[test]
fn bad_models_and_setups_are_refused() {
    let t = tilted_model(&Profile::bmg50());
    for scale in [-1.0, 0.0, f64::NAN, 1000.0] {
        assert!(mesh::to_profile("x", &t, scale).is_err(), "scale {scale}");
    }
    assert!(mesh::parse_stl(b"solid\nvertex 0 0 0\nvertex 1 0 0\n").is_err());
    let obj = mesh::parse_obj("  v\t0 0 0\nv 1 0 0\n\tv 0 1 0\n  f\t1 2 3\n").unwrap();
    assert_eq!(obj.len(), 1);
    let p = Profile::bmg50();
    let w = full_wrap(&p, Fit::Proportional);
    let a = page(&w, "<rect width='5' height='5'/>");
    let low = Machine { beam_pivot: 1.0, ..Default::default() };
    assert!(Plan::new(&p, &w, &w.apply(&a), low, Recipe::default()).is_err());
}

#[test]
fn only_a_whole_rectangle_is_a_clip_that_cuts_nothing() {
    let load = |d: &str| {
        let body = format!("<clipPath id='c'><path d='{d}'/></clipPath><g clip-path='url(#c)'><rect x='2' y='2' width='9' height='9'/></g>");
        art::load(&format!("<svg xmlns='http://www.w3.org/2000/svg' width='50' height='50'>{body}</svg>"), 0.1, 0.01)
    };
    assert!(load("M0 0H50V50H0Z").is_ok());
    assert!(load("M0 0H50V50Z").is_err());
    assert!(load("M0 0C50 0 0 50 50 50L0 50Z").is_err());
}

#[test]
fn wide_dashes_are_dashed_once() {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='50' height='50'><path d='M0 10H39' fill='none' stroke='#000' stroke-width='2' stroke-dasharray='5 3'/></svg>";
    let a = art::load(svg, 0.1, 0.01).unwrap();
    let dashes: Vec<_> = a.regions.iter().flat_map(|r| &r.contours).map(|c| {
        let x = c.iter().map(|p| p.0);
        x.clone().fold(f64::MIN, f64::max) - x.fold(f64::MAX, f64::min)
    }).collect();
    assert_eq!(dashes.len(), 5, "{dashes:?}");
    assert!(dashes.iter().all(|w| (w - 5.0).abs() < 0.01), "{dashes:?}");
    // Uneven patterns and offsets would show a second dashing.
    let widths = |dash: &str| {
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='50' height='50'><path d='M0 10H30' fill='none' stroke='#000' stroke-width='2' {dash}/></svg>");
        let a = art::load(&svg, 0.1, 0.01).unwrap();
        let mut spans: Vec<_> = a.regions.iter().flat_map(|r| &r.contours).map(|c| {
            let x = c.iter().map(|p| p.0);
            (x.clone().fold(f64::MAX, f64::min), x.fold(f64::MIN, f64::max))
        }).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        spans.iter().map(|s| (s.1 - s.0).round() as i32).collect::<Vec<_>>()
    };
    assert_eq!(widths("stroke-dasharray='5 3' stroke-dashoffset='2'"), [3, 5, 5, 5]);
    assert_eq!(widths("stroke-dasharray='8 2 3 2'"), [8, 3, 8, 3]);
}
