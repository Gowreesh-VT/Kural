//! What the apps call to look after meetings: Trash, editing, search, the dictionary and
//! recordings (PRD 9.7 to 9.10).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::engine::{Engine, Inner, lock};
use crate::store::now_ms;
use crate::{
    Error, Hit, Letters, LineText, Meeting, MeetingState, Result, Storage, Term, WordChange,
    dictionary, tanglish,
};

const DAY_MS: i64 = 86_400_000;
/// How long Trash keeps a meeting (BAK-7).
const TRASH_DAYS: i64 = 30;

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// Like every action here that returns a number, it can be taken back with `undo`.
    pub fn rename_meeting(&self, meeting_id: &str, title: &str) -> Result<i64> {
        lock(&self.inner.store).rename_meeting(meeting_id, title)
    }

    /// Moves a meeting to Trash, where it stays for 30 days.
    pub fn delete_meeting(&self, meeting_id: &str) -> Result<i64> {
        self.inner.not_live(meeting_id)?;
        lock(&self.inner.store).trash(meeting_id)
    }

    /// The last deleted first.
    pub fn list_trash(&self) -> Result<Vec<Meeting>> {
        lock(&self.inner.store).in_trash()
    }

    pub fn restore_meeting(&self, meeting_id: &str) -> Result<()> {
        lock(&self.inner.store).restore(meeting_id)?;
        self.inner.go_on(meeting_id);
        Ok(())
    }

    /// For good, at once: transcript, recording, undo history and working files.
    pub fn delete_meeting_now(&self, meeting_id: &str) -> Result<()> {
        self.inner.not_live(meeting_id)?;
        if !lock(&self.inner.store).exists(meeting_id)? {
            return Err(Error::NoSuchMeeting);
        }
        self.inner.delete_for_good(meeting_id)
    }

    /// Deletes the recording and keeps the transcript. There is no undo.
    pub fn delete_recording(&self, meeting_id: &str) -> Result<()> {
        self.inner.not_live(meeting_id)?;
        let meeting = self.meeting(meeting_id)?;
        if !matches!(meeting.state, MeetingState::Ready | MeetingState::Failed) {
            return Err(Error::NotNow);
        }
        self.inner.delete_sound(meeting_id)
    }

    /// Deletes the recording of every finished meeting. Returns how many.
    pub fn delete_all_recordings(&self) -> Result<u32> {
        let old = lock(&self.inner.store).recorded_before(i64::MAX)?;
        let mut count = 0;
        for meeting in old {
            if self.inner.not_live(&meeting).is_ok() {
                self.inner.delete_sound(&meeting)?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Makes the transcript again from the recording. Names and edits are carried over. If an
    /// edit doesn't fit, the old transcript stays until `use_new_transcript` (TRN-7).
    pub fn transcribe_again(&self, meeting_id: &str) -> Result<()> {
        self.inner.not_live(meeting_id)?;
        let meeting = self.meeting(meeting_id)?;
        if meeting.state != MeetingState::Ready || !meeting.has_audio {
            return Err(Error::NotNow);
        }
        let mut store = lock(&self.inner.store);
        store.start_over(meeting_id)?;
        store.again(meeting_id)?;
        drop(store);
        self.inner.queue(meeting_id.to_owned());
        Ok(())
    }

    /// The answer when a meeting has `lost_edits`: use the new transcript without them, or keep
    /// the old one.
    pub fn use_new_transcript(&self, meeting_id: &str, use_it: bool) -> Result<()> {
        let meeting = self.meeting(meeting_id)?;
        if meeting.lost_edits == 0 || meeting.state != MeetingState::Ready {
            return Err(Error::NotNow);
        }
        self.inner.not_live(meeting_id)?;
        let mut store = lock(&self.inner.store);
        store.answer_lost_edits(meeting_id, use_it)?;
        if use_it {
            store.again(meeting_id)?;
            drop(store);
            self.inner.queue(meeting_id.to_owned());
        }
        Ok(())
    }

    /// The text to edit. Always the saved letters, never Tanglish (PRD 9.4).
    pub fn line_text(&self, line_id: &str) -> Result<LineText> {
        lock(&self.inner.store).line_text(line_id)
    }

    pub fn edit_line(&self, line_id: &str, text: &str) -> Result<i64> {
        lock(&self.inner.store).edit_line(line_id, text)
    }

    /// Puts back what the model wrote, with any echo that was hidden.
    pub fn restore_line(&self, line_id: &str) -> Result<i64> {
        lock(&self.inner.store).restore_line(line_id)
    }

    pub fn delete_line(&self, line_id: &str) -> Result<i64> {
        lock(&self.inner.store).delete_line(line_id)
    }

    /// Lines of one meeting that hold this text, in either script, in order (VIEW-5).
    pub fn find_in_meeting(
        &self,
        meeting_id: &str,
        query: &str,
        letters: Letters,
    ) -> Result<Vec<String>> {
        let low = |text: &str| -> String { text.chars().flat_map(char::to_lowercase).collect() };
        let query = low(query.trim());
        if query.is_empty() {
            return Ok(vec![]);
        }
        let lines = self.transcript(meeting_id, Letters::Tamil)?;
        let matches = |text: &str| {
            low(text).contains(&query)
                || letters == Letters::Tanglish && low(&tanglish(text)).contains(&query)
        };
        Ok(lines
            .into_iter()
            .filter(|l| matches(&l.text))
            .map(|l| l.id)
            .collect())
    }

    /// Finds text, titles and people in all meetings (SRC-1).
    pub fn search(&self, query: &str, letters: Letters) -> Result<Vec<Hit>> {
        lock(&self.inner.store).search(query, letters)
    }

    /// What one person said, in all meetings (SRC-5). Without words, all of it.
    pub fn search_person(
        &self,
        person_id: &str,
        query: &str,
        letters: Letters,
    ) -> Result<Vec<Hit>> {
        lock(&self.inner.store).search_person(person_id, query, letters)
    }

    pub fn list_terms(&self) -> Result<Vec<Term>> {
        lock(&self.inner.store).terms()
    }

    /// Adds a term, or changes the one with this id. Lines the user hasn't edited are corrected
    /// at once, and `undo` takes that back too.
    pub fn save_term(&self, id: Option<String>, term: &str, misheard: Vec<String>) -> Result<i64> {
        lock(&self.inner.store).save_term(id.as_deref(), term, &misheard)
    }

    /// Saves a word the user corrected in a line (DIC-5).
    pub fn learn_term(&self, term: &str, misheard: &str) -> Result<i64> {
        lock(&self.inner.store).learn_term(term, misheard)
    }

    /// Lines that were corrected stay corrected.
    pub fn delete_term(&self, id: &str) -> Result<i64> {
        lock(&self.inner.store).delete_term(id)
    }

    pub fn storage(&self) -> Result<Storage> {
        let root = &self.inner.root;
        let (last_backup, backup_failed) = lock(&self.inner.store).backup_state()?;
        let database = ["kural.db", "kural.db-wal"].iter();
        Ok(Storage {
            recordings: size(&root.join("meetings")),
            database: database.map(|name| size(&root.join(name))).sum(),
            models: size(&root.join("models")),
            last_backup,
            backup_failed,
        })
    }

    /// Facts for solving problems, as JSON. No text, names, titles, ids or folder names
    /// (PRD 13).
    pub fn diagnostics(&self) -> Result<String> {
        let storage = self.storage()?;
        let store = lock(&self.inner.store);
        let settings = store.settings()?;
        let mut facts = store.counts()?;
        facts["engine"] = env!("CARGO_PKG_VERSION").into();
        facts["bytes"] = serde_json::json!({
            "recordings": storage.recordings,
            "database": storage.database,
            "models": storage.models,
        });
        facts["backup"] = serde_json::json!({
            "last": storage.last_backup,
            "failed": storage.backup_failed,
            "own_folder": settings.backup_folder.is_some(),
            "recordings": settings.backup_audio,
        });
        facts["settings"] = serde_json::json!({
            "max_hours": settings.max_hours,
            "letters": settings.letters.name(),
            "keep_audio_days": settings.keep_audio_days,
            "detect_calls": settings.detect_calls,
            "auto_start": settings.auto_start,
            "never_ask": settings.never_ask.len(),
            "calendar": settings.calendar,
        });
        Ok(serde_json::to_string_pretty(&facts).unwrap_or_default())
    }
}

/// Text that isn't part of a meeting, in the letters the user chose.
#[cfg_attr(feature = "uniffi", uniffi::export)]
pub fn in_letters(text: &str, letters: Letters) -> String {
    match letters {
        Letters::Tamil => text.to_owned(),
        Letters::Tanglish => tanglish(text),
    }
}

/// Dictated text without a number or day that was put right at once.
#[cfg_attr(feature = "uniffi", uniffi::export)]
pub fn take_back(said: &str) -> String {
    crate::text::tidy::take_back(said)
}

/// Dictated text that a model has tidied, or nothing if what was said is safer.
#[cfg_attr(feature = "uniffi", uniffi::export)]
pub fn tidied(said: &str, by_model: &str) -> Option<String> {
    crate::text::tidy::accept(said, by_model)
}

/// The words a small correction replaced, to offer them for the dictionary (DIC-5).
#[cfg_attr(feature = "uniffi", uniffi::export)]
pub fn changed_words(before: &str, after: &str) -> Option<WordChange> {
    dictionary::changed_words(before, after)
}

/// Bytes in a file or a folder.
fn size(path: &Path) -> u64 {
    let Ok(about) = fs::metadata(path) else {
        return 0;
    };
    if !about.is_dir() {
        return about.len();
    }
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|e| size(&e.path())).sum()
}

/// Ends the name of the note beside a deleted meeting's files.
const DELETED: &str = ".deleted";

fn remove_folder(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

impl Inner {
    fn not_live(&self, meeting: &str) -> Result<()> {
        if self.session_meeting().as_deref() == Some(meeting) {
            return Err(Error::NotNow);
        }
        Ok(())
    }

    pub(crate) fn delete_for_good(&self, meeting: &str) -> Result<()> {
        if !Inner::is_safe_id(meeting) {
            return Err(Error::NoSuchMeeting);
        }
        // The meeting goes first, so that work going on with it stops. The note is for a crash
        // before its files are gone too.
        let _ = fs::write(self.deletion_note(meeting), []);
        lock(&self.store).delete(meeting)?;
        self.forget_backup_sound(meeting);
        self.clear_folder(meeting)
    }

    /// Removes the files of a meeting that was deleted for good. If that fails, a note stays
    /// beside them for the next clean-up.
    pub(crate) fn clear_folder(&self, meeting: &str) -> Result<()> {
        let note = self.deletion_note(meeting);
        let removed = remove_folder(&self.folder(meeting));
        let _ = match &removed {
            Ok(()) => fs::remove_file(note),
            Err(_) => fs::write(note, []),
        };
        removed
    }

    fn deletion_note(&self, meeting: &str) -> PathBuf {
        self.folder(&format!("{meeting}{DELETED}"))
    }

    /// Files that could not be removed when their meeting was deleted. A folder without a note
    /// is left alone: it can belong to a meeting that an older backup doesn't have.
    fn clear_leftovers(&self) {
        for entry in fs::read_dir(self.root.join("meetings"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            let Some(meeting) = name.to_str().and_then(|n| n.strip_suffix(DELETED)) else {
                continue;
            };
            if !Inner::is_safe_id(meeting) {
                continue;
            }
            match lock(&self.store).exists(meeting) {
                Ok(false) => {
                    let _ = self.clear_folder(meeting);
                }
                // It was never deleted, or a backup brought it back.
                Ok(true) => {
                    let _ = fs::remove_file(entry.path());
                }
                Err(_) => {}
            }
        }
    }

    fn delete_sound(&self, meeting: &str) -> Result<()> {
        if !Inner::is_safe_id(meeting) {
            return Err(Error::NoSuchMeeting);
        }
        // The files go first. If that fails, Kural still knows about them and can try again.
        remove_folder(&self.folder(meeting))?;
        lock(&self.store).forget_audio(meeting)
    }

    /// Continues the work on a meeting that came back from Trash.
    pub(crate) fn go_on(&self, meeting: &str) {
        self.queue(meeting.to_owned());
    }

    /// Empties old Trash, deletes recordings the user doesn't want to keep, and makes the daily
    /// backup. Each part is tried even if another fails.
    pub(crate) fn tidy(&self, now: i64) {
        self.clear_leftovers();
        let trashed = lock(&self.store).trashed_before(now - TRASH_DAYS * DAY_MS);
        for meeting in trashed.unwrap_or_default() {
            let _ = self.delete_for_good(&meeting);
        }
        let _ = lock(&self.store).forget_deleted(now - TRASH_DAYS * DAY_MS);
        let keep = lock(&self.store).settings().map(|s| s.keep_audio_days);
        if let Ok(days @ 1..) = keep {
            let old = lock(&self.store).recorded_before(now - i64::from(days) * DAY_MS);
            for meeting in old.unwrap_or_default() {
                let _ = self.delete_sound(&meeting);
            }
        }
        let _ = self.daily_backup(now);
    }
}

impl Engine {
    pub(crate) fn after_undo(&self) -> Result<()> {
        // A meeting that came back from Trash may still need its transcript.
        let meetings = lock(&self.inner.store).meetings()?;
        for meeting in meetings {
            if meeting.state == MeetingState::Processing {
                self.inner.go_on(&meeting.id);
            }
        }
        Ok(())
    }
}

pub(crate) fn today(inner: &Inner, now: i64) -> Result<String> {
    lock(&inner.store).local_time(now, "%Y-%m-%d")
}

pub(crate) fn time_now() -> i64 {
    now_ms()
}
