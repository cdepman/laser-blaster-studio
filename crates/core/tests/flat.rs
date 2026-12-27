use lightbeam_core::flat::*;

fn page(body: &str, w: f64, h: f64) -> Page {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}">{body}</svg>"#);
    Page::new(&svg, None, &Fonts::system()).unwrap()
}

fn recipe(pitch: f64) -> Recipe {
    Recipe { pitch, passes: 1, turn: 0.0, clean_every: 0, ..material("brass").unwrap().recipe }
}

fn length(l: &Layer) -> f64 {
    l.runs.iter().map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum()
}

/// Brightness of a preview, 0 to 1 in linear light, over a black surface with white marks.
fn tone(job: &Job, x: std::ops::Range<f64>) -> f64 {
    let png = preview(job, 0.05, ([0; 3], [255; 3])).unwrap();
    let p = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    let (w, h) = (p.width() as usize, p.height() as usize);
    let cols = (x.start * w as f64) as usize..(x.end * w as f64) as usize;
    let all: Vec<f64> = (0..h).flat_map(|y| cols.clone().map(move |x| y * w + x)).map(|i| (p.pixels()[i].red() as f64 / 255.0).powf(2.2)).collect();
    all.iter().sum::<f64>() / all.len() as f64
}

#[test]
fn a_shape_lands_where_it_was_drawn_and_edges_allow_for_the_spot() {
    // 4 x 2 mm, near the top left of a 20 x 10 page.
    let p = page(r#"<rect x="1" y="1" width="4" height="2"/>"#, 20.0, 10.0);
    assert!((p.size().0 - 20.0).abs() < 1e-3 && (p.size().1 - 10.0).abs() < 1e-3);
    let job = plan(&p, (20.0, 10.0), recipe(0.05), Tone::Solid, Mark::Dark, 0.05).unwrap();
    let runs = &job.layers[0].runs;
    assert_eq!(runs.len(), 40);
    for (a, b) in runs {
        assert!((a.0 + 9.0 - 0.025).abs() < 1e-6 && (b.0 + 5.0 + 0.025).abs() < 1e-6, "{a:?} {b:?}");
        assert!(a.1 < 4.0 && a.1 > 2.0 && a.1 == b.1);
    }
}

#[test]
fn turned_passes_cover_the_same_shape() {
    let p = page(r#"<rect x="1" y="1" width="4" height="2"/>"#, 20.0, 10.0);
    let r = Recipe { passes: 4, turn: 37.0, ..recipe(0.05) };
    let job = plan(&p, (20.0, 10.0), r, Tone::Solid, Mark::Dark, 0.05).unwrap();
    assert_eq!(job.layers.len(), 4);
    for l in &job.layers {
        for q in l.runs.iter().flat_map(|r| [r.0, r.1]) {
            assert!((-9.06..=-4.94).contains(&q.0) && (1.94..=4.06).contains(&q.1), "{q:?}");
        }
        // Area over spacing, less half a spot at each end.
        let want = 8.0 / 0.05 - l.runs.len() as f64 * 0.05;
        assert!((length(l) - want).abs() < want * 0.03);
    }
}

#[test]
fn cleaning_passes_come_after_every_few_and_at_the_end() {
    let p = page(r#"<rect width="2" height="2"/>"#, 4.0, 4.0);
    let r = Recipe { passes: 5, clean_every: 2, ..recipe(0.05) };
    let job = plan(&p, (4.0, 4.0), r, Tone::Solid, Mark::Dark, 0.05).unwrap();
    let clean: Vec<_> = job.layers.iter().map(|l| l.recipe.power < 50.0).collect();
    assert_eq!(clean, [false, false, true, false, false, true, false, true]);
}

#[test]
fn greys_come_out_as_bright_as_they_were_drawn() {
    // Linear light of sRGB 99, 137, 188, 225.
    for (grey, want) in [(99, 0.125), (137, 0.25), (188, 0.503), (225, 0.752)] {
        let p = page(&format!(r#"<rect width="12" height="12" fill="rgb({grey},{grey},{grey})"/>"#), 12.0, 12.0);
        let mut job = plan(&p, (12.0, 12.0), recipe(0.04), Tone::Dots, Mark::Light, 0.05).unwrap();
        // The start of each line leaves no mark.
        let lost = recipe(0.04).speed * WARM;
        for (a, b) in job.layers.iter_mut().flat_map(|l| &mut l.runs) {
            assert!(b.0 - a.0 > 1.5 * lost, "{a:?} {b:?}");
            a.0 += lost;
        }
        let got = tone(&job, 0.1..0.9);
        assert!((got - want).abs() < 0.04, "grey {grey}: {got:.3}, wanted {want}");
    }
}

#[test]
fn text_and_transparent_art_are_handled() {
    let p = page(r#"<text x="1" y="8" font-size="8" font-family="sans-serif">Ab</text>"#, 20.0, 10.0);
    assert!(!plan(&p, (20.0, 10.0), recipe(0.05), Tone::Solid, Mark::Dark, 0.05).unwrap().layers[0].runs.is_empty());
    let e = plan(&p, (20.0, 10.0), recipe(0.05), Tone::Solid, Mark::Light, 0.05).unwrap_err().to_string();
    assert!(e.contains("--mark dark"), "{e}");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><text y="8" font-family="No Such Font">A</text></svg>"#;
    assert!(Page::new(svg, None, &Fonts::system()).err().unwrap().to_string().contains("No Such Font"));
}

#[test]
fn recipes_stay_inside_what_the_laser_can_do() {
    for m in MATERIALS {
        m.recipe.check().unwrap();
        for c in test_grid(m).cells {
            c.recipe.check().unwrap();
        }
    }
    let r = recipe(0.05);
    assert!(Recipe { ns: 10, ..r }.check().is_err());
    assert!(Recipe { ns: 500, khz: 600.0, ..r }.check().is_err());
    assert!(Recipe { speed: f64::NAN, ..r }.check().is_err());
    assert_eq!(Recipe { ns: 9, khz: 30.0, ..r }.below_full_power(), Some(600.0));
}

#[test]
fn grids_fit_their_stock_and_squares_do_not_touch() {
    for m in MATERIALS {
        let g = test_grid(m);
        let job = g.plan(None, &Fonts::system(), 0.05).unwrap();
        for q in job.layers.iter().flat_map(|l| &l.runs).flat_map(|r| [r.0, r.1]) {
            assert!(q.0.abs() < g.size.0 / 2.0 - 0.5 && q.1.abs() < g.size.1 / 2.0 - 0.5, "{}: {q:?}", m.name);
        }
        let one = g.plan(Some("b2"), &Fonts::system(), 0.05).unwrap();
        let c = g.cells.iter().find(|c| c.name == "B2").unwrap();
        for q in one.layers.iter().flat_map(|l| &l.runs).flat_map(|r| [r.0, r.1]) {
            assert!((q.0 - c.at.0).abs() < 6.0 && (q.1 - c.at.1).abs() < 7.25, "{}: {q:?}", m.name);
        }
        if m.mark == Mark::Light {
            // Label, solid, solid crossed, fade.
            assert_eq!(one.layers.len(), 4, "{}", m.name);
            let level = |i: usize| (one.layers[i].runs[0].0.1 - one.layers[i].runs[0].1.1).abs() < 1e-6;
            assert!(level(1) && !level(2) && level(3), "{}", m.name);
        }
        assert!(g.plan(Some("Z9"), &Fonts::system(), 0.05).is_err());
    }
}

/// Shapes at 60 kHz and photos at 50, so a layer's rate tells its kind.
fn styled(p: &Page, style: Style) -> Result<Job, String> {
    let solid = Recipe { passes: 2, turn: 90.0, khz: 60.0, ..recipe(0.05) };
    let photo = Recipe { khz: 50.0, ..recipe(0.05) };
    let parts = Parts::new(p, CARD, Mark::Light, style).unwrap();
    let job = plan_parts(p, &parts, CARD, solid, photo, Mark::Light, 0.065);
    let has = |khz: f64| job.as_ref().is_ok_and(|j| j.layers.iter().any(|l| l.recipe.khz == khz));
    assert_eq!((parts.has_solid(), parts.has_photo()), (has(60.0), has(50.0)));
    job.map_err(|e| e.to_string())
}

fn shaded(p: &Page) -> Job {
    styled(p, Style::Mixed).unwrap()
}

fn rates(j: &Job) -> Vec<f64> {
    j.layers.iter().map(|l| l.recipe.khz).collect()
}

fn on_black(body: &str) -> Page {
    page(&format!(r##"<rect width="53.98" height="85.6" fill="#0e0d0d"/>{body}"##), CARD.0, CARD.1)
}

#[test]
fn a_card_shown_on_a_page_is_cut_out_of_it() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="61.98mm" height="93.6mm" viewBox="-4 -4 61.98 93.6">
        <rect x="-4" y="-4" width="61.98" height="93.6" fill="#eceae4"/>
        <g><rect width="53.98" height="85.6" rx="3" fill="#0e0d0d"/><rect x="20" y="30" width="10" height="10" fill="#e2e2de"/></g></svg>"##;
    let p = Page::new(svg, None, &Fonts::system()).unwrap();
    assert!(!p.cropped() && p.size().0 > CARD.0 + 1.0);
    let p = p.crop_to_card();
    assert!(p.cropped());
    assert!((p.size().0 - CARD.0).abs() < 0.01 && (p.size().1 - CARD.1).abs() < 0.01, "{:?}", p.size());
    let job = shaded(&p);
    assert_eq!(job.layers.len(), 2);
    // Only the square: nothing of the page is left at the round corners.
    for q in job.layers.iter().flat_map(|l| &l.runs).flat_map(|r| [r.0, r.1]) {
        assert!((-7.1..=3.2).contains(&q.0) && (2.7..=12.9).contains(&q.1), "{q:?}");
    }
    // A panel of the same shape inside a real card is part of the design.
    let p = page(r##"<rect width="53.98" height="85.6" fill="#fff"/><rect x="2.699" y="4.28" width="48.582" height="77.04" fill="#111"/>"##, CARD.0, CARD.1);
    assert!(!p.crop_to_card().cropped());
}

const WHITE: &str = r##"<circle cx="15" cy="20" r="9" fill="#fff"/>"##;
const FADE: &str = r##"<linearGradient id="g"><stop stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient><rect x="8" y="34" width="38" height="20" fill="url(#g)"/>"##;

#[test]
fn even_greys_become_spaced_lines() {
    let card = |body: &str| shaded(&on_black(body));
    let light = r##"<circle cx="15" cy="20" r="9" fill="#e2e2de"/>"##;
    let other = |fill: &str| format!(r##"<circle cx="35" cy="60" r="9" fill="{fill}"/>"##);
    let alone = card(light);
    assert_eq!(alone.layers.len(), 2);

    let both = card(&format!("{light}{}", other("#8c8c88")));
    assert_eq!(both.layers.len(), 3);
    assert!(both.layers[0].runs == alone.layers[0].runs);
    for q in both.layers[2].runs.iter().flat_map(|r| [r.0, r.1]) {
        assert!(q.0 > -1.0 && q.1 < -8.0, "{q:?}");
    }
    let cover = length(&both.layers[2]) * 0.065 / (81.0 * std::f64::consts::PI);
    assert!((cover - 0.34).abs() < 0.03, "{cover:.3}");

    assert_eq!(card(&format!("{light}{}", other("#bdbdbd"))).layers.len(), 3);
    // The brightest tone is always solid, however grey it is.
    assert_eq!(rates(&card(&other("#bdbdbd"))), [60.0, 60.0]);
    assert_eq!(rates(&card(&other("#666"))), [60.0, 60.0]);
}

#[test]
fn a_black_card_has_nothing_to_mark() {
    assert!(styled(&on_black(""), Style::Mixed).is_err());
}

#[test]
fn fades_become_dots_and_shapes_beside_them_stay_shapes() {
    assert_eq!(rates(&shaded(&on_black(FADE))), [50.0]);

    let alone = shaded(&on_black(WHITE));
    let both = shaded(&on_black(&format!("{WHITE}{FADE}")));
    assert_eq!(rates(&both), [60.0, 60.0, 50.0]);
    assert!(both.layers[0].runs == alone.layers[0].runs && both.layers[1].runs == alone.layers[1].runs);
    // The box is from 8 to 46 mm across and 34 to 54 mm down.
    for q in both.layers[2].runs.iter().flat_map(|r| [r.0, r.1]) {
        let (x, y) = (q.0 + CARD.0 / 2.0, CARD.1 / 2.0 - q.1);
        assert!((7.9..46.1).contains(&x) && (33.9..54.1).contains(&y), "{x} {y}");
    }

    let grey = r##"<circle cx="35" cy="70" r="9" fill="#8c8c88"/>"##;
    assert_eq!(rates(&shaded(&on_black(&format!("{WHITE}{FADE}{grey}")))), [60.0, 60.0, 60.0, 50.0]);
}

#[test]
fn thin_grey_lines_are_marked_all_over() {
    let line = r##"<rect x="12" y="50" width="30" height=".3" fill="#888"/>"##;
    let one = shaded(&on_black(&format!("{WHITE}{line}")));
    assert_eq!(one.layers.len(), 2);
    let full = one.layers[0].runs.iter().filter(|(a, b)| b.0 - a.0 > 29.5).count();
    assert!((5..=7).contains(&full), "{full}");
    let cross = r##"<rect x="27" y="40" width=".3" height="20" fill="#888"/>"##;
    let two = shaded(&on_black(&format!("{WHITE}{line}{cross}")));
    assert_eq!(two.layers.len(), 2);
    assert!(two.layers[0].runs.len() > one.layers[0].runs.len() + 300, "{} {}", two.layers[0].runs.len(), one.layers[0].runs.len());
}

#[test]
fn a_style_overrides_what_the_art_looks_like() {
    let p = on_black(&format!("{WHITE}{FADE}"));
    assert_eq!(rates(&styled(&p, Style::Shapes).unwrap()), [60.0, 60.0]);
    assert_eq!(rates(&styled(&p, Style::Dots).unwrap()), [50.0]);
}

#[test]
fn the_red_outline_is_the_cards_own_shape() {
    use lightbeam_core::flat::{corner, outline, CARD, CARD_CORNER as R};
    for (w, h) in [CARD, (CARD.1, CARD.0)] {
        let o = outline((w, h));
        assert_eq!(o.len(), 4 * 6 + 1);
        assert_eq!(o[0], o[24], "closed");
        let most = |f: fn(&(f64, f64)) -> f64| o.iter().map(f).fold(f64::MIN, f64::max);
        for (got, want) in [(most(|p| p.0), w / 2.0), (most(|p| -p.0), w / 2.0), (most(|p| p.1), h / 2.0), (most(|p| -p.1), h / 2.0)] {
            assert!((got - want).abs() < 1e-9, "{got} {want}");
        }
        for p in &o {
            let d = (p.0.abs() - (w / 2.0 - R)).hypot(p.1.abs() - (h / 2.0 - R));
            assert!((d - R).abs() < 1e-9, "{p:?} is not on a corner");
        }
        // Once around, without crossing itself: the area of the shape, less a little for the flat steps.
        let area = o.windows(2).map(|p| p[0].0 * p[1].1 - p[1].0 * p[0].1).sum::<f64>() / 2.0;
        let true_area = w * h - (4.0 - std::f64::consts::PI) * R * R;
        assert!(area < true_area && true_area - area < 0.6, "{area} {true_area}");
    }
    // Brass and custom areas keep square corners.
    assert_eq!(corner((50.0, 80.0)), 0.0);
    assert_eq!(outline((50.0, 80.0)), [(-25.0, -40.0), (25.0, -40.0), (25.0, 40.0), (-25.0, 40.0), (-25.0, -40.0)]);
}

#[test]
fn art_made_for_the_old_card_size_is_centred_and_not_enlarged() {
    use lightbeam_core::flat::fit;
    let art = r##"<rect width="53.34" height="83.82"/><rect x="5" y="5" width="43.34" height="73.82" fill="#fff"/>"##;
    // How far the marks reach each way from the middle.
    let reach = |w: f64, h: f64, art: &str, size: (f64, f64)| {
        let job = plan_parts_on(&page(art, w, h), size);
        let ends: Vec<_> = job.layers.iter().flat_map(|l| &l.runs).flat_map(|r| [r.0, r.1]).collect();
        let most = |f: fn(&(f64, f64)) -> f64| ends.iter().map(f).fold(f64::MIN, f64::max);
        [most(|p| p.0), most(|p| -p.0), most(|p| p.1), most(|p| -p.1)]
    };
    let near = |got: [f64; 4], x: f64, y: f64| assert!(got.iter().zip([x, x, y, y]).all(|(g, w)| (g - w).abs() < 0.08), "{got:?} {x} {y}");
    near(reach(53.34, 83.82, art, CARD), 21.67, 36.91);
    let side = r##"<rect width="83.82" height="53.34"/><rect x="5" y="5" width="73.82" height="43.34" fill="#fff"/>"##;
    near(reach(83.82, 53.34, side, (CARD.1, CARD.0)), 36.91, 21.67);
    // Any other size still fills the card, and other objects are filled as before.
    assert_eq!(fit((26.99, 42.8), CARD), 2.0);
    assert!((fit((53.34, 83.82), (106.68, 167.64)) - 2.0).abs() < 1e-9);
    assert!(fit((83.82, 53.34), CARD) < 0.65, "nor does it run off a card that is the other way up");
}

fn plan_parts_on(p: &Page, size: (f64, f64)) -> Job {
    let r = recipe(0.05);
    let parts = Parts::new(p, size, Mark::Light, Style::Shapes).unwrap();
    plan_parts(p, &parts, size, r, r, Mark::Light, 0.065).unwrap()
}

#[test]
fn shading_is_dashes_that_stay_on_the_card_and_out_of_shapes() {
    let fade = r##"<linearGradient id="g"><stop stop-color="#222"/><stop offset="1" stop-color="#fff"/></linearGradient><rect width="53.98" height="85.6" fill="url(#g)"/>"##;
    let p = page(&format!(r##"{fade}<rect x="10" y="20" width="20" height="30" fill="#fff"/>"##), CARD.0, CARD.1);
    let solid = Recipe { passes: 2, turn: 90.0, khz: 60.0, ..recipe(0.03) };
    for turn in [0.0, 37.0] {
        let photo = Recipe { khz: 50.0, passes: 2, turn, ..recipe(0.05) };
        let parts = Parts::new(&p, CARD, Mark::Light, Style::Mixed).unwrap();
        let job = plan_parts(&p, &parts, CARD, solid, photo, Mark::Light, 0.065).unwrap();
        let runs: Vec<_> = job.layers.iter().filter(|l| l.recipe.khz == 50.0).flat_map(|l| &l.runs).collect();
        assert!(runs.len() > 10_000);
        for (a, b) in runs {
            assert!((b.0 - a.0).hypot(b.1 - a.1) > 1.5 * photo.speed * WARM, "{a:?} {b:?}");
            for q in [a, b, &((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)] {
                assert!(q.0.abs() <= CARD.0 / 2.0 && q.1.abs() <= CARD.1 / 2.0, "{q:?} is off the card");
                let (x, y) = (q.0 + CARD.0 / 2.0, CARD.1 / 2.0 - q.1);
                assert!(!((10.1..29.9).contains(&x) && (20.1..49.9).contains(&y)), "{x} {y} is in the shape");
            }
        }
    }
}

#[test]
fn shading_ends_where_the_art_does() {
    // An even grey, 20 x 20 mm, on bare ground.
    for grey in ["#555", "#888", "#bcbcbc", "#e0e0e0"] {
        let q = page(&format!(r##"<rect x="10" y="10" width="20" height="20" fill="{grey}"/>"##), 40.0, 40.0);
        let job = plan(&q, (40.0, 40.0), recipe(0.05), Tone::Dots, Mark::Light, 0.065).unwrap();
        for (a, b) in &job.layers[0].runs {
            assert!(a.0 >= -10.001 && b.0 <= 10.001, "{grey}: {a:?} {b:?}");
            assert!(b.0 - a.0 > 1.5 * recipe(0.05).speed * WARM, "{grey}: {a:?} {b:?}");
        }
    }
    // A strand thinner than a dash still shows, in most rows.
    let hair = page(r##"<rect x="19.95" y="10" width="0.1" height="20" fill="#fff"/>"##, 40.0, 40.0);
    let job = plan(&hair, (40.0, 40.0), recipe(0.05), Tone::Dots, Mark::Light, 0.065).unwrap();
    let runs = &job.layers[0].runs;
    assert!(runs.len() > 300 && runs.iter().all(|(a, b)| b.0 - a.0 > 0.15 && a.0 < 0.06 && b.0 > -0.06), "{}", runs.len());
}

#[test]
fn bright_patches_in_a_photo_belong_to_it_and_letters_on_it_do_not() {
    // A tooth: white with faint shading, dark lips above and below, and a soft right side.
    let page = on_black(
        r##"<defs><linearGradient id="skin"><stop offset="0" stop-color="#777"/><stop offset="1" stop-color="#ddd"/></linearGradient>
        <linearGradient id="tooth"><stop offset="0" stop-color="#fcfcfc"/><stop offset=".3" stop-color="#fff"/><stop offset=".6" stop-color="#fcfcfc"/><stop offset="1" stop-color="#a0a0a0"/></linearGradient></defs>
        <rect x="10" y="20" width="30" height="30" fill="url(#skin)"/>
        <rect x="19" y="29" width="1.2" height="1.9" fill="#111"/><rect x="19.5" y="29.5" width="2.4" height=".9" fill="url(#tooth)"/>
        <rect x="28" y="38" width="1.2" height="1.9" fill="#111"/><rect x="28.5" y="38.5" width="2.4" height=".9" fill="#fff"/>"##,
    );
    let parts = Parts::new(&page, page.size(), Mark::Light, Style::Mixed).unwrap();
    let photo = |x: f64, y: f64| parts.is_photo(x, y);
    assert!(photo(15.0, 25.0));
    assert!(photo(19.9, 29.95), "the tooth is part of the photo");
    assert!(!photo(29.2, 38.95), "one even white with hard edges is a shape");
}
