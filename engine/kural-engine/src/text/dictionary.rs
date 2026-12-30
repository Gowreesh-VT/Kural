//! Corrects names and terms that the speech model gets wrong (DIC-3, DIC-4).

use std::collections::HashMap;
use std::ops::Range;

use unicode_normalization::UnicodeNormalization;

use crate::pipeline::echo::{is_letter, plain};
use crate::{Term, WordChange};

/// Longest correction that is offered after an edit, in words.
const LONGEST: usize = 3;

pub struct Dictionary {
    /// Lowercase words, and what to write instead.
    spellings: HashMap<Vec<String>, String>,
    longest: usize,
}

/// The words of a text, without what is between them.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (is_letter(c), start) {
            (true, None) => start = Some(i),
            (false, Some(from)) => {
                found.push(from..i);
                start = None;
            }
            _ => {}
        }
    }
    found.extend(start.map(|from| from..text.len()));
    found
}

pub fn key(text: &str) -> Vec<String> {
    words(text).into_iter().map(|w| plain(&text[w])).collect()
}

/// "next js", "Next.js" and "next-js" are one term, but words on both sides of a full stop
/// and a space aren't.
fn joins(between: &str) -> bool {
    let mut letters = between.chars();
    match (letters.next(), letters.next()) {
        (Some(one), None) => one.is_whitespace() || "-.'’/_".contains(one),
        _ => between.chars().all(char::is_whitespace),
    }
}

impl Dictionary {
    pub fn new(terms: &[Term]) -> Self {
        let mut spellings = HashMap::new();
        for term in terms {
            for heard in &term.misheard {
                spellings.insert(key(heard), term.term.clone());
            }
        }
        // A term is always right about itself, even if it was misheard as another one.
        for term in terms {
            spellings.insert(key(&term.term), term.term.clone());
        }
        spellings.remove(&Vec::new());
        let longest = spellings.keys().map(Vec::len).max().unwrap_or(0);
        Self { spellings, longest }
    }

    /// The corrected text, or `None` if nothing is wrong. Whole words only.
    pub fn correct(&self, text: &str) -> Option<String> {
        if self.longest == 0 {
            return None;
        }
        let places = words(text);
        let plain: Vec<String> = places.iter().map(|w| plain(&text[w.clone()])).collect();
        let mut out = String::with_capacity(text.len());
        let (mut i, mut copied) = (0, 0);
        while i < places.len() {
            let mut most = 1;
            while most < self.longest
                && i + most < places.len()
                && joins(&text[places[i + most - 1].end..places[i + most].start])
            {
                most += 1;
            }
            let found = (1..=most)
                .rev()
                .find_map(|n| Some((n, self.spellings.get(&plain[i..i + n])?)));
            let Some((n, term)) = found else {
                i += 1;
                continue;
            };
            out.push_str(&text[copied..places[i].start]);
            out.push_str(term);
            copied = places[i + n - 1].end;
            i += n;
        }
        out.push_str(&text[copied..]);
        (out != text).then_some(out)
    }
}

/// The words an edit replaced, if it was one short correction that could go in the dictionary.
pub fn changed_words(before: &str, after: &str) -> Option<WordChange> {
    let clean = |text: &str| text.nfc().collect::<String>();
    let (before, after) = (clean(before), clean(after));
    let (old, new): (Vec<&str>, Vec<&str>) = (
        before.split_whitespace().collect(),
        after.split_whitespace().collect(),
    );
    let same = |a: &&str, b: &&str| plain(a) == plain(b);
    let start = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let left = old.len().min(new.len()) - start;
    let end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(left)
        .take_while(|(a, b)| same(a, b))
        .count();
    let trim = |words: &[&str]| {
        let text = words.join(" ");
        text.trim_matches(|c| !is_letter(c)).to_owned()
    };
    let (from, to) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let short = |words: &[&str]| (1..=LONGEST).contains(&words.len());
    let change = WordChange {
        from: trim(from),
        to: trim(to),
    };
    (short(from) && short(to) && !change.from.is_empty() && !change.to.is_empty()).then_some(change)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary(terms: &[(&str, &[&str])]) -> Dictionary {
        let terms: Vec<Term> = terms
            .iter()
            .map(|(term, misheard)| Term {
                id: String::new(),
                term: (*term).into(),
                misheard: misheard.iter().map(|m| (*m).into()).collect(),
                learned: false,
            })
            .collect();
        Dictionary::new(&terms)
    }

    #[test]
    fn corrects_whole_words_in_both_scripts() {
        let d = dictionary(&[
            ("Kural", &["coral", "குரல்"]),
            ("Next.js", &["next js", "nextjs"]),
            ("Priya", &["pria"]),
        ]);
        for (text, expected) in [
            ("Coral open பண்ணு", "Kural open பண்ணு"),
            ("(coral), குரல்!", "(Kural), Kural!"),
            ("coral-ல பாரு", "Kural-ல பாரு"),
            ("use next js here", "use Next.js here"),
            ("use Next-JS, nextjs", "use Next.js, Next.js"),
            ("ask PRIYA", "ask Priya"),
            ("pria pria", "Priya Priya"),
        ] {
            assert_eq!(d.correct(text).as_deref(), Some(expected), "{text}");
        }
        for same in [
            "corals are nice",
            "குரல்கள்",
            "what comes next. JS is",
            "Kural",
            "",
        ] {
            assert_eq!(d.correct(same), None, "{same}");
        }
        assert_eq!(dictionary(&[]).correct("coral"), None);
    }

    #[test]
    fn the_longest_match_wins_and_a_term_is_right_about_itself() {
        let d = dictionary(&[
            ("Go", &["goa"]),
            ("Go Reach", &["goa reach"]),
            ("Goa", &["gova"]),
        ]);
        assert_eq!(d.correct("goa reach gova").unwrap(), "Go Reach Goa");
        assert_eq!(d.correct("goa trip").unwrap(), "Goa trip");
    }

    #[test]
    fn offers_only_a_short_correction() {
        let change = |a, b| changed_words(a, b).map(|c| (c.from, c.to));
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(
            change("open the coral, app", "open the Kural, app"),
            pair("coral", "Kural")
        );
        assert_eq!(
            change("go reach came", "Kaviyarasu came"),
            pair("go reach", "Kaviyarasu")
        );
        assert_eq!(change("நான் வரேன்", "நான் வர்றேன்"), pair("வரேன்", "வர்றேன்"));
        for (a, b) in [
            ("hello there", "Hello there."),
            ("one two", "one two three"),
            ("a b c d e", "v w x y z"),
            ("", "new"),
            ("same", "same"),
        ] {
            assert_eq!(change(a, b), None, "{a} → {b}");
        }
    }
}
