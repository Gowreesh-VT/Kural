import AppKit
import UserNotifications

/// Puts Kural's offers in Mac notifications. Dynamic Island apps such as Vorssaint show those
/// around the camera, so Kural needs nothing from them and they can update on their own.
enum Island {
    struct Alert: Equatable {
        enum Kind: String { case call, soon, ready, failed }
        let kind: Kind
        /// The app, calendar event or meeting.
        let about: String
        let title: String
        let body: String

        var id: String { "\(kind.rawValue):\(about)" }

        static func read(_ id: String) -> (Kind, String)? {
            let parts = id.split(separator: ":", maxSplits: 1)
            guard parts.count == 2, let kind = Kind(rawValue: String(parts[0])) else { return nil }
            return (kind, String(parts[1]))
        }
    }

    /// Only what a single click can answer. Countdowns need their own buttons. Notification Center
    /// keeps what it shows, so no meeting or person is named.
    static func alert(_ now: Pill.Facts) -> Alert? {
        switch Pill(now) {
        case .card(.record(let app)): .init(kind: .call, about: app.id, title: "\(app.name) call started", body: "Click to record")
        case .soon(let event):
            .init(
                kind: .soon, about: event.id, title: "Your next meeting is about to start",
                body: event.link == nil ? "Click to record" : "Click to join and record")
        case .ready(let id): .init(kind: .ready, about: id, title: "Transcript ready", body: "Click to open")
        case .failed(let id): .init(kind: .failed, about: id, title: "The transcript didn't finish", body: "Click to open")
        default: nil
        }
    }
}

/// Sends the notifications and hears about clicks.
@MainActor
final class IslandSender: NSObject, UNUserNotificationCenterDelegate {
    /// `nil` in tests, which have no app bundle.
    private let center: UNUserNotificationCenter? = Bundle.main.bundleIdentifier == nil ? nil : .current()
    private let clicked: (Island.Alert.Kind, String) -> Void

    init(_ clicked: @escaping (Island.Alert.Kind, String) -> Void) {
        self.clicked = clicked
        super.init()
        center?.delegate = self
    }

    func ask() async -> Bool { (try? await center?.requestAuthorization(options: [.alert])) ?? false }

    /// Says whether macOS took it.
    func send(_ alert: Island.Alert) async -> Bool {
        guard let center else { return false }
        let settings = await center.notificationSettings()
        guard settings.authorizationStatus == .authorized, settings.alertStyle != .none else { return false }
        let content = UNMutableNotificationContent()
        (content.title, content.body) = (alert.title, alert.body)
        return (try? await center.add(UNNotificationRequest(identifier: alert.id, content: content, trigger: nil))) != nil
    }

    func remove(_ alert: Island.Alert) {
        center?.removeDeliveredNotifications(withIdentifiers: [alert.id])
        center?.removePendingNotificationRequests(withIdentifiers: [alert.id])
    }

    nonisolated func userNotificationCenter(_: UNUserNotificationCenter, willPresent _: UNNotification) async
        -> UNNotificationPresentationOptions
    { [.banner, .list] }

    nonisolated func userNotificationCenter(_: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
            let (kind, about) = Island.Alert.read(response.notification.request.identifier)
        else { return }
        await MainActor.run { clicked(kind, about) }
    }
}
