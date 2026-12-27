import SwiftUI

/// Text on the card, to select, move and type in. It covers the whole bed, so that handles near the
/// card's edge can be reached.
struct TextCanvas: NSViewRepresentable {
    @EnvironmentObject private var model: Model
    /// Points to the mm.
    let scale: Double
    /// Off while something else has the card: the laser, a playback or the magnifier.
    let isOn: Bool
    /// Before a text is added or typed in.
    let wake: () -> Void

    func makeNSView(context: Context) -> TextCanvasView { TextCanvasView(model) }

    func updateNSView(_ v: TextCanvasView, context: Context) {
        v.wake = wake
        v.show(scale: scale, isOn: isOn)
    }

    static func dismantleNSView(_ v: TextCanvasView, coordinator: ()) { v.unhook() }
}

/// Takes the typing. It is never seen: the letters on the card are drawn from their own outlines.
private final class Typist: NSTextView {
    weak var canvas: TextCanvasView?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func drawBackground(in rect: NSRect) {}
    override func drawInsertionPoint(in rect: NSRect, color: NSColor, turnedOn flag: Bool) {}
    override func draw(_ dirtyRect: NSRect) {}

    override func doCommand(by s: Selector) {
        guard let canvas, !hasMarkedText() else { return super.doCommand(by: s) }
        switch s {
        case #selector(cancelOperation(_:)), #selector(insertTab(_:)), #selector(insertBacktab(_:)): canvas.finish()
        case #selector(moveUp(_:)): canvas.step(down: false, extend: false)
        case #selector(moveDown(_:)): canvas.step(down: true, extend: false)
        case #selector(moveUpAndModifySelection(_:)): canvas.step(down: false, extend: true)
        case #selector(moveDownAndModifySelection(_:)): canvas.step(down: true, extend: true)
        default: super.doCommand(by: s)
        }
    }

    override func setSelectedRanges(_ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting flag: Bool) {
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: flag)
        canvas?.caretMoved()
    }
}

final class TextCanvasView: NSView, NSTextViewDelegate {
    enum Grip: Equatable { case move, corner(Int), side(Double), turn }

    private let model: Model
    var wake: () -> Void = {}
    private var scale = 5.0
    private(set) var isOn = false
    private let typist = Typist(frame: NSRect(x: 0, y: 0, width: 400, height: 40))
    private var monitors: [Any] = []
    private(set) var guides: [Snap.Guide] = []
    private var hovered: UUID?
    private var blink: Timer?
    private var caretIsOn = true

    private struct Drag { let grip: Grip, from: CGPoint, text: TextBox, size: CGSize; var moved = false }
    private var drag: Drag?
    /// Where a selection made with the mouse began.
    private var anchor: Int?

