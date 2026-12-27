import CLightBeam
import AppKit
import SwiftUI

struct Design: Identifiable, Codable, Equatable {
    var id = UUID()
    var file: URL
    var metal: Metal = .black
    var style = Style.automatic
    var invert = false
    /// Set when this design's settings were changed from the saved ones.
    var solid: Recipe?
    var photo: Recipe?
    /// Set once the design has been on a case.
    var casing: Casing?
    var isCasing: Bool { casing?.isOn == true }
    /// On silver it is always the dark parts, and what was chosen for colored cards is kept.
    var marksDark: Bool { metal == .silver || invert }
    var name: String { file.deletingPathExtension().lastPathComponent }

    subscript(f: Finish) -> Recipe? {
        get { f == .solid ? solid : photo }
        set { if f == .solid { solid = newValue } else { photo = newValue } }
    }
}

extension Design {
    private enum Old: String, CodingKey { case finish, custom }

    /// Also reads designs saved when each was either all solid or all photo.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self), old = try decoder.container(keyedBy: Old.self)
        id = try c.decode(UUID.self, forKey: .id)
        file = try c.decode(URL.self, forKey: .file)
        metal = try c.decode(Metal.self, forKey: .metal)
        invert = try c.decode(Bool.self, forKey: .invert)
        style = try c.decodeIfPresent(Style.self, forKey: .style) ?? .automatic
        solid = try c.decodeIfPresent(Recipe.self, forKey: .solid)
        photo = try c.decodeIfPresent(Recipe.self, forKey: .photo)
        casing = try c.decodeIfPresent(Casing.self, forKey: .casing)
        if let f = try old.decodeIfPresent(Finish.self, forKey: .finish), let r = try old.decodeIfPresent(Recipe.self, forKey: .custom) { self[f] = r }
    }
}

enum Phase: Equatable {
    case ready
    case tracing(left: Double)
    case engraving(done: Double, total: Double)
    /// The window for the rotary has the red light and the rotary. The laser is disabled.
    case measuring
    case stopping
    case done(seconds: Double)
    case failed(title: String, text: String)

    var isBusy: Bool {
        switch self {
        case .tracing, .engraving, .measuring, .stopping: true
        default: false
        }
    }
    var isTracing: Bool { if case .tracing = self { true } else { false } }
}

@MainActor
final class Model: ObservableObject {
    enum Choice: Hashable { case design(UUID), testCard }

    private struct Saved: Codable {
        var designs: [Design]
        var solid: Recipe
        var photo: Recipe
        var testMetal: Metal
        /// Set once a silver test card has given it.
        var silver: Recipe?
        var testsSilver: Bool?
        /// Set once something about the rotary has been measured.
        var rotary: RotarySetup?
    }

    /// Everything a plan depends on. A plan is current only while this still matches.
    private struct Key: Equatable {
        var file: URL?
        var changed: Date?
        var solid: Recipe?
        var photo: Recipe?
        var style = Style.automatic
        var invert = false
        var metal: Metal
        /// Only what is engraved: a box with nothing in it yet changes nothing.
        var texts: [TextBox] = []
        /// On a case, nothing else but the file counts.
        var casing: Casing?
    }

