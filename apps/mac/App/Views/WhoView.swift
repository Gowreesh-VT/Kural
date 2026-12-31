import KuralEngine
import SwiftUI

extension Speaker: Identifiable {
    /// Why they have this name (NAM-7).
    var why: String {
        switch source {
        case .user?: return personId == nil ? "You removed this name" : "You chose this name"
        case .voice?:
            let alike = likeness.map { " (\(Int(($0 * 100).rounded()))% alike)" } ?? ""
            return "Kural recognised this voice\(alike)"
        case .window?: return "The call window showed this name"
        case .remaining?: return "The only person left on the call"
        case nil: return suggestions.isEmpty ? "Kural doesn't know this voice" : "Kural isn't sure who this is"
        }
    }
}

extension Person: Identifiable {
    var shown: String { isYou ? "You" : note.map { "\(name) (\($0))" } ?? name }
}

/// The people to offer for a typed name.
struct Candidates: Equatable {
    enum Choice: Hashable { case person(String), guest(String), new, me }
    var people: [Person]
    /// Invited to the meeting, but not someone Kural knows yet (NAM-10).
    var guests: [String]
    /// Someone already has exactly this name, so they come first (NAM-11).
    var taken: Bool
    var first: Choice?

    /// `named` has the people who were already found in this meeting. Someone known only from other
    /// meetings is offered once their name is typed.
    init(typed: String, people: [Person], similar: [String], invited: [String] = [], named: [String] = []) {
        let name = typed.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        func alike(_ a: String, _ b: String) -> Bool { a.compare(b, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame }
        func same(_ person: Person) -> Bool { alike(person.name, name) }
        func rank(_ person: Person) -> Int {
            if same(person) { return 0 }
            if let place = similar.firstIndex(of: person.id) { return 1 + place }
            return 1 + similar.count + (invited.contains { alike($0, person.name) } ? 0 : 1)
        }
        guests = invited.filter { guest in
            !people.contains { alike($0.name, guest) } && !named.contains { alike($0, guest) }
                && (name.isEmpty || guest.localizedStandardContains(name))
        }
        func here(_ person: Person) -> Bool {
            named.contains { alike($0, person.shown) } || similar.contains(person.id) || invited.contains { alike($0, person.name) }
        }
        let known = people.filter { !$0.isYou && (name.isEmpty ? here($0) : $0.name.localizedStandardContains(name)) }
        self.people = known.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(\.element)
        taken = !name.isEmpty && known.contains(where: same)
        // Without a name typed, nothing is chosen: a similar voice is only a hint.
        first = name.isEmpty ? nil : taken ? self.people.first.map { .person($0.id) } : .new
    }
}

extension Clip {
    /// What this voice says in the clip, so that people can tell them apart by reading too.
    func words(of speaker: String, in lines: [Line]) -> String {
        lines.filter { $0.speakerId == speaker && $0.startMs < endMs && $0.endMs > startMs }
            .map(\.text).filter { !$0.isEmpty }.joined(separator: " ")
    }
}

/// Rows that touch. The list knows where the pointer is, not each row, so between two rows exactly
/// one is lit.
struct ClipList<Row: View>: View {
    let count: Int
    @ViewBuilder let row: (Int, Bool) -> Row
    @State private var over: Int?

    var body: some View {
        VStack(spacing: 0) { ForEach(0..<count, id: \.self) { row($0, over == $0) } }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                let new: Int? = if case .active(let point) = phase { ClipList<EmptyView>.row(at: point.y, of: count) } else { nil }
                if new != over { over = new }
            }
    }
}

extension ClipList where Row == EmptyView {
    static var height: CGFloat { 32 }

    static func row(at y: CGFloat, of count: Int) -> Int? {
        count > 0 ? min(count - 1, max(0, Int(y / height))) : nil
    }
}

