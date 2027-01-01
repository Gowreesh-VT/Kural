//! Gives English words back their own letters. The Tamil model writes "release" as "ரிலீஸ்". The
//! English model has heard the same sound, so where it wrote an everyday word that sounds the
//! same, at the same place, that word is used. See docs/decisions/0013.

use std::collections::HashSet;
use std::sync::LazyLock;

static EVERYDAY: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("english.txt").split_whitespace().collect());

/// Short ones that Tamil doesn't have.
const SPELLINGS: [(&str, &str); 11] = [
    ("ஓகே", "okay"),
    ("ஹலோ", "hello"),
    ("சோ", "so"),
    ("ப்ளீஸ்", "please"),
    ("தேங்க்ஸ்", "thanks"),
    ("தேங்க்யூ", "thank you"),
    ("யெஸ்", "yes"),
    ("எஸ்", "yes"),
    ("பட்", "but"),
    ("லைக்", "like"),
    ("அண்ட்", "and"),
];
/// How many words apart the two models may be.
const NEAR: f32 = 3.0;

pub fn restore(tamil: &str, english: &str) -> String {
    let heard: Vec<&str> = english.split_whitespace().collect();
    let words: Vec<&str> = tamil.split_whitespace().collect();
    let step = heard.len().saturating_sub(1) as f32 / words.len().saturating_sub(1).max(1) as f32;
    let mut begins = true;
    let mut all = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let bare = word.trim_matches(is_mark);
        let found = is_tamil(bare)
            .then(|| listed(bare).or_else(|| agreed(bare, &heard, i as f32 * step)))
            .flatten();
        all.push(match found {
            Some(new) => word.replacen(bare, &if begins { capital(&new) } else { new }, 1),
            None => (*word).to_owned(),
        });
        begins = word.ends_with(['.', '?', '!']);
    }
    all.join(" ")
}

fn listed(word: &str) -> Option<String> {
    let found = SPELLINGS.iter().find(|(tamil, _)| *tamil == word)?;
    Some(found.1.to_owned())
}

/// The nearest everyday word of the English model that sounds like this one.
fn agreed(word: &str, heard: &[&str], at: f32) -> Option<String> {
    let sounds = tamil_sounds(word);
    // Short words sound alike too easily: சரி and "sorry".
    if sounds.len() < if is_borrowed(word) { 2 } else { 3 } {
        return None;
    }
    let far = |i: usize| (i as f32 - at).abs();
    let (i, found) = (heard.iter().enumerate())
        .filter(|(i, _)| far(*i) <= NEAR)
        .map(|(i, other)| (i, other.trim_matches(is_mark)))
        .filter(|(_, other)| {
            let other = other.to_lowercase();
            EVERYDAY.contains(other.as_str()) && english_sounds(&other).contains(&sounds)
        })
        .min_by(|a, b| far(a.0).total_cmp(&far(b.0)))?;
    // A capital inside a sentence belongs to the word, as in "Monday".
    let inside = i > 0 && !heard[i - 1].ends_with(['.', '?', '!']);
    Some(if inside {
        found.to_owned()
    } else {
        found.to_lowercase()
    })
}

fn is_mark(c: char) -> bool {
    c.is_ascii_punctuation() || "‘’“”…".contains(c)
}

fn is_tamil(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| ('\u{0B80}'..='\u{0BFF}').contains(&c))
}

