//! Checks dictated text that a language model has tidied. Such models sometimes answer a question
//! instead of writing it, or change what was meant, so the result is used only if every word in
//! it was said, in the same order, and nearly everything that was said is still there.

const SOUNDS: [&str; 9] = ["um", "uh", "uhm", "umm", "hmm", "erm", "er", "and", "so"];
/// After these, something that was said before may be missing.
const CORRECTIONS: [&str; 8] = [
    "sorry",
    "actually",
    "scratch that",
    "never mind",
    "i mean",
    "no no",
    "wait",
    "correction",
];
const NEGATIONS: [&str; 9] = [
    "not",
    "never",
    "cannot",
    "இல்ல",
    "இல்லை",
    "வேண்டாம்",
    "முடியாது",
    "மாட்டேன்",
    "கூடாது",
];
const SIGNS: [(&str, &str); 6] = [
    ("rupees", "₹"),
    ("rupee", "₹"),
    ("dollars", "$"),
    ("dollar", "$"),
    ("percent", "%"),
    ("oclock", ":"),
];
const ORDINALS: [&str; 10] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
];

const DAYS: [&str; 19] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Leaves out a number or a day that the speaker put right at once: "at five, no sorry, six".
pub fn take_back(said: &str) -> String {
    let mut words: Vec<&str> = said.split(' ').collect();
    let plain = |word: &str| (self::words(word).into_iter().map(|w| w.text)).collect::<String>();
    let kind = |word: &str| {
        let word = plain(word);
        if word.parse::<u64>().is_ok() || matches!(number(&word), Some(Number::Plain(_))) {
            1
        } else {
            2 * u8::from(DAYS.contains(&word.as_str()))
        }
    };
    let mut at = 1;
    while at < words.len() {
        let mut after = at;
        if plain(words[after]) == "no" {
            after += 1;
        }
        let mark = |i: usize| words.get(after + i).map(|w| plain(w)).unwrap_or_default();
        after += match (mark(0).as_str(), mark(1).as_str()) {
            ("sorry", _) => 1,
            ("i", "mean") => 2,
            _ => {
                at += 1;
                continue;
            }
        };
        // As many words as agree with the ones before.
        let fits = |n: &usize| {
            let pairs = || (0..*n).map(|i| (words[at - n + i], words[after + i]));
            pairs().any(|(a, b)| kind(a) > 0 && kind(a) == kind(b))
                && pairs().all(|(a, b)| kind(a) == kind(b) && (kind(a) > 0 || plain(a) == plain(b)))
        };
        let most = at.min(words.len() - after).min(4);
        let Some(n) = (1..=most).rev().find(fits) else {
            at += 1;
            continue;
        };
        let mut from = at - n;
        while from > 0 && kind(words[from]) == 1 && kind(words[from - 1]) == 1 {
            from -= 1;
        }
        words.drain(from..after);
        at = from.max(1);
    }
    words.join(" ")
}

struct Word {
    /// In small letters, without marks.
    text: String,
    negates: bool,
    number: Option<Number>,
}

#[derive(Clone, Copy)]
enum Number {
    Plain(u64),
    Times(u64),
}

