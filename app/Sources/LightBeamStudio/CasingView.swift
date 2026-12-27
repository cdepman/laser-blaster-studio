import SwiftUI

/// A design on a case: the solid one above, and the same art laid flat below.
struct CasingBed: View {
    @EnvironmentObject private var model: Model
    @StateObject private var stage = CasingStage()
    @StateObject private var player = RunPlayer()
    @State private var showSpots = true
    @State var practices = false

    /// What a run is planned from.
    private struct Wanted: Equatable { let art: ObjectIdentifier, passes: Int, cleaning: Int, setup: RotarySetup }
    private var wanted: Wanted? { practices ? model.casing.map { Wanted(art: ObjectIdentifier($0), passes: model.passes, cleaning: model.cleaning, setup: model.rotary) } : nil }

    var body: some View {
        VStack(spacing: 0) {
            CasingSolid(stage: stage, label: label)
                .help("Drag to turn. Scroll or pinch to zoom.")
                .frame(maxWidth: .infinity, minHeight: 150, maxHeight: .infinity)
                .overlay { if model.isPlanning, model.casing == nil { ProgressView().controlSize(.large) } }
            HStack(spacing: 10) {
                Picker("Below the casing", selection: $practices) {
                    Text("Flat view").tag(false)
                    Text("Practice run").tag(true)
                }
                .pickerStyle(.segmented).labelsHidden().fixedSize()
                ViewThatFits(in: .horizontal) {
                    buttons
                    buttons.labelStyle(.iconOnly)
                }
                // Left out where there is no room: the case has it as a tip.
                ViewThatFits(in: .horizontal) {
                    Text("Drag to turn. Scroll or pinch to zoom.").font(.callout).foregroundStyle(.secondary).fixedSize()
                    Color.clear.frame(width: 0, height: 1)
                }
                .layoutPriority(-1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 24).padding(.bottom, 14)
            if practices, model.casing != nil {
                RunPane(player: player).padding(.horizontal, 24)
            } else if let art = model.casing {
                CasingFlat(art: art, stage: stage, showSpots: showSpots)
                    .aspectRatio((art.page.width + CasingFlat.sides * 2) / (art.page.height + CasingFlat.top + CasingFlat.bottom), contentMode: .fit)
                    .frame(maxHeight: 330)
                    .padding(.horizontal, 24)
            } else {
                Color.clear.frame(maxHeight: 330)
            }
            notes.padding(12).frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: model.casing.map(ObjectIdentifier.init), initial: true) { stage.show(model.casing) }
        .onChange(of: practices) { _, on in if on { stage.isTurning = false } }
        .task(id: wanted) { await plan() }
        .onDisappear { player.pause() }
    }

    private var buttons: some View {
        HStack(spacing: 10) {
            if !practices {
                Button { stage.isTurning.toggle() } label: { Label(stage.isTurning ? "Stop turning" : "Turn slowly", systemImage: stage.isTurning ? "pause.fill" : "play.fill") }
                    .help(stage.isTurning ? "Stop turning" : "Turn slowly")
            }
            Button("Whole casing") { stage.reset() }.disabled(!stage.isMoved)
        }
        .fixedSize()
    }

    private func plan() async {
        player.load(nil, on: stage)
        guard let w = wanted, let art = model.casing else { return }
        // Let typing and sliders settle.
        try? await Task.sleep(for: .milliseconds(150))
        guard !Task.isCancelled else { return }
        let made = await Task.detached(priority: .userInitiated) { Result { try CasingRun(art, w.setup, passes: w.passes, cleaning: w.cleaning) } }.value
        if !Task.isCancelled { player.load(made, on: stage) }
    }

    private var label: String {
        guard let art = model.casing else { return "A bare .50 BMG casing" }
        return "\(model.design?.name ?? "Design") on a brass .50 BMG casing, \(art.layout.repeats) times around"
    }

    private var notes: some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Self.warnings(model), id: \.self) { s in
                Label(s, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
            }
            if model.casing?.spots.isEmpty == false {
                Toggle("Show them on the flat view", isOn: $showSpots).toggleStyle(.checkbox).padding(.leading, 22)
            }
            Label("Depth and color here are only a drawing. A real test will show how the marks look.", systemImage: "info.circle")
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(10)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
    }