    @Published var designs: [Design] = [] { didSet { save() } }
    @Published var solid = Recipe.solid { didSet { save() } }
    @Published var photo = Recipe.photo { didSet { save() } }
    @Published var testMetal = Metal.black { didSet { save() } }
    /// Settings for silver cards, all of them. Nil until a square of the silver test card is picked: only that allows engraving on silver.
    @Published private(set) var silver: Recipe? { didSet { save() } }
    /// The test card is the one for silver.
    @Published private(set) var testsSilver = false { didSet { save() } }
    /// What has been measured on the rotary and the cases. Nothing is, to begin with.
    @Published var rotary = RotarySetup() { didSet { if rotary != oldValue { save() } } }
    /// The window for measuring the rotary is open.
    @Published var isMeasuring = false
    @Published var choice: Choice? {
        // Typing ends on the design it began on.
        willSet { if newValue != choice { select(nil) } }
        didSet { if choice != oldValue { cell = nil; savedNote = ""; settle(); refresh() } }
    }
    @Published var cell: String? { didSet { savedNote = "" } }
    @Published private(set) var savedNote = ""
    @Published private(set) var phase = Phase.ready
    @Published private(set) var job: Job?
    /// The open design on a case. There is never a job at the same time, and only a job can be traced or engraved.
    @Published private(set) var casing: CasingArt?
    @Published private(set) var isPlanning = false
    @Published private(set) var problem: String?
    /// Settings being typed that are not usable yet.
    @Published var unfinished: Set<String> = []
    /// Settings still being typed. 9 and 99 count on the way to 999, so nothing is saved until the
    /// field is left or something else is done. Each comes with the way back to its last finished number.
    var typing: [String: () -> Void] = [:] { didSet { if typing.isEmpty, !oldValue.isEmpty { save(); history.close(); saveTexts() } } }
    /// Goes up when a setting changes other than by its own field, so the fields show it afresh.
    @Published private(set) var rewrites = 0
    @Published private(set) var thumbnails: [UUID: NSImage] = [:]
    /// The settings each design used when it was last planned.
    @Published private(set) var finishes: [UUID: [Finish]] = [:]
    @Published private(set) var connected = false
    /// Files that couldn't be read, until the person has been told.
    @Published var unreadable: [Unreadable] = []
    struct Unreadable: Equatable {
        /// Where the file is now.
        let file: URL
        /// The design whose text it was, or nil for the settings.
        let design: String?
        /// False when it is still in the way, so it must not be overwritten.
        let moved: Bool
    }
    /// False when an unreadable settings file is still in the way: it must not be overwritten.
    private(set) var canSave = true

    /// The text on each design.
    @Published private(set) var texts: [UUID: [TextBox]] = [:]
    /// The text that is selected, and whether it is being typed in.
    @Published var textID: UUID?
    @Published var isWriting = false
    /// A text is being dragged. Planning waits for the end of it.
    @Published var isDragging = false
    /// What the last plan said of each text.
    @Published private(set) var facts: [UUID: TextFacts] = [:]
    /// The design without its text, to show under text that is changing.
    @Published private(set) var bare: NSImage?
    /// The object the open design goes on, mm.
    @Published var objectSize = Engine.card
    /// The texts in the picture of the finished card.
    private(set) var shownTexts: [TextBox] = []
    private(set) var history = TextHistory()
    private var bareKey: Key?
    private var unsaved: Set<UUID> = [], blocked: Set<UUID> = []
    private var saving: Task<Void, Never>?
    private let store: TextStore

    let sounds = Sounds()
    /// What the red light goes around. Every trace starts with the artwork, if there is any.
    @Published private(set) var around = Around.art
    private var tracer: Tracer?
    /// The open design can be read, and engraves nothing. The card it goes on can still be traced.
    @Published private(set) var isEmpty = false
    /// When the laser last reported that it is engraving.
    private var heard = Date.distantPast
    private var jobKey: Key?
    private var wanted: Key?
    private var planning: Task<Void, Never>?
    /// Stops what the laser is doing.
    private var halt: (() -> Void)?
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
        store = TextStore(folder: Self.folder.appending(path: "Text"))
        load()
        for d in designs { loadTexts(d) }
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
    var isCasing: Bool { design?.isCasing == true }
    var metal: Metal { isTest ? (testsSilver ? .silver : testMetal) : design?.metal ?? .black }
    var testCells: [TestCell] { testsSilver ? Engine.silverCells : Engine.testCells }
    func saved(_ f: Finish) -> Recipe { f == .solid ? solid : photo }
    func recipe(_ f: Finish, of d: Design) -> Recipe { d.metal == .silver ? silver ?? .silver : d[f] ?? saved(f) }
    func finishes(of d: Design) -> [Finish] { finishes[d.id] ?? [Artwork.isPicture(d.file) ? .photo : .solid] }

