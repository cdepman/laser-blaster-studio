import AppKit
import CLightBeam

struct EngineError: LocalizedError {
    let errorDescription: String?
    init(_ text: String) { errorDescription = text }

    /// Text from the engine, which this frees.
    init(taking text: UnsafeMutablePointer<CChar>?) {
        errorDescription = text.map { String(cString: $0) } ?? "Something went wrong."
        lb_free_text(text)
    }
}

/// How to engrave. Saved with the app's settings.
struct Recipe: Codable, Equatable {
    var speed: Double
    var power: Double
    var khz: Double
    var ns: Int
    var pitch: Double
    var passes: Int
    var turn: Double

    /// Proven on these cards in LightBurn: fine lines, crossed.
    static let solid = Recipe(speed: 2000, power: 30, khz: 60, ns: 100, pitch: 0.03, passes: 2, turn: 90)
    static let photo = Recipe(speed: 2000, power: 30, khz: 60, ns: 100, pitch: 0.05, passes: 1, turn: 0)
    /// For dark marks on silver, until a square of its test card is picked. Not proven.
    static let silver = Engine.silverCells.first { $0.name == "C1" }?.recipe ?? Recipe(speed: 1500, power: 45, khz: 200, ns: 9, pitch: 0.0024, passes: 1, turn: 0)
}

/// The two ways to mark a card, each with its own settings: lines for shapes, and dots for photos.
enum Finish: String, Codable, CaseIterable {
    case solid, photo
    var name: String { self == .solid ? "Shapes and text" : "Photos and fades" }
}

/// Whether the app decides which parts of the art are which.
enum Style: UInt8, Codable, CaseIterable { case automatic, shapes, dots }

/// What the red light goes around.
enum Around: String, CaseIterable {
    case card, art
    var name: String { self == .card ? "Card edge" : "Artwork" }
}

enum Metal: String, Codable, CaseIterable {
    case black, blue, red, gold, silver
    /// The laser takes the color off all of these. Silver has none, so it is marked dark instead.
    static let colored: [Metal] = [.black, .blue, .red, .gold]
    var name: String { rawValue.capitalized }
    var rgb: (UInt8, UInt8, UInt8) {
        switch self {
        case .black: (27, 28, 31)
        case .blue: (23, 64, 127)
        case .red: (134, 31, 40)
        case .gold: (176, 134, 44)
        case .silver: (200, 202, 205)
        }
    }
    /// What the laser leaves: bare aluminum, or a dark mark on silver.
    var mark: (UInt8, UInt8, UInt8) { self == .silver ? (48, 47, 46) : (214, 214, 210) }
}

struct Pulse: Identifiable {
    let ns: Int, fullKHz: Double, maxKHz: Double
    var id: Int { ns }

    static let all: [Pulse] = {
        var out: [Pulse] = [], p = LbPulse()
        while lb_pulse(out.count, &p) { out.append(Pulse(ns: Int(p.ns), fullKHz: p.full_khz, maxKHz: p.max_khz)) }
        return out
    }()
}

/// Detail too fine to engrave cleanly, in mm from the top left of the card.
struct Spot { let box: CGRect, isGap: Bool }

/// What the plan found out about one text on its design.
struct TextFacts: Equatable {
    /// It lies over a photo or a fade.
    var overPhoto = false
    /// It lies on art that is engraved too, with no clear space, so it can't be read.
    var isLost = false
    var isThin = false, isTight = false
    /// What makes every stroke wide enough, mm.
    var add = 0.0
}

/// A text, ready for the engine.
struct Lettered: @unchecked Sendable {
    let id: UUID
    fileprivate var verbs: [UInt8] = [], points: [Double] = [], corners: [Double] = []
    fileprivate let clear: UInt8, clearMM: Double, thicker: Double

