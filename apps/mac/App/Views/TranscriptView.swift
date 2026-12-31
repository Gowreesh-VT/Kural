import KuralEngine
import SwiftUI

/// What the transcript shows, in order.
enum TranscriptRow: Identifiable {
    /// Lines by one speaker, one after another (VIEW-1).
    case turn(id: String, startMs: Int64, lines: [Line])
    case gap(Gap)

    var id: String {
        switch self {
        case .turn(let id, _, _): id
        case .gap(let gap): "gap-\(gap.track)-\(gap.startMs)"
        }
    }

    static func rows(_ lines: [Line], _ gaps: [Gap], _ speakers: [Speaker] = []) -> [TranscriptRow] {
        // Two voices the user gave the same person read as one.
        let people = Dictionary(uniqueKeysWithValues: speakers.map { ($0.id, $0.personId ?? $0.id) })
        func person(_ line: Line) -> String { people[line.speakerId] ?? line.speakerId + line.speaker }
        var rows: [TranscriptRow] = []
        var waiting = gaps[...]
        var turn: [Line] = []
        func close() {
            if let first = turn.first {
                rows.append(.turn(id: first.id, startMs: first.startMs, lines: turn))
            }
            turn = []
        }
        for line in lines {
            while let gap = waiting.first, gap.startMs <= line.startMs {
                close()
                rows.append(.gap(gap))
                waiting = waiting.dropFirst()
            }
            // A new heading at least every two minutes, so there is always a time in sight.
            if let first = turn.first, person(first) != person(line) || line.startMs - first.startMs > 120_000 { close() }
            turn.append(line)
        }
        close()
        return rows + waiting.map(TranscriptRow.gap)
    }
}

