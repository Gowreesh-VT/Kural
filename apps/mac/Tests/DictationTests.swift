import AppKit
import Testing

@testable import Kural

private let both: NSEvent.ModifierFlags = [.control, .option]

/// Presses and lets go of keys, a tenth of a second apart.
private struct Keys {
    var press = Chord(both)
    var at = 0.0
    var typed: UInt32 = 0

    mutating func move(_ steps: [NSEvent.ModifierFlags], each: Double = 0.1) -> Int {
        var count = 0
        for held in steps {
            at += each
            if press.moved(held, at: at, typed: typed) { count += 1 }
        }
        return count
    }
}

@Test func twoKeysTogetherAreAPress() {
    var keys = Keys()
    let count1 = keys.move([.control, both, .option, []])
    #expect(count1 == 1)
    let count2 = keys.move([.option, both, []])
    #expect(count2 == 1)
    // One key may stay down between two presses.
    let count3 = keys.move([.control, both, .control, both, .control, []])
    #expect(count3 == 2)
}

@Test func otherUsesOfTheKeysAreNotAPress() {
    var keys = Keys()
    let count4 = keys.move([.control, [], .option, []])
    #expect(count4 == 0)
    let count5 = keys.move([.control, both, [.control, .option, .command], both, .control, []])
    #expect(count5 == 0)
    let count6 = keys.move([.control, both, []], each: 1)
    #expect(count6 == 0)  // Held for too long.
    let count7 = keys.move([.control, both])
    #expect(count7 == 0)
    keys.typed += 1  // Control, Option and an arrow moves a window in some apps.
    let count8 = keys.move([.control, []])
    #expect(count8 == 0)
    let count9 = keys.move([.control, both, []])
    #expect(count9 == 1)
}

@Test func twoQuickPressesStart() {
    var presses = Presses()
    let times: [(Double, UInt32)] = [(1, 0), (1.4, 0), (1.6, 0), (3, 0), (3.3, 1)]
    let starts = times.map { presses.start(at: $0.0, typed: $0.1) }
    // A third press starts a new pair, and so does one after a pause or after typing.
    #expect(starts == [false, true, false, false, false])
}

@MainActor @Test func keysAreSavedAsText() {
    #expect(Shortcut.modifiers("Ctrl+Alt") == both)
    #expect(Shortcut.modifiers("Alt") == nil && Shortcut.modifiers("Ctrl+M") == nil && Shortcut.modifiers("") == nil)
    #expect(Shortcut.text([.option, .control, .capsLock]) == "Ctrl+Alt")
    #expect(Shortcut.text(.option) == nil)
    #expect(Shortcut.show("Ctrl+Alt") == "⌃⌥")
}

@Test func thePillShowsTheLastWords() {
    #expect(Dictation.end(of: "short text", 20) == "short text")
    #expect(Dictation.end(of: "one two three four five", 12) == "…four five")
    #expect(Dictation.end(of: "", 12) == "")
}

@Test func dictationComesBeforeEverythingElse() {
    var now = Pill.Facts()
    now.recording = true
    now.message = "Full"
    now.dictating = true
    #expect(Pill(now) == .dictating)
    #expect(Pill.shown(now, island: true) == .dictating)
}

@Test func theHelpersLinesAreRead() {
    #expect(DictationHelper.read(#"{"ready":true}"#) == .ready)
    #expect(DictationHelper.read(#"{"done":"சரி","open":"okay"}"#) == .live(done: "சரி", open: "okay"))
    #expect(DictationHelper.read(#"{"text":"சரி okay"}"#) == .finished("சரி okay"))
    #expect(DictationHelper.read(#"{"ready":false,"error":"model_failed"}"#) == nil)
    #expect(DictationHelper.read("nonsense") == nil)
}

/// A text field in some app. `edits` is false where only typing works.
private final class FakeField: TextTarget {
    var text: NSMutableString
    var caret: NSRange?
    var isInFront = true
    var edits = true
    var typed = ""
    /// Browsers ignore edits, but take keys.
    var takesKeys = false
    var onlyTypes = false
    var selects = true
    var takesLines = true
    var pasted = ""
    var pastes = true
    var unselected = false

    func paste(_ new: String) {
        pasted = new
        guard pastes, let old = caret else { return }
        text.replaceCharacters(in: old, with: new)
        caret = NSRange(location: old.location + new.utf16.count, length: 0)
    }
    func unselect() { unselected = true }

    init(_ text: String, at: Int) { (self.text, caret) = (NSMutableString(string: text), NSRange(location: at, length: 0)) }

    func text(in range: NSRange) -> String? { NSMaxRange(range) <= text.length ? text.substring(with: range) : nil }
    func select(_ range: NSRange) { if (edits || takesKeys) && selects { caret = range } }
    func selectBack(_ letters: Int) {
        guard let now = caret else { return }
        let all = Array(text.substring(to: NSMaxRange(now)))
        let size = String(all.suffix(letters)).utf16.count
        caret = NSRange(location: NSMaxRange(now) - size, length: size)
    }
    func replaceSelection(_ new: String) {
        guard edits, let old = caret else { return }
        text.replaceCharacters(in: old, with: new)
        caret = NSRange(location: old.location + new.utf16.count, length: 0)
    }
    func type(_ new: String) {
        typed += new
        guard takesKeys, let old = caret else { return }
        // Browsers keep a last space as one that doesn't break.
        let kept = new.hasSuffix(" ") ? new.dropLast() + "\u{a0}" : new
        text.replaceCharacters(in: old, with: kept)
        caret = NSRange(location: old.location + new.utf16.count, length: 0)
    }
}