/// Letters and endings that Tamil words of its own don't have.
fn is_borrowed(word: &str) -> bool {
    word.contains(['ஃ', 'ஜ', 'ஸ', 'ஷ', 'ஹ'])
        || ["ட்", "ப்", "க்", "ங்"].iter().any(|end| word.ends_with(end))
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Rough consonants. Tamil letters stand for several English sounds, so "meeting" and "மீட்டிங்"
/// are both MTNK.
fn tamil_sounds(word: &str) -> String {
    let word = (word.replace("ங்", "NK").replace("ஃப", "P")).replace("க்ஷ", "KS");
    squeeze(word.chars().filter_map(|c| {
        Some(match c {
            'N' | 'K' | 'P' | 'S' => c,
            'க' | 'ஹ' => 'K',
            'ச' | 'ஜ' | 'ஷ' | 'ஸ' | 'ஶ' => 'S',
            'ட' | 'த' => 'T',
            'ப' => 'P',
            'ந' | 'ன' | 'ண' | 'ஞ' => 'N',
            'ம' => 'M',
            'ர' | 'ற' => 'R',
            'ல' | 'ள' | 'ழ' => 'L',
            'வ' => 'V',
            _ => return None,
        })
    }))
}

/// Two readings, as the "g" of "page" and "get" differ.
fn english_sounds(word: &str) -> [String; 2] {
    let mut word = word.to_owned();
    for (old, new) in [
        ("wednes", "wens"),
        ("tion", "sn"),
        ("sch", "sk"),
        ("tch", "s"),
        ("ch", "s"),
        ("sh", "s"),
        ("ph", "f"),
        ("th", "t"),
        ("wh", "w"),
        ("igh", "i"),
        ("ck", "k"),
        ("kn", "n"),
        ("ture", "ser"),
        ("ce", "se"),
        ("ci", "si"),
        ("cy", "sy"),
        ("c", "k"),
    ] {
        word = word.replace(old, new);
    }
    if let Some(start) = word.strip_suffix("ign") {
        word = format!("{start}in");
    }
    if word.len() > 3 && ["aw", "ew", "ow"].iter().any(|end| word.ends_with(end)) {
        word.pop();
    }
    let soft = (word.replace("ge", "je").replace("gi", "ji")).replace("gy", "jy");
    [word, soft].map(|word| {
        squeeze(word.chars().flat_map(|c| {
            let sounds = match c {
                'k' | 'g' | 'q' | 'h' => "K",
                's' | 'z' | 'j' => "S",
                't' | 'd' => "T",
                'p' | 'b' | 'f' => "P",
                'n' => "N",
                'm' => "M",
                'r' => "R",
                'l' => "L",
                'v' | 'w' => "V",
                'x' => "KS",
                _ => "",
            };
            sounds.chars()
        }))
    })
}

fn squeeze(sounds: impl Iterator<Item = char>) -> String {
    let mut all = String::new();
    for sound in sounds {
        if !all.ends_with(sound) {
            all.push(sound);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_words_get_their_letters_back() {
        assert_eq!(
            restore(
                "இந்த ரிலீஸ் பிளான் பத்தி மீட்டிங் இருக்கு.",
                "in the release plan party meeting irk."
            ),
            "இந்த release plan பத்தி meeting இருக்கு."
        );
        assert_eq!(restore("ஓகே, சோ நாளைக்கு.", ""), "Okay, so நாளைக்கு.");
        assert_eq!(
            restore(
                "நாம வென்ஸ்டே பேசலாம். டிசைன் ஓகே",
                "nama Wednesday pesalam. Design okay"
            ),
            "நாம Wednesday பேசலாம். Design okay"
        );
    }

    #[test]
    fn tamil_words_stay() {
        for (tamil, english) in [
            ("சரி இருக்கா", "sorry iraca"),
            ("எல்லாமே அதே தான்", "alma that than"),
            // Everyday, and not what was said.
            ("பண்றேன் வாங்க", "release phone"),
            ("அப்போ மேல் பாரு", "off mail bar"),
            ("", "hello"),
        ] {
            assert_eq!(restore(tamil, english), tamil);
        }
    }

    #[test]
    fn a_word_far_away_is_another_word() {
        let tamil = "ரிலீஸ் அது நான் நீ அவன் அவள் அது இது";
        assert_eq!(restore(tamil, "a b c d e f g release"), tamil);
    }
}
