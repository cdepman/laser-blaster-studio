import SwiftUI

/// The bottom bar: time, what is happening, and the actions that move the laser. Readable from
/// the bench, and always in the same place.
struct RunBar: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        let s = state
        HStack(spacing: 24) {
            // Each state has its own mark or its own brightness, so none depends on telling red apart.
            if let mark = s.mark {
                Image(systemName: mark).font(.system(size: 34, weight: .semibold)).frame(width: 44).accessibilityHidden(true)
            }
            if let left = s.left {
                VStack(alignment: .leading, spacing: -4) {
                    Text(clock(left)).font(.system(size: 52, weight: .semibold)).monospacedDigit()
                    Text("left").font(.system(size: 15))
                }
                .frame(minWidth: 132, alignment: .leading)
                .accessibilityElement(children: .combine)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(s.title).font(.system(size: 24, weight: .semibold))
                Text(s.text).font(.system(size: 15)).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            actions
        }
        .foregroundStyle(s.light ? .black : .white)
        .padding(.horizontal, 20)
        // One height for every state, so nothing jumps when a countdown starts or ends.
        .frame(height: 104)
        .background(s.color)
        .animation(.easeOut(duration: 0.2), value: s.title)
        .environment(\.colorScheme, s.light ? .light : .dark)
    }

    private static func words(_ s: Double) -> String {
        s < 100 ? "\(max(1, Int(s.rounded()))) seconds" : "\(Int((s / 60).rounded())) minutes"
    }

    private struct Status {
        /// `left` is the time to count down, and only while something is moving.
        var mark: String?, left: Double?
        let title: String, text: String
        var color = Color(red: 0.09, green: 0.098, blue: 0.106)
        /// A light bar, with black text.
        var light = false
    }

    private var state: Status {
        let time = model.isCurrent ? model.job.map { Self.words($0.seconds) } : nil
        let takes = time.map { " Engraving takes about \($0)." } ?? ""
        switch model.phase {
        case .ready:
            if model.isCasing { return Status(title: "Casings can't be engraved yet", text: "Get the fit right and watch a practice run. Engraving comes once the rotary is connected and measured.") }
            if model.choice == nil { return Status(title: "No design yet", text: "Add a design to start.") }
            if model.problem != nil { return Status(title: "This design can't be engraved yet", text: "The reason is shown under the card.") }
            if !model.connected { return Status(title: "Laser not found", text: "Check that it's on, its USB cable is in, and LightBurn is closed." + takes) }
            if !model.isCurrent { return Status(title: "Preparing", text: "Working out the laser's path.") }
            if !model.unfinished.isEmpty { return Status(mark: "exclamationmark.triangle.fill", title: "One number needs fixing", text: "It has this same triangle, on the right.") }
            return Status(title: "Ready", text: "Put \(model.isTest ? (model.testsSilver ? "a silver" : "a spare") : "the") card on the bed, then trace it to line it up." + takes)
        case .tracing(let left):
            return Status(left: left, title: "Red light is tracing", text: !model.hasOutline ? "There is no artwork yet, so this is the card's edge." : model.around == .card ? "Slide the card until its edges meet the light." : "This is where the artwork goes. Slide the card to suit.", color: .trace, light: true)
        case .engraving(let done, let total):
            return Status(left: max(0, total - done), title: "Engraving", text: "\(model.isTest ? "Test card" : model.design?.name ?? "Card"). Keep your glasses on.", color: .engrave, light: true)
        case .measuring:
            return Status(mark: "ruler", title: "Measuring the rotary", text: "Red light only. The laser is disabled.", color: .trace, light: true)
        case .stopping:
            return Status(mark: "hourglass", title: "Stopping", text: "Waiting for the laser to confirm. Keep your glasses on.", color: Color(white: 0.3))
        case .done(let seconds):
            return Status(mark: "checkmark.circle.fill", title: "Done", text: "It took \(Self.words(seconds)). " + (model.isTest ? model.testsSilver ? "Let the card cool and wipe it clean, then click the darkest clean square." : "Brush the card clean, then click the best square." : "Brush the card clean before you judge it."), color: Color(red: 0.05, green: 0.25, blue: 0.55))
        case .failed(let title, let text):
            return Status(mark: "exclamationmark.triangle.fill", title: title, text: text, color: Color(white: 0.3))
        }
    }

    @ViewBuilder
    private var actions: some View {
        switch model.phase {
        // Nothing moves the laser for a casing.
        case .ready where model.isCasing: EmptyView()
        case .ready:
            Button { model.trace() } label: {
                HStack(spacing: 12) {
                    Rectangle().stroke(Color.trace, style: StrokeStyle(lineWidth: 2.6, dash: [5, 3])).frame(width: 16, height: 24)
                    Text("Trace outline")
                }
                .modifier(BigButton(width: 200, fill: .clear, ink: .white, border: .white))
            }
            .buttonStyle(.plain).disabled(!model.canTrace).opacity(model.canTrace ? 1 : 0.4)
            .help("Traces the artwork with the red light, and the card's edge if you switch to it. The engraving beam stays off.")
            HoldButton()
        case .tracing, .engraving, .measuring, .stopping:
            if model.phase.isTracing { AroundSwitch() }
            Button { model.stop() } label: {
                Text("Stop").font(.system(size: 26, weight: .bold)).modifier(BigButton(width: model.phase.isTracing ? 180 : 320, fill: state.light ? .black : .white, ink: state.light ? .white : .black))
            }
            .buttonStyle(.plain).keyboardShortcut(.cancelAction).disabled(model.phase == .stopping)
        case .done:
            Button { model.settle() } label: {
                Text(model.isTest ? "Pick a square" : "Engrave another").modifier(BigButton(width: 228, fill: .white, ink: .black))
            }
            .buttonStyle(.plain)
        case .failed:
            Button { model.settle() } label: { Text("OK").modifier(BigButton(width: 160, fill: .white, ink: .black)) }.buttonStyle(.plain)
        }
    }
}

