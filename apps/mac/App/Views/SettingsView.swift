import AVFoundation
import Capture
import KuralEngine
import ServiceManagement
import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @State var tab = "general"

    var body: some View {
        TabView(selection: $tab) {
            GeneralSettings().tabItem { Label("General", systemImage: "gearshape") }.tag("general")
            DictationSettings(dictation: model.dictation).tabItem { Label("Dictation", systemImage: "keyboard") }.tag("dictation")
            CallSettings().tabItem { Label("Calls", systemImage: "phone") }.tag("calls")
            StorageSettings().tabItem { Label("Storage", systemImage: "internaldrive") }.tag("storage")
        }
        .frame(width: 520)
    }
}

extension AppModel {
    func setting<T>(_ path: WritableKeyPath<KuralEngine.Settings, T>) -> Binding<T> {
        Binding {
            self.settings[keyPath: path]
        } set: {
            self.set(path, $0)
        }
    }
}

/// Light, dark, or whatever macOS uses.
enum Theme: String, CaseIterable {
    case system = "Same as macOS"
    case light = "Light"
    case dark = "Dark"

    @MainActor static func use() {
        switch UserDefaults.standard.string(forKey: "theme").flatMap(Theme.init) {
        case .light: NSApp.appearance = NSAppearance(named: .aqua)
        case .dark: NSApp.appearance = NSAppearance(named: .darkAqua)
        case .system, nil: NSApp.appearance = nil
        }
    }
}

private struct GeneralSettings: View {
    @Environment(AppModel.self) private var model
    @State private var microphones: [Microphone] = []
    @State private var opensAtLogin = SMAppService.mainApp.status == .enabled
    @AppStorage("name") private var name = ""
    @AppStorage(TextSize.key) private var textSize = TextSize.usual
    @AppStorage("theme") private var theme = Theme.system

    var body: some View {
        @Bindable var model = model
        Form {
            Section("You") {
                TextField("Your name", text: $name)
                LabeledContent("Your voice") { VoiceSample() }
            }
            Section("Recording") {
                Picker("Microphone", selection: $model.microphone) {
                    Text("Same as macOS").tag(String?.none)
                    ForEach(microphones) { Text($0.name).tag(String?.some($0.id)) }
                    if let chosen = model.microphone, !microphones.contains(where: { $0.id == chosen }) {
                        Text("Not connected").tag(String?.some(chosen))
                    }
                }
                LabeledContent("Shortcut") { ShortcutField(text: model.setting(\.shortcut)) }
                LabeledContent("Star what was just said") { ShortcutField(text: model.setting(\.starShortcut)) }
                Picker("Stop after", selection: model.setting(\.maxHours)) {
                    ForEach(UInt32(1)...4, id: \.self) { Text($0 == 1 ? "1 hour" : "\($0) hours").tag($0) }
                }
            }
            Section("Transcripts") {
                LabeledContent("Text size") {
                    Slider(value: $textSize, in: TextSize.range, step: 1).frame(width: 160).labelsHidden()
                    Text("வணக்கம் Hello").font(.reading(textSize)).frame(width: 190, height: 32, alignment: .trailing)
                }
                Toggle("Show words Kural isn't sure of in grey", isOn: model.setting(\.showUnclear))
            }
            Section("Kural") {
                Toggle("Open at login", isOn: $opensAtLogin).onChange(of: opensAtLogin) { openAtLogin(opensAtLogin) }
                Toggle(
                    "Show in the Dock",
                    isOn: Binding {
                        !model.hidesFromDock
                    } set: {
                        model.hideFromDock(!$0)
                    })
                Picker("Appearance", selection: $theme) { ForEach(Theme.allCases, id: \.self) { Text($0.rawValue) } }
                    .onChange(of: theme) { Theme.use() }
            }
            Section("Permissions") {
                LabeledContent("Microphone") {
                    HStack {
                        PermissionState(allowed: AVCaptureDevice.authorizationStatus(for: .audio) == .authorized)
                        Button("Open System Settings") { SettingsPage.microphone.open() }
                    }
                }
                LabeledContent("System audio") { SystemSoundTest() }
            }
        }
        .formStyle(.grouped).fixedSize(horizontal: false, vertical: true)
        .task { microphones = await Task.detached { Microphones.all() }.value }
    }