struct TranscriptView: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    @State private var player = Player()
    @State private var lines: [Line] = []
    @State private var speakers: [Speaker] = []
    /// "Who is this?" for this speaker, beside this turn.
    @State private var asking: Asked?
    @State private var map: [VoiceMap.Talk] = []
    /// The line the arrow keys are at.
    @State private var cursor: String?
    @State private var played = Played()
    @State private var wide = true
    @FocusState private var reading: Bool
    @AppStorage(TextSize.key) private var textSize = TextSize.usual
    @State private var rows: [TranscriptRow] = []
    @State private var chosen: Set<String> = []
    @State private var loaded = false
    @State private var copied = false
    @State private var editing: Line?
    @State private var losingSound = false
    @State private var finding = false
    @State private var find = ""
    /// Lines that hold the text being looked for, and which of them is shown.
    @State private var found: [String] = []
    @State private var place = 0
    /// The line to scroll to.
    @State private var target: String?
    /// Lines with a star.
    @State private var stars: Set<String> = []
    /// Where they are, for the player.
    @State private var starTimes: [Int64] = []
    @State private var noting = false
    @FocusState private var typing: Bool

    private var letters: Binding<Letters> {
        Binding {
            model.settings.letters
        } set: { new in
            var settings = model.settings
            settings.letters = new
            model.save(settings)
        }
    }

    var body: some View {
        content.frame(maxWidth: .infinity, maxHeight: .infinity)
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 8) {
                    tools
                    if finding { findBar.transition(Motion.enter(y: -8)) }
                    if meeting.lostEdits > 0 { lostEdits }
                }
                .padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 8)
                .background(Color.page)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if meeting.hasAudio, meeting.durationMs > 0, model.live == nil {
                    PlayerBar(player: player, meeting: meeting, talks: map, stars: starTimes, spaceWorks: !finding && editing == nil) {
                        play(from: $0)
                    }
                    .transition(Motion.enter(y: 16))
                }
            }
            .onGeometryChange(for: Bool.self, of: { $0.size.width > 620 }) { wide = $0 }
            .animation(Motion.smooth, value: finding).animation(Motion.smooth, value: model.live == nil)
            .animation(Motion.smooth, value: meeting.lostEdits)
            .background { Follow(player: player, lines: lines, played: played) }
            .task(id: "\(model.changes) \(model.settings.letters)") { await load() }
            .task(id: "\(finding) \(find)\n\(model.changes) \(model.settings.letters)") { await look() }
            .confirmationDialog("Delete this recording?", isPresented: $losingSound) {
                Button("Delete Recording", role: .destructive) { model.deleteRecording(meeting) }
            } message: {
                Text("The transcript stays. You won't be able to play it or transcribe it again. This can't be undone.")
            }
            .onDisappear { player.stop() }
            .onChange(of: model.live) { player.stop() }  // Kural makes no sound while recording (REC-15).
    }

    private var interrupted: Bool { meeting.errorCode == "interrupted" }

    private var tools: some View {
        HStack(spacing: 6) {
            Button("Back to Meetings", systemImage: "chevron.left") { model.open = nil }.keyboardShortcut("[").help("Back")
            Spacer()
            if !lines.isEmpty {
                Picker("Letters", selection: letters) {
                    Text("Tamil").tag(Letters.tamil)
                    Text("Tanglish").tag(Letters.tanglish)
                }
                .pickerStyle(.segmented).labelsHidden().fixedSize().padding(.trailing, 6).help(
                    "Show Tamil words in Tamil or in English letters")
                Button(action: copy) {
                    Label(copyTitle, systemImage: copied ? "checkmark" : "doc.on.doc").contentTransition(.symbolEffect(.replace))
                }
                .help(copyTitle)
                Button("Find", systemImage: "magnifyingglass") { openFind() }.keyboardShortcut("f").help("Find in this meeting")
            }
            Button("My Notes", systemImage: noting ? "note.text" : "square.and.pencil") { withAnimation(Motion.smooth) { noting.toggle() } }
                .help(noting ? "Hide my notes" : "My notes")
            Menu("More", systemImage: "ellipsis") {
                Menu("Export") {
                    Button("Markdown…") { model.export(meeting, as: .markdown) }.keyboardShortcut("e")
                    Button("Plain Text…") { model.export(meeting, as: .text) }
                    Button("Subtitles (SRT)…") { model.export(meeting, as: .srt) }
                }
                .disabled(lines.isEmpty)
                Divider()
                Button("Continue Recording This Meeting") { model.addTo(meeting) }
                    .disabled(model.live != nil || meeting.state != .ready || !meeting.hasAudio)
                Button("Transcribe Again") { model.transcribeAgain(meeting) }
                    .disabled(meeting.state != .ready || !meeting.hasAudio || !model.canTranscribe || meeting.id == model.live?.id)
                Divider()
                Button("Delete Recording…") { losingSound = true }
                    .disabled(!meeting.hasAudio || ![.ready, .failed].contains(meeting.state))
                Button("Move to Trash") { model.delete(meeting) }.disabled(meeting.id == model.live?.id)
            }
            .menuStyle(.button).menuIndicator(.hidden).fixedSize()
        }
        .buttonStyle(IconButton())
    }

    private var copyTitle: String { copied ? "Copied" : chosen.isEmpty ? "Copy" : "Copy \(chosen.count) Lines" }

    private var findBar: some View {
        HStack(spacing: 10) {
            SearchField(prompt: "Find in this meeting", text: $find).focused($typing).onSubmit { move(1) }.frame(maxWidth: 280)
            if !find.isEmpty {
                Text(found.isEmpty ? "Not found" : "\(place + 1) of \(found.count)").monospacedDigit().contentTransition(.numericText())
                    .foregroundStyle(.secondary)
            }
            Button("Previous", systemImage: "chevron.up") { move(-1) }.keyboardShortcut("g", modifiers: [.command, .shift])
                .labelStyle(.iconOnly).disabled(found.isEmpty)
            Button("Next", systemImage: "chevron.down") { move(1) }.keyboardShortcut("g").labelStyle(.iconOnly).disabled(found.isEmpty)
            Spacer()
            Button("Done") { (finding, find, reading) = (false, "", true) }.buttonStyle(.bordered).keyboardShortcut(.cancelAction)
        }
        .font(.plain).buttonStyle(IconButton())
    }

    /// The new transcript waits until the user says what matters more (TRN-7).
    private var lostEdits: some View {
        Banner(
            text: meeting.lostEdits == 1
                ? "The new transcript has no place for one of your edits."
                : "The new transcript has no place for \(meeting.lostEdits) of your edits.", serious: true
        ) {
            Button("Keep This One") { model.answerLostEdits(meeting, useNew: false) }
            Button("Use the New One") { model.answerLostEdits(meeting, useNew: true) }
        }
    }

    private var content: some View {
        ZStack {
            if !lines.isEmpty {
                ScrollViewReader { page in
                    transcript.onChange(of: target) { scroll(page) }.onChange(of: cursor) { show(cursor, page) }
                }
                .transition(.opacity)
            } else {
                VStack(spacing: 0) {
                    head.padding(.horizontal, 28).padding(.top, 4)
                    waiting
                }
            }
        }
        .animation(Motion.smooth, value: lines.isEmpty)
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: 14) {
            MeetingHead(meeting: meeting)
            if !speakers.isEmpty { VoicesRow(meeting: meeting, speakers: speakers, player: player, asking: $asking) }
            Labels(meeting: meeting)
            if noting { NotesView(meeting: meeting.id).transition(Motion.enter(y: -6)) }
        }
    }

    /// What there is to say while there are no lines.
    @ViewBuilder private var waiting: some View {
        if meeting.state == .failed {
            EmptyPage(
                title: interrupted ? "This recording was cut short" : "The transcript didn't finish",
                text: !meeting.hasAudio
                    ? "Its recording isn't on this Mac, so it can't be transcribed."
                    : interrupted
                        ? "Kural closed while recording. Everything up to then is saved."
                        : "Your recording is safe. You can play it below.",
                image: "exclamationmark.triangle"
            ) {
                if meeting.hasAudio {
                    Button(interrupted && model.canTranscribe ? "Finish Transcript" : "Try Again") { model.retry(meeting) }
                        .buttonStyle(.borderedProminent).tint(.kuralFill)
                }
            }
        } else if meeting.state != .ready {
            Writing(done: model.progress[meeting.id], saving: !model.canTranscribe)
        } else if loaded, model.canTranscribe {
            EmptyPage(
                title: "No speech found",
                text: meeting.hasAudio ? "The recording is kept. You can play it below." : "The recording was deleted.",
                image: "waveform.slash"
            ) {
                if meeting.hasAudio { Button("Transcribe") { model.retry(meeting) } }
            }
        } else if loaded {
            EmptyPage("No transcript", "The speech model isn't installed. You can still play the recording.", "text.badge.xmark")
        } else {
            Color.clear
        }
    }

    private var transcript: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                head.padding(.bottom, 8)
                ForEach(rows) { row in
                    switch row {
                    case .turn(let id, let start, let lines):
                        TurnView(
                            id: id, speaker: speakers.first { $0.id == lines[0].speakerId }, others: speakers,
                            time: Show.clock(meeting.startedAt + start), lines: lines,
                            played: played, chosen: chosen,
                            cursor: cursor, stars: stars, wide: wide, size: textSize, press: press,
                            mark: { marked($0) }, isFound: target, meeting: meeting, player: player,
                            asking: $asking, editing: $editing)
                    case .gap(let gap): GapView(gap: gap).padding(.leading, wide ? TurnView.margin + 20 : 0)
                    }
                }
            }
            .padding(.horizontal, 28).padding(.top, 4).padding(.bottom, 32)
            .frame(maxWidth: 860, alignment: .leading).frame(maxWidth: .infinity)
        }
        .focusable().focused($reading).focusEffectDisabled()
        .onAppear { reading = true }
        .onChange(of: editing) { if editing == nil { reading = true } }
        .onKeyPress(keys: [.upArrow, .downArrow, .return, .escape, "s"]) { press in
            guard editing == nil else { return .ignored }
            switch press.key {
            case .upArrow: step(-1)
            case .downArrow: step(1)
            case "s":
                guard let cursor, press.modifiers.isEmpty else { return .ignored }
                model.star(cursor, !stars.contains(cursor))
            case .return:
                guard let line = lines.first(where: { $0.id == cursor }) else { return .ignored }
                editing = line
            default:
                guard cursor != nil || !chosen.isEmpty else { return .ignored }
                (cursor, chosen) = (nil, [])
            }
            return .handled
        }
        .animation(Motion.quick, value: model.settings.letters)
    }

    /// Moves to the next or the last line. Space then plays from there, and Return edits it.
    private func step(_ by: Int) {
        let from = (cursor ?? played.line).flatMap { id in lines.firstIndex { $0.id == id } }
        let to = from.map { min(lines.count - 1, max(0, $0 + by)) } ?? 0
        cursor = lines[to].id
        if player.playing { play(from: lines[to].startMs) } else { player.move(to: lines[to].startMs) }
        let line = lines[to]
        AccessibilityNotification.Announcement("\(line.speaker): \(line.failed ? "Couldn't make out this part" : line.text)").post()
    }

    private func show(_ line: String?, _ page: ScrollViewProxy) {
        guard let line else { return }
        withAnimation(Motion.still ? nil : Motion.quick) { page.scrollTo("line-\(line)") }
    }

    private func load() async {
        guard let engine = model.engine else { return }
        let (id, letters) = (meeting.id, model.settings.letters)
        let found = await Task.detached {
            let lines = (try? engine.transcript(meetingId: id, letters: letters)) ?? []
            let gaps = (try? engine.gaps(meetingId: id)) ?? []
            let speakers = (try? engine.speakers(meetingId: id)) ?? []
            let stars = (try? engine.moments(meetingId: id, letters: letters)) ?? []
            return (lines, TranscriptRow.rows(lines, gaps, speakers), speakers, stars)
        }.value
        guard !Task.isCancelled else { return }
        let mine = Set(found.2.filter(\.isYou).map(\.id))
        let new = found.0.map { VoiceMap.Talk(startMs: $0.startMs, endMs: $0.endMs, you: mine.contains($0.speakerId)) }
        if !loaded { noting = !((try? engine.notes(meetingId: id)) ?? "").isEmpty }
        withAnimation(loaded ? Motion.smooth : nil) {
            (lines, rows, speakers, map, loaded) = (found.0, found.1, found.2, new, true)
            (stars, starTimes) = (Set(found.3.compactMap(\.lineId)), found.3.map(\.atMs))
        }
        chosen.formIntersection(lines.map(\.id))
        if let line = model.goTo {
            model.goTo = nil
            target = line
        }
        #if DEBUG
            if let word = Demo.find { (finding, find) = (true, word) }
            if Demo.steps.contains("edit"), editing == nil { editing = lines.first { $0.changed } ?? lines.first }
            if Demo.who != nil, asking == nil {
                asking = speakers.first { $0.personId == nil && !$0.isYou }.flatMap { one in
                    rows.lazy.compactMap { if case .turn(let id, _, let lines) = $0, lines[0].speakerId == one.id { id } else { nil } }
                        .first.map { Asked(speaker: one, turn: $0) }
                }
            }
        #endif
    }

    private func openFind() { (finding, typing) = (true, true) }

    private func look() async {
        guard finding, !find.isEmpty, let engine = model.engine else { return found = [] }
        try? await Task.sleep(for: .milliseconds(120))
        let (id, query, letters) = (meeting.id, find, model.settings.letters)
        let new = await Task.detached { (try? engine.findInMeeting(meetingId: id, query: query, letters: letters)) ?? [] }.value
        guard !Task.isCancelled else { return }
        // Stays at the same line when an edit changes the list.
        place = found == new ? place : target.flatMap(new.firstIndex) ?? 0
        found = new
        if let line = new.indices.contains(place) ? new[place] : nil { target = line }
    }

    private func move(_ step: Int) {
        guard !found.isEmpty else { return }
        place = (place + step + found.count) % found.count
        target = found[place]
    }

    /// Rows that were never on screen have no lines yet, so go to the row first.
    private func scroll(_ page: ScrollViewProxy) {
        guard let target else { return }
        let row = rows.first { if case .turn(_, _, let lines) = $0 { lines.contains { $0.id == target } } else { false } }
        if let row { page.scrollTo(row.id, anchor: .top) }
        Task {
            try? await Task.sleep(for: .milliseconds(80))
            page.scrollTo("line-\(target)", anchor: .center)
        }
    }

    private func marked(_ line: Line) -> AttributedString {
        Mark.text(line.text, unclear: model.settings.showUnclear ? line.unclear : [], find: finding ? find : "")
    }

    /// A click plays from the line. Command-click chooses lines to copy.
    private func press(_ line: Line) {
        if NSEvent.modifierFlags.contains(.command) {
            chosen.formSymmetricDifference([line.id])
        } else if meeting.hasAudio {
            cursor = nil
            play(from: line.startMs)
        }
    }

    private func play(from start: Int64) {
        guard let engine = model.engine, model.live == nil else { return }
        player.play(meeting, from: start, with: engine)
    }

    private func copy() {
        guard let engine = model.engine else { return }
        let ids = lines.map(\.id).filter(chosen.contains)
        guard let text = try? engine.copyText(meetingId: meeting.id, lineIds: ids, letters: model.settings.letters) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        copied = true
        Task {
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

/// The line being played. Only that line may read it: if the page did, it would be drawn again while the
/// user is in a menu, which closes the menu.
@MainActor @Observable private final class Played {
    var line: String?
}

/// Keeps up with the player, whose position changes ten times a second.
private struct Follow: View {
    let player: Player
    let lines: [Line]
    let played: Played

    var body: some View {
        Color.clear.onChange(of: player.positionMs) { if played.line != now { played.line = now } }
    }

    /// The line being played, or the last one before a pause.
    private var now: String? {
        guard player.playing || player.positionMs > 0 else { return nil }
        var (low, high) = (0, lines.count)
        while low < high {
            let middle = (low + high) / 2
            if lines[middle].startMs <= player.positionMs { low = middle + 1 } else { high = middle }
        }
        return low > 0 ? lines[low - 1].id : nil
    }
}

/// Which speaker "Who is this?" is open for, and beside which turn.
struct Asked: Equatable {
    /// The row of voices at the top, not a turn.
    static let row = "voices"
    let speaker: Speaker
    let turn: String
}

extension Speaker {
    /// Too little to ask who it was (NAM-15). The engine counts in the same way.
    var hardlySpoke: Bool { personId == nil && !isYou && talkedMs < 10_000 }
}

extension [Speaker] {
    /// Kural may hear one person as several voices. Once they have the same name they are one here,
    /// with all their time. The most talkative person comes first.
    var onePerPerson: [Speaker] {
        var people: [Speaker] = []
        for one in sorted(by: { $0.talkedMs > $1.talkedMs }) {
            if let i = people.firstIndex(where: { $0.isYou && one.isYou || one.personId != nil && $0.personId == one.personId }) {
                people[i].talkedMs += one.talkedMs
            } else {
                people.append(one)
            }
        }
        return people.sorted { $0.talkedMs > $1.talkedMs }
    }

    /// Everyone but this speaker, each person once, to choose from in a menu.
    func others(than id: String) -> [Speaker] {
        guard let me = first(where: { $0.id == id }) else { return onePerPerson }
        return onePerPerson.filter { one in
            one.id != id && !(one.isYou && me.isYou) && (one.personId == nil || one.personId != me.personId)
        }
    }
}

/// Everyone who spoke, the most talkative first (NAM-15).
private struct VoicesRow: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    let speakers: [Speaker]
    let player: Player
    @Binding var asking: Asked?

    var body: some View {
        let all = speakers.onePerPerson
        let main = all.filter { !$0.hardlySpoke }
        let brief = all.count - main.count
        Flow {
            ForEach(main) { one in
                if one.isYou {
                    label(one)
                } else {
                    Button {
                        asking = Asked(speaker: one, turn: Asked.row)
                    } label: {
                        label(one)
                    }.buttonStyle(.plain).help(one.why)
                        .accessibilityLabel("Who is \(one.name)?")
                        .popover(
                            isPresented: Binding {
                                asking == Asked(speaker: one, turn: Asked.row)
                            } set: {
                                if !$0, asking?.turn == Asked.row { asking = nil }
                            }, arrowEdge: .bottom
                        ) {
                            let voices = one.personId == nil ? [] : speakers.filter { $0.personId == one.personId }.map(\.id)
                            WhoView(meeting: meeting, speaker: one, voices: voices, player: player).environment(model)
                        }
                }
            }
            if brief > 0 {
                Text(brief == 1 ? "1 short voice" : "\(brief) short voices").foregroundStyle(.secondary).padding(.leading, 4)
                    .help("Too short to tell who it was")
            }
        }
        .font(.small)
    }

    private func label(_ one: Speaker) -> some View {
        HStack(spacing: 6) {
            if one.personId == nil, !one.isYou {
                Image(systemName: "person.crop.circle.badge.questionmark").foregroundStyle(Color.warning)
            } else {
                Initial(name: one.name, size: 18)
            }
            Text(one.name).fontWeight(.medium)
            Text(Show.length(one.talkedMs)).monospacedDigit().foregroundStyle(.secondary)
        }
        .padding(.leading, 5).padding(.trailing, 12).frame(height: 28).modifier(VoiceBack())
    }
}

private struct VoiceBack: ViewModifier {
    @State private var over = false

    func body(content: Content) -> some View {
        content.background(over ? Color.hover : .group, in: Capsule()).contentShape(Capsule())
            .onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

/// The meeting's name, which can be changed in place, and when it was.
private struct MeetingHead: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    @State private var title = ""
    @FocusState private var typing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            TextField("Title", text: $title, axis: .vertical).textFieldStyle(.plain).font(.pageTitle).focused($typing).lineLimit(1...3)
                .onSubmit { typing = false }.onExitCommand { (title, typing) = (meeting.title, false) }
                .help("Click to rename").accessibilityLabel("Meeting title")
            Text(
                ([Show.day(Show.date(meeting.startedAt)), Show.clock(meeting.startedAt), Show.length(meeting.durationMs)]
                    + [meeting.shownPeople].compactMap { $0 }).joined(separator: " · ")
            )
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { title = meeting.title }
        .onChange(of: meeting.title) { if !typing { title = meeting.title } }
        .onChange(of: typing) { if !typing { save() } }
        .onDisappear(perform: save)
    }

    private func save() {
        let new = title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        if new.isEmpty { title = meeting.title } else if new != meeting.title { model.rename(meeting, to: new) }
    }
}

/// The transcript is being written.
private struct Writing: View {
    let done: Float?
    let saving: Bool

    var body: some View {
        VStack(spacing: 14) {
            ProgressView(value: done).frame(width: 240).animation(Motion.smooth, value: done)
            HStack(spacing: 6) {
                Text(saving ? "Saving the recording" : "Writing the transcript").font(.heading)
                if let done {
                    Text("\(Int(done * 100))%").font(.heading).monospacedDigit().foregroundStyle(.secondary).contentTransition(
                        .numericText()
                    )
                    .animation(Motion.quick, value: done)
                }
            }
            Text("You can close this window. Kural keeps working.").foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
        .accessibilityElement(children: .combine)
    }
}

/// Plays the meeting. The picture shows who talked when: you above, the others below.
private struct PlayerBar: View {
    let player: Player
    let meeting: Meeting
    let talks: [VoiceMap.Talk]
    let stars: [Int64]
    let spaceWorks: Bool
    let play: (Int64) -> Void
    @State private var width: CGFloat = 400
    @State private var wasPlaying: Bool?

    private var done: Double { min(1, Double(player.positionMs) / Double(max(1, meeting.durationMs))) }

    var body: some View {
        HStack(spacing: 14) {
            Button {
                if player.playing { player.stop() } else { play(player.positionMs >= meeting.durationMs ? 0 : player.positionMs) }
            } label: {
                Image(systemName: player.playing ? "pause.fill" : "play.fill").font(.system(size: 13, weight: .semibold))
                    .contentTransition(.symbolEffect(.replace)).foregroundStyle(Color.page).frame(width: 32, height: 32)
                    .background(Color.kural, in: Circle())
            }
            .buttonStyle(Pressed()).keyboardShortcut(spaceWorks ? KeyboardShortcut(.space, modifiers: []) : nil)
            .accessibilityLabel(player.playing ? "Pause" : "Play")
            scrubber.frame(height: 32).overlay(alignment: .topLeading) { marks }
            Text(
                player.failed
                    ? "Can't play this recording"
                    : "\(Show.position(Double(player.positionMs) / 1000)) / \(Show.position(Double(meeting.durationMs) / 1000))"
            )
            .font(.small).monospacedDigit().foregroundStyle(.secondary).fixedSize()
        }
        .padding(.leading, 8).padding(.trailing, 16).frame(height: 48)
        .background(Color.raised, in: Capsule()).overlay(Capsule().strokeBorder(Color.hairline))
        .shadow(color: .black.opacity(0.10), radius: 10, y: 3)
        .frame(maxWidth: 804).padding(.horizontal, 28).padding(.vertical, 14)
        .background(LinearGradient(colors: [.page.opacity(0), .page], startPoint: .top, endPoint: .center))
    }

    /// Stars, above the moments they mark. A click plays from there.
    private var marks: some View {
        ForEach(stars, id: \.self) { at in
            Button {
                play(at)
            } label: {
                Image(systemName: "star.fill").font(.system(size: 7)).foregroundStyle(Color.kural).frame(width: 14, height: 12)
                    .contentShape(Rectangle())
            }
            .buttonStyle(Pressed()).offset(x: width * min(1, Double(at) / Double(max(1, meeting.durationMs))) - 7, y: -5)
            .help("Starred at \(Show.position(Double(at) / 1000))").accessibilityLabel("Star at \(Show.position(Double(at) / 1000))")
        }
    }

    private var scrubber: some View {
        let shape = Voices(parts: VoiceMap.shares(talks, lengthMs: meeting.durationMs, parts: max(20, Int(width / 4))))
        return shape.fill(Color.primary.opacity(0.2))
            .overlay(alignment: .leading) {
                shape.fill(Color.kural).mask(alignment: .leading) { Rectangle().frame(width: width * done) }
            }
            .contentShape(Rectangle())
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
            .gesture(
                DragGesture(minimumDistance: 0).onChanged { drag in
                    if wasPlaying == nil { wasPlaying = player.playing }
                    player.stop()
                    player.move(to: Int64(Double(max(0, min(1, drag.location.x / width))) * Double(meeting.durationMs)))
                }.onEnded { _ in
                    if wasPlaying == true { play(player.positionMs) }
                    wasPlaying = nil
                }
            )
            .accessibilityElement().accessibilityLabel("Position")
            .accessibilityValue("\(Show.position(Double(player.positionMs) / 1000)) of \(Show.position(Double(meeting.durationMs) / 1000))")
            .accessibilityAdjustableAction { way in
                player.stop()
                player.move(to: max(0, min(meeting.durationMs, player.positionMs + (way == .increment ? 10_000 : -10_000))))
            }
    }
}

private struct TurnView: View {
    /// Names and times stand in the margin, like in a play.
    static let margin: CGFloat = 108
    @Environment(AppModel.self) private var model
    let id: String
    let speaker: Speaker?
    let others: [Speaker]
    let time: String
    let lines: [Line]
    let played: Played
    let chosen: Set<String>
    let cursor: String?
    let stars: Set<String>
    let wide: Bool
    let size: Double
    let press: (Line) -> Void
    let mark: (Line) -> AttributedString
    let isFound: String?
    let meeting: Meeting
    let player: Player
    @Binding var asking: Asked?
    @Binding var editing: Line?

    private func ask(_ speaker: Speaker) { asking = Asked(speaker: speaker, turn: id) }

    var body: some View {
        if wide {
            HStack(alignment: .firstTextBaseline, spacing: 20) {
                VStack(alignment: .leading, spacing: 3) { who }.frame(width: Self.margin, alignment: .leading)
                said
            }
        } else {
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 8) { who }
                said
            }
        }
    }

    @ViewBuilder private var who: some View {
        Group {
            if let speaker { name(speaker) } else { Text(lines[0].speaker).font(.strong) }
        }
        .popover(
            isPresented: Binding {
                asking?.turn == id
            } set: {
                if !$0, asking?.turn == id { asking = nil }
            }, arrowEdge: wide ? .trailing : .bottom
        ) {
            if let asking { WhoView(meeting: meeting, speaker: asking.speaker, player: player).environment(model) }
        }
        Text(time).font(.small).monospacedDigit().foregroundStyle(.secondary)
        if let speaker, speaker.personId == nil, !speaker.isYou, !speaker.hardlySpoke {
            Button("Who is this?") { ask(speaker) }.buttonStyle(.plain).font(.small).foregroundStyle(Color.kural)
                .accessibilityLabel("Who is \(speaker.name)?")
        }
    }

    private var said: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(lines, id: \.id) { line in
                if editing?.id == line.id {
                    EditLineView(line: line, size: size) { editing = nil }.id("line-\(line.id)").transition(.opacity)
                } else {
                    words(line).transition(.opacity)
                }
            }
        }
        .animation(Motion.smooth, value: editing)
    }

    private func words(_ line: Line) -> some View {
        Button {
            press(line)
        } label: {
            shown(line)
        }
        .buttonStyle(.plain).focusable(false).padding(.leading, -10)
        .modifier(StarAction(on: starred(line)) { model.star(line.id, $0) })
        .help(line.overlap ? "People were talking at the same time here" : "Click to play. Command-click to choose lines to copy.")
        .contextMenu {
            Button("Edit") { editing = line }
            Button(starred(line) ? "Remove Star" : "Star") { model.star(line.id, !starred(line)) }
            if line.changed { Button("Restore Original") { restore(line) } }
            Button("Delete Line") { delete(line) }
            Divider()
            moves(line)
        }
        .id("line-\(line.id)")
        .accessibilityLabel("\(line.speaker), \(line.failed ? "Couldn't make out this part" : line.text)")
        .accessibilityHint("Plays from here")
        .accessibilityAddTraits(chosen.contains(line.id) ? .isSelected : [])
        .accessibilityAction(named: "Edit") { editing = line }
        .accessibilityAction(named: "Delete line") { delete(line) }
    }

    private func shown(_ line: Line) -> some View {
        let back = background(line)
        let on = starred(line)
        let ring = Color.kural.opacity(cursor == line.id ? 0.8 : 0)
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            if line.failed {
                Text("Couldn't make out this part").foregroundStyle(.secondary)
            } else {
                Text(mark(line)).lineSpacing(size * 0.3).contentTransition(.opacity)
            }
            if on {
                Image(systemName: "star.fill").font(.system(size: 10)).foregroundStyle(Color.kural).accessibilityLabel("Starred")
                    .transition(.scale.combined(with: .opacity))
            }
            if line.overlap {
                Image(systemName: "person.2.wave.2").font(.system(size: 10)).foregroundStyle(.secondary)
                    .accessibilityLabel("People were talking at the same time")
            }
        }
        .font(.reading(size)).multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
        .modifier(LineBack(line: line.id, played: played, colour: back, ring: ring))
    }

    private struct LineBack: ViewModifier {
        let line: String
        let played: Played
        let colour: Color?
        let ring: Color

        func body(content: Content) -> some View {
            let back = colour ?? (played.line == line ? .kural.opacity(0.1) : .clear)
            content.padding(.horizontal, 10).padding(.vertical, 4)
                .background(back, in: RoundedRectangle(cornerRadius: 7))
                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(ring, lineWidth: 1.5))
                .modifier(LineHover(plain: back != .clear))
                .animation(Motion.quick, value: back).contentShape(Rectangle())
        }
    }

    private func starred(_ line: Line) -> Bool { stars.contains(line.id) }
    private func restore(_ line: Line) { model.act("Restored a line") { try $0.restoreLine(lineId: line.id) } }
    private func delete(_ line: Line) { model.act("Deleted a line") { try $0.deleteLine(lineId: line.id) } }

    @ViewBuilder private func name(_ speaker: Speaker) -> some View {
        let text = Text(speaker.name).font(.strong).lineLimit(1)
            .foregroundStyle(speaker.isYou ? AnyShapeStyle(Color.kural) : AnyShapeStyle(.primary))
        if speaker.label == "You" {
            text
        } else {
            Menu {
                Button(speaker.personId == nil ? "Who Is This?" : "Change Name…") { ask(speaker) }
                if speaker.personId != nil {
                    Button("Remove Name") {
                        model.act("Removed the name \(speaker.name)") {
                            try $0.assignSpeaker(speakerId: speaker.id, who: .nobody, remember: false, agreed: false)
                        }
                    }
                }
                let rest = others.others(than: speaker.id)
                if !rest.isEmpty {
                    Menu("Same Person As") {
                        ForEach(rest) { other in
                            Button(other.name) {
                                model.act("Joined \(speaker.name) and \(other.name)") {
                                    try $0.mergeSpeakers(from: speaker.id, into: other.id)
                                }
                            }
                        }
                    }
                }
            } label: {
                text
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .help(speaker.why).accessibilityHint(speaker.why)
        }
    }

    @ViewBuilder private func moves(_ line: Line) -> some View {
        Menu("Someone Else Said This") {
            ForEach(others.others(than: line.speakerId)) { other in
                Button(other.name) {
                    model.act("Moved a line to \(other.name)") { try $0.moveLine(lineId: line.id, speakerId: other.id) }
                }
            }
            Divider()
            Button("Someone New") {
                model.act("Moved a line to someone new") { try $0.moveLine(lineId: line.id, speakerId: nil) }
            }
        }
    }

    /// For a line that is chosen or found.
    private func background(_ line: Line) -> Color? {
        if chosen.contains(line.id) { return .kural.opacity(0.2) }
        if line.id == isFound { return .found.opacity(0.35) }
        return nil
    }
}

