import EventKit
import Foundation

/// A meeting in the user's calendar (PRD 9.13).
struct Upcoming: Equatable, Identifiable {
    struct Guest {
        var name: String?
        var mail: String?
        var isYou = false
        var declined = false
        /// Not answered yet, or "maybe".
        var unsure = false
        var isRoom = false
    }

    /// An event as the calendar has it.
    struct Entry {
        var id: String
        var title: String
        var start: Date
        var end: Date
        var allDay = false
        var cancelled = false
        /// Where a call link may be.
        var texts: [String] = []
        var guests: [Guest] = []
    }

    let id: String
    let title: String
    let start: Date
    let end: Date
    let link: URL?
    /// The user hasn't said yes.
    let maybe: Bool
    /// The other people, as far as their names are known.
    let guests: [String]

    /// `nil` if it isn't a meeting with someone.
    init?(_ entry: Entry) {
        let others = entry.guests.filter { !$0.isYou && !$0.isRoom }
        link = Self.link(in: entry.texts)
        guard !entry.allDay, !entry.cancelled, link != nil || !others.isEmpty, !entry.guests.contains(where: { $0.isYou && $0.declined })
        else { return nil }
        (id, start, end) = (entry.id, entry.start, entry.end)
        maybe = entry.guests.contains { $0.isYou && $0.unsure }
        let title = entry.title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        self.title = title.isEmpty ? "Meeting" : String(title.prefix(200))
        var seen = Set<String>()
        guests = others.filter { !$0.declined }.compactMap(Self.name).filter { seen.insert($0.lowercased()).inserted }
    }

    /// Anyone can send an invitation, so only links to known call services are used.
    static func link(in texts: [String]) -> URL? {
        for text in texts {
            for found in text.matches(of: #/https://[^\s<>"']+/#) {
                guard let url = URL(string: String(found.output)), let host = url.host()?.lowercased(), url.user() == nil, url.port == nil
                else { continue }
                func at(_ domain: String) -> Bool { host == domain || host.hasSuffix("." + domain) }
                let path = url.path().lowercased()
                let isCall =
                    host == "meet.google.com" && path.count > 1
                    || at("zoom.us") && ["/j/", "/my/", "/s/", "/w/"].contains(where: path.contains)
                    || host == "teams.microsoft.com" && (path.hasPrefix("/l/meetup-join") || path.hasPrefix("/meet/"))
                    || host == "teams.live.com" && path.hasPrefix("/meet/") || at("webex.com") && path.count > 1
                if isCall { return url }
            }
        }
        return nil
    }

    /// Calendars often have only an address. "bala.kumar@…" is close enough to offer as a name.
    private static func name(_ guest: Guest) -> String? {
        if let name = guest.name?.trimmingCharacters(in: .whitespaces), !name.isEmpty, !name.contains("@") { return name }
        guard let mail = guest.mail ?? guest.name, let local = mail.split(separator: "@").first else { return nil }
        let parts = local.split { "._-+".contains($0) }
        guard !parts.isEmpty, parts.allSatisfy({ $0.count > 1 && $0.allSatisfy(\.isLetter) }) else { return nil }
        return parts.map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
    }

    /// The meeting going on at this time. With two at once nobody knows which it is.
    static func during(_ now: Date, _ all: [Upcoming]) -> Upcoming? {
        let on = all.filter { $0.start.addingTimeInterval(-600) <= now && now < $0.end }
        return on.count == 1 ? on[0] : nil
    }

    /// The ids of meetings that share some time with another one.
    static func overlapping(_ all: [Upcoming]) -> Set<String> {
        Set(all.filter { one in all.contains { $0.id != one.id && $0.start < one.end && one.start < $0.end } }.map(\.id))
    }

    static func soon(_ now: Date, _ all: [Upcoming], not dismissed: Set<String>) -> Upcoming? {
        all.first { !dismissed.contains($0.id) && (-120...300).contains(now.timeIntervalSince($0.start)) }
    }

    var service: String? {
        guard let host = link?.host() else { return nil }
        return host.contains("google") ? "Google Meet" : host.contains("zoom") ? "Zoom" : host.contains("teams") ? "Teams" : "Webex"
    }
}

/// Reads the calendars that are already on this Mac, such as a Google account's. Never writes.
enum CalendarReader {
    private static let store = EKEventStore()

    static var allowed: Bool { EKEventStore.authorizationStatus(for: .event) == .fullAccess }

    static func ask() async -> Bool { (try? await store.requestFullAccessToEvents()) ?? false }

    /// What isn't over yet, today and tomorrow. Not for the main thread.
    static func read(_ now: Date = Date()) -> [Upcoming] {
        guard allowed, let end = Calendar.current.date(byAdding: .day, value: 2, to: Calendar.current.startOfDay(for: now)) else {
            return []
        }
        var seen = Set<String>()
        return store.events(matching: store.predicateForEvents(withStart: now, end: end, calendars: nil))
            .sorted { $0.startDate < $1.startDate }.compactMap { Upcoming(entry($0)) }
            // The same meeting can be in two calendars.
            .filter { $0.end > now && seen.insert("\($0.title)\($0.start)").inserted }
    }

    private static func entry(_ event: EKEvent) -> Upcoming.Entry {
        .init(
            id: "\(event.calendarItemIdentifier) \(event.startDate.timeIntervalSince1970)", title: event.title ?? "",
            start: event.startDate, end: event.endDate, allDay: event.isAllDay, cancelled: event.status == .canceled,
            texts: [event.url?.absoluteString, event.location, event.notes].compactMap { $0 },
            guests: (event.attendees ?? []).map { guest in
                let url = guest.url.absoluteString
                return .init(
                    name: guest.name, mail: url.hasPrefix("mailto:") ? String(url.dropFirst(7)).removingPercentEncoding : nil,
                    isYou: guest.isCurrentUser, declined: guest.participantStatus == .declined,
                    unsure: [.pending, .tentative].contains(guest.participantStatus),
                    isRoom: guest.participantType == .room || guest.participantType == .resource)
            })
    }
}
