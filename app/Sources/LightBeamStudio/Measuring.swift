import CLightBeam
import SwiftUI

/// Measuring the rotary, one step at a time. It turns only while a button is held, and nothing longer than a tiny move runs
/// until a person has said what that one did.
@MainActor
final class Measuring: ObservableObject {
    enum Step: Equatable {
        case ready, first, firstSeen, way, middle, mark, back, once, whole, done
    }
    enum Crossing { case no, asked, yes }

    @Published private(set) var step = Step.ready
    /// The board is set up, and the red light can be on.
    @Published private(set) var isLive = false
    @Published private(set) var isTurning = false
    /// Steps from where it began.
    @Published private(set) var at = 0
    @Published private(set) var crossing = Crossing.no
    /// Something to say about the last turn or answer.
    @Published private(set) var hint: String?
    @Published private(set) var ending: (title: String, text: String?)?
    /// The same for the line for the beam pivot, which leaves the rotary's count as it was.
    @Published private(set) var rulerEnding: (title: String, text: String?)?
    /// The board stopped answering, and may still be turning it.
    @Published private(set) var isLost = false
    /// Only the line for the beam pivot is lit.
    @Published private(set) var isRuler = false
    /// How often the mark has come back to the line.
    @Published var back = 1
    @Published var turns = 22
    @Published private(set) var found = 0
    private(set) var reversed: Bool?
    /// Where the way began, the mark was drawn, and the check of one turn began.
    private var moveFrom = 0, wayFrom = 0, markAt = 0, onceFrom = 0
    private var desk: Desk?, log: [String] = []
    private weak var model: Model?

    static let first = Int(LB_DESK_FIRST), proven = Int(LB_DESK_PROVEN)
    /// Across the case, about where a mark is read.
    private static let across = 19.3

    func connect(_ m: Model) { model = m }

    /// The next turn would go past what 16 bits can say.
    var mustCross: Bool { crossing != .yes && at >= Self.proven && [.way, .back, .once, .whole].contains(step) }
    /// The board did not confirm that it stopped.
    var mayStillTurn: Bool { isLost || ending?.title == Self.danger || rulerEnding?.title == Self.danger }
    static let danger = "Switch the laser off now"
    var hasTurned: Bool { at - wayFrom >= 500 }
    /// Where a turn that ends by itself ends.
    private var target: Int? {
        switch step {
        case .once: onceFrom + found
        case .whole: onceFrom + found * turns
        default: nil
        }
    }
    var isThere: Bool { target.map { at >= $0 } ?? false }
    /// Turns done of the ones being checked.
    var turned: Double { found > 0 ? Double(at - onceFrom) / Double(found) : 0 }

    // MARK: Holding

    /// The hold button was held for its full time.
    func held(gently: Bool = false) {
        guard let model, !isTurning, !isRuler else { return }
        if step == .ready || step == .first {
            guard desk == nil else { turn(Self.first, false); return }
            begin(turns: true)
            guard desk != nil else { return }
            step = .first
            turn(Self.first, false)
            return
        }
        guard isLive, model.phase == .measuring else { return }
        if mustCross {
            guard crossing == .no else { return }
            (isTurning, hint, moveFrom) = (true, nil, at)
            desk?.hold(true)
            desk?.cross()
            return
        }
        switch step {
        case .way: turn(4000, false)
        case .back: turn(1_000_000, gently)
        case .once, .whole: if let target, target > at { turn(target - at, false) }
        default: break
        }
    }

    /// Let go, or the button is gone.
    func released() { desk?.hold(false) }

    private func turn(_ steps: Int, _ gently: Bool) {
        (isTurning, hint, moveFrom) = (true, nil, at)
        desk?.hold(true)
        desk?.turn(steps, gentle: gently)
    }

    /// Lights the line for the beam pivot. The rotary can't turn in this session.
    func heldForRuler() {
        guard desk == nil else { return }
        begin(turns: false)
        guard desk != nil else { return }
        isRuler = true
        desk?.show(.ruler)
    }