private struct GapView: View {
    let gap: Gap

    private var text: String {
        let who = gap.track == .mic ? "Your microphone" : "The call's sound"
        let length = Show.position(Double(gap.endMs - gap.startMs) / 1000)
        return gap.reason == "sleep" ? "The Mac was asleep for \(length)" : "\(who) was lost for \(length)"
    }

    var body: some View {
        Label(text, systemImage: "waveform.slash").font(.small).foregroundStyle(.secondary)
    }
}

private struct LineHover: ViewModifier {
    /// Something else colours the line already.
    let plain: Bool
    @State private var over = false

    func body(content: Content) -> some View {
        content.background(over && !plain ? Color.hover : .clear, in: RoundedRectangle(cornerRadius: 7))
            .onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

private struct StarAction: ViewModifier {
    let on: Bool
    let set: (Bool) -> Void

    func body(content: Content) -> some View { content.accessibilityAction(named: on ? "Remove star" : "Star") { set(!on) } }
}

/// A row that goes on in the next line when it's full.
private struct Flow: Layout {
    private let gap: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let (places, size) = lay(subviews, proposal.width ?? .infinity)
        return CGSize(width: places.isEmpty ? 0 : proposal.width ?? size.width, height: size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, place) in zip(subviews, lay(subviews, bounds.width).0) {
            view.place(
                at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.midY), anchor: .leading,
                proposal: ProposedViewSize(place.size))
        }
    }

    private func lay(_ views: Subviews, _ width: CGFloat) -> ([CGRect], CGSize) {
        var (places, x, y, high, wide): ([CGRect], CGFloat, CGFloat, CGFloat, CGFloat) = ([], 0, 0, 0, 0)
        for view in views {
            var size = view.sizeThatFits(.unspecified)
            size.width = min(size.width, width)
            if x > 0, x + size.width > width { (x, y, high) = (0, y + high + gap, 0) }
            places.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            high = max(high, size.height)
            x += size.width + gap
            wide = max(wide, x - gap)
        }
        return (places, CGSize(width: wide, height: y + high))
    }
}
