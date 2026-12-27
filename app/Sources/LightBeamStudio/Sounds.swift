import AVFoundation
import SwiftUI
import UniformTypeIdentifiers

/// Every sound says what the laser is doing, for when the light can't be seen well.
enum Sound: String, CaseIterable {
    /// The laser has started engraving.
    case start
    /// The laser is still engraving.
    case beat
    /// The red light is tracing.
    case ping
    /// The whole job was engraved, and the laser confirmed that it is done.
    case finish
    /// It stopped before the end, and the beam is off.
    case stopped
    /// Something went wrong.
    case problem
}

/// The part of a person's own file that is played, in seconds.
struct Clip: Codable, Equatable {
    var from = 0.0, length = 6.0
    static let longest = 30.0
}

@MainActor
final class Sounds: ObservableObject {
    /// Only these can be replaced. The others must always mean the same thing.
    static let own: [Sound] = [.start, .finish]

    @AppStorage("soundOn") var on = true
    @AppStorage("soundVolume") var volume = 0.8
    @AppStorage("soundBeat") var beats = true
    /// The person's own files, by sound.
    @Published private(set) var files: [Sound: URL] = [:]
    /// Only for files that play.
    @Published private(set) var clips: [Sound: Clip] = [:]
    /// What the person's files were called before they were copied here.
    @Published private(set) var names: [Sound: String] = [:]

    private var players: [Sound: AVAudioPlayer] = [:]
    private var pulse: Timer?
    /// Ends a clip that stops before its file does.
    private var ending: Task<Void, Never>?
    private static let folder = URL.applicationSupportDirectory.appending(path: "LightBeam Studio/Sounds")

    init() {
        let found = (try? FileManager.default.contentsOfDirectory(at: Self.folder, includingPropertiesForKeys: nil)) ?? []
        for s in Self.own { files[s] = found.first { $0.deletingPathExtension().lastPathComponent == s.rawValue } }
        for s in Sound.allCases { load(s) }
        for s in Self.own where plays(s) {
            let saved = UserDefaults.standard.data(forKey: Self.clipKey(s)).flatMap { try? JSONDecoder().decode(Clip.self, from: $0) }
            setClip(s, saved ?? Clip())
            names[s] = UserDefaults.standard.string(forKey: Self.nameKey(s))
        }
    }

    private func load(_ s: Sound) {
        let ours = ["mp3", "wav"].lazy.compactMap { Bundle.main.url(forResource: s.rawValue, withExtension: $0, subdirectory: "Sounds") }.first
        // A file that no longer plays must not leave silence.
        players[s] = files[s].flatMap { try? AVAudioPlayer(contentsOf: $0) } ?? ours.flatMap { Self.player($0, louder: Self.louder[s]) }
        players[s]?.prepareToPlay()
    }

    /// How much louder ours play than they are recorded, dB. The finish has to be heard across a room
    /// with a fan running, and nothing may be louder than the alarm.
    private static let louder: [Sound: Double] = [.finish: 6, .problem: 8]

    private static func player(_ f: URL, louder: Double?) -> AVAudioPlayer? {
        if let louder, let d = Louder.wav(f, by: louder), let p = try? AVAudioPlayer(data: d) { return p }
        return try? AVAudioPlayer(contentsOf: f)
    }

    private static func clipKey(_ s: Sound) -> String { "soundClip." + s.rawValue }
    private static func nameKey(_ s: Sound) -> String { "soundName." + s.rawValue }

    /// Whether the person's own file is what `play` will play.
    private func plays(_ s: Sound) -> Bool { files[s] != nil && players[s]?.url == files[s] }

    func duration(_ s: Sound) -> Double { players[s]?.duration ?? 0 }

    /// Keeps the clip inside the file. A file shorter than a second is played whole.
    func setClip(_ s: Sound, _ c: Clip) {
        let all = duration(s)
        let from = min(max(0, c.from), max(0, all - 1))
        let clip = Clip(from: from, length: min(max(1, c.length), Clip.longest, all - from))
        clips[s] = clip
        UserDefaults.standard.set(try? JSONEncoder().encode(clip), forKey: Self.clipKey(s))
    }

    /// Our start is recorded louder than the rest, so it plays at half the volume.
    private func level(_ s: Sound) -> Float { Float(volume) * (s == .start && !plays(s) ? 0.5 : 1) }

