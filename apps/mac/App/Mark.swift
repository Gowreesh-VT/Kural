import KuralEngine
import SwiftUI

/// Colours inside a line of text.
enum Mark {
    /// Words the model wasn't sure of are fainter (VIEW-9), and found text is highlighted.
    static func text(_ text: String, unclear: [UInt32], find: String = "") -> AttributedString {
        var marked = AttributedString(text)
        func range(_ range: Range<String.Index>) -> Range<AttributedString.Index>? { Range(range, in: marked) }
        if !unclear.isEmpty {
            let words = text.split(whereSeparator: \.isWhitespace)
            for i in unclear.map(Int.init) where words.indices.contains(i) {
                if let word = range(words[i].startIndex..<words[i].endIndex) { marked[word].foregroundColor = .secondary }
            }
        }
        var from = text.startIndex
        while !find.isEmpty, let found = text.range(of: find, options: [.caseInsensitive, .literal], range: from..<text.endIndex) {
            // Tamil vowel signs belong to the letter before them.
            let whole = text.rangeOfComposedCharacterSequences(for: found)
            if let place = range(whole) { marked[place].backgroundColor = .found }
            from = max(whole.upperBound, text.index(after: from))
        }
        return marked
    }
}

extension Meeting {
    /// "You, Anu, +2".
    var shownPeople: String? {
        guard !people.isEmpty else { return nil }
        let most = people.count > 3 ? 2 : 3
        return (people.prefix(most) + (people.count > most ? ["+\(people.count - most)"] : [])).joined(separator: ", ")
    }
}
