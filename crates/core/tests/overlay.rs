use lightbeam_core::flat::{material, plan_parts, plan_with, Fonts, Job, Mark, Page, Parts, Recipe, Style, CARD};
use lightbeam_core::overlay::{Clear, Facts, Item, Overlay, Verb};

const FADE: &str = r##"<linearGradient id="g"><stop stop-color="#222"/><stop offset="1" stop-color="#fff"/></linearGradient><rect width="53.98" height="85.6" fill="url(#g)"/>"##;

fn svg(art: &str) -> String {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="53.98mm" height="85.6mm" viewBox="0 0 53.98 85.6">{art}</svg>"##)
}

fn page(art: &str) -> Page {
    Page::new(&svg(art), None, &Fonts::system()).unwrap()
}

/// A bar, `w` by `h` mm, with its middle at (x, y).
fn bar(x: f64, y: f64, w: f64, h: f64, clear: Clear, thicker: f64) -> Item {
    let c = [(x - w / 2.0, y - h / 2.0), (x + w / 2.0, y - h / 2.0), (x + w / 2.0, y + h / 2.0), (x - w / 2.0, y + h / 2.0)];
    Item::new(&[Verb::Move, Verb::Line, Verb::Line, Verb::Line, Verb::Close], &c, c, clear, thicker).unwrap()
}

fn recipes() -> (Recipe, Recipe) {
    let r = material("color-card").unwrap().recipe;
    (Recipe { pitch: 0.03, passes: 2, turn: 90.0, power: 31.0, ..r }, Recipe { power: 7.0, ..r })
}

fn job(art: &str, items: Vec<Item>, mark: Mark, style: Style) -> (Job, Vec<Facts>) {
    let (p, (solid, photo)) = (page(art), recipes());
    let parts = Parts::new(&p, CARD, mark, style).unwrap();
    let mut over = Overlay::new(items);
    let facts = parts.settle(&p, &mut over, CARD, mark, 0.22).unwrap().0;
    (plan_with(&p, &parts, &over, CARD, solid, photo, mark, 0.065).unwrap(), facts)
}

/// The parts of a job's lines inside a box around the middle, in mm of line, for each power.
fn inside(j: &Job, x: f64, y: f64, w: f64, h: f64, power: f64) -> f64 {
    let mut sum = 0.0;
    for l in j.layers.iter().filter(|l| l.recipe.power == power) {
        for (a, b) in &l.runs {
            let n = (((b.0 - a.0).hypot(b.1 - a.1)) / 0.01).ceil().max(1.0) as usize;
            for i in 0..n {
                let f = (i as f64 + 0.5) / n as f64;
                let p = (a.0 + f * (b.0 - a.0), -(a.1 + f * (b.1 - a.1)));
                if (p.0 - x).abs() < w / 2.0 && (p.1 - y).abs() < h / 2.0 {
                    sum += (b.0 - a.0).hypot(b.1 - a.1) / n as f64;
                }
            }
        }
    }
    sum
}

#[test]
fn text_is_filled_the_same_way_whatever_the_art_is() {
    // 10 x 4 mm of lines 0.03 mm apart, each half a spot short at both ends, twice.
    let want = 10.0 * 4.0 / 0.03 * 2.0;
    for style in [Style::Mixed, Style::Shapes, Style::Dots] {
        for mark in [Mark::Light, Mark::Dark] {
            for art in ["", FADE] {
                let (j, _) = job(art, vec![bar(4.0, -9.0, 10.0, 4.0, Clear::Outline(0.5), 0.0)], mark, style);
                let got = inside(&j, 4.0, -9.0, 10.2, 4.2, 31.0);
                assert!((got / want - 1.0).abs() < 0.03, "{style:?} {mark:?} {got} {want}");
                assert_eq!(inside(&j, 4.0, -9.0, 10.0, 4.0, 7.0), 0.0, "dots under the letters: {style:?} {mark:?}");
            }
        }
    }
}

