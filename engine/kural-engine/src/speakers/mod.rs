//! Decides who said each word, and builds the lines of a transcript.

pub mod group;
pub mod names;

use crate::Track;
use crate::pipeline::echo::{TimedWord, echoes};

/// A stretch where one voice was heard. Times are on the meeting's timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start_ms: i64,
    pub end_ms: i64,
    pub voice: i64,
}

/// One transcribed piece of sound.
#[derive(Clone, Debug)]
pub struct Piece {
    pub track: Track,
    pub start_ms: i64,
    pub end_ms: i64,
    /// `None` if the model failed on it.
    pub words: Option<Vec<TimedWord>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    /// The only person on the mic (SPK-1).
    You,
    Voice(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewLine {
    pub who: Who,
    pub track: Track,
    pub start_ms: i64,
    pub end_ms: i64,
    pub original: String,
    pub text: String,
    /// Words of `text` that the model wasn't sure of, counted from 0.
    pub unclear: Vec<usize>,
    pub failed: bool,
    pub echo: bool,
    pub overlap: bool,
}

/// Below this, a word is marked as unclear (VIEW-9).
const SURE: f32 = 0.5;

/// Marks the words the model wasn't sure of. `sure` is ignored if it doesn't fit the words.
pub fn mark(words: &mut [TimedWord], sure: &[f32]) {
    if words.len() == sure.len() {
        for (word, &sure) in words.iter_mut().zip(sure) {
            word.unsure = sure < SURE;
        }
    }
}

/// Which words are still unclear after the dictionary changed a line. Both lists are JSON.
pub fn still_unclear(before: &str, after: &str, unclear: &str) -> String {
    let (before, after): (Vec<&str>, Vec<&str>) = (
        before.split_whitespace().collect(),
        after.split_whitespace().collect(),
    );
    let mut left: Vec<usize> = serde_json::from_str(unclear).unwrap_or_default();
    left.retain(|&i| before.len() == after.len() && before.get(i) == after.get(i));
    serde_json::json!(left).to_string()
}

/// Gives each word a time from its length, for models without word times (ECH-2).
pub fn spread(text: &str, start_ms: i64, end_ms: i64) -> Vec<TimedWord> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let letters: usize = words.iter().map(|w| w.chars().count()).sum();
    let at = |done: usize| start_ms + (end_ms - start_ms) * done as i64 / letters.max(1) as i64;
    let mut done = 0;
    words
        .into_iter()
        .map(|word| {
            let start_ms = at(done);
            done += word.chars().count();
            TimedWord {
                text: word.to_owned(),
                start_ms,
                end_ms: at(done),
                unsure: false,
            }
        })
        .collect()
}

fn distance(turn: &Turn, at_ms: i64) -> i64 {
    (turn.start_ms - at_ms).max(at_ms - turn.end_ms).max(0)
}

fn voice_at(turns: &[Turn], at_ms: i64) -> i64 {
    turns
        .iter()
        .min_by_key(|t| distance(t, at_ms))
        .map_or(0, |t| t.voice)
}

/// Below this share, a second voice inside a piece is taken for a wrong guess.
const REAL_SHARE: f64 = 0.15;
/// Words a change of speaker may move, to land on the end of a sentence.
const SNAP: usize = 3;

/// Splits a piece's words where the speaker changes.
fn split(words: &[TimedWord], turns: &[Turn]) -> Vec<(i64, std::ops::Range<usize>)> {
    let mut voices: Vec<i64> = words
        .iter()
        .map(|w| voice_at(turns, (w.start_ms + w.end_ms) / 2))
        .collect();
    let count = |v: i64, voices: &[i64]| voices.iter().filter(|&&x| x == v).count();
    let main = voices
        .iter()
        .copied()
        .max_by_key(|&v| count(v, &voices))
        .unwrap_or(0);
    for i in 0..voices.len() {
        if (count(voices[i], &voices) as f64) < voices.len() as f64 * REAL_SHARE {
            voices[i] = main;
        }
    }
    let mut changes: Vec<usize> = (1..voices.len())
        .filter(|&i| voices[i] != voices[i - 1])
        .collect();
    let owners: Vec<i64> = std::iter::once(0)
        .chain(changes.iter().copied())
        .filter_map(|i| voices.get(i).copied())
        .collect();
    let ends = |i: usize| words[i - 1].text.ends_with(['.', '?', '!']);
    for k in 0..changes.len() {
        let low = if k == 0 { 1 } else { changes[k - 1] + 1 };
        let high = changes.get(k + 1).copied().unwrap_or(words.len()) - 1;
        let at = changes[k];
        let near = (low.max(at.saturating_sub(SNAP))..=high.min(at + SNAP)).filter(|&i| ends(i));
        changes[k] = near.min_by_key(|&i| i.abs_diff(at)).unwrap_or(at);
    }
    let starts = std::iter::once(0).chain(changes.iter().copied());
    let stops = changes.iter().copied().chain([words.len()]);
    owners
        .into_iter()
        .zip(starts.zip(stops))
        .map(|(voice, (start, stop))| (voice, start..stop))
        .collect()
}

fn join<'a>(words: impl Iterator<Item = &'a TimedWord>) -> String {
    let words: Vec<&str> = words.map(|w| w.text.as_str()).collect();
    words.join(" ")
}

