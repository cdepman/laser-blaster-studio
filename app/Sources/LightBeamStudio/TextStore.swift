import CryptoKit
import Foundation

/// Keeps the text of each design apart from its file, which is never changed. A design that is taken
/// off the list and added again still has its text.
struct TextStore {
    private struct Page: Codable {
        var version = 1
        /// Whose text this is, for a person who looks.
        var design: String
        var texts: [TextBox]
    }

    let folder: URL

    private func file(_ design: URL) -> URL {
        let path = design.standardizedFileURL.path
        let id = SHA256.hash(data: Data(path.utf8)).prefix(6).map { String(format: "%02x", $0) }.joined()
        return folder.appending(path: "\(design.deletingPathExtension().lastPathComponent.prefix(60)) \(id).json")
    }

    enum Found {
        case texts([TextBox])
        /// It couldn't be read. It was moved here, or is still in the way.
        case unreadable(URL, moved: Bool)
    }

    func load(_ design: URL) -> Found {
        let f = file(design)
        do {
            return .texts(try JSONDecoder().decode(Page.self, from: Data(contentsOf: f)).texts)
        } catch CocoaError.fileReadNoSuchFile {
            return .texts([])
        } catch {
            let kept = Self.aside(f)
            return .unreadable(kept ?? f, moved: kept != nil)
        }
    }

    func save(_ texts: [TextBox], of design: URL) throws {
        let f = file(design), fm = FileManager.default
        if texts.isEmpty {
            if fm.fileExists(atPath: f.path) { try fm.removeItem(at: f) }
            return
        }
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        try e.encode(Page(design: design.path, texts: texts)).write(to: f, options: .atomic)
    }

    /// Move a file that can't be read out of the way, under a name that says so.
    static func aside(_ f: URL) -> URL? {
        let now = Date().formatted(.verbatim("\(year: .defaultDigits)-\(month: .twoDigits)-\(day: .twoDigits) \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)).\(minute: .twoDigits).\(second: .twoDigits)", timeZone: .current, calendar: .init(identifier: .gregorian)))
        let kept = f.deletingLastPathComponent().appending(path: "\(f.deletingPathExtension().lastPathComponent) unreadable \(now).json")
        return (try? FileManager.default.moveItem(at: f, to: kept)) != nil ? kept : nil
    }
}

/// Every change to text, to go back and forth through.
struct TextHistory {
    struct Step { let design: UUID, before: [TextBox]; var after: [TextBox] }
    private(set) var past: [Step] = [], ahead: [Step] = []
    /// Changes of one kind, close together, are one step: a drag, or a burst of typing.
    private var burst: (key: String, at: Date)?
    static let pause = 1.5

    mutating func add(_ design: UUID, _ before: [TextBox], _ after: [TextBox], burst key: String?, now: Date = Date()) {
        ahead = []
        if let key, let b = burst, b.key == key, now.timeIntervalSince(b.at) < Self.pause || key.hasPrefix("drag"), past.last?.design == design {
            past[past.count - 1].after = after
            // Back where it began: nothing happened.
            if past[past.count - 1].before == after { past.removeLast(); burst = nil; return }
        } else {
            past.append(Step(design: design, before: before, after: after))
            if past.count > 300 { past.removeFirst() }
        }
        burst = key.map { ($0, now) }
    }

    /// The next change is a step of its own.
    mutating func close() { burst = nil }

    mutating func undo() -> Step? {
        burst = nil
        guard let s = past.popLast() else { return nil }
        ahead.append(s)
        return s
    }
    mutating func redo() -> Step? {
        burst = nil
        guard let s = ahead.popLast() else { return nil }
        past.append(s)
        return s
    }
    mutating func forget(_ design: UUID) {
        past.removeAll { $0.design == design }
        ahead.removeAll { $0.design == design }
        burst = nil
    }
}
