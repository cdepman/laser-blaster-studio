import CLightBeam
import SwiftUI

/// What only the real machine can tell. Nil is not measured yet, and there is no default that looks like a measurement.
struct RotarySetup: Codable, Equatable {
    var stepsPerTurn: Int?
    /// A line of red light came back onto a mark: with how many steps per turn, and after how many turns.
    var looped: Loop?
    /// It turns the other way than the plan does.
    var isReversed: Bool?
    var pivot: Double?
    /// The case, by calipers, mm.
    var base: Double?, shoulder: Double?, neck: Double?, length: Double?
    /// How each was measured, in words, and when.
    var notes: [String: Note]?
    /// What was sent and what the board answered, in the last session that turned the rotary.
    var log: [String]?

    struct Note: Codable, Equatable { var date: Date, how: String }
    enum Part: String, CaseIterable { case steps, loop, way, pivot, size }

    mutating func note(_ p: Part, _ how: String?) {
        var n = notes ?? [:]
        n[p.rawValue] = how.map { Note(date: Date(), how: $0) }
        notes = n.isEmpty ? nil : n
    }

    /// Another number means another rotary, or other switches on its driver. What was checked with the old one goes.
    mutating func setSteps(_ n: Int?, _ how: String) {
        guard n != stepsPerTurn else { if n != nil { note(.steps, how) }; return }
        (stepsPerTurn, looped, isReversed) = (n, nil, nil)
        note(.steps, n == nil ? nil : how); note(.loop, nil); note(.way, nil)
    }

    mutating func set(_ p: Part, _ k: WritableKeyPath<Self, Double?>, _ v: Double?, _ how: String = "Typed in by hand.") {
        self[keyPath: k] = v
        note(p, v == nil && (p == .pivot || [base, shoulder, neck, length].allSatisfy { $0 == nil }) ? nil : how)
    }

    struct Loop: Codable, Equatable { var steps: Int, turns: Int }

    var raw: LbRotary {
        LbRotary(pivot: pivot ?? 0, base: base ?? 0, shoulder: shoulder ?? 0, neck: neck ?? 0, length: length ?? 0, steps: UInt32(clamping: stepsPerTurn ?? 0),
                looped_steps: UInt32(clamping: looped?.steps ?? 0), looped_turns: UInt32(clamping: looped?.turns ?? 0), way: isReversed.map { $0 ? -1 : 1 } ?? 0)
    }
}

extension RotarySetup {
    func has(_ p: Part) -> Bool {
        switch p {
        case .steps: stepsPerTurn != nil
        case .loop: looped != nil && looped?.steps == stepsPerTurn
        case .way: isReversed != nil
        case .pivot: pivot != nil
        case .size: [base, shoulder, neck, length].allSatisfy { $0 != nil }
        }
    }
}

/// The four sizes of a case.
struct CaseFields: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        let s = model.rotary, by = "By calipers."
        MeasuredField(name: "Across, near the head", unit: "mm", value: s.base, typed: 19.42...21.42) { model.rotary.set(.size, \.base, $0, by) }
        MeasuredField(name: "Across, before the shoulder", unit: "mm", value: s.shoulder, typed: 17.14...19.14) { model.rotary.set(.size, \.shoulder, $0, by) }
        MeasuredField(name: "Across the neck", unit: "mm", value: s.neck, typed: 13.22...15.22) { model.rotary.set(.size, \.neck, $0, by) }
        MeasuredField(name: "Length", unit: "mm", value: s.length, typed: 98.31...100.31) { model.rotary.set(.size, \.length, $0, by) }
    }
}

/// A whole job on the rotary, to watch. It is not a `Job`, and the laser only takes those.
final class CasingRun: @unchecked Sendable {
    private let raw: OpaquePointer
    let seconds: Double
    let passes: Int, turns: Int
    let missing: Missing
    let cleaning: Int
    let stages: [LbStage]
    let stops: [LbHalt]
    /// With a guess for the stops.
    let withStops: Double

    struct Missing: OptionSet {
        let rawValue: UInt32
        static let steps = Missing(rawValue: 1), loop = Missing(rawValue: 2), way = Missing(rawValue: 4), pivot = Missing(rawValue: 8), size = Missing(rawValue: 16)
        static let each = [steps, loop, way, pivot, size]
        var count: Int { rawValue.nonzeroBitCount }
    }

