use lightbeam_core::casing::{self, Layout};
use lightbeam_core::plan::Machine;
use lightbeam_core::rotary::*;
use lightbeam_core::sim::{Reality, Report, Sim};
use std::f64::consts::{PI, TAU};

const SAMPLE: &str = include_str!("../../../app/Resources/Casing sample.svg");

fn run(whole: bool, passes: u32, setup: &Setup) -> Run {
    Run::new(SAMPLE, &Layout { whole, ..casing::start(SAMPLE).unwrap() }, setup, passes, 10).unwrap()
}

fn all() -> Setup {
    let size = Some(Size { base: 20.35, shoulder: 18.1, neck: 14.15, length: 99.1 });
    Setup { steps_per_turn: Some(3200), looped: Some(Loop { steps: 3200, turns: 500 }), reversed: Some(true), beam_pivot: Some(205.0), size }
}

#[test]
fn a_run_only_turns_forward_and_stops_once() {
    let r = run(true, 6, &Setup::default());
    assert_eq!(r.stages.len(), 2);
    assert_eq!((r.stages[0].z1, r.stages[1].z0, r.stages[0].lower), (76.34, 76.34, 0.0));
    assert!((r.stages[1].lower - 1.54).abs() < 0.03, "{}", r.stages[1].lower);
    // Also at the start of a pass and across the stop, or slack in the gears would shift the art.
    assert!(r.cuts.windows(2).all(|w| w[1].steps > w[0].steps && w[1].turn == w[0].end));
    assert!(r.cuts.iter().all(|c| c.turn < c.fire && c.fire < c.end));
    assert_eq!(r.cuts.len(), 6 * (r.stages[0].strips + r.stages[1].strips));
    assert_eq!((r.stages[0].start, r.stages[0].end, r.stages[1].end), (0.0, r.stages[1].start, r.seconds));
    assert!(r.cuts.last().unwrap().steps <= r.turns as i64 * 12_800);
    assert_eq!(run(false, 1, &Setup::default()).stages.len(), 1);
}

#[test]
fn both_parts_line_up_after_the_stop() {
    // Whole turns lie between the parts, so the same angle is under the lens for the same art.
    let r = run(true, 3, &all());
    for c in &r.cuts {
        let p = &r.plan;
        let middle = p.strip_phase(c.zone, c.pass) + (c.strip as f64 + 0.5) * p.strip_angle(c.zone);
        let off = (c.steps as f64 / 3200.0 - middle / TAU + 0.5).rem_euclid(1.0) - 0.5;
        assert!(off.abs() <= 0.5001 / 3200.0, "{c:?}: {off}");
    }
}

#[test]
fn stops_to_clean_between_passes() {
    let stops = |whole, passes, clean| {
        let r = Run::new(SAMPLE, &Layout { whole, ..casing::start(SAMPLE).unwrap() }, &Setup::default(), passes, clean).unwrap();
        for s in &r.stops {
            // The rotary and the beam rest there, and what follows is the start of a pass.
            let next = r.cuts.iter().find(|c| c.turn >= s.at).unwrap();
            assert!(next.turn == s.at && next.zone == s.zone && r.at(s.at).unwrap().pass == next.pass);
            assert!(next.pass == 0 && s.lower > 1.0 || next.pass % clean == 0 && s.lower == 0.0);
        }
        assert!(r.stops.windows(2).all(|w| w[0].at < w[1].at));
        (r.stops.iter().filter(|s| s.lower == 0.0).count(), r.stops.len(), r.seconds)
    };
    // None after the last pass on a part: nothing more is cut there.
    assert_eq!((stops(true, 4, 4).0, stops(true, 4, 0).0, stops(false, 1, 1).1), (0, 0, 0));
    let (a, b) = (stops(true, 5, 2), stops(true, 5, 0));
    assert_eq!((a.0, a.1, b.0, b.1), (4, 5, 0, 1));
    assert_eq!(a.2, b.2);
}

#[test]
fn time_grows_with_the_passes() {
    let (a, b) = (run(true, 4, &Setup::default()), run(true, 8, &Setup::default()));
    assert!((b.seconds / a.seconds - 2.0).abs() < 0.02, "{} {}", a.seconds, b.seconds);
    assert!(a.burning > 0.0 && a.turning > 0.0 && a.burning + a.turning < a.seconds);
    println!("sample, 4 passes: {:.0} s, beam on {:.0} s, turning {:.0} s, stop at {:.0} s", a.seconds, a.burning, a.turning, a.stages[0].end);
}