#[test]
fn clear_space_is_bare() {
    // An outline has round corners, so this square stays inside them.
    for (clear, reach) in [(Clear::Outline(0.6), 0.4), (Clear::Box(1.0), 0.68)] {
        let (j, _) = job(FADE, vec![bar(5.0, 10.0, 12.0, 3.0, clear, 0.0)], Mark::Light, Style::Mixed);
        let ring = |by: f64, p: f64| inside(&j, 5.0, 10.0, 12.0 + 2.0 * by, 3.0 + 2.0 * by, p);
        assert_eq!(ring(reach, 7.0), 0.0, "{clear:?}");
        assert!(ring(reach + 0.4, 7.0) > 0.0, "{clear:?} takes no more than it says");
        // Nothing of the text itself strays into it.
        assert!((ring(reach, 31.0) - ring(0.01, 31.0)).abs() < 0.5);
    }
    let (j, _) = job(FADE, vec![bar(5.0, 10.0, 12.0, 3.0, Clear::Off, 0.0)], Mark::Light, Style::Mixed);
    assert!(inside(&j, 5.0, 10.0, 13.0, 4.0, 7.0) > 0.0 && inside(&j, 5.0, 10.0, 11.9, 2.9, 7.0) == 0.0);
}

#[test]
fn a_photo_asks_for_clear_space_and_flat_art_does_not() {
    let both = r##"<linearGradient id="g"><stop stop-color="#222"/><stop offset="1" stop-color="#fff"/></linearGradient>
        <rect width="53.34" height="30" fill="url(#g)"/><rect x="5" y="60" width="40" height="15" fill="#fff"/>"##;
    let at = |y: f64, clear: Clear| bar(0.0, y - CARD.1 / 2.0, 12.0, 3.0, clear, 0.0);
    let (j, f) = job(both, vec![at(15.0, Clear::Auto), at(45.0, Clear::Auto), at(67.0, Clear::Auto), at(67.0, Clear::Box(1.0))], Mark::Light, Style::Mixed);
    assert_eq!(f.iter().map(|f| (f.over_photo, f.lost)).collect::<Vec<_>>(), [(true, false), (false, false), (false, true), (false, false)]);
    assert_eq!(inside(&j, 0.0, 15.0 - CARD.1 / 2.0, 12.5, 3.5, 7.0), 0.0);
    // Drawn as dots, bare ground is still not a photo.
    let (_, f) = job(both, vec![at(45.0, Clear::Auto)], Mark::Light, Style::Dots);
    assert!(!f[0].over_photo);
}

#[test]
fn thin_strokes_are_found_and_thickened_just_enough() {
    let one = |h: f64, thicker: f64| job("", vec![bar(0.0, 0.0, 12.0, h, Clear::Auto, thicker)], Mark::Light, Style::Mixed).1[0];
    assert_eq!(one(0.3, 0.0), Facts::default());
    let f = one(0.15, 0.0);
    assert!(f.thin && !f.tight && (0.08..=0.13).contains(&f.add), "{f:?}");
    assert_eq!(one(0.15, f.add), Facts::default());
    // Two bars 0.12 mm apart, as one text.
    let b = |y: f64| [(-6.0, y), (6.0, y), (6.0, y + 1.0), (-6.0, y + 1.0)];
    let v = [Verb::Move, Verb::Line, Verb::Line, Verb::Line, Verb::Close];
    let two = Item::new(&[v, v].concat(), &[b(-1.06), b(0.06)].concat(), b(0.0), Clear::Auto, 0.0).unwrap();
    let f = job("", vec![two], Mark::Light, Style::Mixed).1[0];
    assert!(f.tight && !f.thin, "{f:?}");
}

#[test]
fn art_without_text_is_planned_as_before() {
    let (solid, photo) = recipes();
    for art in [FADE, r##"<rect x="5" y="5" width="30" height="30" fill="#fff"/><rect x="5" y="45" width="30" height="20" fill="#888"/>"##] {
        let p = page(art);
        let parts = Parts::new(&p, CARD, Mark::Light, Style::Mixed).unwrap();
        let a = plan_parts(&p, &parts, CARD, solid, photo, Mark::Light, 0.065).unwrap();
        let far = plan_with(&p, &parts, &Overlay::new(vec![bar(200.0, 0.0, 5.0, 5.0, Clear::Auto, 0.0)]), CARD, solid, photo, Mark::Light, 0.065).unwrap();
        let runs = |j: &Job| j.layers.iter().filter(|l| !l.runs.is_empty()).map(|l| (l.recipe.power, l.runs.clone())).collect::<Vec<_>>();
        assert!(runs(&a) == runs(&far), "text off the card changes nothing on it");
    }
}