    /// Nil if there is nothing in it to engrave.
    init?(_ t: TextBox) {
        let l = Lettering.of(t)
        guard !l.isEmpty else { return nil }
        id = t.id
        (clear, clearMM, thicker) = (t.clear.map { $0 == .off ? 1 : $0 == .outline ? 2 : 3 } ?? 0, t.clearMM, t.thicker)
        corners = Lettering.corners(l.full, t).flatMap { [$0.x, $0.y] }
        let (v, p) = Self.pieces(l.path, t.place)
        (verbs, points) = (v, p)
    }

    /// A path as the engine reads it.
    private static func pieces(_ path: CGPath, _ place: CGAffineTransform) -> ([UInt8], [Double]) {
        var verbs: [UInt8] = [], points: [Double] = []
        path.applyWithBlock { e in
            let n: Int
            switch e.pointee.type {
            case .moveToPoint: (n, _) = (1, verbs.append(0))
            case .addLineToPoint: (n, _) = (1, verbs.append(1))
            case .addQuadCurveToPoint: (n, _) = (2, verbs.append(2))
            case .addCurveToPoint: (n, _) = (3, verbs.append(3))
            case .closeSubpath: (n, _) = (0, verbs.append(4))
            @unknown default: n = 0
            }
            for i in 0..<n {
                let p = e.pointee.points[i].applying(place)
                points += [p.x, p.y]
            }
        }
        return (verbs, points)
    }

    /// The same as SVG, on the object: first what stays bare, then the letters.
    static func svg(_ t: TextBox, clear: TextBox.Clear, letters: String, ground: String) -> (bare: String, letters: String) {
        let l = Lettering.of(t)
        guard !l.isEmpty else { return ("", "") }
        func draw(_ path: CGPath, _ color: String, _ wide: Double) -> String {
            let (verbs, points) = pieces(path, t.place)
            var d = "", at = 0
            for v in verbs {
                let n = [1, 1, 2, 3, 0][Int(v)]
                d += ["M", "L", "Q", "C", "Z"][Int(v)] + points[at..<at + 2 * n].map { String(format: "%.4f", $0) }.joined(separator: " ")
                at += 2 * n
            }
            let stroke = wide > 0 ? "stroke:\(color);stroke-width:\(wide);stroke-linejoin:round;stroke-linecap:round" : "stroke:none"
            return #"<path d="\#(d)" style="fill:\#(color);fill-rule:nonzero;\#(stroke)"/>"#
        }
        let bare = switch clear {
        case .off: ""
        case .outline: draw(l.path, ground, 2 * t.clearMM + t.thicker)
        case .box: draw(CGPath(rect: l.full, transform: nil), ground, 2 * t.clearMM)
        }
        return (bare, draw(l.path, letters, t.thicker))
    }
}

/// A planned engraving. What is previewed is exactly what is engraved.
final class Job: @unchecked Sendable {
    fileprivate let raw: OpaquePointer
    let image: NSImage
    let seconds: Double
    let size: CGSize
    let page: CGSize
    let fitted: CGSize
    let spots: [Spot]
    let edge: Double
    let hasLinkedPicture: Bool
    /// The page around a card was left out.
    let isCropped: Bool
    /// The settings it uses, shapes first.
    let finishes: [Finish]
    /// How much of the dye a filled area should lose, from 0 to 1. An estimate.
    let strength: Double
    /// For each text on it.
    let facts: [UUID: TextFacts]
    /// The closed shapes that the red light follows, in mm from the top left of the card.
    let outline: [[CGPoint]]

