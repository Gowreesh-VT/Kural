import AVFoundation
import AppKit
import Capture
import KuralEngine
import Observation
import SwiftUI

/// The recording that is going on.
struct Live: Equatable {
    let id: String
    var title: String
    var paused = false
    /// What is really being recorded besides the microphone.
    var using: Source
    /// What the user or Kural chose. It may have made no sound yet, and then `using` is everything.
    var asked: Source
    /// Recorded before `since`.
    var before: TimeInterval = 0
    var since = Date()

    func elapsed(at now: Date) -> TimeInterval { before + (paused ? 0 : max(0, now.timeIntervalSince(since))) }
}

/// Something the user should know about the recording. `fix` opens a page of System Settings.
struct Notice: Equatable, Identifiable {
    enum Kind: String { case mic, call, disk, time }
    let kind: Kind
    let text: String
    var serious = true
    var fix: SettingsPage?
    var id: Kind { kind }
}

/// A change that can still be taken back.
struct Undoable: Equatable {
    let id: Int64
    let text: String
    /// Offered beside "Undo".
    var rule: FolderRule?
}

@MainActor @Observable
final class AppModel {
    static let shared = AppModel()

    private(set) var engine: Engine?
    @ObservationIgnored private(set) lazy var dictation = Dictation(self)
    private(set) var meetings: [Meeting] = []
    private(set) var live: Live? { didSet { link?.status = .init(live) } }
    private(set) var levels: [Track: Float] = [:]
    private(set) var notices: [Notice] = []
    /// Share of the sound transcribed, for meetings being processed.
    private(set) var progress: [String: Float] = [:]
    private(set) var settings = KuralEngine.Settings(
        maxHours: 2, consentGiven: false, letters: .tamil, shortcut: "Alt+M", keepAudioDays: 0, backupFolder: nil,
        backupAudio: false, showUnclear: true, detectCalls: true, autoStart: false, neverAsk: [],
        calendar: false, starShortcut: "Alt+S")
    /// Everyone Kural knows, the user first.
    private(set) var people: [Person] = []
    private(set) var folders: [Folder] = []
    /// The folder and the tag that the Meetings page shows.
    var shownFolder: String?
    /// Only what this person said is searched.
    var who: String?
    var tag: String?
    /// A folder being made or renamed.
    var folderDraft: FolderDraft?
    /// Meetings in the calendar, today and tomorrow.
    var upcoming: [Upcoming] = []
    /// The one about to start, for the pill.
    var soon: Upcoming?
    /// The user joined this one, and Kural records it as soon as the call starts.
    var joining: Upcoming?
    /// Stars set in this recording.
    private(set) var stars = 0
    /// The last thing the user changed, for a while.
    var undoable: Undoable?
    /// A corrected word to add to the dictionary.
    var offer: WordChange?
    /// Learning the user's own voice.
    private(set) var sampling = false
    var page = Page.meetings
    /// What the user is searching for in all meetings.
    var query = ""
    /// The line to show when the meeting opens.
    var goTo: String?
    /// What the small card about a call says.
    private(set) var card: CallWatch.Card?
    /// Counts up when a transcript may have changed.
    private(set) var changes = 0
    private(set) var busy = false
    var canTranscribe = false
    /// Shown as an alert.
    var message: String?
    /// The meeting on screen.
    var open: String? { didSet { if open != nil, open == followed { followed = nil } } }
    /// The meeting that just ended, if it may not be worth keeping. Kept if there is no answer.
    /// Kural stopped this recording by itself, a moment ago.
    private(set) var stopped: Pill.Stopped?
    @ObservationIgnored private var stoppedFrom: Source?
    @ObservationIgnored private var finishTask: Task<Bool, Never>?
    /// Kural asks whether to go on offering this app.
    private(set) var tired: CallApp?
    /// The file being brought in.
    var importing: String?
    @ObservationIgnored private var offers =
        (UserDefaults.standard.data(forKey: "offers")).flatMap {
            try? JSONDecoder().decode(Offers.self, from: $0)
        } ?? Offers()
    {
        didSet { UserDefaults.standard.set(try? JSONEncoder().encode(offers), forKey: "offers") }
    }
    @ObservationIgnored private var wokeAt = Date.distantPast
    private(set) var doubtful: (meeting: Meeting, why: Doubt)?
    /// The meeting whose words are counted once its transcript is ready.
    @ObservationIgnored private var counting: String?
    /// The meeting that just ended, until its transcript has been offered.
    private(set) var followed: String?
    /// The last few seconds of sound, for the moving picture of it.
    private(set) var wave = AppModel.flat
    /// Apps that could be recorded instead.
    private(set) var callApps: [CallApp] = []
    /// Kural is the app being used, so it can speak in its own window.
    private(set) var inFront = false
    /// Kural may use the microphone, as far as macOS has been asked.
    private(set) var microphoneDenied = false
    var microphone: String? = UserDefaults.standard.string(forKey: "microphone") {
        didSet {
            UserDefaults.standard.set(microphone, forKey: "microphone")
            input.change(microphone: microphone)
        }
    }