    private func openAtLogin(_ yes: Bool) {
        let app = SMAppService.mainApp
        guard yes != (app.status == .enabled) else { return }
        do { if yes { try app.register() } else { try app.unregister() } } catch {
            model.message = "macOS didn't allow that. Look in System Settings, under General, then Login Items."
            opensAtLogin = app.status == .enabled
        }
    }
}

private struct DictationSettings: View {
    @Environment(AppModel.self) private var model
    @Bindable var dictation: Dictation
    @State private var allowed = CallTitle.allowed
    @State private var canTidy = true

    var body: some View {
        Form {
            Section {
                Toggle("Dictate into any app", isOn: $dictation.on)
                LabeledContent("Keys") { ShortcutField(text: keys, alone: true) }.disabled(!dictation.on)
                Picker("Start", selection: $dictation.twice) {
                    Text("Press twice").tag(true)
                    Text("Press once").tag(false)
                }
                .disabled(!dictation.on)
            } footer: {
                note(
                    "\(dictation.twice ? "Press the keys twice" : "Press the keys"), speak, then press them once. The words appear in the text field you are in. Without one, they are copied. It stops by itself after a minute without words."
                )
            }
            Section {
                Toggle("Tidy up text", isOn: canTidy ? $dictation.tidies : .constant(false)).disabled(!dictation.on || !canTidy)
            } footer: {
                note(
                    canTidy
                        ? "When you stop, Kural makes lists, numbers and paragraphs, and leaves out \"um\". It uses the language model in macOS, on this Mac, which takes about 2 GB of memory for a few seconds."
                        : "This needs Apple Intelligence. Turn it on in System Settings."
                )
            }
            Section {
                LabeledContent("Accessibility") {
                    HStack {
                        PermissionState(allowed: allowed)
                        if !allowed { Button("Allow…") { CallTitle.ask() } }
                        Button("Open System Settings") { SettingsPage.accessibility.open() }
                    }
                }
            } footer: {
                note(
                    "Kural needs it to notice the keys and to write in other apps. It can tell that other keys were pressed, but not which ones."
                )
            }
        }
        .formStyle(.grouped).fixedSize(horizontal: false, vertical: true)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            allowed = CallTitle.allowed
            dictation.lookAgain()
        }
        .task { canTidy = await Tidier.works() }
    }

    private var keys: Binding<String> {
        Binding {
            dictation.keys
        } set: { new in
            guard ![model.settings.shortcut, model.settings.starShortcut].contains(new) else {
                return model.message = "Two shortcuts can't use the same keys."
            }
            dictation.keys = new
        }
    }
}

private struct CallSettings: View {
    @Environment(AppModel.self) private var model
    @State private var canRead = CallTitle.allowed

    var body: some View {
        Form {
            Section {
                Toggle("Offer to record when a call starts", isOn: model.setting(\.detectCalls))
                Toggle("Start by itself after 10 seconds", isOn: model.setting(\.autoStart)).disabled(!model.settings.detectCalls)
            } footer: {
                note("Kural notices when a call app or browser uses your microphone. It also offers to stop when the call ends.")
            }
            Section("Dynamic Island") {
                Toggle(
                    "Show offers in the Dynamic Island",
                    isOn: Binding {
                        model.usesIsland
                    } set: { on in
                        Task { await model.useIsland(on) }
                    })
                note(
                    "Kural sends calls, next meetings and finished transcripts as Mac notifications. Apps such as Vorssaint show them around the camera. Kural's own pill appears if you don't answer in 8 seconds."
                )
            }
            Section("Calendar") {
                Toggle(
                    "Show my next calls",
                    isOn: Binding {
                        model.settings.calendar
                    } set: { on in
                        if on {
                            Task { await model.useCalendar() }
                        } else {
                            model.set(\.calendar, false)
                            Task { await model.lookAhead(now: true) }
                        }
                    })
                if model.settings.calendar, !CalendarReader.allowed {
                    LabeledContent("Not allowed by macOS") { Button("Open System Settings") { SettingsPage.calendars.open() } }
                }
                LabeledContent("Google Calendar") { Button("Add Google Account…") { SettingsPage.openAccounts() } }
                note(
                    "Add your Google account in System Settings and turn on Calendars for it. Kural reads it from this Mac and never changes it."
                )
            }
            if !model.settings.neverAsk.isEmpty {
                Section("Never offered for") {
                    ForEach(model.settings.neverAsk, id: \.self) { id in
                        LabeledContent(name(id)) {
                            Button("Ask Again") { model.set(\.neverAsk, model.settings.neverAsk.filter { $0 != id }) }
                        }
                    }
                }
            }
            Section {
                LabeledContent("Name meetings after the call") {
                    if canRead {
                        Label("Allowed", systemImage: "checkmark").foregroundStyle(.secondary)
                    } else {
                        Button("Allow…") { CallTitle.ask() }
                    }
                }
            } footer: {
                note("macOS asks for Accessibility access. Kural uses it to read the title of the call's window, and for dictation.")
            }
        }
        .formStyle(.grouped).fixedSize(horizontal: false, vertical: true)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in canRead = CallTitle.allowed
        }
    }

    private func name(_ id: String) -> String {
        NSWorkspace.shared.urlForApplication(withBundleIdentifier: id).map { $0.deletingPathExtension().lastPathComponent } ?? id
    }
}