    init(_ art: CasingArt, _ setup: RotarySetup, passes: Int, cleaning: Int) throws {
        var error: UnsafeMutablePointer<CChar>?, layout = LbLayout(art.layout), setup = setup.raw
        let made = art.svg.withUnsafeBytes { lb_run_new($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &layout, &setup, UInt32(clamping: passes), UInt32(clamping: cleaning), &error) }
        guard let raw = made else { throw EngineError(taking: error) }
        self.raw = raw
        let i = lb_run_info(raw)
        (seconds, self.passes, turns, missing) = (i.seconds, Int(i.passes), Int(i.turns), Missing(rawValue: i.missing))
        (self.cleaning, withStops) = (cleaning, i.seconds + Double(i.stop_count) * i.stop)
        stops = (0..<i.stop_count).compactMap { n in var s = LbHalt(); return lb_run_halt(raw, n, &s) ? s : nil }
        stages = (0..<i.stage_count).compactMap { n in var s = LbStage(); return lb_run_stage(raw, n, &s) ? s : nil }
    }

    deinit { lb_run_free(raw) }

    func moment(at t: Double) -> LbMoment { var m = LbMoment(); lb_run_at(raw, t, &m); return m }
    func passes(at m: LbMoment, z: Double, turn: Double) -> Int { withUnsafePointer(to: m) { Int(lb_run_passes(raw, $0, z, turn)) } }

    /// Stops to clean the case during a part.
    func cleans(_ i: Int) -> Int { stops.filter { $0.zone == i && $0.lower == 0 }.count }
    func name(_ i: Int) -> String { stages.count == 1 || i == 0 ? "Body" : "Shoulder and neck" }
}

/// Plays a run on the solid case. It stops where the real one will wait for a person.
@MainActor
final class RunPlayer: ObservableObject {
    @Published private(set) var run: CasingRun?
    @Published private(set) var problem: String?
    @Published private(set) var time = 0.0
    @Published private(set) var isPlaying = false
    /// Waiting for the lens to be moved, or the case to be cleaned.
    @Published private(set) var isStopped = false
    @Published var speed = 20.0
    private var timer: Timer?, last = Date()
    private weak var stage: CasingStage?

    func load(_ r: Result<CasingRun, Error>?, on s: CasingStage) {
        pause()
        (stage, isStopped) = (s, false)
        switch r {
        case .success(let new): (run, problem) = (new, nil); time = 0
        case .failure(let e): (run, problem) = (nil, Model.sentence(e.localizedDescription))
        case nil: (run, problem) = (nil, nil)
        }
        draw()
    }