    /// Opens the main window again after the user has closed it.
    @ObservationIgnored var openWindow: () -> Void = {}
    @ObservationIgnored private lazy var input: SoundInput = makeInput()
    @ObservationIgnored private let shortcut = Shortcut(1)
    @ObservationIgnored private let starShortcut = Shortcut(2)
    private(set) var hidesFromDock = UserDefaults.standard.bool(forKey: "hidesFromDock")
    /// Offers go to notifications, which Dynamic Island apps show.
    private(set) var usesIsland = UserDefaults.standard.bool(forKey: "usesIsland")
    /// The owner's own island app is showing the recording.
    private(set) var islandIsThere = false
    @ObservationIgnored private var link: IslandLink?
    /// The offer nobody answered there.
    private var unanswered: String?
    @ObservationIgnored private var told: Island.Alert?
    @ObservationIgnored private var before: NSRunningApplication?
    @ObservationIgnored private lazy var island = IslandSender { AppModel.shared.clickedIsland($0, $1) }
    @ObservationIgnored var joinUntil = Date.distantPast
    @ObservationIgnored var notNow: Set<String> = []
    @ObservationIgnored var lookedAt = Date.distantPast
    @ObservationIgnored private var pillPanel: PillPanel?
    @ObservationIgnored private var watch = CallWatch()
    @ObservationIgnored private var heardCall: Date?
    @ObservationIgnored private var heardAny: Date?
    @ObservationIgnored private var awake: NSObjectProtocol?
    @ObservationIgnored private var checking: Task<Void, Never>?

    let folder: URL = {
        #if DEBUG
            if let test = ProcessInfo.processInfo.environment["KURAL_DATA"] { return URL(filePath: test) }
        #endif
        return URL.applicationSupportDirectory.appending(path: "Kural")
    }()