    fileprivate init(_ raw: OpaquePointer, _ metal: Metal, _ texts: [Lettered] = []) {
        self.raw = raw
        var facts: [UUID: TextFacts] = [:]
        for (n, t) in texts.enumerated() {
            var f = LbTextFacts()
            if lb_text_facts(raw, n, &f) { facts[t.id] = TextFacts(overPhoto: f.over_photo, isLost: f.lost, isThin: f.thin, isTight: f.tight, add: f.add) }
        }
        self.facts = facts
        var outline: [[CGPoint]] = [], x = 0.0, y = 0.0
        while lb_outline(raw, outline.count, 0, &x, &y) {
            var shape: [CGPoint] = []
            while lb_outline(raw, outline.count, shape.count, &x, &y) { shape.append(CGPoint(x: x, y: y)) }
            outline.append(shape)
        }
        self.outline = outline
        let i = lb_info(raw)
        seconds = i.seconds
        size = CGSize(width: i.width, height: i.height)
        page = CGSize(width: i.page_w, height: i.page_h)
        fitted = CGSize(width: i.fitted_w, height: i.fitted_h)
        edge = i.edge
        hasLinkedPicture = i.linked
        isCropped = i.cropped
        finishes = (i.solid ? [.solid] : []) + (i.photo ? [.photo] : [])
        strength = i.strength
        spots = UnsafeBufferPointer(start: i.spots, count: i.spot_count).map {
            Spot(box: CGRect(x: $0.x, y: $0.y, width: $0.w, height: $0.h), isGap: $0.gap)
        }
        let whole = CGRect(origin: .zero, size: size)
        let done = Burn(raw, whole, scale: Burn.fine / max(i.width, i.height)).draw(at: i.seconds, on: metal)
        image = done.map { NSImage(cgImage: $0, size: whole.size) } ?? NSImage()
    }

    /// A picture of part of the card, in mm, at `scale` pixels to the mm.
    func burn(_ area: CGRect, scale: Double) -> Burn { Burn(raw, area, scale: scale) }

    /// Where the laser is at a time, in mm from the top left of the card.
    func laser(at seconds: Double) -> CGPoint? {
        var x = 0.0, y = 0.0
        return lb_burn_at(raw, seconds, &x, &y) ? CGPoint(x: x, y: y) : nil
    }

    deinit { lb_free_job(raw) }
}

/// What a card should look like at any moment of a job, worked out from every pulse. Use each one
/// from one thread at a time.
final class Burn: @unchecked Sendable {
    /// Pixels on the long side of a card.
    static let fine = 1400.0
    private let raw: OpaquePointer?
    private let width: Int, height: Int

    fileprivate init(_ job: OpaquePointer, _ area: CGRect, scale: Double) {
        (width, height) = (Int((area.width * scale).rounded()), Int((area.height * scale).rounded()))
        raw = lb_burn_new(job, area.minX, area.minY, width, height, 1 / scale)
    }

    deinit { lb_burn_free(raw) }

    func draw(at seconds: Double, on metal: Metal) -> CGImage? {
        guard let raw else { return nil }
        var data = Data(count: width * height * 4)
        let c = metal.rgb, m = metal.mark
        let ok = data.withUnsafeMutableBytes { lb_burn_draw(raw, seconds, [c.0, c.1, c.2], [m.0, m.1, m.2], $0.bindMemory(to: UInt8.self).baseAddress) }
        guard ok, let bytes = CGDataProvider(data: data as CFData), let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: bytes, decode: nil,
            shouldInterpolate: true, intent: .defaultIntent)
    }
}

final class Stopper: @unchecked Sendable {
    fileprivate let raw: OpaquePointer = lb_stop_new()
    func stop() { lb_stop(raw) }
    deinit { lb_stop_free(raw) }
}

/// A session of measuring the rotary: red light and turning, with the laser disabled.
final class Desk: @unchecked Sendable {
    private let raw: OpaquePointer = lb_desk_new()
    deinit { lb_desk_free(raw) }

    enum Shape: Int32 { case dark = -1, line, outline, ruler }
    enum Saw: UInt8 { case nothing, aLittle, tooMuch }

    func stop() { lb_desk_stop(raw) }
    func hold(_ down: Bool) { lb_desk_hold(raw, down) }
    func show(_ s: Shape) { lb_desk_show(raw, s.rawValue) }
    func turn(_ steps: Int, gentle: Bool) { lb_desk_turn(raw, UInt32(clamping: steps), gentle) }
    func cross() { lb_desk_cross(raw) }
    func saw(_ s: Saw) { lb_desk_saw(raw, s.rawValue) }
    func finish() { lb_desk_finish(raw) }