    func toggle() {
        guard let run else { return }
        if isPlaying { return pause() }
        if time >= run.seconds { time = 0 }
        (isStopped, isPlaying, last) = (false, true, Date())
        stage?.isFollowing = true
        let t = Timer(timeInterval: 1 / 30, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func pause() { timer?.invalidate(); timer = nil; isPlaying = false }

    /// Goes to a time by hand.
    func go(to t: Double) { pause(); isStopped = false; stage?.isFollowing = true; time = min(max(t, 0), run?.seconds ?? 0); draw() }

    func step(_ seconds: Double) {
        guard let run else { return }
        let next = time + seconds * speed
        if let s = run.stops.first(where: { time < $0.at && next >= $0.at }) {
            time = s.at
            isStopped = true
            pause()
        } else {
            time = min(next, run.seconds)
            if time >= run.seconds { pause() }
        }
        draw()
    }

    private func tick() { let now = Date(); step(min(0.1, now.timeIntervalSince(last))); last = now }
    private func draw() { stage?.show(run, at: run?.moment(at: time)) }

    var status: String {
        guard let run else { return "" }
        if isStopped, let s = run.stops.first(where: { $0.at == time }) {
            return s.lower > 0 ? "Stopped. Lower the lens \(Self.mm(s.lower)) by hand." : "Stopped. Clean the case where it is, without turning it."
        }
        if time <= 0 { return "Ready to play" }
        if time >= run.seconds { return "Done" }
        let m = run.moment(at: time), zone = Int(m.zone)
        return "\(run.name(zone)): pass \(m.pass + 1) of \(run.passes), strip \(m.strip + 1) of \(run.stages[zone].strips)"
    }

    static func mm(_ v: Double) -> String { String(format: "%.2f mm", v) }
}

/// The practice run, under the solid case.
struct RunPane: View {
    @ObservedObject var player: RunPlayer

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let run = player.run {
                HStack(spacing: 12) {
                    Button { player.toggle() } label: {
                        Image(systemName: player.isPlaying ? "pause.fill" : "play.fill").frame(width: 18, height: 18)
                    }
                    .accessibilityLabel(player.isPlaying ? "Pause the practice run" : "Play the practice run")
                    .help("Only a drawing: the laser and the rotary stay still.")
                    Slider(value: Binding { player.time / max(run.seconds, 0.1) } set: { player.go(to: $0 * run.seconds) }) { Text("Time") }.labelsHidden()
                    Text("\(clock(player.time)) of \(clock(run.seconds))").monospacedDigit().frame(minWidth: 100, alignment: .trailing)
                    Picker("Speed", selection: $player.speed) {
                        Text("Real time").tag(1.0)
                        Text("5 times faster").tag(5.0)
                        Text("20 times faster").tag(20.0)
                    }
                    .labelsHidden().fixedSize()
                }
                .controlSize(.large)
                HStack(spacing: 12) {
                    Text(player.status).font(.title3.weight(.semibold)).monospacedDigit().fixedSize(horizontal: false, vertical: true)
                    if player.isStopped { Button("Go on") { player.toggle() }.controlSize(.large).fixedSize() }
                }
                Divider()
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(run.stages.enumerated()), id: \.offset) { i, s in
                        if i > 0 { row("hand.raised.fill", "Stop: lower the lens \(RunPlayer.mm(s.lower))", "by hand") }
                        row(player.time >= s.end ? "checkmark.circle.fill" : player.time > s.start ? "circle.lefthalf.filled" : "circle", "\(run.name(i)), \(run.passes) \(run.passes == 1 ? "pass" : "passes")", Self.minutes(s.end - s.start))
                        if run.cleans(i) > 0 { row("hand.raised.fill", "Stops to clean, every \(run.cleaning == 1 ? "pass" : "\(run.cleaning) passes")", "\(run.cleans(i)) \(run.cleans(i) == 1 ? "time" : "times")") }
                    }
                    Text("In all \(Self.minutes(run.withStops))\(run.stops.isEmpty ? "" : run.stops.count == 1 ? ", with a minute for the stop" : ", with a minute for each of the \(run.stops.count) stops"). The times are estimates.").foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            } else if let p = player.problem {
                Label(p, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
            } else {
                ProgressView("Planning the run").frame(maxWidth: .infinity)
            }
        }
        .frame(maxWidth: 640, maxHeight: 330, alignment: .topLeading)
    }

    private func row(_ mark: String, _ name: String, _ time: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: mark).frame(width: 20).accessibilityHidden(true)
            Text(name)
            Spacer()
            Text(time).monospacedDigit().foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    static func minutes(_ s: Double) -> String { s < 90 ? "about \(Int(s.rounded())) seconds" : "about \(Int((s / 60).rounded())) minutes" }
}

/// Passes, and what has to be measured before a case can be engraved.
struct RotaryChoices: View {
    @EnvironmentObject private var model: Model
    @State private var isOpen = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Rotary").font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
            NumberField(name: "Passes", unit: "", value: Double(model.passes), typed: 1...100, whole: true) { model.setPasses(Int($0)) }
            Text("More passes cut deeper. How deep isn't known until a test on brass.").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            NumberField(name: "Passes between cleanings", unit: "", value: Double(model.cleaning), typed: 0...100, whole: true) { model.setCleaning(Int($0)) }
            Text(model.cleaning == 0 ? "It won't stop for cleaning." : model.cleaning >= model.passes ? "With \(model.passes) \(model.passes == 1 ? "pass" : "passes") there is no stop for it. 0 is never." : "It stops for you to clean the case. 0 is never.").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            DisclosureGroup(isExpanded: $isOpen) {
                VStack(alignment: .leading, spacing: 16) {
                    Button("Measure the rotary") { model.isMeasuring = true }.controlSize(.large)
                    part("Steps in one turn", .steps, s.stepsPerTurn != nil, "Trace a red line along the case, put a mark on it, and turn the rotary once. Where the mark stops gives the number.") {
                        MeasuredField(name: "Steps", unit: "", value: s.stepsPerTurn.map(Double.init), typed: 200...1_000_000, whole: true) { v in model.rotary.setSteps(v.map { Int($0) }, "Typed in by hand.") }
                    }
                    part("Comes back to the same line", .loop, looped, "After as many turns as a whole job has, the mark must stop on the red line again. One step too many in each turn would add up.") {
                        EmptyView()
                    }
                    part("Which way it turns", .way, s.isReversed != nil, "Look down at the case from above with its head on your left, as the practice run shows it.") {
                        Picker("Which way it turns", selection: Binding { s.isReversed } set: { model.rotary.isReversed = $0; model.rotary.note(.way, $0 == nil ? nil : "Chosen by hand.") }) {
                            Text("Not measured").tag(Bool?.none)
                            Text("Like the practice run").tag(Bool?.some(false))
                            Text("The other way").tag(Bool?.some(true))
                        }
                        .labelsHidden()
                    }
                    part("Beam pivot", .pivot, s.pivot != nil, "Trace one red shape on the bed, and again on a block 20 mm thick or more. It gets smaller there, and by how much gives the number.") {
                        MeasuredField(name: "Above the focus", unit: "mm", value: s.pivot, typed: 100...500) { model.rotary.set(.pivot, \.pivot, $0) }
                    }
                    part("The case", .size, sized, "Use calipers. A trace of the outline with the red light then shows if they are right.") {
                        CaseFields()
                    }
                }
                .padding(.top, 12)
            } label: {
                Label(done == 5 ? "All 5 measured" : "\(done) of 5 measured", systemImage: done == 5 ? "checkmark.circle.fill" : "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
            }
            if done < 5 { Text("Casings can't be engraved until all of these are measured. The practice run uses likely numbers for the rest.").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
        }
    }

