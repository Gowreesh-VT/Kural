import AppKit
import Capture
import KuralEngine
import SwiftUI
import UniformTypeIdentifiers

/// The screens in the main window's sidebar.
enum Page: String, CaseIterable {
    case meetings = "Meetings"
    case starred = "Starred"
    case people = "People"
    case dictionary = "Dictionary"
    case trash = "Trash"

    var image: String {
        switch self {
        case .meetings: "text.quote"
        case .starred: "star"
        case .people: "person.2"
        case .dictionary: "character.book.closed"
        case .trash: "trash"
        }
    }
}

/// A new folder, perhaps for a meeting, or a new name for one.
struct FolderDraft: Equatable {
    var id: String?
    var meeting: String?
    var name = ""
}

/// New meetings with this title go to the folder by themselves (ORG-6).
struct FolderRule: Equatable {
    let title: String
    let folder: Folder

    /// Only for a title that has come back, and not for one Kural made up.
    static func isWorth(_ title: String, among all: [String], rules: [String]) -> Bool {
        func key(_ text: String) -> String { text.trimmingCharacters(in: .whitespaces).lowercased() }
        return ![AppModel.untitled, AppModel.inPerson].map(key).contains(key(title)) && !rules.map(key).contains(key(title))
            && all.filter { key($0) == key(title) }.count > 1
    }
}

/// Looking after meetings: Trash, editing, files and backups.
extension AppModel {
    nonisolated static let untitled = "Untitled meeting"
    nonisolated static let inPerson = "In-person meeting"

    func set<T>(_ path: WritableKeyPath<KuralEngine.Settings, T>, _ value: T) {
        var new = settings
        new[keyPath: path] = value
        save(new)
    }

    // MARK: Meetings

    func go(_ page: Page, folder: String? = nil) { (self.page, shownFolder, tag, who, open) = (page, folder, nil, nil, nil) }

    /// Opens a meeting, at a line if there is one.
    func show(_ meeting: String, line: String? = nil) {
        goTo = line
        open = meeting
    }

    func rename(_ meeting: Meeting, to title: String) {
        act("Renamed “\(meeting.title)”") { try $0.renameMeeting(meetingId: meeting.id, title: title) }
    }

    func delete(_ meeting: Meeting) {
        if act("Moved “\(meeting.title)” to Trash", { try $0.deleteMeeting(meetingId: meeting.id) }), open == meeting.id { open = nil }
    }

    func restore(_ meeting: Meeting) { tryTo { try $0.restoreMeeting(meetingId: meeting.id) } }
    func deleteNow(_ meeting: Meeting) { forGood { try $0.deleteMeetingNow(meetingId: meeting.id) } }
    func deleteRecording(_ meeting: Meeting) { forGood { try $0.deleteRecording(meetingId: meeting.id) } }
    func transcribeAgain(_ meeting: Meeting) { tryTo { try $0.transcribeAgain(meetingId: meeting.id) } }
    func answerLostEdits(_ meeting: Meeting, useNew: Bool) {
        tryTo { try $0.useNewTranscript(meetingId: meeting.id, useIt: useNew) }
    }

    @discardableResult
    func tryTo(_ action: (Engine) throws -> Void) -> Bool {
        defer { refresh() }
        do {
            if let engine { try action(engine) }
            return true
        } catch {
            message = describe(error)
            return false
        }
    }

    // MARK: Folders, tags and stars

    func put(_ meeting: Meeting, in folder: Folder?) {
        act(folder.map { "Moved “\(meeting.title)” to \($0.name)" } ?? "Took “\(meeting.title)” out of its folder") {
            try $0.moveToFolder(meetingId: meeting.id, folderId: folder?.id)
        }
        if let folder { offerRule(meeting, folder) }
    }

    private func offerRule(_ meeting: Meeting, _ folder: Folder) {
        guard FolderRule.isWorth(meeting.title, among: meetings.map(\.title), rules: folder.titles) else { return }
        undoable?.rule = FolderRule(title: meeting.title, folder: folder)
    }

    func always(_ rule: FolderRule) {
        act("New meetings named “\(rule.title)” go to \(rule.folder.name)") {
            try $0.fileAlways(title: rule.title, folderId: rule.folder.id)
        }
    }

    func stopFiling(_ title: String) {
        act("New meetings named “\(title)” stay out of folders") { try $0.stopFiling(title: title) }
    }

