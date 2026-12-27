use lightbeam_core::flat::*;
use lightbeam_core::silver::{self, *};

fn on_steps(v: f64) -> bool {
    (v / STEP - (v / STEP).round()).abs() < 1e-6
}

/// Heights of the lines of a layer, in steps, highest first, each once.
fn heights(l: &Layer) -> Vec<i64> {
    let mut v: Vec<i64> = l.runs.iter().map(|r| (r.0 .1 / STEP).round() as i64).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.dedup();
    v
}

#[test]
fn the_silver_test_card_is_safe_to_engrave() {
    let cells = test_cells();
    assert_eq!(cells.len(), 30);
    let job = test_card(&Fonts::system()).unwrap();
    assert_eq!(job.layers.len(), 31);
    for l in &job.layers {
        // Within the laser's limits, whatever the spacing.
        Recipe { pitch: 0.05, ..l.recipe }.check().unwrap();
        assert!(!l.runs.is_empty() && !l.photo);
        for (a, b) in &l.runs {
            assert!(a.1 == b.1 && on_steps(a.1));
            for q in [a, b] {
                assert!(q.0.abs() < CARD.0 / 2.0 - 3.0 && q.1.abs() < CARD.1 / 2.0 - 3.0, "{q:?}");
            }
        }
    }
    // No line of a square is drawn twice, and none is left out.
    let mut drawn = vec![];
    for l in &job.layers[1..] {
        let h = heights(l);
        assert_eq!(h.len(), l.runs.len());
        assert!(h.windows(2).all(|w| (w[0] - w[1]) as usize == steps(&l.recipe)));
        let mid = ((l.runs[0].0 .0 + l.runs[0].1 .0) / 2.0, (h[0] + h[h.len() - 1]) as f64 / 2.0 * STEP);
        let c = cells.iter().position(|c| (c.at.0 - mid.0).hypot(c.at.1 - mid.1) < 0.02).unwrap();
        assert_eq!(cells[c].recipe, l.recipe);
        drawn.push(c);
    }
    let mut all = drawn.clone();
    all.sort();
    assert!(all.iter().copied().eq(0..30));
    // Neighbours, also at the corners, are never within four of each other.
    for (i, a) in drawn.iter().enumerate() {
        for b in &drawn[i + 1..(i + 5).min(30)] {
            assert!((a % 5).abs_diff(b % 5) > 1 || (a / 5).abs_diff(b / 5) > 1, "{a} {b}");
        }
    }
    let most = most_joules(&job, 1e-4);
    println!("{most:.0} J at most, labels {:.0} J", most_joules(&Job { layers: vec![job.layers[0].clone()], ..job.clone() }, 1e-4));
    assert!(most < 1500.0, "{most}");
}

#[test]
fn art_is_filled_with_even_lines_and_covers_the_same_place() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="53.98mm" height="85.6mm" viewBox="0 0 53.98 85.6"><rect x="10" y="20" width="12" height="7.3"/></svg>"#;
    let p = Page::new(svg, None, &Fonts::system()).unwrap();
    for (n, want) in [(1, 4), (2, 4), (3, 6), (4, 4), (6, 6), (8, 8)] {
        let r = Recipe { pitch: n as f64 * STEP + 0.0003, ..test_cells()[0].recipe };
        assert_eq!(steps(&r), n);
        let wide = silver::rows(r, false).unwrap();
        assert_eq!((wide.pitch / STEP).round() as usize, want);
        let coarse = plan(&p, CARD, wide, Tone::Solid, Mark::Dark, 0.05).unwrap();
        let fine = fill(&coarse, r);
        assert_eq!((fine.layers.len(), fine.layers[0].runs.len()), (1, coarse.layers[0].runs.len() * want / n));
        let h = heights(&fine.layers[0]);
        assert!(h.len() == fine.layers[0].runs.len() && h.windows(2).all(|w| (w[0] - w[1]) as usize == n), "{n}");
        assert!(fine.layers[0].runs.iter().all(|r| on_steps(r.0 .1)));
        let (top, bottom) = (42.8 - h[0] as f64 * STEP, 42.8 - h[h.len() - 1] as f64 * STEP);
        assert!((top - 20.0).abs() < 0.03 && (bottom - 27.3).abs() < 0.03, "{n}: {top} {bottom}");
    }
    let r = test_cells()[0].recipe;
    assert!(silver::rows(Recipe { pitch: 0.001, ..r }, false).is_err() && silver::rows(Recipe { power: 130.0, ..r }, true).is_err());
}
