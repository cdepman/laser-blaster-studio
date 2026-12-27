import AppKit
import CLightBeam
import SceneKit
import SwiftUI

/// The solid case: brass, with the design cut into it. The case lies on its side with the head on the left. More turns
/// go down on the side that faces you, the same way as on the flat page.
@MainActor
final class CasingStage: NSObject, ObservableObject {
    /// What faces you, in turns from the seam. Apart, because it changes with every frame.
    final class Facing: ObservableObject { @Published var turn = 0.0 }

    let facing = Facing()
    let scene = SCNScene()
    let camera = SCNNode()
    /// It turns slowly by itself. Any touch stops it.
    @Published var isTurning: Bool { didSet { if isTurning { isFollowing = false }; run() } }
    @Published private(set) var isMoved = false
    /// It turns as a practice run does, until it is turned by hand.
    var isFollowing = false
    private(set) var zoom = 1.0
    /// How far it is swung to the side, radians.
    private(set) var swing = 0.12
    /// The middle of the view, mm from the head.
    private(set) var middle = length / 2
    private var goal: (turn: Double, middle: Double)?

    private static let length = CasingArt.outline.last?.z ?? 99, view = 18 * Double.pi / 180
    private let turner = SCNNode(), swinger = SCNNode()
    private let art = SCNNode()
    private let skin = CasingStage.brass(), plain = CasingStage.brass()
    private weak var home: NSView?
    private var link: CADisplayLink?
    private var last: CFTimeInterval?
    private var shape = CGSize(width: 3, height: 1)
    private var painting: Task<Void, Never>?

    override init() {
        isTurning = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        super.init()
        scene.lightingEnvironment.contents = Self.room()
        scene.lightingEnvironment.intensity = 1.5
        let lamp = SCNNode()
        lamp.light = SCNLight()
        lamp.light?.type = .directional
        lamp.light?.intensity = 500
        lamp.eulerAngles = SCNVector3(-0.9, -0.5, 0)
        scene.rootNode.addChildNode(lamp)
        let c = SCNCamera()
        (c.fieldOfView, c.projectionDirection, c.zNear, c.zFar) = (Self.view * 180 / .pi, .horizontal, 5, 3000)
        camera.camera = c
        scene.rootNode.addChildNode(camera)
        scene.rootNode.addChildNode(swinger)
        swinger.addChildNode(turner)
        turner.addChildNode(art)
        build(nil)
        place()
    }

    // MARK: The design on it

    /// The bare case at once, and then its design. The last one stays until the new one is ready.
    func show(_ a: CasingArt?) {
        painting?.cancel()
        guard let a else { build(nil); return }
        painting = Task {
            let made = await Task.detached(priority: .userInitiated) { a.skin() }.value
            guard !Task.isCancelled, let made else { return }
            paint(a, made)
        }
    }

    func paint(_ a: CasingArt, _ s: CasingArt.Skin) {
        for (p, image) in [(skin.diffuse, s.color), (skin.roughness, s.rough), (skin.metalness, s.metal), (skin.normal, s.relief)] {
            p.contents = image
            (p.wrapS, p.wrapT) = (.clamp, .repeat)
            (p.minificationFilter, p.magnificationFilter, p.mipFilter, p.maxAnisotropy) = (.linear, .linear, .linear, 16)
        }
        build(a)
    }

    // MARK: A practice run