    /// The newest sound is the true one, so it cuts off the one before.
    func play(_ s: Sound) {
        guard on, let p = players[s] else { return }
        quiet()
        // Our finish is loud for only a second and a half, so it comes twice. Its long end is the pause.
        p.numberOfLoops = s == .finish && !plays(s) ? 1 : 0
        // Setting the volume alone would let a fade that was cut off go on.
        p.setVolume(level(s), fadeDuration: 0)
        p.currentTime = clips[s]?.from ?? 0
        p.play()
        guard let c = clips[s], c.from + c.length < p.duration - 0.05 else { return }
        ending = Task {
            try? await Task.sleep(for: .seconds(c.length - 0.4), tolerance: .milliseconds(10))
            guard !Task.isCancelled else { return }
            p.setVolume(0, fadeDuration: 0.4)
            try? await Task.sleep(for: .seconds(0.4), tolerance: .milliseconds(10))
            guard !Task.isCancelled else { return }
            p.stop()
        }
    }

    /// The beam may still be on. Plays until `quiet`, at full volume, even with sounds turned off.
    func alarm() {
        rest()
        // One that already sounds goes on without a gap.
        guard let p = players[.problem], !(p.isPlaying && p.numberOfLoops == -1) else { return }
        quiet()
        p.numberOfLoops = -1
        p.setVolume(1, fadeDuration: 0)
        p.currentTime = 0
        p.play()
    }

    func quiet() {
        ending?.cancel()
        for p in players.values where p.isPlaying { p.stop() }
    }

    /// Repeat a short sound for as long as `going` says the laser is at work.
    func keep(_ s: Sound, every seconds: Double, while going: @escaping @MainActor () -> Bool) {
        rest()
        pulse = Timer.scheduledTimer(withTimeInterval: seconds, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.beats, going(), !self.players.values.contains(where: \.isPlaying) else { return }
                self.play(s)
            }
        }
    }

    func rest() {
        pulse?.invalidate()
        pulse = nil
    }

    // MARK: The person's own files

    func choose(_ s: Sound) {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.audio]
        p.prompt = "Use"
        guard p.runModal() == .OK, let from = p.url else { return }
        do {
            try use(from, for: s)
            play(s)
        } catch {
            let a = NSAlert()
            a.messageText = "That file can't be played"
            a.informativeText = "Use an MP3, M4A, WAV or AIFF file."
            a.runModal()
        }
    }

    func use(_ from: URL, for s: Sound) throws {
        // Try it first, so a file that can't be played never replaces one that can.
        guard try AVAudioPlayer(contentsOf: from).duration > 0 else { throw CocoaError(.fileReadCorruptFile) }
        let data = try Data(contentsOf: from)
        try FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        let to = Self.folder.appending(path: s.rawValue).appendingPathExtension(from.pathExtension)
        try data.write(to: to, options: .atomic)
        if let old = files[s], old.lastPathComponent != to.lastPathComponent { try? FileManager.default.removeItem(at: old) }
        quiet()
        files[s] = to
        load(s)
        setClip(s, Clip())
        names[s] = from.lastPathComponent
        UserDefaults.standard.set(from.lastPathComponent, forKey: Self.nameKey(s))
    }

    func useOurs(_ s: Sound) {
        guard let f = files[s] else { return }
        quiet()
        try? FileManager.default.removeItem(at: f)
        (files[s], clips[s], names[s]) = (nil, nil, nil)
        UserDefaults.standard.removeObject(forKey: Self.clipKey(s))
        UserDefaults.standard.removeObject(forKey: Self.nameKey(s))
        load(s)
        play(s)
    }
}

/// The Sound settings, in the app's Settings window.
struct SoundSettings: View {
    @ObservedObject var sounds: Sounds
    let busy: Bool

    var body: some View {
        Form {
            Section {
                Toggle("Play sounds", isOn: $sounds.on)
                Group {
                    Slider(value: $sounds.volume, in: 0.1...1) { Text("Volume") } minimumValueLabel: { Image(systemName: "speaker.fill") } maximumValueLabel: { Image(systemName: "speaker.wave.3.fill") } onEditingChanged: { if !$0, !busy { sounds.play(.start) } }
                    Toggle("Soft beat while the laser is working", isOn: $sounds.beats)
                }
                .disabled(!sounds.on)
            }
            Section {
                row("Engraving starts", .start)
                row("Engraving is done", .finish)
                row("Stopped early", .stopped)
                row("Something went wrong", .problem)
            } footer: {
                Text("The done sound plays only after the laser confirms that it has finished. If it can't confirm that the beam is off, an alarm plays even with sounds turned off.")
                    .font(.callout).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            }
            // During a run, a sound must only ever mean what is happening.
            .disabled(!sounds.on || busy)
        }
        .formStyle(.grouped)
        .frame(width: 520)
        .fixedSize(horizontal: false, vertical: true)
    }