    init(_ model: Model) {
        self.model = model
        super.init(frame: .zero)
        typist.canvas = self
        typist.delegate = self
        typist.isRichText = false
        typist.importsGraphics = false
        typist.allowsUndo = false
        typist.drawsBackground = false
        typist.isContinuousSpellCheckingEnabled = false
        typist.isAutomaticSpellingCorrectionEnabled = false
        typist.isAutomaticTextReplacementEnabled = false
        typist.isAutomaticTextCompletionEnabled = false
        typist.isAutomaticLinkDetectionEnabled = false
        typist.isAutomaticDataDetectionEnabled = false
        typist.setAccessibilityElement(false)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("Text on the card")
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self))
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { isOn }
    override var focusRingType: NSFocusRingType { get { .none } set {} }

    func show(scale: Double, isOn: Bool) {
        self.scale = scale
        if self.isOn, !isOn { letGo() }
        self.isOn = isOn
        if !isOn { (drag, guides, hovered) = (nil, [], nil) }
        follow()
        needsDisplay = true
    }

    // MARK: Places

    private var middle: CGPoint { CGPoint(x: bounds.midX, y: bounds.midY) }
    func onView(_ p: CGPoint) -> CGPoint { CGPoint(x: middle.x + p.x * scale, y: middle.y + p.y * scale) }
    func onObject(_ p: CGPoint) -> CGPoint { CGPoint(x: (p.x - middle.x) / scale, y: (p.y - middle.y) / scale) }
    /// From the object to the view.
    private var toView: CGAffineTransform { CGAffineTransform(a: scale, b: 0, c: 0, d: scale, tx: middle.x, ty: middle.y) }

    /// The selection's frame stands off the letters by this many points.
    private static let pad = 9.0, reach = 12.0, stem = 30.0

    /// The frame of a text in its own axes, mm.
    private func frame(_ t: TextBox) -> CGRect {
        let l = Lettering.of(t), pad = Self.pad / scale, least = 14 / scale
        let b = l.box.insetBy(dx: -max(pad, (least - l.size.width) / 2), dy: -pad)
        return b
    }

    /// Where each handle of the selected text is, in the view.
    func handles(_ t: TextBox) -> [(Grip, CGPoint)] {
        let r = frame(t), m = t.place.concatenating(toView)
        let corners = Lettering.corners(r, t).map(onView)
        let up = CGPoint(x: r.midX, y: r.minY - Self.stem / scale).applying(m)
        return corners.enumerated().map { (.corner($0.offset), $0.element) } + [
            (.side(1), CGPoint(x: r.maxX, y: r.midY).applying(m)), (.side(-1), CGPoint(x: r.minX, y: r.midY).applying(m)), (.turn, up),
        ]
    }

    private func grip(at p: CGPoint) -> Grip? {
        guard let t = model.text, !model.isWriting else { return nil }
        let near = handles(t).map { ($0.0, hypot($0.1.x - p.x, $0.1.y - p.y)) }.filter { $0.1 <= Self.reach }.min { $0.1 < $1.1 }
        // On a small text the letters themselves still move it.
        let q = onObject(p).applying(t.place.inverted())
        if let near, near.1 > 5, Lettering.of(t).box.contains(q) { return nil }
        return near?.0
    }

    private func isIn(_ t: TextBox, _ p: CGPoint) -> Bool {
        let q = onObject(p).applying(t.place.inverted())
        return Lettering.of(t).full.union(frame(t)).contains(q)
    }
    private func text(at p: CGPoint) -> TextBox? {
        if let t = model.text, isIn(t, p) { return t }
        return model.openTexts.last { isIn($0, p) }
    }

    /// A click beside every text lets go of the selected one.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard isOn, let p = superview.map({ convert(point, from: $0) }), bounds.contains(p) else { return nil }
        return self
    }

    // MARK: Mouse

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }

    override func mouseDown(with e: NSEvent) {
        guard isOn else { return }
        let p = convert(e.locationInWindow, from: nil)
        if model.isWriting, let t = model.text {
            if isIn(t, p) {
                let i = Lettering.of(t).index(at: onObject(p).applying(t.place.inverted()))
                if e.clickCount == 2 {
                    typist.setSelectedRange(typist.selectionRange(forProposedRange: NSRange(location: i, length: 0), granularity: .selectByWord))
                } else if e.clickCount > 2 {
                    typist.selectAll(nil)
                } else if e.modifierFlags.contains(.shift) {
                    let s = typist.selectedRange(), from = i < s.location ? s.location + s.length : s.location
                    typist.setSelectedRange(NSRange(location: min(from, i), length: abs(from - i)))
                } else {
                    anchor = i
                    typist.setSelectedRange(NSRange(location: i, length: 0))
                }
                return
            }
            // A click outside only finishes the typing.
            finish()
            return
        }
        window?.makeFirstResponder(self)
        if let g = grip(at: p), let t = model.text {
            drag = Drag(grip: g, from: onObject(p), text: t, size: Lettering.of(t).size)
        } else if let t = text(at: p) {
            model.select(t.id)
            if e.clickCount == 2 {
                write()
            } else {
                drag = Drag(grip: .move, from: onObject(p), text: t, size: Lettering.of(t).size)
            }
        } else {
            model.select(nil)
        }
        follow()
        needsDisplay = true
    }

    override func mouseDragged(with e: NSEvent) {
        let p = onObject(convert(e.locationInWindow, from: nil))
        if model.isWriting {
            guard let anchor, let t = model.text else { return }
            let i = Lettering.of(t).index(at: p.applying(t.place.inverted()))
            typist.setSelectedRange(NSRange(location: min(anchor, i), length: abs(anchor - i)))
            return
        }
        guard isOn, var d = drag else { return }
        if !d.moved {
            // A click that shakes a little is not a drag.
            guard hypot(p.x - d.from.x, p.y - d.from.y) * scale > 3 else { return }
            model.beginDrag()
            d.moved = true
            drag = d
        }
        let (t, lines) = Self.dragged(d.text, d.size, d.grip, from: d.from, to: p, on: model.objectSize,
                                      others: model.openTexts.filter { $0.id != d.text.id }.map { Lettering.of($0).bounds($0) },
                                      reach: 6 / scale, free: e.modifierFlags.contains(.command), steps: e.modifierFlags.contains(.shift))
        guides = lines
        model.editText(t.id) { $0 = t }
        needsDisplay = true
    }

    override func mouseUp(with e: NSEvent) {
        anchor = nil
        let moved = drag?.moved == true
        (drag, guides) = (nil, [])
        if moved { model.endDrag() }
        needsDisplay = true
    }

    /// What a text becomes when one of its handles is dragged.
    static func dragged(_ was: TextBox, _ size: CGSize, _ grip: Grip, from a: CGPoint, to p: CGPoint, on object: CGSize,
                        others: [CGRect], reach: Double, free: Bool, steps: Bool) -> (TextBox, [Snap.Guide]) {
        var t = was, lines: [Snap.Guide] = []
        let by = CGPoint(x: p.x - a.x, y: p.y - a.y), turn = CGAffineTransform(rotationAngle: was.angle * .pi / 180)
        func round(_ v: Double) -> Double { (v * 100).rounded() / 100 }
        switch grip {
        case .move:
            (t.x, t.y) = (was.x + by.x, was.y + by.y)
            if !free {
                let r = CGRect(x: -size.width / 2, y: -size.height / 2, width: size.width, height: size.height).applying(t.place)
                let (s, g) = Snap.shift(r, among: others, on: object, reach: reach)
                (t.x, t.y, lines) = (t.x + s.width, t.y + s.height, g)
            }
        case .corner(let n):
            // The corner across from it stays where it is.
            let arm = CGPoint(x: (n == 1 || n == 2 ? 1 : -1) * max(size.width, 0.5), y: (n >= 2 ? 1 : -1) * size.height)
            let q = by.applying(turn.inverted())
            var f = 1 + (q.x * arm.x + q.y * arm.y) / (arm.x * arm.x + arm.y * arm.y)
            f = min(max(f, TextBox.sizes.lowerBound / was.size), TextBox.sizes.upperBound / was.size)
            if let w = was.width { f = min(max(f, TextBox.widths.lowerBound / w), TextBox.widths.upperBound / w) }
            t.size = round(was.size * f)
            f = t.size / was.size
            t.tracking = was.tracking * f
            t.width = was.width.map { $0 * f }
            let c = CGPoint(x: arm.x * (f - 1) / 2, y: arm.y * (f - 1) / 2).applying(turn)
            (t.x, t.y) = (was.x + c.x, was.y + c.y)
        case .side(let s):
            let w = min(max(size.width + by.applying(turn.inverted()).x * s, max(TextBox.widths.lowerBound, was.size * 0.8)), TextBox.widths.upperBound)
            t.width = round(w)
            let c = CGPoint(x: s * (t.width! - size.width) / 2, y: (Lettering.of(t).size.height - size.height) / 2).applying(turn)
            (t.x, t.y) = (was.x + c.x, was.y + c.y)
        case .turn:
            var d = was.angle + (atan2(p.y - was.y, p.x - was.x) - atan2(a.y - was.y, a.x - was.x)) * 180 / .pi
            if steps {
                d = (d / 15).rounded() * 15
            } else if !free, abs(d - (d / 90).rounded() * 90) < 2 {
                d = (d / 90).rounded() * 90
            }
            t.angle = round(tidy(d))
        }
        (t.x, t.y) = (min(max(round(t.x), TextBox.places.lowerBound), TextBox.places.upperBound), min(max(round(t.y), TextBox.places.lowerBound), TextBox.places.upperBound))
        return (t, lines)
    }

    /// An angle from -180 to 180.
    static func tidy(_ d: Double) -> Double {
        let r = d.truncatingRemainder(dividingBy: 360)
        return r > 180 ? r - 360 : r <= -180 ? r + 360 : r
    }

    override func mouseMoved(with e: NSEvent) { point(e) }
    override func cursorUpdate(with e: NSEvent) { point(e) }
    override func mouseExited(with e: NSEvent) { hovered = nil; needsDisplay = true }

    private func point(_ e: NSEvent) {
        guard isOn else { return }
        let p = convert(e.locationInWindow, from: nil), on = text(at: p)
        if hovered != on?.id { hovered = on?.id; needsDisplay = true }
        if model.isWriting, let t = model.text, isIn(t, p) { return NSCursor.iBeam.set() }
        switch grip(at: p) {
        case .corner, .side: NSCursor.crosshair.set()
        case .turn: NSCursor.closedHand.set()
        case .move, nil: (on == nil ? NSCursor.arrow : .openHand).set()
        }
    }

    // MARK: Keys. Only text answers to them.

    override func keyDown(with e: NSEvent) {
        guard isOn, let id = model.textID else { return super.keyDown(with: e) }
        let far = e.modifierFlags.contains(.shift) ? 1.0 : 0.1
        func nudge(_ x: Double, _ y: Double) {
            model.editText(id, burst: "nudge") { t in
                t.x = ((t.x + x * far) * 100).rounded() / 100
                t.y = ((t.y + y * far) * 100).rounded() / 100
            }
        }
        switch e.specialKey {
        case .leftArrow: nudge(-1, 0)
        case .rightArrow: nudge(1, 0)
        case .upArrow: nudge(0, -1)
        case .downArrow: nudge(0, 1)
        case .delete, .backspace, .deleteForward: model.removeText()
        case .carriageReturn, .enter: write()
        default:
            // Esc lets go of the text. Everything else, the space bar too, does nothing here.
            if e.keyCode == 53 { model.select(nil) } else if e.modifierFlags.contains(.command) { super.keyDown(with: e) }
        }
        needsDisplay = true
    }

    /// The T key, and clicks elsewhere in the window.
    private func hook() {
        guard monitors.isEmpty else { return }
        if let m = NSEvent.addLocalMonitorForEvents(matching: .keyDown, handler: { [weak self] e in
            MainActor.assumeIsolated { self?.wantsT(e) == true } ? nil : e
        }) { monitors.append(m) }
        if let m = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown, handler: { [weak self] e in
            MainActor.assumeIsolated { self?.clicked(e) }
            return e
        }) { monitors.append(m) }
    }
    func unhook() {
        monitors.forEach(NSEvent.removeMonitor)
        monitors = []
        blink?.invalidate()
    }

    /// Whether this was the T key, and a text was added for it.
    func wantsT(_ e: NSEvent) -> Bool {
        guard let window, e.window === window, window.attachedSheet == nil, model.canWrite, !model.isWriting, !e.isARepeat,
              e.charactersIgnoringModifiers == "t", e.modifierFlags.intersection([.command, .control, .option]).isEmpty,
              !(window.firstResponder is NSText) else { return false }
        wake()
        model.addText()
        return true
    }

    /// A click anywhere else in the window ends the typing, and takes the keys away from the text, so
    /// that nothing typed can change it while the engrave button is held.
    func clicked(_ e: NSEvent) {
        guard let window, e.window === window else { return }
        let p = convert(e.locationInWindow, from: nil)
        if bounds.contains(p) { return }
        letGo()
    }

    private func letGo() {
        if model.isWriting { model.finishWriting() }
        if let r = window?.firstResponder as? NSView, r === self || r === typist { window?.makeFirstResponder(nil) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { unhook() } else { hook() }
    }

    // MARK: Typing

    private func write() {
        wake()
        model.write()
        follow()
    }
    fileprivate func finish() {
        model.finishWriting()
        follow()
        window?.makeFirstResponder(self)
        needsDisplay = true
    }

    /// Bring the unseen text view in line with the model.
    private func follow() {
        guard isOn, model.isWriting, let t = model.text else {
            if typist.superview != nil {
                let had = window?.firstResponder === typist
                typist.removeFromSuperview()
                if had { window?.makeFirstResponder(self) }
                blink?.invalidate()
                blink = nil
            }
            return
        }
        if typist.superview == nil {
            typist.string = t.words
            addSubview(typist)
            window?.makeFirstResponder(typist)
            typist.selectAll(nil)
            let timer = Timer(timeInterval: 0.55, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.caretIsOn.toggle()
                    self?.needsDisplay = true
                }
            }
            RunLoop.main.add(timer, forMode: .common)
            blink = timer
        } else if typist.string != t.words, !typist.hasMarkedText() {
            // Undone, or changed in some other way.
            typist.string = t.words
        }
        // Windows of input methods open beside the caret.
        let c = onView(Lettering.of(t).caret(typist.selectedRange().location).applying(t.place))
        typist.setFrameOrigin(NSPoint(x: c.x, y: c.y))
    }

    func textDidChange(_ n: Notification) {
        guard model.isWriting, let id = model.textID else { return }
        model.reshapeText(id, burst: "typing") { $0.words = typist.string }
        caretMoved()
    }

    fileprivate func caretMoved() {
        caretIsOn = true
        needsDisplay = true
    }

    fileprivate func step(down: Bool, extend: Bool) {
        guard let t = model.text else { return }
        let s = typist.selectedRange(), end = s.location + s.length
        let l = Lettering.of(t)
        let i = l.index(from: down ? end : s.location, down: down)
        typist.setSelectedRange(!extend ? NSRange(location: i, length: 0)
            : down ? NSRange(location: s.location, length: max(0, i - s.location)) : NSRange(location: i, length: end - i))
    }

    // MARK: Drawing


    override func draw(_ dirty: NSRect) {
        guard let c = NSGraphicsContext.current?.cgContext, !model.isTest else { return }
        let all = model.openTexts
        if model.showsLiveText, !model.phase.isBusy, model.objectSize.width > 0 {
            let metal = NSColor(Color(model.metal)).cgColor
            // Clear space is card, so it ends where the card does.
            let half = CGSize(width: model.objectSize.width / 2, height: model.objectSize.height / 2), r = Engine.corner(of: model.objectSize) * scale
            let a = onView(CGPoint(x: -half.width, y: -half.height)), b = onView(CGPoint(x: half.width, y: half.height))
            c.saveGState()
            c.addPath(CGPath(roundedRect: CGRect(x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y), cornerWidth: r, cornerHeight: r, transform: nil))
            c.clip()
            for t in all { space(t, metal, c) }
            c.restoreGState()
            for t in all { letters(t, c) }
        }
        guard isOn else { return }
        lines(c)
        for t in all where t.id == hovered && t.id != model.textID { outline(t, c, width: 1) }
        guard let t = model.text else { return }
        if model.isWriting {
            outline(t, c, width: 1)
            typing(t, c)
        } else {
            outline(t, c, width: 1.5)
            grips(t, c)
        }
    }

    private func letters(_ t: TextBox, _ c: CGContext) {
        let m = model.metal.mark
        let ink = CGColor(srgbRed: CGFloat(m.0) / 255, green: CGFloat(m.1) / 255, blue: CGFloat(m.2) / 255, alpha: 1)
        shape(Lettering.of(t).path, t, ink, t.thicker, c)
    }

    private func space(_ t: TextBox, _ metal: CGColor, _ c: CGContext) {
        let l = Lettering.of(t)
        guard !l.isEmpty else { return }
        switch t.space(overPhoto: model.facts[t.id]?.overPhoto ?? false) {
        case .off: break
        case .outline: shape(l.path, t, metal, 2 * t.clearMM + t.thicker, c)
        case .box: shape(CGPath(rect: l.full, transform: nil), t, metal, 2 * t.clearMM, c)
        }
    }

    private func shape(_ p: CGPath, _ t: TextBox, _ color: CGColor, _ wide: Double, _ c: CGContext) {
        c.saveGState()
        c.concatenate(toView)
        c.concatenate(t.place)
        c.addPath(p)
        c.setFillColor(color)
        c.fillPath()
        if wide > 0 {
            c.addPath(p)
            c.setStrokeColor(color)
            c.setLineWidth(wide)
            c.setLineJoin(.round)
            c.setLineCap(.round)
            c.strokePath()
        }
        c.restoreGState()
    }

    /// White over black, to show on any card without its color.
    private func twice(_ c: CGContext, _ p: CGPath, width: Double, dash: [CGFloat] = []) {
        c.saveGState()
        c.addPath(p)
        c.setStrokeColor(CGColor(gray: 0, alpha: 0.75))
        c.setLineWidth(width + 2)
        c.strokePath()
        c.addPath(p)
        c.setStrokeColor(CGColor(gray: 1, alpha: 1))
        c.setLineWidth(width)
        if !dash.isEmpty { c.setLineDash(phase: 0, lengths: dash) }
        c.strokePath()
        c.restoreGState()
    }

    private func outline(_ t: TextBox, _ c: CGContext, width: Double) {
        let p = CGMutablePath()
        p.addLines(between: Lettering.corners(frame(t), t).map(onView))
        p.closeSubpath()
        twice(c, p, width: width)
    }

    /// Dashed, so they are told apart from the frame by shape.
    private func lines(_ c: CGContext) {
        let w = model.objectSize.width / 2, h = model.objectSize.height / 2
        for g in guides {
            let p = CGMutablePath()
            p.move(to: onView(g.isVertical ? CGPoint(x: g.at, y: -h) : CGPoint(x: -w, y: g.at)))
            p.addLine(to: onView(g.isVertical ? CGPoint(x: g.at, y: h) : CGPoint(x: w, y: g.at)))
            twice(c, p, width: 1.5, dash: [7, 5])
        }
    }

    private func grips(_ t: TextBox, _ c: CGContext) {
        let all = handles(t), r = frame(t)
        if let turn = all.first(where: { $0.0 == .turn }) {
            let p = CGMutablePath()
            p.move(to: CGPoint(x: r.midX, y: r.minY).applying(t.place.concatenating(toView)))
            p.addLine(to: turn.1)
            twice(c, p, width: 1.5)
        }
        for (g, at) in all {
            c.saveGState()
            c.translateBy(x: at.x, y: at.y)
            c.rotate(by: t.angle * .pi / 180)
            c.setFillColor(CGColor(gray: 1, alpha: 1))
            c.setStrokeColor(CGColor(gray: 0, alpha: 0.8))
            c.setLineWidth(1.5)
            let shape = switch g {
            case .corner, .move: CGPath(ellipseIn: CGRect(x: -6, y: -6, width: 12, height: 12), transform: nil)
            case .side: CGPath(roundedRect: CGRect(x: -3.5, y: -8, width: 7, height: 16), cornerWidth: 3.5, cornerHeight: 3.5, transform: nil)
            case .turn: CGPath(ellipseIn: CGRect(x: -9, y: -9, width: 18, height: 18), transform: nil)
            }
            c.addPath(shape)
            c.drawPath(using: .fillStroke)
            c.restoreGState()
            if g == .turn, let i = NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 10, weight: .bold).applying(.init(paletteColors: [.black]))) {
                i.draw(in: NSRect(x: at.x - i.size.width / 2, y: at.y - i.size.height / 2, width: i.size.width, height: i.size.height), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            }
        }
    }

    /// The selection, or the caret.
    private func typing(_ t: TextBox, _ c: CGContext) {
        let l = Lettering.of(t), s = typist.selectedRange()
        c.saveGState()
        c.concatenate(toView)
        c.concatenate(t.place)
        if s.length > 0 {
            c.setFillColor(NSColor.selectedTextBackgroundColor.withAlphaComponent(0.55).cgColor)
            for r in l.highlights(s) { c.fill(r) }
        } else if caretIsOn {
            let p = l.caret(min(s.location, (t.words as NSString).length)), wide = 2 / scale
            c.setFillColor(CGColor(gray: 0, alpha: 0.75))
            c.fill(CGRect(x: p.x - wide, y: p.y - 1.25 * t.size, width: 2 * wide, height: 1.6 * t.size))
            c.setFillColor(CGColor(gray: 1, alpha: 1))
            c.fill(CGRect(x: p.x - wide / 2, y: p.y - 1.25 * t.size, width: wide, height: 1.6 * t.size))
        }
        c.restoreGState()
    }

    // MARK: VoiceOver

    override func accessibilityChildren() -> [Any]? {
        guard let window, isOn else { return [] }
        return model.openTexts.map { t in
            let r = window.convertToScreen(convert(Lettering.of(t).bounds(t).applying(toView), to: nil))
            let e = NSAccessibilityElement.element(withRole: .button, frame: r, label: "Text: \(t.words)", parent: self) as! NSAccessibilityElement
            e.setAccessibilitySelected(t.id == model.textID)
            e.setAccessibilityCustomActions([NSAccessibilityCustomAction(name: "Select") { [weak model] in
                MainActor.assumeIsolated { model?.select(t.id) }
                return true
            }])
            return e
        }
    }
}
