//! Shows Tamil script in everyday English letters: "Screen share பண்றேன்" as
//! "Screen share panren". Letter rules only, so a word is always spelled the same way.
//! One-way and for display: never save the result over a line (PRD 9.4).

const PULLI: char = '்';

fn vowel(c: char) -> Option<&'static str> {
    Some(match c {
        'அ' => "a",
        'ஆ' | 'ா' => "aa",
        'இ' | 'ி' => "i",
        'ஈ' | 'ீ' => "ee",
        'உ' | 'ு' => "u",
        'ஊ' | 'ூ' => "oo",
        'எ' | 'ெ' | 'ஏ' | 'ே' => "e",
        'ஐ' | 'ை' => "ai",
        'ஒ' | 'ொ' | 'ஓ' | 'ோ' => "o",
        'ஔ' | 'ௌ' => "au",
        _ => return None,
    })
}

fn is_sign(c: char) -> bool {
    ('\u{0bbe}'..='\u{0bcc}').contains(&c)
}

fn is_consonant(c: char) -> bool {
    ('க'..='ஹ').contains(&c)
}

fn is_tamil(c: char) -> bool {
    ('\u{0b80}'..='\u{0bff}').contains(&c)
}

/// Spells one consonant. `before` is the consonant joined to it with a pulli, if any;
/// `after` is the next one, when this one carries the pulli.
fn consonant(
    c: char,
    first: bool,
    before: Option<char>,
    after: Option<char>,
    bare: bool,
) -> &'static str {
    // க ச ட த ப are soft between vowels and after a nasal, ய or ர.
    let soft = !first && !bare && before.is_none_or(|b| "ஙஞணநமனயர".contains(b));
    match c {
        'க' if soft => "g",
        'க' => "k",
        'ங' if after == Some('க') => "n", // the க adds the g
        'ங' => "ng",
        'ச' if before == Some('ஞ') => "j",
        'ச' if after == Some('ச') => "", // ச்ச is one "ch"
        'ச' if bare || before.is_some() => "ch",
        'ச' => "s",
        'ஞ' if after.is_some() => "n",
        'ஞ' => "nj",
        'ட' if soft => "d",
        'ட' => "t",
        'த' if after == Some('த') => "", // த்த is one "th"
        'த' if soft => "dh",
        'த' => "th",
        'ப' if soft => "b",
        'ப' => "p",
        'ற' if after == Some('ற') => "t", // ற்ற is "tr"
        'ற' | 'ர' => "r",
        'ண' | 'ந' | 'ன' => "n",
        'ம' => "m",
        'ய' => "y",
        'ல' | 'ள' => "l",
        'வ' => "v",
        'ழ' => "zh",
        'ஜ' => "j",
        'ஷ' | 'ஶ' => "sh",
        'ஸ' => "s",
        'ஹ' => "h",
        _ => "",
    }
}

fn word(letters: &[char], out: &mut String) {
    let mut i = 0;
    let mut syllables = 0;
    while i < letters.len() {
        let c = letters[i];
        let next = letters.get(i + 1).copied();
        // ஃப is how Tamil writes "f".
        if c == 'ஃ' {
            if next == Some('ப') {
                out.push('f');
                i += 1;
                match letters.get(i + 1) {
                    Some(&PULLI) => i += 1,
                    Some(&s) if is_sign(s) => {}
                    _ => out.push('a'),
                }
            } else {
                out.push('k');
            }
        } else if is_consonant(c) {
            let bare = next == Some(PULLI);
            let before = (i >= 2 && letters[i - 1] == PULLI).then(|| letters[i - 2]);
            let after = if bare {
                letters.get(i + 2).copied()
            } else {
                None
            };
            out.push_str(consonant(c, i == 0, before, after, bare));
            if bare {
                i += 1;
            } else if !next.is_some_and(is_sign) {
                out.push('a');
                syllables += 1;
            }
        } else if let Some(sound) = vowel(c) {
            syllables += 1;
            // ஆமா is "aama", but வா stays "vaa".
            let last = i + 1 == letters.len();
            let short = last && syllables > 1 && sound == "aa";
            out.push_str(if short { "a" } else { sound });
        } else if c != PULLI {
            out.push(c); // Tamil digits and signs
        }
        i += 1;
    }
}

pub fn tanglish(text: &str) -> String {
    let letters: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for run in letters.chunk_by(|&a, &b| is_tamil(a) == is_tamil(b)) {
        if is_tamil(run[0]) {
            word(run, &mut out);
        } else {
            out.extend(run);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday_spelling() {
        for (tamil, expected) in [
            ("வணக்கம்", "vanakkam"),
            ("எனக்கு", "enakku"),
            ("பண்றேன்", "panren"),
            ("நான்", "naan"),
            ("ஆமா", "aama"),
            ("வா", "vaa"),
            ("சரி", "sari"),
            ("இல்ல", "illa"),
            ("அது", "adhu"),
            ("இந்த", "indha"),
            ("நீங்க", "neenga"),
            ("கொஞ்சம்", "konjam"),
            ("வேண்டாம்", "vendaam"),
            ("ரொம்ப", "romba"),
            ("அன்பு", "anbu"),
            ("பேசு", "pesu"),
            ("பேச்சு", "pechu"),
            ("பாத்து", "paathu"),
            ("காற்று", "kaatru"),
            ("என்றால்", "enraal"),
            ("வீட்டுக்கு", "veettukku"),
            ("போகலாம்", "pogalaam"),
            ("செய்தேன்", "seydhen"),
            ("தமிழ்", "thamizh"),
            ("ஃபோன்", "fon"),
            ("ஃபைல்", "fail"),
            ("மீட்டிங்", "meetting"),
        ] {
            assert_eq!(tanglish(tamil), expected, "{tamil}");
        }
    }

    #[test]
    fn leaves_everything_else_alone() {
        assert_eq!(
            tanglish("Okay, நான் screen share பண்றேன். 10:30-க்கு phone-ல வாங்க!"),
            "Okay, naan screen share panren. 10:30-kku phone-la vaanga!"
        );
        assert_eq!(tanglish("Just English, 50%."), "Just English, 50%.");
        assert_eq!(tanglish(""), "");
    }

    #[test]
    fn never_leaves_tamil_letters_behind() {
        for c in ('\u{0b85}'..='\u{0bb9}').filter(|&c| vowel(c).is_some() || is_consonant(c)) {
            let shown = tanglish(&format!("அ{c}"));
            assert!(!shown.chars().any(is_tamil), "{c}: {shown}");
        }
    }

    #[test]
    fn a_three_hour_meeting_is_quick() {
        let line = "சரி, நான் screen share பண்றேன், எல்லாருக்கும் தெரியுதா? ".repeat(6000);
        let start = std::time::Instant::now();
        let shown = tanglish(&line);
        assert!(shown.len() > 200_000);
        assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
    }
}
