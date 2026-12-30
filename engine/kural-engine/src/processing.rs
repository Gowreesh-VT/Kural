//! The background work: transcribing during the call, and everything after it.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::engine::{Inner, lock};
use crate::pipeline::archive;
use crate::pipeline::cutter::FRAME;
use crate::pipeline::echo::plain;
use crate::pipeline::segment::{self, ARCHIVE};
use crate::pipeline::transcriber::{self, Follower, Outcome, chunk_path, read_both, save_work};
use crate::speakers::group::{Block, group};
use crate::speakers::names::{self, Match};
use crate::speakers::{self, Piece, mark, spread};
use crate::speech::{Helper, Trouble};
use crate::store::{Chunk, Heard, Published, Segment, now_ms};
use crate::{
    CaptureMode, Error, Event, Helpers, MeetingState, Result, SAMPLE_RATE, SAMPLES_PER_MS, Track,
};

const LOOK_EVERY: Duration = Duration::from_secs(2);
/// After this many crashes in a row, the helper isn't going to recover by itself.
const CRASHES: u32 = 3;

pub struct Processor {
    speech: Helper,
    voices: Helper,
    /// The segment being followed during the call.
    follower: Option<(String, Follower)>,
    crashes: u32,
    voice_crashes: u32,
}

/// Less sound than this says too little about whose voice it is.
const ENOUGH_TO_NAME: f32 = 3.0;

/// Why a meeting couldn't be finished, as a fixed code.
#[derive(Debug)]
pub enum Stuck {
    Helper,
    Engine(Error),
}

impl<E: Into<Error>> From<E> for Stuck {
    fn from(e: E) -> Self {
        Stuck::Engine(e.into())
    }
}

impl Processor {
    pub fn new(helpers: Helpers) -> Option<Self> {
        let helper = |mut command: Vec<String>| {
            (!command.is_empty()).then(|| Helper::new(command.remove(0), command))
        };
        Some(Self {
            speech: helper(helpers.speech)?,
            voices: helper(helpers.voices)?,
            follower: None,
            crashes: 0,
            voice_crashes: 0,
        })
    }

    /// Reads new sound and saves the finished pieces as chunks.
    fn cut(
        &mut self,
        inner: &Inner,
        meeting: &str,
        transcript: &str,
        part: &Segment,
        length: Option<i64>,
    ) -> std::result::Result<(), Stuck> {
        let same = |(t, f): &(String, Follower)| t == transcript && f.segment == part.id;
        let mut follower = match self.follower.take_if(|f| same(f)) {
            Some((_, follower)) => follower,
            None => {
                let store = lock(&inner.store);
                let cut_to = [
                    store.cut_to(transcript, &part.id, Track::Mic)?,
                    store.cut_to(transcript, &part.id, Track::System)?,
                ];
                Follower::new(part, inner.segment_folder(meeting, part), cut_to)
            }
        };
        let work = inner.work_folder(meeting);
        for (chunk, audio) in follower.advance(length, inner.may_echo(meeting))? {
            // The file first, so a saved chunk always has its sound.
            save_work(&chunk_path(&work, &chunk.id), &audio)?;
            lock(&inner.store).add_chunk(transcript, &part.id, &chunk)?;
        }
        if length.is_none() {
            self.follower = Some((transcript.to_owned(), follower));
        }
        Ok(())
    }

