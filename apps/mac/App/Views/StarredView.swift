import KuralEngine
import SwiftUI

/// Starred moments of all meetings (ORG-1).
struct StarredView: View {
    @Environment(AppModel.self) private var model
    @State private var stars: [Moment] = []
    @State private var loaded = false

    var body: some View {
        VStack(spacing: 0) {
            PageHead("Starred", stars.isEmpty ? nil : "\(stars.count)")
            if stars.isEmpty, loaded {
                EmptyPage(
                    "Nothing starred yet",
                    "Press \(Shortcut.show(model.settings.starShortcut)) during a call to star what was just said. Or right-click any line.",
                    "star")
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) { ForEach(stars, id: \.id, content: row) }
                        .padding(.horizontal, 16).padding(.bottom, 24)
                }
            }
        }
        .task(id: "\(model.changes) \(model.settings.letters)") {
            guard let engine = model.engine else { return }
            let letters = model.settings.letters
            let new = await Task.detached { (try? engine.moments(meetingId: nil, letters: letters)) ?? [] }.value
            withAnimation(loaded ? Motion.smooth : nil) { (stars, loaded) = (new, true) }
        }
    }

    private func row(_ star: Moment) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: "star.fill").font(.system(size: 11)).foregroundStyle(Color.kural).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(star.lineId == nil ? "The transcript isn't ready yet" : star.text).font(.reading(14)).lineSpacing(3).lineLimit(3)
                    .foregroundStyle(star.lineId == nil ? .secondary : .primary)
                Text(
                    [star.speaker, star.title, "\(Show.day(Show.date(star.startedAt))), \(Show.clock(star.startedAt + star.atMs))"]
                        .compactMap { $0 }.joined(separator: " · ")
                )
                .font(.small).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12).padding(.vertical, 10).modifier(RowBack())
        .onTapGesture { model.show(star.meetingId, line: star.lineId) }
        .contextMenu { if let line = star.lineId { Button("Remove Star") { model.star(line, false) } } }
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isButton)
        .accessibilityAction { model.show(star.meetingId, line: star.lineId) }
    }
}
