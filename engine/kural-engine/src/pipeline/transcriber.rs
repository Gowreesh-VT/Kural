//! Cuts a meeting's sound into pieces and transcribes them, during the call and after it.
//! It reads the files the writer makes, so the writer never waits for it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::cutter::{Cutter, FRAME};
use super::echo::Canceller;
use super::segment::{self, ARCHIVE};
use super::wav::WavWriter;
use super::{archive, wav};
use crate::speech::{Helper, Trouble};
use crate::store::{Chunk, Segment};
use crate::{SAMPLE_RATE, SAMPLES_PER_MS, Track};

/// A call app that is quiet may send nothing at all. Wait this long before believing it.
const LATE: i64 = 15 * SAMPLE_RATE as i64;
/// Read at most this much at once.
const STEP: i64 = 30 * SAMPLE_RATE as i64;
/// The echo canceller needs a little sound to settle in after a restart.
const SETTLE: i64 = 10 * SAMPLE_RATE as i64;
const TRIES: i64 = 3;

/// Follows one segment, from wherever it was left.
pub struct Follower {
    pub segment: String,
    folder: PathBuf,
    offset_ms: i64,
    canceller: Canceller,
    cutters: [Cutter; 2],
    /// Sound before this was already cut, for each track.
    cut_to: [i64; 2],
    /// Where the cutters began.
    base: i64,
    at: i64,
    /// Sound not yet handed out, from `base + kept_from`.
    kept: [Vec<i16>; 2],
    kept_from: [i64; 2],
}

/// Reads both tracks of a segment, from the archive if the originals are gone.
pub fn read_both(folder: &Path, from: i64, count: usize) -> io::Result<[Vec<i16>; 2]> {
    match read_once(folder, from, count) {
        // The originals were removed while we read them, so the archive is there now.
        Err(e) if e.kind() == io::ErrorKind::NotFound => read_once(folder, from, count),
        other => other,
    }
}

fn read_once(folder: &Path, from: i64, count: usize) -> io::Result<[Vec<i16>; 2]> {
    let archived = folder.join(ARCHIVE);
    let (mut mic, mut system) = if archived.exists() {
        archive::read(&archived, from, count)?
    } else {
        let files = segment::scan(folder)?;
        (
            segment::read_track(&files, Track::Mic, from, count)?,
            segment::read_track(&files, Track::System, from, count)?,
        )
    };
    mic.resize(count, 0);
    system.resize(count, 0);
    Ok([mic, system])
}

/// How far both tracks can be read while the segment is still being recorded.
pub fn ready(folder: &Path) -> io::Result<i64> {
    let files = segment::scan(folder)?;
    let end = |track| {
        let own = files.iter().filter(|f| f.track == track);
        own.map(|f| f.start + f.samples).max().unwrap_or(0)
    };
    let (mic, system) = (end(Track::Mic), end(Track::System));
    Ok(mic.min(system).max(mic.max(system) - LATE))
}

impl Follower {
    /// `cut_to_ms` is on the meeting's timeline, for the mic and the call.
    pub fn new(segment: &Segment, folder: PathBuf, cut_to_ms: [Option<i64>; 2]) -> Self {
        let cut_to =
            cut_to_ms.map(|ms| ms.map_or(0, |ms| (ms - segment.offset_ms) * SAMPLES_PER_MS));
        let start = (cut_to[0].min(cut_to[1]) - SETTLE).max(0);
        let base = start - start % FRAME as i64;
        Self {
            segment: segment.id.clone(),
            folder,
            offset_ms: segment.offset_ms,
            canceller: Canceller::new(),
            cutters: Default::default(),
            cut_to,
            base,
            at: base,
            kept: Default::default(),
            kept_from: [0; 2],
        }
    }

    /// Reads what is new and returns the pieces that are finished, with their sound.
    /// `length` is the segment's final length, or `None` while it is being recorded.
    /// `cancel_echo` is false when the call was only heard on headphones.
    pub fn advance(
        &mut self,
        length: Option<i64>,
        cancel_echo: bool,
    ) -> io::Result<Vec<(Chunk, Vec<i16>)>> {
        let ready = match length {
            Some(length) => length,
            None => ready(&self.folder)?,
        };
        let mut found = Vec::new();
        loop {
            // Whole frames only. At the very end, silence fills the last one.
            let left = ready - self.at;
            let frame = FRAME as i64;
            let whole = if length.is_some() {
                (left.max(0) + frame - 1) / frame * frame
            } else {
                left.max(0) / frame * frame
            };
            let count = whole.min(STEP);
            let at_end = length.is_some() && whole <= STEP;
            if count > 0 {
                let [mic, system] = read_both(&self.folder, self.at, count as usize)?;
                let mic = if cancel_echo {
                    self.canceller.clean(&mic, &system)
                } else {
                    mic
                };
                self.at += count;
                for (track, audio) in [mic, system].into_iter().enumerate() {
                    self.cutters[track].hear(&audio);
                    self.kept[track].extend(audio);
                }
            }
            for track in Track::ALL {
                self.collect(track, at_end, &mut found);
            }
            if at_end || count < STEP {
                return Ok(found);
            }
        }
    }

