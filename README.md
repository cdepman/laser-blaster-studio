# Laser Blaster Studio

Design, place and engrave artwork on flat stock and turned objects with a ComMarker B6 MOPA.
macOS only for now. This is the core: geometry, planning, simulation and a
board check, red light tracing, and engraving on flat stock, with a Mac app for cards in
`app/`. Only the app's Hold to engrave button and `lightbeam fire` use the engraving beam.

## Build

Needs Xcode command line tools and Rust (https://rustup.rs).

    cargo build --release
    cargo test --release

## Identify the laser's board

Laser on, USB plugged in, LightBurn closed:

    ./target/release/lightbeam board

It lists the board, then asks for its version, serial number and status. Those
three queries are the only messages it can send.

## Trace with the red light

    ./target/release/lightbeam red square --seconds 30
    ./target/release/lightbeam red casing --seconds 30

This moves the mirrors and switches the red light. It disables the laser first and
has no mark command. If the shape is wrong, try `--method direct`. If the square is
the wrong size, multiply `--scale-red` (416.1) by intended size / measured size.

## Plan a casing

    ./target/release/lightbeam casing
    ./target/release/lightbeam template --out page.svg
    ./target/release/lightbeam plan art/test-pattern.svg --out result.svg --passes 40 --depth 0.15

Draw on the template page. Its top edge meets its bottom edge around the case,
left is the head and right is the mouth. Dark shapes are engraved. A light
shape clears any dark one under it. The `guides` group is ignored, as is anything
less than half opaque. Run `lightbeam --help` for measured casings, STL or OBJ models and
recipe settings.

## Placeholders to replace with real measurements

| Setting | Default | How it gets measured |
| --- | --- | --- |
| Rotary steps per turn | 12800 | A red line and a mark on the case: first after one turn, then after as many as a job has. Owners of the R5 report 3200, 12800 and 64000 |
| Beam pivot height | 210 mm | The same red shape at two heights |
| Focus range | 1.1 mm | Ramp test on brass |
| Spot width | 0.05 mm | Measure a single line on brass |
| Casing size | CIP maximum | Calipers, `--measured` |

## The Mac app

    ./app/build.sh          builds "Laser Blaster Studio.app" here; needs jcz150.cor in this folder

SwiftUI, in `app/`. It links the Rust engine directly (`crates/engine`, header in
`app/Sources/CLightBeam/include`). It fires the laser only while a person holds the engrave
button for 1.5 seconds: there is no command, key or menu for it. Run it or the terminal
commands, not both at once.

The name people see is set in `app/Info.plist`. The code, the `lightbeam` command, the bundle
identifier and the settings folder (Application Support, "LightBeam Studio") keep the first name,
so that saved work carries over.

Text (T, or "Add text") goes over a design without changing its file. It is kept for each design in
Application Support, is always engraved as filled shapes, and is planned again after every change.
"Export SVG with Text" writes a new file with the letters as outlines.

Sounds say what the laser is doing (Settings, Command-comma). The start and the finish are two
recordings in `app/Resources/Sounds`, and the rest are made by `tools/make_sounds.py`. Your own
files for the start and the finish are kept in Application Support.

Designs can go on a .50 BMG casing too. The app wraps them, and plays a practice run on the rotary: every strip, the
stops to clean the case, and the one to lower the lens at the shoulder. What is measured on the machine is kept with the settings, and has no defaults that
look like measurements. The app can't trace or engrave a casing yet.

## Layout

- `app`: the Mac app.
- `crates/engine`: what the app links to, as C functions.

- `crates/core`: outline, model import, wrap, plan, simulator, flat stock. No hardware access.
- `crates/board`: USB. Queries, the red light, and `fire.rs`, which engraves.
  `rotary.rs` turns the R5 with the laser disabled. The app's "Measure the rotary" window uses it, with the red light and never the laser, and only while a button is held. It has only met a pretend board.
- `crates/cli`: the `lightbeam` command.

## Flat stock

    lightbeam flat samples/night-tide-card.svg --out card.png    plan and preview a 53.98 x 85.6 mm card
    lightbeam flat art.svg --on brass --area 40x40 --out x.png   plan for brass sheet
    lightbeam grid --on brass --out grid.png                     test squares: pulse across, passes down
    lightbeam red area --area 64x61                              trace that outline with the red light
    lightbeam fire grid --on brass --only B2                     engrave one square

`fire` is the only terminal command that uses the engraving beam. It asks a person at a terminal to type
`fire`, and Ctrl-C stops it. Work goes to the board in batches of about 4 seconds, so the beam
cannot run on for long if the program or cable dies. The color card laser values are proven on
this machine in LightBurn; the brass and silver ones are published starting points. The
switching delays are untested. Copy ComMarker's `jcz150.cor` into this folder
and every `red` and `fire` command loads it, along with its scale. Without it, points far from
the centre can land several mm off.
