import SwiftUI

/// The selected text, at the top of the right side.
struct TextPanel: View {
    @EnvironmentObject private var model: Model
    let text: TextBox
    @State private var picking = false

    var body: some View {
        let t = text, l = Lettering.of(t), family = FontBook.family(of: t.font)
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Text").font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { model.duplicateText() } label: { Image(systemName: "plus.square.on.square") }
                    .help("Duplicate").accessibilityLabel("Duplicate this text")
                Button { model.removeText() } label: { Image(systemName: "trash") }
                    .help("Delete").accessibilityLabel("Delete this text")
            }
            .buttonStyle(.borderless)

            VStack(alignment: .leading, spacing: 8) {
                Button { picking = true } label: {
                    HStack {
                        Text(family ?? "Font not installed").font(family == nil ? .body : .custom(t.font, size: 15)).lineLimit(1)
                        Spacer(minLength: 4)
                        Image(systemName: "chevron.up.chevron.down").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    }
                    .frame(height: 22).contentShape(Rectangle())
                }
                .accessibilityLabel("Font: \(family ?? "not installed")")
                .popover(isPresented: $picking, arrowEdge: .leading) {
                    FontPicker(chosen: family) { f in
                        guard let font = FontBook.match(t.font, in: f) else { return }
                        use(font)
                    }
                }
                let styles = family.map(FontBook.styles) ?? []
                if styles.count > 1 {
                    HStack {
                        Text("Style")
                        Spacer()
                        Picker("Style", selection: Binding { t.font } set: { use($0) }) {
                            ForEach(styles) { Text($0.name).tag($0.id) }
                        }
                        .labelsHidden().fixedSize()
                    }
                }
            }
            if let stand = l.stand { note("This font isn't installed, so \(stand) is used instead.") }
            if !l.missing.isEmpty {
                note("These have no outlines and can't be engraved: \(l.missing.prefix(8).joined(separator: " "))")
            }

            Picker("Alignment", selection: Binding { t.align } set: { v in model.reshapeText(t.id) { $0.align = v } }) {
                Image(systemName: "text.alignleft").accessibilityLabel("Left").tag(TextBox.Align.left)
                Image(systemName: "text.aligncenter").accessibilityLabel("Center").tag(TextBox.Align.center)
                Image(systemName: "text.alignright").accessibilityLabel("Right").tag(TextBox.Align.right)
            }
            .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())

            // Whole letters grow from the middle; the rest grows as text does.
            VStack(alignment: .leading, spacing: 4) {
                number("Letter height", "mm", t.size, TextBox.sizes) { $0.size = $1 }
                Slider(value: Binding { min(max(t.size, 1), 30) } set: { v in
                    model.editText(t.id, burst: "size") { $0.size = (v * 10).rounded() / 10 }
                }, in: 1...30) { Text("Letter height") }.labelsHidden()
            }
            VStack(spacing: 8) {
                number("Letter spacing", "mm", t.tracking, TextBox.trackings, shape: true) { $0.tracking = $1 }
                number("Line spacing", "×", t.leading, TextBox.leadings, shape: true) { $0.leading = $1 }
                if let w = t.width {
                    number("Wrap at", "mm", w, TextBox.widths, shape: true) { $0.width = $1 }
                    Button("Don't wrap") { model.reshapeText(t.id) { $0.width = nil } }.frame(maxWidth: .infinity, alignment: .trailing)
                }
            }

            Divider()
            VStack(spacing: 8) {
                number("Right of center", "mm", t.x, TextBox.places) { $0.x = $1 }
                number("Below center", "mm", t.y, TextBox.places) { $0.y = $1 }
                number("Rotation", "°", t.angle, -360...360) { $0.angle = $1 }
            }

            Divider()
            VStack(alignment: .leading, spacing: 8) {
                Text("Clear space behind")
                let now = t.space(overPhoto: model.facts[t.id]?.overPhoto ?? false)
                Picker("Clear space behind", selection: Binding { now } set: { v in model.editText(t.id) { $0.clear = v } }) {
                    Text("Off").tag(TextBox.Clear.off)
                    Text("Outline").tag(TextBox.Clear.outline)
                    Text("Box").tag(TextBox.Clear.box)
                }
                .pickerStyle(.segmented).labelsHidden().controlSize(.large).modifier(FillsWidth())
                .help("Leaves the card bare around the letters, so they can be read over a photo.")
                if now != .off {
                    // A size that is chosen also settles the kind, which the art may have picked until now.
                    number("Clear by", "mm", t.clearMM, TextBox.clears) { ($0.clearMM, $0.clear) = ($1, now) }
                }
                if t.thicker > 0 { number("Thicker by", "mm", t.thicker, TextBox.extras) { $0.thicker = $1 } }
            }
        }
    }

    private func use(_ font: String) {
        model.editText(text.id) { $0.font = font }
        FontBook.used(font)
    }

    private func number(_ name: String, _ unit: String, _ v: Double, _ range: ClosedRange<Double>, shape: Bool = false, _ set: @escaping (inout TextBox, Double) -> Void) -> some View {
        let id = text.id
        return NumberField(name: name, unit: unit, value: (v * 100).rounded() / 100, typed: range, key: "text \(name)") { n in
            if shape { model.reshapeText(id, burst: name) { set(&$0, n) } } else { model.editText(id, burst: name) { set(&$0, n) } }
        }
    }

    private func note(_ s: String) -> some View {
        Label(s, systemImage: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor).font(.callout).fixedSize(horizontal: false, vertical: true)
    }
}