#[test]
fn the_playback_ends_with_every_pass_done_everywhere() {
    let r = run(true, 3, &Setup::default());
    let spots: Vec<(f64, f64)> = (0..400).map(|i| (8.01 + (i as f64 * 0.618).fract() * 88.9, (i as f64 * 0.7549).fract() * TAU)).collect();
    let mut last = vec![0; spots.len()];
    let mut turned = 0.0;
    for k in 0..=600 {
        let m = r.at(r.seconds * k as f64 / 600.0).unwrap();
        assert!(m.turned >= turned);
        turned = m.turned;
        for (s, l) in spots.iter().zip(&mut last) {
            let n = r.passes_at(&m, s.0, s.1);
            assert!(n >= *l && n <= 3, "{s:?}: {l} then {n}");
            *l = n;
        }
        // The strip being engraved is under the lens.
        if !m.is_turning && m.part > 0.0 && m.part < 1.0 {
            let theta = m.turned.fract() * TAU;
            let s = &r.stages[m.zone];
            assert_eq!(r.passes_at(&m, s.z0 + 0.001, theta), m.pass + 1);
        }
    }
    assert!(last.iter().all(|n| *n == 3));
    let m = r.at(0.0).unwrap();
    assert!(spots.iter().all(|s| r.passes_at(&m, s.0, s.1) == 0));
}

#[test]
fn nothing_is_measured_until_it_is() {
    use Missing as M;
    assert_eq!(run(true, 2, &Setup::default()).missing, [M::Steps, M::Loop, M::Way, M::Pivot, M::Size]);
    let good = all();
    assert_eq!(run(true, 2, &good).missing, []);
    // A line that came back with another number, or after fewer turns than the job has, proves nothing.
    assert_eq!(Setup { steps_per_turn: Some(3201), ..good }.missing(6), [M::Loop]);
    assert_eq!(good.missing(501), [M::Loop]);
    assert_eq!(Setup { size: None, ..good }.missing(6), [M::Size]);
    let bad = |s: Setup| Run::new(SAMPLE, &Layout::default(), &s, 1, 10).is_err();
    assert!(bad(Setup { steps_per_turn: Some(10), ..good }) && bad(Setup { beam_pivot: Some(20.0), ..good }) && bad(Setup { beam_pivot: Some(f64::NAN), ..good }));
    assert!(bad(Setup { size: Some(Size { neck: 41.5, ..good.size.unwrap() }), ..good }));
    for passes in [0, 101] {
        assert!(Run::new(SAMPLE, &Layout::default(), &good, passes, 10).is_err());
    }
    // The most there can be still fits in the board's 31 bits.
    assert!(Run::new(SAMPLE, &Layout::default(), &Setup { steps_per_turn: Some(1_000_000), ..good }, 100, 10).is_ok());
}

#[test]
fn steps_come_from_a_line_that_should_land_on_itself() {
    let around = 20.42 * PI;
    // The rotary really has 3200 steps, 12800 or 64000. The first guess is always 12800.
    for real in [3200.0, 12_800.0, 64_000.0] {
        let sent: f64 = if real > 20_000.0 { 64_000.0 } else { 12_800.0 };
        let turned = sent / real;
        for slip in [-0.25, 0.0, 0.25] {
            let turns = turned.round();
            let s = steps_per_turn(sent as u32, turns as u32, (turned - turns) * around + slip, 20.42).unwrap();
            assert!((s.measured - real).abs() <= s.error * 1.01, "{real}: {s:?}");
            assert!(s.likely.is_none_or(|l| l as f64 == real), "{real}: {s:?}");
        }
    }
    // Ten turns are enough to tell where one is not.
    let ten = |n: u32| steps_per_turn(12_800 * n, n, 0.2, 20.42).unwrap().likely;
    assert_eq!((ten(1), ten(10)), (None, Some(12_800)));
    // With a gear in it there may be no round number, and then none is made up.
    assert_eq!(steps_per_turn(12_800, 1, around * 0.0123, 20.42).unwrap().likely, None);
    assert!(steps_per_turn(12_800, 0, 1.0, 20.42).is_err() && steps_per_turn(0, 1, 0.0, 20.42).is_err());
    assert!(steps_per_turn(12_800, 1, 40.0, 20.42).is_err() && steps_per_turn(12_800, 1, f64::NAN, 20.42).is_err());
}