    static func warnings(_ model: Model) -> [String] {
        var out = model.problem.map { [$0] } ?? []
        guard let a = model.casing else { return out }
        if !a.meets { out.append("The art doesn't meet at the seam. Its top and bottom edges need to match.") }
        if a.isCut { out.append("Some art is past the ends of the area, so it is cut off.") }
        if let z = a.fineFrom {
            let part = z < a.body ? "on the body" : z < a.neck ? "on the shoulder" : "on the neck"
            out.append("Some lines or gaps get thinner than about 0.2 mm, starting \(part), \(Int(z)) mm from the head. They may not engrave cleanly.")
        }
        if !model.openTexts.isEmpty { out.append("Text added on the card isn't shown on casings.") }
        return out
    }
}

/// The page that goes around the case, with its parts named.
struct CasingFlat: View {
    /// Room around the page for words, in the page's own mm.
    static let sides = 7.0, top = 6.0, bottom = 6.0
    let art: CasingArt
    let stage: CasingStage
    let showSpots: Bool

    var body: some View {
        GeometryReader { g in
            let k = min(g.size.width / (art.page.width + 2 * Self.sides), g.size.height / (art.page.height + Self.top + Self.bottom))
            let w = art.page.width * k, h = art.page.height * k, left = (g.size.width - w) / 2, top = Self.top * k
            ZStack(alignment: .topLeading) {
                Image(nsImage: art.image).resizable().interpolation(.high).frame(width: w, height: h)
                    .overlay(alignment: .topLeading) { if showSpots { spots(k) } }
                    .overlay { lines(w, h) }
                    .overlay { FacingLine(facing: stage.facing) }
                    .clipShape(Rectangle())
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 0).onEnded { v in
                        let p = art.place(x: v.location.x / w, y: min(max(v.location.y / h, 0), 1))
                        stage.face(p.turn, at: p.z)
                    })
                    .help("Click to turn the casing there")
                    .offset(x: left, y: top)
                ForEach(zones, id: \.name) { z in
                    Text(z.name).font(.callout.weight(.medium)).fixedSize()
                        .position(x: left + (z.from + z.to) / 2 * w, y: top - 11)
                }
                ForEach([top, top + h], id: \.self) { y in
                    Text("Seam").font(.callout).fixedSize().position(x: left - 22, y: y)
                    Text("Seam").font(.callout).fixedSize().position(x: left + w + 22, y: y)
                }
                Text("Head end").font(.callout).foregroundStyle(.secondary).fixedSize().position(x: left + 32, y: top + h + 12)
                Text(art.layout.whole ? "Mouth end" : "Shoulder").font(.callout).foregroundStyle(.secondary).fixedSize().position(x: left + w - 34, y: top + h + 12)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Flat view. \(zones.map(\.name).joined(separator: ", ")). The seam is along the top and bottom.")
        .accessibilityAction(named: "Turn the casing to the seam") { stage.face(0, at: (art.from + art.to) / 2) }
        .accessibilityAction(named: "Turn the casing to the side across from the seam") { stage.face(0.5, at: (art.from + art.to) / 2) }
    }

    private var zones: [(name: String, from: Double, to: Double)] {
        let a = art.along(art.body), b = art.along(art.neck)
        return art.layout.whole ? [("Body", 0, a), ("Shoulder", a, b), ("Neck", b, 1)] : [("Body", 0, 1)]
    }

    /// Dark under light, so they show on brass and on marks.
    private func lines(_ w: Double, _ h: Double) -> some View {
        ZStack {
            let parts = Path { p in
                for z in zones.dropFirst() { p.move(to: CGPoint(x: z.from * w, y: 0)); p.addLine(to: CGPoint(x: z.from * w, y: h)) }
            }
            parts.stroke(.black, lineWidth: 3)
            parts.stroke(.white, lineWidth: 1.2)
            let seam = Path { p in for y in [0, h] { p.move(to: CGPoint(x: 0, y: y)); p.addLine(to: CGPoint(x: w, y: y)) } }
            seam.stroke(.black, lineWidth: 5)
            seam.stroke(.white, style: StrokeStyle(lineWidth: 3, dash: [9, 6]))
        }
        .allowsHitTesting(false)
    }