    private func begin(turns: Bool) {
        guard let model, !model.phase.isBusy else { return }
        let d = Desk()
        (desk, isLost) = (d, false)
        if turns {
            (ending, rulerEnding, at, crossing, hint, back, found, reversed) = (nil, nil, 0, .no, nil, 1, 0, nil)
            (log, wayFrom) = (["Started \(Date().formatted(.iso8601))"], 0)
        } else { rulerEnding = nil }
        model.measureAfterHold(d, turns: turns) { [weak self] in self?.told($0) } end: { [weak self] in self?.ended($0, $1) }
        // It may have been refused.
        if model.phase != .measuring { desk = nil }
    }

    // MARK: What the board says

    func told(_ e: LbDeskEvent) {
        let r = [e.reading.0, e.reading.1, e.reading.2, e.reading.3].map(String.init).joined(separator: " ")
        switch e.kind {
        case 0:
            isLive = true
            if !isRuler { log.append("Position before the first move: \(r)") }
        case 1:
            at = Int(e.at)
        case 3:
            // Now, and not after the last tries to switch it off.
            isLost = true
            model?.sounds.alarm()
        default:
            (at, isTurning) = (Int(e.at), false)
            log.append("\(step): sent to \(e.at) in \(String(format: "%.1f", e.seconds)) s, \(e.was_seen ? "seen moving" : "never seen moving"), position \(r)")
            switch step {
            case .first where at > 0: step = .firstSeen
            case _ where at == moveFrom: hint = "You let go before it moved, so nothing turned. Hold the button until the chuck moves."
            default: if crossing == .no, at > Self.proven { crossing = .asked }
            }
            model?.sounds.play(.ping)
        }
    }

    private func ended(_ title: String, _ text: String?) {
        let wasRuler = isRuler
        (desk, isLive, isTurning, isRuler, isLost) = (nil, false, false, false, false)
        guard !wasRuler else { rulerEnding = (title, text); return }
        log.append("\(title)\(text.map { ": \($0)" } ?? "")")
        model?.rotary.log = Array(log.suffix(200))
        ending = step == .done && text == nil && title != "Stopped" ? nil : (title, text)
        if step != .done { step = .ready }
    }

    // MARK: What the person says

    func saw(_ s: Desk.Saw) {
        guard step == .firstSeen || crossing == .asked, !isTurning else { return }
        log.append("Seen: \(s)")
        desk?.saw(s)
        guard s == .aLittle else { return }
        if step == .firstSeen { (step, wayFrom) = (.way, at) } else {
            crossing = .yes
            // It can't be shorter, and the place to stop at may lie within it.
            if let target, at > target { again("That tiny turn went a little past the place to stop at.") }
        }
    }

    func way(reversed r: Bool) {
        guard step == .way, hasTurned, !isTurning else { return }
        reversed = r
        go(.middle, .outline)
    }

    func isInMiddle() { if step == .middle { go(.mark, .line) } }

    func isMarked() {
        guard step == .mark else { return }
        (markAt, back) = (at, 1)
        go(.back, .line)
    }

    func isBack() {
        guard step == .back, !isTurning, at > markAt else { return }
        var measured = 0.0, off = 0.0, likely: UInt32 = 0
        guard lb_desk_steps(UInt32(at - markAt), UInt32(back), Self.across, &measured, &off, &likely) else { return }
        let sum = "\((at - markAt).formatted()) steps for \(back) \(back == 1 ? "turn" : "turns")"
        log.append("On the line: \(sum), \(measured) ± \(off)")
        if likely == 0 {
            hint = "That is \(sum), so one turn is \(Int(measured - off).formatted()) to \(Int(measured + off).formatted()) steps. It has to be surer: bring the mark round to the line once more."
            back += 1
            return
        }
        (found, onceFrom) = (Int(likely), at)
        how = "Red line: \(sum), give or take \(Int(off.rounded(.up)).formatted()) steps a turn."
        go(.once, .line)
    }
    private var how = ""

    func onceIs(right: Bool) {
        guard step == .once, isThere, !isTurning else { return }
        guard right else { return again("Then the count of turns was wrong, or the case slipped. Nothing was saved.") }
        model?.rotary.setSteps(found, how)
        model?.rotary.isReversed = reversed
        model?.rotary.note(.way, "Seen while it turned: the top rolled \(reversed == true ? "toward" : "away from") you, with the chuck on the left.")
        go(.whole, .line)
    }

