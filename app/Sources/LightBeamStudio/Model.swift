import AppKit
import SwiftUI

struct Design: Identifiable, Codable, Equatable {
    var id = UUID()
    var file: URL
    var metal: Metal = .black
    var finish: Finish = .solid
    var invert = false
    /// Set when this design's settings were changed from the saved ones.
    var custom: Recipe?
    var name: String { file.deletingPathExtension().lastPathComponent }
}

enum Phase: Equatable {
    case ready
    case tracing(left: Double)
    case engraving(done: Double, total: Double)
    case stopping
    case done(seconds: Double)
    case failed(title: String, text: String)

    var isBusy: Bool {
        switch self {
        case .tracing, .engraving, .stopping: true
        default: false
        }
    }
}

@MainActor
final class Model: ObservableObject {
    enum Choice: Hashable { case design(UUID), testCard }

    private struct Saved: Codable {
        var designs: [Design]
        var solid: Recipe
        var photo: Recipe
        var testMetal: Metal
    }

    /// Everything a plan depends on. A plan is current only while this still matches.
    private struct Key: Equatable {
        var file: URL?
        var changed: Date?
        var recipe: Recipe?
        var finish: Finish?
        var invert = false
        var metal: Metal
    }

    @Published var designs: [Design] = [] { didSet { save() } }
    @Published var solid = Recipe.solid { didSet { save() } }
    @Published var photo = Recipe.photo { didSet { save() } }
    @Published var testMetal = Metal.black { didSet { save() } }
    @Published var choice: Choice? { didSet { if choice != oldValue { cell = nil; savedNote = ""; settle(); refresh() } } }
    @Published var cell: String? { didSet { savedNote = "" } }
    @Published private(set) var savedNote = ""
    @Published private(set) var phase = Phase.ready
    @Published private(set) var job: Job?
    @Published private(set) var isPlanning = false
    @Published private(set) var problem: String?
    /// Settings being typed that are not usable yet.
    @Published var unfinished: Set<String> = []
    @Published private(set) var thumbnails: [UUID: NSImage] = [:]
    @Published private(set) var connected = false

    private var jobKey: Key?
    private var wanted: Key?
    private var planning: Task<Void, Never>?
    private var stopper: Stopper?
    private var stopAsked = false
    private var awake: NSObjectProtocol?
    private var loading = true
    private var timer: Timer?
    private static let planner = DispatchQueue(label: "plan", qos: .userInitiated)
    private static let quiet = DispatchQueue(label: "thumbnails", qos: .utility)
    private static let laser = DispatchQueue(label: "laser", qos: .userInteractive)
    private static let usb = DispatchQueue(label: "usb", qos: .utility)
    private static let folder = URL.applicationSupportDirectory.appending(path: "LightBeam Studio")
    private static let settings = folder.appending(path: "settings.json")

