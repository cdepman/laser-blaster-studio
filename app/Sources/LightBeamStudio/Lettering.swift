import AppKit
import CoreText

/// Words placed on a design. Positions are in mm from the middle of the object, right and down, so
/// they mean the same on any object.
struct TextBox: Identifiable, Codable, Equatable {
    enum Align: String, Codable, CaseIterable { case left, center, right }
    enum Clear: String, Codable, CaseIterable { case off, outline, box }

    var id = UUID()
    var words = "Your text"
    /// PostScript name.
    var font = FontBook.standard
    /// Height of a capital letter, mm.
    var size = 6.0
    var align = Align.center
    /// Added between letters, mm.
    var tracking = 0.0
    /// Line spacing, where 1 is what the font asks for.
    var leading = 1.0
    /// The middle of the box.
    var x = 0.0, y = 0.0
    /// Lines wrap at this width, mm. Nil keeps each line whole.
    var width: Double?
    /// Degrees, clockwise.
    var angle = 0.0
    /// Nil until the person chooses: then the art under it decides.
    var clear: Clear?
    var clearMM = 0.4
    /// Added to the width of every stroke, mm.
    var thicker = 0.0

    init(font: String = FontBook.standard) { self.font = font }

    /// Newer versions may save more, and older files have less.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init()
        id = try c.decode(UUID.self, forKey: .id)
        words = try c.decode(String.self, forKey: .words)
        font = try c.decode(String.self, forKey: .font)
        size = try c.decode(Double.self, forKey: .size)
        x = try c.decode(Double.self, forKey: .x)
        y = try c.decode(Double.self, forKey: .y)
        align = try c.decodeIfPresent(Align.self, forKey: .align) ?? align
        tracking = try c.decodeIfPresent(Double.self, forKey: .tracking) ?? tracking
        leading = try c.decodeIfPresent(Double.self, forKey: .leading) ?? leading
        width = try c.decodeIfPresent(Double.self, forKey: .width)
        angle = try c.decodeIfPresent(Double.self, forKey: .angle) ?? angle
        clear = try c.decodeIfPresent(Clear.self, forKey: .clear)
        clearMM = try c.decodeIfPresent(Double.self, forKey: .clearMM) ?? clearMM
        thicker = try c.decodeIfPresent(Double.self, forKey: .thicker) ?? thicker
        self = held
    }

    static let sizes = 0.5...80.0, places = -200.0...200.0, widths = 1.0...300.0
    static let trackings = -20.0...50.0, leadings = 0.2...5.0, clears = 0.0...20.0, extras = 0.0...5.0

    /// The same with every number in its range, so that what is saved can always be read and engraved.
    var held: TextBox {
        func hold(_ v: Double, _ range: ClosedRange<Double>, _ usual: Double) -> Double {
            v.isNaN ? usual : min(max(v, range.lowerBound), range.upperBound)
        }
        var t = self
        t.size = hold(size, Self.sizes, 6)
        (t.x, t.y) = (hold(x, Self.places, 0), hold(y, Self.places, 0))
        t.width = width.map { hold($0, Self.widths, 40) }
        t.tracking = hold(tracking, Self.trackings, 0)
        t.leading = hold(leading, Self.leadings, 1)
        t.clearMM = hold(clearMM, Self.clears, 0.4)
        t.thicker = hold(thicker, Self.extras, 0)
        if !angle.isFinite { t.angle = 0 }
        return t
    }

    /// From its own middle, unturned, to the object.
    var place: CGAffineTransform { CGAffineTransform(translationX: x, y: y).rotated(by: angle * .pi / 180) }

    /// What to keep bare, once the person or the art has decided.
    func space(overPhoto: Bool) -> Clear { clear ?? (overPhoto ? .outline : .off) }
}

/// The outlines of a text box: the same ones are shown and engraved. Its own middle is (0, 0), and
/// down is positive. The box runs from the top of the first line's capitals to the last line's
/// baseline, so that centered looks centered.
final class Lettering {
    struct Line { let range: NSRange, x: Double, baseline: Double, line: CTLine }

    let size: CGSize
    let path: CGPath
    let lines: [Line]
    /// The box with whatever reaches out of it, such as the tail of a g.
    let full: CGRect
    /// Characters that have no outlines, such as color emoji.
    let missing: [String]
    /// The font that is used instead, if its own isn't installed.
    let stand: String?
    /// mm for each unit of the lines.
    private let scale: Double

    /// Capitals are this many units tall while a line is laid out, so that every size has the same shapes.
    private static let cap = 100.0

