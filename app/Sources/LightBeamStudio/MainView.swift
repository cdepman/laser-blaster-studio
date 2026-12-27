import SwiftUI

extension Color {
    init(_ m: Metal) {
        let c = m.rgb
        self.init(.sRGB, red: Double(c.0) / 255, green: Double(c.1) / 255, blue: Double(c.2) / 255)
    }
}

func clock(_ s: Double) -> String {
    let n = max(0, Int(s.rounded()))
    return "\(n / 60):" + String(format: "%02d", n % 60)
}

struct MainView: View {
    @EnvironmentObject private var model: Model
    @Binding var actualSize: Bool
    @State private var over = false

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Sidebar().frame(width: 224)
                Divider()
                Bed(actualSize: $actualSize)
                Divider()
                Choices().frame(width: 296)
            }
            RunBar()
        }
        .overlay {
            if over {
                RoundedRectangle(cornerRadius: 12).strokeBorder(Color.accentColor, lineWidth: 4).padding(4).allowsHitTesting(false)
            }
        }
        .dropDestination(for: URL.self) { urls, _ in model.add(urls) } isTargeted: { over = $0 && !model.phase.isBusy }
        // The window, with its status and Stop button, stays open during a run.
        .windowDismissBehavior(model.phase.isBusy ? .disabled : .automatic)
        .alert(model.unreadable.first.map { u in u.design.map { "The text on “\($0)” couldn't be read" } ?? "Your settings couldn't be read" } ?? "",
               isPresented: Binding { !model.unreadable.isEmpty } set: { if !$0, !model.unreadable.isEmpty { model.unreadable.removeFirst() } },
               presenting: model.unreadable.first) { u in
            Button("OK") {}
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([u.file]) }
        } message: { u in
            Text((u.design == nil ? "\(appName) started with its defaults." : "The design itself is fine, and is shown without text.")
                + " The old file is kept as \(u.file.lastPathComponent)." + (u.moved ? "" : " Changes won't be saved until it is moved."))
        }
        .sheet(isPresented: $model.isMeasuring) { MeasureRotary() }
        .navigationTitle(model.isTest ? "Test card" : model.design?.name ?? appName)
    }
}

struct Sidebar: View {
    @EnvironmentObject private var model: Model

    var body: some View {
        VStack(spacing: 0) {
            List(selection: Binding { model.choice } set: { if let c = $0, !model.phase.isBusy { model.choice = c } }) {
                Section("Designs") {
                    ForEach(model.designs) { d in
                        HStack(spacing: 11) {
                            Thumbnail(image: model.thumbnails[d.id], metal: d.metal, isCasing: d.isCasing)
                            Text(d.name).lineLimit(2)
                        }
                        .padding(.vertical, 3)
                        .tag(Model.Choice.design(d.id))
                        .contextMenu {
                            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([d.file]) }
                            Button("Open in Default Program") { NSWorkspace.shared.open(d.file) }
                            Divider()
                            Button("Remove from List") { model.remove(d.id) }
                        }
                    }
                    Button { Files.open(into: model) } label: {
                        // Not a Label: the sidebar sets its own icon width, and the words must line up with the names.
                        HStack(spacing: 11) {
                            Image(systemName: "plus").frame(width: 44).accessibilityHidden(true)
                            Text("Add a design")
                        }
                        .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .selectionDisabled()
                }
            }
            .listStyle(.sidebar)
            .onDeleteCommand { if let id = model.design?.id { model.remove(id) } }
            Divider()
            Button { model.choice = .testCard } label: {
                HStack(spacing: 11) {
                    Image(systemName: "square.grid.3x3").font(.system(size: 20)).frame(width: 28)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Test card").fontWeight(.medium)
                        Text("Find the best settings").font(.callout).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 10).padding(.vertical, 8)
                .background { RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(model.isTest ? 0.12 : 0)) }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(8)
            .accessibilityAddTraits(model.isTest ? .isSelected : [])
        }
        .disabled(model.phase.isBusy)
        .opacity(model.phase.isBusy ? 0.5 : 1)
    }
}

struct Thumbnail: View {
    let image: NSImage?
    let metal: Metal
    var isCasing = false

