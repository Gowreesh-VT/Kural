import KuralEngine
import SwiftUI

/// Names and terms that Kural should write correctly (PRD 9.9).
struct DictionaryView: View {
    @Environment(AppModel.self) private var model
    @State private var terms: [Term] = []
    @State private var editing: Draft?
    @State private var find = ""

    private var shown: [Term] {
        let text = find.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? terms : terms.filter { ([$0.term] + $0.misheard).contains { $0.localizedStandardContains(text) } }
    }

    struct Draft: Identifiable {
        var term: Term?
        let id = UUID()
    }

    var body: some View {
        VStack(spacing: 0) {
            PageHead(title: "Dictionary", detail: terms.isEmpty ? nil : "\(terms.count)") {
                if terms.count > 5 { SearchField(prompt: "Find a word", text: $find).frame(maxWidth: 200) }
                Button("Add Word", systemImage: "plus") { editing = Draft() }
            }
            if terms.isEmpty {
                EmptyPage("No words yet", "Add names, projects and terms that Kural gets wrong.", "character.book.closed")
            } else if shown.isEmpty {
                EmptyPage("Nothing found", "No word matches “\(find)”.", "magnifyingglass")
            } else {
                List(shown, id: \.id) { row($0) }.listStyle(.inset).scrollContentBackground(.hidden).contentMargins(
                    .horizontal, 32, for: .scrollContent)
            }
        }
        .task(id: model.changes) {
            let new = (try? model.engine?.listTerms()) ?? []
            withAnimation(terms.isEmpty ? nil : Motion.smooth) { terms = new }
        }
        .sheet(item: $editing) { TermView(term: $0.term) }
    }

    private func row(_ term: Term) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(term.term).font(.strong)
                if !term.misheard.isEmpty {
                    Text("Often heard as \(term.misheard.joined(separator: ", "))").font(.small).foregroundStyle(.secondary)
                }
            }
            Spacer()
            if term.learned { Text("Learned").font(.small).foregroundStyle(.secondary).help("Kural learned this from an edit you made") }
            Menu("Actions for \(term.term)", systemImage: "ellipsis") {
                Button("Edit…") { editing = Draft(term: term) }
                Button("Delete", role: .destructive) { model.act("Deleted “\(term.term)”") { try $0.deleteTerm(id: term.id) } }
            }
            .menuStyle(.button).buttonStyle(IconButton()).menuIndicator(.hidden).fixedSize()
        }
        .padding(.vertical, 6).padding(.horizontal, 12)
    }
}

private struct TermView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let term: Term?
    @State private var text = ""
    @State private var misheard = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(term == nil ? "Add a Word" : "Edit Word").font(.heading)
            TextField("Correct spelling", text: $text)
            VStack(alignment: .leading, spacing: 4) {
                TextField("Often misheard as (optional)", text: $misheard)
                Text("Separate them with commas. Use the Tamil letters if Kural writes it in Tamil.")
                    .font(.small).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Text("Past meetings are corrected too, except for lines you edited.").font(.small).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Save") {
                    let others = misheard.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                    if model.act("Saved “\(text)”", { try $0.saveTerm(id: term?.id, term: text, misheard: others) }) { dismiss() }
                }
                .keyboardShortcut(.defaultAction).disabled(text.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .textFieldStyle(.roundedBorder).padding(20).frame(width: 380)
        .onAppear { if let term { (text, misheard) = (term.term, term.misheard.joined(separator: ", ")) } }
    }
}
