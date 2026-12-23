import SwiftUI

/// The right side: the few choices that change how the card comes out.
struct Choices: View {
    @EnvironmentObject private var model: Model
    @AppStorage("fineTune") private var fineTune = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                if model.isTest { testCard }
                if model.choice != nil { metals }
                if let d = model.design { choices(d) }
            }
            .padding(18)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .disabled(model.phase.isBusy)
        .opacity(model.phase.isBusy ? 0.5 : 1)
    }

    private func heading(_ s: String) -> some View { Text(s).font(.headline).accessibilityAddTraits(.isHeader) }

    private var metals: some View {
        VStack(alignment: .leading, spacing: 10) {
            heading("Card")
            HStack(spacing: 8) {
                ForEach(Metal.allCases, id: \.self) { m in
                    let on = model.metal == m
                    Button { model.setMetal(m) } label: {
                        VStack(spacing: 6) {
                            RoundedRectangle(cornerRadius: 5).fill(Color(m)).frame(height: 34)
                                .overlay { RoundedRectangle(cornerRadius: 5).strokeBorder(Color.white.opacity(0.3)) }
                            Text(m.name).fontWeight(on ? .semibold : .regular)
                        }
                        .padding(5)
                        .overlay { RoundedRectangle(cornerRadius: 9).strokeBorder(on ? Color.primary : .clear, lineWidth: 2) }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
    }

    @ViewBuilder
    private func choices(_ d: Design) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            heading("Finish").padding(.bottom, 2)
            finish(.solid, "Solid", "Crisp shapes and text, full white", d)
            finish(.photo, "Photo", "Greys become fine dots", d)
        }
        VStack(alignment: .leading, spacing: 10) {
            heading("Engrave the")
            Picker("Engrave the", selection: Binding { d.invert } set: { v in model.edit { $0.invert = v } }) {
                Text("White parts").tag(false)
                Text("Black parts").tag(true)
            }
            .pickerStyle(.segmented).labelsHidden().controlSize(.large)
        }
        DisclosureGroup(isExpanded: $fineTune) { knobs(d).id(d.id).padding(.top, 12) } label: {
            HStack {
                heading("Fine tune")
                Spacer()
                Text(d.custom == nil ? String(format: "%g mm/s, %g%%", model.recipe.speed, model.recipe.power) : "Changed").foregroundStyle(.secondary).monospacedDigit()
            }
            .contentShape(Rectangle())
            .onTapGesture { fineTune.toggle() }
        }
    }

    private func finish(_ f: Finish, _ name: String, _ note: String, _ d: Design) -> some View {
        let on = d.finish == f
        return Button { model.edit { if $0.finish != f { $0.finish = f; $0.custom = nil } } } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).fontWeight(.semibold)
                Text(note).font(.callout).opacity(0.85)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12).padding(.vertical, 10)
            .foregroundStyle(on ? Color(nsColor: .windowBackgroundColor) : .primary)
            .background { RoundedRectangle(cornerRadius: 10).fill(on ? Color.primary : .clear) }
            .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(Color.secondary.opacity(on ? 0 : 0.6)) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func knobs(_ d: Design) -> some View {
        let r = model.recipe, pulse = Pulse.all.first { $0.ns == r.ns }
        func set(_ change: @escaping (inout Recipe) -> Void) { model.edit(d.id) { d in var r = model.recipe(of: d); change(&r); d.custom = r } }
        return VStack(alignment: .leading, spacing: 14) {
            Knob(name: "Speed", unit: "mm/s", value: r.speed, range: 200...4000, typed: 10...8000, step: 50) { v in set { $0.speed = v } }
            Knob(name: "Power", unit: "%", value: r.power, range: 1...100, typed: 1...100, step: 1) { v in set { $0.power = v } }
            Knob(name: "Line spacing", unit: "mm", value: r.pitch, range: 0.02...0.1, typed: 0.005...1, step: 0.005) { v in set { $0.pitch = v } }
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
            Knob(name: "Frequency", unit: "kHz", value: r.khz, range: 20...(pulse?.maxKHz ?? 1000), typed: 1...(pulse?.maxKHz ?? 1000), step: 5) { v in set { $0.khz = v } }
            HStack {
                NumberField(name: "Passes", unit: "", value: Double(r.passes), typed: 1...50, whole: true) { v in set { $0.passes = Int(v) } }
                Stepper("Passes", value: Binding { r.passes } set: { v in set { $0.passes = v } }, in: 1...50).labelsHidden()
            }
            if let pulse, r.khz < pulse.fullKHz {
                Text("Under \(Int(pulse.fullKHz)) kHz, a \(pulse.ns) ns pulse gives less than the power shown.").font(.callout).foregroundStyle(.secondary)
            }
            if d.custom != nil {
                HStack {
                    Button("Reset") { model.edit { $0.custom = nil } }
                    Button("Save for all \(d.finish == .solid ? "solid art" : "photos")") { model.keepCustom() }.disabled(!model.unfinished.isEmpty)
                }
            }
        }
    }

    private var testCard: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(model.cell.map { "Square \($0)" } ?? "Which square looks best?").font(.system(size: 20, weight: .semibold))
            Text("Engrave this on a spare card and brush it clean. Then click the square that looks best on the real card.")
                .font(.system(size: 15)).fixedSize(horizontal: false, vertical: true)
            if let c = Engine.testCells.first(where: { $0.name == model.cell }) {
                Divider()
                Grid(alignment: .leading, verticalSpacing: 7) {
                    fact("Speed", String(format: "%g mm/s", c.recipe.speed))
                    fact("Power", "\(Int(c.recipe.power))%")
                    fact("Frequency", "\(Int(c.recipe.khz)) kHz")
                    fact("Pulse", "\(c.recipe.ns) ns")
                    fact("Line spacing", String(format: "%.2f mm", c.recipe.pitch))
                }
                Divider()
                Button { model.keepCell(for: .solid) } label: { Text("Use for solid art").frame(maxWidth: .infinity) }.buttonStyle(.borderedProminent)
                Button { model.keepCell(for: .photo) } label: { Text("Use for photos").frame(maxWidth: .infinity) }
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
            if model.unfinished.contains(name) {
                Text("From \(Self.shown(typed.lowerBound)) to \(Self.shown(typed.upperBound))").font(.callout).foregroundStyle(.red)
            }
        }
        .onAppear { before = value; text = Self.shown(value) }
        .onDisappear {
            // Closed halfway through a number: 1 and 10 counted on the way to 101.
            // Look at this field's own text: the next design's field may have cleared the red mark already.
            model.unfinished.remove(name)
            if !(number.map(typed.contains) ?? false), value != before { set(before) }
        }
        .onChange(of: text) { _, _ in read() }
        .onChange(of: typed) { _, _ in read() }
        .onChange(of: value) { _, v in if number != v { before = v; text = Self.shown(v) } }
        .onChange(of: focused) { _, on in if on { before = value } else { settle() } }
    }

    private static func shown(_ v: Double) -> String { String(format: "%g", v) }

    private var number: Double? {
        let s = text.trimmingCharacters(in: .whitespaces)
        // A comma is a thousands mark in "2,000" and a decimal point in "0,03".
        let big = s.range(of: #"^[1-9]\d{0,2}(,\d{3})+$"#, options: .regularExpression) != nil
        return Double(s.replacingOccurrences(of: ",", with: big ? "" : ".")).map { whole ? $0.rounded() : $0 }
    }

    private func read() {
        guard let n = number, typed.contains(n) else { model.unfinished.insert(name); return }
        model.unfinished.remove(name)
        if n != value { set(n) }
    }

    /// Done typing: tidy the number, or go back to the one from before typing began. Never to the
    /// nearest limit: 101 must not turn into full power.
    private func settle() {
        if let n = number, typed.contains(n) { before = n }
        text = Self.shown(before)
    }
}