    /// Transcribes one waiting chunk. False if none is waiting.
    fn transcribe_one(
        &mut self,
        inner: &Inner,
        meeting: &str,
        transcript: &str,
    ) -> std::result::Result<bool, Stuck> {
        let Some(chunk) = lock(&inner.store).next_chunk(transcript)? else {
            return Ok(false);
        };
        let work = inner.work_folder(meeting);
        let path = chunk_path(&work, &chunk.id);
        let (outcome, broke) = transcriber::transcribe(&mut self.speech, &chunk, &path);
        self.crashes = if broke { self.crashes + 1 } else { 0 };
        let done = match outcome {
            Outcome::Text(text, sure) => Some(Some((text, sure))),
            Outcome::Failed => Some(None),
            Outcome::Again => {
                lock(&inner.store).retry_chunk(&chunk.id)?;
                None
            }
            Outcome::Split(halves, audio) => {
                let segment = inner.segment_at(meeting, chunk.start_ms)?;
                for half in halves {
                    let part = Chunk {
                        id: uuid::Uuid::new_v4().to_string(),
                        track: chunk.track,
                        start_ms: chunk.start_ms + segment::to_ms(half.start),
                        end_ms: chunk.start_ms + segment::to_ms(half.end),
                        attempts: 0,
                    };
                    let sound = &audio[half.start as usize..half.end as usize];
                    save_work(&chunk_path(&work, &part.id), sound)?;
                    lock(&inner.store).add_chunk(transcript, &segment.id, &part)?;
                }
                Some(Some((String::new(), vec![])))
            }
        };
        if let Some(heard) = done {
            let heard = heard.as_ref().map(|(t, s)| (t.as_str(), s.as_slice()));
            lock(&inner.store).finish_chunk(&chunk.id, heard)?;
            let _ = fs::remove_file(path);
        }
        if self.crashes >= CRASHES {
            return Err(Stuck::Helper);
        }
        Ok(true)
    }

    fn building(&mut self, inner: &Inner, meeting: &str) -> std::result::Result<String, Stuck> {
        let engine = self.speech.engine().map_err(|_| Stuck::Helper)?;
        Ok(lock(&inner.store).building(meeting, &engine)?)
    }

