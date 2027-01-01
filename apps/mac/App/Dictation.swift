import AppKit
import Capture
import KuralEngine
import Observation

/// Types what the user says into any app, and shows the words while they speak.
@MainActor @Observable
final class Dictation {
    enum State: Equatable {
        case off
        case listening
        /// The last words are being written.
        case ending
        /// Lists, numbers and paragraphs are being made.
        case tidying
        /// Something to tell, for a moment.
        case said(String)
    }

    private(set) var state = State.off
    /// This won't change any more.
    private(set) var done = ""
    /// This may still change.
    private(set) var open = ""
    private(set) var wave = AppModel.flat
    /// In case it was pasted in the wrong place. Never saved.
    private(set) var last: String?
    /// The same before it was tidied, if that changed it.
    private(set) var spoken: String?

    var on = UserDefaults.standard.object(forKey: "dictation") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(on, forKey: "dictation")
            useKeys()
        }
    }
    var keys = UserDefaults.standard.string(forKey: "dictationKeys") ?? "Ctrl+Alt" {
        didSet {
            UserDefaults.standard.set(keys, forKey: "dictationKeys")
            useKeys()
        }
    }
    var twice = UserDefaults.standard.object(forKey: "dictationTwice") as? Bool ?? true {
        didSet { UserDefaults.standard.set(twice, forKey: "dictationTwice") }
    }

    var tidies = UserDefaults.standard.object(forKey: "dictationTidy") as? Bool ?? true {
        didSet { UserDefaults.standard.set(tidies, forKey: "dictationTidy") }
    }

    @ObservationIgnored private unowned let model: AppModel
    @ObservationIgnored private let shortcut = DictationKeys()
    @ObservationIgnored private var presses = Presses()
    @ObservationIgnored private var allowed = false
    @ObservationIgnored private var helper: DictationHelper?
    @ObservationIgnored private var input: SoundInput?
    /// Nil where macOS doesn't let Kural write.
    @ObservationIgnored private var writer: LiveWriter?
    /// The words are in the field the user is in, so the pill doesn't repeat them. Nil until that is known.
    private(set) var inField: Bool?
    /// Counts dictations, so that a late answer to an old one is ignored.
    @ObservationIgnored private var number = 0
    /// So far, in the letters of the speech model.
    @ObservationIgnored private var said = ""
    @ObservationIgnored private var startedAt = 0.0
    @ObservationIgnored private var changedAt = 0.0
    /// It ended by itself, so the user may be somewhere else by now.
    @ObservationIgnored private var onlyCopy = false
    @ObservationIgnored private var clock: Task<Void, Never>?
    @ObservationIgnored private var tidying: Task<String?, Never>?

    /// Stops by itself after this many seconds without a word.
    private static let quiet = 60.0

    init(_ model: AppModel) { self.model = model }

    // MARK: Keys

    func useKeys() {
        allowed = AXIsProcessTrusted()
        guard on else { return shortcut.stop() }
        if !shortcut.use(keys, { [weak self] in self?.pressed() }) {
            model.message = "Another app already uses \(Shortcut.show(keys)). Choose different keys for dictation in Settings."
        }
    }

    /// Modifier keys reach Kural only once macOS allows it, which the user may do at any time.
    func lookAgain() { if AXIsProcessTrusted() != allowed { useKeys() } }

    private func pressed() {
        let now = ProcessInfo.processInfo.systemUptime
        switch state {
        case .listening: if now - startedAt > 0.5 { stop() }
        case .ending: break
        case .off, .said, .tidying: if !twice || presses.start(at: now, typed: DictationKeys.typed) { start() }
        }
    }

    // MARK: Listening

    func toggle() { state == .listening ? stop() : start() }

    func start() {
        guard state != .listening, state != .ending else { return }
        guard let command = Models.dictation(in: model.folder) else { return say("The speech model isn't installed") }
        // What was said before stays as it is.
        tidying?.cancel()
        number += 1
        let mine = number
        (state, done, open, wave, onlyCopy) = (.listening, "", "", AppModel.flat, false)
        said = ""
        let mayWrite = AXIsProcessTrusted() && Paste.board.name == .general
        inField = mayWrite ? nil : false
        writer = mayWrite ? LiveWriter { there in Task { @MainActor in if self.number == mine { self.inField = there } } } : nil
        writer?.prepare()
        startedAt = ProcessInfo.processInfo.systemUptime
        changedAt = startedAt
        Task {
            guard await model.allowedMicrophone() else {
                if number == mine { say("Kural isn't allowed to use the microphone") }
                return
            }
            if number == mine, state == .listening { listen(command, mine) }
        }
    }

    private func listen(_ command: [String], _ mine: Int) {
        do {
            let helper = try DictationHelper(command) { reply in
                Task { @MainActor in self.heard(reply, mine) }
            }
            let input = model.makeInput(
                Outlet(
                    sound: { track, _, audio in
                        guard track == .mic else { return }
                        helper.hear(audio)
                        let height = Self.height(audio)
                        Task { @MainActor in self.show(height, mine) }
                    },
                    interrupted: { _, _ in }, using: { _ in },
                    broken: { track, code in
                        guard track == .mic, code == "no_microphone" else { return }
                        Task { @MainActor in self.fail("No microphone is connected", mine) }
                    }))
            (self.helper, self.input) = (helper, input)
            input.start(.nothing, microphone: model.microphone)
        } catch {
            return say("Dictation couldn't start")
        }
        clock = Task {
            while !Task.isCancelled, state == .listening {
                try? await Task.sleep(for: .seconds(1))
                if state == .listening, ProcessInfo.processInfo.systemUptime - changedAt > Self.quiet {
                    onlyCopy = true
                    stop()
                }
            }
        }
    }

    /// Ends the dictation and pastes the text.
    func stop() {
        guard state == .listening else { return }
        guard let input, let helper else { return cancel() }
        state = .ending
        self.input = nil
        let mine = number
        Task {
            await Task.detached { input.stop() }.value
            helper.finish()
            try? await Task.sleep(for: .seconds(15))
            if number == mine, state == .ending { finish(self.said) }
        }
    }

    /// Throws it away.
    func cancel() {
        number += 1
        writer?.undo()
        letGo()
        state = .off
    }

    private func letGo() {
        clock?.cancel()
        helper?.quit()
        if let input { Task.detached { input.stop() } }
        (helper, input) = (nil, nil)
    }

    // MARK: Words

    private func heard(_ reply: DictationHelper.Reply?, _ mine: Int) {
        guard number == mine else { return }
        switch reply {
        case .ready: break
        case .live(let done, let open):
            said = text(done, open)
            (self.done, self.open) = (letters(done), letters(open))
            changedAt = ProcessInfo.processInfo.systemUptime
            writer?.show(done: self.done, open: self.open)
        case .finished(let text): finish(text)
        // It ended without the whole text. Keep what there is.
        case nil: if state == .listening || state == .ending { finish(said, broke: true) }
        }
    }

    private func finish(_ said: String, broke: Bool = false) {
        number += 1
        letGo()
        let said = said.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !said.isEmpty else { return say(broke ? "Dictation stopped working" : "No words heard") }
        let text = letters(said)
        (last, spoken) = (text, nil)
        let (mine, mayPaste) = (number, !onlyCopy && !broke)
        state = .ending
        Task {
            let end = await writer?.finish(text) ?? .noField
            guard number == mine else { return }
            if end == .typed { return state = .off }
            // In case the next dictation starts before it is tidied.
            if end != .written { Paste.copy(text) }
            let better = tidies && !broke ? await tidied(said) : nil
            guard number == mine else { return }
            if let better { (last, spoken) = (better, better == text ? nil : text) }
            switch end {
            case .written:
                if let better, better != text { _ = await writer?.replace(with: better) }
                if number == mine { state = .off }
            case .typed: break
            case .noField, .incomplete: copied(better ?? text)
            case .unclear:
                // The app doesn't say whether there is a field. Trying does no harm, and it stays copied.
                copied(better ?? text)
                if mayPaste { Paste.press() }
            }
        }
    }

    private func tidied(_ said: String) async -> String? {
        state = .tidying
        let task = Task { await Tidier.tidy(said) }
        tidying = task
        return await task.value.map(letters)
    }

    private func copied(_ text: String) {
        Paste.copy(text)
        say(AXIsProcessTrusted() ? "Copied" : "Copied. Kural isn't allowed to type in other apps yet")
    }

    private func fail(_ text: String, _ mine: Int) {
        guard number == mine, state == .listening else { return }
        cancel()
        say(text)
    }

    private func say(_ text: String) {
        state = .said(text)
        Task {
            try? await Task.sleep(for: .seconds(4))
            if state == .said(text) { state = .off }
        }
    }

    /// Tamil in the letters the user chose for transcripts.
    private func letters(_ text: String) -> String { inLetters(text: text, letters: model.settings.letters) }

    private func text(_ done: String, _ open: String) -> String { [done, open].filter { !$0.isEmpty }.joined(separator: " ") }

    // MARK: Showing

    private func show(_ height: Double, _ mine: Int) {
        if number == mine { wave = wave.dropFirst() + [.init(you: height)] }
    }

    /// How loud it is, from 0 to 1.
    nonisolated private static func height(_ audio: [Int16]) -> Double {
        let power = audio.reduce(0.0) { $0 + pow(Double($1) / 32768, 2) } / Double(max(1, audio.count))
        return max(0, min(1, (10 * log10(power + 1e-10) + 55) / 40))
    }

    /// The last words that fit in the pill.
    nonisolated static func end(of text: String, _ most: Int) -> String {
        guard text.count > most else { return text }
        let end = text.suffix(most - 1)
        return "…" + (end.firstIndex(of: " ").map { end[end.index(after: $0)...] } ?? end)
    }
}
