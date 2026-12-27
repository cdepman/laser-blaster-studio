import SwiftUI

/// The right side: only what changes the engraving. How the preview looks is set by the preview.
struct Choices: View {
    @EnvironmentObject private var model: Model
    /// Which settings are open on a card that has both kinds of art.
    @State private var open = Finish.solid

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if model.isTest { testCard }
                if let d = model.design {
                    object(d)
                    if d.isCasing {
                        if let l = d.casing?.layout { CasingChoices(layout: l).id(d.id) }
                    } else {
                        if let t = model.text {
                            TextPanel(text: t).id(t.id)
                            Divider()
                        }
                        artwork(d)
                        Divider()
                        if d.metal == .silver { silver.id(d.id) } else { laser(d).id(d.id) }
                    }
                }
            }
            .padding(18)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .disabled(model.phase.isBusy)
        .opacity(model.phase.isBusy ? 0.5 : 1)
    }

    private func heading(_ s: String) -> some View { Text(s).font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader) }

    /// What the design goes on.
    private func object(_ d: Design) -> some View {
        Picker("Engrave on", selection: Binding { d.isCasing } set: { model.setCasing($0) }) {
            Text("Card").tag(false)
            Text(".50 BMG casing").tag(true)
        }
        .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())
        .disabled(Model.isBlank(d.file))
        .help(Model.isBlank(d.file) ? "Text cards can't go on a casing." : "Each design remembers how it was on both.")
    }

    /// How the design is read: what gets marked.
    private func artwork(_ d: Design) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            heading("Artwork")
            VStack(alignment: .leading, spacing: 6) {
                if d.metal == .silver {
                    Text("On silver, the dark parts are engraved.").fixedSize(horizontal: false, vertical: true)
                } else {
                    Text("Engrave the")
                    Picker("Engrave the", selection: Binding { d.invert } set: { v in model.edit { $0.invert = v } }) {
                        Text("White parts").tag(false)
                        Text("Black parts").tag(true)
                    }
                    .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())
                }
            }
            HStack {
                Text("Draw as")
                Spacer()
                Picker("Draw as", selection: Binding { d.style } set: { v in model.edit { $0.style = v } }) {
                    Text("Automatic").tag(Style.automatic)
                    Divider()
                    Text("Shapes only").tag(Style.shapes)
                    Text("Dots only").tag(Style.dots)
                }
                .labelsHidden().fixedSize()
            }
            .help("Automatic fills shapes, draws flat greys as fine lines, and turns photos and fades into dots.")
        }
    }

    /// Everything the laser is told, for each kind of art on this card. With both kinds, one is open at a time.
    private func laser(_ d: Design) -> some View {
        let all = model.finishes(of: d), shown = all.contains(open) ? open : all.first ?? .solid
        return VStack(alignment: .leading, spacing: 14) {
            heading("Laser settings")
            ForEach(all, id: \.self) { f in
                if all.count > 1 {
                    if f != all.first { Divider() }
                    Button { open = f } label: { header(f, of: d, isOpen: f == shown) }
                        .buttonStyle(.plain)
                        // A number that needs fixing must stay in sight.
                        .disabled(!model.unfinished.isEmpty)
                        .accessibilityValue(f == shown ? "Open" : "Closed")
                }
                if f == shown { settings(f, of: d, isAlone: all.count == 1).id(f) }
            }
        }
    }

    /// One set of settings, for every silver card.
    private var silver: some View {
        let r = model.silver ?? .silver, most = Pulse.all.first { $0.ns == r.ns }?.maxKHz ?? 1000
        return VStack(alignment: .leading, spacing: 14) {
            heading("Laser settings for silver")
            Text(model.silver == nil ? "Engrave the silver test card and pick a square. Then you can change these." : "Used for all your silver cards.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            Button("Open the silver test card") { model.openSilverTest() }.disabled(!model.unfinished.isEmpty)
            Group {
                Knob(name: "Power", unit: "%", value: r.power, range: 1...100, typed: 1...100, step: 1) { v in model.setSilver { $0.power = v } }
                Knob(name: "Speed", unit: "mm/s", value: r.speed, range: 200...4000, typed: 10...8000, step: 50) { v in model.setSilver { $0.speed = v } }
                NumberField(name: "Line spacing", unit: "mm", value: (r.pitch * 10000).rounded() / 10000, typed: 0.0024...0.1) { v in model.setSilver { $0.pitch = v } }
                    .help("The laser can only place lines in steps of 0.0024 mm, so this is rounded to the nearest one.")
                HStack {
                    Text("Pulse")
                    Spacer()
                    Picker("Pulse", selection: Binding { r.ns } set: { ns in
                        model.setSilver { $0.ns = ns; $0.khz = min($0.khz, Pulse.all.first { $0.ns == ns }?.maxKHz ?? $0.khz) }
                    }) {
                        ForEach(Pulse.all) { Text("\($0.ns) ns").tag($0.ns) }
                    }
                    .labelsHidden().fixedSize()
                }
                NumberField(name: "Frequency", unit: "kHz", value: r.khz, typed: 1...most) { v in model.setSilver { $0.khz = v } }
            }
            .disabled(model.silver == nil)
        }
    }

    private func header(_ f: Finish, of d: Design, isOpen: Bool) -> some View {
        let r = model.recipe(f, of: d)
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "chevron.right").font(.callout.weight(.semibold)).rotationEffect(.degrees(isOpen ? 90 : 0)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(f.name).fontWeight(.semibold)
                if !isOpen {
                    Text(String(format: "%g%%, %g mm/s, %d %@", r.power, r.speed, r.passes, r.passes == 1 ? "pass" : "passes"))
                        .font(.callout).foregroundStyle(.secondary).monospacedDigit()
                }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }

    /// First how strong the mark is, then how it is drawn.
    private func settings(_ f: Finish, of d: Design, isAlone: Bool) -> some View {
        let r = model.recipe(f, of: d), pulse = Pulse.all.first { $0.ns == r.ns }, kind = f.name.lowercased()
        func set(_ change: @escaping (inout Recipe) -> Void) { model.edit(d.id) { d in var r = model.recipe(f, of: d); change(&r); d[f] = r } }
        return VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(d[f] != nil ? "Changed for this design only" : isAlone ? "Your settings for \(kind)" : "Your saved settings")
                    .font(.callout).foregroundStyle(.secondary)
                // Always here, so nothing moves under the pointer when a setting first changes.
                HStack {
                    Button("Reset") { model.resetCustom(f) }
                    Button("Use for all designs") { model.keepCustom(f) }.disabled(!model.unfinished.isEmpty)
                        .help("Makes these your settings for \(kind).")
                }
                .disabled(d[f] == nil)
                .padding(.top, 6)
            }
            Knob(name: "Power", unit: "%", value: r.power, range: 1...100, typed: 1...100, step: 1) { v in set { $0.power = v } }
            Knob(name: "Speed", unit: "mm/s", value: r.speed, range: 200...4000, typed: 10...8000, step: 50) { v in set { $0.speed = v } }
            HStack {
                NumberField(name: "Passes", unit: "", value: Double(r.passes), typed: 1...50, whole: true) { v in set { $0.passes = Int(v) } }
                Stepper("Passes", value: Binding { r.passes } set: { v in set { $0.passes = v } }, in: 1...50).labelsHidden()
            }
            Knob(name: "Line spacing", unit: "mm", value: r.pitch, range: 0.02...0.1, typed: 0.005...1, step: 0.005) { v in set { $0.pitch = v } }
                .padding(.top, 12)
            HStack {
                Text("Pulse")
                Spacer()
                Picker("Pulse", selection: Binding { r.ns } set: { ns in
                    // Each pulse length has its own highest rate.
                    set { $0.ns = ns; $0.khz = min($0.khz, Pulse.all.first { $0.ns == ns }?.maxKHz ?? $0.khz) }
                }) {
                    ForEach(Pulse.all) { Text("\($0.ns) ns").tag($0.ns) }
                }
                .labelsHidden().fixedSize()
            }
            VStack(alignment: .leading, spacing: 4) {
                Knob(name: "Frequency", unit: "kHz", value: r.khz, range: 20...(pulse?.maxKHz ?? 1000), typed: 1...(pulse?.maxKHz ?? 1000), step: 5) { v in set { $0.khz = v } }
                if d[f] != nil, let pulse, r.khz < pulse.fullKHz {
                    Text("Under \(Int(pulse.fullKHz)) kHz, a \(pulse.ns) ns pulse can't reach full power.").font(.callout).foregroundStyle(.secondary)
                }
            }
        }
    }

    private var testCard: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Test card for")
                Picker("Test card for", selection: Binding { model.testsSilver } set: { model.testSilver($0) }) {
                    Text("Colored cards").tag(false)
                    Text("Silver cards").tag(true)
                }
                .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())
            }
            Text(model.cell.map { "Square \($0)" } ?? (model.testsSilver ? "Which square is darkest?" : "Which square looks best?")).font(.system(size: 20, weight: .semibold))
            Text(model.testsSilver ? "Engrave this on a silver card, let it cool and wipe it clean. Then click the darkest square here that still has clean edges. Rows 1 to 5 are different kinds of pulse, with more power from A to E. Row 6 looks for greys. The picture can't show how dark each square will be." : "Engrave this on a spare card and brush it clean. Then click the best square here. The top of each square shows shapes and the fade below it shows photos, so you can pick a different one for each.")
                .font(.system(size: 15)).fixedSize(horizontal: false, vertical: true)
            if let c = model.testCells.first(where: { $0.name == model.cell }) {
                Divider()
                Grid(alignment: .leading, verticalSpacing: 7) {
                    fact("Speed", String(format: "%g mm/s", c.recipe.speed))
                    fact("Power", "\(Int(c.recipe.power))%")
                    fact("Frequency", "\(Int(c.recipe.khz)) kHz")
                    fact("Pulse", "\(c.recipe.ns) ns")
                    fact("Line spacing", String(format: model.testsSilver ? "%.4f mm" : "%.2f mm", c.recipe.pitch))
                    fact("Passes", model.testsSilver ? "1" : "2 for shapes, 1 for photos")
                }
                Divider()
                if model.testsSilver {
                    Button { model.keepSilverCell() } label: { Text("Use for silver cards").frame(maxWidth: .infinity) }.buttonStyle(.borderedProminent)
                } else {
                    Button { model.keepCell(for: .solid) } label: { Text("Use for shapes and text").frame(maxWidth: .infinity) }.buttonStyle(.borderedProminent)
                    Button { model.keepCell(for: .photo) } label: { Text("Use for photos and fades").frame(maxWidth: .infinity) }
                }
            }
            if !model.savedNote.isEmpty { Label(model.savedNote, systemImage: "checkmark").fontWeight(.medium) }
        }
        .controlSize(.large)
    }

    private func fact(_ k: String, _ v: String) -> some View {
        GridRow {
            Text(k).foregroundStyle(.secondary)
            Text(v).monospacedDigit().frame(maxWidth: .infinity, alignment: .trailing)
        }
    }
}