    private func row(_ name: String, _ s: Sound) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name)
                    if let file = sounds.names[s] { Text(file).font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle) }
                }
                Spacer()
                if Sounds.own.contains(s) {
                    if sounds.files[s] != nil { Button("Use Original") { sounds.useOurs(s) } }
                    Button(sounds.files[s] == nil ? "Use My Own…" : "Change…") { sounds.choose(s) }
                }
                Button { sounds.play(s) } label: { Image(systemName: "play.fill") }.accessibilityLabel("Play \(name)")
            }
            if let clip = sounds.clips[s], sounds.duration(s) > 2 {
                ClipEditor(clip: clip, duration: sounds.duration(s), set: { sounds.setClip(s, $0) }, play: { if !busy { sounds.play(s) } })
            }
        }
    }
}

/// Which part of a long file to play.
private struct ClipEditor: View {
    let clip: Clip, duration: Double
    let set: (Clip) -> Void
    let play: () -> Void
    /// The length before a drag of the start, so that dragging to the end and back doesn't shorten it.
    @State private var length: Double?

    var body: some View {
        let last = duration - 1, longest = min(Clip.longest, duration - clip.from)
        line("Start at", clip.from, 0...last, shown: Self.clock, move: { v in
            set(Clip(from: (v * 10).rounded() / 10, length: length ?? clip.length))
        }, editing: { length = $0 ? clip.length : nil })
        line("Play for", clip.length, 1...max(1.1, longest), shown: { String(format: "%g s", ($0 * 10).rounded() / 10) }, move: { v in
            // The very end of the slider is the end of the file, also between two half seconds.
            set(Clip(from: clip.from, length: v >= longest ? longest : (v * 2).rounded() / 2))
        })
    }

    private func line(_ name: String, _ value: Double, _ range: ClosedRange<Double>, shown: @escaping (Double) -> String,
                      move: @escaping (Double) -> Void, editing: @escaping (Bool) -> Void = { _ in }) -> some View {
        HStack(spacing: 10) {
            Text(name).frame(width: 60, alignment: .leading)
            Slider(value: Binding(get: { value }, set: move), in: range) { Text(name) } onEditingChanged: { on in
                editing(on)
                if !on { play() }
            }
            .labelsHidden()
            ClipField(name: name, value: value, range: range, shown: shown, set: move, play: play)
        }
    }

    private static func clock(_ s: Double) -> String {
        let tenths = Int((s * 10).rounded())
        return String(format: "%d:%02d.%d", tenths / 600, tenths / 10 % 60, tenths % 10)
    }
}

/// A time that can be typed as 1:23.4 or 83.4.
private struct ClipField: View {
    let name: String
    let value: Double
    let range: ClosedRange<Double>
    let shown: (Double) -> String
    let set: (Double) -> Void
    let play: () -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField(name, text: $text)
            .labelsHidden().textFieldStyle(.roundedBorder).multilineTextAlignment(.trailing).monospacedDigit()
            .frame(width: 74)
            .focused($focused)
            .onSubmit { settle(); play() }
            .onAppear { text = shown(value) }
            .onChange(of: value) { _, v in text = shown(v) }
            .onChange(of: focused) { _, on in if !on { settle() } }
    }

    /// Anything unreadable or out of range goes back to the last value, never to the nearest limit.
    private func settle() {
        if text != shown(value), let v = Self.seconds(text), v >= range.lowerBound, v <= range.upperBound + 0.05 { set(v) } else { text = shown(value) }
    }

    static func seconds(_ typed: String) -> Double? {
        let s = typed.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: ".")
        guard let m = s.wholeMatch(of: #/(?:(\d{1,3}):)?(\d{1,4}(?:\.\d+)?) ?s?/#), let rest = Double(m.2) else { return nil }
        guard let minutes = m.1.flatMap({ Double($0) }) else { return rest }
        return rest < 60 ? minutes * 60 + rest : nil
    }
}