private struct StorageSettings: View {
    @Environment(AppModel.self) private var model
    @State private var used: Storage?
    @State private var backups: [Backup] = []
    @State private var result: String?
    @State private var working = false
    @State private var clearing = false
    @State private var shortening: UInt32?
    @State private var restoring: (path: String, check: BackupCheck)?

    var body: some View {
        Form {
            Section("Storage") {
                LabeledContent("Recordings") {
                    Text(size(used?.recordings))
                    Button("Delete All…") { clearing = true }.disabled(model.live != nil || (used?.recordings ?? 0) == 0)
                }
                LabeledContent("Transcripts", value: size(used?.database))
                LabeledContent(
                    "Speech model", value: model.canTranscribe ? "TinyASR, \(size(used?.models))" : "Not installed")
                Picker("Keep recordings", selection: keep) {
                    Text("Forever").tag(UInt32(0))
                    Text("For 30 days").tag(UInt32(30))
                    Text("For 1 year").tag(UInt32(365))
                }
            }
            Section {
                LabeledContent("Folder") {
                    Text(model.settings.backupFolder.map { ($0 as NSString).abbreviatingWithTildeInPath } ?? "On this Mac only")
                        .lineLimit(1).truncationMode(.middle)
                    Button("Choose…") {
                        model.chooseBackupFolder()
                        refresh()
                    }
                }
                Toggle("Include recordings", isOn: model.setting(\.backupAudio))
                LabeledContent("Last backup") {
                    Text(lastBackup)
                    Button("Back Up Now") { work { result = await model.backUp() ? "Backed up." : nil } }
                }
                LabeledContent("Restore") {
                    Button("Test Latest") { test() }.disabled(backups.isEmpty)
                    Menu("Restore…") {
                        ForEach(backups, id: \.path) { backup in Button(backup.day) { check(backup.path) } }
                        Divider()
                        Button("Other File…") { chooseFile() }
                    }
                    .fixedSize()
                }
                if let result { Text(result).foregroundStyle(.secondary) }
            } header: {
                Text("Backups")
            } footer: {
                note("Kural backs up every day and keeps the last 14 copies. A backup isn't encrypted, so keep it somewhere safe.")
            }
            .disabled(working)
            Section("Files") {
                LabeledContent("All transcripts") { Button("Export as Markdown…") { model.exportAll() } }
                LabeledContent("Recordings and transcripts") {
                    Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([model.folder]) }
                }
                LabeledContent("Facts for solving problems") { Button("Export Diagnostics…") { model.exportDiagnostics() } }
            }
            Section {
            } footer: {
                note("Everything stays on this Mac and isn't encrypted by Kural. Turn on FileVault to protect it.")
            }
        }
        .formStyle(.grouped).fixedSize(horizontal: false, vertical: true)
        .task(id: model.changes) { refresh() }
        .confirmationDialog("Delete the recordings of all meetings?", isPresented: $clearing) {
            Button("Delete All Recordings", role: .destructive) { model.forGood { _ = try $0.deleteAllRecordings() } }
        } message: {
            Text("Transcripts stay. You won't be able to play them or transcribe them again. This can't be undone.")
        }
        .confirmationDialog("Delete older recordings?", isPresented: shown($shortening), presenting: shortening) { days in
            Button("Delete Them", role: .destructive) { model.set(\.keepAudioDays, days) }
        } message: { days in
            Text("Recordings older than \(days == 365 ? "1 year" : "\(days) days") will be deleted, now and from now on. Transcripts stay.")
        }
        .confirmationDialog("Restore this backup?", isPresented: shown($restoring), presenting: restoring) { backup in
            Button("Restore", role: .destructive) { work { await model.restoreBackup(backup.path) } }
        } message: { backup in
            Text("It holds \(count(backup.check)). They replace everything that is in Kural now.")
        }
    }

    /// Choosing a limit deletes recordings, so it asks first.
    private var keep: Binding<UInt32> {
        Binding {
            model.settings.keepAudioDays
        } set: { days in
            if days == 0 { model.set(\.keepAudioDays, 0) } else if days != model.settings.keepAudioDays { shortening = days }
        }
    }

    private var lastBackup: String {
        guard let used else { return "" }
        let time = used.lastBackup.map { "\(Show.day(Show.date($0))), \(Show.clock($0))" } ?? "Not yet"
        return used.backupFailed ? "\(time) · the last try failed" : time
    }

    private func size(_ bytes: UInt64?) -> String { bytes.map { Int64($0).formatted(.byteCount(style: .file)) } ?? "" }
    private func count(_ check: BackupCheck) -> String {
        "\(check.meetings.formatted()) \(check.meetings == 1 ? "meeting" : "meetings") with \(check.lines.formatted()) lines"
    }

    private func shown<T>(_ value: Binding<T?>) -> Binding<Bool> {
        Binding {
            value.wrappedValue != nil
        } set: {
            if !$0 { value.wrappedValue = nil }
        }
    }

    private func refresh() {
        guard let engine = model.engine else { return }
        Task {
            let found = await Task.detached { (try? engine.storage(), (try? engine.listBackups()) ?? []) }.value
            (used, backups) = found
        }
    }

    private func work(_ action: @escaping () async -> Void) {
        (working, result) = (true, nil)
        Task {
            await action()
            working = false
            refresh()
        }
    }

    private func read(_ path: String) async -> BackupCheck? {
        guard let engine = model.engine else { return nil }
        do { return try await Task.detached { try engine.checkBackup(path: path) }.value } catch {
            model.message = model.describe(error)
            return nil
        }
    }

    private func test() {
        guard let latest = backups.first else { return }
        work { if let check = await read(latest.path) { result = "The backup of \(latest.day) works. It holds \(count(check))." } }
    }

    private func check(_ path: String) { work { if let check = await read(path) { restoring = (path, check) } } }

    private func chooseFile() {
        let panel = NSOpenPanel()
        panel.prompt = "Check"
        if panel.runModal() == .OK, let url = panel.url { check(url.path) }
    }
}