#[test]
fn text_goes_into_an_svg_where_the_plan_puts_it() {
    let art = r##"<rect x="2" y="2" width="6" height="6" fill="#fff"/>"##;
    let files = [
        svg(art),
        svg(""),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="53.34mm" height="83.82mm"/>"#.into(),
        // Other units, moved, not card shaped, with a prefix and a style that would reach the text.
        format!(r##"<?xml version="1.0"?><!-- <svg> --><s:svg xmlns:s="http://www.w3.org/2000/svg" xmlns="http://www.w3.org/2000/svg" width="300" height="300" viewBox="-20 -10 600 600"><style>path{{fill:red;stroke:red;stroke-width:9}}</style>{art}</s:svg>"##),
        // A card on a page.
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="61.34mm" height="91.82mm" viewBox="-4 -4 61.34 91.82"><rect x="-4" y="-4" width="62" height="92" fill="#eee"/><rect width="53.34" height="83.82" fill="#000"/>{art}</svg>"##),
    ];
    for f in files {
        let p = Page::new(&f, None, &Fonts::system()).unwrap().crop_to_card();
        let out = p.add_to(&f, r#"<path d="M3 11h10v5h-10z" style="fill:#fff;stroke:none"/>"#, CARD).unwrap();
        let q = Page::new(&out, None, &Fonts::system()).unwrap().crop_to_card();
        let (solid, photo) = recipes();
        let parts = Parts::new(&q, CARD, Mark::Light, Style::Shapes).unwrap();
        let j = plan_parts(&q, &parts, CARD, solid, photo, Mark::Light, 0.065).unwrap();
        let (all, around) = (inside(&j, 8.0, 13.5, 10.1, 5.1, 31.0), inside(&j, 8.0, 13.5, 13.0, 8.0, 31.0));
        assert!((all / (50.0 / 0.03 * 2.0) - 1.0).abs() < 0.03 && (all - around).abs() < 1.0, "{all} {around}\n{out}");
    }
}

#[test]
fn no_line_leaves_the_card_or_its_round_corners() {
    use lightbeam_core::flat::CARD_CORNER;
    // How far a point is inside the edge.
    let inside = |p: (f64, f64)| {
        let (x, y) = (CARD.0 / 2.0 - p.0.abs(), CARD.1 / 2.0 - p.1.abs());
        if x < CARD_CORNER && y < CARD_CORNER { CARD_CORNER - (CARD_CORNER - x).hypot(CARD_CORNER - y) } else { x.min(y) }
    };
    let full = |fill: &str| format!(r##"<rect x="-9" y="-9" width="80" height="110" fill="{fill}"/>"##);
    // Over two corners and past two sides, some at an angle.
    let texts = || {
        let turned = [(20.0, -45.0), (32.0, -33.0), (30.0, -31.0), (18.0, -43.0)];
        vec![
            bar(-25.0, 41.0, 12.0, 8.0, Clear::Outline(0.6), 0.2),
            Item::new(&[Verb::Move, Verb::Line, Verb::Line, Verb::Line, Verb::Close], &turned, turned, Clear::Box(1.0), 0.0).unwrap(),
            bar(27.0, 5.0, 10.0, 4.0, Clear::Off, 0.0),
            bar(0.0, 43.0, 10.0, 4.0, Clear::Box(0.5), 0.0),
        ]
    };
    let photo_art = FADE.replace(r##"width="53.98" height="85.6""##, r##"x="-9" y="-9" width="80" height="110""##);
    for (name, art) in [("photo", photo_art), ("solid", full("#fff")), ("grey", full("#888")), ("nothing", String::new())] {
        let p = page(&art);
        for turn in [0.0, 37.0, 90.0] {
            for with in [false, true] {
                if name == "nothing" && !with {
                    continue;
                }
                let (solid, photo) = recipes();
                let (solid, photo) = (Recipe { passes: 2, turn, ..solid }, Recipe { passes: 2, turn, ..photo });
                let parts = Parts::new(&p, CARD, Mark::Light, Style::Mixed).unwrap();
                let mut over = Overlay::new(if with { texts() } else { vec![] });
                parts.settle(&p, &mut over, CARD, Mark::Light, 0.22).unwrap();
                let j = plan_with(&p, &parts, &over, CARD, solid, photo, Mark::Light, 0.065).unwrap();
                let (mut least, mut lines) = (f64::MAX, 0);
                for (a, b) in j.layers.iter().flat_map(|l| &l.runs) {
                    lines += 1;
                    for k in 0..=8 {
                        let f = k as f64 / 8.0;
                        least = least.min(inside((a.0 + f * (b.0 - a.0), a.1 + f * (b.1 - a.1))));
                    }
                }
                assert!(lines > 200 && least > -0.01, "{name} at {turn}, text {with}: {least}");
                // Nor is more left out than has to be.
                assert!(least < 0.08, "{name} at {turn}, text {with}: {least}");
            }
        }
    }
}