    /// Change one design, or the open one.
    func edit(_ id: UUID? = nil, _ change: (inout Design) -> Void) {
        guard !phase.isBusy, let id = id ?? design?.id, let i = designs.firstIndex(where: { $0.id == id }) else { return }
        var d = designs[i]
        change(&d)
        for f in Finish.allCases where d[f] == saved(f) { d[f] = nil }
        let old = designs[i]
        guard d != old else { return }
        designs[i] = d
        settle()
        refresh()
        // Not for the settings: those come from the fields themselves.
        if (d.style, d.invert) != (old.style, old.invert) { doneTyping() }
    }

    /// Anything but typing ends the typing, so what is shown gets saved.
    private func doneTyping() {
        guard unfinished.isEmpty, !typing.isEmpty else { return }
        typing = [:]
        rewrites += 1
    }

    /// Puts the open design on a case, or back on a card. It remembers how it was on both.
    func setCasing(_ on: Bool) {
        guard let d = design, d.isCasing != on, !on || !Self.isBlank(d.file) else { return }
        select(nil)
        edit { d in
            if d.casing == nil { d.casing = Casing() }
            d.casing?.isOn = on
        }
        doneTyping()
    }

    func editCasing(_ change: (inout Casing.Layout) -> Void) {
        edit { d in
            guard var l = d.casing?.layout else { return }
            change(&l)
            d.casing?.layout = l
        }
    }

    var passes: Int { design?.casing?.passes ?? Casing.usual }
    var cleaning: Int { design?.casing?.cleaning ?? Casing.usual }
    func setCleaning(_ n: Int) { edit { $0.casing?.cleaning = n == Casing.usual ? nil : n } }
    func setPasses(_ n: Int) { edit { $0.casing?.passes = n == Casing.usual ? nil : n } }

    /// Reads the art again for a good first layout.
    func resetCasing() {
        edit { $0.casing?.layout = nil }
        rewrites += 1
        doneTyping()
    }

    func setMetal(_ m: Metal) {
        guard !phase.isBusy else { return }
        if isTest { if !testsSilver, m != .silver { testMetal = m; settle(); refresh() } } else { edit { $0.metal = m } }
        doneTyping()
    }

    /// Which test card is open: the one for colored cards, or the one for silver.
    func testSilver(_ on: Bool) {
        guard isTest, !phase.isBusy, on != testsSilver else { return }
        testsSilver = on
        cell = nil
        settle()
        refresh()
    }

    /// Changes the settings that came from a square. It never makes the first ones.
    func setSilver(_ change: (inout Recipe) -> Void) {
        guard !phase.isBusy, var r = silver else { return }
        change(&r)
        guard r != silver else { return }
        silver = r
        settle()
        refresh()
    }

    /// Opens the test card for silver.
    func openSilverTest() {
        guard !phase.isBusy else { return }
        choice = .testCard
        testSilver(true)
    }

    @discardableResult
    func add(_ urls: [URL]) -> Bool {
        let good = urls.filter { Artwork.types.contains($0.pathExtension.lowercased()) }
        guard !phase.isBusy, !good.isEmpty else { return false }
        for u in good.map(\.standardizedFileURL) {
            if let had = designs.first(where: { $0.file == u }) {
                choice = .design(had.id)
            } else {
                // On what the open design is on.
                let d = Design(file: u, metal: design?.metal ?? .black, casing: isCasing && !Artwork.isPicture(u) && !Self.isBlank(u) ? Casing() : nil)
                designs.append(d)
                loadTexts(d)
                choice = .design(d.id)
            }
        }
        doneTyping()
        return true
    }

    /// The sample goes where it can be opened and edited, as the example cards do.
    func addCasingSample() {
        guard !phase.isBusy, let from = Bundle.main.url(forResource: "Casing sample", withExtension: "svg") else { return }
        let folder = Self.folder.appending(path: "Examples"), file = folder.appending(path: "Casing sample.svg")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        if !FileManager.default.fileExists(atPath: file.path) { try? FileManager.default.copyItem(at: from, to: file) }
        if add([file]) { setCasing(true) }
    }

