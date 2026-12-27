import SwiftUI
import UniformTypeIdentifiers

/// The name people see. It is set in Info.plist only. The settings folder and the bundle identifier keep the first name,
/// so that saved work and permissions carry over.
let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "This app"

@main
struct LightBeamApp: App {
    @NSApplicationDelegateAdaptor private var delegate: Delegate
    @StateObject private var model = Model()
    @AppStorage("actualSize") private var actualSize = false

    var body: some Scene {
        Window(appName, id: "main") {
            MainView(actualSize: $actualSize)
                .environmentObject(model)
                .frame(minWidth: 940, minHeight: 620)
                .onAppear { delegate.connect(model) }
        }
        .defaultSize(width: 1240, height: 800)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Add Design…") { Files.open(into: model) }
                    .keyboardShortcut("o")
                    .disabled(model.phase.isBusy)
                Button("New Text Card") { if model.newCard() { model.addText() } }
                    .keyboardShortcut("n")
                    .disabled(model.phase.isBusy)
                Button("New Wide Text Card") { if model.newCard(wide: true) { model.addText() } }
                    .disabled(model.phase.isBusy)
                Button("Save Blank Card Template…") { Files.saveTemplate() }
                Divider()
                Button("Open Casing Sample") { model.addCasingSample() }.disabled(model.phase.isBusy)
                Button("Save Blank Casing Template…") { Files.saveCasingTemplate(whole: model.design?.casing?.layout?.whole ?? true) }
                Divider()
                Button("Export SVG with Text…") { Files.export(model) }
                    .keyboardShortcut("e")
                    .disabled(model.openTexts.isEmpty || model.phase.isBusy)
            }
            CommandGroup(replacing: .undoRedo) {
                // A field that is being typed in goes first. It has its own steps.
                Button("Undo") { if !Files.inField({ $0.undo() }) { model.undoText() } }.keyboardShortcut("z").disabled(model.phase.isBusy)
                Button("Redo") { if !Files.inField({ $0.redo() }) { model.redoText() } }.keyboardShortcut("z", modifiers: [.command, .shift]).disabled(model.phase.isBusy)
            }
            CommandGroup(after: .pasteboard) {
                Divider()
                Button("Add Text") { model.addText() }.disabled(!model.canWrite)
                Button("Duplicate Text") { model.duplicateText() }.keyboardShortcut("d").disabled(model.text == nil || model.phase.isBusy)
            }
            CommandGroup(before: .toolbar) {
                Button("Fit Card in Window") { actualSize = false }.keyboardShortcut("0")
                Button("Actual Size") { actualSize = true }.keyboardShortcut("1")
                Divider()
            }
            CommandMenu("Laser") {
                Button("Trace Outline") { model.trace() }.keyboardShortcut("t").disabled(!model.canTrace)
                Picker("Trace Around", selection: Binding { model.around } set: { model.show($0) }) {
                    ForEach(Around.allCases, id: \.self) { Text($0.name).tag($0) }
                }
                .disabled(!model.phase.isTracing || !model.hasOutline)
                Button("Stop") { model.stop() }.keyboardShortcut(".").disabled(!model.phase.isBusy)
            }
        }
        Settings { SoundSettings(sounds: model.sounds, busy: model.phase.isBusy) }
    }
}

final class Delegate: NSObject, NSApplicationDelegate {
    private weak var model: Model?
    private var waiting: [URL] = []

    @MainActor func connect(_ m: Model) {
        model = m
        if !waiting.isEmpty { m.add(waiting); waiting = [] }
    }

    func application(_ app: NSApplication, open urls: [URL]) {
        MainActor.assumeIsolated {
            if let model { model.add(urls) } else { waiting += urls }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ app: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated { model?.mayQuit() ?? .terminateNow }
    }
}

@MainActor
enum Files {
    static func open(into model: Model) {
        let p = NSOpenPanel()
        p.allowsMultipleSelection = true
        p.allowedContentTypes = Artwork.types.compactMap { UTType(filenameExtension: $0) }
        p.prompt = "Add"
        if p.runModal() == .OK { model.add(p.urls) }
    }

    /// Undo or redo in the field with the caret. False if there is none.
    static func inField(_ f: (UndoManager) -> Void) -> Bool {
        guard let t = NSApp.keyWindow?.firstResponder as? NSTextView, t.isFieldEditor else { return false }
        if let u = t.undoManager { f(u) }
        return true
    }

    /// The design with its text, as another file. Never the design's own: it would then have its text twice.
    static func export(_ model: Model) {
        guard let d = model.design else { return }
        model.finishWriting()
        let p = NSSavePanel()
        p.allowedContentTypes = [.svg]
        p.nameFieldStringValue = d.name + " with text.svg"
        guard p.runModal() == .OK, let to = p.url else { return }
        do {
            if to.standardizedFileURL.path.lowercased() == d.file.path.lowercased() {
                throw EngineError("Choose another name. This file is the design itself, which would then have its text twice.")
            }
            try Data(model.svgWithText().utf8).write(to: to, options: .atomic)
            NSWorkspace.shared.activateFileViewerSelecting([to])
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    static func saveCasingTemplate(whole: Bool) {
        let p = NSSavePanel()
        p.allowedContentTypes = [.svg]
        p.nameFieldStringValue = whole ? "Casing template.svg" : "Casing template, body only.svg"
        guard p.runModal() == .OK, let to = p.url else { return }
        do {
            try Data(CasingArt.template(whole: whole).utf8).write(to: to, options: .atomic)
            NSWorkspace.shared.activateFileViewerSelecting([to])
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    static func saveTemplate() {
        guard let from = Bundle.main.url(forResource: "Card template", withExtension: "svg") else { return }
        let p = NSSavePanel()
        p.allowedContentTypes = [.svg]
        p.nameFieldStringValue = "Card template.svg"
        guard p.runModal() == .OK, let to = p.url else { return }
        do {
            try Data(contentsOf: from).write(to: to, options: .atomic)
            NSWorkspace.shared.activateFileViewerSelecting([to])
        } catch {
            NSAlert(error: error).runModal()
        }
    }
}
