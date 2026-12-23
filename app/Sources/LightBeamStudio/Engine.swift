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
}

enum Finish: String, Codable, CaseIterable { case solid, photo }

enum Metal: String, Codable, CaseIterable {
    case black, blue, red
    var name: String { rawValue.capitalized }
    var rgb: (UInt8, UInt8, UInt8) {
        switch self {
        case .black: (27, 28, 31)
        case .blue: (23, 64, 127)
        case .red: (134, 31, 40)
        }
    }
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

    fileprivate init(_ raw: OpaquePointer) throws {
        self.raw = raw
        let i = lb_info(raw)
        seconds = i.seconds
        size = CGSize(width: i.width, height: i.height)
        page = CGSize(width: i.page_w, height: i.page_h)
        fitted = CGSize(width: i.fitted_w, height: i.fitted_h)
        edge = i.edge
        hasLinkedPicture = i.linked
        spots = UnsafeBufferPointer(start: i.spots, count: i.spot_count).map {
            Spot(box: CGRect(x: $0.x, y: $0.y, width: $0.w, height: $0.h), isGap: $0.gap)
        }
        image = NSImage(data: Data(bytes: i.png, count: i.png_len)) ?? NSImage()
    }

    deinit { lb_free_job(raw) }
}

final class Stopper: @unchecked Sendable {
    fileprivate let raw: OpaquePointer = lb_stop_new()
    func stop() { lb_stop(raw) }
    deinit { lb_stop_free(raw) }
}

struct TestCell: Identifiable { let name: String, recipe: Recipe, box: CGRect; var id: String { name } }

/// Calls into the Rust engine. Everything here blocks, so call it away from the main thread.
enum Engine {
    static let lens = Bundle.main.path(forResource: "jcz150", ofType: "cor")

    static func plan(svg: Data, recipe r: Recipe, finish: Finish, invert: Bool, metal: Metal) throws -> Job {
        var setup = LbSetup()
        setup.speed = r.speed
        setup.power = r.power
        setup.khz = r.khz
        setup.pitch = r.pitch
        setup.turn = r.turn
        setup.ns = UInt16(clamping: r.ns)
        setup.passes = UInt16(clamping: r.passes)
        setup.dots = finish == .photo
        setup.mark_dark = invert
        setup.card = metal.rgb
        var error: UnsafeMutablePointer<CChar>?
        let raw = svg.withUnsafeBytes { lb_plan($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &setup, &error) }
        guard let raw else { throw EngineError(taking: error) }
        return try Job(raw)
    }

    static func testCard(metal: Metal) throws -> Job {
        let c = metal.rgb
        var error: UnsafeMutablePointer<CChar>?
        guard let raw = lb_test_card([c.0, c.1, c.2], &error) else { throw EngineError(taking: error) }
        return try Job(raw)
    }

    static let testCells: [TestCell] = {
        var out: [TestCell] = [], c = LbCell()
        while lb_test_cell(out.count, &c) {
            let s = c.setup, a = c.area
            let name = withUnsafeBytes(of: c.name) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
            out.append(TestCell(
                name: name,
                recipe: Recipe(speed: s.speed, power: s.power, khz: s.khz, ns: Int(s.ns), pitch: s.pitch, passes: Int(s.passes), turn: s.turn),
                box: CGRect(x: a.x, y: a.y, width: a.w, height: a.h)))
        }
        return out
    }()

    static var connected: Bool { lb_connected() }

    /// Red light only. The engraving beam stays off.
    static func trace(_ size: CGSize, seconds: Double, stop: Stopper) throws {
        var error: UnsafeMutablePointer<CChar>?
        guard lb_red_card(size.width, size.height, seconds, lens, stop.raw, &error) else { throw EngineError(taking: error) }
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