    /// Takes a design off the list. The file stays where it is.
    func remove(_ id: UUID) {
        guard !phase.isBusy, let i = designs.firstIndex(where: { $0.id == id }) else { return }
        let wasOpen = choice == .design(id)
        if wasOpen { select(nil) }
        saveTexts(now: true)
        (texts[id], history) = (nil, { var h = history; h.forget(id); return h }())
        designs.remove(at: i)
        thumbnails[id] = nil
        finishes[id] = nil
        if wasOpen { choice = designs.isEmpty ? nil : .design(designs[min(i, designs.count - 1)].id) }
        doneTyping()
    }

    // MARK: Saved settings

    func keepCell(for f: Finish) {
        guard !testsSilver, let c = Engine.testCells.first(where: { $0.name == cell }) else { return }
        var r = c.recipe
        // The solid half of each square is drawn twice, crossed, and the photo half once.
        if f == .solid { (r.passes, r.turn) = (2, 90) }
        keep(r, for: f)
        savedNote = "\(c.name) is now your setting for \(f.name.lowercased())."
        doneTyping()
    }

    func keepSilverCell() {
        guard testsSilver, let c = Engine.silverCells.first(where: { $0.name == cell }) else { return }
        silver = c.recipe
        settle()
        refresh()
        rewrites += 1
        savedNote = "\(c.name) is now your setting for silver cards."
        doneTyping()
    }

    func resetCustom(_ f: Finish) {
        edit { $0[f] = nil }
        rewrites += 1
        doneTyping()
    }

    func keepCustom(_ f: Finish) {
        guard let d = design, let r = d[f] else { return }
        keep(r, for: f)
        edit { $0[f] = nil }
        doneTyping()
    }

    private func keep(_ r: Recipe, for f: Finish) {
        if f == .solid { solid = r } else { photo = r }
        refresh()
    }

    // MARK: Text. The rest is in Writing.swift.

    /// Every change to text comes through here, so none can miss the plan, the history or the file.
    func change(burst: String? = nil, evenBusy: Bool = false, _ f: (inout [TextBox]) -> Void) {
        guard evenBusy || !phase.isBusy, let id = design?.id else { return }
        let old = texts[id] ?? []
        var new = old
        f(&new)
        new = new.map(\.held)
        guard new != old else { return }
        texts[id] = new
        // A drag is one step from its start to its end, however long it takes.
        history.add(id, old, new, burst: isDragging ? "drag" : burst)
        changed(id)
    }

    private func changed(_ id: UUID) {
        unsaved.insert(id)
        settle()
        refresh()
        saveTexts()
    }

    func closeStep() { history.close() }
    func planNow() { if isPlanning { replan(after: 0) } }

    func undoText() { go { $0.undo() } to: { $0.before } }
    func redoText() { go { $0.redo() } to: { $0.after } }

    private func go(_ step: (inout TextHistory) -> TextHistory.Step?, to: (TextHistory.Step) -> [TextBox]) {
        guard !phase.isBusy, !isDragging, !isCasing, let s = step(&history) else { return }
        // A step on another design opens it, so nothing changes out of sight.
        if design?.id != s.design { choice = .design(s.design) }
        texts[s.design] = to(s)
        if text == nil { (isWriting, textID) = (false, nil) }
        rewrites += 1
        changed(s.design)
    }

    private func loadTexts(_ d: Design) {
        switch store.load(d.file) {
        case .texts(let t): texts[d.id] = t
        case .unreadable(let f, let moved):
            unreadable.append(Unreadable(file: f, design: d.name, moved: moved))
            if !moved { blocked.insert(d.id) }
        }
    }