/// Every font on this Mac, each in its own letters.
struct FontPicker: View {
    let chosen: String?
    let pick: (String) -> Void
    @State private var search = ""
    @State private var recent = FontBook.recent

    var body: some View {
        let find = search.trimmingCharacters(in: .whitespaces)
        VStack(spacing: 0) {
            TextField("Search fonts", text: $search).textFieldStyle(.roundedBorder).controlSize(.large).padding(12)
            Divider()
            ScrollViewReader { to in
                ScrollView {
                    // Lazy, because opening hundreds of fonts at once takes seconds.
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if find.isEmpty {
                            group("Recently used", recent)
                            group("Clear at small sizes", FontBook.good)
                            group("All fonts", FontBook.families)
                        } else {
                            let found = FontBook.families.filter { $0.localizedCaseInsensitiveContains(find) }
                            if found.isEmpty { Text("No font has that name.").foregroundStyle(.secondary).padding(14) }
                            ForEach(found, id: \.self) { row($0) }
                        }
                    }
                    .padding(.vertical, 6)
                }
                .onAppear { if let chosen, !recent.contains(chosen), !FontBook.good.contains(chosen) { to.scrollTo("All fonts \(chosen)", anchor: .center) } }
            }
        }
        .frame(width: 290, height: 420)
    }

    @ViewBuilder
    private func group(_ name: String, _ all: [String]) -> some View {
        if !all.isEmpty {
            Text(name).font(.callout.weight(.semibold)).foregroundStyle(.secondary).padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 4)
                .accessibilityAddTraits(.isHeader)
            ForEach(all, id: \.self) { row($0).id("\(name) \($0)") }
        }
    }

    private func row(_ f: String) -> some View {
        Button { pick(f) } label: {
            HStack(spacing: 8) {
                Image(systemName: "checkmark").font(.callout.weight(.semibold)).opacity(f == chosen ? 1 : 0).accessibilityHidden(true)
                FontName(family: f)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .frame(height: 30).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(f)
        .accessibilityAddTraits(f == chosen ? .isSelected : [])
    }
}

/// A font's name in its own letters, or in plain ones if it has only symbols.
private struct FontName: View {
    let family: String

    var body: some View {
        if let font = NSFont(name: family, size: 16) ?? FontBook.styles(of: family).first.flatMap({ NSFont(name: $0.id, size: 16) }), Self.canWrite(family, font) {
            Text(family).font(Font(font)).lineLimit(1)
        } else {
            Text(family).lineLimit(1)
        }
    }

    private static func canWrite(_ s: String, _ f: NSFont) -> Bool {
        if f.fontDescriptor.symbolicTraits.contains(.classMask), f.fontDescriptor.symbolicTraits.intersection(.classMask) == .classSymbolic { return false }
        let c = Array(s.utf16)
        var g = [CGGlyph](repeating: 0, count: c.count)
        return CTFontGetGlyphsForCharacters(f, c, &g, c.count)
    }
}