    var body: some View {
        let wide = isCasing || (image?.size.width ?? 0) > (image?.size.height ?? 1)
        ZStack {
            if isCasing { Color(.sRGB, red: CasingArt.brass.0, green: CasingArt.brass.1, blue: CasingArt.brass.2) } else { Color(metal) }
            if let image { Image(nsImage: image).resizable().interpolation(.high) }
        }
        .frame(width: wide ? 44 : 28, height: wide ? 28 : 44)
        // As round as the card itself, its width being 28 points.
        .clipShape(RoundedRectangle(cornerRadius: Engine.corner(of: Engine.card) * 28 / Engine.card.width))
        // One width for all, so the names line up.
        .frame(width: 44)
        .accessibilityHidden(true)
    }
}

/// The card on the laser's bed.
struct Bed: View {
    @EnvironmentObject private var model: Model
    @Binding var actualSize: Bool
    @State private var showSpots = true
    @StateObject private var playback = Playback()
    @State private var magnify = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            (scheme == .dark ? Color(white: 0.17) : Color(red: 0.81, green: 0.823, blue: 0.815))
            if model.choice == nil {
                empty
            } else if model.isCasing {
                CasingBed()
            } else {
                // The card gets the room the notes leave, so they never cover it.
                VStack(spacing: 0) {
                    GeometryReader { g in
                        let size = model.job?.size ?? (model.isTest ? Engine.card : model.objectSize)
                        let fit = min((g.size.width - 72) / size.width, (g.size.height - 56) / size.height, 11)
                        let k = max(1, actualSize ? Self.pointsPerMM : fit)
                        ZStack {
                            card(size, k).position(x: g.size.width / 2, y: g.size.height / 2)
                            // Above the card and past its edges, for the handles of the text.
                            let isOn = model.canWrite && playback.time == nil && !magnify
                            TextCanvas(scale: k, isOn: isOn) { playback.finish(); magnify = false }.allowsHitTesting(isOn)
                        }
                    }
                    // It keeps its room while a design loads, so the card doesn't jump.
                    let hidden = model.phase.isBusy || model.job == nil
                    PlaybackBar(playback: playback, seconds: model.job?.seconds ?? 0, magnify: $magnify)
                        .padding(.horizontal, 12)
                        .opacity(hidden ? 0 : 1).disabled(hidden).accessibilityHidden(hidden)
                    // Room for two notes, so the first ones don't move the card.
                    foot.frame(minHeight: 62, alignment: .bottom).padding(12)
                }
            }
        }
        .clipped()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onChange(of: model.job.map(ObjectIdentifier.init), initial: true) { playback.load(model.job, model.metal) }
        .onChange(of: model.phase) { _, p in follow(p) }
        .onChange(of: magnify) { _, on in if !on { playback.magnify(nil) } }
    }

    private var empty: some View {
        VStack(spacing: 14) {
            Text("Drop a card design here").font(.system(size: 24, weight: .semibold))
            Text("Use an SVG for crisp art, or a photo.").font(.title3).foregroundStyle(.secondary)
            HStack(spacing: 10) {
                Button("Choose a file") { Files.open(into: model) }.buttonStyle(.borderedProminent)
                Button("Start with text") { model.addText() }
                Button("Save a blank template") { Files.saveTemplate() }
            }
            .controlSize(.large)
        }
    }

    private func card(_ size: CGSize, _ k: Double) -> some View {
        let w = size.width * k, h = size.height * k, r = Engine.corner(of: size) * k
        return ZStack(alignment: .topLeading) {
            Color(model.metal)
            if model.showsLiveText, !model.isTest, !model.phase.isBusy {
                // Text that is changing is drawn over the design without it.
                if let image = model.bare { Image(nsImage: image).resizable().interpolation(.high).frame(width: w, height: h) }
            } else if let image = model.job?.image {
                art(image, w, h)
            }
            if model.isTest, !model.phase.isBusy, model.job != nil { cells(k) }
            if showSpots, !model.showsLiveText, playback.time == nil, !model.isTest, !model.phase.isBusy, let job = model.job {
                ForEach(Array(job.spots.prefix(60).enumerated()), id: \.offset) { _, s in
                    let r = s.box.insetBy(dx: -1.2, dy: -1.2)
                    RoundedRectangle(cornerRadius: 3).strokeBorder(Color.yellow, lineWidth: 1.5)
                        .frame(width: r.width * k, height: r.height * k)
                        .offset(x: r.minX * k, y: r.minY * k)
                        .allowsHitTesting(false)
                }
            }
        }
        .frame(width: w, height: h, alignment: .topLeading)
        // Where the laser is.
        .overlay(alignment: .topLeading) {
            if let t = playback.time, let p = model.job?.laser(at: t) {
                Circle().fill(.white).frame(width: 7, height: 7)
                    .shadow(color: .engrave, radius: 5).shadow(color: .engrave, radius: 9)
                    .position(x: p.x * k, y: p.y * k)
                    .allowsHitTesting(false)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: r))
        // A black card would vanish into a dark window.
        .overlay { RoundedRectangle(cornerRadius: r).strokeBorder(Color.white.opacity(scheme == .dark ? 0.35 : 0)) }
        .shadow(color: .black.opacity(0.3), radius: 14, y: 9)
        .overlay { if case .tracing = model.phase { traceLine(r, k) } }
        .onContinuousHover { h in
            guard magnify, !model.phase.isBusy else { return }
            if case .active(let p) = h { playback.magnify(CGPoint(x: p.x / k, y: p.y / k)) } else { playback.magnify(nil) }
        }
        .overlay(alignment: .topLeading) {
            if magnify, !model.phase.isBusy, let p = playback.spot, let image = playback.lens {
                Magnifier(image: image).position(x: p.x * k, y: p.y * k)
            }
        }
        .overlay { if model.isPlanning, model.job == nil, model.openTexts.isEmpty { ProgressView().controlSize(.large).environment(\.colorScheme, .dark) } }
        .accessibilityElement(children: model.isTest ? .contain : .ignore)
        .accessibilityLabel("\(model.design?.name ?? "Test card") on a \(model.metal.rawValue) card")
    }

    /// Drawn where the red light goes.
    @ViewBuilder
    private func traceLine(_ r: Double, _ k: Double) -> some View {
        if model.around == .art, let shapes = model.job?.outline {
            TraceLine(shape: Path { p in
                for s in shapes { p.addLines(s.map { CGPoint(x: $0.x * k, y: $0.y * k) }); p.closeSubpath() }
            }, width: 2.5)
        } else {
            TraceLine(shape: RoundedRectangle(cornerRadius: r + 6)).padding(-6)
        }
    }

    /// The finished card, or the card as it is at the time shown.
    private func art(_ image: NSImage, _ w: Double, _ h: Double) -> some View {
        (playback.image.map { Image(decorative: $0, scale: 1) } ?? Image(nsImage: image))
            .resizable().interpolation(.high).frame(width: w, height: h)
    }

    /// Follow the real laser.
    private func follow(_ p: Phase) {
        if p.isBusy, playback.spot != nil { playback.magnify(nil) }
        if case .engraving(let done, let total) = p, let job = model.job {
            playback.pause()
            playback.show(min(done / max(total, 0.1), 0.999) * job.seconds)
        } else {
            // After a failure the picture stays until it is dismissed: it shows where the laser stopped.
            switch p {
            case .ready, .tracing, .done: playback.finish()
            default: break
            }
        }
    }

    private func cells(_ k: Double) -> some View {
        // Small squares get more room to click.
        let more = model.testsSilver ? 1.6 : 0.6
        return ForEach(model.testCells) { c in
            Button { model.cell = c.name } label: {
                RoundedRectangle(cornerRadius: 5)
                    .strokeBorder(model.testsSilver ? Color.black : Color.engrave, lineWidth: model.cell == c.name ? 3 : 0)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .frame(width: (c.box.width + 1.6) * k, height: (c.box.height + more) * k)
            .offset(x: (c.box.minX - 0.8) * k, y: (c.box.minY - more / 2) * k)
            .accessibilityLabel("Square \(c.name)")
            .accessibilityAddTraits(model.cell == c.name ? .isSelected : [])
        }
    }

    private var foot: some View {
        HStack(alignment: .bottom) {
            VStack(alignment: .leading, spacing: 4) {
                if model.problem == nil, !model.isTest, let job = model.job, !job.spots.isEmpty {
                    warning("Some lines or gaps are under 0.25 mm and may not engrave cleanly. Text needs to be 2 mm or taller.")
                    VStack(alignment: .leading, spacing: 8) {
                        Toggle("Show them on the card", isOn: $showSpots).toggleStyle(.checkbox)
                        if model.hasThinText {
                            Button("Thicken text") { model.thickenText() }.help("Makes the thin strokes of the text 0.25 mm wide.")
                        }
                    }
                    .padding(.leading, 22)
                }
                ForEach(notes, id: \.self) { warning($0) }
                if model.job?.isCropped == true {
                    Label("This file shows a card on a page. Only the card is used.", systemImage: "crop").fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(notes.isEmpty && model.job?.spots.isEmpty != false && model.job?.isCropped != true ? 0 : 10)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
            Spacer()
            VStack(alignment: .trailing, spacing: 8) {
                if !model.isTest {
                    Button { playback.finish(); magnify = false; model.addText() } label: { Label("Add text", systemImage: "textformat") }
                        .controlSize(.large).help("Type on the card. Or press T.")
                }
                if model.metal != .silver || !model.isTest { colors }
                Picker("Size", selection: $actualSize) {
                    Text("Fit").tag(false)
                    Text("Actual size").tag(true)
                }
                .pickerStyle(.segmented).labelsHidden().fixedSize()
            }
        }
        .opacity(model.phase.isBusy || model.choice == nil ? 0 : 1)
    }

    /// The color of the card in the picture, and nothing else, unless it is silver.
    private var colors: some View {
        HStack(spacing: 2) {
            // Silver changes the engraving too, so it is named and not only shown.
            if model.metal == .silver {
                Text("Silver, engraved dark").font(.callout.weight(.semibold)).padding(.trailing, 4)
            } else {
                Text("Preview on").font(.callout).foregroundStyle(.secondary).padding(.trailing, 4)
            }
            ForEach(model.isTest ? Metal.colored : Metal.allCases, id: \.self) { m in
                Button { model.setMetal(m) } label: {
                    Circle().fill(Color(m)).frame(width: 14, height: 14)
                        .overlay { Circle().strokeBorder(Color.white.opacity(0.4)) }
                        .padding(3)
                        .overlay { Circle().strokeBorder(model.metal == m ? Color.primary : .clear, lineWidth: 1.5) }
                        .padding(2)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(m == .silver || model.metal == .silver ? "\(m.name). Silver is engraved dark, with its own settings." : "\(m.name). Changes the picture only, not the engraving.")
                .accessibilityLabel("Preview on \(m.name.lowercased())")
                .accessibilityAddTraits(model.metal == m ? .isSelected : [])
            }
        }
        // The last ring ends where the size control below it ends.
        .padding(.trailing, -2)
    }

    private func warning(_ s: String) -> some View {
        Label(s, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor).fixedSize(horizontal: false, vertical: true)
    }

    private var notes: [String] {
        if model.isTest { return model.problem.map { [$0] } ?? [] }
        // An empty card says so only until something is typed.
        if let p = model.problem { return [p] + model.textNotes }
        guard let job = model.job else { return model.textNotes }
        var out = model.textNotes
        // Full-bleed art is a choice, so only a near miss is worth saying.
        if job.edge < 0 {
            out.append("Some art is past the card's round corners, where it won't be engraved.")
        } else if job.edge > 0, job.edge < 1.95 { out.append(String(format: "Art comes within %.1f mm of the edge. Leave 2 to 3 mm.", job.edge)) }
        if job.strength < 0.7 { out.append("At these settings the laser may hardly mark the card.") }
        if job.hasLinkedPicture { out.append("A picture in this SVG is linked, so it is missing here. Embed it and save again.") }
        // Within about a percent it is a card, such as one made for the old card size.
        if abs(job.fitted.width / job.fitted.height * job.size.height / job.size.width - 1) > 0.012 {
            out.append(String(format: "The design isn't card shaped. It is centered at %.1f x %.1f mm.", job.fitted.width, job.fitted.height))
        }
        return out
    }

    /// Screen points in a real millimeter, from the size the display reports.
    private static var pointsPerMM: Double {
        guard let s = NSApp.keyWindow?.screen ?? NSScreen.main,
              let id = s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID
        else { return 72 / 25.4 }
        let mm = CGDisplayScreenSize(id).width
        return mm > 0 ? s.frame.width / mm : 72 / 25.4
    }
}

struct TraceLine<S: Shape>: View {
    let shape: S
    var width = 4.0
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: still)) { t in
            let phase = still ? 0 : -t.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1) * 6 * width
            // Dark under light, so it shows on any background.
            ZStack {
                shape.stroke(Color(red: 0, green: 0.2, blue: 0.4), lineWidth: width)
                shape.stroke(Color.trace, style: StrokeStyle(lineWidth: width, dash: [4 * width, 2 * width], dashPhase: phase))
            }
        }
        .accessibilityHidden(true)
    }
}
