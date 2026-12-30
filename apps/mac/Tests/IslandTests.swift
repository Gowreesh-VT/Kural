import Foundation
import Testing

@testable import Capture
@testable import Kural
@testable import KuralEngine

private let zoom = CallApp(id: "us.zoom.xos", name: "Zoom", folder: "")

@Test func offersBecomeAlertsWithoutNames() {
    let event = Upcoming(
        .init(id: "e", title: "Salary talk with Anu", start: Date(), end: Date() + 60, texts: ["https://meet.google.com/abc"], guests: []))!
    let call = Island.alert(.init(card: .record(zoom)))
    #expect(call == .init(kind: .call, about: zoom.id, title: "Zoom call started", body: "Click to record"))
    let soon = Island.alert(.init(soon: event))
    #expect(soon?.kind == .soon)
    // Notification Center keeps what it shows, so no meeting names.
    #expect(soon?.title == "Your next meeting is about to start")
    #expect(soon?.body == "Click to join and record")
    #expect(Island.alert(.init(followed: .init(id: "m", state: .ready)))?.about == "m")
    #expect(Island.alert(.init(followed: .init(id: "m", state: .processing))) == nil)
}

@Test func whatCannotWaitStaysInThePill() {
    #expect(Island.alert(.init(card: .starting(zoom, until: Date()))) == nil)
    #expect(Island.alert(.init(card: .stopping(until: nil), recording: true)) == nil)
    #expect(Island.alert(.init(recording: true)) == nil)
    #expect(Island.alert(.init(message: "x", followed: .init(id: "m", state: .ready))) == nil)
}

@Test func alertsAreRecognisedWhenClicked() {
    let alert = Island.Alert(kind: .call, about: "a b/c:d", title: "", body: "")
    #expect(Island.Alert.read(alert.id)?.0 == .call)
    #expect(Island.Alert.read(alert.id)?.1 == "a b/c:d")
    #expect(Island.Alert.read("else") == nil)
}