    func save(_ draft: FolderDraft) {
        act(draft.id == nil ? "Made the folder \(draft.name)" : "Renamed the folder") {
            if let id = draft.id { return try $0.renameFolder(folderId: id, name: draft.name) }
            return try $0.addFolder(name: draft.name, meetingId: draft.meeting)
        }
        if let meeting = meetings.first(where: { $0.id == draft.meeting }), let folder = folders.first(where: { $0.id == meeting.folderId })
        {
            offerRule(meeting, folder)
        }
    }

    func delete(_ folder: Folder) {
        act("Deleted the folder \(folder.name). Its meetings stay") { try $0.deleteFolder(folderId: folder.id) }
    }

    func set(_ tags: [String], on meeting: Meeting) { act("Changed the tags") { try $0.setTags(meetingId: meeting.id, tags: tags) } }

    /// Every tag in use, by name.
    var tags: [String] { Set(meetings.flatMap(\.tags)).sorted { $0.localizedStandardCompare($1) == .orderedAscending } }

    func star(_ line: String, _ on: Bool) {
        act(on ? "Starred a line" : "Removed a star") { on ? try $0.starLine(lineId: line) : try $0.unstarLine(lineId: line) }
    }

    // MARK: Calendar

    /// Turns the calendar on, once macOS allows it.
    func useCalendar() async {
        guard await CalendarReader.ask() else {
            message =
                "macOS doesn't let Kural see your calendars. Allow full access in System Settings, under Privacy & Security, Calendars."
            return
        }
        set(\.calendar, true)
        await lookAhead(now: true)
    }

    /// Opens the call and waits for it to start (CAL-3).
    func join(_ event: Upcoming) {
        guard live == nil else { return }
        soon = nil
        notNow.insert(event.id)
        guard let link = event.link else { return record(event: event) }
        NSWorkspace.shared.open(link)
        (joining, joinUntil) = (event, Date().addingTimeInterval(900))
    }

    func dismissSoon() {
        if let soon { notNow.insert(soon.id) }
        soon = nil
    }

    /// Reads the calendar once a minute.
    func lookAhead(now: Bool = false) async {
        let on = settings.calendar && settings.consentGiven
        if now || Date().timeIntervalSince(lookedAt) > 60 {
            lookedAt = Date()
            var new = on ? await Task.detached { CalendarReader.read() }.value : []
            #if DEBUG
                if let made = Demo.events { new = made }
            #endif
            if new != upcoming { withAnimation(Motion.smooth) { upcoming = new } }
        }
        let next = live == nil && joining == nil ? Upcoming.soon(Date(), upcoming, not: notNow) : nil
        if next != soon { soon = next }
    }

    // MARK: Lines and words

    /// Saves an edit, and offers a corrected word for the dictionary (DIC-5).
    func edit(_ line: Line, from before: String, to after: String) -> Bool {
        guard act("Edited a line", { try $0.editLine(lineId: line.id, text: after) }) else { return false }
        offer = changedWords(before: before, after: after)
        return true
    }

    func learn(_ word: WordChange) {
        act("Kural will write “\(word.to)” for “\(word.from)”") {
            try $0.learnTerm(term: word.to, misheard: word.from)
        }
    }

    // MARK: Files

    func export(_ meeting: Meeting, as format: ExportFormat) {
        guard let engine else { return }
        let panel = NSSavePanel()
        let ending =
            switch format {
            case .markdown: "md"
            case .text: "txt"
            case .srt: "srt"
            }
        panel.nameFieldStringValue = ((try? engine.exportName(meetingId: meeting.id)) ?? "Meeting") + "." + ending
        panel.isExtensionHidden = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        write(url) { try engine.exportMeeting(meetingId: meeting.id, format: format, letters: settings.letters) }
    }

