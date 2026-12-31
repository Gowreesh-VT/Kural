import Foundation
import Testing

import Bodhan
@testable import WorkerCore

func wav(_ samples: [Int16], rate: Int = 16000) -> URL {
    var bytes = Data()
    func add(_ value: Int, _ size: Int) { (0..<size).forEach { bytes.append(UInt8(value >> (8 * $0) & 255)) } }
    bytes += Data("RIFF".utf8); add(36 + samples.count * 2, 4); bytes += Data("WAVEfmt ".utf8)
    add(16, 4); add(1, 2); add(1, 2); add(rate, 4); add(rate * 2, 4); add(2, 2); add(16, 2)
    bytes += Data("data".utf8); add(samples.count * 2, 4)
    samples.forEach { add(Int(UInt16(bitPattern: $0)), 2) }
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).wav")
    try! bytes.write(to: url)
    return url
}

func ask(_ url: URL, op: String = "transcribe", text: String = "சரி okay") -> [String: Any] {
    defer { try? FileManager.default.removeItem(at: url) }
    let line = Data(#"{"id":"c1","op":"\#(op)","path":"\#(url.path)","lang":"ta-en"}"#.utf8)
    return try! JSONSerialization.jsonObject(with: answer(line: line) { _ in (text, [0.9, 0.25]) }) as! [String: Any]
}

let sound = (0..<32000).map { Int16(3000 * sin(Double($0) / 10)) }

@Test func goodRequest() {
    let reply = ask(wav(sound))
    #expect(reply["ok"] as? Bool == true)
    let segment = (reply["segments"] as! [[String: Any]])[0]
    #expect(segment["text"] as? String == "சரி okay")
    #expect(segment["end_ms"] as? Int == 2000)
    #expect(segment["sure"] as? [Double] == [0.9, 0.25])
}

@Test func badRequests() {
    #expect(ask(wav([Int16](repeating: 0, count: 32000)))["error"] as? String == "no_speech")
    #expect(ask(wav([Int16](repeating: 900, count: 31 * 16000)))["error"] as? String == "too_long")
    #expect(ask(wav(sound, rate: 48000))["error"] as? String == "bad_audio")
    #expect(ask(URL(fileURLWithPath: "/nothing.wav"))["error"] as? String == "bad_audio")
    #expect(ask(wav(sound), op: "summarise")["error"] as? String == "unknown_op")
    #expect(ask(wav(sound), text: " ")["error"] as? String == "no_speech")
    let reply = String(decoding: answer(line: Data("{".utf8)) { _ in ("", []) }, as: UTF8.self)
    #expect(reply.contains("bad_request") && reply.hasSuffix("\n"))
}

@Test func damagedWav() throws {
    let url = wav(sound)
    let whole = try Data(contentsOf: url)
    for size in [0, 11, 20, 43, 44, 1000] {
        try whole.prefix(size).write(to: url)
        #expect(throws: Problem.self) { try readWav(url) }
    }
    try FileManager.default.removeItem(at: url)
}

@Test func inventedText() {
    #expect(looksInvented(Array(repeating: "ம்", count: 20).joined(separator: " "), seconds: 28))
    #expect(looksInvented("discount 1" + String(repeating: "0", count: 90), seconds: 8))
    #expect(looksInvented(String(repeating: "thank you so much ", count: 5), seconds: 20))
    #expect(looksInvented("a b c d e f g h i j k l m", seconds: 0.5))
    for real in ["no no no no, that is fine", "ஆமா ஆமா ஆமா சரி", "call 1000000 people", "very very good, very very good"] {
        #expect(!looksInvented(real, seconds: 5), "\(real)")
    }
    #expect(looksInvented("नमस्ते दुनिया", seconds: 5))
    #expect(looksInvented("こんにちは", seconds: 5))
    #expect(looksInvented("مرحبا بكم", seconds: 5))
    #expect(looksInvented("Привет мир", seconds: 5))
    #expect(!looksInvented("சரி okay café 123!", seconds: 5))
    #expect(!looksInvented("நாளைக்கு meeting இருக்கு, please join on time नम", seconds: 5))
    #expect(!looksInvented("ஆமா।", seconds: 2))
    #expect(!looksInvented("10000000000", seconds: 2))
}

@Test func nonFiniteConfidenceIsSanitized() {
    let url = wav(sound)
    defer { try? FileManager.default.removeItem(at: url) }
    let line = Data(#"{"id":"c2","op":"transcribe","path":"\#(url.path)","lang":"ta-en"}"#.utf8)
    let raw = answer(line: line) { _ in ("சரி okay", [.nan, .infinity]) }
    let reply = try! JSONSerialization.jsonObject(with: raw) as! [String: Any]
    #expect(reply["ok"] as? Bool == true)
    let segment = (reply["segments"] as! [[String: Any]])[0]
    let sure = segment["sure"] as! [Double]
    #expect(sure == [0.0, 0.0])
}

@Test func aWordIsAsSureAsItsLeastSurePiece() {
    #expect(wordSureness(pieces: ["▁scr", "een", "▁ப", "ண்", "றேன்", "▁", "ok", "."], sure: [0.9, 0.5, 0.8, 0.3, 0.7, 1, 0.6, 0.95]) == [0.5, 0.3, 0.6])
    #expect(wordSureness(pieces: ["a", "▁b▁c"], sure: [0.1, 0.2]) == [0.1, 0.2, 0.2])
    #expect(wordSureness(pieces: [], sure: []).isEmpty)
}