    fn collect(&mut self, track: Track, at_end: bool, found: &mut Vec<(Chunk, Vec<i16>)>) {
        let t = track as usize;
        for piece in self.cutters[t].take(at_end) {
            let audio = &self.kept[t][(piece.start - self.kept_from[t]) as usize
                ..(piece.end - self.kept_from[t]) as usize];
            let (start, end) = (self.base + piece.start, self.base + piece.end);
            // After a restart, the first pieces may already be done.
            if (start + end) / 2 >= self.cut_to[t] {
                let chunk = Chunk {
                    id: Uuid::new_v4().to_string(),
                    track,
                    start_ms: self.offset_ms + segment::to_ms(start),
                    end_ms: self.offset_ms + segment::to_ms(end),
                    attempts: 0,
                };
                found.push((chunk, audio.to_vec()));
            }
            self.kept[t].drain(..(piece.end - self.kept_from[t]) as usize);
            self.kept_from[t] = piece.end;
        }
        // Drop long silence, keeping enough for a piece that has started.
        let old = self.kept[t].len() as i64 - 2 * STEP;
        if old > 0 {
            self.kept[t].drain(..old as usize);
            self.kept_from[t] += old;
        }
    }
}

pub fn chunk_path(work: &Path, chunk: &str) -> PathBuf {
    work.join(format!("chunk-{chunk}.wav"))
}

/// Saves a small sound file for a helper to read.
pub fn save_work(path: &Path, audio: &[i16]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // One may be left from when Kural closed halfway, and `create` never overwrites.
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut wav = WavWriter::create(path)?;
    wav.write(audio)?;
    wav.flush()
}

pub enum Outcome {
    /// Finished. Empty if there was no speech. With how sure the model was of each word.
    Text(String, Vec<f32>),
    /// Try again later.
    Again,
    /// Given up on.
    Failed,
    /// The model wrote nonsense. Two halves may do better.
    Split([std::ops::Range<i64>; 2], Vec<i16>),
}

/// Transcribes one chunk. The second value says whether the helper broke.
pub fn transcribe(helper: &mut Helper, chunk: &Chunk, path: &Path) -> (Outcome, bool) {
    let length = chunk.end_ms - chunk.start_ms;
    let request = json!({
        "id": chunk.id, "op": "transcribe", "path": path.to_string_lossy(), "lang": "ta-en",
    });
    let timeout = Duration::from_millis((length * 3).max(20_000) as u64);
    let last = chunk.attempts + 1 >= TRIES;
    match helper.ask(&request, timeout) {
        Ok(reply) => {
            let parts: Vec<&str> = reply["segments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["text"].as_str())
                .collect();
            let sure = reply["segments"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|s| s["sure"].as_array().into_iter().flatten())
                .map(|s| {
                    s.as_f64()
                        .filter(|x| x.is_finite())
                        .map_or(0.0, |x| (x as f32).clamp(0.0, 1.0))
                })
                .collect();
            (Outcome::Text(parts.join(" "), sure), false)
        }
        Err(Trouble::Refused(code)) => match code.as_str() {
            "no_speech" => (Outcome::Text(String::new(), vec![]), false),
            // The same sound gives the same nonsense, so asking again is no use.
            // Halves are cut again until they are too short, so this always ends.
            "invented_text" | "token_limit" => (split(path).unwrap_or(Outcome::Failed), false),
            _ if last => (Outcome::Failed, false),
            _ => (Outcome::Again, false),
        },
        Err(Trouble::Broken) if last => (Outcome::Failed, true),
        Err(Trouble::Broken) => (Outcome::Again, true),
    }
}

/// Cuts at the quietest moment of the middle half. Too short to cut: `None`.
fn split(path: &Path) -> Option<Outcome> {
    let audio = wav::read(path, 0, 60 * SAMPLE_RATE as usize).ok()?;
    let frames = audio.len() / FRAME;
    if frames < 200 {
        return None;
    }
    let energy = |f: usize| -> i64 {
        let part = &audio[f * FRAME..(f + 1) * FRAME];
        part.iter().map(|&s| i64::from(s).pow(2)).sum()
    };
    let cut = (frames / 4..frames * 3 / 4).min_by_key(|&f| energy(f))? * FRAME;
    Some(Outcome::Split(
        [0..cut as i64, cut as i64..audio.len() as i64],
        audio,
    ))
}

/// Speaker separation hears this much at a time.
const BLOCK: i64 = 120 * SAMPLE_RATE as i64;
/// The last block takes this much more, so that no block is too short to know a voice.
const EXTRA: i64 = 60 * SAMPLE_RATE as i64;

/// The end of the block that starts at `at`, or `None` if there is no whole block yet.
/// The blocks are the same during the call and after it.
pub fn block_end(at: i64, ready: i64, finished: bool) -> Option<i64> {
    if ready - at > BLOCK + EXTRA {
        Some(at + BLOCK)
    } else {
        (finished && ready > at).then_some(ready)
    }
}

/// Finds the voices in one block. The reply is kept until the end of the meeting.
pub fn find_voices(helper: &mut Helper, path: &Path, samples: i64) -> Result<Value, Trouble> {
    let request = json!({ "id": "voices", "op": "diarize", "path": path.to_string_lossy() });
    let seconds = samples / i64::from(SAMPLE_RATE);
    helper.ask(&request, Duration::from_secs(60 + seconds as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_the_same_during_and_after_the_call() {
        let second = i64::from(SAMPLE_RATE);
        let all = |length: i64| {
            let (mut at, mut ends) = (0, vec![]);
            while let Some(end) = block_end(at, length, true) {
                ends.push(end / second);
                at = end;
            }
            ends
        };
        assert_eq!(all(400 * second), [120, 240, 400]);
        assert_eq!(all(5 * second), [5]);
        assert!(all(0).is_empty());
        assert_eq!(block_end(0, 180 * second, false), None);
        assert_eq!(block_end(0, 181 * second, false), Some(120 * second));
    }
}
