import Foundation

/// Signs that the model invented or repeated text (TRN-6). In practice calls Flex wrote one
/// syllable 151 times for noise, and once wrote zeros until it ran out.
public func looksInvented(_ text: String, seconds: Double) -> Bool {
    let words = text.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
    // Nobody says more than about 6 words a second
    if Double(words.count) > 8 * seconds + 3 { return true }
    // The same letter 10 times, or the same digit 15 times (allows 1000-crore-style numbers).
    var run = 0
    var last: Character?
    for letter in text {
        run = letter == last ? run + 1 : 1
        last = letter
        let limit = letter.isASCII && letter.isNumber ? 15 : 10
        if run >= limit, letter.isLetter || letter.isNumber { return true }
    }
    // 1 to 6 words said again and again. "no no no no" is normal speech, so single words need 8.
    for size in 1...6 where words.count >= size * 4 {
        let needed = size == 1 ? 8 : 4
        var same = 0
        for i in size..<words.count {
            same = words[i] == words[i - size] ? same + 1 : 0
            if same >= size * (needed - 1) { return true }
        }
    }
    if hasUnexpectedScript(text) { return true }
    return false
}

/// Flags output from scripts other than Tamil and Latin when expecting Tamil + English.
private func hasUnexpectedScript(_ text: String) -> Bool {
    var unexpected = 0
    var letters = 0
    for scalar in text.unicodeScalars {
        let v = scalar.value
        let isTamil = (0x0B80...0x0BFF).contains(v)
        let isLatin = (0x0041...0x005A).contains(v) || (0x0061...0x007A).contains(v)
            || (0x00C0...0x024F).contains(v)
        if isTamil || isLatin {
            letters += 1
        } else if isUnexpectedScriptScalar(v) {
            unexpected += 1
            letters += 1
        }
    }
    // A stray word is no reason to lose everything else that was said.
    return unexpected > 0 && unexpected * 4 >= letters
}

private func isUnexpectedScriptScalar(_ v: UInt32) -> Bool {
    switch v {
    case 0x0400...0x04FF, // Cyrillic
         0x0590...0x05FF, // Hebrew
         0x0600...0x06FF, // Arabic
         0x0750...0x077F, // Arabic Supplement
         0x08A0...0x08FF, // Arabic Extended-A
         0x0900...0x0963, // Devanagari (excluding danda punctuation U+0964..U+0965)
         0x0966...0x097F, // Devanagari digits & letters
         0x0980...0x09FF, // Bengali
         0x0A00...0x0A7F, // Gurmukhi
         0x0A80...0x0AFF, // Gujarati
         0x0B00...0x0B7F, // Oriya
         0x0C00...0x0C7F, // Telugu
         0x0C80...0x0CFF, // Kannada
         0x0D00...0x0D7F, // Malayalam
         0x0D80...0x0DFF, // Sinhala
         0x0E00...0x0E7F, // Thai
         0x3040...0x30FF, // Hiragana / Katakana
         0x3400...0x4DBF, // CJK Extension A
         0x4E00...0x9FFF, // CJK Unified Ideographs
         0xAC00...0xD7AF: // Hangul
        return true
    default:
        return false
    }
}