    private init(_ t: TextBox) {
        let trial = CTFontCreateWithName(t.font as CFString, 100, nil)
        let height = CTFontGetCapHeight(trial) > 1 ? CTFontGetCapHeight(trial) : 70
        let font = CTFontCreateWithName(t.font as CFString, 100 * Self.cap / height, nil)
        stand = CTFontCopyPostScriptName(font) as String == t.font ? nil : CTFontCopyDisplayName(font) as String
        let s = t.size / Self.cap
        scale = s
        var how: [NSAttributedString.Key: Any] = [NSAttributedString.Key(kCTFontAttributeName as String): font]
        if t.tracking != 0 { how[NSAttributedString.Key(kCTTrackingAttributeName as String)] = t.tracking / s }
        let text = NSAttributedString(string: t.words, attributes: how), all = t.words as NSString
        let setter = CTTypesetterCreateWithAttributedString(text)
        var rows: [(NSRange, CTLine, Double)] = [], at = 0
        while at < all.length {
            let n = max(1, CTTypesetterSuggestLineBreak(setter, at, t.width.map { $0 / s } ?? 1e7))
            let line = CTTypesetterCreateLine(setter, CFRange(location: at, length: n))
            let wide = CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line)
            rows.append((NSRange(location: at, length: n), line, max(0, wide) * s))
            at += n
        }
        if at == 0 || all.character(at: at - 1) == 10 {
            rows.append((NSRange(location: at, length: 0), CTLineCreateWithAttributedString(NSAttributedString(string: "", attributes: how)), 0))
        }
        let step = (CTFontGetAscent(font) + CTFontGetDescent(font) + CTFontGetLeading(font)) * s * t.leading
        size = CGSize(width: t.width ?? rows.map(\.2).max() ?? 0, height: t.size + Double(rows.count - 1) * step)
        let path = CGMutablePath()
        var missing: [String] = [], lines: [Line] = []
        for (i, (range, line, wide)) in rows.enumerated() {
            let slack = size.width - wide
            let x = -size.width / 2 + (t.align == .left ? 0 : t.align == .right ? slack : slack / 2)
            let y = -size.height / 2 + t.size + Double(i) * step
            lines.append(Line(range: range, x: x, baseline: y, line: line))
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let n = CTRunGetGlyphCount(run)
                var glyphs = [CGGlyph](repeating: 0, count: n), spots = [CGPoint](repeating: .zero, count: n), from = [CFIndex](repeating: 0, count: n)
                CTRunGetGlyphs(run, CFRange(), &glyphs)
                CTRunGetPositions(run, CFRange(), &spots)
                CTRunGetStringIndices(run, CFRange(), &from)
                let used = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName as String] as! CTFont
                let isLast = CTFontCopyPostScriptName(used) as String == "LastResort"
                for g in 0..<n {
                    let shape = isLast ? nil : CTFontCreatePathForGlyph(used, glyphs[g], nil)
                    if let shape {
                        path.addPath(shape, transform: CGAffineTransform(a: s, b: 0, c: 0, d: -s, tx: x + spots[g].x * s, ty: y - spots[g].y * s))
                    } else {
                        let c = all.substring(with: all.rangeOfComposedCharacterSequence(at: from[g]))
                        let blank = c.unicodeScalars.allSatisfy { $0.properties.isWhitespace || $0.properties.isDefaultIgnorableCodePoint || $0.properties.generalCategory == .control }
                        if !blank, !missing.contains(c) { missing.append(c) }
                    }
                }
            }
        }
        (self.path, self.lines, self.missing) = (path, lines, missing)
        let box = CGRect(x: -size.width / 2, y: -size.height / 2, width: size.width, height: size.height)
        full = path.isEmpty ? box : box.union(path.boundingBoxOfPath)
    }

    private static let known: NSCache<NSString, Lettering> = {
        let c = NSCache<NSString, Lettering>()
        c.countLimit = 200
        return c
    }()

    static func of(_ t: TextBox) -> Lettering {
        let key = "\(t.font)|\(t.size)|\(t.align)|\(t.tracking)|\(t.leading)|\(t.width ?? -1)|\(t.words)" as NSString
        if let l = known.object(forKey: key) { return l }
        let l = Lettering(t)
        known.setObject(l, forKey: key)
        return l
    }

    var isEmpty: Bool { path.isEmpty }

    /// The box, its corners in order from the top left, on the object.
    static func corners(_ r: CGRect, _ t: TextBox) -> [CGPoint] {
        [CGPoint(x: r.minX, y: r.minY), CGPoint(x: r.maxX, y: r.minY), CGPoint(x: r.maxX, y: r.maxY), CGPoint(x: r.minX, y: r.maxY)].map { $0.applying(t.place) }
    }
    var box: CGRect { CGRect(x: -size.width / 2, y: -size.height / 2, width: size.width, height: size.height) }

    /// The upright box around the box, on the object.
    func bounds(_ t: TextBox) -> CGRect { box.applying(t.place) }

    /// The upright box around what is engraved, on the object. Null if that is nothing.
    func ink(_ t: TextBox) -> CGRect {
        guard !path.isEmpty else { return .null }
        var m = t.place
        guard let p = path.copy(using: &m) else { return .null }
        return p.boundingBoxOfPath.insetBy(dx: -t.thicker / 2, dy: -t.thicker / 2)
    }

    /// How far what is engraved stays from the object's edge, round corners included. Less than 0 if
    /// some of it is past the edge, and nil if there is nothing.
    func edge(_ t: TextBox, on size: CGSize) -> Double? {
        let r = Engine.corner(of: size), ink = ink(t)
        guard !ink.isNull else { return nil }
        let w = size.width / 2, h = size.height / 2
        let side = min(ink.minX + w, w - ink.maxX, ink.minY + h, h - ink.maxY)
        // Only what comes near both sides of a corner can be closer to that.
        guard r > 0, max(-ink.minX, ink.maxX) > w - r, max(-ink.minY, ink.maxY) > h - r else { return side }
        var nearest = side, last = CGPoint.zero
        let place = t.place
        func look(_ p: CGPoint) {
            let p = p.applying(place), x = w - abs(p.x), y = h - abs(p.y)
            if x < r, y < r { nearest = min(nearest, r - hypot(r - x, r - y) - t.thicker / 2) }
        }
        path.applyWithBlock { e in
            let q = e.pointee.points
            func curve(_ to: CGPoint, _ at: (Double) -> CGPoint) { for i in 1...8 { look(at(Double(i) / 8)) }; last = to }
            func mix(_ v: [(Double, CGPoint)]) -> CGPoint { v.reduce(.zero) { CGPoint(x: $0.x + $1.0 * $1.1.x, y: $0.y + $1.0 * $1.1.y) } }
            let a = last
            switch e.pointee.type {
            case .moveToPoint: look(q[0]); last = q[0]
            case .addLineToPoint: curve(q[0]) { mix([(1 - $0, a), ($0, q[0])]) }
            case .addQuadCurveToPoint: curve(q[1]) { k in let j = 1 - k; return mix([(j * j, a), (2 * j * k, q[0]), (k * k, q[1])]) }
            case .addCurveToPoint: curve(q[2]) { k in let j = 1 - k; return mix([(j * j * j, a), (3 * j * j * k, q[0]), (3 * j * k * k, q[1]), (k * k * k, q[2])]) }
            default: break
            }
        }
        return nearest
    }

    // MARK: Typing

    private func row(_ index: Int) -> Int { lines.lastIndex { $0.range.location <= index } ?? 0 }

    /// Where the caret stands before character `index`: its x and the baseline.
    func caret(_ index: Int) -> CGPoint {
        let l = lines[row(index)]
        return CGPoint(x: l.x + CTLineGetOffsetForStringIndex(l.line, index, nil) * scale, y: l.baseline)
    }

    /// The character nearest a point in the box.
    func index(at p: CGPoint) -> Int {
        let r = lines.firstIndex { p.y < $0.baseline + 0.3 * capital } ?? lines.count - 1, l = lines[r]
        guard l.range.length > 0 else { return l.range.location }
        let i = CTLineGetStringIndexForPosition(l.line, CGPoint(x: (p.x - l.x) / scale, y: 0))
        // Past the end of a line is before its line break or its last space, not on the next line.
        let last = l.range.location + l.range.length
        return min(max(i, l.range.location), r == lines.count - 1 ? last : last - 1)
    }
    private var capital: Double { scale * Self.cap }

    /// The index a line up or down, for the arrow keys.
    func index(from i: Int, down: Bool) -> Int {
        let r = row(i), to = r + (down ? 1 : -1)
        guard lines.indices.contains(to) else { return down ? lines[r].range.location + lines[r].range.length : 0 }
        return index(at: CGPoint(x: caret(i).x, y: lines[to].baseline - capital / 2))
    }

    /// Boxes behind the selected characters.
    func highlights(_ range: NSRange) -> [CGRect] {
        lines.compactMap { l in
            let a = max(range.location, l.range.location), b = min(range.location + range.length, l.range.location + l.range.length)
            guard a < b else { return nil }
            let x0 = CTLineGetOffsetForStringIndex(l.line, a, nil) * scale, x1 = CTLineGetOffsetForStringIndex(l.line, b, nil) * scale
            return CGRect(x: l.x + min(x0, x1), y: l.baseline - 1.25 * capital, width: max(abs(x1 - x0), 0.2 * capital), height: 1.6 * capital)
        }
    }
}

