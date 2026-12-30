//! Stars, folders, tags, notes and invited people.

use rusqlite::{Connection, OptionalExtension, params};
use unicode_normalization::UnicodeNormalization;

use super::library::{clean_text, in_letters, meeting_of_line};
use super::people::shown;
use super::{Store, new_id, now_ms};
use crate::{Error, Folder, Letters, Moment, Result};

const LONGEST_NAME: usize = 60;
const LONGEST_TAG: usize = 40;
const LONGEST_NOTES: usize = 200_000;
const MOST_TAGS: usize = 30;
const MOST_INVITED: usize = 100;

/// The line a star is on: the last one that had begun by then, or the first of all.
const STARRED: &str = "(SELECT l.id FROM lines l
  JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
  LEFT JOIN speakers s ON s.id = l.speaker_id
  WHERE t.meeting_id = o.meeting_id AND l.deleted_at IS NULL AND l.echo = 0
    AND COALESCE(s.hidden, 0) = 0 AND (o.track IS NULL OR l.track = o.track)
  ORDER BY l.start_ms <= o.at_ms DESC, abs(l.start_ms - o.at_ms), l.seq LIMIT 1)";

/// Without spaces at the ends, empty ones and repeats in another case.
fn clean_list(items: &[String], most: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    items
        .iter()
        .map(|item| item.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|item| item.nfc().collect::<String>())
        .filter(|item| !item.is_empty() && seen.insert(item.to_lowercase()))
        .take(most)
        .collect()
}

fn folder_exists(db: &Connection, folder: &str) -> Result<()> {
    let found: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM folders WHERE id = ?1 AND deleted_at IS NULL)",
        [folder],
        |r| r.get(0),
    )?;
    if found { Ok(()) } else { Err(Error::NotNow) }
}

impl Store {
    pub fn star(&mut self, meeting: &str, at_ms: i64) -> Result<i64> {
        self.add_star(meeting, None, at_ms)
    }

    pub fn star_line(&mut self, line: &str) -> Result<i64> {
        let meeting = meeting_of_line(&self.db, line)?;
        // A little inside the line, in case it starts later in the next transcript.
        let (track, at): (String, i64) = self.db.query_row(
            "SELECT track, start_ms + min(500, (end_ms - start_ms) / 2) FROM lines WHERE id = ?1",
            [line],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        self.add_star(&meeting, Some(&track), at)
    }

    fn add_star(&mut self, meeting: &str, track: Option<&str>, at_ms: i64) -> Result<i64> {
        let mut change = self.change()?;
        let id = new_id();
        change.touch("moments", &id)?;
        change.tx.execute(
            "INSERT INTO moments (id, meeting_id, track, at_ms, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, meeting, track, at_ms, now_ms()],
        )?;
        change.save("star", Some(meeting), None)
    }

    pub fn unstar_line(&mut self, line: &str) -> Result<i64> {
        let mut change = self.change()?;
        let meeting = meeting_of_line(&change.tx, line)?;
        let sql = format!(
            "SELECT o.id FROM moments o WHERE o.deleted_at IS NULL AND {STARRED} = ?1
               AND o.meeting_id = (SELECT t.meeting_id FROM lines l
                 JOIN transcripts t ON t.id = l.transcript_id WHERE l.id = ?1)"
        );
        for star in super::people::ids(&change.tx, &sql, line)? {
            change.touch("moments", &star)?;
            change.tx.execute(
                "UPDATE moments SET deleted_at = ?2 WHERE id = ?1",
                params![star, now_ms()],
            )?;
        }
        change.save("unstar", Some(&meeting), None)
    }

    pub fn moments(&self, meeting: Option<&str>, letters: Letters) -> Result<Vec<Moment>> {
        let mut query = self.db.prepare_cached(&format!(
            "SELECT o.id, m.id, m.title, m.started_at, o.at_ms, l.id, l.start_ms, l.text,
                    s.label, r.name, r.note, COALESCE(r.is_me, 0)
             FROM moments o JOIN meetings m ON m.id = o.meeting_id AND m.deleted_at IS NULL
             LEFT JOIN lines l ON l.id = {STARRED}
             LEFT JOIN speakers s ON s.id = l.speaker_id
             LEFT JOIN people p ON p.id = s.person_id
             LEFT JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
             WHERE o.deleted_at IS NULL AND (?1 IS NULL OR m.id = ?1)
             ORDER BY m.started_at DESC, m.id, o.at_ms"
        ))?;
        let rows = query.query_map([meeting], |r| {
            let label: Option<String> = r.get(8)?;
            Ok(Moment {
                id: r.get(0)?,
                meeting_id: r.get(1)?,
                title: r.get(2)?,
                started_at: r.get(3)?,
                at_ms: r.get(4)?,
                line_id: r.get(5)?,
                text: in_letters(r.get::<_, Option<String>>(7)?.unwrap_or_default(), letters),
                speaker: match r.get::<_, Option<String>>(9)? {
                    Some(_) if r.get(11)? => Some("You".into()),
                    Some(name) => Some(shown(name, r.get(10)?)),
                    None => label,
                },
            })
        })?;
        let mut all = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        all.dedup_by(|a, b| a.line_id.is_some() && a.line_id == b.line_id);
        Ok(all)
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut query = self.db.prepare(
            "SELECT f.id, f.name, (SELECT COUNT(*) FROM meetings m
               WHERE m.folder_id = f.id AND m.deleted_at IS NULL)
             FROM folders f WHERE f.deleted_at IS NULL ORDER BY f.name COLLATE NOCASE, f.id",
        )?;
        let rows = query.query_map([], |r| {
            Ok(Folder {
                id: r.get(0)?,
                name: r.get(1)?,
                meetings: r.get(2)?,
                titles: vec![],
            })
        })?;
        let mut folders = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for (_, folder, title) in self.rules()? {
            if let Some(folder) = folders.iter_mut().find(|f| f.id == folder) {
                folder.titles.push(title);
            }
        }
        Ok(folders)
    }

