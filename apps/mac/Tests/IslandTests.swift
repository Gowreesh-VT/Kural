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

@Test func theIslandIsToldOnlyTheTime() throws {
    #expect(IslandLink.Status(nil).state == .idle)
    var live = Live(
        id: "m", title: "Salary talk with Anu", using: .app(zoom), asked: .app(zoom), before: 12, since: Date(timeIntervalSince1970: 100))
    #expect(IslandLink.Status(live).state == .recording)
    live.paused = true
    let status = IslandLink.Status(live)
    #expect(status.state == .paused && status.before == 12 && status.since == 100)
    let sent = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(status)) as? [String: Any])
    #expect(Set(sent.keys) == ["state", "before", "since"])
}

/// Connects the way the island app does.
private func knock(_ file: URL) -> Int32? {
    let client = socket(AF_UNIX, SOCK_STREAM, 0)
    guard var address = IslandLink.address(file.path) else { return nil }
    let done = withUnsafePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(client, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
    }
    _ = fcntl(client, F_SETFL, O_NONBLOCK)
    return done == 0 ? client : nil
}

private func hear(_ client: Int32) -> String {
    var bytes = [UInt8](repeating: 0, count: 512)
    let count = read(client, &bytes, bytes.count)
    return count > 0 ? String(decoding: bytes[..<count], as: UTF8.self) : ""
}

@MainActor @Test func theIslandHearsTheTimeAndCanStop() async throws {
    let file = URL(filePath: "/tmp/kural-\(UUID().uuidString.prefix(8)).sock")
    defer { unlink(file.path) }
    var (heard, there) = ([IslandLink.Command](), [Bool]())
    let link = IslandLink(file, trusts: { _ in true }, connected: { there.append($0) }, heard: { heard.append($0) })
    #expect(try FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions] as? Int == 0o600)
    let client = try #require(knock(file))
    try await Task.sleep(for: .milliseconds(100))
    #expect(hear(client).contains("idle") && there == [true])

    link.status = .init(Live(id: "m", title: "", using: .everything, asked: .everything))
    #expect(hear(client).contains("recording"))
    link.sound(0.456)
    #expect(hear(client) == "{\"level\":0.46}\n")
    _ = "nonsense\nsto".withCString { write(client, $0, strlen($0)) }
    try await Task.sleep(for: .milliseconds(100))
    #expect(heard.isEmpty)
    _ = "p\n".withCString { write(client, $0, strlen($0)) }
    try await Task.sleep(for: .milliseconds(100))
    #expect(heard == [.stop])

    close(client)
    try await Task.sleep(for: .milliseconds(100))
    #expect(there == [true, false])
}

@MainActor @Test func strangersAreTurnedAway() async throws {
    let file = URL(filePath: "/tmp/kural-\(UUID().uuidString.prefix(8)).sock")
    defer { unlink(file.path) }
    var heard = [IslandLink.Command]()
    // The real check: this test isn't the owner's island app.
    let link = IslandLink(file, connected: { _ in Issue.record("let a stranger in") }, heard: { heard.append($0) })
    let client = try #require(knock(file))
    _ = "record\n".withCString { write(client, $0, strlen($0)) }
    try await Task.sleep(for: .milliseconds(200))
    #expect(heard.isEmpty && hear(client).isEmpty)
    _ = link
}

@Test func thePillLeavesTheTimerToTheIsland() {
    let recording = Pill.Facts(recording: true)
    #expect(Pill.shown(recording, island: true) == .hidden)
    #expect(Pill.shown(recording, island: false) == .recording)
    // The island can't ask or tell these.
    #expect(Pill.shown(.init(message: "x"), island: true) == .said("x"))
}
