//! People, saved voices, and who is who in a transcript, with undo (PRD 9.6).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value};

use super::{Store, new_id, now_ms};
use crate::speakers::names::Match;
use crate::{Error, NameSource, Person, Result, Speaker, Suggestion, Track, WhoIs};

/// A line, as far as finding someone's voice is concerned.
pub struct Said {
    pub speaker: String,
    pub track: Track,
    pub start_ms: i64,
    pub end_ms: i64,
    /// Failed, hidden, or someone else was talking too.
    pub unclear: bool,
}

/// A voice the user asked Kural to remember, which isn't saved yet.
#[derive(Clone)]
pub struct Wish {
    pub meeting: String,
    pub speaker: String,
    pub person: String,
    pub consent_at: i64,
}

/// What an undo puts back. Voice prints are never kept here.
const KEPT: [(&str, &[&str]); 8] = [
    (
        "meetings",
        &["title", "deleted_at", "folder_id", "tags_json"],
    ),
    ("folders", &["name", "deleted_at"]),
    ("moments", &["deleted_at"]),
    ("dictionary", &["term", "misheard_json", "learned"]),
    ("folder_rules", &["folder_id", "title"]),
    ("people", &["name", "note", "merged_into"]),
    (
        "speakers",
        &[
            "person_id",
            "name_source",
            "confidence",
            "hidden",
            "merged_into",
            "remember_at",
        ],
    ),
    (
        "lines",
        &[
            "speaker_id",
            "moved",
            "text",
            "edited",
            "words_json",
            "deleted_at",
        ],
    ),
];

fn columns(table: &str) -> &'static [&'static str] {
    KEPT.iter().find(|(t, _)| *t == table).map_or(&[], |t| t.1)
}

fn snapshot(db: &Connection, table: &str, id: &str) -> Result<Value> {
    let fields: Vec<String> = columns(table)
        .iter()
        .map(|c| format!("'{c}', {c}"))
        .collect();
    let sql = format!(
        "SELECT json_object({}) FROM {table} WHERE id = ?1",
        fields.join(", ")
    );
    let found: Option<String> = db.query_row(&sql, [id], |r| r.get(0)).optional()?;
    Ok(found
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null))
}

/// One action by the user. Call `touch` before changing or adding a row.
pub(super) struct Change<'a> {
    pub(super) tx: Transaction<'a>,
    before: Map<String, Value>,
}

impl Change<'_> {
    pub(super) fn touch(&mut self, table: &str, id: &str) -> Result<()> {
        let key = format!("{table}/{id}");
        if !self.before.contains_key(&key) {
            let row = snapshot(&self.tx, table, id)?;
            self.before.insert(key, row);
        }
        Ok(())
    }

    pub(super) fn save(
        self,
        kind: &str,
        meeting: Option<&str>,
        person: Option<&str>,
    ) -> Result<i64> {
        let mut after = Map::new();
        for key in self.before.keys() {
            let (table, id) = key.split_once('/').unwrap_or_default();
            after.insert(key.clone(), snapshot(&self.tx, table, id)?);
        }
        self.tx.execute(
            "INSERT INTO changes (meeting_id, person_id, kind, before_json, after_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                meeting,
                person,
                kind,
                Value::from(self.before).to_string(),
                Value::from(after).to_string(),
                now_ms()
            ],
        )?;
        let id = self.tx.last_insert_rowid();
        self.tx.commit()?;
        Ok(id)
    }
}

/// A speaker in a transcript that is on screen.
struct Found {
    meeting: String,
    transcript: String,
    label: String,
    person: Option<String>,
    by_user: bool,
}

