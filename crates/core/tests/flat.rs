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
        let job = plan(&p, (12.0, 12.0), recipe(0.04), Tone::Dots, Mark::Light, 0.05).unwrap();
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
        assert!(g.plan(Some("Z9"), &Fonts::system(), 0.05).is_err());
    }
}
