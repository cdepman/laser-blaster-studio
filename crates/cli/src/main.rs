use lightbeam_core::{art, flat, mesh, plan, preview, profile::Profile, sim, wrap, Result};
use std::collections::HashMap;
use std::path::Path;

const HELP: &str = "\
lightbeam: plan, simulate and engrave, on flat stock and turned objects

Flat stock
  lightbeam flat art.svg --out x.png   Plan an SVG for a card or sheet and preview it
  lightbeam grid --out x.png           Plan a grid of test squares, with its key
  lightbeam red area                   Trace the card's outline with the red light
  lightbeam fire flat art.svg          Engrave it. FIRES THE LASER, after you type 'fire'
  lightbeam fire grid                  Engrave the grid. FIRES THE LASER, after you type 'fire'

Turned objects
  lightbeam casing                     Show the outline and what it means for artwork
  lightbeam template --out page.svg    Blank page at true size, with guides
  lightbeam plan art.svg --out x.svg   Wrap, check the seam, plan, simulate, draw
  lightbeam board                      Identify the controller board (sends three queries only)
  lightbeam red square                 Trace a test square with the red light
  lightbeam red timing                 Time red light moves against the speed setting
  lightbeam red casing                 Trace the object's outline with the red light

Object (default: .50 BMG from the CIP drawing)
  --measured base,shoulder,neck,length   Caliper diameters and length in mm
  --model file.stl [--scale 1]           STL or OBJ; scale converts its units to mm

Artwork
  --from 8 --to 97       Zone along the case, mm from the head (a model: nearly end to end)
  --fit proportional     Circles stay circles (default), or: true-length

Recipe
  --passes 1  --spot 0.05  --spacing 0.03  --strip 1.0  --focus-range 1.1
  --depth mm             Target depth, checked against known thin walls
  --speed mm/s           Adds a beam-on time estimate

Machine
  --steps 12800          Rotary steps per turn
  --pivot 210            Beam pivot height, mm
  --field 150            Side of the square the lens can reach, mm

Flat stock (for 'flat', 'grid', 'fire' and 'red area')
  --on color-card        brass, color-card (marks the light parts) or silver-card (the dark parts)
  --area 53.98x85.6     Width x height in mm. By default a card, turned to suit the art; on brass, the SVG's own size
  --only B2              One square of the grid
  --tone dots            dots turns greys into fine dots; solid is all or nothing
  --mark light           light or dark: which part of the artwork the laser marks
  --speed --power --khz --ns --pitch --passes --turn --clean-every    Override the settings
  --spot                 Width of one laser line, mm (0.065 on color cards, otherwise 0.05)
  --scale-red 416.1      Mirror units per mm, the same as for the red light
  --lens file.cor        Lens correction file; 'fire' needs one. jcz150.cor is used if it is in this folder
  --on-delay 100  --off-delay 100   Beam switching delays, microseconds

Red light (Ctrl-C stops it; the engraving beam stays off)
  --seconds 30           How long to trace
  --size 50              Side of the test square, mm
  --scale-red 416.1      Mirror units per mm
  --speed-red 2000       Tracing speed, mm/s
  --facing away-right    raw, away-left or away-right: where the mirrors' two axes point
  --lens file.cor        Lens correction file. jcz150.cor is used if it is in this folder
  --method list          list is smooth; direct sends each point over USB
";

const OBJECT: &[&str] = &["measured", "model", "scale"];
const ZONE: &[&str] = &["from", "to", "fit"];
const JOB: &[&str] = &["passes", "spot", "spacing", "strip", "focus-range", "depth", "speed", "steps", "pivot", "field", "out"];
const FLAT: &[&str] = &[
    "on", "area", "tone", "mark", "speed", "power", "khz", "ns", "pitch", "passes", "turn", "clean-every", "spot", "out",
    "scale-red", "lens", "on-delay", "off-delay",
];
const GRID: &[&str] = &["on", "only", "spot", "out", "scale-red", "lens", "on-delay", "off-delay"];
const RED: &[&str] = &["seconds", "scale-red", "speed-red", "facing", "method", "lens"];

struct Args {
    pos: Vec<String>,
    opt: HashMap<String, String>,
}