/// Two people talking at once for at least this much of a line (SPK-6).
const OVERLAP_SHARE: f64 = 0.3;

fn overlaps(turns: &[Turn], voice: i64, start_ms: i64, end_ms: i64) -> bool {
    let shared: i64 = turns
        .iter()
        .filter(|t| t.voice != voice)
        .map(|other| {
            turns
                .iter()
                .filter(|own| own.voice == voice)
                .map(|own| {
                    let start = own.start_ms.max(other.start_ms).max(start_ms);
                    let end = own.end_ms.min(other.end_ms).min(end_ms);
                    (end - start).max(0)
                })
                .sum::<i64>()
        })
        .sum();
    shared as f64 >= (end_ms - start_ms) as f64 * OVERLAP_SHARE && shared > 0
}

/// `turns` are the voices found on `turns_track`. The other track is one person.
/// Set `check_echo` to `false` for headphone-only meetings to avoid hiding repeated phrases.
pub fn build(
    mut pieces: Vec<Piece>,
    turns: &[Turn],
    turns_track: Track,
    check_echo: bool,
) -> Vec<NewLine> {
    pieces.sort_by_key(|p| (p.start_ms, p.track as u8));
    let call: Vec<TimedWord> = pieces
        .iter()
        .filter(|p| p.track == Track::System)
        .flat_map(|p| p.words.iter().flatten().cloned())
        .collect();
    let mut lines = Vec::new();
    for piece in &pieces {
        let own = piece.track == Track::Mic && turns_track != Track::Mic;
        let Some(words) = &piece.words else {
            let middle = (piece.start_ms + piece.end_ms) / 2;
            lines.push(NewLine {
                who: if own {
                    Who::You
                } else {
                    Who::Voice(voice_at(turns, middle))
                },
                track: piece.track,
                start_ms: piece.start_ms,
                end_ms: piece.end_ms,
                original: String::new(),
                text: String::new(),
                unclear: vec![],
                failed: true,
                echo: false,
                overlap: false,
            });
            continue;
        };
        if words.is_empty() {
            continue;
        }
        let parts = if own {
            vec![(0, 0..words.len())]
        } else {
            split(words, turns)
        };
        for (voice, range) in parts.into_iter().filter(|(_, r)| !r.is_empty()) {
            let words = &words[range];
            let (start_ms, end_ms) = (words[0].start_ms, words[words.len() - 1].end_ms);
            let hidden = if own && check_echo {
                let from = call.partition_point(|w| w.start_ms < start_ms - 3500);
                let to = call.partition_point(|w| w.start_ms < end_ms + 2000);
                echoes(words, &call[from..to])
            } else {
                vec![]
            };
            let kept: Vec<&TimedWord> = words
                .iter()
                .enumerate()
                .filter(|(i, _)| !hidden.iter().any(|r| r.contains(i)))
                .map(|(_, w)| w)
                .collect();
            let text = join(kept.iter().copied());
            let unclear = (0..kept.len()).filter(|&i| kept[i].unsure).collect();
            lines.push(NewLine {
                who: if own { Who::You } else { Who::Voice(voice) },
                track: piece.track,
                start_ms,
                end_ms,
                original: join(words.iter()),
                echo: text.is_empty(),
                text,
                unclear,
                failed: false,
                overlap: !own && overlaps(turns, voice, start_ms, end_ms),
            });
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(start_ms: i64, end_ms: i64, voice: i64) -> Turn {
        Turn {
            start_ms,
            end_ms,
            voice,
        }
    }

    #[test]
    fn marks_unsure_words_after_hiding_echo() {
        let mut mic = piece(
            Track::Mic,
            200,
            6200,
            "the second page is not loading yes I see it",
        );
        let sure = [0.1, 0.9, 0.9, 0.9, 0.9, 0.9, 0.9, 0.2, 0.9, 0.4];
        mark(mic.words.as_mut().unwrap(), &sure);
        let call = piece(Track::System, 0, 4000, "the second page is not loading");
        let lines = build(vec![call, mic], &[turn(0, 4000, 0)], Track::System, true);
        let mic = lines.iter().find(|l| l.track == Track::Mic).unwrap();
        assert_eq!(
            (mic.text.as_str(), mic.unclear.as_slice()),
            ("yes I see it", [1, 3].as_slice())
        );
        assert_eq!(still_unclear("a coral b", "a Kural b", "[0,1]"), "[0]");
        assert_eq!(still_unclear("a go reach", "a Kaviyarasu", "[0,1]"), "[]");
    }

    fn piece(track: Track, start_ms: i64, end_ms: i64, text: &str) -> Piece {
        Piece {
            track,
            start_ms,
            end_ms,
            words: Some(spread(text, start_ms, end_ms)),
        }
    }

    #[test]
    fn spreads_words_by_their_length() {
        let words = spread("ab abcd ab", 1000, 1800);
        let times: Vec<_> = words.iter().map(|w| (w.start_ms, w.end_ms)).collect();
        assert_eq!(times, [(1000, 1200), (1200, 1600), (1600, 1800)]);
        assert!(spread("  ", 0, 100).is_empty());
    }

    #[test]
    fn splits_a_piece_at_the_sentence_where_the_speaker_changes() {
        let text = "Can you hear me now? Yes I can hear you";
        let turns = [turn(0, 5200, 4), turn(5200, 10_000, 9)];
        let lines = build(
            vec![piece(Track::System, 0, 10_000, text)],
            &turns,
            Track::System,
            true,
        );
        let got: Vec<_> = lines.iter().map(|l| (l.who, l.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (Who::Voice(4), "Can you hear me now?"),
                (Who::Voice(9), "Yes I can hear you")
            ]
        );
    }

    #[test]
    fn one_stray_word_does_not_change_the_speaker() {
        let text = "one two three four five six seven eight nine ten";
        let turns = [turn(0, 9500, 1), turn(9500, 10_000, 2)];
        let lines = build(
            vec![piece(Track::System, 0, 10_000, text)],
            &turns,
            Track::System,
            true,
        );
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].who, Who::Voice(1));
    }

    #[test]
    fn hides_only_the_echo_and_keeps_the_original() {
        let lines = build(
            vec![
                piece(Track::System, 0, 4000, "the second page is not loading"),
                piece(
                    Track::Mic,
                    200,
                    6200,
                    "the second page is not loading yes I see it",
                ),
                piece(Track::Mic, 9000, 9500, "okay"),
            ],
            &[turn(0, 4000, 0)],
            Track::System,
            true,
        );
        let mic: Vec<_> = lines.iter().filter(|l| l.track == Track::Mic).collect();
        assert_eq!(mic[0].text, "yes I see it");
        assert_eq!(
            mic[0].original,
            "the second page is not loading yes I see it"
        );
        assert!(!mic[0].echo);
        assert_eq!((mic[1].who, mic[1].text.as_str()), (Who::You, "okay"));
    }

    #[test]
    fn skips_echo_removal_when_not_on_speakers() {
        let lines = build(
            vec![
                piece(Track::System, 0, 4000, "the second page is not loading"),
                piece(Track::Mic, 200, 4200, "the second page is not loading"),
            ],
            &[turn(0, 4000, 0)],
            Track::System,
            false,
        );
        let mic = lines.iter().find(|l| l.track == Track::Mic).unwrap();
        assert_eq!(mic.text, "the second page is not loading");
        assert!(!mic.echo);
    }

    #[test]
    fn marks_people_talking_together_and_failed_pieces() {
        let mut failed = piece(Track::System, 5000, 6000, "");
        failed.words = None;
        let lines = build(
            vec![piece(Track::System, 0, 4000, "we should go now"), failed],
            &[turn(0, 4000, 1), turn(1000, 3000, 2), turn(5000, 6000, 2)],
            Track::System,
            true,
        );
        assert!(lines[0].overlap);
        assert!(lines[1].failed && !lines[1].overlap);
        assert_eq!(lines[1].who, Who::Voice(2));
    }

    #[test]
    fn several_people_on_one_mic_are_not_all_you() {
        let lines = build(
            vec![
                piece(Track::Mic, 0, 1000, "hello"),
                piece(Track::Mic, 2000, 3000, "hi"),
            ],
            &[turn(0, 1000, 0), turn(2000, 3000, 1)],
            Track::Mic,
            true,
        );
        assert_eq!((lines[0].who, lines[1].who), (Who::Voice(0), Who::Voice(1)));
    }
}