struct WhoView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let meeting: Meeting
    let speaker: Speaker
    /// Every voice this person has in the meeting, when the name is for all of them.
    var voices: [String] = []
    let player: Player
    @State private var clips: [Clip]?
    @State private var words: [String] = []
    @FocusState private var typing: Bool
    @State private var playing: Int?
    @State private var typed = ""
    @State private var note = ""
    @State private var chosen: Candidates.Choice?
    @State private var remember = false

    private var candidates: Candidates {
        Candidates(
            typed: typed, people: model.people, similar: speaker.suggestions.map(\.personId), invited: meeting.invited,
            named: meeting.people)
    }

    private var who: WhoIs? {
        switch chosen {
        case .person(let id): .known(personId: id)
        case .guest(let name): .new(name: name, note: nil)
        case .new: .new(name: typed, note: note.isEmpty ? nil : note)
        case .me: .me
        case nil: nil
        }
    }

    /// Turning it on is also how the user confirms that this person agreed (CON-4).
    private var rememberLabel: String { chosen == .me ? "Remember this voice" : "They agreed, remember this voice" }

    private var name: String {
        switch chosen {
        case .person(let id): model.people.first { $0.id == id }?.shown ?? typed
        case .guest(let name): name
        case .me: "you"
        default: typed
        }
    }

    var body: some View {
        let candidates = candidates
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 10) {
                face
                VStack(alignment: .leading, spacing: 1) {
                    Text(speaker.personId == nil ? "Who is this?" : speaker.name).font(.heading)
                    Text("\(speaker.label) · talked \(Show.length(speaker.talkedMs))").font(.small).foregroundStyle(.secondary)
                }
            }
            .accessibilityElement(children: .combine)
            listen
            VStack(alignment: .leading, spacing: 4) {
                field("Type a name", $typed).focused($typing)
                    .onChange(of: typed) { chosen = self.candidates.first }
                choices(candidates)
                if chosen == .new, candidates.taken { field("Note to tell them apart, such as “college”", $note) }
            }
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text(rememberLabel).accessibilityHidden(true)
                    Spacer()
                    Toggle(rememberLabel, isOn: $remember).labelsHidden().toggleStyle(.switch).controlSize(.small)
                }
                .help("Kural keeps a set of numbers on this Mac, not the recording")
            }
            HStack(spacing: 8) {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.buttonStyle(CapsuleButton()).keyboardShortcut(.cancelAction)
                Button("Save", action: save).buttonStyle(CapsuleButton(main: true)).keyboardShortcut(.defaultAction)
                    .disabled(who == nil)
            }
        }
        .font(.plain).tint(.kural).padding(16).frame(width: 320)
        // Reaches under the arrow too.
        .background { Color.raised.padding(-40) }
        .animation(Motion.smooth, value: remember).animation(Motion.quick, value: chosen)
        .onAppear {
            remember = speaker.remembered
            chosen = speaker.personId.map { .person($0) }
            typing = true
            #if DEBUG
                // Later, to see the popover grow.
                if Demo.steps.contains("grow") {
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        (typed, remember) = ("Priya", true)
                    }
                }
                if let who = Demo.who, who.count > 1 { (typed, remember) = (who[1], true) }
            #endif
        }
        .onChange(of: chosen) { old, _ in
            // What one person agreed to says nothing about another.
            if old != nil, old != .new { remember = false }
        }
        .task {
            guard let engine = model.engine else { return }
            let (id, meeting, letters) = (speaker.id, meeting.id, model.settings.letters)
            let found = await Task.detached {
                let clips = (try? engine.speakerClips(speakerId: id)) ?? []
                let lines = (try? engine.transcript(meetingId: meeting, letters: letters)) ?? []
                return (clips, clips.map { $0.words(of: id, in: lines) })
            }.value
            (clips, words) = found
        }
        .onDisappear { player.stop() }
    }

    @ViewBuilder private var face: some View {
        if speaker.personId == nil {
            Image(systemName: "waveform").font(.system(size: 14, weight: .medium)).foregroundStyle(Color.kural)
                .frame(width: 32, height: 32).background(Color.kural.opacity(0.14), in: Circle())
        } else {
            Initial(name: speaker.name, size: 32)
        }
    }

    /// The clips, each with what is said in it.
    private var listen: some View {
        VStack(spacing: 0) {
            if let clips {
                ClipList(count: clips.count) { i, over in clip(i, clips[i], over) }
            } else {
                // As tall as three clips, so the popover needn't grow.
                Text("Finding clips").font(.small).foregroundStyle(.secondary).frame(maxWidth: .infinity, minHeight: 96)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading).padding(4)
        .background(Color.hover, in: RoundedRectangle(cornerRadius: 12))
        .disabled(model.live != nil)
        .help(model.live == nil ? "" : "You can listen after this recording")
    }

    private func clip(_ i: Int, _ clip: Clip, _ over: Bool) -> some View {
        let on = playing == i && player.playing
        let text = words.indices.contains(i) && !words[i].isEmpty ? words[i] : "Clip \(i + 1)"
        return Button {
            if on { player.stop() } else { play(i) }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: on ? "stop.fill" : "play.fill").font(.system(size: 9)).contentTransition(.symbolEffect(.replace))
                    .foregroundStyle(on ? Color.raised : .kural).frame(width: 22, height: 22)
                    .background(on ? Color.kural : .kural.opacity(0.14), in: Circle())
                Text(text).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                Text(Show.position(Double(clip.startMs) / 1000)).font(.small).monospacedDigit().foregroundStyle(.secondary)
            }
            .padding(.leading, 5).padding(.trailing, 8).frame(height: ClipList<EmptyView>.height)
            .background(on ? Color.kural.opacity(0.14) : over ? .hover : .clear, in: RoundedRectangle(cornerRadius: 8))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).animation(Motion.quick, value: on)
        .accessibilityLabel(on ? "Stop clip \(i + 1)" : "Play clip \(i + 1): \(text)")
    }

    private func field(_ prompt: String, _ text: Binding<String>) -> some View {
        TextField(prompt, text: text).textFieldStyle(.plain).padding(.horizontal, 12).frame(height: 32)
            .background(Color.hover, in: RoundedRectangle(cornerRadius: 8))
    }

    @ViewBuilder private func choices(_ candidates: Candidates) -> some View {
        let inPerson = meeting.mode == .micOnly
        if inPerson || !candidates.people.isEmpty || !candidates.guests.isEmpty || candidates.first == .new {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if inPerson, typed.isEmpty { choice(.me, "This is me") }
                    ForEach(candidates.guests, id: \.self) { choice(.guest($0), $0, hint: "invited") }
                    ForEach(candidates.people) { person in
                        choice(.person(person.id), person.shown, hint: hint(person))
                    }
                    if !typed.trimmingCharacters(in: .whitespaces).isEmpty {
                        choice(.new, candidates.taken ? "This is someone else" : "Add “\(typed)”")
                    }
                }
            }
            .frame(maxHeight: 144).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func hint(_ person: Person) -> String? {
        if speaker.suggestions.contains(where: { $0.personId == person.id }) { return "sounds similar" }
        return meeting.invited.contains { $0.localizedCaseInsensitiveCompare(person.name) == .orderedSame } ? "invited" : nil
    }

    private func choice(_ value: Candidates.Choice, _ text: String, hint: String? = nil) -> some View {
        Button {
            chosen = value
        } label: {
            HStack(spacing: 8) {
                switch value {
                case .new, .me:
                    Image(systemName: value == .me ? "person.fill" : "plus").font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Color.kural).frame(width: 22, height: 22).background(Color.kural.opacity(0.14), in: Circle())
                default: Initial(name: text, size: 22)
                }
                Text(text).lineLimit(1)
                if let hint { Text(hint).font(.small).foregroundStyle(.secondary) }
                Spacer()
                if chosen == value {
                    Image(systemName: "checkmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(Color.kural)
                }
            }
            .padding(.leading, 5).padding(.trailing, 8).frame(height: 32).modifier(RowBack(chosen: chosen == value))
        }
        .buttonStyle(.plain).accessibilityAddTraits(chosen == value ? .isSelected : [])
    }

    private func play(_ i: Int) {
        guard let engine = model.engine, model.live == nil, let clips else { return }
        playing = i
        player.play(meeting, from: clips[i].startMs, to: clips[i].endMs, with: engine)
    }

    private func save() {
        guard let who else { return }
        let done = model.act("\(speaker.name) is \(name)") {
            try $0.assignSpeakers(
                speakerIds: [speaker.id] + voices.filter { $0 != speaker.id }, who: who, remember: remember, agreed: remember)
        }
        if done { dismiss() }
    }
}