    private func spots(_ k: Double) -> some View {
        ForEach(Array(art.spots.prefix(60).enumerated()), id: \.offset) { _, s in
            let r = s.box.insetBy(dx: -0.8, dy: -0.8)
            RoundedRectangle(cornerRadius: 3).strokeBorder(.black, lineWidth: 3)
                .overlay { RoundedRectangle(cornerRadius: 3).inset(by: 0.8).strokeBorder(.yellow, lineWidth: 1.5) }
                .frame(width: r.width * k, height: r.height * k).offset(x: r.minX * k, y: r.minY * k)
        }
        .allowsHitTesting(false)
    }
}

/// Which part of the flat page faces you on the solid case.
private struct FacingLine: View {
    @ObservedObject var facing: CasingStage.Facing

    var body: some View {
        GeometryReader { g in
            let y = facing.turn * g.size.height
            ZStack(alignment: .topLeading) {
                Rectangle().fill(.black.opacity(0.55)).frame(height: 3).offset(y: y - 1.5)
                Rectangle().fill(Color.trace).frame(height: 1.5).offset(y: y - 0.75)
                Text("Facing you").font(.caption.weight(.semibold)).foregroundStyle(.black)
                    .padding(.horizontal, 6).padding(.vertical, 2)
                    .background(Color.trace, in: Capsule()).fixedSize()
                    .offset(x: 8, y: min(max(y - 9, 2), g.size.height - 20))
            }
        }
        .allowsHitTesting(false)
    }
}

/// How the design goes around the case.
struct CasingChoices: View {
    @EnvironmentObject private var model: Model
    let layout: Casing.Layout

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 12) {
                heading("Pattern")
                choice("The pattern is the", \.dark, ("Dark parts", true), ("Light parts", false))
                choice("Cut away the", \.away, ("Pattern", false), ("Background", true))
                    .help("Cutting the pattern sinks it into the brass. Cutting the background leaves the pattern standing.")
                if let a = model.casing { Text("About \(Int((a.share * 100).rounded()))% of the area is cut.").font(.callout).foregroundStyle(.secondary) }
            }
            Divider()
            VStack(alignment: .leading, spacing: 14) {
                heading("Fit")
                VStack(alignment: .leading, spacing: 6) {
                    Text("Area")
                    Picker("Area", selection: bind(\.whole)) {
                        Text("Body only").tag(false)
                        Text("Body, shoulder and neck").tag(true)
                    }
                    .labelsHidden()
                }
                count("Repeats around", \.repeats)
                Toggle("Repeat along the casing too", isOn: bind(\.fill)).toggleStyle(.checkbox)
                    .help("Covers the whole area with a small pattern.")
                Knob(name: "Size", unit: "%", value: (layout.size * 1000).rounded() / 10, range: 10...100, typed: 1...100, step: 1) { v in model.editCasing { $0.size = v / 100 } }
                Knob(name: "Move along", unit: "mm", value: layout.along, range: -50...50, typed: -100...100, step: 0.5) { v in model.editCasing { $0.along = v } }
                Knob(name: "Turn", unit: "°", value: layout.around, range: 0...360, typed: -360...360, step: 1) { v in model.editCasing { $0.around = v } }
                Button("Reset the fit") { model.resetCasing() }
            }
            Divider()
            RotaryChoices()
            Divider()
            VStack(alignment: .leading, spacing: 8) {
                Button("Open the sample pattern") { model.addCasingSample() }
                Button("Save a blank casing template") { Files.saveCasingTemplate(whole: layout.whole) }
            }
        }
    }

    private func heading(_ s: String) -> some View { Text(s).font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader) }

    private func bind<T>(_ k: WritableKeyPath<Casing.Layout, T>) -> Binding<T> { Binding { layout[keyPath: k] } set: { v in model.editCasing { $0[keyPath: k] = v } } }

    private func choice(_ name: String, _ k: WritableKeyPath<Casing.Layout, Bool>, _ a: (String, Bool), _ b: (String, Bool)) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(name)
            Picker(name, selection: bind(k)) {
                Text(a.0).tag(a.1)
                Text(b.0).tag(b.1)
            }
            .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())
        }
    }

    private func count(_ name: String, _ k: WritableKeyPath<Casing.Layout, Int>) -> some View {
        HStack {
            NumberField(name: name, unit: "", value: Double(layout[keyPath: k]), typed: 1...200, whole: true) { v in model.editCasing { $0[keyPath: k] = Int(v) } }
            Stepper(name, value: bind(k), in: 1...200).labelsHidden()
        }
    }
}