    func wholeIs(right: Bool) {
        guard step == .whole, isThere, !isTurning else { return }
        guard right else {
            model?.rotary.setSteps(nil, "")
            return again("Then the number is wrong, or the case slipped. The steps and the direction were cleared.")
        }
        model?.rotary.looped = .init(steps: found, turns: turns)
        model?.rotary.note(.loop, "Red line: the mark came back to it after \(turns) turns of \(found.formatted()) steps.")
        step = .done
        desk?.finish()
    }

    private func again(_ why: String) {
        found = 0
        go(.mark, .line)
        hint = why + " Check the clamp and draw a new mark."
    }

    func finish() { desk?.finish() }
    func startOver() { if desk == nil { (step, ending) = (.ready, nil) } }

    private func go(_ s: Step, _ shape: Desk.Shape) {
        (step, hint) = (s, nil)
        desk?.show(shape)
    }
}

/// Held with the mouse for 1.5 seconds to start, like the one that engraves, and then for as long as it should go on. There
/// is no click, key, menu or accessibility action for it.
struct HoldToTurn: View {
    let title: String, during: String
    var can = true
    let start: () -> Void
    let release: () -> Void
    @State private var held = 0.0
    @State private var hold: Task<Void, Never>?
    /// `can` as it is now, for the moment when the hold is long enough.
    @State private var able = false
    @GestureState private var pressing = false
    private static let size = CGSize(width: 250, height: 64)

    var body: some View {
        ZStack(alignment: .leading) {
            Color.trace
            Color(red: 0.25, green: 0.62, blue: 0.9).frame(width: Self.size.width * held)
            Text(held >= 1 ? during : held > 0 ? "Keep holding" : title).font(.system(size: 17, weight: .semibold)).foregroundStyle(.black).frame(maxWidth: .infinity)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(.black.opacity(0.6), lineWidth: 1.5) }
        .contentShape(RoundedRectangle(cornerRadius: 14))
        .opacity(can || held > 0 ? 1 : 0.4)
        .gesture(DragGesture(minimumDistance: 0).updating($pressing) { v, on, _ in
            // Sliding off the button lets go of it.
            on = CGRect(origin: .zero, size: Self.size).contains(v.location)
        })
        .onChange(of: pressing) { _, on in if on { begin() } else { end() } }
        // Once it has started, `can` goes false because it is turning, and that goes on for as long as it is held.
        .onChange(of: can, initial: true) { _, can in able = can; if !can, held < 1 { end() } }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in end() }
        .onDisappear { end() }
        .help("Hold with the mouse. Letting go stops the turning.")
        .accessibilityLabel("\(title). Needs the mouse held down.")
    }

    private func begin() {
        guard can, hold == nil else { return }
        let from = Date()
        hold = Task { @MainActor in
            while !Task.isCancelled {
                held = min(1, Date().timeIntervalSince(from) / HoldButton.time)
                if held >= 1 { break }
                try? await Task.sleep(for: .milliseconds(16))
            }
            guard !Task.isCancelled, able else { return end() }
            start()
        }
    }

    private func end() {
        hold?.cancel()
        (hold, held) = (nil, 0)
        release()
    }
}

