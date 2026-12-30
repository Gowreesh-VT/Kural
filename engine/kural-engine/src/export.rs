//! Transcripts as Markdown, plain text and subtitles (VIEW-7, BAK-6).

use std::fmt::Write;
use std::fs;
use std::path::Path;

use crate::engine::{Engine, lock};
use crate::{ExportFormat, Letters, Line, Meeting, Moment, Result};

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// The contents of the file, in the letters asked for.
    pub fn export_meeting(
        &self,
        meeting_id: &str,
        format: ExportFormat,
        letters: Letters,
    ) -> Result<String> {
        let meeting = self.meeting(meeting_id)?;
        let mut lines = self.transcript(meeting_id, letters)?;
        lines.retain(|l| !l.failed);
        let started = lock(&self.inner.store).local_time(meeting.started_at, "%Y-%m-%d %H:%M")?;
        let mine = Mine {
            notes: self.notes(meeting_id)?,
            stars: self.moments(Some(meeting_id.to_owned()), letters)?,
        };
        Ok(match format {
            ExportFormat::Markdown => markdown(&meeting, &started, &lines, &mine),
            ExportFormat::Text => text(&meeting, &started, &lines, &mine),
            ExportFormat::Srt => srt(&lines),
        })
    }

    /// A file name for a meeting, such as "2026-12-30 Project sync".
    pub fn export_name(&self, meeting_id: &str) -> Result<String> {
        let meeting = self.meeting(meeting_id)?;
        let day = lock(&self.inner.store).local_time(meeting.started_at, "%Y-%m-%d")?;
        Ok(format!("{day} {}", file_name(&meeting.title)))
    }

    /// Writes every transcript into a folder as Markdown. Returns how many. A file that is
    /// already there is never replaced.
    pub fn export_all(&self, folder: &str, letters: Letters) -> Result<u32> {
        let mut count = 0;
        for meeting in self.list_meetings()? {
            if self.transcript(&meeting.id, letters)?.is_empty() {
                continue;
            }
            let text = self.export_meeting(&meeting.id, ExportFormat::Markdown, letters)?;
            let name = self.export_name(&meeting.id)?;
            let mut path = Path::new(folder).join(format!("{name}.md"));
            for n in 2.. {
                if !path.exists() {
                    break;
                }
                path = Path::new(folder).join(format!("{name} {n}.md"));
            }
            fs::write(path, text)?;
            count += 1;
        }
        Ok(count)
    }
}

/// What the user added.
struct Mine {
    notes: String,
    stars: Vec<Moment>,
}

impl Mine {
    /// Where, who and what, for each star that has a line.
    fn stars(&self) -> impl Iterator<Item = String> {
        self.stars.iter().filter(|s| !s.text.is_empty()).map(|s| {
            let who = s.speaker.as_deref().unwrap_or_default();
            format!("{} {who}: {}", position(s.at_ms), s.text)
        })
    }
}

/// Without letters that Windows, macOS or Linux don't allow.
fn file_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(80)
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() { "Meeting" } else { name }.to_owned()
}

/// 1:02:03 or 12:47.
fn position(ms: i64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// One person after another: name, start and everything they said.
fn turns(lines: &[Line]) -> impl Iterator<Item = (&str, i64, String)> {
    lines.chunk_by(|a, b| a.speaker == b.speaker).map(|turn| {
        let said: Vec<&str> = turn.iter().map(|l| l.text.as_str()).collect();
        (turn[0].speaker.as_str(), turn[0].start_ms, said.join(" "))
    })
}

fn heading(meeting: &Meeting, started: &str) -> String {
    let minutes = (meeting.duration_ms + 30_000) / 60_000;
    let mut out = format!("{started} · {minutes} min");
    if !meeting.people.is_empty() {
        let _ = write!(out, " · {}", meeting.people.join(", "));
    }
    for (i, tag) in meeting.tags.iter().enumerate() {
        let _ = write!(out, "{}#{tag}", if i == 0 { " · " } else { " " });
    }
    out
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.chars().enumerate() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') || i == 0 && "#>-+=".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn markdown(meeting: &Meeting, started: &str, lines: &[Line], mine: &Mine) -> String {
    let mut out = format!(
        "# {}\n\n{}\n",
        escaped(&meeting.title),
        escaped(&heading(meeting, started))
    );
    let notes = mine.notes.trim();
    if !notes.is_empty() {
        let _ = write!(out, "\n## My notes\n\n{notes}\n");
    }
    let stars: Vec<String> = mine.stars().map(|s| format!("- {}", escaped(&s))).collect();
    if !stars.is_empty() {
        let _ = write!(out, "\n## Starred\n\n{}\n", stars.join("\n"));
    }
    if !notes.is_empty() || !stars.is_empty() {
        out.push_str("\n## Transcript\n");
    }
    for (who, start, said) in turns(lines) {
        let (who, said) = (escaped(who), escaped(&said));
        let _ = write!(out, "\n**{who}** · {}\n\n{said}\n", position(start));
    }
    out
}

fn text(meeting: &Meeting, started: &str, lines: &[Line], mine: &Mine) -> String {
    let mut out = format!("{}\n{}\n\n", meeting.title, heading(meeting, started));
    let notes = mine.notes.trim();
    if !notes.is_empty() {
        let _ = write!(out, "My notes\n{notes}\n\n");
    }
    let stars: Vec<String> = mine.stars().collect();
    if !stars.is_empty() {
        let _ = write!(out, "Starred\n{}\n\n", stars.join("\n"));
    }
    for (who, start, said) in turns(lines) {
        let _ = writeln!(out, "[{}] {who}: {said}", position(start));
    }
    out
}

fn srt(lines: &[Line]) -> String {
    let time = |ms: i64| {
        let s = ms / 1000;
        let (h, m, s, ms) = (s / 3600, s / 60 % 60, s % 60, ms % 1000);
        format!("{h:02}:{m:02}:{s:02},{ms:03}")
    };
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let end = line.end_ms.max(line.start_ms + 1);
        let _ = write!(
            out,
            "{}\n{} --> {}\n{}: {}\n\n",
            i + 1,
            time(line.start_ms),
            time(end),
            line.speaker,
            line.text
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_safely() {
        assert_eq!(file_name("Plan: a/b"), "Plan- a-b");
        assert_eq!(file_name(" ..  "), "Meeting");
        assert_eq!(file_name("திட்டம்"), "திட்டம்");
        assert_eq!(file_name(&"x".repeat(300)).len(), 80);
    }

    #[test]
    fn writes_times() {
        assert_eq!(position(767_000), "12:47");
        assert_eq!(position(3_723_000), "1:02:03");
        assert_eq!(escaped("# a_b"), "\\# a\\_b");
    }
}