/// Lines text up while it is dragged.
enum Snap {
    static let margin = 3.0
    struct Guide: Equatable { let isVertical: Bool, at: Double }

    /// How far to shift a box so that it lines up, and the lines it then meets. `reach` is how near
    /// it has to be, mm.
    static func shift(_ r: CGRect, among others: [CGRect], on object: CGSize, reach: Double) -> (CGSize, [Guide]) {
        func one(_ lo: Double, _ hi: Double, _ half: Double, _ rest: [(Double, Double)]) -> (Double, [Double]) {
            let mid = (lo + hi) / 2
            var ways = [(mid, 0.0), (lo, margin - half), (hi, half - margin)]
            for o in rest {
                ways.append((mid, (o.0 + o.1) / 2))
                for mine in [lo, hi] { for its in [o.0, o.1] { ways.append((mine, its)) } }
            }
            guard let best = ways.map({ $0.1 - $0.0 }).min(by: { abs($0) < abs($1) }), abs(best) <= reach else { return (0, []) }
            var at: [Double] = []
            for w in ways where abs(w.1 - w.0 - best) < 1e-6 && !at.contains(where: { abs($0 - w.1) < 1e-6 }) { at.append(w.1) }
            return (best, at)
        }
        let x = one(r.minX, r.maxX, object.width / 2, others.map { ($0.minX, $0.maxX) })
        let y = one(r.minY, r.maxY, object.height / 2, others.map { ($0.minY, $0.maxY) })
        return (CGSize(width: x.0, height: y.0), x.1.map { Guide(isVertical: true, at: $0) } + y.1.map { Guide(isVertical: false, at: $0) })
    }
}