    /// Soon, or at once. Numbers that are still being typed wait, as the settings do.
    func saveTexts(now: Bool = false) {
        saving?.cancel()
        guard !unsaved.isEmpty, now || typing.isEmpty && !isDragging else { return }
        guard now else {
            saving = Task {
                try? await Task.sleep(for: .milliseconds(400))
                if !Task.isCancelled, typing.isEmpty, !isDragging { saveTexts(now: true) }
            }
            return
        }
        for id in unsaved where !blocked.contains(id) {
            guard let d = designs.first(where: { $0.id == id }) else { continue }
            // It stays on the list if this fails, and is tried again with the next change.
            if (try? store.save(texts[id] ?? [], of: d.file)) != nil { unsaved.remove(id) }
        }
    }

    /// Where cards with only text are kept.
    static var cards: URL { folder.appending(path: "Text cards").standardizedFileURL }
    static func isBlank(_ file: URL) -> Bool { file.deletingLastPathComponent().standardizedFileURL.path == cards.path }

    // MARK: Planning

    var isCurrent: Bool { (job != nil || casing != nil) && jobKey == wanted && !isPlanning }
    /// The outline must be the shape that will be engraved, so not while a plan is being made.
    /// Never for a case: that needs the rotary.
    var canTrace: Bool { !isCasing && casing == nil && !phase.isBusy && connected && (isCurrent || isEmpty && !isPlanning) && unfinished.isEmpty }
    var canEngrave: Bool { canTrace && isCurrent && problem == nil }
    var hasOutline: Bool { isCurrent && job?.outline.isEmpty == false }

    private func key() -> Key? {
        if isTest { return Key(metal: metal) }
        guard let d = design else { return nil }
        if d.isCasing {
            var c = d.casing
            c?.passes = nil // These two don't change the art.
            c?.cleaning = nil
            return Key(file: d.file, changed: Self.changed(d.file), metal: .black, casing: c)
        }
        return Key(file: d.file, changed: Self.changed(d.file), solid: recipe(.solid, of: d), photo: recipe(.photo, of: d), style: d.style, invert: d.marksDark, metal: d.metal,
                   texts: (texts[d.id] ?? []).filter { !Lettering.of($0).isEmpty })
    }

