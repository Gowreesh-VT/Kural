import AVFoundation
import Testing

@testable import Capture
@testable import Kural
@testable import KuralEngine

private let zoom = CallApp(id: "us.zoom.xos", name: "Zoom", folder: "/Zoom")
private let chrome = CallApp(id: "com.google.Chrome", name: "Chrome", folder: "/Chrome")
private let start = Date(timeIntervalSince1970: 0)

/// Steps the watch once a second.
private struct Clock {
    var watch = CallWatch()
    var at = 0
    var seen = CallWatch.Seen(now: start)
    var last: CallWatch.Action?

    mutating func run(_ seconds: Int, _ apps: [CallApp], recording: Source? = nil, call: Bool = false, mic: Bool = false) {
        last = nil
        for _ in 0..<seconds {
            at += 1
            seen.now = start.addingTimeInterval(Double(at))
            seen.inCall = apps
            seen.recording = recording
            if call { seen.heardCall = seen.now }
            if call || mic { seen.heardAny = seen.now }
            if let action = watch.step(seen) { last = action }
        }
    }
}

@Test func offersToRecordOncePerCall() {
    var clock = Clock()
    clock.run(1, [zoom])
    #expect(clock.watch.card == nil)  // It may only be testing the microphone.
    clock.run(4, [zoom])
    #expect(clock.watch.card == .record(zoom) && clock.last == nil)
    clock.watch.dismiss()
    clock.run(60, [zoom])
    #expect(clock.watch.card == nil)
    clock.run(2, [])  // A short break is still the same call.
    clock.run(20, [zoom])
    #expect(clock.watch.card == nil)
    clock.run(10, [])
    clock.run(5, [zoom])
    #expect(clock.watch.card == .record(zoom))
    clock.run(1, [])
    #expect(clock.watch.card == nil)
}

@Test func neverOffersWhatTheUserTurnedOff() {
    var clock = Clock()
    clock.seen.neverAsk = [zoom.id]
    clock.run(10, [zoom])
    #expect(clock.watch.card == nil)
    clock.run(5, [zoom, chrome])
    #expect(clock.watch.card == .record(chrome))
    clock.seen.detect = false
    clock.run(1, [zoom, chrome])
    #expect(clock.watch.card == nil)
}