    private var s: RotarySetup { model.rotary }
    private var sized: Bool { s.has(.size) }
    private var looped: Bool { s.has(.loop) }
    private var done: Int { RotarySetup.Part.allCases.filter(s.has).count }

    private func part(_ name: String, _ p: RotarySetup.Part, _ ok: Bool, _ how: String, @ViewBuilder _ field: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(name).fontWeight(.semibold)
            Label(ok ? "Measured" : "Not measured yet", systemImage: ok ? "checkmark.circle.fill" : "circle.dashed").font(.callout)
            if let n = s.notes?[p.rawValue] { Text("\(n.how) \(n.date.formatted(date: .abbreviated, time: .shortened))").font(.callout).fixedSize(horizontal: false, vertical: true) }
            Text(how).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            field()
        }
        .accessibilityElement(children: .contain)
    }
}

/// A number that may not be known. Empty is not measured, and so is anything that can't be right.
struct MeasuredField: View {
    let name: String, unit: String
    let value: Double?
    let typed: ClosedRange<Double>
    var whole = false
    let set: (Double?) -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .trailing, spacing: 3) {
            HStack(spacing: 6) {
                Text(name).fixedSize(horizontal: false, vertical: true)
                Spacer()
                TextField(name, text: $text, prompt: Text("none")).labelsHidden().textFieldStyle(.roundedBorder).multilineTextAlignment(.trailing).monospacedDigit().frame(width: 74).focused($focused)
                if !unit.isEmpty { Text(unit).foregroundStyle(.secondary).frame(width: 28, alignment: .leading) }
            }
            if !text.isEmpty, Self.read(text, typed, whole) == nil, !focused {
                Label("\(whole ? "A whole number from" : "From") \(Self.shown(typed.lowerBound)) to \(Self.shown(typed.upperBound))", systemImage: "exclamationmark.triangle.fill").font(.callout.weight(.semibold))
            }
        }
        .onAppear { text = value.map(Self.shown) ?? "" }
        .onChange(of: value) { _, v in if !focused { text = v.map(Self.shown) ?? "" } }
        // Only a finished number counts: 128 on the way to 12800 was never measured.
        .onSubmit(finish)
        .onChange(of: focused) { _, on in if !on { finish() } }
        .onDisappear(perform: finish)
    }

    private func finish() { let v = Self.read(text, typed, whole); if v != value { set(v) } }

    static func shown(_ v: Double) -> String { v == v.rounded() ? String(Int(v)) : String(format: "%g", v) }

    static func read(_ text: String, _ typed: ClosedRange<Double>, _ whole: Bool) -> Double? {
        let s = text.trimmingCharacters(in: .whitespaces)
        let big = s.range(of: #"^[1-9]\d{0,2}(,\d{3})+$"#, options: .regularExpression) != nil
        guard let n = Double(s.replacingOccurrences(of: ",", with: big ? "" : ".")), typed.contains(n), !whole || n == n.rounded() else { return nil }
        return n
    }
}