#[test]
fn the_pivot_comes_from_two_heights() {
    let (d, e) = beam_pivot(20.0, 100.0, 100.0 * (210.0 - 20.0) / 210.0).unwrap();
    assert!((d - 210.0).abs() < 1e-6 && (5.0..8.0).contains(&e), "{e}");
    assert!(beam_pivot(20.0, 100.0, 100.0).is_err() && beam_pivot(0.0, 100.0, 90.0).is_err());
}

#[test]
fn the_motor_gets_up_to_speed() {
    let m = Motor::default();
    assert_eq!(m.seconds(0), 0.0);
    assert!((m.seconds(510) - 0.2).abs() < 1e-9);
    assert!((m.seconds(5510) - 1.2).abs() < 1e-9 && m.seconds(-200) == m.seconds(200));
    assert!((1..2000).all(|n| m.seconds(n + 1) > m.seconds(n)));
}

/// What a wrong number does to a real job. These are the figures behind what has to be measured, and how well.
#[test]
fn a_wrong_measurement_shows() {
    let r = run(true, 10, &Setup::default());
    let worst = |real: Reality, pass: u32| {
        let (sim, mut rep) = (Sim::new(&r.plan, real), Report::default());
        for zone in 0..2 {
            sim.check_strips(zone, &r.plan.pass(zone, pass), &mut rep);
            sim.check_joins(zone, pass, &mut rep);
        }
        (rep.max_error, rep.max_join, rep.max_defocus)
    };
    let steps = |s: f64| Reality { steps_per_turn: Some(s), ..Default::default() };
    // One step in 12800 is nothing on the first pass, and adds up on every pass after it.
    let (first, tenth) = (worst(steps(12_801.0), 0), worst(steps(12_801.0), 9));
    assert!(first.0 < 0.011 && (0.04..0.06).contains(&tenth.0), "{first:?} {tenth:?}");
    let pivot = worst(Reality { beam_pivot: Some(Machine::default().beam_pivot + 20.0), ..Default::default() }, 0);
    assert!(pivot.0 < 0.05, "{pivot:?}");
    for (name, real) in [
        ("steps off by 1 in 12800", steps(12_801.0)),
        ("pivot 20 mm off", Reality { beam_pivot: Some(230.0), ..Default::default() }),
        ("case 0.1 mm wider", Reality { diameter_error: 0.1, ..Default::default() }),
        ("case 0.3 mm wider", Reality { diameter_error: 0.3, ..Default::default() }),
        ("rotary 0.2 mm to the side", Reality { off_centre: 0.2, ..Default::default() }),
        ("lens 0.5 mm off", Reality { height_error: 0.5, ..Default::default() }),
        ("wobble 0.1 mm", Reality { runout: 0.1, ..Default::default() }),
    ] {
        let (a, b) = (worst(real.clone(), 0), worst(real, 9));
        println!("{name:<26} first pass {:.3} mm, join {:.3}; tenth {:.3}, join {:.3}; focus {:.2}", a.0, a.1, b.0, b.1, a.2);
    }
}

#[test]
fn the_light_grazes_the_sides_of_the_case() {
    let s = all().shapes().unwrap();
    assert_eq!((s.line.len(), s.outline.len()), (1, 3));
    let (far, near) = (&s.outline[1], &s.outline[2]);
    for (a, b) in far.iter().zip(near) {
        assert!(a.0 == b.0 && a.1 == -b.1);
        // From the pivot, each ray passes the axis at exactly the radius there: the case is just touched.
        let (d, focus) = (205.0f64, 9.6f64);
        let sin = a.1 / a.1.hypot(d);
        let r = sin * (d + focus);
        assert!((7.0..10.3).contains(&r), "{r}");
    }
    // Just inside its real size, because the sides are further from the lens than the top.
    assert!((9.6..10.0).contains(&far[0].1), "{:?}", far[0]);
    let long = far.last().unwrap().0 - far[0].0;
    assert!((94.0..97.0).contains(&long), "{long}");
    let end = |l: &[(f64, f64)]| (l[0].0 - l[1].0).hypot(l[0].1 - l[1].1);
    assert_eq!(end(&s.ruler[1]), RULER);
    assert!(Setup { beam_pivot: Some(9.0), ..all() }.shapes().is_err());
}
