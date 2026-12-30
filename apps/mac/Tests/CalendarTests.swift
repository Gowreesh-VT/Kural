import Foundation
import Testing

@testable import Capture
@testable import Kural
@testable import KuralEngine

private let noon = Date(timeIntervalSince1970: 1_800_000_000)

private func entry(
    _ title: String = "Project sync", from: TimeInterval = 0, texts: [String] = ["https://meet.google.com/abc-defg-hij"],
    guests: [Upcoming.Guest] = [], allDay: Bool = false, cancelled: Bool = false
) -> Upcoming.Entry {
    .init(
        id: title, title: title, start: noon + from, end: noon + from + 1800, allDay: allDay, cancelled: cancelled, texts: texts,
        guests: guests)
}

private func guest(_ name: String?, _ mail: String? = nil, you: Bool = false, declined: Bool = false, room: Bool = false)
    -> Upcoming.Guest
{ .init(name: name, mail: mail, isYou: you, declined: declined, isRoom: room) }

@Test func onlyLinksToKnownCallServicesAreOpened() {
    func link(_ text: String) -> String? { Upcoming.link(in: [text])?.absoluteString }
    #expect(link("Join: https://meet.google.com/abc-defg-hij\nOr dial") == "https://meet.google.com/abc-defg-hij")
    #expect(link("<a href=\"https://us02web.zoom.us/j/123?pwd=x\">Zoom</a>") == "https://us02web.zoom.us/j/123?pwd=x")
    #expect(link("https://teams.microsoft.com/l/meetup-join/19%3a") != nil)
    #expect(link("Docs at https://meet.google.com.evil.example/abc and https://notzoom.us/j/1") == nil)
    #expect(link("http://meet.google.com/abc-defg-hij") == nil)
    #expect(link("https://zoom.us/pricing https://zoom.us/j/9") == "https://zoom.us/j/9")
    #expect(link("https://user@meet.google.com:8443/abc") == nil)
}

@Test func onlyRealMeetingsAreListed() {
    #expect(Upcoming(entry())?.title == "Project sync")
    #expect(Upcoming(entry(allDay: true)) == nil)
    #expect(Upcoming(entry(cancelled: true)) == nil)
    #expect(Upcoming(entry(texts: [])) == nil)
    #expect(Upcoming(entry(texts: [], guests: [guest("Me", you: true)])) == nil)
    #expect(Upcoming(entry(texts: [], guests: [guest("Anu")]))?.guests == ["Anu"])
    #expect(Upcoming(entry(guests: [guest("Me", you: true, declined: true), guest("Anu")])) == nil)
}

@Test func guestNamesAreReadable() {
    let all = [
        guest("Me", you: true), guest("Anu R"), guest("bala.kumar@example.com", "bala.kumar@example.com"),
        guest(nil, "x12y345@example.com"),
        guest("Room 4", room: true), guest("Dev", declined: true), guest("anu r"),
    ]
    #expect(Upcoming(entry(guests: all))?.guests == ["Anu R", "Bala Kumar"])
}

@Test func aRecordingTakesTheMeetingOnlyWhenThereIsOne() {
    let (a, b, later) = (Upcoming(entry("A"))!, Upcoming(entry("B", from: 600))!, Upcoming(entry("C", from: 7200))!)
    #expect(Upcoming.during(noon - 300, [a, later]) == a)
    #expect(Upcoming.during(noon + 1000, [a, b, later]) == nil)
    #expect(Upcoming.during(noon + 3600, [a, b, later]) == nil)
}

@Test func thePillOffersAMeetingJustBeforeItStarts() {
    let a = Upcoming(entry("A"))!
    #expect(Upcoming.soon(noon - 130, [a], not: []) == nil)
    #expect(Upcoming.soon(noon - 110, [a], not: []) == a)
    #expect(Upcoming.soon(noon - 50, [a], not: []) == a)
    #expect(Upcoming.soon(noon + 200, [a], not: []) == a)
    #expect(Upcoming.soon(noon + 400, [a], not: []) == nil)
    #expect(Upcoming.soon(noon, [a], not: [a.id]) == nil)
    var now = Pill.Facts(followed: .init(id: "m", state: .ready), soon: a)
    #expect(Pill(now) == .soon(a))
    now.recording = true
    #expect(Pill(now) == .recording)
}

@Test func invitedPeopleAreOfferedButNeverChosen() {
    func person(_ id: String, _ name: String) -> Person {
        Person(id: id, name: name, note: nil, isYou: false, meetings: 1, hasVoice: false)
    }
    let people = [person("1", "Anu"), person("2", "Priya"), person("3", "Bala")]
    let found = Candidates(typed: "", people: people, similar: ["2"], invited: ["bala", "Chitra", "Dev"], named: ["Dev"])
    #expect(found.people.map(\.id) == ["2", "3", "1"])
    #expect(found.guests == ["Chitra"])
    #expect(found.first == nil)
    #expect(Candidates(typed: "chi", people: people, similar: [], invited: ["Chitra"], named: []).guests == ["Chitra"])
}

@Test func meetingsAtTheSameTimeAreMarked() {
    let all = [entry("A"), entry("B", from: 1000), entry("C", from: 2800), entry("D", from: 9000)].map { Upcoming($0)! }
    #expect(Upcoming.overlapping(all) == ["A", "B"])
}

@Test func anUnansweredInvitationIsAMaybe() {
    var me = guest("Me", you: true)
    #expect(Upcoming(entry(guests: [me]))?.maybe == false)
    me.unsure = true
    #expect(Upcoming(entry(guests: [me, guest("Anu")]))?.maybe == true)
}