/// Segments share the full width of the panel. Before macOS 26 they keep their own size.
struct FillsWidth: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26, *) { content.buttonSizing(.flexible) } else { content }
    }
}

/// A setting with a slider for its usual range, and a field that takes any value the laser does.
struct Knob: View {
    let name: String, unit: String
    let value: Double
    let range: ClosedRange<Double>
    let typed: ClosedRange<Double>
    let step: Double
    let set: (Double) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            NumberField(name: name, unit: unit, value: value, typed: typed, set: set)
            // Snap here: a stepped slider on macOS draws a tick for every step.
            Slider(value: Binding { min(max(value, range.lowerBound), range.upperBound) } set: { v in
                let snapped = (v / step).rounded() * step
                set((snapped * 1000).rounded() / 1000)
            }, in: range) { Text(name) }
            .labelsHidden()
        }
    }
}

/// A name with a number to type. A usable number counts at once, so what the field shows is what
/// will be engraved. While it shows anything else, the laser can't be started.
struct NumberField: View {
    @EnvironmentObject private var model: Model
    let name: String, unit: String
    let value: Double
    let typed: ClosedRange<Double>
    var whole = false
    /// Tells it apart from another field with the same name.
    var key: String?
    let set: (Double) -> Void
    @State private var text = ""
    @State private var before = 0.0
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .trailing, spacing: 3) {
            HStack(spacing: 6) {
                Text(name)
                Spacer()
                TextField(name, text: $text)
                    .labelsHidden().textFieldStyle(.roundedBorder).multilineTextAlignment(.trailing).monospacedDigit()
                    .frame(width: 74)
                    .focused($focused)
                    .onSubmit(settle)
                if !unit.isEmpty { Text(unit).foregroundStyle(.secondary).frame(width: 38, alignment: .leading) }
            }
            if model.unfinished.contains(id) {
                Label("\(whole ? "A whole number from" : "From") \(Self.shown(typed.lowerBound)) to \(Self.shown(typed.upperBound))", systemImage: "exclamationmark.triangle.fill").font(.callout.weight(.semibold))
            }
        }
        .onAppear { before = value; text = Self.shown(value) }
        .onDisappear {
            // Closed halfway through a number: 1 and 10 counted on the way to 101.
            // Look at this field's own text: the next design's field may have cleared the warning already.
            model.unfinished.remove(id)
            if !usable, value != before { set(before) }
            model.typing[id] = nil
        }
        .onChange(of: text) { _, _ in read() }
        .onChange(of: typed) { _, _ in read() }
        .onChange(of: value) { _, v in if number != v { before = v; text = Self.shown(v) } }
        .onChange(of: model.rewrites) { _, _ in
            before = value
            text = Self.shown(value)
            model.typing[id] = nil
        }
        .onChange(of: focused) { _, on in if on { before = value } else { settle() } }
    }

    private var id: String { key ?? name }

    private static func shown(_ v: Double) -> String { String(format: "%g", v) }

    private var number: Double? {
        let s = text.trimmingCharacters(in: .whitespaces)
        // A comma is a thousands mark in "2,000" and a decimal point in "0,03".
        let big = s.range(of: #"^[1-9]\d{0,2}(,\d{3})+$"#, options: .regularExpression) != nil
        let n = Double(s.replacingOccurrences(of: ",", with: big ? "" : "."))
        return whole && n != n?.rounded() ? nil : n
    }

    private var usable: Bool { number.map(typed.contains) ?? false }

    private func read() {
        if focused, number != value, model.typing[id] == nil { model.typing[id] = { [set, before] in set(before) } }
        guard let n = number, typed.contains(n) else { model.unfinished.insert(id); return }
        model.unfinished.remove(id)
        if n != value { set(n) }
    }

    /// Done typing: tidy the number, or go back to the one from before typing began. Never to the
    /// nearest limit: 101 must not turn into full power.
    private func settle() {
        if let n = number, usable { before = n }
        if value != before { set(before) }
        text = Self.shown(before)
        model.typing[id] = nil
    }
}