/// The window for it. What the light and the rotary are doing, and Stop, are always at the bottom.
struct MeasureRotary: View {
    enum Tab: String, CaseIterable { case size = "The case", turning = "Turning", pivot = "Beam pivot" }
    @EnvironmentObject private var model: Model
    @Environment(\.dismiss) private var dismiss
    @StateObject private var m = Measuring()
    @State var tab = Tab.size
    @State private var isPrepared = false
    @State private var block: Double?
    @State private var low: Double?
    @State private var high: Double?

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text("Measure the rotary").font(.title2.weight(.semibold))
                    Spacer()
                    Text("Red light and rotary only. The laser stays disabled.").foregroundStyle(.secondary)
                }
                Picker("What to measure", selection: $tab) { ForEach(Tab.allCases, id: \.self) { Text($0.rawValue).tag($0) } }
                    .pickerStyle(.segmented).labelsHidden().disabled(model.phase.isBusy)
            }
            .padding(20)
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    switch tab {
                    case .size: size
                    case .turning: turning
                    case .pivot: pivot
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(20)
            }
            bar
        }
        .frame(width: 720, height: 640)
        .interactiveDismissDisabled(model.phase.isBusy)
        .onAppear {
            m.connect(model)
            // A turn more than the passes for each lens height, as the plan has it.
            m.turns = min(202, (model.passes + 1) * (model.design?.casing?.layout?.whole == false ? 1 : 2))
        }
        .onDisappear { if model.phase == .measuring { model.stop() } }
        .onChange(of: model.phase.isBusy) { _, busy in if !busy { isPrepared = false } }
    }

    // MARK: The case

    @ViewBuilder private var size: some View {
        title("Measure the case with calipers", "Do this first. The red outline that lines up the rotary is drawn from these sizes.")
        VStack(spacing: 10) { CaseFields() }.frame(width: 330)
        saved(.size)
    }

    // MARK: Turning

    @ViewBuilder private var turning: some View {
        if let e = m.ending {
            title(e.title, [e.text, "The laser now has an old count of where the rotary is. Switch it off and on before you start again."].compactMap { $0 }.joined(separator: "\n\n"), "exclamationmark.triangle.fill")
            Button("Start over") { m.startOver() }.controlSize(.large)
        } else if m.mustCross || m.crossing == .asked {
            crossing
        } else {
            switch m.step {
            case .ready, .first: prepare
            case .firstSeen:
                title("What did the chuck do?", "It was told to turn very little, once. That is between half a degree and about a tenth of a turn.")
                answers(("It turned a little and stopped", { m.saw(.aLittle) }), ("Nothing moved", { m.saw(.nothing) }), ("It did something else", { m.saw(.tooMuch) }))
            case .way:
                title("Which way does it turn?", "Look down at the case with the chuck on your left. Hold the button and watch the top of the case.")
                hold("Hold to turn")
                answers(("The top rolls away from me", { m.way(reversed: false) }), ("The top rolls toward me", { m.way(reversed: true) })).disabled(!m.hasTurned || m.isTurning)
            case .middle:
                title("Put the case in the middle", "The red light draws a line along the case and one on each side of it. Slide the whole rotary until the middle line runs along the top of the case from end to end, and the side lines just touch both sides. Turning is off during this step.")
                answers(("The case is in the middle", m.isInMiddle))
            case .mark:
                title("Draw a mark on the line", "Put a piece of tape on the case, and draw a thin line with a pen exactly where the red line is.")
                answers(("The mark is on the red line", m.isMarked))
            case .back:
                title("Turn until the mark is back", "Hold the button until the mark has almost come round to the red line. Then use the slow one until it is exactly on it. You can let go and look at any time.")
                HStack(spacing: 12) {
                    hold("Hold to turn")
                    hold("Hold to turn slowly", gently: true)
                }
                Stepper(value: $m.back, in: 1...50) { Text("The mark has come back \(m.back) \(m.back == 1 ? "time" : "times")").monospacedDigit() }.fixedSize().disabled(m.isTurning)
                answers(("The mark is on the red line", m.isBack)).disabled(m.isTurning)
            case .once:
                title("Check one turn", "One turn looks like \(m.found.formatted()) steps. Hold until it stops by itself, and count: the mark should go round exactly once and stop on the red line.")
                check
                answers(("Once round, and on the line", { m.onceIs(right: true) }), ("Something else", { m.onceIs(right: false) })).disabled(!m.isThere || m.isTurning)
            case .whole:
                title("Check a whole job", "A tiny mistake in each turn adds up, so this turns as often as a real job does. This design needs \(needed). Hold until it stops by itself. You can let go to rest, and hold again to go on.")
                NumberField(name: "Turns", unit: "", value: Double(m.turns), typed: 2...202, whole: true, key: "Turns to check") { m.turns = Int($0) }.frame(width: 330).disabled(m.turned > 1 || m.isTurning)
                check
                answers(("The mark is on the red line", { m.wholeIs(right: true) }), ("It is off the line", { m.wholeIs(right: false) })).disabled(!m.isThere || m.isTurning)
            case .done:
                title("The rotary is measured", "Steps in one turn, the direction, and the check over a whole job are saved.", "checkmark.circle.fill")
                saved(.steps); saved(.loop); saved(.way)
            }
        }
        if let h = m.hint { Label(h, systemImage: "info.circle.fill").font(.title3).fixedSize(horizontal: false, vertical: true) }
    }

    private var needed: Int { min(202, (model.passes + 1) * (model.design?.casing?.layout?.whole == false ? 1 : 2)) }

    private var check: some View {
        VStack(alignment: .leading, spacing: 12) {
            hold("Hold to turn", can: !m.isThere)
            Text(m.step == .once ? (m.isThere ? "It has stopped by itself." : "Not all the way round yet.") : "Turn \(String(format: "%.1f", m.turned)) of \(m.turns)").font(.title3).monospacedDigit()
        }
    }

    @ViewBuilder private var prepare: some View {
        title("Get ready", nil)
        VStack(alignment: .leading, spacing: 10) {
            line(1, "Plug in the rotary and lay it along the bed, with the chuck on your left.")
            line(2, "Clamp a case in the chuck by its head.")
            line(3, "Set the lens so that the top of the case's body is in focus.")
            line(4, "Switch the laser off, wait ten seconds, and switch it on. The rotary's count then starts from zero.")
            line(5, "Keep the laser's power switch in reach. If the rotary ever does something odd, use that.")
        }
        Toggle("I've done all of this", isOn: $isPrepared).toggleStyle(.checkbox).font(.title3).disabled(model.phase.isBusy)
        Text("The first move is tiny: you may only just see the chuck turn. Watch it while you hold the button.").fixedSize(horizontal: false, vertical: true)
        hold("Hold for a tiny turn", can: isPrepared && model.connected)
        if !model.connected { Label("Laser not found. Check that it's on and its USB cable is in.", systemImage: "exclamationmark.triangle.fill") }
    }

    @ViewBuilder private var crossing: some View {
        if m.crossing == .asked {
            title("What did the chuck do?", "It was told to go on a very little, the same way as before.")
            answers(("It turned a little and stopped", { m.saw(.aLittle) }), ("Nothing moved", { m.saw(.nothing) }), ("It did something else", { m.saw(.tooMuch) }))
        } else {
            title("One more tiny turn", "The count is now so high that it has to be written another way, and that hasn't been tried on your rotary. So the next move is tiny again. Watch the chuck.")
            hold("Hold for a tiny turn")
        }
    }

    // MARK: Beam pivot

    @ViewBuilder private var pivot: some View {
        let sum = pivotSum
        title("Measure one red line at two heights", "Marks on a round case land right only if the app knows where the beam swings from. The red line gets shorter on something higher, and by how much tells.")
        VStack(alignment: .leading, spacing: 10) {
            line(1, "Take the rotary off the bed. Set the lens so that the bed is in focus.")
            line(2, "Light the line, and measure it on the bed from tick to tick.")
            line(3, "Lay a flat block on the bed, 20 mm thick or more. Don't move the lens. Measure the line on top of it.")
        }
        if !m.isRuler {
            HoldToTurn(title: "Hold to light the line", during: "Lighting", can: model.connected && !model.phase.isBusy, start: m.heldForRuler, release: {})
            if let e = m.rulerEnding, e.title != "Stopped", e.title != "Finished" { Label([e.title, e.text].compactMap { $0 }.joined(separator: ". "), systemImage: "exclamationmark.triangle.fill").fixedSize(horizontal: false, vertical: true) }
        }
        VStack(spacing: 10) {
            MeasuredField(name: "Line on the bed", unit: "mm", value: low, typed: 80...120) { low = $0 }
            MeasuredField(name: "Thickness of the block", unit: "mm", value: block, typed: 20...80) { block = $0 }
            MeasuredField(name: "Line on the block", unit: "mm", value: high, typed: 40...120) { high = $0 }
        }
        .frame(width: 330)
        if let sum {
            let ok = (100...500).contains(sum.0)
            Label("The beam swings from \(Int(sum.0.rounded())) mm above the focus, give or take \(Int(sum.1.rounded(.up))) mm." + (ok ? "" : " That can't be right: check the three numbers."), systemImage: ok ? "ruler" : "exclamationmark.triangle.fill").font(.title3).fixedSize(horizontal: false, vertical: true)
            Button("Save this") {
                let f = MeasuredField.shown
                model.rotary.set(.pivot, \.pivot, (sum.0 * 10).rounded() / 10, "Red line: \(f(low!)) mm on the bed and \(f(high!)) mm on a \(f(block!)) mm block, give or take \(Int(sum.1.rounded(.up))) mm.")
            }
            .controlSize(.large).disabled(!ok)
        }
        saved(.pivot)
    }

    private var pivotSum: (Double, Double)? {
        guard let low, let block, let high else { return nil }
        var p = 0.0, off = 0.0
        return lb_desk_pivot(block, low, high, &p, &off) ? (p, off) : nil
    }

    // MARK: Parts

    private func title(_ t: String, _ text: String?, _ mark: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                if let mark { Image(systemName: mark).accessibilityHidden(true) }
                Text(t)
            }
            .font(.title2.weight(.semibold))
            if let text { Text(text).font(.title3).fixedSize(horizontal: false, vertical: true) }
        }
        .accessibilityElement(children: .combine)
    }

    private func line(_ n: Int, _ t: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text("\(n).").monospacedDigit().fontWeight(.semibold).frame(width: 20, alignment: .trailing)
            Text(t).fixedSize(horizontal: false, vertical: true)
        }
        .font(.title3).accessibilityElement(children: .combine)
    }

    private func hold(_ t: String, gently: Bool = false, can: Bool = true) -> some View {
        HoldToTurn(title: t, during: !m.isLive ? "Keep holding" : m.isTurning ? "Turning. Let go to stop" : "It stopped. Let go", can: can && !m.isTurning && (m.isLive || m.step == .ready), start: { m.held(gently: gently) }, release: m.released)
    }

    private func answers(_ a: (String, () -> Void)...) -> some View {
        HStack(spacing: 10) { ForEach(Array(a.enumerated()), id: \.offset) { _, a in Button(a.0, action: a.1) } }.controlSize(.large)
    }

    @ViewBuilder private func saved(_ p: RotarySetup.Part) -> some View {
        let ok = model.rotary.has(p), n = model.rotary.notes?[p.rawValue]
        Label(ok ? "Saved. \(n?.how ?? "")" : "Not measured yet", systemImage: ok ? "checkmark.circle.fill" : "circle.dashed").font(.title3).fixedSize(horizontal: false, vertical: true)
    }

    private var bar: some View {
        let (mark, name, text): (String, String, String) =
            m.mayStillTurn ? ("exclamationmark.triangle.fill", "Switch the laser off now", m.isRuler || m.rulerEnding?.title == Measuring.danger ? "It isn't answering, and the red light may still be on." : "It isn't answering, and the rotary may still be turning.")
            : model.phase == .stopping ? ("hourglass", "Stopping", "Waiting for the laser to confirm.")
            : model.phase != .measuring ? ("pause.circle", "Everything is off", "Nothing is lit, and nothing turns.")
            : !m.isLive ? ("hourglass", "Setting up", m.isRuler ? "The light comes on in a moment." : "Keep holding. Nothing moves yet.")
            : m.isTurning ? ("arrow.triangle.2.circlepath", "Turning", "Let go to stop. The red light is off meanwhile.")
            : m.isRuler ? ("light.beacon.max.fill", "Red light is on", "It is drawing the line.")
            : [.firstSeen, .way].contains(m.step) ? ("pause.circle", "Waiting for you", "Nothing is lit, and nothing turns.")
            : ("light.beacon.max.fill", "Red light is on", "The rotary is still.")
        let live = model.phase == .measuring
        return HStack(spacing: 16) {
            Image(systemName: mark).font(.system(size: 28, weight: .semibold)).frame(width: 40).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.system(size: 20, weight: .semibold))
                Text(text).font(.system(size: 14))
            }
            .accessibilityElement(children: .combine)
            Spacer()
            if model.phase.isBusy {
                Button { model.stop() } label: { Text("Stop").modifier(BigButton(width: 160, fill: .black, ink: .white)) }
                    .buttonStyle(.plain).keyboardShortcut(.cancelAction).disabled(model.phase == .stopping)
            } else {
                Button { dismiss() } label: { Text("Close").modifier(BigButton(width: 160, fill: .white, ink: .black)) }.buttonStyle(.plain).keyboardShortcut(.cancelAction)
            }
        }
        .foregroundStyle(live ? .black : .white)
        .padding(.horizontal, 20).frame(height: 100)
        .background(live ? Color.trace : Color(red: 0.09, green: 0.098, blue: 0.106))
        .environment(\.colorScheme, live ? .light : .dark)
    }
}
