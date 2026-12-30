import SwiftUI

/// Today's and tomorrow's meetings from the calendar (CAL-2).
struct UpcomingView: View {
    @Environment(AppModel.self) private var model
    @State private var all = false
    private let few = 3
    private var clashes: Set<String> { Upcoming.overlapping(model.upcoming) }

    var body: some View {
        let shown = all ? model.upcoming : Array(model.upcoming.prefix(few))
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Coming up").font(.tiny).foregroundStyle(.secondary).accessibilityAddTraits(.isHeader)
                Spacer()
                if model.upcoming.count > few {
                    Button(all ? "Show Fewer" : "Show All \(model.upcoming.count)") { withAnimation(Motion.smooth) { all.toggle() } }
                        .buttonStyle(.plain).font(.tiny).foregroundStyle(Color.kural)
                }
            }
            .padding(.horizontal, 12).padding(.top, 4).padding(.bottom, 8)
            TimelineView(.periodic(from: .now, by: 30)) { now in
                VStack(spacing: 2) {
                    if !model.upcoming.contains(where: { Calendar.current.isDate($0.start, inSameDayAs: now.date) }) {
                        Label("Nothing more today", systemImage: "checkmark").font(.small).foregroundStyle(.secondary)
                            .padding(.vertical, 9).padding(.horizontal, 12).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    ForEach(shown) { row($0, now.date) }
                }
            }
            .padding(4).background(Color.group, in: RoundedRectangle(cornerRadius: 12))
        }
        .padding(.bottom, 12)
    }

    private func row(_ event: Upcoming, _ now: Date) -> some View {
        let waiting = model.joining == event
        return HStack(spacing: 16) {
            Text(event.start.formatted(date: .omitted, time: .shortened)).font(.small).monospacedDigit().foregroundStyle(.secondary)
                .frame(width: 60, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(event.title).font(.strong).lineLimit(1)
                    if clashes.contains(event.id) {
                        Text("Overlaps").font(.tiny).foregroundStyle(Color.warning).help("Another meeting is at the same time")
                    }
                }
                Text(waiting ? "Recording starts when the call does" : detail(event, now)).font(.small).foregroundStyle(.secondary)
                    .lineLimit(1)
                    .contentTransition(.opacity)
            }
            Spacer()
            if model.live == nil {
                if waiting {
                    Button("Cancel") { model.joining = nil }
                    Button("Record Now") { model.record(event: event) }
                } else if event.link == nil {
                    Button("Record") { model.join(event) }
                } else {
                    Button("Join and Record") { model.join(event) }
                }
            }
        }
        .opacity(event.maybe && !waiting ? 0.6 : 1)
        .padding(.vertical, 9).padding(.horizontal, 12).animation(Motion.quick, value: waiting)
        .accessibilityElement(children: .contain).accessibilityLabel("\(event.title), \(detail(event, now))")
    }

    private func detail(_ event: Upcoming, _ now: Date) -> String {
        let minutes = Int((event.start.timeIntervalSince(now) / 60).rounded(.up))
        let when =
            Calendar.current.isDate(event.start, inSameDayAs: now)
            ? minutes <= 0 ? "Now" : minutes < 60 ? "In \(minutes) min" : nil : "Tomorrow"
        let people = event.guests.count > 3 ? event.guests.prefix(2) + ["+\(event.guests.count - 2)"] : event.guests[...]
        return [when, event.maybe ? "Not accepted yet" : nil, event.service, people.isEmpty ? nil : people.joined(separator: ", ")]
            .compactMap { $0 }.joined(separator: " · ")
    }
}
