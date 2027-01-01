#if DEBUG
    import AVFoundation
    import AppKit
    import Capture
    import KuralEngine
    import SwiftUI

    /// Works the app by itself. KURAL_DEMO holds steps such as "record:40" or "open:0,letters".
    @MainActor
    enum Demo {
        static let steps = ProcessInfo.processInfo.environment["KURAL_DEMO"]?.split(separator: ",").map(String.init) ?? []

        /// Opens "Who is this?". "who:Anu" also types the name.
        static let who = steps.first { $0.hasPrefix("who") }?.split(separator: ":").map(String.init)

        /// "find:word" and "edit" work on the next meeting that opens.
        static var find: String? { steps.first { $0.hasPrefix("find:") }.map { String($0.dropFirst(5)) } }

        /// A made-up call, for the card.
        static var demoCalls: [CallApp] = []

        /// Made-up meetings instead of the calendar.
        static var events: [Upcoming]?

        /// Shows the pill as if the pointer were over it.
        @Observable final class Pointer { var over = false }
        static let pointer = Pointer()

        private static var mainWindow: NSWindow? { NSApp.windows.first { $0.title == "Kural" && $0.styleMask.contains(.titled) } }

        private static func speak(_ thing: Any, _ depth: Int) {
            guard depth < 60, let element = thing as? NSObject else { return }
            func ask(_ name: String) -> Any? {
                element.responds(to: Selector(name)) ? element.perform(Selector(name))?.takeUnretainedValue() : nil
            }
            let words = ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"].compactMap { ask($0) as? String }
            let role = ask("accessibilityRole") as? String ?? "?"
            if words.contains(where: { !$0.isEmpty }) || role == "AXButton" {
                print(role, ask("accessibilitySubrole") as? String ?? "", words)
            }
            for child in ask("accessibilityChildren") as? [Any] ?? [] { speak(child, depth + 1) }
            fflush(stdout)
        }

        static func run(_ model: AppModel) {
            if steps.contains(where: { $0.hasPrefix("draw") }) { NSApp.appearance = NSAppearance(named: .aqua) }
            Task {
                for step in steps {
                    let parts = step.split(separator: ":")
                    let number = parts.count > 1 ? Int(parts[1]) ?? 0 : 0
                    switch parts[0] {
                    case "record":
                        model.record()
                        try? await Task.sleep(for: .seconds(number))
                        await model.finish()
                    case "start": model.record()
                    case "key":
                        // Sends a key to the main window without bringing it to the front.
                        let keys: [String: (UInt16, String)] = [
                            "down": (125, "\u{F701}"), "up": (126, "\u{F700}"), "return": (36, "\r"), "escape": (53, "\u{1B}"),
                        ]
                        guard let key = keys[String(parts[1])], let window = mainWindow,
                            let event = NSEvent.keyEvent(
                                with: .keyDown, location: .zero, modifierFlags: key.0 > 100 ? [.function, .numericPad] : [],
                                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                characters: key.1, charactersIgnoringModifiers: key.1, isARepeat: false, keyCode: key.0)
                        else { break }
                        window.sendEvent(event)
                        try? await Task.sleep(for: .milliseconds(300))
                    case "speak":
                        // What VoiceOver finds in Kural's windows.
                        for window in NSApp.windows where window.isVisible { speak(window, 0) }
                    case "stop": await model.finish()
                    case "hover": pointer.over = parts[1] == "on"
                    case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
                    case "light": NSApp.appearance = NSAppearance(named: .aqua)
                    case "say": model.message = String(parts[1])
                    case "size":
                        mainWindow?.setContentSize(NSSize(width: number, height: Int(parts[2]) ?? 600))
                    case "pause":
                        model.pauseOrResume()
                    case "open": model.open = model.meetings.indices.contains(number) ? model.meetings[number].id : nil
                    case "retry": if model.meetings.indices.contains(number) { model.retry(model.meetings[number]) }
                    case "wait": try? await Task.sleep(for: .seconds(number))
                    case "draw":
                        // Pictures of Kural's own windows, beside its data.
                        for (i, view) in NSApp.windows.compactMap(\.contentView).enumerated() where view.bounds.height > 100 {
                            let view = view.superview ?? view
                            guard let image = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
                            view.cacheDisplay(in: view.bounds, to: image)
                            try? image.representation(using: .png, properties: [:])?
                                .write(to: model.folder.appending(path: "\(parts[1])-\(i).png"))
                        }
                    case "dictate":
                        Paste.board = .withUniqueName()
                        model.dictation.start()
                        for _ in 0..<number {
                            try? await Task.sleep(for: .seconds(1))
                            print("live:", model.dictation.done, "|", model.dictation.open, model.pill == .dictating)
                        }
                    case "dictated":
                        model.dictation.stop()
                        let from = Date()
                        while [.ending, .tidying].contains(model.dictation.state) { try? await Task.sleep(for: .milliseconds(10)) }
                        print(
                            "ended in", Date().timeIntervalSince(from), model.dictation.state, model.dictation.last ?? "nothing",
                            "| spoken:", model.dictation.spoken ?? "same")
                        fflush(stdout)
                    case "sample": model.message = await model.sampleVoice()
                    case "page": model.go(Page.allCases.first { $0.rawValue.lowercased() == parts[1] } ?? .meetings)
                    case "calendar":
                        // Made-up meetings, the first one starting after this many seconds.
                        func event(_ title: String, _ after: Double, _ guests: [String], _ link: String) -> Upcoming? {
                            let start = Date().addingTimeInterval(Double(number) + after)
                            return Upcoming(
                                .init(
                                    id: title, title: title, start: start, end: start.addingTimeInterval(1800), texts: [link],
                                    guests: guests.map { .init(name: $0) }))
                        }
                        events = [
                            event("Project sync", 0, ["Anu", "Bala Kumar"], "https://meet.google.com/abc-defg-hij"),
                            event("Design review", 900, ["Chitra", "Dev", "Esha", "Farid", "Gita"], "https://zoom.us/j/1"),
                            event("Lunch with Hari", 9000, ["Hari"], ""), event("Weekly plan", 86400, ["Anu"], "https://meet.google.com/x"),
                        ].compactMap { $0 }
                        model.set(\.calendar, true)
                        await model.lookAhead(now: true)
                    case "wait-call":
                        // As after "Join and Record", without opening the link.
                        (model.joining, model.joinUntil) = (model.upcoming.first, Date().addingTimeInterval(60))
                    case "star": model.star()
                    case "discard": model.discardDoubtful()
                    case "island": await model.useIsland(true)
                    case "starline":
                        if let id = model.open, let lines = try? model.engine?.transcript(meetingId: id, letters: .tamil),
                            lines.indices.contains(number)
                        {
                            model.star(lines[number].id, true)
                        }
                    case "folder": model.save(FolderDraft(meeting: model.meetings.first?.id, name: String(parts[1])))
                    case "infolder": model.go(.meetings, folder: model.folders.first?.id)
                    case "tag": if let meeting = model.meetings.first { model.set(meeting.tags + [String(parts[1])], on: meeting) }
                    case "note":
                        if let id = model.live?.id ?? model.open ?? model.meetings.first?.id {
                            model.tryTo { try $0.saveNotes(meetingId: id, text: String(parts[1])) }
                        }
                    case "search": model.query = parts.count > 1 ? String(parts[1]) : ""
                    case "hit":
                        if let hit = try? model.engine?.search(query: model.query, letters: model.settings.letters).first(where: {
                            $0.lineId != nil
                        }) {
                            model.show(hit.meetingId, line: hit.lineId)
                        }
                    case "card":
                        // Pretends that Zoom has a call, or that it ended.
                        let second = CallApps.secondDemo
                        demoCalls = ["on": [CallApps.demo], "two": [CallApps.demo, second], "second": [second]][String(parts[1])] ?? []
                    case "add": model.bringIn([URL(filePath: String(parts[1]))])
                    case "resume": model.resume()
                    case "keep": model.answerTired(stop: false)
                    case "said": model.who = model.people.first { $0.meetings > 0 && !$0.isYou }?.id
                    case "title": if let meeting = model.meetings.first { model.rename(meeting, to: String(parts[1])) }
                    case "put": if let folder = model.folders.first, let meeting = model.meetings.first { model.put(meeting, in: folder) }
                    case "always": if let rule = model.undoable?.rule { model.always(rule) }
                    case "learn": model.learn(WordChange(from: String(parts[1]), to: String(parts[2])))
                    case "restore": await model.restoreBackup(String(parts[1]))
                    case "yes": model.answerCard(true)
                    case "no": model.answerCard(false)
                    case "delete": if model.meetings.indices.contains(number) { model.delete(model.meetings[number]) }
                    case "word":
                        model.act("Saved a word") { try $0.saveTerm(id: nil, term: String(parts[1]), misheard: [String(parts[2])]) }
                    case "again": if model.meetings.indices.contains(number) { model.transcribeAgain(model.meetings[number]) }
                    case "settings":
                        let window = NSWindow(
                            contentViewController: NSHostingController(rootView: SettingsView(tab: String(parts[1])).environment(model)))
                        window.orderFront(nil)
                    case "name":
                        // Names the first unknown speaker of the open meeting.
                        guard let id = model.open, let engine = model.engine,
                            let one = try? engine.speakers(meetingId: id).first(where: { $0.personId == nil && !$0.isYou })
                        else { break }
                        model.act("\(one.name) is \(parts[1])") {
                            try $0.assignSpeaker(
                                speakerId: one.id, who: .new(name: String(parts[1]), note: nil), remember: true, agreed: true)
                        }
                    case "letters":
                        var settings = model.settings
                        settings.letters = .tanglish
                        model.save(settings)
                    default: break
                    }
                }
            }
        }
    }

    /// Plays mic.wav and system.wav as if they were a call, to try the app without a microphone.
    final class FileInput: SoundInput, @unchecked Sendable {
        private let queue = DispatchQueue(label: "kural.demo")
        private let sounds: [(Track, [Int16])]
        private let outlet: Outlet
        private var timer: DispatchSourceTimer?
        private var at = 0

        init(_ folder: URL, _ outlet: Outlet) {
            self.outlet = outlet
            sounds = [(Track.mic, "mic.wav"), (.system, "system.wav")].map { track, name in
                guard
                    let file = try? AVAudioFile(forReading: folder.appending(path: name), commonFormat: .pcmFormatInt16, interleaved: true),
                    let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length)),
                    (try? file.read(into: buffer)) != nil
                else { return (track, []) }
                return (track, Array(UnsafeBufferPointer(start: buffer.int16ChannelData![0], count: Int(buffer.frameLength))))
            }
        }

        func start(_ source: Source, microphone _: String?) {
            outlet.report(using: source)
            let timer = DispatchSource.makeTimerSource(queue: queue)
            timer.schedule(deadline: .now(), repeating: .milliseconds(100))
            timer.setEventHandler { [self] in
                let end = Double(mach_continuous_time()) * 125 / 3 / 1e6
                for (track, sound) in sounds {
                    let part = sound.dropFirst(at).prefix(1600)
                    outlet.give(track, end, Array(part) + [Int16](repeating: 0, count: 1600 - part.count))
                }
                at += 1600
            }
            timer.resume()
            self.timer = timer
        }

        func change(_ source: Source) { outlet.report(using: source) }
        func change(microphone _: String?) {}
        func restart(_: Track, reason _: String) {}

        func stop() {
            queue.sync {
                timer?.cancel()
                timer = nil
            }
        }
    }
#endif
