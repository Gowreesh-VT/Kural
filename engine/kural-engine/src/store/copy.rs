//! Copies of the whole database: backups, and bringing one back (BAK-3, BAK-5).

use std::fs;
use std::path::Path;

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, params};

use super::{MIGRATIONS, Store, connect, migrate, now_ms};
use crate::{BackupCheck, Error, Result};

/// Copies everything, in one go. Recording can carry on meanwhile.
pub fn write(from: &Connection, path: &Path) -> Result<()> {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    let mut to = Connection::open(path)?;
    Backup::new(from, &mut to)?.step(-1)?;
    // One file, without a write-ahead file beside it.
    to.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

pub fn is_whole(db: &Connection) -> Result<bool> {
    let answer: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    Ok(answer == "ok")
}

/// Writes a checked copy of the database at `path`. Uses its own connection, so nothing waits.
pub fn save(database: &Path, path: &Path) -> Result<()> {
    let from = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let half = path.with_extension("part");
    let written = (|| -> Result<()> {
        write(&from, &half)?;
        let copy = Connection::open(&half)?;
        if !is_whole(&copy)? {
            return Err(Error::BadBackup);
        }
        drop(copy);
        fs::rename(&half, path)?;
        Ok(())
    })();
    if written.is_err() {
        forget(&half);
    }
    written
}

/// Opens a copy of a backup at `work`, checks all of it and brings it up to date. The backup
/// itself isn't touched.
pub fn prepare(backup: &Path, work: &Path) -> Result<(Connection, BackupCheck)> {
    let try_it = || -> Result<(Connection, BackupCheck)> {
        fs::copy(backup, work)?;
        let mut db = connect(work)?;
        if !is_whole(&db)? {
            return Err(Error::BadBackup);
        }
        // An empty file is a whole database too.
        db.query_row("SELECT COUNT(*) FROM meetings, settings", [], |_| Ok(()))?;
        migrate(&mut db, None, MIGRATIONS)?;
        // Reject any backup containing unsafe meeting IDs that could escape the data directory.
        let ids = super::people::ids(&db, "SELECT id FROM meetings WHERE ?1 = ''", "")?;
        if ids.iter().any(|id| !crate::engine::Inner::is_safe_id(id)) {
            return Err(Error::BadBackup);
        }
        let check = db.query_row(
            "SELECT (SELECT COUNT(*) FROM meetings WHERE deleted_at IS NULL),
                    (SELECT COUNT(*) FROM lines l
                     JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
                     JOIN meetings m ON m.id = t.meeting_id AND m.deleted_at IS NULL
                     LEFT JOIN speakers s ON s.id = l.speaker_id
                     WHERE l.echo = 0 AND l.deleted_at IS NULL AND COALESCE(s.hidden, 0) = 0)",
            [],
            |r| {
                Ok(BackupCheck {
                    meetings: r.get(0)?,
                    lines: r.get(1)?,
                })
            },
        )?;
        Ok((db, check))
    };
    let done = try_it().map_err(|e| match e {
        Error::NewerDatabase => e,
        _ => Error::BadBackup,
    });
    if done.is_err() {
        forget(work);
    }
    done
}

/// Deletes a temporary copy and any SQLite sidecar files.
pub fn forget(work: &Path) {
    let _ = fs::remove_file(work);
    let _ = fs::remove_file(work.with_extension("db-journal"));
    let _ = fs::remove_file(work.with_extension("db-wal"));
    let _ = fs::remove_file(work.with_extension("db-shm"));
}

pub fn check(backup: &Path, work: &Path) -> Result<BackupCheck> {
    let (db, check) = prepare(backup, work)?;
    drop(db);
    forget(work);
    Ok(check)
}

impl Store {
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self
            .db
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM meetings)", [], |r| {
                r.get(0)
            })?)
    }

    /// True if a meeting is being recorded or processed, so the database can't be swapped.
    pub fn is_busy(&self) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM meetings WHERE deleted_at IS NULL
               AND state IN ('recording','paused','stopping','processing'))",
            [],
            |r| r.get(0),
        )?)
    }

    /// Replaces everything with a prepared backup. This computer's settings stay.
    pub fn replace(&mut self, with: &Connection) -> Result<()> {
        let mine: Vec<(String, String)> = {
            let mut query = self.db.prepare("SELECT key, value FROM settings")?;
            let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        self.db.flush_prepared_statement_cache();
        Backup::new(with, &mut self.db)?.step(-1)?;
        self.db.pragma_update(None, "journal_mode", "WAL")?;
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM settings", [])?;
        for (key, value) in mine {
            tx.execute("INSERT INTO settings VALUES (?1, ?2)", [key, value])?;
        }
        tx.commit()?;
        self.wipe()
    }

    /// After a restore: every meeting, in Trash or not.
    pub fn all_ids(&self) -> Result<Vec<String>> {
        super::people::ids(&self.db, "SELECT id FROM meetings WHERE ?1 = ''", "")
    }

    /// After a restore: this meeting's sound isn't here.
    pub fn without_sound(&mut self, meeting: &str) -> Result<()> {
        self.forget_audio(meeting)?;
        self.db.execute(
            "UPDATE meetings SET updated_at = ?2, lost_edits = 0,
               state = CASE WHEN EXISTS (SELECT 1 FROM transcripts t WHERE t.meeting_id = ?1 AND t.state = 'active')
                       THEN 'ready' ELSE 'failed' END,
               error_code = CASE WHEN EXISTS (SELECT 1 FROM transcripts t WHERE t.meeting_id = ?1 AND t.state = 'active')
                       THEN NULL ELSE 'no_audio' END
             WHERE id = ?1",
            params![meeting, now_ms()],
        )?;
        Ok(())
    }
}