    func chooseSound() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio, .movie]
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        if panel.runModal() == .OK { bringIn(panel.urls) }
    }

    func exportAll() {
        guard let engine, let folder = Self.pickFolder("Export Here") else { return }
        let letters = settings.letters
        Task {
            do {
                let count = try await Task.detached { try engine.exportAll(folder: folder.path, letters: letters) }.value
                message = count == 1 ? "Exported 1 transcript." : "Exported \(count) transcripts."
            } catch {
                message = describe(error)
            }
        }
    }

    /// No text, names or titles (PRD 13).
    func exportDiagnostics() {
        guard let engine else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Kural diagnostics.json"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        write(url) {
            var facts = try JSONSerialization.jsonObject(with: Data(try engine.diagnostics().utf8)) as? [String: Any] ?? [:]
            facts["system"] = "macOS " + ProcessInfo.processInfo.operatingSystemVersionString
            facts["speech_model"] = canTranscribe ? Models.speech : "missing"
            let data = try JSONSerialization.data(withJSONObject: facts, options: [.prettyPrinted, .sortedKeys])
            return String(decoding: data, as: UTF8.self)
        }
    }

    private func write(_ url: URL, _ text: () throws -> String) {
        do { try Data(text().utf8).write(to: url, options: .atomic) } catch { message = describe(error) }
    }

    static func pickFolder(_ button: String) -> URL? {
        let panel = NSOpenPanel()
        (panel.canChooseDirectories, panel.canChooseFiles, panel.canCreateDirectories) = (true, false, true)
        panel.prompt = button
        return panel.runModal() == .OK ? panel.url : nil
    }

    // MARK: Backups

    func chooseBackupFolder() {
        guard let folder = Self.pickFolder("Back Up Here") else { return }
        set(\.backupFolder, folder.path)
        Task { await backUp() }
    }

    /// Returns true if it worked.
    @discardableResult
    func backUp() async -> Bool {
        guard let engine else { return false }
        do {
            try await Task.detached { try engine.backUpNow() }.value
            return true
        } catch {
            message = describe(error)
            return false
        }
    }

    func restoreBackup(_ path: String) async {
        guard let engine else { return }
        do {
            try await Task.detached { try engine.restoreBackup(path: path) }.value
            (open, undoable, offer) = (nil, nil, nil)
            page = .meetings
            message = "The backup is restored. What was here before is kept for 30 days, as “Before restore” in Kural's own folder."
        } catch {
            message = describe(error)
        }
        refresh()
    }

    // MARK: Calls

    /// Puts Kural's own window at the right edge, so the call stays in sight.
    func openBesideCall() {
        showWindow()
        guard let window = NSApp.windows.first(where: { $0.identifier?.rawValue.hasPrefix("main") == true }),
            let space = (window.screen ?? NSScreen.main)?.visibleFrame
        else { return }
        let width = min(space.width, max(window.minSize.width, 740, space.width * 0.42))
        window.setFrame(
            CGRect(x: space.maxX - width, y: space.minY, width: width, height: space.height), display: true, animate: !Motion.still)
    }

    func neverAsk(_ app: CallApp) {
        set(\.neverAsk, settings.neverAsk.filter { $0 != app.id } + [app.id])
        answerCard(false)
    }

    /// Looks for calls that begin and end.
    func watchCalls() async {
        let memory = MemoryWatch()
        while !Task.isCancelled {
            let looking = live != nil || settings.consentGiven && (settings.detectCalls || joining != nil)
            var apps = looking ? await Task.detached { CallApps.inCall() }.value : []
            #if DEBUG
                if !Demo.steps.isEmpty { apps = Demo.demoCalls }
            #endif
            step(apps)
            await lookForApps()
            await nameCall()
            dictation.lookAgain()
            await lookAhead()
            tellIsland()
            engine?.goEasy(
                struggling: ProcessInfo.processInfo.thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue || memory.low)
            try? await Task.sleep(for: .seconds(card == nil && live == nil ? 3 : 1))
        }
    }

    /// Uses the call window's title until the user gives another one.
    private func nameCall() async {
        guard let now = live, now.title == Self.untitled, CallTitle.allowed, case .app(let app) = now.using,
            let title = await Task.detached(operation: { CallTitle.read(app) }).value, live?.id == now.id
        else { return }
        _ = try? engine?.renameMeeting(meetingId: now.id, title: title)
        refresh()
    }
}

/// Knows when macOS is short of memory.
@MainActor
private final class MemoryWatch {
    private(set) var low = false
    private let source = DispatchSource.makeMemoryPressureSource(eventMask: [.normal, .warning, .critical], queue: .main)

    init() {
        source.setEventHandler { [weak self] in
            MainActor.assumeIsolated { if let self { self.low = !self.source.data.contains(.normal) } }
        }
        source.activate()
    }

    deinit { source.cancel() }
}
