import SwiftUI

/// Plays a job back on the card, and follows a real one.
@MainActor
final class Playback: ObservableObject {
    /// Seconds into the job. Nil shows the finished card.
    @Published private(set) var time: Double?
    @Published private(set) var isPlaying = false
    /// The card at `time`.
    @Published private(set) var image: CGImage?
    /// The part under the magnifier, and its middle in mm on the card.
    @Published private(set) var lens: CGImage?
    @Published private(set) var spot: CGPoint?

    /// The magnifier shows this many mm, on this many points.
    nonisolated static let lensMM = 5.0, lensSize = 230.0

    private var job: Job?
    private var metal = Metal.black
    private var burn: Burn?
    private var play: Task<Void, Never>?
    private var isDrawing = false, isLooking = false
    private static let card = DispatchQueue(label: "playback", qos: .userInitiated)
    private static let glass = DispatchQueue(label: "magnifier", qos: .userInitiated)

    /// Start afresh with another job, or the same one on another card.
    func load(_ j: Job?, _ m: Metal) {
        pause()
        (job, metal, burn, time, image) = (j, m, nil, nil, nil)
        look()
    }

    func toggle() {
        guard let job else { return }
        if isPlaying { return pause() }
        let from = time ?? 0, began = Date()
        // The whole job in about 12 seconds, but never slower than it really is.
        let rate = max(1, job.seconds / 12)
        isPlaying = true
        play = Task {
            while !Task.isCancelled {
                let t = from + Date().timeIntervalSince(began) * rate
                if t >= job.seconds { finish(); return }
                show(t)
                try? await Task.sleep(for: .milliseconds(33))
            }
        }
    }

    func pause() {
        play?.cancel()
        isPlaying = false
    }

    /// Show the finished card again.
    func finish() {
        pause()
        (time, image) = (nil, nil)
        look()
    }

    func show(_ t: Double) {
        guard let job else { return }
        if t >= job.seconds, !isPlaying { return finish() }
        time = t
        draw()
        look()
    }

    /// One picture at a time. The newest time wins.
    private func draw() {
        guard !isDrawing, let job, let t = time else { return }
        isDrawing = true
        let had = burn, metal = metal
        Self.card.async {
            let burn = had ?? job.burn(CGRect(origin: .zero, size: job.size), scale: Burn.fine / max(job.size.width, job.size.height))
            let got = burn.draw(at: t, on: metal)
            DispatchQueue.main.async {
                self.isDrawing = false
                if self.job === job { self.burn = burn }
                // Another job may have been loaded meanwhile, or the card finished.
                if self.job === job, self.metal == metal, self.time != nil { self.image = got }
                if self.job !== job || self.time != t { self.draw() }
            }
        }
    }

    /// Point the magnifier at a place on the card, or put it away.
    func magnify(_ p: CGPoint?) {
        spot = p
        if p == nil { lens = nil }
        look()
    }

    private func look() {
        guard !isLooking, let job, let p = spot else { return }
        isLooking = true
        let t = time, metal = metal, half = Self.lensMM / 2
        Self.glass.async {
            let area = CGRect(x: p.x - half, y: p.y - half, width: 2 * half, height: 2 * half)
            let got = job.burn(area, scale: 2 * Self.lensSize / Self.lensMM).draw(at: t ?? job.seconds, on: metal)
            DispatchQueue.main.async {
                self.isLooking = false
                if self.job === job, self.metal == metal, self.spot != nil { self.lens = got }
                if self.job !== job || self.spot != p || self.time != t || self.metal != metal { self.look() }
            }
        }
    }
}

/// Play, drag through time, and look closely.
struct PlaybackBar: View {
    @ObservedObject var playback: Playback
    let seconds: Double
    @Binding var magnify: Bool

    var body: some View {
        HStack(spacing: 12) {
            Button { playback.toggle() } label: {
                Image(systemName: playback.isPlaying ? "pause.fill" : "play.fill").frame(width: 18, height: 18)
            }
            .accessibilityLabel(playback.isPlaying ? "Pause the preview" : "Play the preview")
            .help("Watch the card being engraved. Only a preview: the laser stays off.")
            // From 0 to 1, because the knob gets lost when a slider's range changes.
            Slider(value: Binding { playback.time.map { $0 / max(seconds, 0.1) } ?? 1 } set: { playback.pause(); playback.show($0 * seconds) }) { Text("Time") }
                .labelsHidden()
            Text("\(clock(playback.time ?? seconds)) of \(clock(seconds))").monospacedDigit().frame(width: 92, alignment: .trailing)
            Toggle(isOn: $magnify) { Image(systemName: "plus.magnifyingglass").frame(width: 18, height: 18) }
                .toggleStyle(.button)
                .accessibilityLabel("Magnifier")
                .help("Move over the card to see single laser lines.")
        }
        .controlSize(.large)
        .frame(maxWidth: 520)
    }
}

/// A round close-up that follows the pointer.
struct Magnifier: View {
    let image: CGImage

    var body: some View {
        Image(decorative: image, scale: 2)
            .clipShape(Circle())
            .overlay { Circle().strokeBorder(.white, lineWidth: 3) }
            .overlay { Circle().strokeBorder(.black.opacity(0.5), lineWidth: 1) }
            .shadow(color: .black.opacity(0.4), radius: 10, y: 5)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
