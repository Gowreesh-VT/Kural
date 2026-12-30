import AppKit
import Testing

@testable import Capture
@testable import Kural
@testable import KuralEngine

private let zoom = CallApp(id: "us.zoom.xos", name: "Zoom", folder: "/Zoom")
private let screen = CGRect(x: 0, y: 0, width: 1440, height: 870)

@Test func thePillShowsWhatMattersMost() {
    var now = Pill.Facts()
    #expect(Pill(now) == .hidden)
    now.followed = .init(id: "m", state: .processing)
    #expect(Pill(now) == .writing(id: "m"))
    now.followed = .init(id: "m", state: .ready)
    #expect(Pill(now) == .ready(id: "m"))
    now.followed = .init(id: "m", state: .failed)
    #expect(Pill(now) == .failed(id: "m"))
    now.doubt = .few(4)
    #expect(Pill(now) == .discard(.few(4)))
    now.message = "Full"
    #expect(Pill(now) == .said("Full"))
    now.recording = true
    #expect(Pill(now) == .recording)
    now.card = .record(zoom)
    #expect(Pill(now) == .card(.record(zoom)))
}

@Test func thePillGrowsAwayFromTheNearestEdge() {
    func settle(_ pill: CGRect) -> PillPlace { PillPlace(pill, in: screen) }
    let top = settle(CGRect(x: 650, y: 820, width: 140, height: 34))
    #expect(top.side == .middle && top.top)
    #expect(top.window.midX == 720 && top.window.maxY == 854 + PillPlace.room)
    let corner = settle(CGRect(x: 1290, y: 20, width: 140, height: 34))
    #expect(corner.side == .right && !corner.top)
    #expect(corner.window.maxX == 1430 + PillPlace.room && corner.window.minY == 20 - PillPlace.room)
    let left = settle(CGRect(x: 30, y: 600, width: 140, height: 34))
    #expect(left.side == .left && left.window.minX == 30 - PillPlace.room)
}

@Test func thePillStaysOnTheScreen() {
    let lost = PillPlace(CGRect(x: 5000, y: -900, width: 140, height: 34), in: screen)
    #expect(screen.contains(lost.pill) && lost.pill.width == 140)
}

@Test func theVoiceMapShowsWhoTalkedWhen() {
    func line(_ from: Int64, _ to: Int64) -> VoiceMap.Talk { .init(startMs: from, endMs: to, you: from < 5000) }
    let map = VoiceMap.shares([line(0, 1000), line(1000, 1500), line(6000, 9000)], lengthMs: 10_000, parts: 5)
    #expect(map.count == 5)
    #expect(map[0].you == 0.75 && map[0].others == 0)
    #expect(map[1].you == 0)
    #expect(map[3].others == 1 && map[4].others == 0.5)
    #expect(VoiceMap.shares([], lengthMs: 0, parts: 5).allSatisfy { $0 == .init() })
}

@Test func theBundledFontsMatchInSize() throws {
    let folder = URL(filePath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appending(path: "Fonts")
    #expect(Typeface.load(from: folder))
    let font = Typeface.font(100, .regular)
    #expect(font.familyName == "Inter")
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: "ப", attributes: [.font: font]))
    let run = try #require((CTLineGetGlyphRuns(line) as? [CTRun])?.first)
    let tamil = try #require((CTRunGetAttributes(run) as NSDictionary)["NSFont"] as? NSFont)
    #expect(tamil.familyName == "Noto Sans Tamil")
    var glyph = CGGlyph()
    CTRunGetGlyphs(run, CFRange(location: 0, length: 1), &glyph)
    let height = CTFontGetBoundingRectsForGlyphs(tamil, .default, &glyph, nil, 1).height
    #expect(abs(height - font.xHeight) < 2)
}

@Test @MainActor func aPersonKeepsTheirColour() {
    // Fixed numbers, since Swift's own hashes change at every start.
    #expect(Initial.color("Anu") == 0x9A4A55)
    #expect(Set(["Anu", "Bala", "Chitra", "Dev", "Esther", "Farook"].map(Initial.color)).count > 2)
}

@Test func shortOrNearlyEmptyRecordingsMayBeDiscarded() {
    #expect(Doubt(milliseconds: 29_000) == .short)
    #expect(Doubt(milliseconds: 30_000) == nil)
    #expect(Doubt(texts: ["Seri, okay", "bye"], failed: false) == .few(3))
    #expect(Doubt(texts: [], failed: false) == .few(0))
    #expect(Doubt(texts: [String(repeating: "word ", count: 15)], failed: false) == nil)
    // Someone spoke, but the model couldn't write it down.
    #expect(Doubt(texts: ["Hello"], failed: true) == nil)
    #expect(Doubt.short.question == "Short recording. Discard it?")
    #expect(Doubt.few(0).question == "No words found. Discard it?")
    #expect(Doubt.few(1).question == "Only 1 word. Discard it?")
    #expect(Doubt.few(4).question == "Only 4 words. Discard it?")
}

@Test func theBarsFollowWhoeverIsLoudest() {
    let quiet = VoiceMap.Share()
    #expect(Bars.heights([quiet, quiet, quiet]) == [0, 0, 0, 0, 0])
    let bars = Bars.heights([.init(you: 0.2), .init(others: 0.4), .init(you: 0.8, others: 0.1)])
    #expect(bars == [0.05, 0.2, 0.8, 0.2, 0.05])
    #expect(Bars.heights([]) == [0, 0, 0, 0, 0])
}