private struct PermissionState: View {
    let allowed: Bool

    var body: some View {
        Label(allowed ? "Allowed" : "Not allowed", systemImage: allowed ? "checkmark" : "exclamationmark.triangle")
            .foregroundStyle(allowed ? AnyShapeStyle(.secondary) : AnyShapeStyle(Color.warning))
    }
}

private func note(_ text: String) -> some View {
    Text(text).font(.small).foregroundStyle(.secondary).multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
}

private struct SystemSoundTest: View {
    @Environment(AppModel.self) private var model
    @State private var result: String?

    var body: some View {
        HStack {
            if let result { Text(result).foregroundStyle(.secondary) }
            Button("Test") {
                result = "Testing…"
                Task { result = await SystemSoundCheck.run(audible: true) ? "Works" : "Not allowed" }
            }
            .disabled(result == "Testing…" || model.live != nil)
            Button("Open System Settings") { SettingsPage.systemSound.open() }
        }
    }
}

/// Click, then press the new keys.
private struct ShortcutField: View {
    @Binding var text: String
    /// Modifier keys alone are enough, such as Control and Option.
    var alone = false
    @State private var monitor: Any?
    @State private var held: NSEvent.ModifierFlags = []

    var body: some View {
        Button(monitor == nil ? Shortcut.show(text) : "Press keys…") { monitor == nil ? listen() : stop() }
            .onDisappear(perform: stop)
            .accessibilityLabel("Shortcut, \(Shortcut.show(text))")
    }

    private func listen() {
        held = []
        monitor = NSEvent.addLocalMonitorForEvents(matching: alone ? [.keyDown, .flagsChanged] : .keyDown) { event in
            if event.type == .flagsChanged {
                let now = event.modifierFlags.intersection(Shortcut.allModifiers)
                // Taken once they are let go, as a letter may still follow.
                if now.isSubset(of: held), now != held, let new = Shortcut.text(held) {
                    text = new
                    stop()
                }
                held = now
                return event
            }
            if let new = Shortcut.read(event) { text = new }
            if Shortcut.read(event) != nil || event.keyCode == 53 { stop() }  // Escape
            return nil
        }
    }

    private func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }
}
