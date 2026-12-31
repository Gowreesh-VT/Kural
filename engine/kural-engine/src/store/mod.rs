//! The database. Only the engine opens it.

mod copy;
mod library;
mod organizing;
mod people;
mod transcripts;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

pub use copy::{check, forget, prepare, save};
pub use people::{Said, Wish};
pub use transcripts::{Chunk, Heard, Published};

use crate::pipeline::segment::{ARCHIVE, AudioFile, to_ms};
use crate::{CaptureMode, Gap, Meeting, MeetingState, Result, Settings, StartOptions};

/// Numbered from 1. Never change one that has been released; add another.
const MIGRATIONS: &[&str] = &[
    include_str!("001.sql"),
    include_str!("002.sql"),
    include_str!("003.sql"),
    include_str!("004.sql"),
    include_str!("005.sql"),
    include_str!("006.sql"),
];

pub struct Store {
    db: Connection,
}

#[derive(Clone)]
pub struct Segment {
    pub id: String,
    pub position: i64,
    pub offset_ms: i64,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}

const MEETING: &str = "SELECT id, title, source_app, capture_mode, started_at, ended_at,
    duration_ms, state, error_code, deleted_at, audio_deleted_at IS NULL, lost_edits,
    (SELECT f.id FROM folders f WHERE f.id = folder_id AND f.deleted_at IS NULL), tags_json,
    invited_json FROM meetings";

fn meeting(row: &Row) -> rusqlite::Result<Meeting> {
    let mode: Option<String> = row.get(3)?;
    let state: String = row.get(7)?;
    let list = |i: usize| -> rusqlite::Result<Vec<String>> {
        Ok(serde_json::from_str(&row.get::<_, String>(i)?).unwrap_or_default())
    };
    Ok(Meeting {
        id: row.get(0)?,
        title: row.get(1)?,
        source_app: row.get(2)?,
        mode: mode.as_deref().and_then(CaptureMode::from_name),
        started_at: row.get(4)?,
        ended_at: row.get(5)?,
        duration_ms: row.get(6)?,
        state: MeetingState::from_name(&state).unwrap_or(MeetingState::Failed),
        error_code: row.get(8)?,
        deleted_at: row.get(9)?,
        has_audio: row.get(10)?,
        people: vec![],
        unnamed: 0,
        folder_id: row.get(12)?,
        tags: list(13)?,
        invited: list(14)?,
        lost_edits: row.get::<_, i64>(11)?.max(0) as u32,
    })
}

/// Every connection that writes lines needs this, for the Tanglish search index.
fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.pragma_update(None, "secure_delete", true)?;
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    db.create_scalar_function("kural_tanglish", 1, flags, |c| {
        Ok(crate::tanglish(c.get_raw(0).as_str().unwrap_or_default()))
    })?;
    Ok(db)
}

/// Voices that talked for less than this aren't worth asking about (NAM-15).
const HARDLY_MS: i64 = 10_000;

