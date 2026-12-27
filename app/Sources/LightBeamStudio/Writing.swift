import AppKit

/// Text on the open design. Nothing here can start the laser: every change makes the plan stale, and
/// it has to be made and shown again before anything can be engraved.
extension Model {
    /// The texts on the open design, the topmost last.
    var openTexts: [TextBox] { design.flatMap { texts[$0.id] } ?? [] }
    var text: TextBox? { openTexts.first { $0.id == textID } }
    /// Locked while the laser moves.
    var canWrite: Bool { !phase.isBusy && !isTest && !isCasing }

    /// The finished picture is out of date, so the texts are drawn on the bare design instead.
    var showsLiveText: Bool { isWriting || isDragging || shownTexts != openTexts.filter { !Lettering.of($0).isEmpty } }

    // MARK: Adding and removing

    /// A new text in the middle, ready to be typed over. With no design open, it starts one.
    func addText() {
        guard canWrite || choice == nil else { return }
        if design == nil, !newCard() { return }
        select(nil)
        var t = TextBox(font: FontBook.last)
        // As large as fits nicely, but not on top of the last one.
        t.size = max(3, (objectSize.width * 0.075 * 2).rounded() / 2)
        while openTexts.contains(where: { abs($0.x - t.x) < 1 && abs($0.y - t.y) < 1 }) { t.y += 2 * t.size }
        change { $0.append(t) }
        select(t.id)
        write()
    }

    func duplicateText() {
        guard canWrite, var t = text else { return }
        finishWriting()
        t.id = UUID()
        t.x += 3
        t.y += 3
        change { $0.append(t) }
        select(t.id)
    }

    func removeText() {
        guard canWrite, let id = textID else { return }
        select(nil)
        change { $0.removeAll { $0.id == id } }
    }

    // MARK: Selecting and typing

    func select(_ id: UUID?) {
        finishWriting()
        if textID != id { textID = id }
    }

    func write() {
        guard canWrite, text != nil, !isWriting else { return }
        closeStep()
        isWriting = true
    }

    /// Done typing. A box left empty goes away.
    func finishWriting() {
        guard isWriting else { return }
        isWriting = false
        closeStep()
        if let t = text, t.words.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            textID = nil
            change(evenBusy: true) { $0.removeAll { $0.id == t.id } }
        }
        saveTexts()
    }

    // MARK: Changing

    /// Change one text. Changes with the same `burst`, close together, are one step to undo.
    func editText(_ id: UUID, burst: String? = nil, _ f: (inout TextBox) -> Void) {
        change(burst: burst.map { "\($0) \(id)" }) { all in
            guard let i = all.firstIndex(where: { $0.id == id }) else { return }
            f(&all[i])
        }
    }

    /// The same for a change of its shape that should grow down, and away from the side it is
    /// aligned to, as text does.
    func reshapeText(_ id: UUID, burst: String? = nil, _ f: (inout TextBox) -> Void) {
        editText(id, burst: burst) { t in
            let old = Lettering.of(t).size, was = t
            f(&t)
            let new = Lettering.of(t).size
            let side = switch was.align { case .left: 0.5; case .center: 0.0; case .right: -0.5 }
            let by = CGPoint(x: (new.width - old.width) * side, y: (new.height - old.height) / 2).applying(CGAffineTransform(rotationAngle: t.angle * .pi / 180))
            t.x += by.x
            t.y += by.y
        }
    }

    func beginDrag() {
        guard canWrite else { return }
        closeStep()
        isDragging = true
    }
    func endDrag() {
        guard isDragging else { return }
        isDragging = false
        closeStep()
        planNow()
        saveTexts()
    }

    /// Make the strokes that are too thin just wide enough.
    func thickenText() {
        let facts = facts
        change { all in
            for i in all.indices { if let f = facts[all[i].id], f.isThin { all[i].thicker = ((all[i].thicker + f.add) * 100).rounded(.up) / 100 } }
        }
    }

    // MARK: What to watch for

    /// Text that is too small, or in the wrong place.
    var textNotes: [String] {
        let all = openTexts
        var out: [String] = []
        if all.contains(where: { $0.size < 2 && !Lettering.of($0).isEmpty }) { out.append("Letters under 2 mm tall may not engrave cleanly.") }
        let edge = all.compactMap { Lettering.of($0).edge($0, on: objectSize) }.min()
        if let edge, edge < 0 {
            out.append("Text reaches past the edge, where it won't be engraved.")
        } else if let edge, edge < 1.995 {
            out.append(String(format: "Text comes within %.1f mm of the edge. Leave 2 to 3 mm.", edge))
        }
        if !showsLiveText, all.contains(where: { facts[$0.id]?.isLost == true }) { out.append("Some text can't be read, because the art behind it is engraved too. Give it clear space.") }
        return out
    }
    var hasThinText: Bool { !showsLiveText && openTexts.contains { facts[$0.id]?.isThin == true } }

    // MARK: A card with only text

    /// Start an empty card, to put text on. False if it couldn't be made, and then the design that was open still is.
    @discardableResult
    func newCard(wide: Bool = false) -> Bool {
        guard !phase.isBusy else { return false }
        let fm = FileManager.default
        var n = 1, file: URL
        repeat {
            file = Self.cards.appending(path: n == 1 ? "Text card.svg" : "Text card \(n).svg")
            n += 1
        } while fm.fileExists(atPath: file.path) || designs.contains { $0.file == file.standardizedFileURL }
        let card = Engine.card
        let (w, h) = wide ? (card.height, card.width) : (card.width, card.height)
        do {
            try fm.createDirectory(at: Self.cards, withIntermediateDirectories: true)
            try Data(#"<svg xmlns="http://www.w3.org/2000/svg" width="\#(w)mm" height="\#(h)mm" viewBox="0 0 \#(w) \#(h)"></svg>"#.utf8).write(to: file, options: .withoutOverwriting)
        } catch {
            NSAlert(error: error).runModal()
            return false
        }
        objectSize = CGSize(width: w, height: h)
        return add([file])
    }

    // MARK: Export

    /// The design with its text, as a new file.
    func svgWithText() throws -> String {
        guard let d = design else { throw EngineError("No design is open.") }
        let art = try Artwork(d.file)
        // As it is engraved: letters in the color that is marked, and clear space in the other.
        let (ink, ground) = d.marksDark ? ("#000", "#fff") : ("#fff", "#000")
        let parts = openTexts.map { t in Lettered.svg(t, clear: t.space(overPhoto: facts[t.id]?.overPhoto ?? false), letters: ink, ground: ground) }
        var group = parts.map(\.bare).joined() + parts.map(\.letters).joined()
        if Self.isBlank(d.file) {
            // An empty card has no color of its own to see white letters on.
            let s = objectSize
            group = "<rect x=\"\(-s.width / 2)\" y=\"\(-s.height / 2)\" width=\"\(s.width)\" height=\"\(s.height)\" style=\"fill:\(ground);stroke:none\"/>" + group
        }
        return try Engine.svg(art.svg, with: group)
    }
}