@Test func startsByItselfOnlyAfterTheCountdown() {
    var clock = Clock()
    clock.seen.autoStart = true
    clock.run(5, [zoom])
    guard case .starting(zoom, _) = clock.watch.card else { return #expect(Bool(false)) }
    #expect(clock.last == nil)
    var cancelled = clock
    clock.run(10, [zoom])
    #expect(clock.last == .record(zoom))
    cancelled.watch.dismiss()
    cancelled.run(60, [zoom])
    #expect(cancelled.last == nil && cancelled.watch.card == nil)
}

@Test func stopsAfterTheCallEnds() {
    var clock = Clock()
    clock.run(30, [zoom], recording: .app(zoom), call: true)
    clock.run(4, [], recording: .app(zoom))
    #expect(clock.watch.card == nil)
    clock.run(4, [], recording: .app(zoom))
    guard case .stopping(let until?) = clock.watch.card else { return #expect(Bool(false)) }
    #expect(until > clock.seen.now)
    #expect(clock.last == nil)
    var kept = clock
    clock.run(15, [], recording: .app(zoom))
    #expect(clock.last == .stop)
    kept.watch.dismiss()
    kept.run(60, [], recording: .app(zoom))
    #expect(kept.last == nil && kept.watch.card == nil)
}

/// Some apps let go of the microphone when the user mutes.
@Test func doesNotStopWhileOthersAreTalking() {
    var clock = Clock()
    clock.run(30, [zoom], recording: .app(zoom), call: true)
    clock.run(120, [], recording: .app(zoom), call: true)
    #expect(clock.last == nil && clock.watch.card == .stopping(until: nil))
    clock.run(1, [zoom], recording: .app(zoom), call: true)
    #expect(clock.watch.card == nil)
}

@Test func onlyTheRecordedCallCounts() {
    var clock = Clock()
    clock.run(30, [chrome], recording: .app(zoom))
    clock.run(60, [], recording: .app(zoom))
    #expect(clock.watch.card == nil && clock.last == nil)
    clock.run(30, [zoom], recording: .everything)
    clock.run(10, [], recording: .everything)
    #expect(clock.watch.card != nil)
    var room = Clock()
    room.run(30, [zoom], recording: .nothing)
    room.run(60, [], recording: .nothing)
    #expect(room.watch.card == nil && room.last == nil)
}

@Test func asksAfterTenQuietMinutes() {
    var clock = Clock()
    clock.run(5, [zoom], recording: .app(zoom), mic: true)
    clock.run(590, [zoom], recording: .app(zoom))
    #expect(clock.watch.card == nil)
    clock.run(20, [zoom], recording: .app(zoom))
    #expect(clock.watch.card == .quiet && clock.last == nil)
    clock.watch.dismiss()
    clock.run(300, [zoom], recording: .app(zoom))
    #expect(clock.watch.card == nil)
    clock.run(310, [zoom], recording: .app(zoom))
    #expect(clock.watch.card == .quiet)
    clock.run(1, [zoom], recording: .app(zoom), mic: true)
    #expect(clock.watch.card == nil)
}

@Test func doesNotOfferTheCallThatWasJustRecorded() {
    var clock = Clock()
    clock.run(30, [zoom], recording: .app(zoom), call: true)
    clock.run(30, [zoom])
    #expect(clock.watch.card == nil)
}

@Test func callWindowsBecomeTitles() {
    #expect(CallTitle.clean("Meet - Project sync - Google Chrome", browser: true) == "Project sync")
    #expect(
        CallTitle.clean("Meet – Project sync – Camera and microphone recording - Google Chrome – Work", browser: true) == "Project sync")
    #expect(CallTitle.clean("Meet - abc-defg-hij - Google Chrome", browser: true) == nil)
    #expect(CallTitle.clean("Inbox (3) - Google Chrome", browser: true) == nil)
    #expect(CallTitle.clean("Weekly review | Microsoft Teams", browser: false) == "Weekly review")
    #expect(CallTitle.clean("Chat | Anu | Microsoft Teams", browser: false) == nil)
    #expect(CallTitle.clean("Zoom Meeting", browser: false) == nil)
    #expect(CallTitle.clean("WhatsApp", browser: false) == nil)
}

@Test func marksFoundTextAndUnclearWords() {
    func parts(_ text: String, _ unclear: [UInt32], _ find: String) -> [(String, Bool, Bool)] {
        let marked = Mark.text(text, unclear: unclear, find: find)
        return marked.runs.map {
            (String(marked[$0.range].characters), $0.foregroundColor != nil, $0.backgroundColor != nil)
        }
    }
    let one = parts("Share the Screen now", [1], "screen")
    #expect(one.map(\.0) == ["Share ", "the", " ", "Screen", " now"])
    #expect(one.map(\.1) == [false, true, false, false, false])
    #expect(one.map(\.2) == [false, false, false, true, false])
    let two = parts("பண்றேன் பண்ணு", [], "பண்")
    #expect(two.filter(\.2).count == 2)
    #expect(parts("a", [7], "").count == 1)
}

@Test func peopleFitOnOneLine() {
    func meeting(_ people: [String], _ unnamed: UInt32) -> Meeting {
        Meeting(
            id: "", title: "", sourceApp: nil, mode: nil, startedAt: 0, endedAt: nil, durationMs: 0, state: .ready, errorCode: nil,
            deletedAt: nil, hasAudio: true, people: people, unnamed: unnamed, folderId: nil, tags: [], invited: [], lostEdits: 0)
    }
    #expect(meeting(["You", "Anu"], 0).shownPeople == "You, Anu")
    #expect(meeting(["You", "Anu", "Bala", "Chitra"], 0).shownPeople == "You, Anu, +2")
    #expect(meeting([], 0).shownPeople == nil)
}

@Test func offersToSwitchWhenAnotherCallStarts() {
    var clock = Clock()
    clock.run(30, [zoom], recording: .app(zoom), call: true)
    #expect(clock.watch.card == nil)
    clock.run(2, [zoom, chrome], recording: .app(zoom), call: true)
    #expect(clock.watch.card == nil)
    clock.run(4, [zoom, chrome], recording: .app(zoom), call: true)
    #expect(clock.watch.card == .switching(chrome))
    var no = clock
    no.watch.dismiss()
    no.run(60, [zoom, chrome], recording: .app(zoom), call: true)
    #expect(no.watch.card == nil)
    clock.run(1, [zoom], recording: .app(zoom), call: true)
    #expect(clock.watch.card == nil)
    // An app that already had the microphone isn't a new call.
    var both = Clock()
    both.run(30, [zoom, chrome], recording: .app(zoom), call: true)
    #expect(both.watch.card == nil)
}

@Test func theNextCallIsStillOfferedAfterTheFirstOneStops() {
    var clock = Clock()
    clock.run(10, [zoom], recording: .app(zoom), call: true)
    clock.run(8, [], recording: .app(zoom))
    clock.run(20, [chrome], recording: .app(zoom))
    #expect(clock.last == .stop)
    clock.run(4, [chrome])
    #expect(clock.watch.card == .record(chrome))
}

@Test func asksToStopOfferingAfterThreeUnansweredOffers() {
    var offers = Offers()
    let asks = [zoom, zoom, chrome, zoom].map { offers.unanswered($0.id) }
    #expect(asks == [false, false, false, true])
    offers.forget(zoom.id)
    let again = offers.unanswered(zoom.id)
    #expect(!again)
}

@Test func aRecordingThatStoppedByItselfCanGoOn() {
    var now = Pill.Facts(followed: .init(id: "m", state: .processing), stopped: .init(id: "m", slept: false))
    #expect(Pill(now) == .stopped(.init(id: "m", slept: false)))
    now.doubt = .short
    #expect(Pill(now) == .discard(.short))
    now.recording = true
    #expect(Pill(now) == .recording)
    now = .init(tired: zoom)
    #expect(Pill(now) == .tired(zoom))
}

@Test func onlyARepeatedTitleIsWorthAFolderRule() {
    func worth(_ title: String, _ others: [String], _ rules: [String] = []) -> Bool {
        FolderRule.isWorth(title, among: others + [title], rules: rules)
    }
    #expect(worth("Standup", ["standup ", "Other"]))
    #expect(!worth("Standup", ["Other"]))
    #expect(!worth("Standup", ["Standup"], ["STANDUP"]))
    #expect(!worth("Untitled meeting", ["Untitled meeting"]))
    #expect(!worth("In-person meeting", ["In-person meeting"]))
}

@Test func readsASoundFileAsSixteenKilohertz() async throws {
    let url = FileManager.default.temporaryDirectory.appending(path: "\(UUID()).wav")
    defer { try? FileManager.default.removeItem(at: url) }
    let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 2)!
    do {
        let file = try AVAudioFile(forWriting: url, settings: format.settings)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 88_200)!
        buffer.frameLength = 88_200
        for i in 0..<88_200 { for c in 0..<2 { buffer.floatChannelData![c][i] = 0.5 * sin(Float(i) * 0.05) } }
        try file.write(from: buffer)
    }
    var sound: [Int16] = []
    try await SoundFile.read(url) { sound += $0 }
    #expect(abs(sound.count - 32_000) < 200)
    #expect((sound.max() ?? 0) > 12_000)
    let text = FileManager.default.temporaryDirectory.appending(path: "\(UUID()).mp3")
    try Data("no sound".utf8).write(to: text)
    defer { try? FileManager.default.removeItem(at: text) }
    await #expect(throws: (any Swift.Error).self) { try await SoundFile.read(text) { _ in } }
}
