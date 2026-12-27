use lightbeam_core::casing::{self, *};
use lightbeam_core::plan::{Machine, Plan, Recipe};
use lightbeam_core::profile::Profile;
use lightbeam_core::sim::{Reality, Sim};
use lightbeam_core::{art, scan};
use std::f64::consts::TAU;

const SAMPLE: &str = include_str!("../../../app/Resources/Casing sample.svg");
const PATTERN: &str = include_str!("../../../art/test-pattern.svg");

fn svg(w: f64, h: f64, body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}mm' height='{h}mm' viewBox='0 0 {w} {h}'>{body}</svg>")
}

fn page(whole: bool) -> (f64, f64) {
    casing::wrap(&Profile::bmg50(), whole).unwrap().page()
}

/// Whether a picture is dark at a place, from 0 to 1 each way.
fn on(v: &[u8], (w, h): (usize, usize), x: f64, y: f64) -> bool {
    v[(y * h as f64) as usize % h * w + ((x * w as f64) as usize).min(w - 1)] > 127
}

#[test]
fn pictures_agree_with_the_wrap_on_body_shoulder_and_neck() {
    for (art, l) in [
        (SAMPLE.to_string(), Layout { repeats: 4, fill: true, ..Default::default() }),
        (SAMPLE.to_string(), Layout { repeats: 4, fill: true, away: true, around: 0.37, ..Default::default() }),
        (PATTERN.to_string(), Layout { along: 3.0, around: 0.2, ..Default::default() }),
        // Full coverage, and small art far from the middle.
        (svg(20.0, 20.0, "<rect width='20' height='20'/>"), Layout { repeats: 4, fill: true, ..Default::default() }),
        (svg(20.0, 20.0, "<circle cx='10' cy='10' r='8'/>"), Layout { size: 0.3, along: 40.0, around: -0.4, ..Default::default() }),
    ] {
        let c = Casing::new(&art, &l).unwrap();
        let (size, length) = ((3000, 1900), c.wrap.surface_length());
        let (flat, skin) = (c.flat(size.0, size.1, true), c.skin(size.0, size.1));
        let (mut tried, mut dark) = ([0; 3], 0);
        for z in (0..1777).map(|i| 8.03 + i as f64 * 0.05) {
            for t in (0..40).map(|i| (i as f64 + 0.31) / 40.0 * TAU) {
                // Only well inside or outside a mark. A pixel on an edge could be either.
                let want = c.marked(z, t);
                let d = 0.07 / c.profile.radius(z);
                if [(-0.07, 0.0), (0.07, 0.0), (0.0, -d), (0.0, d)].iter().any(|o| c.marked(z + o.0, (t + o.1).rem_euclid(TAU)) != want) {
                    continue;
                }
                // Thin lines are drawn too, but `marked` only knows shapes.
                if !want && !c.wrapped.lines.is_empty() {
                    continue;
                }
                let s = c.wrap.s_of_z(z);
                assert_eq!(on(&flat, size, c.wrap.page_of_z(z), t / TAU), want, "flat at {z} {t}");
                assert_eq!(on(&skin, size, s / length, t / TAU), want, "skin at {z} {t}");
                tried[if z < 76.34 { 0 } else if z < 83.3 { 1 } else { 2 }] += 1;
                dark += want as usize;
            }
        }
        assert!(tried.iter().all(|n| *n > 500) && dark > 20, "{tried:?} {dark}");
    }
}