/// Where the copy from before an upgrade goes.
fn copy_name(path: &Path, version: usize) -> PathBuf {
    path.with_extension(format!("before-{version}.db"))
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = connect(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&mut db, Some(path), MIGRATIONS)?;
        // They hold what the user has deleted since, so they go once the upgrade is known to
        // be good (NAM-14).
        let copies: Vec<PathBuf> = (2..=MIGRATIONS.len())
            .map(|version| copy_name(path, version))
            .filter(|copy| copy.exists())
            .collect();
        if !copies.is_empty() && copy::is_whole(&db)? {
            for copy in copies {
                fs::remove_file(copy)?;
            }
        }
        Ok(Self { db })
    }

    pub fn add_meeting(&mut self, options: &StartOptions, started_at: i64) -> Result<String> {
        let id = new_id();
        let folder = self.folder_for(&options.title)?;
        self.db.execute(
            "INSERT INTO meetings
               (id, title, source_app, capture_mode, started_at, state, updated_at, folder_id)
             VALUES (?1, ?2, ?3, ?4, ?5, 'recording', ?6, ?7)",
            params![
                id,
                options.title,
                options.source_app,
                options.mode.name(),
                started_at,
                now_ms(),
                folder
            ],
        )?;
        Ok(id)
    }

    /// Adds the next segment, starting where the last one ended.
    pub fn add_segment(&mut self, meeting: &str) -> Result<Segment> {
        let tx = self.db.transaction()?;
        let (position, offset_ms) = tx.query_row(
            "SELECT COUNT(*), COALESCE(MAX(offset_ms + duration_ms), 0)
             FROM segments WHERE meeting_id = ?1",
            [meeting],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let segment = Segment {
            id: new_id(),
            position,
            offset_ms,
        };
        tx.execute(
            "INSERT INTO segments (id, meeting_id, position, offset_ms) VALUES (?1, ?2, ?3, ?4)",
            params![segment.id, meeting, position, offset_ms],
        )?;
        tx.commit()?;
        Ok(segment)
    }

    /// Saves what the segment's folder holds. Safe to run again.
    pub fn save_segment(
        &mut self,
        segment: &Segment,
        files: &[AudioFile],
        gaps: &[Gap],
        length: i64,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        let id = &segment.id;
        tx.execute(
            "DELETE FROM audio_files WHERE segment_id = ?1 AND kind IN ('mic','system')",
            [id],
        )?;
        tx.execute(
            "DELETE FROM spans WHERE segment_id = ?1 AND kind = 'gap'",
            [id],
        )?;
        for file in files {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            tx.execute(
                "INSERT INTO audio_files VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    new_id(),
                    id,
                    file.track.name(),
                    format!("segment-{}/{name}", segment.position),
                    segment.offset_ms + to_ms(file.start),
                    to_ms(file.samples),
                ],
            )?;
        }
        for gap in gaps {
            tx.execute(
                "INSERT INTO spans VALUES (?1, ?2, ?3, 'gap', ?4, ?5, ?6)",
                params![
                    new_id(),
                    id,
                    gap.track.name(),
                    gap.reason,
                    segment.offset_ms + gap.start_ms,
                    segment.offset_ms + gap.end_ms,
                ],
            )?;
        }
        tx.execute(
            "UPDATE segments SET duration_ms = ?2 WHERE id = ?1",
            params![id, to_ms(length)],
        )?;
        tx.execute(
            "UPDATE meetings SET updated_at = ?2, duration_ms =
               (SELECT COALESCE(MAX(offset_ms + duration_ms), 0) FROM segments WHERE meeting_id = meetings.id)
             WHERE id = (SELECT meeting_id FROM segments WHERE id = ?1)",
            params![id, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_archive(&mut self, segment: &Segment, length: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM audio_files WHERE segment_id = ?1 AND kind = 'archive'",
            [&segment.id],
        )?;
        tx.execute(
            "INSERT INTO audio_files VALUES (?1, ?2, 'archive', ?3, ?4, ?5)",
            params![
                new_id(),
                segment.id,
                format!("segment-{}/{ARCHIVE}", segment.position),
                segment.offset_ms,
                to_ms(length),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn has_archive(&self, segment: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM audio_files WHERE segment_id = ?1 AND kind = 'archive')",
            [segment],
            |r| r.get(0),
        )?)
    }

    /// The original files are gone; the archive has their sound.
    pub fn forget_originals(&mut self, segment: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM audio_files WHERE segment_id = ?1 AND kind != 'archive'",
            [segment],
        )?;
        Ok(())
    }

    pub fn segments(&self, meeting: &str) -> Result<Vec<Segment>> {
        let mut query = self.db.prepare(
            "SELECT id, position, offset_ms FROM segments WHERE meeting_id = ?1 ORDER BY position",
        )?;
        let rows = query.query_map([meeting], |r| {
            Ok(Segment {
                id: r.get(0)?,
                position: r.get(1)?,
                offset_ms: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn gaps(&self, meeting: &str) -> Result<Vec<Gap>> {
        let mut query = self.db.prepare(
            "SELECT track, reason, start_ms, end_ms FROM spans
             WHERE kind = 'gap' AND segment_id IN (SELECT id FROM segments WHERE meeting_id = ?1)
             ORDER BY start_ms, track",
        )?;
        let rows = query.query_map([meeting], |r| {
            let track: String = r.get(0)?;
            Ok(Gap {
                track: crate::Track::from_name(&track).unwrap_or(crate::Track::Mic),
                reason: r.get(1)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_state(
        &mut self,
        meeting: &str,
        state: MeetingState,
        error: Option<&str>,
    ) -> Result<()> {
        self.db.execute(
            "UPDATE meetings SET state = ?2, error_code = ?3, updated_at = ?4 WHERE id = ?1",
            params![meeting, state.name(), error, now_ms()],
        )?;
        Ok(())
    }

    /// Ends the recording and moves it to processing.
    pub fn stop(&mut self, meeting: &str) -> Result<()> {
        self.db.execute(
            "UPDATE meetings SET state = 'processing', error_code = NULL, ended_at = ?2,
               updated_at = ?2, stop_seq = stop_seq + 1 WHERE id = ?1",
            params![meeting, now_ms()],
        )?;
        Ok(())
    }

    /// Processes a finished meeting again. When it ended stays the same.
    pub fn again(&mut self, meeting: &str) -> Result<()> {
        self.db.execute(
            "UPDATE meetings SET state = 'processing', error_code = NULL, updated_at = ?2,
               ended_at = COALESCE(ended_at, ?2), stop_seq = stop_seq + 1 WHERE id = ?1",
            params![meeting, now_ms()],
        )?;
        Ok(())
    }

    /// The current stop number, if the meeting is waiting to be processed.
    pub fn processing_run(&self, meeting: &str) -> Result<Option<i64>> {
        Ok(self
            .db
            .query_row(
                "SELECT stop_seq FROM meetings WHERE id = ?1 AND state = 'processing'
                   AND deleted_at IS NULL",
                [meeting],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Ends a processing run, unless the meeting was resumed since it began.
    pub fn finish(&mut self, meeting: &str, run: i64, error: Option<&str>) -> Result<bool> {
        let state = if error.is_none() { "ready" } else { "failed" };
        let changed = self.db.execute(
            "UPDATE meetings SET state = ?3, error_code = ?4, updated_at = ?5
             WHERE id = ?1 AND state = 'processing' AND stop_seq = ?2 AND deleted_at IS NULL",
            params![meeting, run, state, error, now_ms()],
        )?;
        Ok(changed == 1)
    }

    pub fn set_source(
        &mut self,
        meeting: &str,
        app: Option<&str>,
        mode: CaptureMode,
    ) -> Result<()> {
        self.db.execute(
            "UPDATE meetings SET source_app = ?2, capture_mode = ?3, updated_at = ?4 WHERE id = ?1",
            params![meeting, app, mode.name(), now_ms()],
        )?;
        Ok(())
    }

    pub fn meetings(&self) -> Result<Vec<Meeting>> {
        let mut query = self.db.prepare(&format!(
            "{MEETING} WHERE deleted_at IS NULL ORDER BY started_at DESC, rowid DESC"
        ))?;
        let rows = query.query_map([], meeting)?;
        let mut meetings = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.add_people(&mut meetings, "")?;
        Ok(meetings)
    }

    /// Meetings in Trash, the last deleted first.
    pub fn in_trash(&self) -> Result<Vec<Meeting>> {
        let mut query = self.db.prepare(&format!(
            "{MEETING} WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC"
        ))?;
        let rows = query.query_map([], meeting)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Who spoke in each meeting. An empty `only` means every meeting.
    fn add_people(&self, meetings: &mut [Meeting], only: &str) -> Result<()> {
        let mut query = self.db.prepare_cached(
            "SELECT t.meeting_id, s.label = 'You' OR COALESCE(r.is_me, 0), r.name, r.note,
                    (SELECT SUM(l.end_ms - l.start_ms) FROM lines l
                     WHERE l.speaker_id = s.id AND l.echo = 0 AND l.deleted_at IS NULL) talked
             FROM transcripts t JOIN speakers s ON s.transcript_id = t.id AND s.hidden = 0
             LEFT JOIN people p ON p.id = s.person_id
             LEFT JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
             WHERE t.state = 'active' AND (?1 = '' OR t.meeting_id = ?1) AND talked IS NOT NULL
             ORDER BY 2 DESC, s.rowid",
        )?;
        let mut places: HashMap<String, &mut Meeting> =
            meetings.iter_mut().map(|m| (m.id.clone(), m)).collect();
        let rows = query.query_map([only], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        for row in rows {
            let (id, you, name, note, talked) = row?;
            let Some(meeting) = places.get_mut(&id) else {
                continue;
            };
            let name = if you {
                "You".to_owned()
            } else if let Some(name) = name {
                people::shown(name, note)
            } else {
                meeting.unnamed += u32::from(talked >= HARDLY_MS);
                continue;
            };
            if !meeting.people.contains(&name) {
                meeting.people.push(name);
            }
        }
        Ok(())
    }

    pub fn meeting(&self, id: &str) -> Result<Option<Meeting>> {
        let mut found = self
            .db
            .query_row(
                &format!("{MEETING} WHERE deleted_at IS NULL AND id = ?1"),
                [id],
                meeting,
            )
            .optional()?;
        if let Some(meeting) = &mut found {
            self.add_people(std::slice::from_mut(meeting), id)?;
        }
        Ok(found)
    }

    fn value(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    fn set_value(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO settings VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        let get = |key: &str| self.value(key);
        let yes = |key: &str, default: bool| -> Result<bool> {
            Ok(self.value(key)?.map_or(default, |v| v == "true"))
        };
        let default = Settings::default();
        Ok(Settings {
            max_hours: get("max_hours")?
                .and_then(|v| v.parse().ok())
                .unwrap_or(default.max_hours),
            consent_given: yes("consent_given", default.consent_given)?,
            letters: get("letters")?
                .and_then(|v| crate::Letters::from_name(&v))
                .unwrap_or(default.letters),
            shortcut: get("shortcut")?.unwrap_or(default.shortcut),
            keep_audio_days: get("keep_audio_days")?
                .and_then(|v| v.parse().ok())
                .unwrap_or(default.keep_audio_days),
            backup_folder: get("backup_folder")?.filter(|f| !f.is_empty()),
            backup_audio: yes("backup_audio", default.backup_audio)?,
            show_unclear: yes("show_unclear", default.show_unclear)?,
            detect_calls: yes("detect_calls", default.detect_calls)?,
            auto_start: yes("auto_start", default.auto_start)?,
            never_ask: get("never_ask")?
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default(),
            calendar: yes("calendar", default.calendar)?,
            star_shortcut: get("star_shortcut")?.unwrap_or(default.star_shortcut),
        })
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        let tx = self.db.transaction()?;
        for (key, value) in [
            ("max_hours", settings.max_hours.to_string()),
            ("consent_given", settings.consent_given.to_string()),
            ("letters", settings.letters.name().to_owned()),
            ("shortcut", settings.shortcut.clone()),
            ("keep_audio_days", settings.keep_audio_days.to_string()),
            (
                "backup_folder",
                settings.backup_folder.clone().unwrap_or_default(),
            ),
            ("backup_audio", settings.backup_audio.to_string()),
            ("show_unclear", settings.show_unclear.to_string()),
            ("detect_calls", settings.detect_calls.to_string()),
            ("auto_start", settings.auto_start.to_string()),
            (
                "never_ask",
                serde_json::json!(settings.never_ask).to_string(),
            ),
            ("calendar", settings.calendar.to_string()),
            ("star_shortcut", settings.star_shortcut.clone()),
        ] {
            tx.execute(
                "INSERT INTO settings VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, &value],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// When the last good backup was made, and whether the last try failed.
    pub fn backup_state(&self) -> Result<(Option<i64>, bool)> {
        let last = self.value("last_backup")?.and_then(|v| v.parse().ok());
        Ok((
            last,
            self.value("backup_failed")?.is_some_and(|v| v == "true"),
        ))
    }

    pub fn save_backup_state(&self, made_at: Option<i64>) -> Result<()> {
        if let Some(time) = made_at {
            self.set_value("last_backup", &time.to_string())?;
        }
        self.set_value("backup_failed", &made_at.is_none().to_string())
    }

    /// A time on this computer's clock, in `strftime` letters.
    pub fn local_time(&self, ms: i64, format: &str) -> Result<String> {
        Ok(self.db.query_row(
            "SELECT strftime(?1, ?2 / 1000, 'unixepoch', 'localtime')",
            params![format, ms],
            |r| r.get(0),
        )?)
    }

    /// Counts for the diagnostics file: by state and error, never a name or a text.
    pub fn counts(&self) -> Result<serde_json::Value> {
        let group = |sql: &str| -> Result<serde_json::Value> {
            let mut query = self.db.prepare(sql)?;
            let rows = query.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    serde_json::Value::from(r.get::<_, i64>(1)?),
                ))
            })?;
            let all = rows.collect::<rusqlite::Result<serde_json::Map<_, _>>>()?;
            Ok(all.into())
        };
        let version: i64 = self
            .db
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        Ok(serde_json::json!({
            "database_version": version,
            "meetings": group("SELECT state, COUNT(*) FROM meetings GROUP BY 1")?,
            "errors": group("SELECT error_code, COUNT(*) FROM meetings WHERE error_code IS NOT NULL GROUP BY 1")?,
            "gaps": group("SELECT reason, COUNT(*) FROM spans WHERE kind = 'gap' GROUP BY 1")?,
            "transcripts": group("SELECT engine, COUNT(*) FROM transcripts GROUP BY 1")?,
            "chunks": group("SELECT state, COUNT(*) FROM chunks GROUP BY 1")?,
            "rows": group("SELECT 'lines', COUNT(*) FROM lines UNION ALL SELECT 'people', COUNT(*) FROM people
                           UNION ALL SELECT 'terms', COUNT(*) FROM dictionary")?,
        }))
    }
}

/// Runs the migrations this database doesn't have yet, keeping a copy from before.
fn migrate(db: &mut Connection, path: Option<&Path>, migrations: &[&str]) -> Result<()> {
    let done: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let done = done as usize;
    if done > migrations.len() {
        return Err(crate::Error::NewerDatabase);
    }
    if done > 0
        && done < migrations.len()
        && let Some(path) = path
    {
        let temporary = path.with_extension("copying");
        let saved = copy::write(db, &temporary)
            .and_then(|()| Ok(fs::rename(&temporary, copy_name(path, done + 1))?));
        if saved.is_err() {
            copy::forget(&temporary);
        }
        saved?;
    }
    for (i, sql) in migrations.iter().enumerate().skip(done) {
        let tx = db.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_keep_data_and_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kural.db");
        let first = "CREATE TABLE a (x); INSERT INTO a VALUES (7);";
        let mut db = Connection::open(&path).unwrap();
        migrate(&mut db, Some(&path), &[first]).unwrap();
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "no copy of an empty one"
        );

        let broken = [first, "ALTER TABLE a ADD y; SELECT nonsense;"];
        assert!(migrate(&mut db, Some(&path), &broken).is_err());
        let version = |db: &Connection| -> i64 {
            db.pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap()
        };
        assert_eq!(version(&db), 1);
        assert!(db.prepare("SELECT y FROM a").is_err(), "undone");

        migrate(&mut db, Some(&path), &[first, "ALTER TABLE a ADD y;"]).unwrap();
        assert_eq!(version(&db), 2);
        let copy = Connection::open(dir.path().join("kural.before-2.db")).unwrap();
        let x: i64 = copy.query_row("SELECT x FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!((x, version(&copy)), (7, 1));

        assert!(matches!(
            migrate(&mut db, Some(&path), &[first]),
            Err(crate::Error::NewerDatabase)
        ));
    }
}
