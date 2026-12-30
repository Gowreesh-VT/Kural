//! Stars, folders, tags, notes and invited people (PRD 9.13, 9.14).

use crate::engine::{Engine, lock};
use crate::{Error, Folder, Letters, Moment, Result};

/// People press the key a little after hearing something.
const LATE_MS: i64 = 2000;

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// Stars what was just said in the recording that is going on.
    pub fn star_now(&self) -> Result<i64> {
        let meeting = self.inner.session_meeting().ok_or(Error::NotRecording)?;
        let at = (self.inner.length_now(&meeting)? - LATE_MS).max(0);
        lock(&self.inner.store).star(&meeting, at)
    }

    pub fn star_line(&self, line_id: &str) -> Result<i64> {
        lock(&self.inner.store).star_line(line_id)
    }

    pub fn unstar_line(&self, line_id: &str) -> Result<i64> {
        lock(&self.inner.store).unstar_line(line_id)
    }

    /// Stars of one meeting or of all, the newest meeting first. A line is listed once.
    pub fn moments(&self, meeting_id: Option<String>, letters: Letters) -> Result<Vec<Moment>> {
        lock(&self.inner.store).moments(meeting_id.as_deref(), letters)
    }

    pub fn list_folders(&self) -> Result<Vec<Folder>> {
        lock(&self.inner.store).folders()
    }

    /// Makes a folder, or uses the one with this name, and puts the meeting in it.
    pub fn add_folder(&self, name: &str, meeting_id: Option<String>) -> Result<i64> {
        lock(&self.inner.store).add_folder(name, meeting_id.as_deref())
    }

    pub fn rename_folder(&self, folder_id: &str, name: &str) -> Result<i64> {
        lock(&self.inner.store).rename_folder(folder_id, name)
    }

    /// Its meetings stay, without a folder.
    pub fn delete_folder(&self, folder_id: &str) -> Result<i64> {
        lock(&self.inner.store).delete_folder(folder_id)
    }

    pub fn move_to_folder(&self, meeting_id: &str, folder_id: Option<String>) -> Result<i64> {
        lock(&self.inner.store).move_to_folder(meeting_id, folder_id.as_deref())
    }

    /// New meetings with this title go to the folder by themselves. Older ones stay where they are.
    pub fn file_always(&self, title: &str, folder_id: &str) -> Result<i64> {
        lock(&self.inner.store).file_always(title, folder_id)
    }

    pub fn stop_filing(&self, title: &str) -> Result<i64> {
        lock(&self.inner.store).stop_filing(title)
    }

    /// Replaces the meeting's tags.
    pub fn set_tags(&self, meeting_id: &str, tags: Vec<String>) -> Result<i64> {
        lock(&self.inner.store).set_tags(meeting_id, &tags)
    }

    pub fn notes(&self, meeting_id: &str) -> Result<String> {
        lock(&self.inner.store).notes(meeting_id)
    }

    /// Can be called while recording, as often as the user types.
    pub fn save_notes(&self, meeting_id: &str, text: &str) -> Result<()> {
        lock(&self.inner.store).save_notes(meeting_id, text)
    }

    /// Names from the calendar, to offer in "Who is this?". They never name anyone by themselves.
    pub fn save_invited(&self, meeting_id: &str, names: Vec<String>) -> Result<()> {
        lock(&self.inner.store).save_invited(meeting_id, &names)
    }
}
