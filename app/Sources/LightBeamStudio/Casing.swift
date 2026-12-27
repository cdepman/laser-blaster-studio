import AppKit
import CLightBeam

/// How a design goes around a .50 BMG case. Saved with the design, also while it is on a card.
struct Casing: Codable, Equatable {
    var isOn = true
    /// Nil until the art has been read for the first time.
    var layout: Layout?
    /// How many times the laser goes over it. Nil is `usual`.
    var passes: Int?
    static let usual = 10
    /// Stops to clean the case after so many passes. Nil is `usual`, and 0 is never.
    var cleaning: Int?

    struct Layout: Codable, Equatable {
        /// The body, shoulder and neck, or only the body.
        var whole = true
        /// The pattern is the dark parts of the art.
        var dark = true
        /// Cut the background away, and leave the pattern standing.
        var away = false
        var repeats = 1
        /// Repeat it along the case too, over the whole area.
        var fill = false
        /// Of each repeat: 1 touches the next one.
        var size = 1.0
        /// Toward the mouth, mm on the flat page.
        var along = 0.0
        /// Degrees.
        var around = 0.0
    }
}

extension LbLayout {
    init(_ w: Casing.Layout) {
        self.init(size: w.size, along: w.along, around: w.around / 360, repeats: UInt32(clamping: w.repeats), whole: w.whole, dark: w.dark, away: w.away, fill: w.fill)
    }
}

/// A design wrapped around a case, to look at. It is not a `Job`, and the laser only takes those.
final class CasingArt: @unchecked Sendable {
    private let raw: OpaquePointer
    let svg: Data
    let layout: Casing.Layout
    /// The flat page, mm: from the head end to the mouth end, and one turn down.
    let page: CGSize
    /// The engraved part and the corners of the case, mm from the head.
    let from: Double, to: Double, body: Double, neck: Double
    /// Of the engraved area, from 0 to 1.
    let share: Double
    /// One repeat, mm on the flat page.
    let tile: CGSize
    /// The first place with a detail that is too fine, mm from the head.
    let fineFrom: Double?
    let spots: [Spot]
    let isCut: Bool, meets: Bool
    /// The flat page as it will look.
    let image: NSImage

    /// The bare metal and a mark, as drawn. Only an illustration.
    static let brass = (0.80, 0.62, 0.30), mark = (0.24, 0.17, 0.09)

    /// With no layout, a good first one for this art.
    init(_ svg: Data, _ wanted: Casing.Layout?) throws {
        var error: UnsafeMutablePointer<CChar>?
        var start = LbLayout()
        func bytes<T>(_ f: (UnsafePointer<UInt8>?, Int) -> T) -> T { svg.withUnsafeBytes { f($0.bindMemory(to: UInt8.self).baseAddress, $0.count) } }
        if let w = wanted {
            start = LbLayout(w)
        } else if !bytes({ lb_casing_start($0, $1, &start, &error) }) {
            throw EngineError(taking: error)
        }
        guard let raw = bytes({ lb_casing_new($0, $1, &start, &error) }) else { throw EngineError(taking: error) }
        self.raw = raw
        self.svg = svg
        layout = wanted ?? Casing.Layout(whole: start.whole, dark: start.dark, away: start.away, repeats: Int(start.repeats), fill: start.fill, size: start.size, along: start.along, around: start.around * 360)
        let i = lb_casing_info(raw)
        page = CGSize(width: i.page_w, height: i.page_h)
        (from, to, body, neck, share) = (i.z0, i.z1, i.body, i.neck, i.share)
        tile = CGSize(width: i.tile_w, height: i.tile_h)
        fineFrom = i.fine_from < 0 ? nil : i.fine_from
        (isCut, meets) = (i.cut, i.meets)
        spots = (0..<i.spot_count).compactMap { n in
            var s = LbSpot()
            return lb_casing_spot(raw, n, &s) ? Spot(box: CGRect(x: s.x, y: s.y, width: s.w, height: s.h), isGap: s.gap) : nil
        }
        let w = 2000, h = Int((2000 * i.page_h / i.page_w).rounded())
        var flat = [UInt8](repeating: 0, count: w * h)
        lb_casing_draw(raw, false, w, h, &flat)
        image = Self.paint(flat, w, h, Self.brass, Self.mark).map { NSImage(cgImage: $0, size: CGSize(width: i.page_w, height: i.page_h)) } ?? NSImage()
    }

