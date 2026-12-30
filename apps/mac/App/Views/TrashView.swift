import KuralEngine
import SwiftUI

/// Deleted meetings, kept for 30 days (BAK-7).
struct TrashView: View {
    @Environment(AppModel.self) private var model
    @State private var meetings: [Meeting] = []
    @State private var deleting: Meeting?

    var body: some View {
        VStack(spacing: 0) {
            PageHead("Trash", meetings.isEmpty ? nil : "Deleted for good after 30 days")
            if meetings.isEmpty {
                EmptyPage("Trash is empty", "Deleted meetings stay here for 30 days.", "trash")
            } else {
                List(meetings, id: \.id) { row($0) }.listStyle(.inset).scrollContentBackground(.hidden).contentMargins(
                    .horizontal, 32, for: .scrollContent)
            }
        }
        .task(id: model.changes) {
            let new = (try? model.engine?.listTrash()) ?? []
            withAnimation(meetings.isEmpty ? nil : Motion.smooth) { meetings = new }
        }
        .confirmationDialog(
            "Delete “\(deleting?.title ?? "")” now?",
            isPresented: Binding {
                deleting != nil
            } set: {
                if !$0 { deleting = nil }
            }, presenting: deleting
        ) { meeting in
            Button("Delete Now", role: .destructive) { model.deleteNow(meeting) }
        } message: { _ in
            Text("The transcript and recording are deleted. This can't be undone. Backups from earlier days may still hold the transcript.")
        }
    }

    private func row(_ meeting: Meeting) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(meeting.title).font(.strong)
                Text("\(Show.day(Show.date(meeting.startedAt))) · \(Show.length(meeting.durationMs)) · \(left(meeting))")
                    .font(.small).foregroundStyle(.secondary)
            }
            Spacer()
            Button("Restore") { model.restore(meeting) }
            Button("Delete Now…", role: .destructive) { deleting = meeting }
        }
        .padding(.vertical, 6).padding(.horizontal, 12)
    }

    private func left(_ meeting: Meeting) -> String {
        let gone = Date().timeIntervalSince(Show.date(meeting.deletedAt ?? 0)) / 86400
        let days = max(1, Int((30 - gone).rounded(.up)))
        return days == 1 ? "1 day left" : "\(days) days left"
    }
}