    /// TURNS THE ROTARY. Blocks until it is over. Called only when a person has held the button down.
    func run(_ setup: RotarySetup, turns: Bool, tell: @escaping (LbDeskEvent) -> Void) throws {
        final class Box { let call: (LbDeskEvent) -> Void; init(_ c: @escaping (LbDeskEvent) -> Void) { call = c } }
        let box = Box(tell)
        var error: UnsafeMutablePointer<CChar>?, setup = setup.raw
        let ok = withExtendedLifetime((self, box)) {
            lb_desk_run(raw, &setup, turns, Engine.lens, { e, context in
                Unmanaged<Box>.fromOpaque(context!).takeUnretainedValue().call(e)
            }, Unmanaged.passUnretained(box).toOpaque(), &error)
        }
        guard ok else { throw EngineError(taking: error) }
    }
}

/// The red light for one press of Trace outline. It can change shape on the way: the light around
/// one shape has ended, and the board has said so, before the next one starts.
final class Tracer: @unchecked Sendable {
    private let lock = NSLock()
    private var around: Around
    private var now: Stopper?
    private var changed = false, stopped = false

    init(_ around: Around) { self.around = around }

    /// Changes the shape. After a stop it does nothing.
    func show(_ a: Around) {
        lock.withLock {
            guard !stopped, a != around else { return }
            (around, changed) = (a, true)
            now?.stop()
        }
    }

    func stop() {
        lock.withLock {
            stopped = true
            now?.stop()
        }
    }

    /// Blocks until it is stopped, its time is up, or something goes wrong.
    func run(_ job: Job?, on card: CGSize, seconds: Double) throws {
        let end = Date(timeIntervalSinceNow: seconds)
        repeat {
            let left = end.timeIntervalSinceNow
            let next: (Around, Stopper)? = lock.withLock {
                changed = false
                guard !stopped, left > 0 else { return nil }
                let s = Stopper()
                now = s
                return (around, s)
            }
            guard let (around, stopper) = next else { return }
            try Engine.trace(around == .art ? job : nil, on: card, seconds: left, stop: stopper)
        } while lock.withLock { changed }
    }
}

struct TestCell: Identifiable { let name: String, recipe: Recipe, box: CGRect; var id: String { name } }

/// Calls into the Rust engine. Everything here blocks, so call it away from the main thread.
enum Engine {
    static let lens = Bundle.main.path(forResource: "jcz150", ofType: "cor")

    static func plan(svg: Data, texts: [Lettered] = [], solid: Recipe, photo: Recipe, style: Style, invert: Bool, metal: Metal) throws -> Job {
        func raw(_ r: Recipe) -> LbRecipe {
            LbRecipe(speed: r.speed, power: r.power, khz: r.khz, pitch: r.pitch, turn: r.turn, ns: UInt16(clamping: r.ns), passes: UInt16(clamping: r.passes))
        }
        var setup = LbSetup(solid: raw(solid), photo: raw(photo), style: style.rawValue, mark_dark: invert, silver: metal == .silver)
        var error: UnsafeMutablePointer<CChar>?
        // One block of each for all the texts, so that their addresses hold for the whole call.
        let verbs = texts.flatMap(\.verbs), points = texts.flatMap(\.points)
        let job = svg.withUnsafeBytes { art in
            verbs.withUnsafeBufferPointer { verbs in
                points.withUnsafeBufferPointer { points in
                    var v = 0, p = 0
                    let all = texts.map { t in
                        defer { v += t.verbs.count; p += t.points.count }
                        var c = LbText()
                        (c.verbs, c.verb_count) = (verbs.baseAddress.map { $0 + v }, t.verbs.count)
                        (c.points, c.point_count) = (points.baseAddress.map { $0 + p }, t.points.count / 2)
                        withUnsafeMutableBytes(of: &c.corners) { to in t.corners.withUnsafeBytes { to.copyMemory(from: $0) } }
                        (c.clear, c.clear_mm, c.thicker) = (t.clear, t.clearMM, t.thicker)
                        return c
                    }
                    return lb_plan_text(art.bindMemory(to: UInt8.self).baseAddress, art.count, &setup, all, all.count, &error)
                }
            }
        }
        guard let job else { throw EngineError(taking: error) }
        return Job(job, metal, texts)
    }