impl Args {
    fn parse() -> Result<Self> {
        let (mut pos, mut opt) = (vec![], HashMap::new());
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            match a.strip_prefix("--") {
                Some("help") => pos.insert(0, "help".into()),
                Some(k) => {
                    let v = it.next().ok_or_else(|| format!("--{k} needs a value"))?;
                    if opt.insert(k.to_string(), v).is_some() {
                        return Err(format!("--{k} is given twice").into());
                    }
                }
                None => pos.push(a),
            }
        }
        Ok(Self { pos, opt })
    }

    /// Refuse anything this command would otherwise ignore without saying so.
    fn only(&self, words: usize, groups: &[&[&str]]) -> Result<()> {
        if let Some(extra) = self.pos.get(words) {
            return Err(format!("'{extra}' is not expected here; run lightbeam --help").into());
        }
        let mut bad: Vec<_> = self.opt.keys().filter(|k| !groups.iter().any(|g| g.contains(&k.as_str()))).collect();
        bad.sort();
        match bad.first() {
            Some(k) => Err(format!("'{}' does not use --{k}; run lightbeam --help", self.pos[..words.min(self.pos.len())].join(" ")).into()),
            None => Ok(()),
        }
    }

    /// A number that must be more than zero.
    fn above_zero(&self, k: &str, default: f64) -> Result<f64> {
        let v: f64 = self.num(k, default)?;
        if v > 0.0 && v.is_finite() { Ok(v) } else { Err(format!("--{k} must be more than zero").into()) }
    }

    fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> Result<T> {
        match self.opt.get(k) {
            Some(v) => v.parse().map_err(|_| format!("--{k} {v}: not a valid number").into()),
            None => Ok(default),
        }
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let a = Args::parse()?;
    match a.pos.first().map(String::as_str) {
        Some("casing") => casing(&a),
        Some("template") => template(&a),
        Some("plan") => plan_job(&a),
        Some("board") => board(&a),
        Some("red") => red(&a),
        Some("flat") => flat_job(&a, 0),
        Some("grid") => grid_job(&a, 0),
        Some("fire") => match a.pos.get(1).map(String::as_str) {
            Some("flat") => flat_job(&a, 1),
            Some("grid") => grid_job(&a, 1),
            _ => Err("use 'fire flat art.svg' or 'fire grid'".into()),
        },
        None | Some("help") => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command '{other}'; run lightbeam --help").into()),
    }
}

fn object(a: &Args) -> Result<Profile> {
    if a.opt.contains_key("model") && a.opt.contains_key("measured") {
        return Err("use --model or --measured, not both".into());
    }
    if a.opt.contains_key("scale") && !a.opt.contains_key("model") {
        return Err("--scale only applies to --model".into());
    }
    if let Some(m) = a.opt.get("model") {
        let path = Path::new(m);
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
        let got = mesh::to_profile(name, &mesh::load(path)?, a.num("scale", 1.0)?)?;
        println!("Imported {m}: {:.2} mm long, out of round by up to {:.3} mm", got.profile.length(), got.out_of_round);
        if got.out_of_round > 0.15 {
            println!("  Warning: this object is not round enough for a turned outline to describe it well");
        }
        return Ok(got.profile);
    }
    if let Some(m) = a.opt.get("measured") {
        let v: Vec<f64> = m.split(',').map(|x| x.trim().parse()).collect::<std::result::Result<_, _>>()
            .map_err(|_| "--measured needs four numbers, like 20.35,18.10,14.15,99.1")?;
        let [b, s, n, l] = v[..] else { return Err("--measured needs base,shoulder,neck,length".into()) };
        return Profile::bmg50_measured(b, s, n, l);
    }
    Ok(Profile::bmg50())
}

fn wrap_for(a: &Args, p: &Profile) -> Result<wrap::Wrap> {
    let fit = match a.opt.get("fit").map(String::as_str) {
        None | Some("proportional") => wrap::Fit::Proportional,
        Some("true-length") => wrap::Fit::TrueLength,
        Some(x) => return Err(format!("--fit {x}: use proportional or true-length").into()),
    };
    // The casing keeps clear of its extractor groove and mouth; a model is used end to end.
    let (from, to) = if a.opt.contains_key("model") {
        let edge = 0.01 * p.length();
        (edge, p.length() - edge)
    } else {
        (8.0, p.length() - 2.3)
    };
    wrap::Wrap::new(p, a.num("from", from)?, a.num("to", to)?, fit)
}

