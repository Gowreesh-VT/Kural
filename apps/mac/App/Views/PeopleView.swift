import Capture
import KuralEngine
import SwiftUI

/// Everyone Kural knows (PRD 8.5).
struct PeopleView: View {
    @Environment(AppModel.self) private var model
    @State private var renaming: Person?
    @State private var losingVoice: Person?
    @State private var deleting: Person?

    var body: some View {
        VStack(spacing: 0) {
            PageHead("People", model.people.isEmpty ? nil : "\(model.people.count)")
            if model.people.isEmpty {
                EmptyPage("No people yet", "Open a meeting and choose “Who is this?” beside a speaker.", "person.2")
            } else {
                List(model.people) { row($0) }.listStyle(.inset).scrollContentBackground(.hidden).contentMargins(
                    .horizontal, 32, for: .scrollContent)
            }
        }
        .sheet(item: $renaming) { RenameView(person: $0) }
        .confirmationDialog(
            "Delete the saved voice of \(losingVoice?.shown ?? "")?", isPresented: shown($losingVoice), presenting: losingVoice
        ) { person in
            Button("Delete Voice", role: .destructive) { model.deleteVoice(person) }
        } message: { _ in
            Text("Kural won't recognise them in new meetings. This can't be undone.")
        }
        .confirmationDialog("Delete \(deleting?.shown ?? "")?", isPresented: shown($deleting), presenting: deleting) { person in
            Button("Delete Person", role: .destructive) { model.deletePerson(person) }
        } message: { _ in
            Text("Their name and saved voice are deleted. What they said stays, as “Speaker 1” and so on. This can't be undone.")
        }
    }

    private func shown(_ person: Binding<Person?>) -> Binding<Bool> {
        Binding {
            person.wrappedValue != nil
        } set: {
            if !$0 { person.wrappedValue = nil }
        }
    }

    private func row(_ person: Person) -> some View {
        HStack(spacing: 12) {
            Initial(name: person.shown, size: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(person.shown).font(.strong)
                Text(person.meetings == 1 ? "1 meeting" : "\(person.meetings) meetings").font(.small).foregroundStyle(.secondary)
            }
            Spacer()
            if person.hasVoice { Label("Voice saved", systemImage: "waveform").font(.small).foregroundStyle(.secondary) }
            Menu("Actions for \(person.shown)", systemImage: "ellipsis") {
                Button("What They Said") {
                    model.go(.meetings)
                    model.who = person.id
                }
                .disabled(person.meetings == 0)
                if !person.isYou {
                    Button("Rename…") { renaming = person }
                    Menu("Same Person As") {
                        ForEach(model.people.filter { $0.id != person.id }) { other in
                            Button(other.shown) {
                                model.act("Joined \(person.shown) and \(other.shown)") {
                                    try $0.mergePeople(from: person.id, into: other.id)
                                }
                            }
                        }
                    }
                    Divider()
                }
                if person.hasVoice { Button("Delete Saved Voice…", role: .destructive) { losingVoice = person } }
                if !person.isYou { Button("Delete Person…", role: .destructive) { deleting = person } }
            }
            .menuStyle(.button).buttonStyle(IconButton()).menuIndicator(.hidden).fixedSize()
        }
        .padding(.vertical, 6).padding(.horizontal, 12).alignmentGuide(.listRowSeparatorLeading) { _ in 56 }
    }
}

private struct RenameView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let person: Person
    @State private var name = ""
    @State private var note = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Rename \(person.shown)").font(.heading)
            TextField("Name", text: $name)
            TextField("Note, if two people share a name", text: $note)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Rename") {
                    let done = model.act("Renamed \(person.shown)") {
                        try $0.renamePerson(personId: person.id, name: name, note: note.isEmpty ? nil : note)
                    }
                    if done { dismiss() }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .textFieldStyle(.roundedBorder).padding(20).frame(width: 340)
        .onAppear { (name, note) = (person.name, person.note ?? "") }
    }
}

/// Records the user's own voice for 10 seconds (PRD 7.1, step 7).
struct VoiceSample: View {
    @Environment(AppModel.self) private var model
    @State private var problem: String?

    private var saved: Person? { model.people.first { $0.isYou && $0.hasVoice } }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                if model.sampling {
                    ProgressView().controlSize(.small)
                    Text("Listening for 10 seconds. Keep talking…")
                } else {
                    if saved != nil { Label("Saved", systemImage: "checkmark").foregroundStyle(.secondary) }
                    Button(saved == nil ? "Record" : "Record Again") {
                        problem = nil
                        Task { problem = await model.sampleVoice() }
                    }
                    if let saved { Button("Delete") { model.deleteVoice(saved) } }
                }
            }
            if let problem { Text(problem).font(.small).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
        }
        .disabled(model.live != nil || !model.canTranscribe)
    }
}

/// Collects sound from a background queue.
final class Sample: @unchecked Sendable {
    private let lock = NSLock()
    private var audio: [Int16] = []

    var outlet: Outlet {
        Outlet(
            sound: { [self] track, _, new in if track == .mic { lock.withLock { audio += new } } },
            interrupted: { _, _ in }, using: { _ in }, broken: { _, _ in })
    }

    func take() -> [Int16] {
        lock.withLock {
            defer { audio = [] }
            return audio
        }
    }
}