#[test]
fn the_plan_engraves_what_is_shown() {
    for away in [false, true] {
        let c = Casing::new(SAMPLE, &Layout { repeats: 4, fill: true, away, ..Default::default() }).unwrap();
        let r = Recipe { spacing: 0.5, ..Default::default() };
        let job = Plan::new(&c.profile, &c.wrap, &c.wrapped, Machine::default(), r).unwrap();
        let mut n = 0;
        for m in (0..job.zones.len()).flat_map(|z| job.pass(z, 0)).flat_map(|s| s.marks) {
            for w in m.target.windows(2) {
                let (z, t) = ((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0);
                assert!(c.marked(z, t.rem_euclid(TAU)), "{z} {t}");
                n += 1;
            }
        }
        let rep = Sim::new(&job, Reality::default()).run();
        assert!(n > 10_000 && rep.misses == 0 && rep.max_error < 1e-3 && rep.max_join < 1e-3, "{n} {rep:?}");
    }
}

#[test]
fn repeats_close_the_seam() {
    for (n, around) in [(1, 0.0), (7, 0.0), (4, 0.123), (9, 0.9)] {
        let c = Casing::new(SAMPLE, &Layout { repeats: n, fill: true, around, whole: n == 4, ..Default::default() }).unwrap();
        assert!(c.seam.is_clean(), "{n}: {:?}", c.seam);
        // Every repeat is the first one again, a whole part of a turn on, also across the seam.
        let index = scan::Index::new(&c.wrapped.regions, 0.0, c.wrap.surface_length());
        for s in (0..200).map(|i| (i as f64 + 0.5) / 200.0 * c.wrap.surface_length()) {
            let r = c.profile.radius(c.wrap.z_of_s(s));
            let all: Vec<_> = index.coverage(s).into_iter().map(|p| (p.0.max(0.0), p.1.min(TAU))).filter(|p| p.1 > p.0).collect();
            let turned: Vec<_> = all.iter().flat_map(|p| { let d = TAU / n as f64; [(p.0 + d, (p.1 + d).min(TAU)), ((p.0 + d - TAU).max(0.0), p.1 + d - TAU)] }).filter(|p| p.1 > p.0).collect();
            let off = scan::difference_length(&all, &scan::union(turned)) * r;
            assert!(off < 0.01, "{n}: {off} mm at {s}");
            // No hairlines where repeats touch.
            let joins = |t: f64| { let k = t * n as f64 / TAU - around * n as f64; (k - k.round()).abs() * TAU / n as f64 * r < 0.02 };
            assert!(all.windows(2).all(|w| (w[1].0 - w[0].1) * r > 0.01 || !joins(w[0].1)), "{n} at {s}");
        }
    }
    // Art that is cut off at its own edge doesn't meet itself, and says so, also when it is turned.
    let c = Casing::new(&svg(30.0, 20.0, "<path d='M5 0H15L20 20H12Z'/>"), &Layout { repeats: 3, ..Default::default() }).unwrap();
    assert!(!c.seam.is_clean() && c.seam.filled_mismatch > 5.0, "{:?}", c.seam);
    let c = Casing::new(&svg(30.0, 20.0, "<path d='M5 0H15L20 20H12Z'/>"), &Layout { repeats: 3, around: 0.1, ..Default::default() }).unwrap();
    assert!(!c.seam.is_clean());
}

#[test]
fn a_small_tile_covers_the_whole_area() {
    let l = casing::start(SAMPLE).unwrap();
    assert_eq!((l.repeats, l.fill, l.dark, l.whole, l.size), (4, true, true, true, 1.0));
    // Wherever it is moved to, every place shows the same tile, right up to both ends.
    for (along, around) in [(0.0, 0.0), (3.7, 0.0), (-90.0, 0.4)] {
        let c = Casing::new(SAMPLE, &Layout { along, around, ..l }).unwrap();
        assert!(c.seam.is_clean() && !c.cut);
        let (page, t) = (c.wrap.page(), c.tile);
        let on = |x: f64, y: f64| { let p = c.at(x / page.0, (y / page.1).rem_euclid(1.0)); c.marked(p.0, p.1) };
        let (mut same, mut all) = (0, 0);
        for i in 0..6000 {
            let (x, y) = ((i as f64 * 0.618034).fract() * (page.0 - t.0 - 0.2) + 0.1, (i as f64 * 0.754878).fract() * page.1);
            all += 1;
            same += (on(x, y) == on(x + t.0, y) && on(x, y) == on(x, y + t.1)) as usize;
        }
        // Curves are drawn with short straight pieces, so a place right on an edge may differ.
        assert!(same as f64 > 0.995 * all as f64, "{same} of {all}");
    }
    // Art made for a card stays one piece.
    let card = svg(53.98, 85.6, "<circle cx='27' cy='40' r='20'/>");
    let l = casing::start(&card).unwrap();
    assert_eq!((l.repeats, l.fill), (1, false));
}

#[test]
fn cutting_away_is_the_rest_of_the_area() {
    let l = Layout { repeats: 4, fill: true, ..Default::default() };
    let (a, b) = (Casing::new(SAMPLE, &l).unwrap(), Casing::new(SAMPLE, &Layout { away: true, ..l }).unwrap());
    assert!((a.share + b.share - 1.0).abs() < 0.01, "{} {}", a.share, b.share);
    // White on black card art is the same pattern as black on white.
    let art = |bg: &str, ink: &str| svg(20.0, 20.0, &format!("<rect width='20' height='20' fill='{bg}'/><circle cx='10' cy='10' r='6' fill='{ink}'/>"));
    let (one, two) = (art("#fff", "#000"), art("#000", "#fff"));
    assert!(casing::start(&one).unwrap().dark && !casing::start(&two).unwrap().dark);
    for away in [false, true] {
        let l = Layout { repeats: 4, away, ..Default::default() };
        let (a, b) = (Casing::new(&one, &l).unwrap(), Casing::new(&two, &Layout { dark: false, ..l }).unwrap());
        assert_eq!(a.flat(400, 250, true), b.flat(400, 250, true));
    }
    // Black shapes with white dots in them are still the black shapes.
    let dots = svg(20.0, 20.0, "<rect width='20' height='20' fill='#fff'/><circle cx='10' cy='10' r='9'/><circle cx='10' cy='10' r='2' fill='#fff'/>");
    assert!(casing::start(&dots).unwrap().dark && casing::start(PATTERN).unwrap().dark && casing::start(SAMPLE).unwrap().dark);
    // Only light art, with no background.
    let light = svg(20.0, 20.0, "<circle cx='10' cy='10' r='6' fill='#fff'/>");
    assert!(!casing::start(&light).unwrap().dark);
}

#[test]
fn templates_come_back_true_to_size() {
    for whole in [false, true] {
        let t = casing::template(whole).unwrap();
        assert!(art::load(&t, 0.01, 0.01).unwrap_err().to_string().contains("nothing dark"), "guides are never engraved");
        assert!(!t.contains("<text"));
        let (w, h) = page(whole);
        let edge = t.replace("<g id='artwork'>", &format!("<g id='artwork'><rect x='10' width='5' height='{h}'/>"));
        let l = casing::start(&edge).unwrap();
        assert_eq!((l.whole, l.size, l.repeats), (whole, 1.0, 1));
        let c = Casing::new(&edge, &l).unwrap();
        assert!((c.tile.0 - w).abs() < 0.01 && (c.tile.1 - h).abs() < 1e-6 && c.seam.is_clean() && !c.cut, "{:?}", c.tile);
        assert!(c.marked(c.at(12.0 / w, 0.0).0, 1.0) && !c.marked(c.at(9.8 / w, 0.0).0, 1.0));
    }
}

#[test]
fn detail_too_fine_for_the_neck_is_found_there() {
    // A gap of 0.25 mm on the flat page is 0.22 near the shoulder and 0.17 on the neck.
    let (w, h) = page(true);
    let lines = |d: f64| svg(w, h, &format!("<path d='M5 10H{0}V11H5ZM5 {1}H{0}V13H5Z'/>", w - 5.0, 11.0 + d));
    let c = Casing::new(&lines(0.25), &Layout::default()).unwrap();
    assert!(!c.spots.is_empty() && c.spots.iter().all(|s| s.gap && s.x > 72.0), "{:?}", c.spots);
    assert!(c.fine_from.unwrap() > 76.0);
    assert!(Casing::new(&lines(0.4), &Layout::default()).unwrap().spots.is_empty());
    assert!(Casing::new(&lines(0.12), &Layout::default()).unwrap().fine_from.unwrap() < 15.0);
    // The sample is fine everywhere.
    let c = Casing::new(SAMPLE, &Layout { repeats: 4, fill: true, ..Default::default() }).unwrap();
    assert!(c.spots.is_empty(), "{:?}", c.spots);
}

#[test]
fn nonsense_is_refused_with_a_reason() {
    let ok = Layout::default();
    for l in [Layout { repeats: 0, ..ok }, Layout { size: 1.2, ..ok }, Layout { size: f64::NAN, ..ok }, Layout { along: f64::INFINITY, ..ok }] {
        assert!(Casing::new(SAMPLE, &l).is_err(), "{l:?}");
    }
    let why = |a: &str, l: Layout| Casing::new(a, &l).err().unwrap().to_string();
    assert!(why(SAMPLE, Layout { along: 300.0, ..ok }).contains("off the casing"));
    assert!(why("<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><text>a</text></svg>", ok).contains("outlines"));
}

#[test]
fn dense_smooth_art_is_quick_and_stays_smooth() {
    // Spirals of 0.36 mm grooves, which are 0.25 on the neck: 24 to a page, thousands of curve points.
    let mut body = String::new();
    for i in 0..4 {
        let (cx, cy) = (4.0 + 8.0 * (i % 2) as f64, 4.0 + 8.0 * (i / 2) as f64);
        let at = |a: f64| { let r = 0.3 + a * 0.115; (cx + r * a.cos(), cy + r * a.sin()) };
        let line: Vec<String> = (0..=600).map(|k| at(k as f64 / 600.0 * 9.0 * std::f64::consts::PI)).map(|p| format!("{:.4} {:.4}", p.0, p.1)).collect();
        body += &format!("<path fill='none' stroke='#000' stroke-width='0.36' d='M{}'/>", line.join("L"));
    }
    let art = svg(16.0, 16.0, &body);
    let start = std::time::Instant::now();
    let c = Casing::new(&art, &casing::start(&art).unwrap()).unwrap();
    let points: usize = c.wrapped.regions.iter().flat_map(|r| &r.contours).map(|c| c.len()).sum();
    let planned = start.elapsed();
    let t = std::time::Instant::now();
    let v = c.skin(4096, 2752);
    println!("{points} points planned in {planned:?}, skin in {:?}", t.elapsed());
    assert!(points > 50_000 && planned.as_secs_f64() < 20.0);
    // Grooves are many pixels wide in the picture of the solid case, also on the neck.
    let runs: Vec<f64> = (0..20).map(|i| 86.0 + i as f64 * 0.5).flat_map(|z| {
        let (x, around) = ((c.wrap.s_of_z(z) / c.wrap.surface_length() * 4096.0) as usize, TAU * c.profile.radius(z));
        (0..2752).map(|y| v[y * 4096 + x] > 127).collect::<Vec<_>>().chunk_by(|a, b| a == b).filter(|r| r[0]).map(|r| r.len() as f64 / 2752.0 * around).collect::<Vec<_>>()
    }).collect();
    assert!(runs.len() > 500 && runs.iter().filter(|r| **r > 0.22).count() * 10 > runs.len() * 9, "{runs:?}");
}

#[test]
fn light_art_with_something_after_the_page() {
    let l = Layout { dark: false, ..Default::default() };
    let art = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M4 4h12v12h-12z" fill="#fff"/></svg>"##;
    let share = |svg: &str| Casing::new(svg, &l).map(|c| c.share);
    let plain = share(art).unwrap();
    for tail in ["<!-- made by </svg> hand -->", "\n<!--</g>-->\n", "<?x </svg> ?>"] {
        assert_eq!(share(&format!("{art}{tail}")).unwrap(), plain, "{tail}");
    }
    assert!(share(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"/>"##).is_err());
}
