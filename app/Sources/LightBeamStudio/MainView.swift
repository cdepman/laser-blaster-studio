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
        .navigationTitle(model.isTest ? "Test card" : model.design?.name ?? "LightBeam Studio")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Label(model.connected ? "Laser connected" : "Laser not found", systemImage: model.connected ? "checkmark" : "exclamationmark.triangle")
                    .labelStyle(.titleAndIcon)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 8)
                    .help(model.connected ? "The laser is plugged in." : "Check that the laser is on, its USB cable is in, and LightBurn is closed.")
            }
        }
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
                            Thumbnail(image: model.thumbnails[d.id], metal: d.metal)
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
            Divider()
            Button { Files.open(into: model) } label: {
                Label("Add a design", systemImage: "plus").frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 16).frame(height: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .fontWeight(.medium)
        }
        .disabled(model.phase.isBusy)
        .opacity(model.phase.isBusy ? 0.5 : 1)
    }
}

struct Thumbnail: View {
    let image: NSImage?
    let metal: Metal

    var body: some View {
        let wide = (image?.size.width ?? 0) > (image?.size.height ?? 1)
        ZStack {
            RoundedRectangle(cornerRadius: 2).fill(Color(metal))
            if let image { Image(nsImage: image).resizable().interpolation(.high) }
        }
        .frame(width: wide ? 44 : 28, height: wide ? 28 : 44)
        .clipShape(RoundedRectangle(cornerRadius: 2))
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
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            (scheme == .dark ? Color(white: 0.17) : Color(red: 0.81, green: 0.823, blue: 0.815))
            if model.choice == nil {
                empty
            } else {
                // The card gets the room the notes leave, so they never cover it.
                VStack(spacing: 0) {
                    GeometryReader { g in
                        let size = model.job?.size ?? CGSize(width: 53.34, height: 83.82)
                        let fit = min((g.size.width - 72) / size.width, (g.size.height - 56) / size.height, 11)
                        let k = max(1, actualSize ? Self.pointsPerMM : fit)
                        card(size, k).position(x: g.size.width / 2, y: g.size.height / 2)
                    }
                    foot.padding(12)
                }
            }
        }
        .clipped()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var empty: some View {
        VStack(spacing: 14) {
            Text("Drop a card design here").font(.system(size: 24, weight: .semibold))
            Text("Use an SVG for crisp art, or a photo.").font(.title3).foregroundStyle(.secondary)
            HStack(spacing: 10) {
                Button("Choose a file") { Files.open(into: model) }.buttonStyle(.borderedProminent)
                Button("Save a blank template") { Files.saveTemplate() }
            }
            .controlSize(.large)
        }
    }

    private func card(_ size: CGSize, _ k: Double) -> some View {
        let w = size.width * k, h = size.height * k
        return ZStack(alignment: .topLeading) {
            Color(model.metal)
            if let image = model.job?.image { art(image, w, h) }
            if model.isTest, !model.phase.isBusy, model.job != nil { cells(k) }
            if showSpots, !model.isTest, !model.phase.isBusy, let job = model.job {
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
        .clipShape(RoundedRectangle(cornerRadius: 3))
        // A black card would vanish into a dark window.
        .overlay { RoundedRectangle(cornerRadius: 3).strokeBorder(Color.white.opacity(scheme == .dark ? 0.35 : 0)) }
        .shadow(color: .black.opacity(0.3), radius: 14, y: 9)
        .overlay { if case .tracing = model.phase { TraceLine().padding(-6) } }
        .overlay { if model.isPlanning, model.job == nil { ProgressView().controlSize(.large).environment(\.colorScheme, .dark) } }
        .accessibilityElement(children: model.isTest ? .contain : .ignore)
        .accessibilityLabel("\(model.design?.name ?? "Test card") on a \(model.metal.rawValue) card")
    }

    /// While engraving, the first pass fills in from the top and a second one from the left, as
    /// the laser draws them.
    @ViewBuilder
    private func art(_ image: NSImage, _ w: Double, _ h: Double) -> some View {
        let picture = Image(nsImage: image).resizable().interpolation(.high).frame(width: w, height: h)
        if case .engraving(let done, let total) = model.phase {
            let f = min(1, done / max(total, 0.1)), crossed = !model.isTest && model.recipe.passes == 2 && model.recipe.turn == 90
            let first = crossed ? min(1, f * 2) : f, second = crossed ? max(0, f * 2 - 1) : 0
            picture.opacity(0.2)
            picture.opacity(crossed ? 0.65 : 1).mask(alignment: .top) { Rectangle().frame(height: h * first) }
            if second > 0 { picture.mask(alignment: .leading) { Rectangle().frame(width: w * second) } }
        } else {
            picture
        }
    }

    private func cells(_ k: Double) -> some View {
        ForEach(Engine.testCells) { c in
            Button { model.cell = c.name } label: {
                RoundedRectangle(cornerRadius: 5)
                    .strokeBorder(Color.orange, lineWidth: model.cell == c.name ? 3 : 0)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .frame(width: (c.box.width + 1.6) * k, height: (c.box.height + 0.6) * k)
            .offset(x: (c.box.minX - 0.8) * k, y: (c.box.minY - 0.3) * k)
            .accessibilityLabel("Square \(c.name)")
            .accessibilityAddTraits(model.cell == c.name ? .isSelected : [])
        }
    }

    private var foot: some View {
        HStack(alignment: .bottom) {
            VStack(alignment: .leading, spacing: 4) {
                if model.problem == nil, !model.isTest, let job = model.job, !job.spots.isEmpty {
                    warning("Some lines or gaps are under 0.25 mm and may not engrave cleanly. Text needs to be 2 mm or taller.")
                    Toggle("Show them on the card", isOn: $showSpots).toggleStyle(.checkbox).padding(.leading, 22)
                }
                ForEach(notes, id: \.self) { warning($0) }
            }
            .padding(notes.isEmpty && model.job?.spots.isEmpty != false ? 0 : 10)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
            Spacer()
            Picker("Size", selection: $actualSize) {
                Text("Fit").tag(false)
                Text("Actual size").tag(true)
            }
            .pickerStyle(.segmented).labelsHidden().fixedSize()
        }
        .opacity(model.phase.isBusy || model.choice == nil ? 0 : 1)
    }

    private func warning(_ s: String) -> some View {
        Label(s, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor).fixedSize(horizontal: false, vertical: true)
    }

    private var notes: [String] {
        if let p = model.problem { return [p] }
        guard !model.isTest, let job = model.job else { return [] }
        var out: [String] = []
        // Full-bleed art is a choice, so only a near miss is worth saying.
        if job.edge > 0.05, job.edge < 1.95 { out.append(String(format: "Art comes within %.1f mm of the edge. Leave 2 to 3 mm.", job.edge)) }
        if job.hasLinkedPicture { out.append("A picture in this SVG is linked, so it is missing here. Embed it and save again.") }
        if job.size.width - job.fitted.width > 0.4 || job.size.height - job.fitted.height > 0.4 {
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

struct TraceLine: View {
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: still)) { t in
            let phase = still ? 0 : -t.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1) * 24
            Rectangle().stroke(Color(red: 0.87, green: 0.1, blue: 0.16), style: StrokeStyle(lineWidth: 4, dash: [16, 8], dashPhase: phase))
        }
        .accessibilityHidden(true)
    }
}
