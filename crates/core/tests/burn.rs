use lightbeam_core::burn::*;
use lightbeam_core::flat::Run;
use std::sync::Arc;

const PROVEN: Beam = Beam { speed: 2000.0, power: 30.0, khz: 60.0, ns: 100 };

/// Level lines `long` mm wide, `pitch` apart, from the top down, around the middle.
fn lines(n: usize, long: f64, pitch: f64) -> Vec<Run> {
    (0..n).map(|i| ((n as f64 - 1.0) / 2.0 - i as f64) * pitch).map(|y| ((-long / 2.0, y), (long / 2.0, y))).collect()
}

fn path(beam: Beam, runs: &[Run], seconds: f64) -> Arc<Path> {
    Arc::new(Path::new([(beam, runs)].into_iter(), 4000.0, 2.8e-4, seconds))
}

/// Brightness of each pixel in linear light, for white metal under black dye.
fn light(b: &Burn) -> Vec<f64> {
    let mut out = vec![0; b.size.0 * b.size.1 * 4];
    b.picture([0; 3], [255; 3], &mut out);
    out.chunks(4).map(|p| (p[0] as f64 / 255.0).powf(2.2)).collect()
}

/// Average brightness of the middle 2 x 2 mm of a 4 x 4 mm square.
fn filled(beam: Beam, pitch: f64) -> f64 {
    let runs = lines((4.0 / pitch).round() as usize, 4.0, pitch);
    let mut b = Burn::new(path(beam, &runs, 1.0), (-1.0, 1.0), (50, 50), 0.04);
    b.to(1.0);
    let v = light(&b);
    v.iter().sum::<f64>() / v.len() as f64
}

#[test]
fn agrees_with_what_was_seen_on_real_cards() {
    let white = filled(PROVEN, 0.03);
    assert!(white > 0.93, "{white:.3}");
    assert!((PROVEN.removes(0.03, 1) - white).abs() < 0.07);
    let hardly = filled(Beam { speed: 750.0, power: 12.0, khz: 45.0, ns: 200 }, 0.025);
    assert!((0.05..0.6).contains(&hardly), "{hardly:.3}");
    let weak = filled(Beam { speed: 3000.0, power: 15.0, ..PROVEN }, 0.03);
    assert!(weak < 0.15, "{weak:.3}");

    // One line, away from its ends.
    let mut b = Burn::new(path(PROVEN, &lines(1, 4.0, 1.0), 1.0), (-1.0, 0.2), (200, 40), 0.01);
    b.to(1.0);
    let wide = light(&b).iter().sum::<f64>() * 0.01 * 0.01 / 2.0;
    assert!((wide - 0.065).abs() < 0.008, "{wide:.4}");
}

#[test]
fn time_goes_both_ways() {
    let p = path(PROVEN, &lines(40, 4.0, 0.1), 10.0);
    assert!((p.lines.last().unwrap().end - 10.0).abs() < 1e-9);
    let new = || Burn::new(p.clone(), (-2.5, 2.5), (100, 100), 0.05);
    let picture = |b: &Burn| {
        let mut out = vec![0; 100 * 100 * 4];
        b.picture([0; 3], [255; 3], &mut out);
        out
    };
    let (mut steps, mut once, mut back) = (new(), new(), new());
    (1..=350).for_each(|i| steps.to(i as f64 / 100.0));
    once.to(3.5);
    back.to(10.0);
    let end = picture(&back);
    back.to(3.5);
    let want = picture(&once);
    assert!(picture(&steps) == want && picture(&back) == want && end != want);
    // The brightest pixel in rows of the picture.
    let most = |rows: std::ops::Range<usize>| want[rows.start * 400..rows.end * 400].chunks(4).map(|p| p[0]).max().unwrap();
    assert!(most(10..30) > 200 && most(60..100) == 0);
}