    /// A little work during the call. The rest waits for the next turn.
    fn follow(&mut self, inner: &Inner) -> std::result::Result<bool, Stuck> {
        let Some((meeting, part)) = inner.live() else {
            return Ok(false);
        };
        // Leave a helper that keeps breaking alone until the call ends.
        if self.crashes >= CRASHES || inner.struggling.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let transcript = self.building(inner, &meeting)?;
        self.cut(inner, &meeting, &transcript, &part, None)?;
        let heard = self.transcribe_one(inner, &meeting, &transcript)?;
        if self.voice_crashes >= CRASHES {
            return Ok(heard);
        }
        // After a resume, this also does the earlier parts again.
        let segments = lock(&inner.store).segments(&meeting)?;
        let lengths = segments
            .iter()
            .map(|s| {
                let done = s.id != part.id;
                done.then(|| inner.segment_length(&meeting, s)).transpose()
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(self.hear_block(inner, &meeting, &segments, &lengths)? || heard)
    }

    /// Everything that is left once a call has ended. False if the user resumed meanwhile.
    fn finish(
        &mut self,
        inner: &Inner,
        meeting: &str,
        run: i64,
    ) -> std::result::Result<bool, Stuck> {
        self.crashes = 0;
        self.voice_crashes = 0;
        let transcript = self.building(inner, meeting)?;
        let segments = lock(&inner.store).segments(meeting)?;
        let lengths = segments
            .iter()
            .map(|part| inner.segment_length(meeting, part))
            .collect::<Result<Vec<i64>>>()?;
        for (part, &length) in segments.iter().zip(&lengths) {
            let kept = self
                .follower
                .as_ref()
                .is_some_and(|(_, f)| f.segment == part.id);
            // A segment that is already in the archive was cut before it got there.
            let folder = inner.segment_folder(meeting, part);
            if kept || !folder.join(ARCHIVE).exists() || !inner.was_cut(&transcript, part)? {
                self.cut(inner, meeting, &transcript, part, Some(length))?;
            }
        }
        let total = lock(&inner.store).unfinished(&transcript)?.max(1);
        let mut told = 0.0;
        while self.transcribe_one(inner, meeting, &transcript)? {
            if lock(&inner.store).processing_run(meeting)? != Some(run) {
                return Ok(false);
            }
            let left = lock(&inner.store).unfinished(&transcript)?;
            let done = (1.0 - left as f32 / total as f32).max(0.0);
            if done - told >= 0.01 {
                told = done;
                inner.listener.on_event(Event::ProcessingProgress {
                    meeting_id: meeting.to_owned(),
                    done,
                });
            }
        }
        let ends: Vec<_> = lengths.iter().map(|&length| Some(length)).collect();
        while self.hear_block(inner, meeting, &segments, &ends)? {
            if lock(&inner.store).processing_run(meeting)? != Some(run) {
                return Ok(false);
            }
        }
        let track = inner.voices_track(meeting)?;
        let (turns, names) = inner.group_voices(meeting, &segments, &lengths, track)?;
        let mut heard = lock(&inner.store).heard(&transcript)?;
        // When people share one mic, a quiet reply may be someone sitting further away.
        if track != Track::Mic {
            inner.drop_faint_fillers(meeting, &segments, &mut heard)?;
        }
        let pieces = heard
            .into_iter()
            .map(|h| Piece {
                track: h.track,
                start_ms: h.start_ms,
                end_ms: h.end_ms,
                words: h.text.map(|t| {
                    let mut words = spread(&t, h.start_ms, h.end_ms);
                    mark(&mut words, &h.sure);
                    words
                }),
            })
            .collect();
        let lines = speakers::build(pieces, &turns, track, inner.may_echo(meeting));
        // With `Waiting`, the meeting is ready too, but still shows the old transcript.
        let published = lock(&inner.store).publish(meeting, &transcript, run, &lines, &names)?;
        Ok(published != Published::TooLate)
    }

    /// Finds the voices in the next block that hasn't been done. False if there is none yet.
    /// `lengths` has the final length of each segment, or `None` for the one being recorded.
    fn hear_block(
        &mut self,
        inner: &Inner,
        meeting: &str,
        segments: &[Segment],
        lengths: &[Option<i64>],
    ) -> std::result::Result<bool, Stuck> {
        let track = inner.voices_track(meeting)?;
        let work = inner.work_folder(meeting);
        for (part, length) in segments.iter().zip(lengths) {
            let folder = inner.segment_folder(meeting, part);
            let ready = match length {
                Some(length) => *length,
                None => transcriber::ready(&folder)?,
            };
            let mut at = 0;
            while let Some(end) = transcriber::block_end(at, ready, length.is_some()) {
                let saved = voices_path(&work, part, track, at);
                if saved.exists() {
                    at = end;
                    continue;
                }
                let audio = &read_both(&folder, at, (end - at) as usize)?[track as usize];
                let nobody = json!({ "turns": [], "voices": [] });
                let reply = if is_near_silence(audio) {
                    nobody
                } else {
                    let sound = work.join("voices.wav");
                    save_work(&sound, audio)?;
                    let reply = transcriber::find_voices(&mut self.voices, &sound, end - at);
                    let _ = fs::remove_file(&sound);
                    match reply {
                        Ok(reply) => reply,
                        Err(Trouble::Refused(_)) => nobody,
                        Err(Trouble::Broken) => {
                            self.voice_crashes += 1;
                            return if self.voice_crashes >= CRASHES {
                                Err(Stuck::Helper)
                            } else {
                                Ok(true)
                            };
                        }
                    }
                };
                self.voice_crashes = 0;
                // A half-written file must never look finished.
                let half = saved.with_extension("part");
                fs::create_dir_all(&work)?;
                fs::write(&half, reply.to_string())?;
                fs::rename(&half, &saved)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn rest(&mut self) {
        self.speech.stop();
        self.voices.stop();
    }
}

/// Holds voice features, so it is deleted with the other working files.
fn voices_path(work: &Path, part: &Segment, track: Track, at: i64) -> PathBuf {
    work.join(format!("voices-{}-{}-{at:09}.json", part.id, track.name()))
}

/// True when no moment is louder than -65 dBFS, so there is no voice to find. One short remark
/// in a quiet block is enough to look.
fn is_near_silence(audio: &[i16]) -> bool {
    const QUIET: f64 = 18.42;
    audio.chunks(SAMPLE_RATE as usize / 10).all(|part| {
        let sum: f64 = part.iter().map(|&s| f64::from(s).powi(2)).sum();
        sum / (part.len() as f64) < QUIET * QUIET
    })
}

/// A lone "ம்" or "ஆ" on the mic this far below the user's own voice is a noise. The model turns
/// almost any small sound into one of these. On a real call, true ones were at most 10 dB below.
const FAINT_DB: f64 = 16.0;

fn is_filler(text: &str) -> bool {
    let mut words = text.split_whitespace().map(plain);
    matches!(
        words.next().as_deref(),
        Some("ம்" | "ம்ம்" | "ஆ" | "ஆஹ" | "hmm" | "mm" | "uh" | "ah")
    ) && words.next().is_none()
}

/// The level that a share of the 20 ms frames stay under, in dBFS.
fn level(audio: &[i16], share: usize) -> Option<f64> {
    let mut levels: Vec<f64> = audio
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| f.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / f.len() as f64)
        .collect();
    levels.sort_unstable_by(f64::total_cmp);
    let power = levels.get((levels.len() * share / 100).min(levels.len().checked_sub(1)?))?;
    Some(10.0 * (power.max(1e-3) / 32_768_f64.powi(2)).log10())
}

impl Inner {
    /// Leaves out noises on the mic that the model wrote down as a short reply.
    fn drop_faint_fillers(
        &self,
        meeting: &str,
        segments: &[Segment],
        heard: &mut Vec<Heard>,
    ) -> Result<()> {
        let sound = |h: &Heard| -> Result<Vec<i16>> {
            let Some(part) = segments.iter().rfind(|s| s.offset_ms <= h.start_ms) else {
                return Ok(vec![]);
            };
            let from = (h.start_ms - part.offset_ms) * SAMPLES_PER_MS;
            let count = ((h.end_ms - h.start_ms) * SAMPLES_PER_MS) as usize;
            let [mic, _] = read_both(&self.segment_folder(meeting, part), from, count)?;
            Ok(mic)
        };
        let text = |h: &Heard| h.text.clone().unwrap_or_default();
        let mine = |h: &&Heard| h.track == Track::Mic;
        if !heard.iter().filter(mine).any(|h| is_filler(&text(h))) {
            return Ok(());
        }
        // The user's own voice, from the longest things they said.
        let mut said: Vec<&Heard> = heard
            .iter()
            .filter(mine)
            .filter(|h| text(h).split_whitespace().count() > 3)
            .collect();
        said.sort_by_key(|h| h.start_ms - h.end_ms);
        let mut voice = Vec::new();
        for h in said.into_iter().take(20) {
            voice.extend(sound(h)?);
        }
        // Without enough of their voice there is nothing to compare with, so keep everything.
        if voice.len() < 5 * SAMPLE_RATE as usize {
            return Ok(());
        }
        let Some(own) = level(&voice, 90) else {
            return Ok(());
        };
        let mut keep = Vec::with_capacity(heard.len());
        for h in heard.iter() {
            let noise = h.track == Track::Mic
                && is_filler(&text(h))
                && level(&sound(h)?, 90).is_none_or(|l| l < own - FAINT_DB);
            keep.push(!noise);
        }
        let mut keep = keep.into_iter();
        heard.retain(|_| keep.next().unwrap_or(true));
        Ok(())
    }

    fn work_folder(&self, meeting: &str) -> PathBuf {
        self.folder(meeting).join("work")
    }

    /// The track with more than one person on it.
    fn voices_track(&self, meeting: &str) -> Result<Track> {
        let mode = lock(&self.store).meeting(meeting)?.and_then(|m| m.mode);
        Ok(match mode {
            Some(CaptureMode::MicOnly) => Track::Mic,
            _ => Track::System,
        })
    }

    /// Looks at the whole meeting at once, so a person keeps one label after a resume (SPK-5).
    fn group_voices(
        &self,
        meeting: &str,
        segments: &[Segment],
        lengths: &[i64],
        track: Track,
    ) -> Result<(Vec<speakers::Turn>, HashMap<i64, Match>)> {
        let work = self.work_folder(meeting);
        let mut blocks = Vec::new();
        let mut model = None;
        for (part, &length) in segments.iter().zip(lengths) {
            let mut at = 0;
            while let Some(end) = transcriber::block_end(at, length, true) {
                let path = voices_path(&work, part, track, at);
                let start_ms = part.offset_ms + segment::to_ms(at);
                let reply: Option<Value> = serde_json::from_slice(&fs::read(&path)?).ok();
                let block = reply.as_ref().and_then(|r| Block::read(r, start_ms));
                let made_by = reply.as_ref().and_then(|r| r["model"].as_str());
                model = model.or(made_by.map(str::to_owned));
                if block.is_none() {
                    // Not readable, so the next try makes it again.
                    let _ = fs::remove_file(&path);
                }
                blocks.push(block.ok_or_else(|| io::Error::other("voices"))?);
                at = end;
            }
        }
        let (turns, voices) = group(&blocks);
        let prints = match model {
            Some(model) => self.known_voices(&model, track == Track::Mic)?,
            None => vec![],
        };
        let names = voices
            .iter()
            .filter(|v| v.seconds >= ENOUGH_TO_NAME)
            .map(|v| (v.voice, names::who(&v.vector, &prints)))
            .collect();
        Ok((turns, names))
    }

    fn segment_at(&self, meeting: &str, at_ms: i64) -> Result<Segment> {
        lock(&self.store)
            .segments(meeting)?
            .into_iter()
            .rfind(|s| s.offset_ms <= at_ms)
            .ok_or(Error::NoSuchMeeting)
    }

    fn was_cut(&self, transcript: &str, part: &Segment) -> Result<bool> {
        let store = lock(&self.store);
        Ok(store.cut_to(transcript, &part.id, Track::Mic)?.is_some()
            || store.cut_to(transcript, &part.id, Track::System)?.is_some())
    }

    fn segment_length(&self, meeting: &str, part: &Segment) -> Result<i64> {
        let folder = self.segment_folder(meeting, part);
        let archived = folder.join(ARCHIVE);
        Ok(if archived.exists() {
            archive::length(&archived)?
        } else {
            segment::length(&segment::scan(&folder)?)
        })
    }

    /// Every step is safe to run twice.
    fn process(&self, meeting: &str, processor: &mut Option<Processor>) -> Result<()> {
        let Some(run) = lock(&self.store).processing_run(meeting)? else {
            let state = lock(&self.store).meeting(meeting)?.map(|m| m.state);
            return if state == Some(MeetingState::Ready) {
                self.archive_meeting(meeting)
            } else {
                Ok(())
            };
        };
        let result = self.finish_meeting(meeting, run, processor);
        let error = match result {
            Ok(true) => None,
            Ok(false) => return Ok(()), // resumed; the next stop queues it again
            Err(Stuck::Helper) => Some("helper_stopped"),
            Err(Stuck::Engine(Error::Database(_))) => Some("database"),
            Err(Stuck::Engine(_)) => Some("audio_file"),
        };
        if lock(&self.store).finish(meeting, run, error)? {
            let meeting_id = meeting.to_owned();
            self.listener.on_event(match error {
                None => Event::MeetingReady { meeting_id },
                Some(code) => Event::MeetingFailed {
                    meeting_id,
                    error_code: code.to_owned(),
                },
            });
            if error.is_none() {
                // The transcript is ready, so the user doesn't wait for this. If it fails, the
                // originals stay and the next launch tries again.
                let _ = self.archive_meeting(meeting);
            }
        }
        Ok(())
    }

    fn finish_meeting(
        &self,
        meeting: &str,
        run: i64,
        processor: &mut Option<Processor>,
    ) -> std::result::Result<bool, Stuck> {
        // Not inside the `for`, which would hold the lock for the whole loop.
        let segments = lock(&self.store).segments(meeting)?;
        for part in &segments {
            if !self.is_live(part) && !self.segment_folder(meeting, part).join(ARCHIVE).exists() {
                self.save_segment(meeting, part)?;
            }
        }
        let Some(processor) = processor else {
            return Ok(true); // recording only
        };
        let finished = processor.finish(self, meeting, run);
        if self.live().is_none() {
            processor.rest();
        }
        if matches!(finished, Ok(true)) {
            let _ = fs::remove_dir_all(self.work_folder(meeting));
        }
        finished
    }

    /// Compresses each segment. The originals go once the archive is checked and the meeting
    /// has a transcript (REC-18, ECH-4).
    pub fn archive_meeting(&self, meeting: &str) -> Result<()> {
        // Not inside the `for`, which would hold the lock for the whole loop.
        let segments = lock(&self.store).segments(meeting)?;
        for part in &segments {
            if self.is_live(part) {
                continue;
            }
            let folder = self.segment_folder(meeting, part);
            let target = folder.join(ARCHIVE);
            let files = match segment::scan(&folder) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                other => other?,
            };
            if !target.exists() {
                if files.is_empty() {
                    continue;
                }
                archive::compress(&folder, &files)?;
            }
            if !lock(&self.store).has_archive(&part.id)? {
                let length = archive::verify(&target)?;
                lock(&self.store).save_archive(part, length)?;
            }
            if !files.is_empty() && lock(&self.store).has_transcript(meeting)? {
                lock(&self.store).forget_originals(&part.id)?;
                for file in &files {
                    fs::remove_file(&file.path)?;
                }
            }
        }
        Ok(())
    }
}

/// How often to look for old Trash and a missing backup.
const TIDY_EVERY: Duration = Duration::from_secs(3600);

pub fn run(inner: &Weak<Inner>, todo: &Receiver<String>, processor: &Mutex<Option<Processor>>) {
    let mut wait = LOOK_EVERY;
    let mut tidied: Option<Instant> = None;
    loop {
        let job = todo.recv_timeout(wait);
        let Some(inner) = inner.upgrade() else { return };
        let mut processor = lock(processor);
        match job {
            // A database error leaves the meeting in "processing", so the next launch tries again.
            Ok(meeting) => {
                let _ = inner.process(&meeting, &mut processor);
                // It may have been deleted for good while it was being worked on.
                if let Ok(false) = lock(&inner.store).exists(&meeting) {
                    let _ = fs::remove_dir_all(inner.folder(&meeting));
                }
                // After a resume, a voice may have to be made again.
                inner.save_voices();
            }
            Err(RecvTimeoutError::Disconnected) => return,
            // Only while nothing else is going on.
            Err(RecvTimeoutError::Timeout) => {
                if inner.session_meeting().is_none()
                    && tidied.is_none_or(|t| t.elapsed() > TIDY_EVERY)
                {
                    tidied = Some(Instant::now());
                    inner.tidy(now_ms());
                }
            }
        }
        // During a call, keep going while chunks are waiting. Trouble here only means more to
        // do afterwards.
        let busy = match processor.as_mut() {
            Some(processor) => processor.follow(&inner).unwrap_or(false),
            None => false,
        };
        wait = if busy { Duration::ZERO } else { LOOK_EVERY };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lone_short_replies_are_fillers() {
        for yes in ["ம்", "ம்.", "ஆ", "Hmm"] {
            assert!(is_filler(yes), "{yes}");
        }
        for no in ["", "சரி", "ம் okay", "ஆமா", "no"] {
            assert!(!is_filler(no), "{no}");
        }
    }

    #[test]
    fn a_short_quiet_remark_is_not_silence() {
        let mut block = vec![3_i16; 120 * SAMPLE_RATE as usize];
        assert!(is_near_silence(&block));
        block[800_000..816_000].fill(150); // 1 second at -47 dBFS
        assert!(!is_near_silence(&block));
        assert!(is_near_silence(&[]));
    }
}
