//! Daily backups, and bringing one back (BAK-3 to BAK-5).

use std::fs;
use std::path::{Path, PathBuf};

use crate::engine::{Engine, Inner, lock};
use crate::library::{time_now, today};
use crate::pipeline::segment::ARCHIVE;
use crate::store;
use crate::{Backup, BackupCheck, Error, Result};

const KEPT: usize = 14;
const RECORDINGS: &str = "Kural recordings";
/// The meetings that a restore replaced, in the app's own backups folder.
const BEFORE: &str = "Before restore.db";

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// Backs up the database, and the recordings if the user wants that. One backup a day is
    /// kept, so this replaces today's. Not for the main thread.
    pub fn back_up_now(&self) -> Result<()> {
        self.inner.back_up(time_now())
    }

    /// The backups in the chosen folder, newest first.
    pub fn list_backups(&self) -> Result<Vec<Backup>> {
        let folder = self.inner.backup_folder()?;
        let mut days = backups_in(&folder);
        days.reverse();
        Ok(days
            .into_iter()
            .map(|day| Backup {
                path: backup_path(&folder, &day).to_string_lossy().into_owned(),
                day,
            })
            .collect())
    }

    /// Opens a copy of a backup and checks that all of it can be read. Changes nothing.
    pub fn check_backup(&self, path: &str) -> Result<BackupCheck> {
        let temp = self
            .inner
            .root
            .join(format!("checking-{}.db", uuid::Uuid::new_v4()));
        store::check(Path::new(path), &temp)
    }

    /// Replaces all meetings, people and terms with those in a backup. This computer's settings
    /// stay. What was here is kept as "Before restore.db" for 30 days.
    pub fn restore_backup(&self, path: &str) -> Result<()> {
        let inner = &self.inner;
        // Held until the end, so no recording starts halfway.
        let session = lock(&inner.session);
        if session.is_some() {
            return Err(Error::NotNow);
        }
        let work = inner.root.join("restoring.db");
        let (from, _) = store::prepare(Path::new(path), &work)?;
        let own = inner.root.join("backups");
        let swapped = (|| {
            let mut store = lock(&inner.store);
            if store.is_busy()? {
                return Err(Error::NotNow);
            }
            if !store.is_empty()? {
                fs::create_dir_all(&own)?;
                store::save(&inner.root.join("kural.db"), &own.join(BEFORE))?;
            }
            store.replace(&from)
        })();
        drop(from);
        store::forget(&work);
        swapped?;

        let beside = Path::new(path).parent().map(|p| p.join(RECORDINGS));
        let meetings = lock(&inner.store).all_ids()?;
        for meeting in meetings {
            if !Inner::is_safe_id(&meeting) {
                continue;
            }
            if let Some(beside) = &beside {
                // Without its recording, a meeting still has its transcript.
                let _ = copy_sound(&beside.join(&meeting), &inner.folder(&meeting));
            }
            if !has_sound(&inner.folder(&meeting)) {
                lock(&inner.store).without_sound(&meeting)?;
            }
        }
        inner.recover()
    }
}

fn backup_path(folder: &Path, day: &str) -> PathBuf {
    folder.join(format!("Kural {day}.db"))
}

/// Days with a backup, oldest first. Anything with another name isn't ours to touch.
fn backups_in(folder: &Path) -> Vec<String> {
    let is_day = |day: &str| {
        day.len() == 10
            && day.bytes().enumerate().all(|(i, b)| match i {
                4 | 7 => b == b'-',
                _ => b.is_ascii_digit(),
            })
    };
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut days: Vec<String> = files
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let day = name.strip_prefix("Kural ")?.strip_suffix(".db")?;
            is_day(day).then(|| day.to_owned())
        })
        .collect();
    days.sort();
    days
}

fn folders(path: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_dir())
}

fn has_sound(meeting: &Path) -> bool {
    folders(meeting)
        .filter(|f| f.file_name().is_some_and(|n| n != "work"))
        .any(|part| fs::read_dir(part).is_ok_and(|mut files| files.next().is_some()))
}

/// Copies the compressed recordings that aren't there yet.
fn copy_sound(from: &Path, to: &Path) -> Result<()> {
    for part in folders(from) {
        let sound = part.join(ARCHIVE);
        let Some(name) = part.file_name() else {
            continue;
        };
        let (folder, target) = (to.join(name), to.join(name).join(ARCHIVE));
        let Ok(length) = fs::metadata(&sound).map(|m| m.len()) else {
            continue;
        };
        if fs::metadata(&target).is_ok_and(|m| m.len() == length) {
            continue;
        }
        fs::create_dir_all(&folder)?;
        let half = target.with_extension("part");
        fs::copy(&sound, &half)?;
        fs::rename(half, target)?;
    }
    Ok(())
}

impl Inner {
    fn backup_folder(&self) -> Result<PathBuf> {
        let chosen = lock(&self.store).settings()?.backup_folder;
        Ok(chosen.map_or_else(|| self.root.join("backups"), PathBuf::from))
    }

    pub(crate) fn back_up(&self, now: i64) -> Result<()> {
        let done = self.write_backup(now);
        lock(&self.store).save_backup_state(done.is_ok().then_some(now))?;
        done
    }

    fn write_backup(&self, now: i64) -> Result<()> {
        let folder = self.backup_folder()?;
        if folder.starts_with(&self.root) {
            fs::create_dir_all(&folder)?;
        } else if !folder.is_dir() {
            // Perhaps a disk that isn't connected. Never make a folder in its place.
            return Err(Error::BackupFolder);
        }
        let day = today(self, now)?;
        let target = backup_path(&folder, &day);
        store::save(&self.root.join("kural.db"), &target)?;
        let days = backups_in(&folder);
        for old in &days[..days.len().saturating_sub(KEPT)] {
            fs::remove_file(backup_path(&folder, old))?;
        }
        if lock(&self.store).settings()?.backup_audio {
            // Not inside the `for`, which would hold the lock for the whole loop.
            let meetings = lock(&self.store).meetings()?;
            for meeting in meetings {
                copy_sound(
                    &self.folder(&meeting.id),
                    &folder.join(RECORDINGS).join(&meeting.id),
                )?;
            }
        }
        Ok(())
    }

    /// Once a day, if there is anything to back up. After a failure, it tries again each hour.
    pub(crate) fn daily_backup(&self, now: i64) -> Result<()> {
        let before = self.root.join("backups").join(BEFORE);
        let age = fs::metadata(&before).and_then(|m| m.modified());
        if age.is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 30 * 86_400)) {
            fs::remove_file(before)?;
        }
        let last = {
            let store = lock(&self.store);
            if store.is_empty()? {
                return Ok(());
            }
            store.backup_state()?.0
        };
        if let Some(last) = last
            && today(self, last)? == today(self, now)?
        {
            return Ok(());
        }
        self.back_up(now)
    }

    /// Removes a deleted meeting's sound from the backup too, if the disk is there.
    pub(crate) fn forget_backup_sound(&self, meeting: &str) {
        if let Ok(folder) = self.backup_folder()
            && Inner::is_safe_id(meeting)
        {
            let _ = fs::remove_dir_all(folder.join(RECORDINGS).join(meeting));
        }
    }
}