fn casing(a: &Args) -> Result<()> {
    a.only(1, &[OBJECT, ZONE])?;
    let p = object(a)?;
    println!("{}, {:.2} mm long\n", p.name, p.length());
    println!("  from head   diameter   around");
    for (z, r) in p.points() {
        println!("  {z:8.2}   {:8.2}   {:6.2}", r * 2.0, r * std::f64::consts::TAU);
    }
    let w = wrap_for(a, &p)?;
    let (pw, ph) = w.page();
    println!("\nArtwork zone {:.1} to {:.1} mm. Flat page {pw:.2} x {ph:.2} mm.", w.z0, w.z1);
    let (lo, hi) = p.radius_range(w.z0, w.z1);
    println!("Artwork shrinks to {:.0}% of page size at the narrowest point.", lo / p.radius(w.z0) * 100.0);
    println!("Surface height changes by {:.2} mm across the zone.", hi - lo);
    Ok(())
}

fn template(a: &Args) -> Result<()> {
    a.only(1, &[OBJECT, ZONE, &["out"]])?;
    let p = object(a)?;
    let w = wrap_for(a, &p)?;
    let out = a.opt.get("out").ok_or("template needs --out file.svg")?;
    std::fs::write(out, preview::template(&p, &w))?;
    let (pw, ph) = w.page();
    println!("Wrote {out}: {pw:.2} x {ph:.2} mm. Top edge meets bottom edge around the case.");
    Ok(())
}

fn plan_job(a: &Args) -> Result<()> {
    a.only(2, &[OBJECT, ZONE, JOB])?;
    let file = a.pos.get(1).ok_or("plan needs an SVG file")?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let p = object(a)?;
    let w = wrap_for(a, &p)?;
    let (pw, ph) = w.page();
    let d = plan::Recipe::default();
    let recipe = plan::Recipe {
        spot: a.num("spot", d.spot)?,
        spacing: a.num("spacing", d.spacing)?,
        strip: a.num("strip", d.strip)?,
        focus_range: a.num("focus-range", d.focus_range)?,
        passes: a.num("passes", d.passes)?,
    };
    let m = plan::Machine::default();
    let machine = plan::Machine {
        beam_pivot: a.num("pivot", m.beam_pivot)?,
        field: a.num("field", m.field)?,
        steps_per_turn: a.num("steps", m.steps_per_turn)?,
    };

    let (aw, ah) = art::size(&text)?;
    let unit = ah / ph;
    let art = art::load(&text, recipe.spot * 1.5 * unit, 0.005 * unit)?;
    let stretch = (pw / ph) / (aw / ah);
    println!("Artwork   {} filled shapes, {} traced lines", art.regions.len(), art.lines.len());
    if (stretch - 1.0).abs() > 0.005 {
        println!("          Warning: page shape differs from the template, so it is stretched {:+.1}% lengthwise", (stretch - 1.0) * 100.0);
    }
    let wrapped = w.apply(&art);
    let s = wrapped.seam();
    if s.is_clean() {
        println!("Seam      closes");
    } else {
        println!("Seam      DOES NOT CLOSE: {:.2} mm of fill mismatch, lines jump up to {:.2} mm, {} loose ends", s.filled_mismatch, s.line_jump, s.loose_ends);
    }

    let job = plan::Plan::new(&p, &w, &wrapped, machine, recipe)?;
    for (i, z) in job.zones.iter().enumerate() {
        println!("Zone {}    {:.1} to {:.1} mm from head, {} strips per turn, focus {:.2} mm above the axis", i + 1, z.z0, z.z1, z.strips, z.focus);
    }
    for w2 in job.zones.windows(2) {
        let d = w2[0].focus - w2[1].focus;
        println!("          Between zones, {} {:.2} mm", if d >= 0.0 { "lower the lens" } else { "raise the lens" }, d.abs());
    }
    if a.opt.contains_key("depth") {
        let depth = a.above_zero("depth", 0.0)?;
        if p.walls.is_empty() {
            println!("Depth     not checked: the wall thickness of an imported model is unknown");
        }
        for (z0, z1, wall) in p.walls.iter().filter(|x| x.0 < w.z1 && x.1 > w.z0) {
            println!("Depth     {depth} mm is {:.0}% of the {wall} mm wall from {z0:.1} to {z1:.1} mm{}", depth / wall * 100.0,
                if depth > wall * 0.33 { "  WARNING: risks denting or breaking through" } else { "" });
        }
    }

    let exact = sim::Sim::new(&job, sim::Reality::default()).run();
    let checked = job.recipe.passes.min(4);
    println!("\nSimulated {} beam positions over {checked} pass(es): {} missed", exact.points, exact.misses);
    println!("  landing error {:.4} mm, strip joins {:.4} mm", exact.max_error, exact.max_join);
    println!("  focus within {:.2} mm, steepest beam angle {:.0} degrees", exact.max_defocus, exact.max_incidence.to_degrees());
    println!("  reach {:.1} mm from lens centre", exact.max_reach);
    if exact.max_reach > job.machine.field / 2.0 {
        return Err("the job reaches past the edge of the lens field".into());
    }
    let length = exact.mark_length / checked as f64 * job.recipe.passes as f64 / 1000.0;
    print!("  {length:.1} m of beam path in total");
    if a.opt.contains_key("speed") {
        let speed = a.above_zero("speed", 0.0)?;
        print!(", {:.0} min beam-on at {speed} mm/s, before jumps and rotary moves", length * 1000.0 / speed / 60.0);
    }
    println!("\n\nIf the setup is off                      worst landing   worst join");
    let spt = job.machine.steps_per_turn as f64;
    let cases = [
        ("case 0.1 mm wider than measured", sim::Reality { diameter_error: 0.1, ..Default::default() }),
        ("rotary 0.1 mm to one side", sim::Reality { off_centre: 0.1, ..Default::default() }),
        ("rotary 0.5 mm to one side", sim::Reality { off_centre: 0.5, ..Default::default() }),
        ("lens 0.5 mm too low", sim::Reality { height_error: 0.5, ..Default::default() }),
        ("case wobbles 0.1 mm in the chuck", sim::Reality { runout: 0.1, ..Default::default() }),
        ("rotary steps wrong by 1%", sim::Reality { steps_per_turn: Some(spt * 1.01), ..Default::default() }),
        ("beam pivot 20 mm higher", sim::Reality { beam_pivot: Some(job.machine.beam_pivot + 20.0), ..Default::default() }),
    ];
    for (name, real) in cases {
        let (sim, mut r) = (sim::Sim::new(&job, real), sim::Report::default());
        for zone in 0..job.zones.len() {
            sim.check_strips(zone, &job.pass(zone, 0), &mut r);
            sim.check_joins(zone, 0, &mut r);
        }
        let missed = if r.misses > 0 { format!("   {} missed", r.misses) } else { String::new() };
        println!("  {name:<38} {:>8.3} mm  {:>8.3} mm{missed}", r.max_error, r.max_join);
    }
    if job.recipe.passes > 1 {
        println!("  These are for the first pass. A wrong step count drifts further on every pass.");
    }
    if let Some(out) = a.opt.get("out") {
        std::fs::write(out, preview::svg(&job, &sim::Reality::default()))?;
        println!("\nWrote {out}");
    }
    Ok(())
}