    /// Shows how much is engraved at a moment. With no run, all of it.
    func show(_ run: CasingRun?, at m: LbMoment?) {
        guard let run, let m, let zone = run.stages.indices.contains(Int(m.zone)) ? run.stages[Int(m.zone)] : nil else {
            if skin.shaderModifiers != nil { skin.shaderModifiers = nil }
            return
        }
        let width = 1 / Double(zone.strips)
        for (k, v) in [("zoneFrom", zone.skin0), ("zoneTo", zone.skin1), ("passNow", Double(m.pass)), ("passAll", Double(run.passes)), ("stripNow", Double(m.strip)),
                       ("stripWide", width), ("stripFirst", m.first), ("stripPart", m.part), ("beamOn", m.is_turning || m.part >= 1 ? 0 : 1)] {
            skin.setValue(NSNumber(value: Float(v)), forKey: k)
        }
        if skin.shaderModifiers == nil { skin.shaderModifiers = [.surface: Self.progress] }
        if isFollowing, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            facing.turn = m.turned - m.turned.rounded(.down)
            place()
        }
    }

    /// Bare brass where nothing is engraved yet, and marks that get stronger with every pass. The same sum as `Run::passes_at`.
    /// The strip under the beam is lit.
    private static let progress = """
    #pragma arguments
    float zoneFrom;
    float zoneTo;
    float passNow;
    float passAll;
    float stripNow;
    float stripWide;
    float stripFirst;
    float stripPart;
    float beamOn;
    #pragma body
    float2 at = _surface.diffuseTexcoord;
    float done = at.x < zoneFrom ? passAll : 0.0;
    float lit = 0.0;
    if (at.x >= zoneFrom && at.x <= zoneTo) {
        float strip = floor(fract(at.y - stripFirst + 1.0) / stripWide);
        float part = (at.x - zoneFrom) / (zoneTo - zoneFrom);
        done = passNow + ((strip < stripNow || (strip == stripNow && part < stripPart)) ? 1.0 : 0.0);
        lit = strip == stripNow ? beamOn : 0.0;
    }
    float much = done < 0.5 ? 0.0 : 0.45 + 0.55 * done / passAll;
    _surface.diffuse.rgb = mix(float3(\(linear(CasingArt.brass.0)), \(linear(CasingArt.brass.1)), \(linear(CasingArt.brass.2))), _surface.diffuse.rgb, much);
    _surface.metalness = mix(1.0, _surface.metalness, much);
    _surface.roughness = mix(0.26, _surface.roughness, much);
    _surface.normal = normalize(mix(_surface.geometryNormal, _surface.normal, much));
    _surface.emission.rgb += lit * float3(0.0, 0.42, 0.60);
    """

    private static func linear(_ c: Double) -> Double { c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }

    private static func brass() -> SCNMaterial {
        let m = SCNMaterial(), c = CasingArt.brass
        m.lightingModel = .physicallyBased
        m.diffuse.contents = NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: 1)
        (m.metalness.contents, m.roughness.contents) = (1.0, 0.26)
        return m
    }

    /// The outline turned around its axis. The part with the design has its picture laid on by length of metal, as it is engraved.
    private func build(_ a: CasingArt?) {
        turner.childNodes.filter { $0 !== art }.forEach { $0.removeFromParentNode() }
        var line = CasingArt.outline
        let ends = a.map { [$0.from, $0.to] } ?? []
        for z in ends where !line.contains(where: { abs($0.z - z) < 1e-9 }) { line.append((z, CasingArt.radius(z))) }
        line.sort { $0.z < $1.z }
        var bare: [Strip] = [], drawn: [Strip] = [], s = 0.0
        let far = { (p: (z: Double, r: Double), q: (z: Double, r: Double)) in hypot(q.z - p.z, q.r - p.r) }
        let inside = { (p: (z: Double, r: Double), q: (z: Double, r: Double)) in a.map { p.z >= $0.from - 1e-9 && q.z <= $0.to + 1e-9 } ?? false }
        let pairs = Array(zip(line, line.dropFirst())), whole = pairs.filter { inside($0, $1) }.map { far($0, $1) }.reduce(0, +)
        for (p, q) in pairs where far(p, q) > 1e-9 {
            if inside(p, q) {
                drawn.append(Strip(p: p, q: q, from: s / whole, to: (s + far(p, q)) / whole))
                s += far(p, q)
            } else {
                bare.append(Strip(p: p, q: q))
            }
        }
        if let first = line.first, let end = line.last {
            // The head with the ring around its primer, the rim of the mouth, and the inside.
            let pocket = 4.0
            bare.append(Strip(p: (first.z, pocket), q: (first.z, first.r)))
            bare.append(Strip(p: (first.z + 0.4, 0), q: (first.z + 0.4, pocket - 0.25)))
            bare.append(Strip(p: (end.z, end.r), q: (end.z, end.r - 0.6)))
            let dark = SCNMaterial()
            (dark.lightingModel, dark.isDoubleSided) = (.physicallyBased, true)
            (dark.diffuse.contents, dark.metalness.contents, dark.roughness.contents) = (NSColor(srgbRed: 0.16, green: 0.11, blue: 0.05, alpha: 1), 0.6, 0.7)
            let hole = SCNNode(geometry: Self.mesh([Strip(p: (end.z - 30, end.r - 0.6), q: (end.z, end.r - 0.6)), Strip(p: (end.z - 30, 0), q: (end.z - 30, end.r - 0.6)), Strip(p: (first.z + 0.01, pocket - 0.25), q: (first.z + 0.01, pocket))]))
            hole.geometry?.materials = [dark]
            turner.addChildNode(hole)
        }
        let rest = SCNNode(geometry: Self.mesh(bare))
        rest.geometry?.materials = [plain]
        turner.addChildNode(rest)
        art.geometry = drawn.isEmpty ? nil : Self.mesh(drawn)
        art.geometry?.materials = [skin]
    }

    /// Part of the outline, and which part of the picture goes on it.
    private struct Strip { var p: (z: Double, r: Double), q: (z: Double, r: Double), from = 0.0, to = 0.0 }

    private static func mesh(_ strips: [Strip]) -> SCNGeometry {
        let n = 256
        var points: [SCNVector3] = [], normals: [SCNVector3] = [], places: [CGPoint] = [], corners: [Int32] = []
        for s in strips {
            let l = hypot(s.q.z - s.p.z, s.q.r - s.p.r), along = (s.q.r - s.p.r) / l, out = (s.q.z - s.p.z) / l
            let first = Int32(points.count)
            for j in 0...n {
                let t = Double(j) / Double(n), (y, z) = (-sin(t * 2 * .pi), cos(t * 2 * .pi))
                for (e, f) in [(s.p, s.from), (s.q, s.to)] {
                    points.append(SCNVector3(e.z, y * e.r, z * e.r))
                    normals.append(SCNVector3(-along, y * out, z * out))
                    places.append(CGPoint(x: f, y: t))
                }
                if j < n {
                    let a = first + Int32(2 * j)
                    corners += [a, a + 2, a + 1, a + 1, a + 2, a + 3]
                }
            }
        }
        return SCNGeometry(sources: [SCNGeometrySource(vertices: points), SCNGeometrySource(normals: normals), SCNGeometrySource(textureCoordinates: places)],
                           elements: [SCNGeometryElement(indices: corners, primitiveType: .triangles)])
    }

    /// What the metal reflects: a dim room with a long lamp above and a fainter one below.
    private static func room() -> CGImage? {
        let w = 1024, h = 512
        var v = [UInt8](repeating: 255, count: w * h * 4)
        func lamp(_ d: Double, _ wide: Double, _ soft: Double) -> Double { let t = max(0, min(1, (wide + soft - abs(d)) / soft)); return t * t * (3 - 2 * t) }
        for y in 0..<h {
            let up = 90 - 180 * (Double(y) + 0.5) / Double(h)
            for x in 0..<w {
                let turn = Double(x) / Double(w) * 2 * .pi
                let base = 0.22 + 0.12 * (up + 90) / 180
                let light = 0.86 * lamp(up - 48, 9, 13) * (0.82 + 0.18 * cos(turn * 3)) + 0.30 * lamp(up + 32, 5, 20) + 0.16 * lamp(up - 8, 2, 14)
                let c = UInt8(min(1, base + light) * 255)
                (v[4 * (y * w + x)], v[4 * (y * w + x) + 1], v[4 * (y * w + x) + 2]) = (c, c, UInt8(Double(c) * 0.97))
            }
        }
        guard let from = CGDataProvider(data: Data(v) as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: from, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    // MARK: Turning it

    func drag(_ by: CGSize) {
        hold()
        let k = millimeters
        // The metal under the pointer goes with it.
        spin(by.height * k / 10 / (2 * .pi))
        if zoom > 1.05 { middle -= by.width * k } else { swing = max(-1.1, min(1.1, swing + by.width * 0.006)) }
        moved()
    }

    /// Turns it by hand, so that what faces you is this many turns further.
    func turn(_ by: Double) { hold(); spin(by); moved() }
    func slide(_ by: Double) {
        hold()
        if zoom > 1.05 { middle += by * 12 / zoom } else { swing = max(-1.1, min(1.1, swing - by * 0.15)) }
        moved()
    }

    func zoom(by f: Double) {
        guard f.isFinite, f > 0 else { return }
        goal = nil
        zoom = max(1, min(8, zoom * f))
        moved()
    }

    /// Turns a place on the case to the front, the short way around.
    func face(_ turn: Double, at z: Double) {
        hold()
        goal = (turn, zoom > 1.05 ? z : middle)
        if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion || home?.window == nil { finishTurn() } else { run() }
    }

    func reset() {
        (zoom, swing, middle, goal) = (1, 0.12, Self.length / 2, nil)
        moved()
        isMoved = false
    }

    private func finishTurn() {
        guard let g = goal else { return }
        (facing.turn, middle, goal) = (g.turn - g.turn.rounded(.down), g.middle, nil)
        moved()
    }

    private func hold() { goal = nil; isFollowing = false; if isTurning { isTurning = false } }
    private func spin(_ by: Double) { let t = facing.turn + by; facing.turn = t - t.rounded(.down) }

    private func moved() {
        middle = max(0, min(Self.length, zoom > 1.05 ? middle : Self.length / 2))
        let now = zoom > 1.05 || abs(swing - 0.12) > 0.01
        if now != isMoved { isMoved = now }
        place()
    }

    private var distance: Double {
        // The whole case fits, whatever the shape of the view.
        max(Self.length / 2 / 0.9, 20.5 / 2 / 0.62 * shape.width / max(1, shape.height)) / tan(Self.view / 2) / zoom
    }
    /// In one point of the view.
    private var millimeters: Double { 2 * distance * tan(Self.view / 2) / max(1, shape.width) }

    private func place() {
        SCNTransaction.begin()
        SCNTransaction.disableActions = true
        turner.position = SCNVector3(-middle, 0, 0)
        turner.eulerAngles = SCNVector3(-facing.turn * 2 * .pi, 0, 0)
        swinger.eulerAngles = SCNVector3(0.08, swing, 0)
        camera.position = SCNVector3(0, 0, distance)
        SCNTransaction.commit()
    }

    func resized(_ s: CGSize) { if s != shape, s.width > 0 { shape = s; place() } }

    /// Only while something moves.
    func attach(_ v: NSView?) { home = v; link?.invalidate(); link = nil; run() }

    private func run() {
        link?.isPaused = !(isTurning || goal != nil)
        guard isTurning || goal != nil, link == nil, let home, home.window != nil else { last = nil; return }
        let l = home.displayLink(target: self, selector: #selector(tick))
        l.preferredFrameRateRange = CAFrameRateRange(minimum: 24, maximum: 60, preferred: 30)
        l.add(to: .main, forMode: .common)
        link = l
    }

    @objc private func tick(_ l: CADisplayLink) {
        step(min(0.1, l.timestamp - (last ?? l.timestamp)))
        last = l.timestamp
    }

    func step(_ seconds: Double) {
        if let g = goal {
            let left = (g.turn - facing.turn) - (g.turn - facing.turn).rounded(), k = 1 - exp(-7 * seconds)
            spin(left * k)
            middle += (g.middle - middle) * k
            if abs(left) < 0.0008, abs(g.middle - middle) < 0.05 { finishTurn(); run() } else { moved() }
        } else if isTurning {
            spin(seconds / 26)
            place()
        }
    }
}

/// The solid case on screen.
struct CasingSolid: NSViewRepresentable {
    let stage: CasingStage
    let label: String

    func makeNSView(context: Context) -> CasingSolidView { CasingSolidView(stage) }
    func updateNSView(_ v: CasingSolidView, context: Context) { v.setAccessibilityLabel(label) }
    static func dismantleNSView(_ v: CasingSolidView, coordinator: ()) { v.stage.attach(nil) }
}

final class CasingSolidView: SCNView {
    let stage: CasingStage

    init(_ s: CasingStage) {
        stage = s
        super.init(frame: .zero, options: nil)
        (scene, pointOfView, backgroundColor, antialiasingMode, allowsCameraControl) = (s.scene, s.camera, .clear, .multisampling4X, false)
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
        setAccessibilityHelp("Turns the casing. Up and down arrows turn it, left and right swing it, plus and minus zoom, and 0 goes back.")
    }
    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); stage.attach(window == nil ? nil : self) }
    override func layout() { super.layout(); stage.resized(bounds.size) }

    override var acceptsFirstResponder: Bool { true }
    override var canBecomeKeyView: Bool { true }
    override var focusRingMaskBounds: NSRect { bounds.insetBy(dx: 3, dy: 3) }
    override func drawFocusRingMask() { NSBezierPath(roundedRect: focusRingMaskBounds, xRadius: 8, yRadius: 8).fill() }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with e: NSEvent) { window?.makeFirstResponder(self); NSCursor.closedHand.set() }
    override func mouseUp(with e: NSEvent) { NSCursor.openHand.set(); window?.invalidateCursorRects(for: self) }
    override func mouseDragged(with e: NSEvent) { stage.drag(CGSize(width: e.deltaX, height: -e.deltaY)) }
    override func scrollWheel(with e: NSEvent) { stage.zoom(by: exp(e.scrollingDeltaY * (e.hasPreciseScrollingDeltas ? 0.006 : 0.08))) }
    override func magnify(with e: NSEvent) { stage.zoom(by: 1 + e.magnification) }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }

    override func keyDown(with e: NSEvent) {
        let small = e.modifierFlags.contains(.shift) ? 0.2 : 1.0
        switch e.specialKey {
        case .upArrow: stage.turn(small / 24)
        case .downArrow: stage.turn(-small / 24)
        case .leftArrow: stage.slide(-small)
        case .rightArrow: stage.slide(small)
        default:
            switch e.charactersIgnoringModifiers {
            case "+", "=": stage.zoom(by: 1.25)
            case "-", "_": stage.zoom(by: 0.8)
            case "0": stage.reset()
            default: super.keyDown(with: e)
            }
        }
    }

    override func accessibilityValue() -> Any? { "\(Int((stage.facing.turn * 360).rounded()) % 360) degrees from the seam" }
    override func accessibilityPerformIncrement() -> Bool { stage.turn(1 / 12); return true }
    override func accessibilityPerformDecrement() -> Bool { stage.turn(-1 / 12); return true }
}