    init() {
        load()
        loading = false
        choice = designs.first.map { .design($0.id) }
        fillThumbnails()
        look()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.look() }
        }
    }

    // MARK: Designs

    var design: Design? {
        guard case .design(let id) = choice else { return nil }
        return designs.first { $0.id == id }
    }
    var isTest: Bool { choice == .testCard }
    var metal: Metal { isTest ? testMetal : design?.metal ?? .black }
    var recipe: Recipe { design.map(recipe(of:)) ?? solid }
    func saved(_ f: Finish) -> Recipe { f == .solid ? solid : photo }
    func recipe(of d: Design) -> Recipe { d.custom ?? saved(d.finish) }

    /// Change one design, or the open one.
    func edit(_ id: UUID? = nil, _ change: (inout Design) -> Void) {
        guard !phase.isBusy, let id = id ?? design?.id, let i = designs.firstIndex(where: { $0.id == id }) else { return }
        var d = designs[i]
        change(&d)
        if d.custom == saved(d.finish) { d.custom = nil }
        guard d != designs[i] else { return }
        designs[i] = d
        settle()
        refresh()
    }

    func setMetal(_ m: Metal) {
        guard !phase.isBusy else { return }
        if isTest { testMetal = m; settle(); refresh() } else { edit { $0.metal = m } }
    }

    @discardableResult
    func add(_ urls: [URL]) -> Bool {
        let good = urls.filter { Artwork.types.contains($0.pathExtension.lowercased()) }
        guard !phase.isBusy, !good.isEmpty else { return false }
        for u in good.map(\.standardizedFileURL) {
            if let had = designs.first(where: { $0.file == u }) {
                choice = .design(had.id)
            } else {
                let d = Design(file: u, metal: design?.metal ?? .black, finish: Artwork.isPicture(u) ? .photo : .solid)
                designs.append(d)
                choice = .design(d.id)
            }
        }
        return true
    }

    /// Takes a design off the list. The file stays where it is.
    func remove(_ id: UUID) {
        guard !phase.isBusy, let i = designs.firstIndex(where: { $0.id == id }) else { return }
        let wasOpen = choice == .design(id)
        designs.remove(at: i)
        thumbnails[id] = nil
        if wasOpen { choice = designs.isEmpty ? nil : .design(designs[min(i, designs.count - 1)].id) }
    }

    // MARK: Saved settings

    func keepCell(for f: Finish) {
        guard let c = Engine.testCells.first(where: { $0.name == cell }) else { return }
        var r = c.recipe
        // Solid art keeps its crossed second pass; the squares are drawn once.
        if f == .solid { (r.passes, r.turn) = (solid.passes, solid.turn) }
        keep(r, for: f)
        savedNote = "\(c.name) is now your setting for \(f == .solid ? "solid art" : "photos")."
    }

    func keepCustom() {
        guard let d = design, let r = d.custom else { return }
        keep(r, for: d.finish)
        edit { $0.custom = nil }
    }

    private func keep(_ r: Recipe, for f: Finish) {
        if f == .solid { solid = r } else { photo = r }
        refresh()
    }

    // MARK: Planning

    var isCurrent: Bool { job != nil && jobKey == wanted && !isPlanning }
    /// The outline must be the shape that will be engraved, so not while a plan is being made.
    var canTrace: Bool { !phase.isBusy && connected && isCurrent }
    var canEngrave: Bool { canTrace && problem == nil && unfinished.isEmpty }

    private func key() -> Key? {
        if isTest { return Key(metal: testMetal) }
        guard let d = design else { return nil }
        return Key(file: d.file, changed: Self.changed(d.file), recipe: recipe(of: d), finish: d.finish, invert: d.invert, metal: d.metal)
    }

    /// Pictures for the designs that have not been opened yet.
    private func fillThumbnails() {
        for d in designs {
            let r = recipe(of: d)
            Self.quiet.async { [weak self] in
                guard let art = try? Artwork(d.file),
                      let j = try? Engine.plan(svg: art.svg, recipe: r, finish: d.finish, invert: d.invert, metal: d.metal) else { return }
                DispatchQueue.main.async { if let self, self.thumbnails[d.id] == nil { self.thumbnails[d.id] = j.image } }
            }
        }
    }

    private static func changed(_ url: URL) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
    }

    /// Plan again if anything the plan depends on has changed.
    private func refresh() {
        guard !phase.isBusy else { return }
        let k = key()
        guard k != wanted else { return }
        // Keep showing the old picture of the same design while its new one is made.
        if k?.file != wanted?.file { job = nil }
        wanted = k
        problem = nil
        planning?.cancel()
        guard let k else { job = nil; jobKey = nil; isPlanning = false; return }
        isPlanning = true
        let id = design?.id
        planning = Task {
            // Let a slider, or a program that is still saving, settle first.
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled else { return }
            let got: Result<Job, Error> = await withCheckedContinuation { done in
                Self.planner.async {
                    done.resume(returning: Result {
                        guard let file = k.file, let recipe = k.recipe, let finish = k.finish else {
                            return try Engine.testCard(metal: k.metal)
                        }
                        let art = try Artwork(file)
                        return try Engine.plan(svg: art.svg, recipe: recipe, finish: finish, invert: k.invert, metal: k.metal)
                    })
                }
            }
            guard !Task.isCancelled, wanted == k else { return }
            isPlanning = false
            switch got {
            case .success(let j):
                (job, jobKey) = (j, k)
                if let id { thumbnails[id] = j.image }
            case .failure(let e):
                (job, jobKey) = (nil, nil)
                problem = Self.sentence(e.localizedDescription)
            }
        }
    }

    /// Once a second: has the open design been saved again, and is the laser there?
    private func look() {
        guard !phase.isBusy else { return }
        refresh()
        Self.usb.async {
            let there = Engine.connected
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.phase.isBusy, self.connected != there else { return }
                self.connected = there
            }
        }
    }

    // MARK: The laser

    /// Back to ready after a finished or failed run.
    func settle() { if !phase.isBusy { phase = .ready } }

    func trace() {
        guard canTrace, let size = job?.size else { return }
        let length = 60.0
        let stopper = Stopper(), start = Date()
        begin(stopper, .tracing(left: length))
        Task {
            while case .tracing = phase {
                phase = .tracing(left: max(0, length - Date().timeIntervalSince(start)))
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        Self.laser.async {
            let result = Result { try Engine.trace(size, seconds: length, stop: stopper) }
            DispatchQueue.main.async { self.finish(result, title: "The red light stopped") { .ready } }
        }
    }

    /// FIRES THE LASER. Only the hold button calls this, once it has been held for its full time.
    func engraveAfterHold() {
        guard canEngrave, let job else { return }
        let stopper = Stopper(), start = Date()
        begin(stopper, .engraving(done: 0, total: job.seconds))
        Self.laser.async {
            var last = Date.distantPast
            let result = Result {
                try Engine.engrave(job, stop: stopper) { done, total in
                    guard Date().timeIntervalSince(last) > 0.1 else { return }
                    last = Date()
                    DispatchQueue.main.async { if case .engraving = self.phase { self.phase = .engraving(done: done, total: total) } }
                }
            }
            DispatchQueue.main.async {
                self.finish(result, title: "Engraving stopped") { .done(seconds: Date().timeIntervalSince(start)) }
            }
        }
    }

    func stop() {
        guard phase.isBusy, let stopper else { return }
        stopper.stop()
        stopAsked = true
        phase = .stopping
    }

    private func begin(_ s: Stopper, _ p: Phase) {
        (stopper, stopAsked, phase) = (s, false, p)
        // The Mac must not nap or sleep in the middle of a job.
        awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleSystemSleepDisabled, .latencyCritical], reason: "Running the laser")
    }

    private func finish(_ r: Result<Void, Error>, title: String, _ next: () -> Phase) {
        stopper = nil
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
        switch r {
        case .success:
            phase = next()
        case .failure(let e):
            let text = Self.sentence(e.localizedDescription)
            if text.contains("BEAM MAY STILL BE ON") {
                phase = .failed(title: "Switch the laser off", text: "It did not confirm that the beam is off.")
            } else if stopAsked, text.contains("beam is off") {
                phase = .failed(title: "Stopped", text: "The laser has stopped and the beam is off.")
            } else {
                phase = .failed(title: title, text: text)
            }
        }
        if case .failure(let e) = r, e.localizedDescription.contains("BEAM MAY STILL BE ON") { Self.warn(e.localizedDescription) }
        if quitting {
            quitting = false
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        refresh()
    }

    /// Its own window, because the main one may already be closed. Waits for an answer.
    private static func warn(_ why: String) {
        NSApp.activate()
        let a = NSAlert()
        a.alertStyle = .critical
        a.messageText = "Switch the laser off now"
        a.informativeText = "The laser did not confirm that the beam is off. Use its emergency stop or power switch.\n\n\(sentence(why))"
        a.addButton(withTitle: "I switched it off")
        a.runModal()
    }

    /// Quitting in the middle of a run stops the laser first.
    private var quitting = false
    func mayQuit() -> NSApplication.TerminateReply {
        guard phase.isBusy else { return .terminateNow }
        quitting = true
        stop()
        return .terminateLater
    }

    private static func sentence(_ s: String) -> String {
        guard let first = s.first else { return s }
        return first.uppercased() + s.dropFirst() + (s.hasSuffix(".") ? "" : ".")
    }

    // MARK: Saving

    private func load() {
        if let data = try? Data(contentsOf: Self.settings), let s = try? JSONDecoder().decode(Saved.self, from: data) {
            (designs, solid, photo, testMetal) = (s.designs, s.solid, s.photo, s.testMetal)
            return
        }
        // First run: put the example cards somewhere they can be opened and edited.
        let to = Self.folder.appending(path: "Examples")
        try? FileManager.default.createDirectory(at: to, withIntermediateDirectories: true)
        for (name, metal) in [("Ace of spades", Metal.black), ("Lunavane", .blue), ("Saturn", .red)] {
            guard let from = Bundle.main.url(forResource: name, withExtension: "svg") else { continue }
            let file = to.appending(path: name + ".svg")
            try? FileManager.default.copyItem(at: from, to: file)
            designs.append(Design(file: file.standardizedFileURL, metal: metal))
        }
    }

    private func save() {
        guard !loading else { return }
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        let s = Saved(designs: designs, solid: solid, photo: photo, testMetal: testMetal)
        try? JSONEncoder().encode(s).write(to: Self.settings, options: .atomic)
    }
}