fn find(db: &Connection, speaker: &str) -> Result<Found> {
    db.query_row(
        "SELECT t.meeting_id, t.id, s.label, s.person_id, COALESCE(s.name_source = 'user', 0)
         FROM speakers s JOIN transcripts t ON t.id = s.transcript_id AND t.state = 'active'
         WHERE s.id = ?1 AND s.hidden = 0",
        [speaker],
        |r| {
            Ok(Found {
                meeting: r.get(0)?,
                transcript: r.get(1)?,
                label: r.get(2)?,
                person: r.get(3)?,
                by_user: r.get(4)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NoSuchPerson)
}

/// Follows a merge to the person who is shown.
fn root(db: &Connection, person: &str) -> Result<String> {
    db.query_row(
        "SELECT COALESCE(merged_into, id) FROM people WHERE id = ?1",
        [person],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(Error::NoSuchPerson)
}

fn next_label(db: &Connection, transcript: &str) -> Result<String> {
    let last: i64 = db.query_row(
        "SELECT COALESCE(MAX(CAST(substr(label, 9) AS INTEGER)), 0) FROM speakers
         WHERE transcript_id = ?1 AND label LIKE 'Speaker %'",
        [transcript],
        |r| r.get(0),
    )?;
    Ok(format!("Speaker {}", last + 1))
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > 100 {
        return Err(Error::BadName);
    }
    Ok(name)
}

fn clean_note(note: Option<&str>) -> Option<String> {
    note.map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
}

/// Prints made from this speaker may hold the wrong voice now (NAM-9).
fn forget_prints(db: &Connection, speaker: &str, unless: Option<&str>) -> Result<()> {
    db.execute(
        "DELETE FROM voice_prints WHERE source_speaker_id = ?1 AND person_id IS NOT ?2",
        params![speaker, unless],
    )?;
    Ok(())
}

impl Store {
    pub(super) fn change(&mut self) -> Result<Change<'_>> {
        Ok(Change {
            tx: self.db.transaction()?,
            before: Map::new(),
        })
    }

    pub fn speakers(&self, meeting: &str) -> Result<Vec<Speaker>> {
        let mut query = self.db.prepare_cached(
            "SELECT s.id, s.label, r.id, r.name, r.note, COALESCE(r.is_me, 0), s.name_source,
                    s.confidence, s.suggest_json, SUM(l.end_ms - l.start_ms),
                    s.remember_at IS NOT NULL
             FROM speakers s JOIN transcripts t ON t.id = s.transcript_id AND t.state = 'active'
             JOIN lines l ON l.speaker_id = s.id AND l.echo = 0 AND l.deleted_at IS NULL
             LEFT JOIN people p ON p.id = s.person_id
             LEFT JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
             WHERE t.meeting_id = ?1 AND s.hidden = 0
             GROUP BY s.id ORDER BY MIN(l.start_ms), s.label",
        )?;
        let rows = query.query_map([meeting], |r| {
            let label: String = r.get(1)?;
            let name: Option<String> = r.get(3)?;
            let source: Option<String> = r.get(6)?;
            let suggested: Option<String> = r.get(8)?;
            let is_you = label == "You" || r.get(5)?;
            Ok(Speaker {
                id: r.get(0)?,
                name: match name {
                    _ if is_you => "You".into(),
                    Some(name) => shown(name, r.get(4)?),
                    None => label.clone(),
                },
                label,
                person_id: r.get(2)?,
                is_you,
                source: source.and_then(|s| NameSource::from_name(&s)),
                likeness: r.get(7)?,
                talked_ms: r.get(9)?,
                remembered: r.get(10)?,
                suggestions: suggested
                    .and_then(|s| serde_json::from_str::<Vec<(String, f32)>>(&s).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(person_id, likeness)| Suggestion {
                        person_id,
                        likeness,
                    })
                    .collect(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Everyone except those merged into someone else, by name.
    pub fn people(&self) -> Result<Vec<Person>> {
        let mut query = self.db.prepare(
            "SELECT r.id, r.name, r.note, r.is_me,
               (SELECT COUNT(DISTINCT t.meeting_id) FROM people p
                  JOIN speakers s ON s.person_id = p.id AND s.hidden = 0
                  JOIN transcripts t ON t.id = s.transcript_id AND t.state = 'active'
                  JOIN meetings m ON m.id = t.meeting_id AND m.deleted_at IS NULL
                WHERE COALESCE(p.merged_into, p.id) = r.id),
               EXISTS (SELECT 1 FROM voice_prints v JOIN people p ON p.id = v.person_id
                       WHERE COALESCE(p.merged_into, p.id) = r.id)
             FROM people r WHERE r.merged_into IS NULL
             ORDER BY r.is_me DESC, r.name COLLATE NOCASE, r.created_at",
        )?;
        let rows = query.query_map([], |r| {
            Ok(Person {
                id: r.get(0)?,
                name: r.get(1)?,
                note: r.get(2)?,
                is_you: r.get(3)?,
                meetings: r.get(4)?,
                has_voice: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Names a speaker, which changes every line at once (NAM-2). `remember_at` is when the
    /// user said this person agreed to have their voice saved.
    /// `others` are more voices of the same person in this meeting.
    pub fn assign(
        &mut self,
        speaker: &str,
        others: &[String],
        who: &WhoIs,
        remember_at: Option<i64>,
    ) -> Result<i64> {
        let mut change = self.change()?;
        let found = find(&change.tx, speaker)?;
        if found.label == "You" {
            return Err(Error::NotNow);
        }
        change.touch("speakers", speaker)?;
        let person = match who {
            WhoIs::Nobody => None,
            WhoIs::Known { person_id } => Some(root(&change.tx, person_id)?),
            WhoIs::Me => Some(me(&mut change)?),
            WhoIs::New { name, note } => {
                let (name, id) = (clean_name(name)?, new_id());
                change.touch("people", &id)?;
                change.tx.execute(
                    "INSERT INTO people (id, name, note, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                    params![id, name, clean_note(note.as_deref()), now_ms()],
                )?;
                Some(id)
            }
        };
        let remember_at = remember_at.filter(|_| person.is_some());
        forget_prints(
            &change.tx,
            speaker,
            person.as_deref().filter(|_| remember_at.is_some()),
        )?;
        change.tx.execute(
            "UPDATE speakers SET person_id = ?2, name_source = 'user', confidence = NULL,
               remember_at = ?3, voice_failed = 0 WHERE id = ?1",
            params![speaker, person, remember_at],
        )?;
        for other in others {
            let voice = find(&change.tx, other)?;
            if voice.transcript != found.transcript || voice.label == "You" {
                return Err(Error::NotNow);
            }
            // A voice that keeps its person also keeps what was remembered of it.
            if voice.person == person {
                continue;
            }
            change.touch("speakers", other)?;
            forget_prints(&change.tx, other, None)?;
            change.tx.execute(
                "UPDATE speakers SET person_id = ?2, name_source = 'user', confidence = NULL,
                   remember_at = NULL, voice_failed = 0 WHERE id = ?1",
                params![other, person],
            )?;
        }
        change.save("assign_speaker", Some(&found.meeting), None)
    }

    /// Two speakers were one person (SPK-7). The second one's name stays, if it has one.
    pub fn merge_speakers(&mut self, from: &str, into: &str) -> Result<i64> {
        let mut change = self.change()?;
        let (gone, kept) = (find(&change.tx, from)?, find(&change.tx, into)?);
        if from == into || gone.transcript != kept.transcript || gone.label == "You" {
            return Err(Error::NotNow);
        }
        change.touch("speakers", from)?;
        change.touch("speakers", into)?;
        let children: Vec<String> = ids(
            &change.tx,
            "SELECT id FROM speakers WHERE merged_into = ?1",
            from,
        )?;
        for child in &children {
            change.touch("speakers", child)?;
        }
        for line in ids(
            &change.tx,
            "SELECT id FROM lines WHERE speaker_id = ?1",
            from,
        )? {
            change.touch("lines", &line)?;
        }
        let takes_name = !kept.by_user && gone.by_user && kept.label != "You";
        if takes_name {
            change.tx.execute(
                "UPDATE speakers SET (person_id, name_source, confidence) =
                   (SELECT person_id, name_source, confidence FROM speakers WHERE id = ?1)
                 WHERE id = ?2",
                [from, into],
            )?;
        }
        let person = if takes_name {
            &gone.person
        } else {
            &kept.person
        };
        forget_prints(&change.tx, from, person.as_deref())?;
        forget_prints(&change.tx, into, person.as_deref())?;
        change.tx.execute(
            "UPDATE lines SET speaker_id = ?2, updated_at = ?3 WHERE speaker_id = ?1",
            params![from, into, now_ms()],
        )?;
        change.tx.execute(
            "UPDATE speakers SET hidden = 1, merged_into = ?2, remember_at = NULL WHERE id = ?1",
            [from, into],
        )?;
        change.tx.execute(
            "UPDATE speakers SET merged_into = ?2 WHERE merged_into = ?1",
            [from, into],
        )?;
        change.save("merge_speakers", Some(&gone.meeting), None)
    }

    /// Gives one line to another speaker, or to a new one (SPK-8).
    pub fn move_line(&mut self, line: &str, to: Option<&str>) -> Result<i64> {
        let mut change = self.change()?;
        let old: Option<String> = change
            .tx
            .query_row("SELECT speaker_id FROM lines WHERE id = ?1", [line], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
        let old = old.ok_or(Error::NoSuchPerson)?;
        let from = find(&change.tx, &old)?;
        change.touch("lines", line)?;
        let to = match to {
            Some(to) => {
                if find(&change.tx, to)?.transcript != from.transcript {
                    return Err(Error::NotNow);
                }
                to.to_owned()
            }
            None => {
                let id = new_id();
                change.touch("speakers", &id)?;
                let label = next_label(&change.tx, &from.transcript)?;
                change.tx.execute(
                    "INSERT INTO speakers (id, transcript_id, label) VALUES (?1, ?2, ?3)",
                    [&id, &from.transcript, &label],
                )?;
                id
            }
        };
        // It may have been part of their print. If they agreed to be remembered, a new one is
        // made without this line.
        forget_prints(&change.tx, &old, None)?;
        change.tx.execute(
            "UPDATE lines SET speaker_id = ?2, moved = 1, updated_at = ?3 WHERE id = ?1",
            params![line, to, now_ms()],
        )?;
        change.save("move_line", Some(&from.meeting), None)
    }

    pub fn rename_person(&mut self, person: &str, name: &str, note: Option<&str>) -> Result<i64> {
        let name = clean_name(name)?;
        let mut change = self.change()?;
        let person = root(&change.tx, person)?;
        change.touch("people", &person)?;
        change.tx.execute(
            "UPDATE people SET name = ?2, note = ?3, updated_at = ?4 WHERE id = ?1",
            params![person, name, clean_note(note), now_ms()],
        )?;
        change.save("rename_person", None, Some(&person))
    }

    /// Two people were one. The first is hidden, so an undo can bring them back (NAM-13).
    pub fn merge_people(&mut self, from: &str, into: &str) -> Result<i64> {
        let mut change = self.change()?;
        let (from, into) = (root(&change.tx, from)?, root(&change.tx, into)?);
        let is_me: bool =
            change
                .tx
                .query_row("SELECT is_me FROM people WHERE id = ?1", [&from], |r| {
                    r.get(0)
                })?;
        if from == into || is_me {
            return Err(Error::NotNow);
        }
        let sql = "SELECT id FROM people WHERE COALESCE(merged_into, id) = ?1";
        for person in ids(&change.tx, sql, &from)? {
            change.touch("people", &person)?;
            change.tx.execute(
                "UPDATE people SET merged_into = ?2, updated_at = ?3 WHERE id = ?1",
                params![person, into, now_ms()],
            )?;
        }
        change.save("merge_people", None, Some(&into))
    }

    /// Deletes someone's saved voice for good, at once.
    pub fn delete_voice(&mut self, person: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        forget_voice(&tx, &root(&tx, person)?)?;
        tx.commit()?;
        self.wipe()
    }

    /// Deletes a person for good. Their lines stay, as "Speaker N".
    pub fn delete_person(&mut self, person: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        let person = root(&tx, person)?;
        forget_voice(&tx, &person)?;
        tx.execute(
            "UPDATE speakers SET person_id = NULL, name_source = NULL, confidence = NULL
             WHERE person_id IN (SELECT id FROM people WHERE COALESCE(merged_into, id) = ?1)",
            [&person],
        )?;
        tx.execute("DELETE FROM people WHERE merged_into = ?1", [&person])?;
        tx.execute("DELETE FROM people WHERE id = ?1", [&person])?;
        tx.commit()?;
        self.wipe()
    }

    /// Old pages may still be in the write-ahead file, so empty it.
    pub(super) fn wipe(&self) -> Result<()> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Takes back one action. Refused if something it changed has changed again since.
    pub fn undo(&mut self, change: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        let (before, after): (String, String) = tx
            .query_row(
                "SELECT before_json, after_json FROM changes WHERE id = ?1 AND undone_at IS NULL",
                [change],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotNow)?;
        let read =
            |text: &str| serde_json::from_str::<Map<String, Value>>(text).unwrap_or_default();
        let (before, after) = (read(&before), read(&after));
        for (key, row) in &after {
            let (table, id) = key.split_once('/').unwrap_or_default();
            if columns(table).is_empty() || snapshot(&tx, table, id)? != *row {
                return Err(Error::NotNow);
            }
        }
        for (key, row) in &before {
            let (table, id) = key.split_once('/').unwrap_or_default();
            if table == "speakers" {
                // Undoing a naming takes back the voice it saved. If the name before it had one,
                // that is made again.
                let person = row["person_id"]
                    .as_str()
                    .filter(|_| !row["remember_at"].is_null());
                forget_prints(&tx, id, person)?;
            }
            if row.is_null() {
                tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
                continue;
            }
            // The only rows that are really deleted. All their columns are kept.
            if ["dictionary", "folder_rules"].contains(&table) {
                let values: Vec<String> = columns(table)
                    .iter()
                    .map(|c| format!("json_extract(?2, '$.{c}')"))
                    .collect();
                tx.execute(
                    &format!(
                        "INSERT OR IGNORE INTO {table} (id, {}) VALUES (?1, {})",
                        columns(table).join(", "),
                        values.join(", ")
                    ),
                    [id, &row.to_string()],
                )?;
            }
            let set: Vec<String> = columns(table)
                .iter()
                .map(|c| format!("{c} = json_extract(?2, '$.{c}')"))
                .collect();
            tx.execute(
                &format!("UPDATE {table} SET {} WHERE id = ?1", set.join(", ")),
                [id, &row.to_string()],
            )?;
        }
        tx.execute(
            "UPDATE changes SET undone_at = ?2 WHERE id = ?1",
            [change, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    // Voices.

    pub fn said(&self, meeting: &str) -> Result<Vec<Said>> {
        let mut query = self.db.prepare(
            "SELECT l.speaker_id, l.track, l.start_ms, l.end_ms,
                    l.flag IS NOT NULL OR l.overlap OR l.echo
             FROM lines l JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
             WHERE t.meeting_id = ?1 AND l.speaker_id IS NOT NULL AND l.deleted_at IS NULL
             ORDER BY l.start_ms, l.seq",
        )?;
        let rows = query.query_map([meeting], |r| {
            let track: String = r.get(1)?;
            Ok(Said {
                speaker: r.get(0)?,
                track: Track::from_name(&track).unwrap_or(Track::System),
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
                unclear: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn meeting_of(&self, speaker: &str) -> Result<String> {
        Ok(find(&self.db, speaker)?.meeting)
    }

    pub fn wishes(&self) -> Result<Vec<Wish>> {
        let mut query = self.db.prepare(
            "SELECT t.meeting_id, s.id, s.person_id, s.remember_at FROM speakers s
             JOIN transcripts t ON t.id = s.transcript_id AND t.state = 'active'
             JOIN meetings m ON m.id = t.meeting_id AND m.state = 'ready'
             WHERE s.remember_at IS NOT NULL AND s.person_id IS NOT NULL AND s.hidden = 0
               AND s.voice_failed = 0
               AND NOT EXISTS (SELECT 1 FROM voice_prints v WHERE v.source_speaker_id = s.id)",
        )?;
        let rows = query.query_map([], |r| {
            Ok(Wish {
                meeting: r.get(0)?,
                speaker: r.get(1)?,
                person: r.get(2)?,
                consent_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Saves a voice, unless the user changed their mind while it was being made.
    /// `sealed` is `None` if there wasn't enough clear sound.
    pub fn grant(&mut self, wish: &Wish, sealed: Option<(&str, &[u8])>) -> Result<bool> {
        let tx = self.db.transaction()?;
        let wanted: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM speakers WHERE id = ?1 AND person_id = ?2 AND remember_at = ?3)",
            params![wish.speaker, wish.person, wish.consent_at],
            |r| r.get(0),
        )?;
        if !wanted {
            return Ok(false);
        }
        match sealed {
            Some((model, vector)) => tx.execute(
                "INSERT INTO voice_prints VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    new_id(),
                    wish.person,
                    model,
                    vector,
                    wish.consent_at,
                    wish.meeting,
                    wish.speaker,
                    now_ms()
                ],
            )?,
            None => tx.execute(
                "UPDATE speakers SET voice_failed = 1 WHERE id = ?1",
                [&wish.speaker],
            )?,
        };
        tx.commit()?;
        Ok(true)
    }

    /// The user's own voice, from the sample they recorded. Replaces an earlier sample.
    pub fn save_my_voice(&mut self, model: &str, sealed: &[u8]) -> Result<()> {
        let mut change = self.change()?;
        let me = me(&mut change)?;
        let tx = change.tx;
        tx.execute(
            "DELETE FROM voice_prints WHERE person_id = ?1 AND source_speaker_id IS NULL
               AND source_meeting_id IS NULL",
            [&me],
        )?;
        tx.execute(
            "INSERT INTO voice_prints (id, person_id, model, vector, consent_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![new_id(), me, model, sealed, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Person and encrypted print. On a call, the user is on the mic, so they are left out.
    pub fn prints(&self, model: &str, with_me: bool) -> Result<Vec<(String, Vec<u8>)>> {
        let mut query = self.db.prepare(
            "SELECT r.id, v.vector FROM voice_prints v JOIN people p ON p.id = v.person_id
             JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
             WHERE v.model = ?1 AND (?2 OR NOT r.is_me)",
        )?;
        let rows = query.query_map(params![model, with_me], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

pub fn shown(name: String, note: Option<String>) -> String {
    match note {
        Some(note) => format!("{name} ({note})"),
        None => name,
    }
}

pub(super) fn ids(db: &Connection, sql: &str, value: &str) -> Result<Vec<String>> {
    let mut query = db.prepare(sql)?;
    let rows = query.query_map([value], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn me(change: &mut Change) -> Result<String> {
    let known = change
        .tx
        .query_row("SELECT id FROM people WHERE is_me", [], |r| r.get(0))
        .optional()?;
    if let Some(id) = known {
        return Ok(id);
    }
    // Not part of the change, so an undo never removes the user themself.
    let id = new_id();
    change.tx.execute(
        "INSERT INTO people (id, name, is_me, created_at, updated_at) VALUES (?1, 'You', 1, ?2, ?2)",
        params![id, now_ms()],
    )?;
    Ok(id)
}

/// Also drops undo rows about this person, so an undo can't bring anything back.
fn forget_voice(tx: &Transaction, person: &str) -> Result<()> {
    for id in ids(
        tx,
        "SELECT id FROM people WHERE COALESCE(merged_into, id) = ?1",
        person,
    )? {
        tx.execute("DELETE FROM voice_prints WHERE person_id = ?1", [&id])?;
        tx.execute(
            "UPDATE speakers SET remember_at = NULL WHERE person_id = ?1",
            [&id],
        )?;
        tx.execute(
            "DELETE FROM changes WHERE person_id = ?1
               OR instr(before_json, ?1) OR instr(after_json, ?1)",
            [&id],
        )?;
    }
    Ok(())
}

/// Saves the names found by voice in a transcript that is being published.
pub fn save_match(tx: &Transaction, speaker: &str, found: &Match) -> Result<()> {
    let (person, score) = found.person.clone().unzip();
    tx.execute(
        "UPDATE speakers SET person_id = ?2, name_source = ?3, confidence = ?4, suggest_json = ?5
         WHERE id = ?1",
        params![
            speaker,
            person,
            person.as_ref().map(|_| "voice"),
            score,
            (!found.suggestions.is_empty())
                .then(|| serde_json::json!(found.suggestions).to_string())
        ],
    )?;
    Ok(())
}

struct Old {
    person: Option<String>,
    by_user: bool,
    remember_at: Option<i64>,
    failed: bool,
    joined: bool,
}

struct Spoken {
    id: String,
    speaker: String,
    track: String,
    start_ms: i64,
    end_ms: i64,
    moved: bool,
}

/// How far a line's start and end may be from where they were, for an edit to move there.
const EDIT_MS: i64 = 500;

/// Moves the user's edits and deletions to the new transcript, by time. Returns how many have
/// no line to go to.
pub fn carry_edits(tx: &Transaction, meeting: &str, new: &str) -> Result<u32> {
    type Edit = (String, i64, i64, String, bool, Option<i64>);
    let mut query = tx.prepare(
        "SELECT l.track, l.start_ms, l.end_ms, l.text, l.edited, l.deleted_at FROM lines l
         JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
         WHERE t.meeting_id = ?1 AND (l.deleted_at IS NOT NULL
           OR (l.edited AND l.text != l.original_text))",
    )?;
    let edits: Vec<Edit> = query
        .query_map([meeting], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut find = tx.prepare(
        "SELECT id FROM lines WHERE transcript_id = ?1 AND track = ?2 AND NOT edited
           AND deleted_at IS NULL AND abs(start_ms - ?3) <= ?5 AND abs(end_ms - ?4) <= ?5
         ORDER BY abs(start_ms - ?3) + abs(end_ms - ?4) LIMIT 1",
    )?;
    let mut lost = 0;
    for (track, start, end, text, edited, deleted) in edits {
        let place: Option<String> = find
            .query_row(params![new, track, start, end, EDIT_MS], |r| r.get(0))
            .optional()?;
        let Some(line) = place else {
            lost += 1;
            continue;
        };
        tx.execute(
            "UPDATE lines SET text = CASE WHEN ?3 THEN ?2 ELSE text END, edited = ?3, deleted_at = ?4
             WHERE id = ?1",
            params![line, text, edited, deleted],
        )?;
    }
    Ok(lost)
}

fn spoken(tx: &Transaction, transcript: &str) -> Result<Vec<Spoken>> {
    let mut query = tx.prepare(
        "SELECT id, speaker_id, track, start_ms, end_ms, moved FROM lines
         WHERE transcript_id = ?1 AND speaker_id IS NOT NULL ORDER BY start_ms, seq",
    )?;
    let rows = query.query_map([transcript], |r| {
        Ok(Spoken {
            id: r.get(0)?,
            speaker: r.get(1)?,
            track: r.get(2)?,
            start_ms: r.get(3)?,
            end_ms: r.get(4)?,
            moved: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// After a resume, the user's names, merges and moved lines go to the new transcript, by time
/// (PRD 11.7). `new` isn't active yet.
pub fn carry_names(tx: &Transaction, meeting: &str, new: &str) -> Result<()> {
    let old: Option<String> = tx
        .query_row(
            "SELECT id FROM transcripts WHERE meeting_id = ?1 AND state = 'active'",
            [meeting],
            |r| r.get(0),
        )
        .optional()?;
    let Some(old) = old else { return Ok(()) };
    // They name rows of the transcript that is going away.
    tx.execute("DELETE FROM changes WHERE meeting_id = ?1", [meeting])?;

    let mut known: HashMap<String, Old> = HashMap::new();
    let mut query = tx.prepare(
        "SELECT s.id, s.person_id, COALESCE(s.name_source = 'user', 0), s.remember_at, s.voice_failed,
                EXISTS (SELECT 1 FROM speakers c WHERE c.merged_into = s.id)
         FROM speakers s WHERE s.transcript_id = ?1 AND s.hidden = 0",
    )?;
    let rows = query.query_map([&old], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Old {
                person: r.get(1)?,
                by_user: r.get(2)?,
                remember_at: r.get(3)?,
                failed: r.get(4)?,
                joined: r.get(5)?,
            },
        ))
    })?;
    for row in rows {
        let (id, speaker) = row?;
        known.insert(id, speaker);
    }
    let (before, after) = (spoken(tx, &old)?, spoken(tx, new)?);

    // Who each new speaker was, by the time they share. Lines the user moved say nothing here.
    let mut shared: HashMap<&str, HashMap<&str, i64>> = HashMap::new();
    let mut talked: HashMap<&str, i64> = HashMap::new();
    let mut from = 0;
    let longest = before
        .iter()
        .map(|l| l.end_ms - l.start_ms)
        .max()
        .unwrap_or(0);
    for line in &after {
        *talked.entry(&line.speaker).or_default() += line.end_ms - line.start_ms;
        while from < before.len() && before[from].start_ms + longest < line.start_ms {
            from += 1;
        }
        for was in before[from..]
            .iter()
            .take_while(|w| w.start_ms < line.end_ms)
        {
            let time = line.end_ms.min(was.end_ms) - line.start_ms.max(was.start_ms);
            if time > 0 && was.track == line.track && !was.moved {
                *shared
                    .entry(&line.speaker)
                    .or_default()
                    .entry(&was.speaker)
                    .or_default() += time;
            }
        }
    }
    let mut heirs: HashMap<&str, Vec<&str>> = HashMap::new();
    for (&speaker, times) in &shared {
        let all: i64 = times.values().sum();
        if let Some((&was, &time)) = times.iter().max_by_key(|(id, time)| (**time, **id))
            && time * 2 > all
        {
            heirs.entry(was).or_default().push(speaker);
        }
    }
    let mut image: HashMap<&str, String> = HashMap::new();
    for (was, mut speakers) in heirs {
        speakers.sort_by_key(|s| (-talked.get(s).copied().unwrap_or(0), *s));
        let Some(info) = known.get(was) else { continue };
        image.insert(was, speakers[0].to_owned());
        if info.joined {
            for gone in speakers.drain(1..) {
                tx.execute(
                    "UPDATE lines SET speaker_id = ?2 WHERE speaker_id = ?1",
                    [gone, image[was].as_str()],
                )?;
                tx.execute(
                    "UPDATE speakers SET hidden = 1, merged_into = ?2 WHERE id = ?1",
                    [gone, image[was].as_str()],
                )?;
            }
        }
        if info.by_user {
            for (i, speaker) in speakers.iter().enumerate() {
                tx.execute(
                    "UPDATE speakers SET person_id = ?2, name_source = 'user', confidence = NULL,
                       remember_at = ?3, voice_failed = ?4 WHERE id = ?1 AND label != 'You'",
                    params![
                        speaker,
                        info.person,
                        info.remember_at.filter(|_| i == 0),
                        info.failed
                    ],
                )?;
            }
        }
        tx.execute(
            "UPDATE voice_prints SET source_speaker_id = ?2 WHERE source_speaker_id = ?1",
            [was, image[was].as_str()],
        )?;
    }

    let mut used: HashSet<&str> = HashSet::new();
    for was in before.iter().filter(|l| l.moved) {
        let same = after.iter().find(|l| {
            l.track == was.track
                && (l.start_ms - was.start_ms).abs() <= 100
                && (l.end_ms - was.end_ms).abs() <= 100
                && !used.contains(l.id.as_str())
        });
        let Some(line) = same else { continue };
        used.insert(&line.id);
        if !image.contains_key(was.speaker.as_str()) {
            // Someone with only moved lines.
            let id = new_id();
            tx.execute(
                "INSERT INTO speakers (id, transcript_id, label) VALUES (?1, ?2, ?3)",
                [&id, new, &next_label(tx, new)?],
            )?;
            if let Some(info) = known.get(&was.speaker).filter(|i| i.by_user) {
                tx.execute(
                    "UPDATE speakers SET person_id = ?2, name_source = 'user' WHERE id = ?1",
                    params![id, info.person],
                )?;
            }
            image.insert(&was.speaker, id);
        }
        tx.execute(
            "UPDATE lines SET speaker_id = ?2, moved = 1 WHERE id = ?1",
            [&line.id, &image[was.speaker.as_str()]],
        )?;
    }
    Ok(())
}
