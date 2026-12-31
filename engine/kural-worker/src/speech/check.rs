//! Checks around the model. The same rules as apps/mac/Worker/Sources/WorkerCore.

use super::RATE;

/// False for silence. The model runs to its limit and fails on silence, so it must never see it.
pub fn has_sound(samples: &[f32]) -> bool {
    let loud = |part: &&[f32]| {
        let power = part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32;
        power > 1e-6 // -60 dBFS
    };
    samples.chunks(RATE / 50).filter(loud).take(5).count() == 5 // 0.1 second
}

/// Signs that the model invented or repeated text (TRN-6). In practice calls Flex wrote one
/// syllable 151 times for noise, and once wrote zeros until it ran out.
pub fn looks_invented(text: &str, seconds: f64) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    // Nobody says more than about 6 words a second.
    if words.len() as f64 > 8.0 * seconds + 3.0 {
        return true;
    }
    // The same letter 10 times, or the same digit 15 times (allows 1000-crore-style numbers).
    let mut run = (None, 0);
    for letter in text.chars() {
        run = (
            Some(letter),
            if run.0 == Some(letter) { run.1 + 1 } else { 1 },
        );
        let limit = if letter.is_ascii_digit() { 15 } else { 10 };
        if run.1 >= limit && letter.is_alphanumeric() {
            return true;
        }
    }
    // 1 to 6 words said again and again. "no no no no" is normal speech, so single words need 8.
    for size in 1..=6 {
        let needed = if size == 1 { 8 } else { 4 };
        let mut same = 0;
        for i in size..words.len() {
            same = if words[i] == words[i - size] {
                same + 1
            } else {
                0
            };
            if same >= size * (needed - 1) {
                return true;
            }
        }
    }
    has_unexpected_script(text)
}

/// Text that is in neither Tamil nor English letters.
fn has_unexpected_script(text: &str) -> bool {
    let (mut unexpected, mut expected) = (0, 0);
    for letter in text.chars() {
        match letter as u32 {
            0x0B80..=0x0BFF | 0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F => expected += 1,
            // Danda / double danda punctuation are used with Tamil as well as other Indic scripts.
            0x0964 | 0x0965 => {}
            // Cyrillic, Hebrew, Arabic, the other Indian scripts, Thai, Japanese, Chinese, Korean
            0x0400..=0x04FF
            | 0x0590..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x0E7F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF => unexpected += 1,
            _ => {}
        }
    }
    // A stray word is no reason to lose everything else that was said.
    unexpected > 0 && unexpected * 4 >= unexpected + expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invented_text() {
        assert!(looks_invented(&"ம் ".repeat(20), 28.0));
        assert!(looks_invented(
            &format!("discount 1{}", "0".repeat(90)),
            8.0
        ));
        assert!(looks_invented(&"thank you so much ".repeat(5), 20.0));
        assert!(looks_invented("a b c d e f g h i j k l m", 0.5));
        for other in ["नमस्ते दुनिया", "こんにちは", "مرحبا بكم", "Привет мир"]
        {
            assert!(looks_invented(other, 5.0), "{other}");
        }
        for real in [
            "no no no no, that is fine",
            "ஆமா ஆமா ஆமா சரி",
            "call 1000000 people",
            "very very good, very very good",
            "சரி okay café 123!",
            "ஆமா।",
            "10000000000",
            "நாளைக்கு meeting இருக்கு, please join on time नम",
        ] {
            assert!(!looks_invented(real, 5.0), "{real}");
        }
    }
}