    /// Id, folder and title of every rule whose folder is there.
    fn rules(&self) -> Result<Vec<(String, String, String)>> {
        let mut query = self.db.prepare_cached(
            "SELECT r.id, r.folder_id, r.title FROM folder_rules r
             JOIN folders f ON f.id = r.folder_id AND f.deleted_at IS NULL ORDER BY r.title, r.id",
        )?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Where a new meeting with this title goes.
    pub(super) fn folder_for(&self, title: &str) -> Result<Option<String>> {
        let title = title.trim().to_lowercase();
        let rule = self
            .rules()?
            .into_iter()
            .find(|(_, _, t)| t.to_lowercase() == title);
        Ok(rule.map(|(_, folder, _)| folder))
    }

    /// A title has one folder, so this replaces its earlier rule.
    pub fn file_always(&mut self, title: &str, folder: &str) -> Result<i64> {
        let title = clean_text(title, 200)?;
        folder_exists(&self.db, folder)?;
        self.set_rule(&title, Some(folder))
    }

    pub fn stop_filing(&mut self, title: &str) -> Result<i64> {
        self.set_rule(title.trim(), None)
    }

    fn set_rule(&mut self, title: &str, folder: Option<&str>) -> Result<i64> {
        let old: Vec<String> = self
            .rules()?
            .into_iter()
            .filter(|(_, _, t)| t.to_lowercase() == title.to_lowercase())
            .map(|(id, _, _)| id)
            .collect();
        let mut change = self.change()?;
        for id in old {
            change.touch("folder_rules", &id)?;
            change
                .tx
                .execute("DELETE FROM folder_rules WHERE id = ?1", [id])?;
        }
        if let Some(folder) = folder {
            let id = new_id();
            change.touch("folder_rules", &id)?;
            change.tx.execute(
                "INSERT INTO folder_rules (id, folder_id, title) VALUES (?1, ?2, ?3)",
                [&id, folder, title],
            )?;
        }
        change.save("folder_rule", None, None)
    }

    pub fn add_folder(&mut self, name: &str, meeting: Option<&str>) -> Result<i64> {
        let name = clean_text(name, LONGEST_NAME)?;
        let same = self
            .folders()?
            .into_iter()
            .find(|f| f.name.to_lowercase() == name.to_lowercase());
        let mut change = self.change()?;
        let folder = match same {
            Some(folder) => folder.id,
            None => {
                let id = new_id();
                change.touch("folders", &id)?;
                change.tx.execute(
                    "INSERT INTO folders (id, name, created_at) VALUES (?1, ?2, ?3)",
                    params![id, name, now_ms()],
                )?;
                id
            }
        };
        if let Some(meeting) = meeting {
            // Before the new folder in an undo, because the meeting points to it.
            change.touch("meetings", meeting)?;
            let sql = "UPDATE meetings SET folder_id = ?2 WHERE id = ?1 AND deleted_at IS NULL";
            if change.tx.execute(sql, [meeting, &folder])? == 0 {
                return Err(Error::NoSuchMeeting);
            }
        }
        change.save("add_folder", meeting, None)
    }

    pub fn rename_folder(&mut self, folder: &str, name: &str) -> Result<i64> {
        let name = clean_text(name, LONGEST_NAME)?;
        let mut change = self.change()?;
        folder_exists(&change.tx, folder)?;
        change.touch("folders", folder)?;
        change.tx.execute(
            "UPDATE folders SET name = ?2 WHERE id = ?1",
            [folder, &name],
        )?;
        change.save("rename_folder", None, None)
    }

    pub fn delete_folder(&mut self, folder: &str) -> Result<i64> {
        let mut change = self.change()?;
        folder_exists(&change.tx, folder)?;
        change.touch("folders", folder)?;
        change.tx.execute(
            "UPDATE folders SET deleted_at = ?2 WHERE id = ?1",
            params![folder, now_ms()],
        )?;
        change.save("delete_folder", None, None)
    }

    pub fn move_to_folder(&mut self, meeting: &str, folder: Option<&str>) -> Result<i64> {
        if let Some(folder) = folder {
            folder_exists(&self.db, folder)?;
        }
        self.change_meeting("move_to_folder", meeting, "folder_id = ?2", &folder)
    }

    pub fn set_tags(&mut self, meeting: &str, tags: &[String]) -> Result<i64> {
        let bare: Vec<String> = tags
            .iter()
            .map(|t| t.trim().trim_start_matches('#').to_owned())
            .collect();
        let mut tags = clean_list(&bare, MOST_TAGS);
        if tags.iter().any(|t| t.chars().count() > LONGEST_TAG) {
            return Err(Error::BadText);
        }
        let known: Vec<String> = {
            let sql = "SELECT DISTINCT j.value FROM meetings m, json_each(m.tags_json) j WHERE m.id != ?1";
            super::people::ids(&self.db, sql, meeting)?
        };
        for tag in &mut tags {
            if let Some(same) = known
                .iter()
                .find(|k| k.to_lowercase() == tag.to_lowercase())
            {
                tag.clone_from(same);
            }
        }
        let json = serde_json::json!(tags).to_string();
        self.change_meeting("set_tags", meeting, "tags_json = ?2", &json)
    }

    pub fn notes(&self, meeting: &str) -> Result<String> {
        self.db
            .query_row(
                "SELECT notes FROM meetings WHERE id = ?1 AND deleted_at IS NULL",
                [meeting],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NoSuchMeeting)
    }

    pub fn save_notes(&mut self, meeting: &str, text: &str) -> Result<()> {
        if text.chars().count() > LONGEST_NOTES {
            return Err(Error::BadText);
        }
        self.put(meeting, "notes", &text.nfc().collect::<String>())
    }

    pub fn save_invited(&mut self, meeting: &str, names: &[String]) -> Result<()> {
        let mut names = clean_list(names, MOST_INVITED);
        names.retain(|n| n.chars().count() <= 100);
        self.put(
            meeting,
            "invited_json",
            &serde_json::json!(names).to_string(),
        )
    }

    /// `column` is always written in this file.
    fn put(&mut self, meeting: &str, column: &str, value: &str) -> Result<()> {
        let sql = format!(
            "UPDATE meetings SET {column} = ?2, updated_at = ?3 WHERE id = ?1 AND deleted_at IS NULL"
        );
        if self.db.execute(&sql, params![meeting, value, now_ms()])? == 0 {
            return Err(Error::NoSuchMeeting);
        }
        Ok(())
    }

    /// Folders and stars deleted before this time are gone for good.
    pub fn forget_deleted(&mut self, before: i64) -> Result<()> {
        for table in ["folders", "moments"] {
            self.db.execute(
                &format!("DELETE FROM {table} WHERE deleted_at < ?1"),
                [before],
            )?;
        }
        Ok(())
    }
}
