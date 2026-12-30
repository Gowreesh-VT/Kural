use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use unicode_normalization::UnicodeNormalization;

use super::library::terms;
use super::people::{carry_edits, carry_names, save_match, shown};
use super::{Store, new_id, now_ms};
use crate::dictionary::Dictionary;
use crate::speakers::names::Match;
use crate::speakers::{NewLine, Who, still_unclear};
use crate::text::tanglish::tanglish;
use crate::{Letters, Line, Result, Track};

/// A piece of sound waiting for the speech model. Times are on the meeting's timeline.
pub struct Chunk {
    pub id: String,
    pub track: Track,
    pub start_ms: i64,
    pub end_ms: i64,
    pub attempts: i64,
}

/// A finished chunk. `text` is `None` if the model failed on it.
pub struct Heard {
    pub track: Track,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: Option<String>,
    /// How sure the model was of each word, if it said so.
    pub sure: Vec<f32>,
}

/// What became of a finished transcript.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Published {
    Yes,
    /// The meeting was resumed or deleted meanwhile.
    TooLate,
    /// The user's edits don't all fit, so the old one stays until they decide.
    Waiting,
}

impl Store {
    /// The transcript being built, made if there is none. After a resume it starts with the
    /// finished chunks of the current one, if they came from the same model.
    pub fn building(&mut self, meeting: &str, engine: &str) -> Result<String> {
        let tx = self.db.transaction()?;
        let found: Option<String> = tx
            .query_row(
                "SELECT id FROM transcripts WHERE meeting_id = ?1 AND state = 'building' AND engine = ?2",
                [meeting, engine],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = found {
            return Ok(id);
        }
        tx.execute(
            "DELETE FROM transcripts WHERE meeting_id = ?1 AND state = 'building'",
            [meeting],
        )?;
        let id = new_id();
        tx.execute(
            "INSERT INTO transcripts SELECT ?1, id, 'building', ?3, stop_seq, ?4 FROM meetings WHERE id = ?2",
            params![id, meeting, engine, now_ms()],
        )?;
        tx.execute(
            "INSERT INTO chunks
             SELECT lower(hex(randomblob(16))), ?1, segment_id, track, start_ms, end_ms, state, result_json, attempts
             FROM chunks WHERE state IN ('done','failed') AND transcript_id =
               (SELECT id FROM transcripts WHERE meeting_id = ?2 AND state = 'active' AND engine = ?3)",
            [&id, meeting, engine],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// How far the sound of one track has been cut into chunks, if at all.
    pub fn cut_to(&self, transcript: &str, segment: &str, track: Track) -> Result<Option<i64>> {
        Ok(self.db.query_row(
            "SELECT MAX(end_ms) FROM chunks WHERE transcript_id = ?1 AND segment_id = ?2 AND track = ?3",
            [transcript, segment, track.name()],
            |r| r.get(0),
        )?)
    }

    pub fn add_chunk(&mut self, transcript: &str, segment: &str, chunk: &Chunk) -> Result<()> {
        self.db.execute(
            "INSERT INTO chunks (id, transcript_id, segment_id, track, start_ms, end_ms, attempts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                chunk.id,
                transcript,
                segment,
                chunk.track.name(),
                chunk.start_ms,
                chunk.end_ms,
                chunk.attempts
            ],
        )?;
        Ok(())
    }

    pub fn next_chunk(&self, transcript: &str) -> Result<Option<Chunk>> {
        Ok(self
            .db
            .query_row(
                "SELECT id, track, start_ms, end_ms, attempts FROM chunks
                 WHERE transcript_id = ?1 AND state = 'pending' ORDER BY attempts, start_ms LIMIT 1",
                [transcript],
                |r| {
                    let track: String = r.get(1)?;
                    Ok(Chunk {
                        id: r.get(0)?,
                        track: Track::from_name(&track).unwrap_or(Track::System),
                        start_ms: r.get(2)?,
                        end_ms: r.get(3)?,
                        attempts: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn unfinished(&self, transcript: &str) -> Result<i64> {
        Ok(self.db.query_row(
            "SELECT COUNT(*) FROM chunks WHERE transcript_id = ?1 AND state = 'pending'",
            [transcript],
            |r| r.get(0),
        )?)
    }

    pub fn has_transcript(&self, meeting: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM transcripts WHERE meeting_id = ?1 AND state = 'active')",
            [meeting],
            |r| r.get(0),
        )?)
    }

    /// The next transcript starts from the sound again, not from finished chunks.
    pub fn start_over(&mut self, meeting: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM transcripts WHERE meeting_id = ?1 AND state = 'building'",
            [meeting],
        )?;
        tx.execute(
            "DELETE FROM chunks WHERE transcript_id IN (SELECT id FROM transcripts WHERE meeting_id = ?1)",
            [meeting],
        )?;
        tx.execute(
            "UPDATE meetings SET lost_edits = 0 WHERE id = ?1",
            [meeting],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The user's answer about a transcript that doesn't fit their edits.
    pub fn answer_lost_edits(&mut self, meeting: &str, use_it: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        if !use_it {
            tx.execute(
                "DELETE FROM transcripts WHERE meeting_id = ?1 AND state = 'building'",
                [meeting],
            )?;
        }
        tx.execute(
            "UPDATE meetings SET lost_edits = ?2 WHERE id = ?1",
            params![meeting, if use_it { -1 } else { 0 }],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// `sure` has a number for each word of the text, or none.
    pub fn finish_chunk(&mut self, chunk: &str, heard: Option<(&str, &[f32])>) -> Result<()> {
        self.db.execute(
            "UPDATE chunks SET state = ?2, result_json = ?3, attempts = attempts + 1 WHERE id = ?1",
            params![
                chunk,
                if heard.is_some() { "done" } else { "failed" },
                heard.map(
                    |(text, sure)| serde_json::json!({ "text": text, "sure": sure }).to_string()
                )
            ],
        )?;
        Ok(())
    }

    pub fn retry_chunk(&mut self, chunk: &str) -> Result<()> {
        self.db.execute(
            "UPDATE chunks SET attempts = attempts + 1 WHERE id = ?1",
            [chunk],
        )?;
        Ok(())
    }

    /// Gives failed chunks another chance, when the user asks for one.
    pub fn forget_failures(&mut self, meeting: &str) -> Result<()> {
        self.db.execute(
            "UPDATE chunks SET attempts = 0 WHERE state = 'pending' AND transcript_id IN
               (SELECT id FROM transcripts WHERE meeting_id = ?1 AND state = 'building')",
            [meeting],
        )?;
        Ok(())
    }

    pub fn heard(&self, transcript: &str) -> Result<Vec<Heard>> {
        let mut query = self.db.prepare(
            "SELECT track, start_ms, end_ms, result_json FROM chunks
             WHERE transcript_id = ?1 AND state IN ('done','failed')",
        )?;
        let rows = query.query_map([transcript], |r| {
            let track: String = r.get(0)?;
            let json: Option<String> = r.get(3)?;
            let json = json.and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok());
            // Before Phase 4 it was only the text.
            let text = json.as_ref().map(|j| j.get("text").unwrap_or(j));
            let sure = json.as_ref().and_then(|j| j["sure"].as_array());
            Ok(Heard {
                track: Track::from_name(&track).unwrap_or(Track::System),
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                text: text.and_then(|t| t.as_str()).map(str::to_owned),
                sure: sure
                    .into_iter()
                    .flatten()
                    .map(|s| s.as_f64().unwrap_or(1.0) as f32)
                    .collect(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Saves the finished transcript and makes it the current one, unless the meeting was
    /// resumed since `run` began. All or nothing.
    pub fn publish(
        &mut self,
        meeting: &str,
        transcript: &str,
        run: i64,
        lines: &[NewLine],
        names: &HashMap<i64, Match>,
    ) -> Result<Published> {
        let tx = self.db.transaction()?;
        let (current, accepted): (bool, bool) = tx
            .query_row(
                "SELECT state = 'processing' AND stop_seq = ?2 AND deleted_at IS NULL, lost_edits = -1
                 FROM meetings WHERE id = ?1",
                params![meeting, run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        if !current {
            return Ok(Published::TooLate);
        }
        let dictionary = Dictionary::new(&terms(&tx)?);
        let mut ids: HashMap<Who, String> = HashMap::new();
        for line in lines {
            if !ids.contains_key(&line.who) {
                let voices = ids.keys().filter(|w| **w != Who::You).count();
                let label = match line.who {
                    Who::You => "You".to_owned(),
                    Who::Voice(_) => format!("Speaker {}", voices + 1),
                };
                let id = new_id();
                tx.execute(
                    "INSERT INTO speakers (id, transcript_id, label) VALUES (?1, ?2, ?3)",
                    [&id, transcript, &label],
                )?;
                if let Who::Voice(voice) = line.who
                    && let Some(found) = names.get(&voice)
                {
                    save_match(&tx, &id, found)?;
                }
                ids.insert(line.who, id);
            }
            let mut text: String = line.text.nfc().collect();
            let mut unclear = serde_json::json!(line.unclear).to_string();
            if let Some(better) = dictionary.correct(&text) {
                unclear = still_unclear(&text, &better, &unclear);
                text = better;
            }
            tx.execute(
                "INSERT INTO lines (id, transcript_id, speaker_id, track, start_ms, end_ms,
                   original_text, text, flag, echo, overlap, updated_at, words_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    new_id(),
                    transcript,
                    ids[&line.who],
                    line.track.name(),
                    line.start_ms,
                    line.end_ms,
                    line.original,
                    text,
                    line.failed.then_some("retry"),
                    line.echo,
                    line.overlap,
                    now_ms(),
                    unclear,
                ],
            )?;
        }
        let lost = carry_edits(&tx, meeting, transcript)?;
        if lost > 0 && !accepted {
            tx.rollback()?;
            self.db.execute(
                "UPDATE meetings SET lost_edits = ?2 WHERE id = ?1",
                params![meeting, lost],
            )?;
            return Ok(Published::Waiting);
        }
        tx.execute(
            "UPDATE meetings SET lost_edits = 0 WHERE id = ?1",
            [meeting],
        )?;
        carry_names(&tx, meeting, transcript)?;
        tx.execute(
            "DELETE FROM transcripts WHERE meeting_id = ?1 AND state = 'old'",
            [meeting],
        )?;
        tx.execute(
            "UPDATE transcripts SET state = 'old' WHERE meeting_id = ?1 AND state = 'active'",
            [meeting],
        )?;
        tx.execute(
            "UPDATE transcripts SET state = 'active', stop_seq = ?2 WHERE id = ?1",
            params![transcript, run],
        )?;
        tx.commit()?;
        Ok(Published::Yes)
    }

    /// The lines to show, in order. Hidden echo is left out.
    pub fn lines(&self, meeting: &str, letters: Letters) -> Result<Vec<Line>> {
        let mut query = self.db.prepare_cached(
            "SELECT l.id, COALESCE(s.label, ''), l.start_ms, l.end_ms, l.text,
                    COALESCE(l.flag = 'retry' AND l.text = '', 0), l.overlap, COALESCE(s.id, ''), r.name, r.note,
                    COALESCE(r.is_me, 0), l.original_text, CASE WHEN l.edited THEN NULL ELSE l.words_json END
             FROM lines l JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
             LEFT JOIN speakers s ON s.id = l.speaker_id
             LEFT JOIN people p ON p.id = s.person_id
             LEFT JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
             WHERE t.meeting_id = ?1 AND l.echo = 0 AND l.deleted_at IS NULL
               AND COALESCE(s.hidden, 0) = 0
             ORDER BY l.start_ms, l.seq",
        )?;
        let rows = query.query_map([meeting], |r| {
            let text: String = r.get(4)?;
            let original: String = r.get(11)?;
            let unclear: Option<String> = r.get(12)?;
            Ok(Line {
                changed: !text.chars().eq(original.nfc()),
                unclear: unclear
                    .and_then(|u| serde_json::from_str(&u).ok())
                    .unwrap_or_default(),
                id: r.get(0)?,
                speaker: match r.get::<_, Option<String>>(8)? {
                    Some(_) if r.get(10)? => "You".into(),
                    Some(name) => shown(name, r.get(9)?),
                    None => r.get(1)?,
                },
                speaker_id: r.get(7)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
                text: match letters {
                    Letters::Tamil => text,
                    Letters::Tanglish => tanglish(&text),
                },
                failed: r.get(5)?,
                overlap: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