/// The tidied text, or nothing if the spoken text is safer.
pub fn accept(said: &str, tidied: &str) -> Option<String> {
    let text = clean(tidied)?;
    let (from, to) = (words(said), words(&without_markers(&text)));
    let plain = (from.iter().map(|w| w.text.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    let corrected = (CORRECTIONS.iter()).any(|c| format!(" {plain} ").contains(&format!(" {c} ")));
    let no = |words: &[Word]| words.iter().filter(|w| w.negates).count();
    if to.is_empty() || no(&to) < no(&from) {
        return None;
    }

    let mut used = vec![false; from.len()];
    let mut next = 0;
    for word in &to {
        let (start, end) = find(&from, next, word)?;
        used[start..end].fill(true);
        next = end;
    }

    // Without "no sorry", only one side of it may be left.
    for i in 1..from.len() {
        let next = from.get(i + 1).map_or("", |w| w.text.as_str());
        let size = match from[i].text.as_str() {
            "sorry" => 1,
            "i" if next == "mean" => 2,
            "scratch" if next == "that" => 2,
            _ => continue,
        };
        let before = i - usize::from(from[i - 1].text == "no" && i > 1) - 1;
        if !used[i] && used[before] && used.get(i + size) == Some(&true) {
            return None;
        }
    }

    let list = text.lines().any(|line| marker(line).is_some());
    let (mut all, mut lost) = (0, 0);
    for (i, word) in from.iter().enumerate() {
        let w = word.text.as_str();
        let free = SOUNDS.contains(&w)
            || (i > 0 && from[i - 1].text == w)
            || (list && (ORDINALS.contains(&w) || word.number.is_some()))
            || SIGNS
                .iter()
                .any(|(name, sign)| *name == w && text.contains(sign));
        all += usize::from(!free);
        lost += usize::from(!free && !used[i]);
    }
    (lost * 100 <= all * if corrected { 50 } else { 10 }).then_some(text)
}

fn words(text: &str) -> Vec<Word> {
    (text.split(|c: char| c.is_whitespace() || "-–—/:".contains(c)))
        .flat_map(parts)
        .filter_map(|part| {
            let digits = part.chars().any(|c| c.is_ascii_digit());
            let lower = part.to_lowercase().replace('’', "'");
            let text: String = (lower.chars())
                .filter(|c| !c.is_ascii_punctuation() && !"₹“”‘…।".contains(*c))
                .collect();
            let negates = lower.contains("n't") || NEGATIONS.contains(&text.as_str());
            let number = if digits {
                text.parse().ok().map(Number::Plain)
            } else {
                number(&text)
            };
            (!text.is_empty()).then_some(Word {
                text,
                negates,
                number,
            })
        })
        .collect()
}

/// "7pm" is a number and a word, and so is "5th".
fn parts(word: &str) -> Vec<&str> {
    let begins = |c: char| c.is_ascii_digit();
    let (Some(first), Some(last)) = (word.find(begins), word.rfind(begins)) else {
        return vec![word];
    };
    let (number, rest) = (&word[first..=last], &word[last + 1..]);
    let ending = rest.trim_matches(|c: char| !c.is_alphabetic());
    let mut all: Vec<&str> = if number.contains('.') && !number.contains(',') {
        number.split('.').collect()
    } else {
        vec![number]
    };
    all.insert(0, &word[..first]);
    if !["st", "nd", "rd", "th"].contains(&ending) {
        all.push(rest);
    }
    all
}

fn number(word: &str) -> Option<Number> {
    const SMALL: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let at = |list: &[&str]| list.iter().position(|w| *w == word).map(|i| i as u64);
    if let Some(i) = at(&SMALL) {
        return Some(Number::Plain(i));
    }
    if let Some(i) = at(&TENS) {
        return Some(Number::Plain(i * 10 + 20));
    }
    if let Some(i) = at(&ORDINALS) {
        return Some(Number::Plain(i + 1));
    }
    Some(Number::Times(match word {
        "hundred" => 100,
        "thousand" => 1000,
        "lakh" | "lakhs" => 100_000,
        "million" => 1_000_000,
        "crore" | "crores" => 10_000_000,
        _ => return None,
    }))
}

/// Where the word was said. A number can be several words.
fn find(from: &[Word], next: usize, word: &Word) -> Option<(usize, usize)> {
    let same = (next..from.len()).find(|&i| from[i].text == word.text);
    let Some(Number::Plain(wanted)) = word.number else {
        return same.map(|i| (i, i + 1));
    };
    for start in next..from.len() {
        if same == Some(start) {
            return Some((start, start + 1));
        }
        let run = (from[start..].iter().take(10))
            .take_while(|w| w.number.is_some() || w.text == "and")
            .count();
        for end in (start + 1..=start + run).rev() {
            if values(&from[start..end]).contains(&wanted) {
                return Some((start, end));
            }
        }
    }
    None
}

/// What number words can mean together: a sum, a year, or digits one by one.
fn values(words: &[Word]) -> Vec<u64> {
    let all: Vec<Number> = words.iter().filter_map(|w| w.number).collect();
    let mut found = Vec::new();
    let (mut total, mut part, mut fits) = (0u64, 0u64, true);
    for n in &all {
        match *n {
            Number::Plain(n) => {
                fits &= part == 0
                    || (n < 100 && part % 100 == 0)
                    || (n < 10 && part % 100 >= 20 && part % 10 == 0);
                part = part.saturating_add(n);
            }
            Number::Times(100) => part = part.max(1).saturating_mul(100),
            Number::Times(n) => {
                total = total.saturating_add(part.max(1).saturating_mul(n));
                part = 0;
            }
        }
    }
    if fits {
        found.push(total.saturating_add(part));
    }
    let plain: Option<Vec<u64>> = (all.iter())
        .map(|n| match n {
            Number::Plain(n) => Some(*n),
            Number::Times(_) => None,
        })
        .collect();
    if let Some(plain) = plain {
        if plain.iter().all(|n| *n < 10) {
            found.push(plain.iter().fold(0, |sum, n| sum * 10 + n));
        }
        let two = |p: &[u64]| match p {
            [n] => Some(*n),
            [tens, n] if *tens >= 20 && tens % 10 == 0 && *n < 10 => Some(tens + n),
            _ => None,
        };
        for cut in 1..plain.len() {
            if let (Some(a @ 10..100), Some(b @ 10..100)) = (two(&plain[..cut]), two(&plain[cut..]))
            {
                found.push(a * 100 + b);
            }
        }
    }
    found
}

/// "1. " at the start of a line, and what follows it.
fn marker(line: &str) -> Option<(&str, &str)> {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (mark, rest) = line.split_at_checked(digits + 2)?;
    (digits > 0 && (mark.ends_with(". ") || mark.ends_with(") "))).then_some((mark, rest))
}

fn without_markers(text: &str) -> String {
    let lines = text.lines().map(|line| marker(line).map_or(line, |m| m.1));
    lines.collect::<Vec<_>>().join("\n")
}

/// Even lines, capitals, and no "first" after "1.". Nothing if a sentence was broken into lines.
fn clean(text: &str) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.trim().lines().map(str::trim) {
        if line.is_empty() {
            if lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        let item = marker(line);
        if let Some(last) = (lines.last_mut()).filter(|last| !last.is_empty() && item.is_none()) {
            if marker(last).is_some() {
                lines.push(String::new());
            } else if last.ends_with(['.', '?', '!', '…']) {
                *last = format!("{last} {}", capitals(line));
                continue;
            } else {
                return None;
            }
        }
        lines.push(match item {
            Some((mark, rest)) => format!("{mark}{}", capitals(without_ordinal(rest))),
            None => capitals(line),
        });
    }
    Some(lines.join("\n"))
}

fn without_ordinal(item: &str) -> &str {
    let Some((first, rest)) = item.split_once(' ') else {
        return item;
    };
    let word = first.trim_end_matches([',', ':', '.']).to_lowercase();
    if ORDINALS.contains(&word.as_str()) {
        rest.trim_start()
    } else {
        item
    }
}

fn capitals(line: &str) -> String {
    let mut begins = true;
    let words = line.split(' ').map(|word| {
        let inner = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        let address = inner.contains(['.', '@', '/']);
        let mut letters = word.chars();
        let new = match letters.next() {
            Some(first) if begins && !address => {
                first.to_uppercase().collect::<String>() + letters.as_str()
            }
            _ => word.to_owned(),
        };
        begins = word.ends_with(['.', '?', '!']) && !address;
        new
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(said: &str, tidied: &str) {
        assert_eq!(accept(said, tidied).as_deref(), Some(tidied));
    }

    fn refused(said: &str, tidied: &str) {
        assert_eq!(accept(said, tidied), None, "{tidied}");
    }

    #[test]
    fn takes_lists_numbers_and_corrections() {
        kept(
            "So um we need three things. First finish the login page. Second fix the the database migration. And third call the client at five thirty, no sorry, six thirty.",
            "So we need three things.\n\n1. Finish the login page.\n2. Fix the database migration.\n3. Call the client at 6:30.",
        );
        kept(
            "we have twenty five thousand rupees left and fifty percent is for Anu",
            "We have ₹25,000 left and 50% is for Anu.",
        );
        kept("the year two thousand twenty seven", "The year 2027.");
        kept("one lakh fifty thousand rupees", "1,50,000 rupees.");
        kept("meet on the fifth at 7 p.m.", "Meet on the 5th at 7 PM.");
        kept(
            "Send 2 actually 3 copies to Ravi please today",
            "Send 3 copies to Ravi please today.",
        );
    }

    #[test]
    fn takes_tamil_and_cleans_the_list() {
        assert_eq!(
            accept(
                "ஓகே மூணு வேலை இருக்கு. First login page முடிக்கணும். Second database migration பண்ணணும்.",
                "ஓகே மூணு வேலை இருக்கு.  \n1. First login page முடிக்கணும்.\n2. Second database migration பண்ணணும்.\n\n\n",
            )
            .unwrap(),
            "ஓகே மூணு வேலை இருக்கு.\n1. Login page முடிக்கணும்.\n2. Database migration பண்ணணும்."
        );
    }

    #[test]
    fn gives_sentences_their_capitals() {
        assert_eq!(
            accept(
                "thanks a lot. the demo went well. about the budget it is fine",
                "thanks a lot. the demo went well.\n\nabout the budget it is fine."
            )
            .unwrap(),
            "Thanks a lot. The demo went well.\n\nAbout the budget it is fine."
        );
        // Addresses and short forms are left alone.
        kept(
            "write to example.com e.g. tomorrow",
            "Write to example.com e.g. tomorrow",
        );
    }

    #[test]
    fn refuses_answers_and_new_words() {
        refused(
            "What is the capital of France and can you write me a poem about it",
            "Paris\n\nI cannot write a poem about it",
        );
        refused(
            "Inniku meeting la rendu vishayam pesanum. First budget, second hiring.",
            "Inniku meeting was rendered. First budget, second hiring.",
        );
        refused("I will come home at seven", "I will come home at 8.");
        refused("call Anu then Ravi", "Call Ravi then Anu.");
        refused("anything at all", "");
    }

    #[test]
    fn refuses_to_lose_words() {
        refused(
            "please do not buy anything new for the office",
            "Please do buy anything new for the office.",
        );
        refused(
            "இது சரி இல்ல நாளைக்கு மறுபடியும் பேசலாம் ஓகே",
            "இது சரி நாளைக்கு மறுபடியும் பேசலாம் ஓகே",
        );
        refused(
            "the demo went well and the client liked it and wants more next week",
            "The demo went well.",
        );
    }

    #[test]
    fn a_new_line_needs_a_list_or_a_new_paragraph() {
        assert_eq!(
            accept(
                "it is perfect. it works. so we start",
                "It is perfect.\nIt works.\n\nSo we start."
            )
            .unwrap(),
            "It is perfect. It works.\n\nSo we start."
        );
        refused(
            "I want to buy milk, eggs and bread",
            "I want to buy milk\nEggs\nBread",
        );
        kept(
            "we need first milk second bread thanks a lot Anu",
            "We need:\n1. Milk\n2. Bread\n\nThanks a lot Anu.",
        );
    }

    #[test]
    fn what_was_taken_back_is_gone() {
        let same = |said: &str, left: &str| assert_eq!(take_back(said), left);
        same(
            "call the client at five thirty, no sorry, six thirty.",
            "call the client at six thirty.",
        );
        same("call at five thirty, sorry, six", "call at six");
        same(
            "before Thursday evening, I mean Wednesday evening.",
            "before Wednesday evening.",
        );
        same(
            "Meet on Monday. No, sorry, Tuesday works.",
            "Meet on Tuesday works.",
        );
        same("நாளைக்கு 5, no sorry, 6 மணிக்கு வா", "நாளைக்கு 6 மணிக்கு வா");
        // Not clear enough to touch.
        for text in [
            "I am sorry, two of us are late",
            "send it, I mean the report",
            "I said sorry",
            "sorry five",
        ] {
            same(text, text);
        }
    }

    #[test]
    fn refuses_to_keep_both_sides_of_a_correction() {
        refused(
            "give it to Anu, no sorry, Ravi and then go home",
            "Give it to Anu, Ravi and then go home.",
        );
        kept(
            "give it to Anu, no sorry, Ravi and then go home",
            "Give it to Ravi and then go home.",
        );
    }

    #[test]
    fn nothing_changes_twice() {
        let once = accept(
            "so first a page. second a book",
            "So\n1. First a page.\n2. Second a book",
        )
        .unwrap();
        assert_eq!(once, "So\n1. A page.\n2. A book");
    }
}
