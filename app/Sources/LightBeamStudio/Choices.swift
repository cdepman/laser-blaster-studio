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
        DisclosureGroup(isExpanded: $fineTune) { knobs(d).padding(.top, 12) } label: {
            HStack {
                heading("Fine tune")
                Spacer()
                Text(d.custom == nil ? "\(Int(model.recipe.speed)) mm/s, \(Int(model.recipe.power))%" : "Changed").foregroundStyle(.secondary).monospacedDigit()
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
        func set(_ change: @escaping (inout Recipe) -> Void) { model.edit { d in var r = model.recipe(of: d); change(&r); d.custom = r } }
        return VStack(alignment: .leading, spacing: 14) {
            Knob(name: "Speed", unit: "mm/s", value: r.speed, range: 200...4000, step: 50) { v in set { $0.speed = v } }
            Knob(name: "Power", unit: "%", value: r.power, range: 1...100, step: 1) { v in set { $0.power = v } }
            Knob(name: "Line spacing", unit: "mm", value: r.pitch, range: 0.02...0.1, step: 0.005, digits: 3) { v in set { $0.pitch = v } }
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
            Knob(name: "Frequency", unit: "kHz", value: r.khz, range: 20...max(25, min(1000, pulse?.maxKHz ?? 1000)), step: 5) { v in set { $0.khz = v } }
            Stepper(value: Binding { r.passes } set: { v in set { $0.passes = v } }, in: 1...20) {
                HStack { Text("Passes"); Spacer(); Text("\(r.passes)").monospacedDigit() }
            }
            if let pulse, r.khz < pulse.fullKHz {
                Text("Under \(Int(pulse.fullKHz)) kHz, a \(pulse.ns) ns pulse gives less than the power shown.").font(.callout).foregroundStyle(.secondary)
            }
            if d.custom != nil {
                HStack {
                    Button("Reset") { model.edit { $0.custom = nil } }
                    Button("Save for all \(d.finish == .solid ? "solid art" : "photos")") { model.keepCustom() }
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
                    fact("Speed", "\(Int(c.recipe.speed)) mm/s")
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

struct Knob: View {
    let name: String, unit: String
    let value: Double
    let range: ClosedRange<Double>
    let step: Double
    var digits = 0
    let set: (Double) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(name)
                Spacer()
                Text(String(format: "%.\(digits)f ", value) + unit).monospacedDigit()
            }
            // Snap here: a stepped slider on macOS draws a tick for every step.
            Slider(value: Binding { min(max(value, range.lowerBound), range.upperBound) } set: { v in
                let snapped = (v / step).rounded() * step
                set((snapped * 1000).rounded() / 1000)
            }, in: range) { Text(name) }
            .labelsHidden()
        }
    }
}
