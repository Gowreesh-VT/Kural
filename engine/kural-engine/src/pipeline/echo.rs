//! Removing the other people's voices from the microphone when the call is on speakers.
//! `Canceller` works on the sound; `echo_range` on the text it misses (PRD 9.2, 11.9 C).

// Lists of ranges are what this file is about.
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;

use sonora::config::{EchoCanceller, HighPassFilter};
use sonora::{AudioProcessing, Config, StreamConfig};
use unicode_general_category::{GeneralCategory, get_general_category};
use unicode_normalization::UnicodeNormalization;

use crate::SAMPLE_RATE;

/// 10 ms, the only block length WebRTC takes.
pub const BLOCK: usize = SAMPLE_RATE as usize / 100;

pub struct Canceller {
    tool: AudioProcessing,
    /// The mic gave nothing at all in the last block.
    was_off: bool,
}

impl Canceller {
    pub fn new() -> Self {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            ..Config::default()
        };
        Self {
            tool: AudioProcessing::builder()
                .config(config)
                .capture_config(StreamConfig::new(SAMPLE_RATE, 1))
                .render_config(StreamConfig::new(SAMPLE_RATE, 1))
                .build(),
            was_off: false,
        }
    }

    /// Cleans `mic` using the call's sound from the same moment. Both must be the same length,
    /// in whole blocks. Falls back to the original sound rather than losing any.
    pub fn clean(&mut self, mic: &[i16], call: &[i16]) -> Vec<i16> {
        let mut out = mic.to_vec();
        let mut ignored = [0; BLOCK];
        for ((mic, call), out) in mic
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .zip(call.as_chunks::<BLOCK>().0)
            .zip(out.as_chunks_mut::<BLOCK>().0)
        {
            let done = self
                .tool
                .process_render_i16(call, &mut ignored)
                .and_then(|()| self.tool.process_capture_i16(mic, out));
            if done.is_err() {
                out.copy_from_slice(mic);
            }
            // It adds faint sound of its own to a muted mic, which the model turns into words.
            // The first block may still hold the end of a word.
            let off = mic.iter().all(|&s| s == 0);
            if off && self.was_off {
                out.fill(0);
            }
            self.was_off = off;
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimedWord {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The model may well be wrong about this one.
    pub unsure: bool,
}

/// Keeps letters, numbers and combining marks. Without the marks, Tamil loses its vowels.
pub fn plain(word: &str) -> String {
    word.nfc()
        .flat_map(char::to_lowercase)
        .filter(|&c| is_letter(c))
        .collect()
}

pub fn is_letter(c: char) -> bool {
    use GeneralCategory::{EnclosingMark, NonspacingMark, SpacingMark};
    c.is_alphanumeric()
        || matches!(
            get_general_category(c),
            NonspacingMark | SpacingMark | EnclosingMark
        )
}

const MIN_WORDS: usize = 4;
/// How much later or earlier than the call a mic word may be and still be its echo.
/// Kept wide enough to tolerate estimated word timings when the model has no timestamps.
const BEHIND_MS: i64 = 3_000;
const AHEAD_MS: i64 = 500;

/// Every run of mic words that repeats the call at the same moment. About 1 word in 4 may
/// differ. `call` holds the call's words from around the same time.
pub fn echoes(mic: &[TimedWord], call: &[TimedWord]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut todo = vec![0..mic.len()];
    while let Some(part) = todo.pop() {
        if let Some(echo) = echo_range(&mic[part.clone()], call) {
            let echo = part.start + echo.start..part.start + echo.end;
            todo.push(part.start..echo.start);
            todo.push(echo.end..part.end);
            found.push(echo);
        }
    }
    found.sort_by_key(|r| r.start);
    found
}

fn echo_range(mic: &[TimedWord], call: &[TimedWord]) -> Option<Range<usize>> {
    #[derive(Clone, Copy, Default)]
    struct Cell {
        score: i32,
        start: usize,
        hits: usize,
    }

    let m: Vec<String> = mic.iter().map(|w| plain(&w.text)).collect();
    let c: Vec<String> = call.iter().map(|w| plain(&w.text)).collect();
    let mut above = vec![Cell::default(); c.len() + 1];
    let (mut best, mut best_end) = (Cell::default(), 0);
    for i in 1..=m.len() {
        let mut row = vec![Cell::default(); c.len() + 1];
        for j in 1..=c.len() {
            let lag = mic[i - 1].start_ms - call[j - 1].start_ms;
            let hit = !m[i - 1].is_empty()
                && m[i - 1] == c[j - 1]
                && (-AHEAD_MS..=BEHIND_MS).contains(&lag);
            let before = above[j - 1];
            let mut cell = if hit {
                Cell {
                    score: before.score + 1,
                    start: if before.score == 0 {
                        i - 1
                    } else {
                        before.start
                    },
                    hits: before.hits + 1,
                }
            } else {
                Cell {
                    score: before.score - 1,
                    ..before
                }
            };
            for skipped in [above[j], row[j - 1]] {
                if skipped.score - 1 > cell.score {
                    cell = Cell {
                        score: skipped.score - 1,
                        ..skipped
                    };
                }
            }
            if cell.score <= 0 {
                cell = Cell::default();
            }
            row[j] = cell;
            if cell.score > best.score {
                (best, best_end) = (cell, i);
            }
        }
        above = row;
    }
    let length = best_end - best.start;
    (best.hits >= MIN_WORDS && best.hits * 4 >= length * 3).then_some(best.start..best_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_muted_mic_stays_silent_however_loud_the_call_is() {
        let call: Vec<i16> = (0..BLOCK as i32 * 500)
            .map(|n| ((n * 7919 % 200 - 100) * 120) as i16)
            .collect();
        let clean = Canceller::new().clean(&vec![0; call.len()], &call);
        assert!(clean[BLOCK..].iter().all(|&s| s == 0));
    }

    fn said(text: &str, start_ms: i64) -> Vec<TimedWord> {
        text.split(' ')
            .enumerate()
            .map(|(i, word)| TimedWord {
                text: word.into(),
                start_ms: start_ms + i as i64 * 300,
                end_ms: start_ms + i as i64 * 300 + 300,
                unsure: false,
            })
            .collect()
    }

    #[test]
    fn finds_echoes_and_keeps_the_users_own_words() {
        let call = said("the second page is not loading for me", 10_000);
        let check = |text: &str, at: i64| echoes(&said(text, at), &call);
        assert_eq!(
            check("The second page is not loading for me.", 10_150),
            [0..8]
        );
        assert_eq!(
            check("the second stage is not loading for me", 10_150),
            [0..8]
        );
        assert_eq!(
            check(
                "the second page is not loading for me okay I will check",
                10_150
            ),
            [0..8]
        );
        // Also catches echo when word timestamps are only rough estimates.
        assert_eq!(
            check("the second page is not loading for me", 12_000),
            [0..8]
        );
        // The user repeats it 2 seconds after it ends, or says something short.
        assert!(check("the second page is not loading for me", 14_400).is_empty());
        assert!(check("the second page", 10_100).is_empty());
        assert!(check("I think we should ship this on Friday", 10_100).is_empty());
    }

    #[test]
    fn finds_a_tamil_echo_but_tells_vowels_apart() {
        let call = said("நான் இப்போ screen share பண்றேன் பாருங்க", 0);
        let echo = said("நான் இப்போ screen share பண்றேன் பாருங்க", 200);
        assert_eq!(echoes(&echo, &call), [0..6]);
        assert_ne!(plain("பண்றேன்"), plain("பண்றான்"));
        assert_eq!(plain("\"பண்றேன்,\""), "பண்றேன்");
    }

    #[test]
    fn finds_two_echoes_around_the_users_words() {
        let call = [
            said("one two three four", 0),
            said("five six seven eight", 5000),
        ]
        .concat();
        let mic = [
            said("one two three four", 100),
            said("no wait please stop", 2000),
            said("five six seven eight", 5100),
        ]
        .concat();
        assert_eq!(echoes(&mic, &call), [0..4, 8..12]);
    }

    /// Bursts of noise that come and go like speech.
    fn voice(seconds: usize, mut seed: u32) -> Vec<i16> {
        (0..seconds * SAMPLE_RATE as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let speaking = (i / 4800) % 3 != 2;
                let noise = (seed >> 17) as i32 - 16_384;
                if speaking { (noise / 4) as i16 } else { 0 }
            })
            .collect()
    }

    fn energy(audio: &[i16]) -> f64 {
        audio.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / audio.len() as f64
    }

    #[test]
    fn removes_the_call_from_the_mic_and_keeps_the_user() {
        let call = voice(20, 7);
        let delay = 16 * 60; // 60 ms through the room
        let mut mic: Vec<i16> = vec![0; delay];
        mic.extend(call[..call.len() - delay].iter().map(|s| s / 3));
        let settled = 16_000 * 8..;
        let cleaned = Canceller::new().clean(&mic, &call);
        let left = energy(&cleaned[settled.clone()]) / energy(&mic[settled.clone()]);
        assert!(10.0 * left.log10() < -20.0, "{:.1} dB", 10.0 * left.log10());

        let user = voice(20, 99);
        let alone = Canceller::new().clean(&user, &vec![0; user.len()]);
        let kept = energy(&alone[settled.clone()]) / energy(&user[settled]);
        assert!(
            (10.0 * kept.log10()).abs() < 1.5,
            "{:.1} dB",
            10.0 * kept.log10()
        );
    }
}