/// `--area 53.98x85.6`
fn area(a: &Args) -> Result<Option<(f64, f64)>> {
    let Some(t) = a.opt.get("area") else { return Ok(None) };
    match t.split_once('x').map(|(w, h)| (w.trim().parse::<f64>(), h.trim().parse::<f64>())) {
        Some((Ok(w), Ok(h))) if w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() => Ok(Some((w, h))),
        _ => Err(format!("--area {t}: use width x height in mm, like 53.98x85.6").into()),
    }
}

/// The file ComMarker supplies for the 150 mm lens. Used without asking if it is in this folder.
const LENS_FILE: &str = "jcz150.cor";

fn lens(a: &Args) -> Result<Option<lightbeam_board::lens::Lens>> {
    let file = match a.opt.get("lens") {
        Some(f) => f.as_str(),
        None if Path::new(LENS_FILE).exists() => LENS_FILE,
        None => {
            println!("Warning: no lens correction. Shapes far from the centre can be off by several mm; use --lens file.cor");
            return Ok(None);
        }
    };
    let lens = lightbeam_board::lens::Lens::load(Path::new(file))?;
    let k = lens.units_per_mm;
    println!("Lens correction from {file}: {k:.1} mirror units per mm, moves points by up to {:.1} mm", lens.largest() as f64 / k);
    Ok(Some(lens))
}