/// What the red light goes around, while it does. The arrow keys move it too.
struct AroundSwitch: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        HStack(spacing: 4) {
            side(.card, .leftArrow)
            side(.art, .rightArrow)
        }
        .padding(4)
        .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(.black, lineWidth: 2) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Trace around")
    }

    private func side(_ a: Around, _ key: KeyEquivalent) -> some View {
        let on = model.around == a, can = a == .card || model.hasOutline
        return Button { model.show(a) } label: {
            HStack(spacing: 5) {
                // A mark as well as the fill, and room for it on both sides so that nothing moves.
                Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).opacity(on ? 1 : 0)
                Text(a.name).font(.system(size: 15, weight: on ? .bold : .medium))
            }
            .foregroundStyle(on ? .white : .black)
            .frame(width: 112, height: 64)
            .background { RoundedRectangle(cornerRadius: 10).fill(on ? .black : .clear) }
            .contentShape(RoundedRectangle(cornerRadius: 10))
        }
        .buttonStyle(.plain).keyboardShortcut(key, modifiers: []).disabled(!can).opacity(can ? 1 : 0.4)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

extension Color {
    /// Tracing is pale blue on screen and engraving is yellow, though the lights are not: these
    /// two stay apart for people who don't see red well.
    static let trace = Color(red: 0.56, green: 0.83, blue: 1)
    static let engrave = Color(red: 1, green: 0.76, blue: 0.1)
}

struct BigButton: ViewModifier {
    let width: Double, fill: Color, ink: Color
    var border = Color.clear

    func body(content: Content) -> some View {
        content.font(.system(size: 18, weight: .semibold)).foregroundStyle(ink)
            .frame(width: width, height: 72)
            .background { RoundedRectangle(cornerRadius: 14).fill(fill) }
            .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(border, lineWidth: 2) }
            .contentShape(RoundedRectangle(cornerRadius: 14))
    }
}

/// Held with the mouse for 1.5 seconds to fire. There is no click, key or menu for it.
struct HoldButton: View {
    static let time = 1.5
    @EnvironmentObject private var model: Model
    @State private var held = 0.0
    @State private var hold: Task<Void, Never>?
    @GestureState private var pressing = false

    var body: some View {
        ZStack(alignment: .leading) {
            Color.engrave
            Color(red: 0.87, green: 0.53, blue: 0).frame(width: 228 * held)
            Text(held > 0 ? "Keep holding" : "Hold to engrave").font(.system(size: 18, weight: .semibold)).foregroundStyle(.black).frame(maxWidth: .infinity)
        }
        .frame(width: 228, height: 72)
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .contentShape(RoundedRectangle(cornerRadius: 14))
        .opacity(model.canEngrave ? 1 : 0.4)
        .gesture(DragGesture(minimumDistance: 0).updating($pressing) { v, on, _ in
            // Sliding off the button lets go of it.
            on = CGRect(x: 0, y: 0, width: 228, height: 72).contains(v.location)
        })
        .onChange(of: pressing) { _, on in if on { start() } else { cancel() } }
        .onChange(of: model.canEngrave) { _, can in if !can { cancel() } }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in cancel() }
        .onDisappear { cancel() }
        .help("Hold for \(String(format: "%.1f", Self.time)) seconds. This fires the laser.")
        .accessibilityLabel("Hold to engrave. Fires the laser.")
    }

    private func start() {
        guard model.canEngrave, hold == nil else { return }
        let from = Date()
        hold = Task { @MainActor in
            while !Task.isCancelled {
                held = min(1, Date().timeIntervalSince(from) / Self.time)
                if held >= 1 { break }
                try? await Task.sleep(for: .milliseconds(16))
            }
            guard !Task.isCancelled else { return }
            cancel()
            model.engraveAfterHold()
        }
    }

    private func cancel() {
        hold?.cancel()
        hold = nil
        held = 0
    }
}
