import Capture
import Foundation

/// Decides when to offer to record a call, and when to offer to stop (PRD 9.3). It only looks at
/// what it is given, so it can be tested without a call.
struct CallWatch {
    enum Card: Equatable {
        case record(CallApp)
        /// Records at that time unless the user says no.
        case starting(CallApp, until: Date)
        /// Stops at that time. `nil` while the others can still be heard.
        case stopping(until: Date?)
        case quiet
        /// Another call began while this one is being recorded.
        case switching(CallApp)
    }

    enum Action: Equatable { case record(CallApp), stop }

    struct Seen {
        var now: Date
        /// Known call apps and browsers that are using the microphone.
        var inCall: [CallApp] = []
        /// What is being recorded, or `nil`.
        var recording: Source?
        var paused = false
        /// When the call, or anyone at all, was last loud enough to be talking.
        var heardCall: Date?
        var heardAny: Date?
        var detect = true
        var autoStart = false
        var neverAsk: Set<String> = []
    }

    private(set) var card: Card?

    /// A call must last this long to be offered, and a break this long ends it.
    private static let settle: TimeInterval = 3
    private static let left: TimeInterval = 5
    private static let countdown: TimeInterval = 10
    private static let stopAfter: TimeInterval = 15
    private static let quietAfter: TimeInterval = 600

    private var since: [String: Date] = [:]
    private var last: [String: Date] = [:]
    /// Calls the user has already said something about.
    private var answered: Set<String> = []
    /// The app whose call is being recorded.
    private var following: String?
    private var leftAt: Date?
    /// Apps that had the microphone when the recording began. They aren't new calls.
    private var before: Set<String>?
    private var kept = false
    private var quietFrom: Date?
    private var now = Date.distantPast

    /// The user doesn't want what the card offers.
    mutating func dismiss() {
        switch card {
        case .record(let app), .starting(let app, _), .switching(let app): answered.insert(app.id)
        case .stopping: kept = true
        case .quiet: quietFrom = now
        case nil: break
        }
        card = nil
    }

    mutating func step(_ seen: Seen) -> Action? {
        now = seen.now
        for app in seen.inCall {
            since[app.id] = since[app.id] ?? now
            last[app.id] = now
        }
        for (id, time) in last where now.timeIntervalSince(time) >= Self.left {
            (since[id], last[id]) = (nil, nil)
            answered.remove(id)
        }
        if let source = seen.recording { return during(source, seen) }
        (following, leftAt, kept, quietFrom, before) = (nil, nil, false, nil, nil)
        return offer(seen)
    }

    private mutating func offer(_ seen: Seen) -> Action? {
        let offers = seen.inCall.filter { app in
            seen.detect && !seen.neverAsk.contains(app.id) && !answered.contains(app.id)
                && now.timeIntervalSince(since[app.id] ?? now) >= Self.settle
        }
        switch card {
        case .record(let app) where offers.contains(app): break
        case .starting(let app, let until) where offers.contains(app):
            guard now >= until else { break }
            answered.insert(app.id)
            card = nil
            return .record(app)
        default:
            card = offers.first.map { seen.autoStart ? .starting($0, until: now.addingTimeInterval(Self.countdown)) : .record($0) }
        }
        return nil
    }

    private mutating func during(_ source: Source, _ seen: Seen) -> Action? {
        let old = before ?? Set(seen.inCall.map(\.id))
        before = old
        answered.formUnion(seen.inCall.map(\.id).filter(old.contains))
        switch card {
        case .record, .starting: card = nil
        default: break
        }
        switch source {
        case .app(let app): following = seen.inCall.contains(app) || following == app.id ? app.id : nil
        case .everything: following = following ?? seen.inCall.first?.id
        case .nothing: following = nil
        }
        if let following { answered.insert(following) }
        // While the first call is ending, that question comes first.
        let next = following == nil ? nil : seen.inCall.first { isNew($0, seen) }
        switch card {
        case .switching(let app) where app != next: card = nil
        case nil: card = next.map(Card.switching)
        default: break
        }

        if let following, !seen.inCall.contains(where: { $0.id == following }) {
            if !kept, stopNow(seen) {
                self.following = nil
                card = nil
                return .stop
            }
        } else {
            (leftAt, kept) = (nil, false)
            if case .stopping = card { card = nil }
        }

        if seen.paused { quietFrom = now }
        quietFrom = max(quietFrom ?? now, seen.heardAny ?? .distantPast)
        let quiet = now.timeIntervalSince(quietFrom ?? now) >= Self.quietAfter
        if card == .quiet, !quiet { card = nil }
        if card == nil, quiet { card = .quiet }
        return nil
    }

    private func isNew(_ app: CallApp, _ seen: Seen) -> Bool {
        seen.detect && !answered.contains(app.id) && !seen.neverAsk.contains(app.id)
            && now.timeIntervalSince(since[app.id] ?? now) >= Self.settle
    }

    /// The call app has let go of the microphone. Some also do that when the user mutes, so the
    /// time runs only while nobody else can be heard.
    private mutating func stopNow(_ seen: Seen) -> Bool {
        leftAt = leftAt ?? now
        let talking = seen.heardCall.map { now.timeIntervalSince($0) < Self.left } ?? false
        if case .stopping(let until) = card {
            if talking {
                card = .stopping(until: nil)
            } else if let until {
                return now >= until
            } else {
                card = .stopping(until: now.addingTimeInterval(Self.stopAfter))
            }
        } else if now.timeIntervalSince(leftAt ?? now) >= Self.left {
            card = .stopping(until: talking ? nil : now.addingTimeInterval(Self.stopAfter))
        }
        return false
    }
}

/// Counts offers to record that got no answer, app by app, so Kural can stop asking.
struct Offers: Codable, Equatable {
    private var ignored: [String: Int] = [:]
    private static let enough = 3

    /// True when it is time to ask whether to go on asking.
    mutating func unanswered(_ app: String) -> Bool {
        ignored[app, default: 0] += 1
        return ignored[app, default: 0] >= Self.enough
    }

    mutating func forget(_ app: String) { ignored[app] = nil }
}