/// `word` is where 'flat' sits: 1 after 'fire'.
fn flat_job(a: &Args, word: usize) -> Result<()> {
    a.only(word + 2, &[FLAT])?;
    let file = a.pos.get(word + 1).ok_or("flat needs an SVG file")?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let m = flat::material(a.opt.get("on").map_or("color-card", String::as_str))?;
    let d = m.recipe;
    let recipe = flat::Recipe {
        speed: a.num("speed", d.speed)?,
        power: a.num("power", d.power)?,
        khz: a.num("khz", d.khz)?,
        ns: a.num("ns", d.ns)?,
        pitch: a.num("pitch", d.pitch)?,
        passes: a.num("passes", d.passes)?,
        turn: a.num("turn", d.turn)?,
        clean_every: a.num("clean-every", d.clean_every)?,
    };
    let tone = match a.opt.get("tone").map(String::as_str) {
        None => m.tone,
        Some("dots") => flat::Tone::Dots,
        Some("solid") => flat::Tone::Solid,
        Some(x) => return Err(format!("--tone {x}: use dots or solid").into()),
    };
    let mark = match a.opt.get("mark").map(String::as_str) {
        None => m.mark,
        Some("dark") => flat::Mark::Dark,
        Some("light") => flat::Mark::Light,
        Some(x) => return Err(format!("--mark {x}: use dark or light").into()),
    };
    let area = area(a)?;
    let mut page = flat::Page::new(&text, Path::new(file).parent(), &flat::Fonts::system())?;
    if area.is_none() && m.name != "brass" {
        page = page.crop_to_card();
    }
    if page.cropped() {
        println!("Note: this file shows a card on a page, so only the card is used. Give --area to use the whole page");
    }
    let own = page.size();
    let size = area.unwrap_or(if m.name == "brass" {
        own
    } else if own.0 > own.1 {
        (flat::CARD.1, flat::CARD.0)
    } else {
        flat::CARD
    });
    let spot = a.num("spot", m.spot)?;
    let job = flat::plan(&page, size, recipe, tone, mark, spot)?;
    println!("{:.2} x {:.2} mm on {}, {}", size.0, size.1, m.name, describe(&recipe));
    let fill = (size.0 / own.0) / (size.1 / own.1);
    if (fill - 1.0).abs() > 0.005 {
        let k = flat::fit(own, size);
        println!("  The artwork has another shape, so it is centred at {:.2} x {:.2} mm with bare edges", own.0 * k, own.1 * k);
    }
    finish(a, &job, &m, spot, word == 1)
}

fn grid_job(a: &Args, word: usize) -> Result<()> {
    a.only(word + 1, &[GRID])?;
    let m = flat::material(a.opt.get("on").map_or("brass", String::as_str))?;
    let grid = flat::test_grid(m);
    let spot = a.num("spot", m.spot)?;
    let only = a.opt.get("only").map(String::as_str);
    let job = grid.plan(only, &flat::Fonts::system(), spot)?;
    println!("Test grid for {}, {:.1} x {:.1} mm, squares {} mm", m.name, grid.size.0, grid.size.1, grid.cell);
    match grid.cells.iter().find(|c| only.is_some_and(|n| c.name.eq_ignore_ascii_case(n))) {
        Some(c) => println!("  {}: {}", c.name, describe(&c.recipe)),
        None => {
            println!("  Every square starts from {}", describe(&m.recipe));
            for (i, c) in grid.columns.iter().enumerate() {
                println!("  {}  {c}", (b'A' + i as u8) as char);
            }
            for (i, r) in grid.rows.iter().enumerate() {
                println!("  {}  {r}", i + 1);
            }
        }
    }
    finish(a, &job, &m, spot, word == 1)
}

fn describe(r: &flat::Recipe) -> String {
    let passes = if r.passes == 1 { "1 pass".into() } else { format!("{} passes", r.passes) };
    format!("{} mm/s, {}% power, {} kHz, {} ns, lines {} mm apart, {passes}", r.speed, r.power, r.khz, r.ns, r.pitch)
}

