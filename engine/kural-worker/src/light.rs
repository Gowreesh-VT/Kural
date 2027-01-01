//! Turns speech into text with TinyASR: small, quick, and able to write while someone is speaking.
//!
//! One model knows Tamil, another English, and neither knows a mix. In meetings both listen, and
//! for each piece between two pauses the text of the one that fits is kept. Dictation is only in
//! English. See docs/decisions/0012.

use std::io::Read;
use std::path::Path;

use serde_json::json;
use tinyasr::{
    DEFAULT_BEAM, Event, Files, Models, Options, Session, Transcription, Vad, VadState, Word,
};

use crate::letters;
use crate::speech::{Heard, RATE, answer};

const TAMIL: &str = "ta-te-kn-ml.tzf";
const ENGLISH: &str = "en-ru-uk.tzf";
const VOICE: &str = "silero_vad.onnx";

/// Half a second of quiet ends a piece of dictation.
const PAUSE: usize = RATE / 2;
/// What the speech detector hears at a time.
const STEP: usize = 512;

/// Loads one of the speech models.
fn load(folder: &Path, name: &str) -> Option<Models> {
    let asr = std::fs::read(folder.join(name)).ok()?;
    let vad = std::fs::read(folder.join(VOICE)).ok()?;
    let mut models = Models::load(Files {
        asr: &asr,
        vad: &vad,
    })
    .ok()?;
    models.set_threads(2);
    Some(models)
}

/// For meetings.
struct Ears {
    tamil: Models,
    english: Models,
}

impl Ears {
    fn open(folder: &Path) -> Option<Self> {
        Some(Self {
            tamil: load(folder, TAMIL)?,
            english: load(folder, ENGLISH)?,
        })
    }

    fn transcribe(&self, samples: &[f32]) -> Result<Heard, &'static str> {
        let hear = |models, language| {
            let mut work = Transcription::new(models, language, DEFAULT_BEAM)
                .map_err(|_| "transcription_failed")?;
            work.push(samples);
            work.finish();
            Ok(join(&work.flatten().collect::<Vec<_>>()))
        };
        let text = choose(hear(&self.tamil, "ta")?, hear(&self.english, "en")?);
        // It doesn't say how sure it is of a word.
        Ok((text, vec![]))
    }
}

fn join(words: &[Word]) -> String {
    let words: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    words.join(" ")
}

/// The Tamil model's text if Tamil was spoken, or else the English model's.
fn choose(tamil: String, english: String) -> String {
    let is_tamil = |word: &&str| word.contains(|c| ('\u{0B80}'..='\u{0BFF}').contains(&c));
    let all = tamil.split_whitespace().count();
    let in_tamil = tamil.split_whitespace().filter(is_tamil).count();
    // Above 30%, mixed sentences come out in English letters. Below it, nothing got worse in tests.
    if in_tamil * 100 > all * 15 || english.trim().is_empty() {
        letters::restore(&without_stray_quote(tamil), &english)
    } else {
        english
    }
}

/// The Tamil model ends one sentence in five with a closing quote that was never opened.
fn without_stray_quote(mut text: String) -> String {
    const QUOTES: [char; 6] = ['\'', '"', '‘', '’', '“', '”'];
    let opened = (text.split_whitespace()).any(|word| word.starts_with(QUOTES));
    if text.ends_with(QUOTES) && !opened {
        text.pop();
    }
    text
}

/// What one model has written of the piece being spoken.
#[derive(Default)]
struct Draft {
    done: String,
    open: String,
}

impl Draft {
    /// True if the text changed.
    fn take(&mut self, events: Vec<Event>) -> bool {
        let before = self.text();
        for event in events {
            match event {
                Event::Commit(words) => {
                    add(&mut self.done, &join(&words));
                    self.open.clear();
                }
                Event::Replace(words) => self.done = join(&words),
                Event::Partial { open, tail } => {
                    self.open = join(&open);
                    add(&mut self.open, &join(&tail));
                }
                Event::Eou { .. } => {}
            }
        }
        self.text() != before
    }

    fn text(&self) -> String {
        let mut text = self.done.clone();
        add(&mut text, &self.open);
        text
    }
}

fn add(text: &mut String, more: &str) {
    let more = more.trim();
    if !text.is_empty() && !more.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

/// Notices when a piece has ended.
#[derive(Default)]
struct Pauses {
    spoke: bool,
    quiet: usize,
}

impl Pauses {
    fn step(&mut self, speech: bool) -> bool {
        if speech {
            (self.spoke, self.quiet) = (true, 0);
            return false;
        }
        self.quiet += STEP;
        let ended = self.spoke && self.quiet >= PAUSE;
        if ended {
            self.spoke = false;
        }
        ended
    }
}

/// The English model, listening to one piece.
struct Piece<'a> {
    session: Session<'a>,
    draft: Draft,
}

impl<'a> Piece<'a> {
    fn new(english: &'a Models) -> Option<Self> {
        Some(Self {
            session: Session::new(english, "en", Options::default()).ok()?,
            draft: Draft::default(),
        })
    }