    func launched() {
        do {
            let helpers = Models.helpers(in: folder)
            canTranscribe = helpers != nil
            engine = try Engine.open(folder: folder.path, helpers: helpers, voiceLock: VoiceKey(), listener: Relay())
            settings = try engine?.settings() ?? settings
            refresh()
        } catch {
            message = describe(error)
        }
        useShortcut()
        dictation.useKeys()
        // Early, so that a click that opened Kural arrives.
        _ = island
        Theme.use()
        pillPanel = PillPanel(self)
        link = IslandLink(folder.appending(path: "island.sock")) {
            AppModel.shared.islandIsThere = $0
        } heard: {
            AppModel.shared.obey($0)
        }
        hideFromDock(hidesFromDock)
        watchFront()
        Task { await watchCalls() }
        let center = NSWorkspace.shared.notificationCenter
        center.addObserver(forName: NSWorkspace.willSleepNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { AppModel.shared.slept() }
        }
        center.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { AppModel.shared.woke() }
        }
        #if DEBUG
            Demo.run(self)
        #endif
    }

    static let flat = [VoiceMap.Share](repeating: .init(), count: 12)

    private var facts: Pill.Facts {
        let meeting = followed.flatMap { id in meetings.first { $0.id == id } }
        return Pill.Facts(
            card: card, recording: live != nil, message: inFront ? nil : message, doubt: doubtful?.why,
            followed: meeting.map { .init(id: $0.id, state: $0.state) }, soon: soon, stopped: stopped, tired: tired,
            dictating: dictation.state != .off)
    }

    /// What the Dynamic Island should show now.
    private var islandAlert: Island.Alert? { usesIsland && !inFront ? Island.alert(facts) : nil }

    /// Empty while a notification makes the same offer.
    var pill: Pill {
        if dictation.state != .off { return .dictating }
        if let alert = islandAlert, alert.id != unanswered { return .hidden }
        return Pill.shown(facts, island: islandIsThere)
    }

    /// Turns the notifications on, once macOS allows them.
    func useIsland(_ on: Bool) async {
        if on, await !island.ask() {
            message = "macOS doesn't let Kural send notifications. Allow them in System Settings, under Notifications, Kural."
            return
        }
        usesIsland = on
        UserDefaults.standard.set(on, forKey: "usesIsland")
        tellIsland()
    }

    /// Sends the current offer once. If nobody answers, or a Focus hides it, the pill takes over.
    func tellIsland() {
        let new = islandAlert
        guard new != told else { return }
        // An offer that is over must not stay behind. A finished transcript may.
        if let told, [.call, .soon].contains(told.kind) { island.remove(told) }
        (told, unanswered) = (new, nil)
        guard let new else { return }
        let front = NSWorkspace.shared.frontmostApplication
        if front != .current { before = front }
        Task {
            if await island.send(new) { try? await Task.sleep(for: .seconds(8)) }
            if told == new { unanswered = new.id }
        }
    }

    private func clickedIsland(_ kind: Island.Alert.Kind, _ about: String) {
        switch kind {
        case .call:
            guard live == nil, case .record(let app) = card, app.id == about else { return }
            answerCard(true)
            // The click brought Kural forward, but the user is in a call.
            before?.activate()
        case .soon:
            guard live == nil, let event = upcoming.first(where: { $0.id == about }) else { return }
            join(event)
        case .ready, .failed: if meetings.contains(where: { $0.id == about }) { openFollowed(about) }
        }
    }

    private func obey(_ command: IslandLink.Command) {
        switch command {
        case .record: record()
        case .stop: if live != nil { stop() }
        case .pause: pauseOrResume()
        case .star: star()
        }
    }

    /// Kural stays in the menu bar.
    func hideFromDock(_ hide: Bool) {
        hidesFromDock = hide
        UserDefaults.standard.set(hide, forKey: "hidesFromDock")
        guard NSApp.setActivationPolicy(hide ? .accessory : .regular) else { return }
        // Changing it puts the window behind the others.
        if inFront { NSApp.activate() }
    }

    func showWindow() {
        openWindow()
        NSApp.activate()
    }

    func openFollowed(_ id: String) {
        open = id
        followed = nil
        showWindow()
    }

    private func watchFront() {
        func look(_ active: Bool) {
            inFront = active
            microphoneDenied = [.denied, .restricted].contains(AVCaptureDevice.authorizationStatus(for: .audio))
        }
        look(NSApp.isActive)
        for (name, active) in [(NSApplication.didBecomeActiveNotification, true), (NSApplication.didResignActiveNotification, false)] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { look(active) }
            }
        }
    }

    /// Offers the transcript of a meeting that just ended, without getting in the way.
    private func follow(_ meeting: Meeting) {
        followed = meeting.id
        leaveSoon()
    }

    private func leaveSoon() {
        guard let id = followed, let state = meetings.first(where: { $0.id == id })?.state, [.ready, .failed].contains(state) else {
            return
        }
        Task {
            try? await Task.sleep(for: .seconds(12))
            if followed == id { followed = nil }
        }
    }

    func refresh() {
        let new = (try? engine?.listMeetings()) ?? []
        if new != meetings { withAnimation(Motion.smooth) { meetings = new } }
        people = (try? engine?.listPeople()) ?? []
        folders = (try? engine?.listFolders()) ?? []
        if let shownFolder, !folders.contains(where: { $0.id == shownFolder }) { self.shownFolder = nil }
        if let tag, !meetings.contains(where: { $0.tags.contains(tag) }) { self.tag = nil }
        if let id = live?.id, let title = meetings.first(where: { $0.id == id })?.title, title != live?.title { live?.title = title }
        changes += 1
    }

    func save(_ new: KuralEngine.Settings) {
        guard new.shortcut != new.starShortcut || new.shortcut.isEmpty, ![new.shortcut, new.starShortcut].contains(dictation.keys) else {
            return message = "Two shortcuts can't use the same keys."
        }
        do {
            try engine?.saveSettings(settings: new)
            settings = new
            useShortcut()
        } catch {
            message = describe(error)
        }
    }

    private func useShortcut() {
        if !shortcut.use(settings.shortcut, { AppModel.shared.toggle() }) {
            message = "Another app already uses \(Shortcut.show(settings.shortcut)). Choose a different shortcut in Settings."
        }
        useStarShortcut()
    }

    /// Only during a recording, so that the key stays free for other apps.
    private func useStarShortcut() {
        guard live != nil else { return starShortcut.stop() }
        _ = starShortcut.use(settings.starShortcut) { AppModel.shared.star() }
    }

    /// Stars what was just said (ORG-1).
    func star() {
        guard live != nil, let engine else { return }
        do {
            _ = try engine.starNow()
            stars += 1
        } catch { message = describe(error) }
    }

    // MARK: Changes

    /// Changes something, and offers to take it back.
    @discardableResult
    func act(_ text: String, _ action: (Engine) throws -> Int64) -> Bool {
        guard let engine else { return false }
        do {
            let new = Undoable(id: try action(engine), text: text)
            (undoable, offer) = (new, nil)
            Task {
                try? await Task.sleep(for: .seconds(20))
                if undoable?.id == new.id { (undoable, offer) = (nil, nil) }
            }
        } catch {
            message = describe(error)
            return false
        }
        refresh()
        return true
    }

    func undo() {
        guard let last = undoable else { return }
        (undoable, offer) = (nil, nil)
        do { try engine?.undo(change: last.id) } catch { message = "That can't be undone any more, because something changed since." }
        refresh()
    }

    func deleteVoice(_ person: Person) { forGood { try $0.deleteVoice(personId: person.id) } }
    func deletePerson(_ person: Person) { forGood { try $0.deletePerson(personId: person.id) } }

    func forGood(_ action: (Engine) throws -> Void) {
        (undoable, offer) = (nil, nil)
        tryTo(action)
    }

    /// Listens to the user for 10 seconds. Returns what went wrong, if anything.
    func sampleVoice() async -> String? {
        guard live == nil, !busy, let engine else { return "That isn't possible right now." }
        (busy, sampling) = (true, true)
        defer { (busy, sampling) = (false, false) }
        guard await allowedMicrophone() else { return "Kural isn't allowed to use the microphone." }
        let heard = Sample()
        let input = makeInput(heard.outlet)
        input.start(.nothing, microphone: microphone)
        try? await Task.sleep(for: .seconds(10))
        let audio = await Task.detached {
            input.stop()
            return heard.take()
        }.value
        do {
            try await Task.detached { try engine.saveMyVoice(audio: audio) }.value
            refresh()
            return nil
        } catch {
            return describe(error)
        }
    }

    // MARK: Recording

    func toggle() { live == nil ? record() : stop() }

    func record(inPerson: Bool = false, app: CallApp? = nil, event: Upcoming? = nil) {
        guard live == nil, !busy, let engine else { return }
        guard settings.consentGiven else {
            showWindow()
            return  // The window is showing the welcome screens.
        }
        busy = true
        Task {
            defer { busy = false }
            guard await allowedMicrophone() else {
                message = "Kural isn't allowed to use the microphone. Turn it on in System Settings, under Privacy & Security."
                return
            }
            let source: Source =
                if inPerson { .nothing } else if let app { .app(app) } else {
                    await Task.detached { CallApps.current().map(Source.app) ?? .everything }.value
                }
            let event = event ?? joining ?? Upcoming.during(Date(), upcoming)
            let title = event?.title ?? (inPerson ? Self.inPerson : Self.untitled)
            do {
                engine.setOutputRoute(route: OutputDevices.current().engineRoute)
                let id = try engine.startRecording(
                    options: StartOptions(title: title, sourceApp: source.appName, mode: source.mode))
                if let event { try? engine.saveInvited(meetingId: id, names: event.guests) }
                began(Live(id: id, title: title, using: source, asked: source), source)
            } catch {
                message = describe(error)
            }
        }
    }

    private func began(_ new: Live, _ source: Source) {
        live = new
        (levels, notices, heardCall, heardAny, wave, followed, doubtful, counting) = ([:], [], nil, nil, Self.flat, nil, nil, nil)
        (joining, soon, stars, stopped, tired) = (nil, nil, 0, nil, nil)
        if let now = Upcoming.during(Date(), upcoming) { notNow.insert(now.id) }
        useStarShortcut()
        awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleSystemSleepDisabled], reason: "Recording")
        input.start(source, microphone: microphone)
        refresh()
    }

    func change(_ source: Source) {
        live?.asked = source
        input.change(source)
    }

    func pauseOrResume() {
        guard var now = live, !busy, let engine else { return }
        do {
            if now.paused {
                try engine.resumeRecording(meetingId: now.id)
                (now.paused, now.since) = (false, Date())
                live = now
                input.start(now.asked, microphone: microphone)
            } else {
                input.stop()
                try engine.pauseRecording()
                (now.before, now.paused) = (now.elapsed(at: Date()), true)
                live = now
                (levels, notices) = ([:], [])
                checking?.cancel()
            }
        } catch {
            message = describe(error)
        }
        refresh()
    }

    /// Adds to a finished meeting (REC-12).
    /// Without `source`, it looks for the call.
    func addTo(_ meeting: Meeting, from source: Source? = nil) {
        guard live == nil, !busy, let engine else { return }
        busy = true
        Task {
            defer { busy = false }
            guard await allowedMicrophone() else { return }
            let source: Source =
                if let source { source } else if meeting.mode == .micOnly { .nothing } else {
                    await Task.detached { CallApps.current().map(Source.app) ?? .everything }.value
                }
            do {
                engine.setOutputRoute(route: OutputDevices.current().engineRoute)
                try engine.resumeRecording(meetingId: meeting.id)
                began(
                    Live(id: meeting.id, title: meeting.title, using: source, asked: source, before: Double(meeting.durationMs) / 1000),
                    source)
                if source.mode != meeting.mode { try engine.changeSource(sourceApp: source.appName, mode: source.mode) }
            } catch {
                message = describe(error)
            }
        }
    }

    func stop() { Task { await finish() } }

    /// Goes on with the recording that Kural stopped.
    func resume() {
        guard let id = stopped?.id, let meeting = meetings.first(where: { $0.id == id }) else { return }
        stopped = nil
        addTo(meeting, from: stoppedFrom)
    }

    func forgetStopped() { stopped = nil }

    @discardableResult
    func finish(byItself: Bool = false) async -> Bool {
        if let active = finishTask { return await active.value }
        guard let engine, live != nil, !busy else { return false }
        let task = Task<Bool, Never> { @MainActor in
            busy = true
            defer {
                busy = false
                finishTask = nil
            }
            stoppedFrom = live?.asked
            let input = input
            do {
                let meeting = try await Task.detached {
                    input.stop()
                    return try engine.stopRecording()
                }.value
                ended()
                if let why = Doubt(milliseconds: meeting.durationMs) {
                    doubt(meeting, why)
                } else {
                    counting = meeting.id
                    present(meeting)
                    if byItself { offerToGoOn(meeting) }
                }
                return true
            } catch {
                ended()
                message = describe(error)
                return false
            }
        }
        finishTask = task
        return await task.value
    }

    private func offerToGoOn(_ meeting: Meeting) {
        let new = Pill.Stopped(id: meeting.id, slept: Date().timeIntervalSince(wokeAt) < 180)
        stopped = new
        Task {
            try? await Task.sleep(for: .seconds(20))
            if stopped == new { stopped = nil }
        }
    }

    private func ended() {
        live = nil
        useStarShortcut()
        (levels, notices) = ([:], [])
        checking?.cancel()
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
        refresh()
    }

    /// Keeps the list of apps to record from fresh during a call.
    func lookForApps() async {
        guard live != nil else { return }
        let new = await Task.detached { CallApps.open() }.value
        if new != callApps { callApps = new }
    }

    func step(_ apps: [CallApp]) {
        guard !busy else { return }
        let action = watch.step(
            CallWatch.Seen(
                now: Date(), inCall: apps, recording: live?.asked, paused: live?.paused ?? false, heardCall: heardCall, heardAny: heardAny,
                detect: settings.consentGiven && (settings.detectCalls || joining != nil), autoStart: settings.autoStart,
                neverAsk: joining == nil ? Set(settings.neverAsk) : []))
        if joining != nil, live == nil {
            switch watch.card {
            case .record(let app), .starting(let app, _):
                watch.dismiss()
                record(app: app)
            default: if Date() > joinUntil { joining = nil }
            }
        }
        showCard()
        switch action {
        case .record(let app): record(app: app)
        case .stop: Task { await finish(byItself: true) }
        case nil: break
        }
    }

    /// The user's answer to the card.
    func answerCard(_ yes: Bool) {
        let asked = card
        watch.dismiss()
        showCard()
        guard yes else { return }
        switch asked {
        case .record(let app), .starting(let app, _): record(app: app)
        case .stopping, .quiet: stop()
        case .switching(let app):
            Task {
                guard await finish() else { return }
                record(app: app)
            }
        case nil: break
        }
    }

    /// Stops or goes on offering an app whose offers are never taken (DET-9).
    func answerTired(stop: Bool) {
        guard let app = tired else { return }
        tired = nil
        offers.forget(app.id)
        if stop { set(\.neverAsk, settings.neverAsk.filter { $0 != app.id } + [app.id]) }
    }

    private func gone(_ app: CallApp) {
        // It was taken when a recording is beginning.
        Task {
            try? await Task.sleep(for: .seconds(2))
            guard live == nil, !busy else { return offers.forget(app.id) }
            guard !settings.neverAsk.contains(app.id), offers.unanswered(app.id) else { return }
            tired = app
            try? await Task.sleep(for: .seconds(15))
            if tired == app { answerTired(stop: false) }
        }
    }

    private func showCard() {
        guard card != watch.card else { return }
        if case .record(let app) = card { gone(app) }
        card = watch.card
        tellIsland()
    }

    /// Brings in sound files, one after another (IMP-1).
    func bringIn(_ files: [URL]) {
        guard live == nil, !busy, let engine, settings.consentGiven else { return }
        busy = true
        Task {
            defer { (busy, importing) = (false, nil) }
            for file in files {
                let title = file.deletingPathExtension().lastPathComponent
                withAnimation(Motion.smooth) { importing = title }
                do {
                    let meeting = try await Task.detached { try await Self.bringIn(file, title, engine) }.value
                    refresh()
                    if files.count == 1 { open = meeting.id }
                } catch {
                    refresh()
                    message = "Kural couldn't read the sound in “\(file.lastPathComponent)”."
                }
            }
        }
    }

    nonisolated private static func bringIn(_ file: URL, _ title: String, _ engine: Engine) async throws -> Meeting {
        let date = await SoundFile.date(file)
        var id: String?
        do {
            var (rest, sent): ([Int16], Int) = ([], 0)
            func send(_ count: Int) throws {
                if id == nil { id = try engine.startImport(title: title, startedAt: Int64(date.timeIntervalSince1970 * 1000)) }
                sent += count
                engine.pushAudio(track: .mic, capturedEndMs: Double(sent) / 16, audio: Array(rest.prefix(count)))
                rest.removeFirst(count)
            }
            var problem: (any Swift.Error)?
            try await SoundFile.read(file) { new in
                rest += new
                do { while problem == nil, rest.count >= 1600 { try send(1600) } } catch { problem = error }
            }
            if let problem { throw problem }
            if !rest.isEmpty { try send(rest.count) }
            guard id != nil else { throw SoundFile.Unreadable() }
            return try engine.stopRecording()
        } catch {
            // Half a file isn't kept.
            if let id {
                _ = try? engine.stopRecording()
                try? engine.deleteMeetingNow(meetingId: id)
            }
            throw error
        }
    }

    private func present(_ meeting: Meeting) {
        if inFront { open = meeting.id } else { follow(meeting) }
    }

    private func doubt(_ meeting: Meeting, _ why: Doubt) {
        doubtful = (meeting, why)
        Task {
            try? await Task.sleep(for: .seconds(15))
            if doubtful?.meeting.id == meeting.id { doubtful = nil }
        }
    }

    /// Asks about a transcript with hardly any words.
    private func count(_ id: String) {
        guard id == counting else { return }
        counting = nil
        guard live == nil, let meeting = meetings.first(where: { $0.id == id }),
            let lines = try? engine?.transcript(meetingId: id, letters: settings.letters),
            let why = Doubt(texts: lines.map(\.text), failed: lines.contains(where: \.failed))
        else { return }
        if followed == id { followed = nil }
        doubt(meeting, why)
    }

    func keepDoubtful() {
        guard let (meeting, why) = doubtful else { return }
        doubtful = nil
        if why == .short { present(meeting) }
    }

    /// A slip of a few seconds goes for good. Anything longer goes to Trash.
    func discardDoubtful() {
        guard let (meeting, _) = doubtful else { return }
        doubtful = nil
        guard meeting.durationMs < 10_000 else { return delete(meeting) }
        do { try engine?.discardShortRecording(meetingId: meeting.id) } catch { message = describe(error) }
        refresh()
    }

    func retry(_ meeting: Meeting) {
        do { try engine?.retryMeeting(meetingId: meeting.id) } catch { message = describe(error) }
        refresh()
    }

    private func slept() {
        guard live?.paused == false else { return }
        for track in [Track.mic, .system] { engine?.trackInterrupted(track: track, reason: "sleep") }
    }

    private func woke() {
        wokeAt = Date()
        guard live?.paused == false else { return }
        for track in [Track.mic, .system] { input.restart(track, reason: "sleep") }
    }

    func allowedMicrophone() async -> Bool {
        #if DEBUG
            if ProcessInfo.processInfo.environment["KURAL_DEMO_SOUND"] != nil { return true }
        #endif
        return await AVCaptureDevice.requestAccess(for: .audio)
    }

    // MARK: What the engine and the devices say

    fileprivate func heard(_ event: Event) {
        switch event {
        case .audioLevel(let level):
            guard live?.paused == false else { return }
            levels[level.track] = level.rmsDbfs
            if level.track == .mic {
                func height(_ track: Track) -> Double { Double(max(0, min(1, ((levels[track] ?? -100) + 55) / 40))) }
                let now = VoiceMap.Share(you: height(.mic), others: height(.system))
                wave = wave.dropFirst() + [now]
                link?.sound(max(now.you, now.others))
            }
            if level.rmsDbfs > -50 {
                heardAny = Date()
                if level.track == .system { heardCall = Date() }
            }
        case .recordingState(let id, let state, let reason):
            guard let reason, live?.id == id, state != .recording, state != .paused else { return refresh() }
            // Kural stopped by itself. Keep busy until input.stop() completes so a new recording cannot race it.
            let input = input
            busy = true
            ended()
            open = id
            Task {
                await Task.detached { input.stop() }.value
                busy = false
            }
            message =
                switch reason {
                case "time_limit": "Kural stopped recording at your \(settings.maxHours)-hour limit. Everything is saved."
                case "disk_full": "Kural stopped recording because the disk is almost full. Everything so far is saved."
                default: "Kural stopped recording because it couldn't write to the disk. Everything so far is saved."
                }
        case .trackWarning(let track, let warning, let active): warn(track, warning, active)
        case .processingProgress(let id, let done): progress[id] = done
        case .meetingReady(let id), .meetingFailed(let id, _):
            progress[id] = nil
            refresh()
            count(id)
            if id == followed { leaveSoon() }
        case .voiceRemembered(let id, let saved):
            refresh()
            if !saved, let person = people.first(where: { $0.id == id }) {
                message =
                    "\(person.name) is named, but there wasn't enough clear speech to remember their voice. Try again from a meeting where they talk more."
            }
        }
    }

    private func put(_ kind: Notice.Kind, _ notice: Notice?) {
        notices.removeAll { $0.kind == kind }
        if let notice { notices.append(notice) }
    }

    private func warn(_ track: Track?, _ warning: Warning, _ active: Bool) {
        guard live != nil else { return }
        switch (warning, track) {
        case (.noSound, .system):
            checking?.cancel()
            if active { checkCall() } else { put(.call, nil) }
        case (.noSound, _):
            put(
                .mic,
                active
                    ? Notice(kind: .mic, text: "Your microphone is giving no sound. Is it muted or switched off?", fix: .microphone) : nil)
        case (.micTooQuiet, _):
            put(.mic, active ? Notice(kind: .mic, text: "Your microphone is almost silent. Try another one in Settings.") : nil)
        case (.clockWrong, let track):
            if active, let track { input.restart(track, reason: "device") }
        case (.diskLow, _): put(.disk, active ? Notice(kind: .disk, text: "Less than 2 GB is free on this Mac.") : nil)
        case (.timeLimitSoon, _):
            put(.time, active ? Notice(kind: .time, text: "Recording stops in 5 minutes, at your time limit.", serious: false) : nil)
        }
    }

    /// The call is all zeros. Is macOS blocking it, or is it just quiet (REC-9)?
    private func checkCall() {
        guard live?.using != .nothing else { return }
        checking = Task {
            var restarted = false
            while !Task.isCancelled {
                let works = await SystemSoundCheck.run(audible: false)
                guard !Task.isCancelled else { return }
                if works {
                    put(.call, Notice(kind: .call, text: "No sound from the call yet.", serious: false))
                } else {
                    put(.call, Notice(kind: .call, text: "Kural can't hear the call. Allow it to record system audio.", fix: .systemSound))
                    if !restarted { input.restart(.system, reason: "device") }
                    restarted = true
                }
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    private func using(_ source: Source) {
        guard live != nil, live?.using != source else { return }
        live?.using = source
        try? engine?.changeSource(sourceApp: source.appName, mode: source.mode)
    }

    private func broken(_ track: Track, _ code: String?) {
        guard live != nil else { return }
        let kind: Notice.Kind = track == .mic ? .mic : .call
        guard let code else {
            if notices.contains(where: { $0.kind == kind && $0.text.hasSuffix("Trying again…") }) { put(kind, nil) }
            return
        }
        let text =
            switch code {
            case "no_microphone": "No microphone is connected. Trying again…"
            case "microphone_failed": "The microphone won't start. Trying again…"
            default: "macOS won't give Kural the call's sound. Trying again…"
            }
        put(kind, Notice(kind: kind, text: text, fix: track == .mic ? .microphone : .systemSound))
    }

    private func makeInput() -> SoundInput {
        let engine = engine
        let outlet = Outlet(
            sound: { track, end, audio in engine?.pushAudio(track: track, capturedEndMs: end, audio: audio) },
            interrupted: { track, reason in engine?.trackInterrupted(track: track, reason: reason) },
            using: { source in Task { @MainActor in AppModel.shared.using(source) } },
            broken: { track, code in Task { @MainActor in AppModel.shared.broken(track, code) } },
            output: { kind in engine?.setOutputRoute(route: kind.engineRoute) })
        return makeInput(outlet)
    }

    func makeInput(_ outlet: Outlet) -> SoundInput {
        #if DEBUG
            if let sound = ProcessInfo.processInfo.environment["KURAL_DEMO_SOUND"] {
                return FileInput(URL(filePath: sound), outlet)
            }
        #endif
        return Recorder(outlet)
    }

    func describe(_ error: any Swift.Error) -> String {
        guard let error = error as? KuralEngine.Error else { return "Something went wrong: \(error.localizedDescription)" }
        return switch error {
        case .AlreadyOpen: "Kural is already open."
        case .AlreadyRecording: "A recording is already running."
        case .NewerDatabase: "These meetings were saved by a newer version of Kural. Update Kural to open them."
        case .File: "Kural couldn't read or write its files. Check that the disk isn't full."
        case .Database: "Kural couldn't use its meeting list. Restart Kural and try again."
        case .NoSuchPerson: "That speaker or person has changed. Try again."
        case .BadName: "Type a name of up to 100 letters."
        case .UnclearVoice: "Kural couldn't hear you clearly enough. Try again somewhere quieter, and keep talking."
        case .BadText: "Type some text, up to 10,000 letters."
        case .BackupFolder: "Kural can't find the backup folder. Connect its disk, or choose another folder."
        case .BadBackup: "Kural can't read that backup. Nothing was changed. Try another one."
        case .VoicesUnavailable: "Kural can't save voices right now. The voice model or the key in your Keychain isn't available."
        case .NotNow, .NotRecording, .NoSuchMeeting, .ConsentNeeded, .BadSetting: "That isn't possible right now."
        }
    }
}

/// Brings the engine's events to the main thread.
private final class Relay: Listener {
    func onEvent(event: Event) {
        Task { @MainActor in AppModel.shared.heard(event) }
    }
}

extension OutputKind {
    var engineRoute: OutputRoute {
        switch self {
        case .speakers: .speakers
        case .headphones: .headphones
        case .unknown: .unknown
        }
    }
}

extension Source {
    var appName: String? { if case .app(let app) = self { app.name } else { nil } }

    var mode: CaptureMode {
        switch self {
        case .app(let app): app.isBrowser ? .browser : .app
        case .everything: .all
        case .nothing: .micOnly
        }
    }
}

enum SettingsPage: String {
    case microphone = "Privacy_Microphone"
    case systemSound = "Privacy_AudioCapture"
    case calendars = "Privacy_Calendars"
    case accessibility = "Privacy_Accessibility"

    static func openAccounts() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.Internet-Accounts-Settings.extension") {
            NSWorkspace.shared.open(url)
        }
    }

    func open() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(rawValue)") { NSWorkspace.shared.open(url) }
    }
}
