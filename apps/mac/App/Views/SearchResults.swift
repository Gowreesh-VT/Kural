import KuralEngine
import SwiftUI

/// What was found in all meetings (PRD 9.8).
struct SearchResults: View {
    @Environment(AppModel.self) private var model
    @State private var hits: [Hit] = []
    @State private var searched: String?

    var body: some View {
        Group {
            if hits.isEmpty, let searched {
                EmptyPage(
                    "Nothing found",
                    model.who == nil ? "No meeting, note, line or person matches “\(searched)”." : "Nothing they said matches.",
                    "magnifyingglass")
            } else {
                List(Array(hits.enumerated()), id: \.offset) { _, hit in
                    Button {
                        model.show(hit.meetingId, line: hit.lineId)
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(Mark.text(hit.lineId == nil && !hit.inNotes ? hit.title : hit.text, unclear: [], find: searched ?? ""))
                                .font(.reading(14)).lineSpacing(3).lineLimit(3)
                            Text(detail(hit)).font(.small).foregroundStyle(.secondary).lineLimit(1)
                        }
                        .padding(.horizontal, 12).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading)
                        .modifier(RowBack())
                    }
                    .buttonStyle(.plain).listRowSeparator(.hidden)
                }
                .listStyle(.inset).scrollContentBackground(.hidden).contentMargins(.horizontal, 12, for: .scrollContent)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: "\(model.query)\n\(model.who ?? "")\n\(model.settings.letters)\n\(model.changes)") {
            try? await Task.sleep(for: .milliseconds(120))  // Until the typing pauses.
            guard !Task.isCancelled, let engine = model.engine else { return }
            let (query, letters) = (model.query.trimmingCharacters(in: .whitespaces), model.settings.letters)
            let who = model.who
            let found = await Task.detached {
                if let who { return (try? engine.searchPerson(personId: who, query: query, letters: letters)) ?? [] }
                return (try? engine.search(query: query, letters: letters)) ?? []
            }.value
            if !Task.isCancelled { (hits, searched) = (found, query) }
        }
    }

    private func detail(_ hit: Hit) -> String {
        let day = Show.day(Show.date(hit.startedAt))
        if hit.inNotes { return "Your notes · \(hit.title) · \(day)" }
        guard hit.lineId != nil else { return "\(day), \(Show.clock(hit.startedAt))" }
        return [hit.speaker, hit.title, "\(day), \(Show.clock(hit.startedAt + hit.startMs))"].compactMap { $0 }.joined(separator: " · ")
    }
}
