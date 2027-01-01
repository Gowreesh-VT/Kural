import KuralEngine
import SwiftUI

@main
struct KuralApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model = AppModel.shared

    init() { Typeface.load(from: Bundle.main.resourceURL?.appending(path: "Fonts")) }

    var body: some Scene {
        Window("Kural", id: "main") {
            RootView().environment(model).frame(minWidth: 740, minHeight: 480).font(.plain).tint(.kural)
        }
        .defaultSize(width: 1040, height: 700).windowStyle(.hiddenTitleBar).windowBackgroundDragBehavior(.enabled)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button(model.live == nil ? "Record" : "Stop Recording") { model.toggle() }.keyboardShortcut("n")
                Button("Record in Person") { model.record(inPerson: true) }.keyboardShortcut("n", modifiers: [.command, .shift])
                    .disabled(model.live != nil)
                Button("Star What Was Just Said") { model.star() }.keyboardShortcut("b").disabled(model.live == nil)
                Button("Add a Sound File…") { model.chooseSound() }.keyboardShortcut("o").disabled(model.live != nil || model.busy)
                Button("New Folder…") { model.folderDraft = FolderDraft() }
            }
            CommandGroup(before: .toolbar) {
                ForEach(Array(Page.allCases.enumerated()), id: \.element) { i, page in
                    Button(page.rawValue) { model.go(page) }.keyboardShortcut(KeyEquivalent(Character("\(i + 1)")))
                }
                Divider()
                Button("Bigger Text") { TextSize.step(1) }.keyboardShortcut("+")
                Button("Smaller Text") { TextSize.step(-1) }.keyboardShortcut("-")
                Button("Usual Text Size") { TextSize.step(0) }.keyboardShortcut("0")
                Divider()
            }
        }

        MenuBarExtra {
            MenuBarItems().environment(model)
        } label: {
            Image(nsImage: model.live == nil ? MenuIcon.idle : model.live?.paused == true ? MenuIcon.paused : MenuIcon.recording)
                .accessibilityLabel(model.live == nil ? "Kural" : model.live?.paused == true ? "Kural, paused" : "Kural is recording")
        }

        SwiftUI.Settings {
            SettingsView().environment(model).font(.plain).tint(.kural)
        }
    }
}

/// Kural's logo, small enough for the menu bar.
@MainActor
enum MenuIcon {
    static let idle = draw(nil)
    static let recording = draw(.init(srgbRed: 1, green: 0.3, blue: 0.26, alpha: 1))
    static let paused = draw(nil, faint: true)

    private static func draw(_ color: NSColor?, faint: Bool = false) -> NSImage {
        let image = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { box in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            context.addPath(Logo.fitted(in: box.insetBy(dx: 0.5, dy: 1.5)))
            context.setFillColor((color ?? .black.withAlphaComponent(faint ? 0.45 : 1)).cgColor)
            context.fillPath()
            return true
        }
        image.isTemplate = color == nil
        return image
    }
}

private struct MenuBarItems: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let live = model.live {
            Text(live.paused ? "Paused: \(live.title)" : "Recording: \(live.title)")
            Button("Stop Recording") { model.stop() }
            Button(live.paused ? "Resume" : "Pause") { model.pauseOrResume() }
            Button("Star What Was Just Said (\(Shortcut.show(model.settings.starShortcut)))") { model.star() }
            SourceItems(using: live.using)
        } else {
            Button("Record") { model.record() }
            Button("Record in Person") { model.record(inPerson: true) }
        }
        Divider()
        if model.dictation.on {
            Button(model.dictation.state == .listening ? "Finish Dictation" : "Start Dictation") { model.dictation.toggle() }
        }
        if let last = model.dictation.last { Button("Copy Last Dictation") { Paste.copy(last) } }
        if let spoken = model.dictation.spoken { Button("Copy Last Dictation as Spoken") { Paste.copy(spoken) } }
        OpenKural()
        SettingsLink { Text("Settings…") }
        Divider()
        Button("Quit Kural") { NSApp.terminate(nil) }
    }
}

private struct OpenKural: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("Open Kural") {
            openWindow(id: "main")
            NSApp.activate()
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_: Notification) { AppModel.shared.launched() }

    /// Closing the window keeps Kural in the menu bar.
    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool { false }

    /// Opening Kural while it runs makes macOS put it back in the Dock.
    func applicationShouldHandleReopen(_: NSApplication, hasVisibleWindows _: Bool) -> Bool {
        if AppModel.shared.hidesFromDock {
            AppModel.shared.hideFromDock(true)
            // Leaving the Dock takes the focus away a moment later. The plain activate() is refused then.
            Task {
                try? await Task.sleep(for: .milliseconds(200))
                NSApp.activate(ignoringOtherApps: true)
            }
        }
        return true
    }

    func applicationShouldTerminate(_: NSApplication) -> NSApplication.TerminateReply {
        guard AppModel.shared.live != nil || AppModel.shared.busy else { return .terminateNow }
        guard Self.isShuttingDown || AppModel.shared.live == nil || Self.wantsToQuit() else { return .terminateCancel }
        // Saves the end of the recording. It is transcribed the next time Kural opens.
        Task { @MainActor in
            while AppModel.shared.busy || AppModel.shared.live != nil {
                if AppModel.shared.live != nil {
                    _ = await AppModel.shared.finish()
                } else {
                    try? await Task.sleep(for: .milliseconds(50))
                }
            }
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    /// The Mac is shutting down, restarting or logging out, which a question would hold up.
    private static var isShuttingDown: Bool {
        let why = NSAppleEventManager.shared().currentAppleEvent?.attributeDescriptor(forKeyword: AEKeyword(kAEQuitReason))
        return why != nil
    }

    private static func wantsToQuit() -> Bool {
        let alert = NSAlert()
        alert.messageText = "Stop recording and quit?"
        alert.informativeText = "The recording is saved. It is transcribed the next time Kural opens."
        alert.addButton(withTitle: "Keep Recording")
        alert.addButton(withTitle: "Stop and Quit")
        NSApp.activate()
        return alert.runModal() == .alertSecondButtonReturn
    }
}