@Test func wordsChangeInsideTheFieldWhileTheyAreSpoken() {
    let field = FakeField("Dear Anu, . Bye", at: 10)
    let live = LiveText(field, patience: 0)
    live.show(done: "", open: "வணக்கம் இன்னைக்கு ப்ரோ")
    #expect(field.text as String == "Dear Anu, வணக்கம் இன்னைக்கு ப்ரோ. Bye")
    live.show(done: "வணக்கம் இன்னைக்கு project.", open: "so")
    #expect(field.text as String == "Dear Anu, வணக்கம் இன்னைக்கு project. so. Bye")
    #expect(live.finish("வணக்கம் இன்னைக்கு project."))
    #expect(field.text as String == "Dear Anu, வணக்கம் இன்னைக்கு project. . Bye")
    #expect(field.typed.isEmpty)
}

@Test func neverTouchesWhatTheUserWrote() {
    let field = FakeField("", at: 0)
    let live = LiveText(field, patience: 0)
    live.show(done: "", open: "hello wold")
    field.replaceSelection("!")  // The user types too.
    live.show(done: "Hello world.", open: "")
    #expect(!live.finish("Hello world."))
    #expect(field.text as String == "hello wold!")
}

@Test func throwingItAwayEmptiesTheField() {
    let field = FakeField("ab", at: 1)
    let live = LiveText(field, patience: 0)
    live.show(done: "", open: "hello")
    live.undo()
    #expect(field.text as String == "ab")
}

@Test func typesFinishedSentencesWhereNothingCanBeChanged() {
    for (caret, only) in [(nil, false), (NSRange(location: 0, length: 0), true)] {
        let field = FakeField("", at: 0)
        (field.edits, field.caret, field.onlyTypes) = (false, caret, only)
        let live = LiveText(field, patience: 0)
        live.show(done: "", open: "hello wold")
        #expect(field.typed.isEmpty)
        live.show(done: "Hello world.", open: "how")
        #expect(field.typed == "Hello world.")
        #expect(live.finish("Hello world. How are you?"))
        #expect(field.typed == "Hello world. How are you? ")
    }
}

@Test func stopsTypingWhenTheUserGoesElsewhere() {
    let field = FakeField("", at: 0)
    (field.edits, field.onlyTypes) = (false, true)
    let live = LiveText(field, patience: 0)
    live.show(done: "One.", open: "")
    field.isInFront = false
    live.show(done: "One. Two.", open: "")
    field.isInFront = true
    #expect(!live.finish("One. Two."))
    #expect(field.typed == "One.")
}

@Test func wordsChangeLiveInBrowsersToo() {
    for selects in [true, false] {
        let field = FakeField("Hi . Bye", at: 3)
        (field.edits, field.takesKeys, field.selects) = (false, true, selects)
        let live = LiveText(field, patience: 0)
        live.show(done: "", open: "இன்னைக்கு ப்ரோ என்")
        #expect(field.text as String == "Hi இன்னைக்கு ப்ரோ என். Bye")
        #expect(live.isWriting)
        live.show(done: "இன்னைக்கு project.", open: "")
        #expect(field.text as String == "Hi இன்னைக்கு project.. Bye")
        #expect(live.finish("இன்னைக்கு project."))
        #expect(field.text as String == "Hi இன்னைக்கு project.\u{a0}. Bye")
        live.undo()
        #expect(field.text as String == "Hi . Bye")
    }
}

@Test func tidiedTextTakesThePlaceOfTheSpoken() {
    let list = "Two things.\n1. Milk\n2. Bread"
    for keys in [false, true] {
        let field = FakeField("Hi . Bye", at: 3)
        (field.edits, field.takesKeys) = (!keys, keys)
        let live = LiveText(field, patience: 0)
        #expect(live.finish("two things first milk second bread"))
        #expect(live.replace(with: list))
        #expect(field.text as String == "Hi \(list) . Bye")
        // A new line sent as a key could send a message.
        #expect(!field.typed.contains("\n"))
        #expect(field.pasted == (keys ? list + " " : ""))
    }
}

@Test func aFieldWithOneLineGetsOne() {
    let field = FakeField("", at: 0)
    field.takesLines = false
    let live = LiveText(field, patience: 0)
    #expect(live.finish("first milk second bread"))
    #expect(live.replace(with: "Buy:\n\n1. Milk\n2. Bread"))
    #expect(field.text as String == "Buy: 1. Milk 2. Bread ")
}

@Test func tidyingLeavesAFieldThatHasChanged() {
    let field = FakeField("", at: 0)
    let live = LiveText(field, patience: 0)
    #expect(live.finish("hello"))
    // The user has sent the message.
    (field.text, field.caret) = ("", NSRange(location: 0, length: 0))
    #expect(!live.replace(with: "Hello."))
    #expect(field.text as String == "")

    let other = FakeField("", at: 0)
    (other.edits, other.takesKeys, other.pastes) = (false, true, false)
    let second = LiveText(other, patience: 0)
    #expect(second.finish("a b"))
    #expect(!second.replace(with: "A\nB"))
    #expect(other.text as String == "a b\u{a0}")
    #expect(other.unselected)
}