fn clock(s: f64) -> String {
    let s = s.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Report on a flat job, save its preview, and engrave it if asked and confirmed.
fn finish(a: &Args, job: &flat::Job, m: &flat::Material, spot: f64, fire: bool) -> Result<()> {
    use lightbeam_board::fire::{engrave, seconds, Settings, Step};
    use std::io::{IsTerminal, Write};
    use std::sync::atomic::{AtomicBool, Ordering};

    let d = Settings::default();
    let lens = lens(a)?;
    let s = Settings {
        units_per_mm: a.num("scale-red", lens.as_ref().map_or(d.units_per_mm, |l| l.units_per_mm))?,
        on_delay: a.num("on-delay", d.on_delay)?,
        off_delay: a.num("off-delay", d.off_delay)?,
        lens,
        ..d
    };
    let steps: Vec<Step> = job
        .layers
        .iter()
        .map(|l| Step { speed: l.recipe.speed, power: l.recipe.power, khz: l.recipe.khz, ns: l.recipe.ns, runs: l.runs.clone() })
        .collect();
    let time = seconds(&steps, &s)?;
    println!("  {} lines over {} pass(es), about {} min:s (an estimate, not yet timed on the laser)",
        steps.iter().map(|t| t.runs.len()).sum::<usize>(), steps.len(), clock(time));
    let mut low: Vec<_> = job.layers.iter().filter_map(|l| l.recipe.below_full_power().map(|k| (l.recipe.ns, l.recipe.khz, k))).collect();
    low.dedup();
    for (ns, khz, k) in low.iter().take(3) {
        println!("  Note: at {ns} ns the laser needs {k} kHz for full power, so {khz} kHz gives less than the percentage says");
    }
    if let Some(out) = a.opt.get("out") {
        std::fs::write(out, flat::preview(job, spot, m.colours)?)?;
        println!("Wrote {out}");
    }
    if !fire {
        return Ok(());
    }
    if s.lens.is_none() {
        return Err(format!("engraving needs the lens file, or marks land in the wrong place; put {LENS_FILE} in this folder or use --lens file.cor").into());
    }

    if !std::io::stdin().is_terminal() {
        return Err("firing has to be confirmed by a person at a terminal".into());
    }
    println!("\nThis FIRES THE ENGRAVING LASER for about {} min:s. Ctrl-C stops it.", clock(time));
    print!("Glasses on, piece in place and in focus? Type fire to start: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if answer.trim() != "fire" {
        println!("Not started.");
        return Ok(());
    }
    let stopped = std::sync::Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;
    let mut shown = 0;
    let took = engrave(&steps, &s, || stopped.load(Ordering::Relaxed), |t, total| {
        if t as u64 > shown {
            shown = t as u64;
            print!("\r  {} of about {}   ", clock(t), clock(total));
            let _ = std::io::stdout().flush();
        }
    });
    println!();
    println!("Done in {:.1} s; {time:.1} s was expected. The beam is off.", took?);
    Ok(())
}

fn red(a: &Args) -> Result<()> {
    use lightbeam_board::red::{time, trace, Burst, Facing, Method, Settings};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let kind = a.pos.get(1).map(String::as_str);
    match kind {
        Some("square") => a.only(2, &[RED, &["size"]])?,
        Some("casing") => a.only(2, &[RED, OBJECT])?,
        Some("area") => a.only(2, &[RED, &["area"]])?,
        Some("timing") => a.only(2, &[&["scale-red"]])?,
        _ => return Err("use 'red square', 'red area', 'red casing' or 'red timing'".into()),
    }
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;

    if kind == Some("timing") {
        let bursts = [(100.0, 1.0, 1), (100.0, 1.0, 3), (1000.0, 1.0, 1), (1000.0, 1.0, 6), (1000.0, 40.0, 1), (4000.0, 40.0, 1)]
            .map(|(speed, step, lists)| Burst { speed, step, lists });
        let units = a.num("scale-red", Settings::default().units_per_mm)?;
        let mut finished = 0;
        time(&bursts, units, || stopped.load(Ordering::Relaxed), |b, t| {
            println!("{} mm/s, {} mm steps, {} lists: expected {:.3} s", b.speed, b.step, b.lists, t.expected);
            let idle = t.idle_after.map_or("time not seen".into(), |s| format!("after {s:.3} s"));
            println!("  idle {idle}, last position change at {:.3} s, status {:04x}", t.moved_until, t.last_status);
            println!("  handed over at {:.3?}", t.handed_over);
            let n = t.positions.len();
            println!("  {n} position replies, the first and last few:");
            for (_, (at, w)) in t.positions.iter().enumerate().filter(|(i, _)| *i < 4 || i + 4 >= n) {
                println!("  {at:.3} s  {:04x} {:04x} {:04x} {:04x}", w[0], w[1], w[2], w[3]);
            }
            finished += 1;
        })?;
        println!("{finished} of {} bursts done.", bursts.len());
        println!("The board stopped and accepted the light-off command.");
        return Ok(());
    }
    let shapes = match kind {
        Some("square") => {
            let size = a.above_zero("size", 50.0)?;
            let h = size / 2.0;
            println!("A {size} mm square. From the centre, a long line to the right and a half-length one away from you.");
            vec![vec![(-h, -h), (h, -h), (h, h), (-h, h), (-h, -h)], vec![(0.0, 0.0), (h, 0.0)], vec![(0.0, 0.0), (0.0, h / 2.0)]]
        }
        Some("area") => {
            let (w, h) = area(a)?.unwrap_or(flat::CARD);
            let kind = if flat::corner((w, h)) > 0.0 { "card" } else { "rectangle" };
            println!("A {kind} {w} mm wide and {h} mm away from you, around the lens centre.");
            vec![flat::outline((w, h))]
        }
        _ => {
            let p = object(a)?;
            let mid = p.length() / 2.0;
            let side = |f: f64| p.points().iter().map(move |q| (q.0 - mid, q.1 * f));
            let mut edge: Vec<_> = side(1.0).chain(side(-1.0).collect::<Vec<_>>().into_iter().rev()).collect();
            edge.push(edge[0]);
            println!("{} outline, {:.1} mm long, head to the left.", p.name, p.length());
            vec![edge]
        }
    };
    let d = Settings::default();
    let lens = lens(a)?;
    let s = Settings {
        units_per_mm: a.num("scale-red", lens.as_ref().map_or(d.units_per_mm, |l| l.units_per_mm))?,
        method: match a.opt.get("method").map(String::as_str) {
            None | Some("list") => Method::List,
            Some("direct") => Method::Direct,
            Some(x) => return Err(format!("--method {x}: use list or direct").into()),
        },
        speed: a.num("speed-red", d.speed)?,
        lens,
        facing: match a.opt.get("facing").map(String::as_str) {
            None => d.facing,
            Some("raw") => Facing::Raw,
            Some("away-left") => Facing::AwayLeft,
            Some("away-right") => Facing::AwayRight,
            Some(x) => return Err(format!("--facing {x}: use raw, away-left or away-right").into()),
        },
    };
    let seconds: f64 = a.num("seconds", 30.0)?;
    if !(seconds > 0.0 && seconds <= 600.0) {
        return Err("--seconds must be between 0 and 600".into());
    }
    println!("Red light for {seconds} s at {} mm/s using the {:?} method. Ctrl-C stops it.", s.speed, s.method);
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    let (_, t) = trace(&shapes, &s, || stopped.load(Ordering::Relaxed) || Instant::now() >= until)?;
    println!("Queued {} laps in {} lists. The board stores them ahead, so most may not have been drawn.", t.loops, t.lists);
    println!("Board status {:04x} before, {:04x} after. The board stopped and accepted the light-off command.", t.first_status, t.last_status);
    Ok(())
}

fn board(a: &Args) -> Result<()> {
    a.only(1, &[])?;
    let found = lightbeam_board::find()?;
    if found.is_empty() {
        println!("No BJJCZ board found (USB vendor 9588). Check that the laser is on and plugged in.");
        println!("If LightBurn can see it, the board is a different type.");
        return Ok(());
    }
    for f in &found {
        println!("Found {:04x}:{:04x}, release {:04x}, maker {}, name {}", f.vendor, f.product, f.release,
            f.manufacturer.as_deref().unwrap_or("not given"), f.name.as_deref().unwrap_or("not given"));
        if f.product == lightbeam_board::BOARD_WITHOUT_FIRMWARE {
            println!("  This board is waiting for its firmware, which means it is a clone type.");
        }
    }
    if !found.iter().any(|f| f.product == lightbeam_board::BOARD) {
        return Ok(());
    }
    let (_, answers) = lightbeam_board::ask()?;
    for x in answers {
        match x.words {
            Ok(w) => println!("  {:<14} {:04x} {:04x} {:04x} {:04x}", format!("{:?}", x.query), w[0], w[1], w[2], w[3]),
            Err(e) => println!("  {:<14} {e}", format!("{:?}", x.query)),
        }
    }
    println!("Nothing was moved, lit or fired.");
    Ok(())
}