    /// Pictures for the designs that have not been opened yet.
    private func fillThumbnails() {
        // The open one gets its picture from its plan.
        for d in designs where d.id != design?.id {
            if d.isCasing {
                Self.quiet.async { [weak self] in
                    guard let art = try? Artwork(d.file), let c = try? CasingArt(art.svg, d.casing?.layout) else { return }
                    DispatchQueue.main.async {
                        guard let self, self.thumbnails[d.id] == nil, self.designs.contains(d) else { return }
                        self.thumbnails[d.id] = c.image
                    }
                }
                continue
            }
            let solid = recipe(.solid, of: d), photo = recipe(.photo, of: d), texts = (texts[d.id] ?? []).compactMap(Lettered.init)
            Self.quiet.async { [weak self] in
                guard let art = try? Artwork(d.file),
                      let j = try? Engine.plan(svg: art.svg, texts: texts, solid: solid, photo: photo, style: d.style, invert: d.marksDark, metal: d.metal) else { return }
                DispatchQueue.main.async {
                    guard let self, self.thumbnails[d.id] == nil, self.designs.contains(where: { $0.id == d.id }) else { return }
                    (self.thumbnails[d.id], self.finishes[d.id]) = (j.image, j.finishes)
                }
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
        if k?.file != wanted?.file || (k?.casing == nil) != (wanted?.casing == nil) { job = nil; casing = nil; facts = [:]; bare = nil; bareKey = nil; shownTexts = [] }
        // Let a slider, or a program that is still saving, settle first. Typing takes a little longer.
        let pause = k?.texts == wanted?.texts ? 120 : 300
        wanted = k
        problem = nil
        isEmpty = false
        replan(after: pause)
    }

    private func replan(after pause: Int) {
        planning?.cancel()
        guard let k = wanted else { job = nil; casing = nil; jobKey = nil; isPlanning = false; return }
        isPlanning = true
        // The end of the drag starts it.
        if isDragging { return }
        if let c = k.casing { return wrap(k, c, after: pause) }
        let id = design?.id, texts = k.texts.compactMap(Lettered.init)
        var art = k
        art.texts = []
        let hasBare = bareKey == art, isBlank = k.file.map(Self.isBlank) ?? false
        planning = Task { [art] in
            try? await Task.sleep(for: .milliseconds(pause))
            guard !Task.isCancelled else { return }
            @MainActor func plan(_ texts: [Lettered]) async -> (Result<Job, Error>, CGSize?) {
                await withCheckedContinuation { done in
                    Self.planner.async {
                        var size: CGSize?
                        let got = Result {
                            guard let file = k.file, let solid = k.solid, let photo = k.photo else {
                                return try Engine.testCard(metal: k.metal)
                            }
                            let art = try Artwork(file)
                            size = Engine.size(of: art.svg)
                            return try Engine.plan(svg: art.svg, texts: texts, solid: solid, photo: photo, style: k.style, invert: k.invert, metal: k.metal)
                        }
                        done.resume(returning: (got, size))
                    }
                }
            }
            if !texts.isEmpty, !hasBare {
                // The art alone comes first, to show under text that is being changed. It may be empty.
                let (got, size) = await plan([])
                guard !Task.isCancelled, wanted == k else { return }
                (bare, bareKey) = ((try? got.get())?.image, art)
                if let size { objectSize = size }
            }
            let (got, size) = await plan(texts)
            guard !Task.isCancelled, wanted == k else { return }
            isPlanning = false
            if let size { objectSize = size }
            shownTexts = k.texts
            switch got {
            case .success(let j):
                (job, jobKey) = (j, k)
                facts = j.facts
                // A problem stops the engraving, and the picture stays.
                if k.metal == .silver, k.file != nil {
                    problem = silver == nil ? "Engrave the silver test card first and pick its best square. Nothing is known yet about how your silver cards mark."
                        : j.finishes.contains(.photo) ? "Photos and fades can't be engraved on silver yet. Shapes and text can."
                        : nil
                }
                if texts.isEmpty { (bare, bareKey) = (j.image, art) }
                if let id { (thumbnails[id], finishes[id]) = (j.image, j.finishes) }
            case .failure(let e):
                (job, jobKey) = (nil, nil)
                facts = [:]
                if texts.isEmpty { (bare, bareKey) = (nil, art) }
                if isBlank, let id { thumbnails[id] = nil }
                let said = e.localizedDescription
                isEmpty = size != nil && said.contains("nothing")
                problem = isBlank && texts.isEmpty ? "There is nothing to engrave yet. Add some text."
                    // The engine speaks of artwork, and here there is only text.
                    : isBlank && said.contains("nothing") ? "The text is off the card, so there is nothing to engrave."
                    : Self.sentence(said)
            }
        }
    }

    /// The same for a case. Nothing here makes a job.
    private func wrap(_ k: Key, _ c: Casing, after pause: Int) {
        let id = design?.id
        planning = Task {
            try? await Task.sleep(for: .milliseconds(pause))
            guard !Task.isCancelled else { return }
            let got: Result<CasingArt, Error> = await withCheckedContinuation { done in
                Self.planner.async {
                    done.resume(returning: Result {
                        guard let file = k.file else { throw EngineError("There is no design.") }
                        if Artwork.isPicture(file) { throw EngineError("Photos can't go on a casing. Use an SVG with shapes.") }
                        return try CasingArt(Artwork(file).svg, c.layout)
                    })
                }
            }
            guard !Task.isCancelled, wanted == k, let id, let i = designs.firstIndex(where: { $0.id == id }) else { return }
            isPlanning = false
            (job, bare, bareKey, shownTexts) = (nil, nil, nil, [])
            switch got {
            case .success(let art):
                if c.layout == nil {
                    designs[i].casing?.layout = art.layout
                    wanted = key()
                    rewrites += 1
                }
                (casing, jobKey) = (art, wanted)
                thumbnails[id] = art.image
            case .failure(let e):
                (casing, jobKey) = (nil, nil)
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
        guard canTrace, !isCasing else { return }
        let job = isCurrent ? job : nil, card = job?.size ?? objectSize
        around = hasOutline ? .art : .card
        let length = 60.0
        let tracer = Tracer(around), start = Date()
        begin(tracer.stop, .tracing(left: length))
        self.tracer = tracer
        sounds.play(.ping)
        sounds.keep(.ping, every: 3) { [weak self] in if case .tracing = self?.phase { true } else { false } }
        Task {
            while case .tracing = phase {
                phase = .tracing(left: max(0, length - Date().timeIntervalSince(start)))
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        Self.laser.async {
            let result = Result { try tracer.run(job, on: card, seconds: length) }
            DispatchQueue.main.async { self.finish(result, title: "The red light stopped", sound: .stopped) { .ready } }
        }
    }

    /// Moves the red light to the other shape. Only while it is tracing: this never starts it.
    func show(_ a: Around) {
        guard case .tracing = phase, let tracer, a != around, a == .card || hasOutline else { return }
        around = a
        tracer.show(a)
    }

    /// FIRES THE LASER. Only the hold button calls this, once it has been held for its full time.
    func engraveAfterHold() {
        guard canEngrave, !isCasing, let job else { return }
        let stopper = Stopper(), start = Date()
        begin(stopper.stop, .engraving(done: 0, total: job.seconds))
        heard = .distantPast
        // The beat is only for a laser that has just reported progress.
        sounds.keep(.beat, every: 4) { [weak self] in self.map { Date().timeIntervalSince($0.heard) < 3 } ?? false }
        Self.laser.async {
            var last = Date.distantPast
            let result = Result {
                try Engine.engrave(job, stop: stopper) { done, total in
                    guard Date().timeIntervalSince(last) > 0.1 else { return }
                    last = Date()
                    DispatchQueue.main.async {
                        guard case .engraving = self.phase else { return }
                        // The first report means that the laser is running.
                        if self.heard == .distantPast { self.sounds.play(.start) }
                        self.heard = Date()
                        self.phase = .engraving(done: done, total: total)
                    }
                }
            }
            DispatchQueue.main.async {
                self.finish(result, title: "Engraving stopped", sound: .finish) { .done(seconds: Date().timeIntervalSince(start)) }
            }
        }
    }

    /// Red light and rotary, never the laser. Only a hold button in the window for the rotary leads here.
    func measureAfterHold(_ desk: Desk, turns: Bool, tell: @escaping @MainActor (LbDeskEvent) -> Void, end: @escaping @MainActor (_ title: String, _ text: String?) -> Void) {
        guard isMeasuring, !phase.isBusy, connected else { return }
        begin(desk.stop, .measuring)
        let setup = rotary
        Self.laser.async {
            let r = Result { try desk.run(setup, turns: turns) { e in DispatchQueue.main.async { MainActor.assumeIsolated { tell(e) } } } }
            DispatchQueue.main.async { MainActor.assumeIsolated {
                if let awake = self.awake { ProcessInfo.processInfo.endActivity(awake) }
                (self.halt, self.awake, self.phase) = (nil, nil, .ready)
                // An alarm may have begun when the board first stopped answering. It ends here, also with sounds turned off,
                // unless the board never confirmed that it stopped.
                if case .failure(let e) = r, e.localizedDescription.contains("switch the laser off") {} else { self.sounds.quiet() }
                switch r {
                case .success:
                    self.sounds.play(.stopped)
                    end("Finished", nil)
                case .failure(let e):
                    let why = e.localizedDescription
                    if why.contains("switch the laser off") {
                        end(Measuring.danger, Self.sentence(why))
                        self.sounds.alarm()
                        Self.warn(why, turns ? "The laser did not confirm that the rotary has stopped." : "The laser did not confirm that the red light is off.")
                        self.sounds.quiet()
                    } else if self.stopAsked {
                        end("Stopped", nil)
                        self.sounds.play(.stopped)
                    } else {
                        end("The measuring stopped", Self.sentence(why))
                        self.sounds.play(.problem)
                    }
                }
                self.answerQuit()
                self.refresh()
            } }
        }
    }

    func stop() {
        guard phase.isBusy, let halt else { return }
        halt()
        stopAsked = true
        phase = .stopping
    }

    private func begin(_ stop: @escaping () -> Void, _ p: Phase) {
        // Text is locked while the laser moves. This changes nothing that is engraved.
        select(nil)
        (halt, stopAsked, phase) = (stop, false, p)
        // The Mac must not nap or sleep in the middle of a job.
        awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleSystemSleepDisabled, .latencyCritical], reason: "Running the laser")
    }

    private func finish(_ r: Result<Void, Error>, title: String, sound: Sound, _ next: () -> Phase) {
        (halt, tracer) = (nil, nil)
        sounds.rest()
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
        switch r {
        case .success:
            phase = next()
            sounds.play(sound)
        case .failure(let e):
            let text = Self.sentence(e.localizedDescription)
            if text.contains("BEAM MAY STILL BE ON") {
                phase = .failed(title: "Switch the laser off", text: "It did not confirm that the beam is off.")
                sounds.alarm()
            } else if stopAsked, text.contains("beam is off") {
                phase = .failed(title: "Stopped", text: "The laser has stopped and the beam is off.")
                sounds.play(.stopped)
            } else {
                phase = .failed(title: title, text: text)
                sounds.play(.problem)
            }
        }
        if case .failure(let e) = r, e.localizedDescription.contains("BEAM MAY STILL BE ON") {
            Self.warn(e.localizedDescription)
            sounds.quiet()
        }
        answerQuit()
        refresh()
    }

    private func answerQuit() {
        guard quitting else { return }
        quitting = false
        NSApp.reply(toApplicationShouldTerminate: true)
    }

    /// Its own window, because the main one may already be closed. Waits for an answer.
    private static func warn(_ why: String, _ what: String = "The laser did not confirm that the beam is off.") {
        NSApp.activate()
        let a = NSAlert()
        a.alertStyle = .critical
        a.messageText = "Switch the laser off now"
        a.informativeText = "\(what) Use its emergency stop or power switch.\n\n\(sentence(why))"
        a.addButton(withTitle: "I switched it off")
        a.runModal()
    }

    /// Quitting in the middle of a run stops the laser first.
    private var quitting = false
    func mayQuit() -> NSApplication.TerminateReply {
        // 1 and 10 counted on the way to 101, and must not be what is saved.
        for name in unfinished { typing[name]?() }
        typing = [:]
        select(nil)
        saveTexts(now: true)
        guard phase.isBusy else { return .terminateNow }
        quitting = true
        stop()
        return .terminateLater
    }

    static func sentence(_ s: String) -> String {
        guard let first = s.first else { return s }
        return first.uppercased() + s.dropFirst() + (s.hasSuffix(".") ? "" : ".")
    }

    // MARK: Saving

    private func load() {
        do {
            let s = try JSONDecoder().decode(Saved.self, from: Data(contentsOf: Self.settings))
            (designs, solid, photo, testMetal, silver, testsSilver) = (s.designs, s.solid, s.photo, s.testMetal, s.silver, s.testsSilver ?? false)
            rotary = s.rotary ?? RotarySetup()
            return
        } catch CocoaError.fileReadNoSuchFile {
            // The first run.
        } catch {
            let kept = TextStore.aside(Self.settings)
            canSave = kept != nil
            unreadable.append(Unreadable(file: kept ?? Self.settings, design: nil, moved: canSave))
        }
        // Put the example cards somewhere they can be opened and edited.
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
        guard !loading, canSave, typing.isEmpty else { return }
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        let s = Saved(designs: designs, solid: solid, photo: photo, testMetal: testMetal, silver: silver, testsSilver: testsSilver ? true : nil, rotary: rotary == RotarySetup() ? nil : rotary)
        try? JSONEncoder().encode(s).write(to: Self.settings, options: .atomic)
    }
}
