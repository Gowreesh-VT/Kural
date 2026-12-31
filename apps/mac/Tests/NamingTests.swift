import Foundation
import SwiftUI
import Testing

@testable import Kural
@testable import KuralEngine

private func person(_ id: String, _ name: String, you: Bool = false) -> Person {
    Person(id: id, name: name, note: nil, isYou: you, meetings: 1, hasVoice: false)
}

private let known = [person("me", "You", you: true), person("1", "Anu"), person("2", "Priya"), person("3", "Priyanka")]

@Test func aNameThatExistsIsOfferedFirst() {
    let found = Candidates(typed: " priya ", people: known, similar: ["3"])
    #expect(found.people.map(\.id) == ["2", "3"])
    #expect(found.taken && found.first == .person("2"))
}

@Test func aNewNameIsNew() {
    let found = Candidates(typed: "Bala", people: known, similar: [])
    #expect(found.people.isEmpty && !found.taken && found.first == .new)
}

@Test func withoutANameSimilarVoicesComeFirstAndNobodyIsChosen() {
    let found = Candidates(typed: "", people: known, similar: ["3", "1"])
    #expect(found.people.map(\.id) == ["3", "1"])
    #expect(found.first == nil)
}

@Test func peopleFromOtherMeetingsAreOfferedOnlyWhenTheirNameIsTyped() {
    #expect(Candidates(typed: "", people: known, similar: []).people.isEmpty)
    #expect(Candidates(typed: "", people: known, similar: [], named: ["Anu"]).people.map(\.id) == ["1"])
    #expect(Candidates(typed: "pri", people: known, similar: [], named: ["Anu"]).people.map(\.id) == ["2", "3"])
}

@Test func twoVoicesOfOnePersonReadAsOne() {
    func line(_ id: String, _ speaker: String, _ start: Int64) -> Line {
        Line(
            id: id, speaker: speaker, speakerId: speaker, startMs: start, endMs: start + 900, text: "x", failed: false, overlap: false,
            changed: false, unclear: [])
    }
    func speaker(_ id: String, _ person: String?) -> Speaker {
        Speaker(
            id: id, name: id, label: id, personId: person, isYou: false, source: nil, likeness: nil, talkedMs: 0, remembered: false,
            suggestions: [])
    }
    let lines = [line("a", "s1", 0), line("b", "s2", 1000), line("c", "s3", 2000)]
    #expect(TranscriptRow.rows(lines, [], [speaker("s1", "p"), speaker("s2", "p"), speaker("s3", nil)]).count == 2)
    #expect(TranscriptRow.rows(lines, [], [speaker("s1", nil), speaker("s2", nil), speaker("s3", nil)]).count == 3)
}

@Test func savedVoicesOpenOnlyWithTheirKey() throws {
    // Its own key, which is removed again.
    let service = "Kural test \(UUID().uuidString)"
    defer { SecItemDelete([kSecClass: kSecClassGenericPassword, kSecAttrService: service] as CFDictionary) }
    let voice = Data((0..<1024).map { UInt8($0 % 251) })
    #expect(VoiceKey(service: service).unseal(sealed: voice) == nil)
    let sealed = try #require(VoiceKey(service: service).seal(plain: voice))
    #expect(sealed.range(of: voice.prefix(16)) == nil)
    #expect(VoiceKey(service: service).unseal(sealed: sealed) == voice)
    #expect(VoiceKey(service: service).unseal(sealed: Data(sealed.dropLast())) == nil)
}

@Test func aClipShowsOnlyWhatThatVoiceSays() {
    func line(_ speaker: String, _ start: Int64, _ text: String) -> Line {
        Line(
            id: text, speaker: speaker, speakerId: speaker, startMs: start, endMs: start + 1000, text: text, failed: false,
            overlap: false, changed: false, unclear: [])
    }
    let lines = [
        line("a", 0, "before"), line("a", 1000, "one"), line("b", 1500, "other"), line("a", 2500, "two"), line("a", 4000, "after"),
    ]
    #expect(Clip(startMs: 1000, endMs: 4000).words(of: "a", in: lines) == "one two")
    #expect(Clip(startMs: 1000, endMs: 4000).words(of: "c", in: lines) == "")
}

@Test func onePersonIsShownOnceHoweverManyVoicesTheyHave() {
    func speaker(_ id: String, _ person: String?, _ ms: Int64, you: Bool = false) -> Speaker {
        Speaker(
            id: id, name: id, label: id, personId: person, isYou: you, source: nil, likeness: nil, talkedMs: ms, remembered: false,
            suggestions: [])
    }
    let all = [
        speaker("a1", "a", 60), speaker("you", nil, 100, you: true), speaker("b", "b", 90), speaker("a2", "a", 50),
        speaker("x", nil, 5), speaker("y", nil, 5),
    ]
    let people = all.onePerPerson
    #expect(people.map(\.id) == ["a1", "you", "b", "x", "y"])
    #expect(people.map(\.talkedMs) == [110, 100, 90, 5, 5])
}

@Test func menusOfferEachPersonOnceAndNotTheSamePerson() {
    func voice(_ id: String, _ person: String?, _ talked: Int64, you: Bool = false) -> Speaker {
        Speaker(
            id: id, name: person ?? id, label: id, personId: person, isYou: you, source: nil, likeness: nil, talkedMs: talked,
            remembered: false, suggestions: [])
    }
    let all = [
        voice("a1", "anu", 10), voice("a2", "anu", 50), voice("b1", "bala", 40), voice("b2", "bala", 5), voice("x", nil, 30),
        voice("y", nil, 20), voice("you", nil, 5, you: true),
    ]
    #expect(all.others(than: "x").map(\.id) == ["a2", "b1", "y", "you"])
    #expect(all.others(than: "a1").map(\.id) == ["b1", "x", "y", "you"])
    #expect(all.others(than: "you").map(\.id) == ["a2", "b1", "x", "y"])
}

@Test func thePointerIsAlwaysOverOneClip() {
    #expect(ClipList<EmptyView>.row(at: 0, of: 2) == 0)
    #expect(ClipList<EmptyView>.row(at: 31.9, of: 2) == 0)
    #expect(ClipList<EmptyView>.row(at: 32, of: 2) == 1)
    #expect(ClipList<EmptyView>.row(at: 64, of: 2) == 1)
    #expect(ClipList<EmptyView>.row(at: -1, of: 2) == 0)
    #expect(ClipList<EmptyView>.row(at: 5, of: 0) == nil)
}