    /// True if the text changed.
    fn push(&mut self, samples: &[f32]) -> bool {
        self.draft.take(self.session.push(samples))
    }

    fn finish(mut self) -> String {
        self.draft.take(self.session.finish());
        self.draft.text()
    }
}

/// Writes while someone speaks. The sound is 16 kHz, mono, 16-bit, without a header. `tell` gets
/// the finished text and the text that may still change. Returns all of it once the sound ends.
fn listen(
    english: &Models,
    voice: &Vad,
    mut sound: impl Read,
    mut tell: impl FnMut(&str, &str),
) -> Option<String> {
    let mut done = String::new();
    let mut piece = Piece::new(english)?;
    let (mut pauses, mut state) = (Pauses::default(), VadState::new());
    let mut bytes = [0; STEP * 2];
    while sound.read_exact(&mut bytes).is_ok() {
        let samples: Vec<f32> = (bytes.as_chunks::<2>().0.iter())
            .map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0)
            .collect();
        let mut changed = piece.push(&samples);
        if pauses.step(voice.chunk(&mut state, &samples) > 0.5) {
            let ended = std::mem::replace(&mut piece, Piece::new(english)?);
            add(&mut done, &ended.finish());
            changed = true;
        }
        if changed {
            tell(&done, &piece.draft.text());
        }
    }
    add(&mut done, &piece.finish());
    Some(done)
}

pub fn run(folder: &str) {
    let Some(ears) = Ears::open(Path::new(folder)) else {
        crate::not_ready();
    };
    crate::say(&json!({ "ready": true, "protocol": 1, "engine": "tinyasr-int4", "words": false }));
    crate::serve(|line| answer(line, |samples| ears.transcribe(samples)));
}

/// Sound comes in on stdin until it is closed. The text goes out as it changes.
pub fn dictate(folder: &str) {
    let folder = Path::new(folder);
    let voice = (std::fs::read(folder.join(VOICE)).ok()).and_then(|v| Vad::from_onnx(&v).ok());
    let (Some(english), Some(voice)) = (load(folder, ENGLISH), voice) else {
        crate::not_ready();
    };
    crate::say(&json!({ "ready": true }));
    let tell = |done: &str, open: &str| crate::say(&json!({ "done": done, "open": open }));
    match listen(&english, &voice, std::io::stdin().lock(), tell) {
        Some(text) => crate::say(&json!({ "text": text })),
        None => std::process::exit(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word {
            text: text.into(),
            start: 0.0,
            end: 0.0,
            join: false,
        }
    }

    #[test]
    fn keeps_the_text_of_the_model_that_fits() {
        let choose = |a: &str, b: &str| choose(a.into(), b.into());
        assert_eq!(
            choose("சரி meeting போலாம்", "sorry meeting"),
            "சரி meeting போலாம்"
        );
        assert_eq!(
            choose(
                "so the meating is at ten tomorrow சரி",
                "So the meeting is at ten tomorrow."
            ),
            "So the meeting is at ten tomorrow."
        );
        // A Tamil sentence with mostly English words.
        let mixed = "ஓகே நான் screen share பண்றேன் can you see it now";
        assert_eq!(
            choose(mixed, "Okay, non-screen share pandrain"),
            mixed.replace("ஓகே", "Okay")
        );
        // English may write nothing for Tamil it can't follow.
        assert_eq!(choose("okay", ""), "okay");
        assert_eq!(choose("", "okay"), "okay");
        assert_eq!(choose("", ""), "");
    }

    #[test]
    fn drops_a_closing_quote_that_was_never_opened() {
        assert_eq!(choose("பேசலாம்.'".into(), String::new()), "பேசலாம்.");
        assert_eq!(choose("சரி.”".into(), String::new()), "சரி.");
        let whole = "அவன் 'சரி.'";
        assert_eq!(choose(whole.into(), String::new()), whole);
    }

    #[test]
    fn a_draft_changes_until_it_is_final() {
        let mut draft = Draft::default();
        let partial = |open: &str, tail: &str| Event::Partial {
            open: vec![word(open)],
            tail: vec![word(tail)],
        };
        assert!(draft.take(vec![partial("hello", "wold")]));
        assert_eq!(draft.text(), "hello wold");
        assert!(!draft.take(vec![Event::Eou { at: 1.0, p: 0.2 }]));
        assert!(draft.take(vec![Event::Commit(vec![word("Hello"), word("world.")])]));
        assert!(draft.take(vec![partial("how", "")]));
        assert_eq!(draft.text(), "Hello world. how");
    }

    #[test]
    fn a_piece_ends_once_after_half_a_second() {
        let mut pauses = Pauses::default();
        assert!(!(0..100).any(|_| pauses.step(false)));
        pauses.step(true);
        let ends: Vec<usize> = (0..100).filter(|_| pauses.step(false)).collect();
        assert_eq!(ends.len(), 1);
        pauses.step(true);
        assert!(!(0..10).any(|_| pauses.step(false)));
    }
}