    deinit { lb_casing_free(raw) }

    /// Where a point of the flat page is, both from 0 to 1: mm from the head, and turns from the seam.
    func place(x: Double, y: Double) -> (z: Double, turn: Double) {
        var z = 0.0, turn = 0.0
        lb_casing_at(raw, x, y, &z, &turn)
        return (z, turn)
    }

    /// How far along the flat page a place on the case is, from 0 to 1.
    func along(_ z: Double) -> Double { lb_casing_page(raw, z) }
    func isMarked(z: Double, turn: Double) -> Bool { lb_casing_marked(raw, z, turn) }
    /// Mm from the head, for a part of the way along the metal.
    func z(alongSkin f: Double) -> Double { lb_casing_skin_z(raw, f) }

    /// Pictures for the solid model: color, how rough and how metallic it is, and the way it catches light.
    struct Skin: @unchecked Sendable { let color: CGImage, rough: CGImage, metal: CGImage, relief: CGImage }

    func skin(width w: Int = 4096, height h: Int = 2752) -> Skin? {
        var marks = [UInt8](repeating: 0, count: w * h), bumps = [UInt8](repeating: 0, count: w * h * 4)
        guard lb_casing_draw(raw, true, w, h, &marks), lb_casing_relief(marks, w, h, 1.5, &bumps),
              let color = Self.paint(marks, w, h, Self.brass, Self.mark),
              let rough = Self.grey(marks.map { UInt8(66 + Int($0) * 124 / 255) }, w, h),
              let metal = Self.grey(marks.map { UInt8(255 - Int($0) * 165 / 255) }, w, h),
              let relief = Self.picture(bumps, w, h, 4, CGColorSpace(name: CGColorSpace.sRGB)!) else { return nil }
        return Skin(color: color, rough: rough, metal: metal, relief: relief)
    }

    private static func paint(_ marks: [UInt8], _ w: Int, _ h: Int, _ a: (Double, Double, Double), _ b: (Double, Double, Double)) -> CGImage? {
        let table: [(UInt8, UInt8, UInt8)] = (0..<256).map { i in
            let t = Double(i) / 255
            func mix(_ x: Double, _ y: Double) -> UInt8 { UInt8(((x + (y - x) * t) * 255).rounded()) }
            return (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
        }
        var out = [UInt8](repeating: 255, count: w * h * 4)
        out.withUnsafeMutableBufferPointer { o in
            for i in 0..<w * h { (o[4 * i], o[4 * i + 1], o[4 * i + 2]) = table[Int(marks[i])] }
        }
        return picture(out, w, h, 4, CGColorSpace(name: CGColorSpace.sRGB)!)
    }

    /// SceneKit uses these numbers as they are only from pictures in the usual color space.
    private static func grey(_ v: [UInt8], _ w: Int, _ h: Int) -> CGImage? { picture(v, w, h, 1, CGColorSpace(name: CGColorSpace.genericGrayGamma2_2)!) }

    private static func picture(_ v: [UInt8], _ w: Int, _ h: Int, _ n: Int, _ space: CGColorSpace) -> CGImage? {
        guard let from = CGDataProvider(data: Data(v) as CFData) else { return nil }
        let info = n == 4 ? CGImageAlphaInfo.noneSkipLast : .none
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 8 * n, bytesPerRow: w * n, space: space, bitmapInfo: CGBitmapInfo(rawValue: info.rawValue), provider: from, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// The outline of the case, from the head to the mouth: mm along and the radius there.
    static let outline: [(z: Double, r: Double)] = {
        var out: [(z: Double, r: Double)] = [], z = 0.0, r = 0.0
        while lb_casing_point(out.count, &z, &r) { out.append((z, r)) }
        return out
    }()
    static func radius(_ z: Double) -> Double { lb_casing_radius(z) }

    /// A blank page at true size, with the parts of the case drawn and named.
    static func template(whole: Bool) throws -> String {
        var error: UnsafeMutablePointer<CChar>?
        guard let t = lb_casing_template(whole, &error) else { throw EngineError(taking: error) }
        defer { lb_free_text(t) }
        return String(cString: t)
    }
}
