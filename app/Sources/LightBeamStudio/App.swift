import SwiftUI
import UniformTypeIdentifiers

@main
struct LightBeamApp: App {
    @NSApplicationDelegateAdaptor private var delegate: Delegate
    @StateObject private var model = Model()
    @AppStorage("actualSize") private var actualSize = false

    var body: some Scene {
        Window("LightBeam Studio", id: "main") {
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
                Button("Save Blank Card Template…") { Files.saveTemplate() }
            }
            CommandGroup(before: .toolbar) {
                Button("Fit Card in Window") { actualSize = false }.keyboardShortcut("0")
                Button("Actual Size") { actualSize = true }.keyboardShortcut("1")
                Divider()
            }
            CommandMenu("Laser") {
                Button("Trace Outline") { model.trace() }.keyboardShortcut("t").disabled(!model.canTrace)
                Button("Stop") { model.stop() }.keyboardShortcut(".").disabled(!model.phase.isBusy)
            }
        }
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
