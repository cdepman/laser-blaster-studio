import SwiftUI

/// The bottom bar: time, what is happening, and the actions that move the laser. Readable from
/// the bench, and always in the same place.
struct RunBar: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        let s = state
        HStack(spacing: 24) {
            Text(s.time).font(.system(size: 52, weight: .semibold)).monospacedDigit().frame(minWidth: 132, alignment: .leading)
                .accessibilityLabel("Time \(s.time)")
            VStack(alignment: .leading, spacing: 2) {
                Text(s.title).font(.system(size: 18, weight: .semibold))
                Text(s.text).font(.system(size: 15)).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            actions
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 20)
        .frame(minHeight: 104)
        .background(s.color)
        .animation(.easeOut(duration: 0.2), value: s.title)
        .environment(\.colorScheme, .dark)
    }

    private var state: (time: String, title: String, text: String, color: Color) {
        let ink = Color(red: 0.09, green: 0.098, blue: 0.106)
        let estimate = model.isCurrent ? clock(model.job?.seconds ?? 0) : "-:--"
        switch model.phase {
        case .ready:
            if model.choice == nil { return ("-:--", "No design yet", "Add a design to start.", ink) }
            if model.problem != nil { return ("-:--", "This design can't be engraved yet", "The reason is shown under the card.", ink) }
            if !model.connected { return (estimate, "Laser not found", "Check that it's on, its USB cable is in, and LightBurn is closed.", ink) }
            if !model.isCurrent { return (estimate, "Preparing", "Working out the laser's path.", ink) }
            if !model.unfinished.isEmpty { return (estimate, "Fix the number in red", "It's under Fine tune. The time shown is for the last number that worked.", ink) }
            return (estimate, "Ready", "Put a \(model.isTest ? "spare" : model.metal.rawValue) card on the bed, then trace it to line it up.", ink)
        case .tracing(let left):
            return (clock(left), "Red light is tracing", "Slide the card until its edges meet the light.", Color(red: 0.56, green: 0.08, blue: 0.125))
        case .engraving(let done, let total):
            return (clock(total - done), "Engraving", "\(model.isTest ? "Test card" : model.design?.name ?? "Card"). Keep your glasses on.", Color(red: 0.76, green: 0.255, blue: 0.047))
        case .stopping:
            return ("-:--", "Stopping", "Waiting for the laser to confirm. Keep your glasses on.", Color(red: 0.56, green: 0.08, blue: 0.125))
        case .done(let seconds):
            return (clock(seconds), "Done", model.isTest ? "Brush the card clean, then click the best square." : "Brush the card clean before you judge it.", Color(red: 0.114, green: 0.31, blue: 0.57))
        case .failed(let title, let text):
            return ("-:--", title, text, Color(red: 0.25, green: 0.26, blue: 0.28))
        }
    }

    @ViewBuilder
    private var actions: some View {
        switch model.phase {
        case .ready:
            Button { model.trace() } label: {
                HStack(spacing: 12) {
                    Rectangle().stroke(Color(red: 1, green: 0.35, blue: 0.4), style: StrokeStyle(lineWidth: 2.6, dash: [5, 3])).frame(width: 16, height: 24)
                    Text("Trace outline")
                }
                .modifier(BigButton(width: 200, fill: .clear, ink: .white, border: .white))
            }
            .buttonStyle(.plain).disabled(!model.canTrace).opacity(model.canTrace ? 1 : 0.4)
            .help("Traces the card's edge with the red light. The engraving beam stays off.")
            HoldButton()
        case .tracing, .engraving, .stopping:
            Button { model.stop() } label: {
                Text("Stop").font(.system(size: 26, weight: .bold)).modifier(BigButton(width: 320, fill: .white, ink: .black))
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
            Color(red: 0.76, green: 0.255, blue: 0.047)
            Color(red: 0.486, green: 0.15, blue: 0.024).frame(width: 228 * held)
            Text(held > 0 ? "Keep holding" : "Hold to engrave").font(.system(size: 18, weight: .semibold)).frame(maxWidth: .infinity)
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