    /// The artwork with some more SVG over it, in mm from the middle of the object.
    static func svg(_ art: Data, with group: String) throws -> String {
        var error: UnsafeMutablePointer<CChar>?
        let group = Data(group.utf8)
        let out = art.withUnsafeBytes { a in
            group.withUnsafeBytes { g in
                lb_svg_with(a.bindMemory(to: UInt8.self).baseAddress, a.count, g.bindMemory(to: UInt8.self).baseAddress, g.count, &error)
            }
        }
        guard let out else { throw EngineError(taking: error) }
        defer { lb_free_text(out) }
        return String(cString: out)
    }

    /// The object an artwork goes on, mm.
    static func size(of art: Data) -> CGSize? {
        var w = 0.0, h = 0.0
        return art.withUnsafeBytes { lb_card_size($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &w, &h) } ? CGSize(width: w, height: h) : nil
    }

    /// An upright card, mm.
    static let card: CGSize = {
        var w = 0.0, h = 0.0
        lb_card(&w, &h)
        return CGSize(width: w, height: h)
    }()

    /// The radius of an object's corners, mm.
    static func corner(of size: CGSize) -> Double { lb_corner(size.width, size.height) }

    static func testCard(metal: Metal) throws -> Job {
        var error: UnsafeMutablePointer<CChar>?
        guard let raw = metal == .silver ? lb_silver_card(&error) : lb_test_card(&error) else { throw EngineError(taking: error) }
        return Job(raw, metal)
    }

    static let testCells = cells(lb_test_cell), silverCells = cells(lb_silver_cell)

    private static func cells(_ get: (Int, UnsafeMutablePointer<LbCell>?) -> Bool) -> [TestCell] {
        var out: [TestCell] = [], c = LbCell()
        while get(out.count, &c) {
            let s = c.recipe, a = c.area
            let name = withUnsafeBytes(of: c.name) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
            out.append(TestCell(
                name: name,
                recipe: Recipe(speed: s.speed, power: s.power, khz: s.khz, ns: Int(s.ns), pitch: s.pitch, passes: Int(s.passes), turn: s.turn),
                box: CGRect(x: a.x, y: a.y, width: a.w, height: a.h)))
        }
        return out
    }

    static var connected: Bool { lb_connected() }

    /// Red light only, around what a job engraves, or around the card. The engraving beam stays off.
    fileprivate static func trace(_ job: Job?, on card: CGSize, seconds: Double, stop: Stopper) throws {
        var error: UnsafeMutablePointer<CChar>?
        let ok = withExtendedLifetime((job, stop)) {
            if let job { lb_red_art(job.raw, seconds, lens, stop.raw, &error) }
            else { lb_red_card(card.width, card.height, seconds, lens, stop.raw, &error) }
        }
        guard ok else { throw EngineError(taking: error) }
    }

    /// Fires the engraving laser. Called only when a person has held the button down.
    static func engrave(_ job: Job, stop: Stopper, progress: @escaping (Double, Double) -> Void) throws {
        final class Box { let call: (Double, Double) -> Void; init(_ c: @escaping (Double, Double) -> Void) { call = c } }
        let box = Box(progress)
        var error: UnsafeMutablePointer<CChar>?
        let ok = withExtendedLifetime((box, job, stop)) {
            lb_engrave(job.raw, lens, stop.raw, { done, total, context in
                Unmanaged<Box>.fromOpaque(context!).takeUnretainedValue().call(done, total)
            }, Unmanaged.passUnretained(box).toOpaque(), &error)
        }
        guard ok else { throw EngineError(taking: error) }
    }
}
