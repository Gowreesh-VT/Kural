//! Meetings, lines, search and the dictionary, as the user changes them.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, ToSql, params, params_from_iter};
use unicode_normalization::UnicodeNormalization;

use super::people::{ids, shown};
use super::{Store, new_id, now_ms};
use crate::dictionary::{self, Dictionary};
use crate::speakers::still_unclear;
use crate::text::tanglish::tanglish;
use crate::{Error, Hit, Letters, LineText, Result, Term};

/// More results than anyone reads.
const MOST_HITS: i64 = 200;
/// Words with this many matches are looked for in another way.
const COMMON: i64 = 5000;

/// Not in Trash, not hidden, and in the transcript that is shown.
const SHOWN: &str = "FROM lines l
  JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
  JOIN meetings m ON m.id = t.meeting_id AND m.deleted_at IS NULL
  LEFT JOIN speakers s ON s.id = l.speaker_id
  LEFT JOIN people p ON p.id = s.person_id
  LEFT JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
  WHERE l.deleted_at IS NULL AND l.echo = 0 AND COALESCE(s.hidden, 0) = 0";

fn like(text: &str) -> String {
    let mut out = String::from("%");
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

pub(super) fn clean_text(text: &str, most: usize) -> Result<String> {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.nfc().collect();
    if text.is_empty() || text.chars().count() > most {
        return Err(Error::BadText);
    }
    Ok(text)
}

pub(super) fn in_letters(text: String, letters: Letters) -> String {
    match letters {
        Letters::Tamil => text,
        Letters::Tanglish => tanglish(&text),
    }
}

/// The meeting of a line that is on screen.
pub(super) fn meeting_of_line(db: &Connection, line: &str) -> Result<String> {
    db.query_row(
        "SELECT t.meeting_id FROM lines l
         JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
         WHERE l.id = ?1 AND l.deleted_at IS NULL",
        [line],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(Error::NotNow)
}

pub fn terms(db: &Connection) -> Result<Vec<Term>> {
    let mut query = db.prepare(
        "SELECT id, term, misheard_json, learned FROM dictionary ORDER BY term COLLATE NOCASE",
    )?;
    let rows = query.query_map([], |r| {
        let misheard: String = r.get(2)?;
        Ok(Term {
            id: r.get(0)?,
            term: r.get(1)?,
            misheard: serde_json::from_str(&misheard).unwrap_or_default(),
            learned: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Store {
    pub fn rename_meeting(&mut self, meeting: &str, title: &str) -> Result<i64> {
        let title = clean_text(title, 200)?;
        let set = match self.folder_for(&title)? {
            // Ids are made here, so they hold no quotes.
            Some(folder) => format!("title = ?2, folder_id = COALESCE(folder_id, '{folder}')"),
            None => "title = ?2".into(),
        };
        self.change_meeting("rename_meeting", meeting, &set, &title)
    }

    pub fn trash(&mut self, meeting: &str) -> Result<i64> {
        self.change_meeting("delete_meeting", meeting, "deleted_at = ?2", &now_ms())
    }

    pub(super) fn change_meeting(
        &mut self,
        kind: &str,
        meeting: &str,
        set: &str,
        value: &dyn ToSql,
    ) -> Result<i64> {
        let mut change = self.change()?;
        change.touch("meetings", meeting)?;
        let sql = format!("UPDATE meetings SET {set} WHERE id = ?1 AND deleted_at IS NULL");
        if change.tx.execute(&sql, params![meeting, value])? == 0 {
            return Err(Error::NoSuchMeeting);
        }
        change.save(kind, Some(meeting), None)
    }

    pub fn restore(&mut self, meeting: &str) -> Result<()> {
        let sql = "UPDATE meetings SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL";
        if self.db.execute(sql, [meeting])? == 0 {
            return Err(Error::NoSuchMeeting);
        }
        Ok(())
    }

    /// Removes a meeting and everything said in it, for good.
    pub fn delete(&mut self, meeting: &str) -> Result<()> {
        // A dictionary change can hold lines of several meetings.
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM changes WHERE kind = 'save_term'", [])?;
        tx.execute("DELETE FROM meetings WHERE id = ?1", [meeting])?;
        tx.commit()?;
        self.wipe()
    }

    pub fn forget_audio(&mut self, meeting: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM audio_files WHERE segment_id IN (SELECT id FROM segments WHERE meeting_id = ?1)",
            [meeting],
        )?;
        tx.execute(
            "UPDATE meetings SET audio_deleted_at = ?2 WHERE id = ?1",
            params![meeting, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn exists(&self, meeting: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM meetings WHERE id = ?1)",
            [meeting],
            |r| r.get(0),
        )?)
    }

    /// Meetings that went to Trash before this time.
    pub fn trashed_before(&self, time: i64) -> Result<Vec<String>> {
        ids(
            &self.db,
            "SELECT id FROM meetings WHERE deleted_at < CAST(?1 AS INTEGER)",
            &time.to_string(),
        )
    }

    /// Finished meetings that ended before this time and still have their recording.
    pub fn recorded_before(&self, time: i64) -> Result<Vec<String>> {
        ids(
            &self.db,
            "SELECT id FROM meetings WHERE COALESCE(ended_at, started_at) < CAST(?1 AS INTEGER)
               AND state = 'ready' AND audio_deleted_at IS NULL AND lost_edits = 0
               AND EXISTS (SELECT 1 FROM transcripts t WHERE t.meeting_id = meetings.id AND t.state = 'active')",
            &time.to_string(),
        )
    }

    // Lines.

    pub fn line_text(&self, line: &str) -> Result<LineText> {
        self.db
            .query_row(
                "SELECT text, original_text FROM lines WHERE id = ?1",
                [line],
                |r| {
                    Ok(LineText {
                        text: r.get(0)?,
                        original: r.get::<_, String>(1)?.nfc().collect(),
                    })
                },
            )
            .optional()?
            .ok_or(Error::NotNow)
    }

    pub fn edit_line(&mut self, line: &str, text: &str) -> Result<i64> {
        let text = clean_text(text, 10_000)?;
        self.change_line("edit_line", line, "text = ?2, edited = 1", &text)
    }

    /// Puts back what the model wrote. It counts as an edit, so the dictionary and the next
    /// transcript leave it alone.
    pub fn restore_line(&mut self, line: &str) -> Result<i64> {
        let original = self.line_text(line)?.original;
        let set = "text = ?2, edited = ?2 != ''";
        self.change_line("restore_line", line, set, &original)
    }

    pub fn delete_line(&mut self, line: &str) -> Result<i64> {
        self.change_line("delete_line", line, "deleted_at = ?2", &now_ms())
    }

    fn change_line(&mut self, kind: &str, line: &str, set: &str, value: &dyn ToSql) -> Result<i64> {
        let mut change = self.change()?;
        let meeting = meeting_of_line(&change.tx, line)?;
        change.touch("lines", line)?;
        change.tx.execute(
            &format!("UPDATE lines SET {set}, updated_at = ?3 WHERE id = ?1"),
            params![line, value, now_ms()],
        )?;
        change.save(kind, Some(&meeting), None)
    }

    // Search.

    /// Titles and people first, then lines, newest meeting first (PRD 11.7).
    pub fn search(&self, raw: &str, letters: Letters) -> Result<Vec<Hit>> {
        let q: String = raw.trim().nfc().collect();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut hits = Vec::new();
        // "#design" finds only tags.
        let (tag, only_tags) = (q.trim_start_matches('#'), q.starts_with('#'));
        let mut query = self.db.prepare_cached(
            r"SELECT m.id, m.title, m.started_at FROM meetings m
              WHERE m.deleted_at IS NULL AND (EXISTS (SELECT 1 FROM json_each(m.tags_json) j
                WHERE j.value LIKE ?3 ESCAPE '\') OR NOT ?4 AND (m.title LIKE ?1 ESCAPE '\'
                OR EXISTS (SELECT 1 FROM folders f WHERE f.id = m.folder_id
                  AND f.deleted_at IS NULL AND f.name LIKE ?1 ESCAPE '\') OR EXISTS (
                SELECT 1 FROM transcripts t
                JOIN speakers s ON s.transcript_id = t.id AND s.hidden = 0
                JOIN people p ON p.id = s.person_id
                JOIN people r ON r.id = COALESCE(p.merged_into, p.id)
                WHERE t.meeting_id = m.id AND t.state = 'active' AND r.name LIKE ?1 ESCAPE '\')))
              ORDER BY m.started_at DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![like(&q), MOST_HITS, like(tag), only_tags], |r| {
            Ok(Hit {
                meeting_id: r.get(0)?,
                title: r.get(1)?,
                started_at: r.get(2)?,
                line_id: None,
                in_notes: false,
                speaker: None,
                start_ms: 0,
                text: String::new(),
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
        let mut query = self.db.prepare_cached(
            r"SELECT id, title, started_at, notes FROM meetings
              WHERE deleted_at IS NULL AND notes LIKE ?1 ESCAPE '\'
              ORDER BY started_at DESC LIMIT ?2",
        )?;
        let low = q.to_lowercase();
        let rows = query.query_map(params![like(&q), MOST_HITS], |r| {
            let notes: String = r.get(3)?;
            let line = notes.lines().find(|l| l.to_lowercase().contains(&low));
            Ok(Hit {
                meeting_id: r.get(0)?,
                title: r.get(1)?,
                started_at: r.get(2)?,
                line_id: None,
                in_notes: true,
                speaker: None,
                start_ms: 0,
                text: line.unwrap_or(&notes).trim().to_owned(),
            })
        })?;
        for row in rows {
            hits.push(row?);
        }

        self.find_lines(&q, None, letters, &mut hits)?;
        Ok(hits)
    }

    fn find_lines(
        &self,
        q: &str,
        person: Option<&str>,
        letters: Letters,
        hits: &mut Vec<Hit>,
    ) -> Result<()> {
        let whose = match person {
            Some(_) => {
                "AND (r.id = ?4 OR r.id IS NULL AND s.label = 'You'
                 AND EXISTS (SELECT 1 FROM people me WHERE me.id = ?4 AND me.is_me))"
            }
            None => "AND ?4 IS NULL",
        };
        let select = |filter: &str, order: &str| {
            format!(
                "SELECT m.id, m.title, m.started_at, l.id, s.label, r.name, r.note,
                        COALESCE(r.is_me, 0), l.start_ms, l.text
                 {SHOWN} {whose} AND {filter} ORDER BY {order} LIMIT ?2"
            )
        };
        let hit = |r: &rusqlite::Row| line_hit(r, letters);
        let indexed = "SELECT rowid FROM lines_fts WHERE lines_fts MATCH ?1
                       UNION ALL SELECT rowid FROM lines_latin WHERE lines_latin MATCH ?1";
        // The index needs three letters.
        let short = q.chars().count() < 3;
        let rare = !short && {
            let count: i64 = self.db.query_row(
                &format!("SELECT COUNT(*) FROM ({indexed} LIMIT ?2)"),
                params![quoted(q), COMMON],
                |r| r.get(0),
            )?;
            count < COMMON
        };
        if rare {
            let sql = select(
                &format!("l.seq IN ({indexed})"),
                "?3 IS NULL, m.started_at DESC, l.start_ms",
            );
            let mut query = self.db.prepare_cached(&sql)?;
            for row in query.query_map(params![quoted(q), MOST_HITS, None::<&str>, person], hit)? {
                hits.push(row?);
            }
            return Ok(());
        }
        // Sorting every match of a common word is slow, so go through the newest meetings until
        // there are enough.
        let mut left = MOST_HITS;
        let meetings: Vec<String> = ids(
            &self.db,
            "SELECT t.id FROM meetings m JOIN transcripts t ON t.meeting_id = m.id AND t.state = 'active'
             WHERE m.deleted_at IS NULL AND ?1 = '' ORDER BY m.started_at DESC",
            "",
        )?;
        let matches = if short {
            r"l.text LIKE ?1 ESCAPE '\'"
        } else {
            r"(l.text LIKE ?1 ESCAPE '\' OR kural_tanglish(l.text) LIKE ?1 ESCAPE '\')"
        };
        let sql = select(
            &format!("l.transcript_id = ?3 AND {matches}"),
            "l.start_ms, l.seq",
        );
        let mut query = self.db.prepare_cached(&sql)?;
        for transcript in meetings {
            for row in query.query_map(params![like(q), left, transcript, person], hit)? {
                hits.push(row?);
                left -= 1;
            }
            if left == 0 {
                break;
            }
        }
        Ok(())
    }

    /// The lines of one person, the newest meeting first. Without words, all of them.
    pub fn search_person(&self, person: &str, raw: &str, letters: Letters) -> Result<Vec<Hit>> {
        let words: String = raw.trim().nfc().collect();
        let mut hits = Vec::new();
        self.find_lines(&words, Some(person), letters, &mut hits)?;
        Ok(hits)
    }

    // Dictionary.

    pub fn terms(&self) -> Result<Vec<Term>> {
        terms(&self.db)
    }

    /// Saves a term, and corrects the lines that are there already unless the user edited them.
    pub fn save_term(&mut self, id: Option<&str>, term: &str, misheard: &[String]) -> Result<i64> {
        self.write_term(id, term, misheard, false)
    }

    /// A correction from an edit. Adds to the term if it is there already.
    pub fn learn_term(&mut self, term: &str, misheard: &str) -> Result<i64> {
        self.write_term(None, term, &[misheard.to_owned()], true)
    }

    /// `learned` counts only for a new term.
    fn write_term(
        &mut self,
        id: Option<&str>,
        term: &str,
        misheard: &[String],
        learned: bool,
    ) -> Result<i64> {
        let text = clean_text(term, 100)?;
        let own = dictionary::key(&text);
        if own.is_empty() {
            return Err(Error::BadText);
        }
        // A new word that is there already adds to it.
        let old = self
            .terms()?
            .into_iter()
            .find(|t| id.is_none() && t.term == text);
        let (id, kept) = match old {
            Some(old) => (Some(old.id), old.misheard),
            None => (id.map(str::to_owned), vec![]),
        };
        let mut seen = HashSet::new();
        let misheard: Vec<String> = kept
            .iter()
            .chain(misheard)
            .filter_map(|m| clean_text(m, 100).ok())
            .filter(|m| {
                let key = dictionary::key(m);
                !key.is_empty() && key != own && seen.insert(key)
            })
            .collect();
        let mut change = self.change()?;
        let id = id.unwrap_or_else(new_id);
        change.touch("dictionary", &id)?;
        change.tx.execute(
            "INSERT INTO dictionary (id, term, misheard_json, learned) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET term = excluded.term, misheard_json = excluded.misheard_json",
            params![id, text, serde_json::json!(misheard).to_string(), learned],
        )?;
        // Every term, so that another one can protect its own spelling.
        let rules = Dictionary::new(&terms(&change.tx)?);
        for (line, before, unclear) in candidates(&change.tx, &text, &misheard)? {
            let Some(after) = rules.correct(&before) else {
                continue;
            };
            change.touch("lines", &line)?;
            change.tx.execute(
                "UPDATE lines SET text = ?2, words_json = ?3, updated_at = ?4 WHERE id = ?1",
                params![
                    line,
                    after,
                    unclear.map(|u| still_unclear(&before, &after, &u)),
                    now_ms()
                ],
            )?;
        }
        change.save("save_term", None, None)
    }

    pub fn delete_term(&mut self, id: &str) -> Result<i64> {
        let mut change = self.change()?;
        change.touch("dictionary", id)?;
        change
            .tx
            .execute("DELETE FROM dictionary WHERE id = ?1", [id])?;
        change.save("delete_term", None, None)
    }
}

fn line_hit(r: &rusqlite::Row, letters: Letters) -> rusqlite::Result<Hit> {
    Ok(Hit {
        meeting_id: r.get(0)?,
        title: r.get(1)?,
        started_at: r.get(2)?,
        line_id: r.get(3)?,
        in_notes: false,
        speaker: match r.get::<_, Option<String>>(5)? {
            Some(_) if r.get(7)? => Some("You".into()),
            Some(name) => Some(shown(name, r.get(6)?)),
            None => r.get(4)?,
        },
        start_ms: r.get(8)?,
        text: in_letters(r.get(9)?, letters),
    })
}

type Candidate = (String, String, Option<String>);

/// Lines that may hold one of these spellings: those with its longest word.
fn candidates(db: &Connection, term: &str, misheard: &[String]) -> Result<Vec<Candidate>> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let spellings = misheard.iter().map(String::as_str).chain([term]);
    for spelling in spellings {
        let words = dictionary::key(spelling);
        let Some(word) = words.iter().max_by_key(|w| w.chars().count()) else {
            continue;
        };
        let (filter, arg) = if word.chars().count() < 3 {
            (r"l.text LIKE ?1 ESCAPE '\'", like(word))
        } else {
            (
                "l.seq IN (SELECT rowid FROM lines_fts WHERE lines_fts MATCH ?1)",
                quoted(word),
            )
        };
        let mut query = db.prepare(&format!(
            "SELECT l.id, l.text, l.words_json FROM lines l
             JOIN transcripts t ON t.id = l.transcript_id AND t.state = 'active'
             WHERE l.edited = 0 AND l.deleted_at IS NULL AND {filter}"
        ))?;
        let rows = query.query_map(params_from_iter([arg]), |r| {
            Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?))
        })?;
        for row in rows {
            let row = row?;
            if seen.insert(row.0.clone()) {
                found.push(row);
            }
        }
    }
    Ok(found)
}