/// The fonts on this Mac.
@MainActor
enum FontBook {
    nonisolated static let standard = "AvenirNext-DemiBold"
    /// Even, sturdy strokes that hold up when they are small.
    private static let sturdy = ["Avenir Next", "Helvetica Neue", "Futura", "DIN Alternate", "Arial Rounded MT Bold", "Verdana", "Rockwell", "American Typewriter"]

    struct Style: Identifiable, Equatable { let id: String, name: String, weight: Int, isItalic: Bool }

    static let families: [String] = NSFontManager.shared.availableFontFamilies.filter { !$0.hasPrefix(".") }.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    static var good: [String] { sturdy.filter(families.contains) }

    static var recent: [String] { (UserDefaults.standard.stringArray(forKey: "recentFonts") ?? []).filter(families.contains) }
    /// The font of the last text, for the next one.
    static var last: String {
        let f = UserDefaults.standard.string(forKey: "lastFont") ?? standard
        return NSFont(name: f, size: 12) != nil ? f : NSFont(name: standard, size: 12) != nil ? standard : "Helvetica-Bold"
    }
    static func used(_ font: String) {
        UserDefaults.standard.set(font, forKey: "lastFont")
        guard let f = family(of: font) else { return }
        UserDefaults.standard.set(Array(([f] + recent.filter { $0 != f }).prefix(5)), forKey: "recentFonts")
    }

    static func family(of font: String) -> String? { NSFont(name: font, size: 12)?.familyName }

    static func styles(of family: String) -> [Style] {
        (NSFontManager.shared.availableMembers(ofFontFamily: family) ?? []).compactMap { m in
            guard m.count >= 4, let id = m[0] as? String, let name = m[1] as? String, let weight = m[2] as? Int, let traits = m[3] as? UInt else { return nil }
            return Style(id: id, name: name, weight: weight, isItalic: NSFontTraitMask(rawValue: traits).contains(.italicFontMask))
        }
    }

    /// The style of another family that is most like this font.
    static func match(_ font: String, in family: String) -> String? {
        let now = Self.family(of: font).flatMap { styles(of: $0).first { $0.id == font } }
        let (weight, italic) = (now?.weight ?? 8, now?.isItalic ?? false)
        return styles(of: family).min { a, b in
            func off(_ s: Style) -> Int { abs(s.weight - weight) + (s.isItalic == italic ? 0 : 20) }
            return off(a) < off(b)
        }?.id
    }
}
