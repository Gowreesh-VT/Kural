//! What one segment's folder holds. The folder alone is enough to rebuild a recording after a
//! crash: each file name carries its place on the timeline, and gaps are kept beside the audio.
//!
//! ```text
//! mic-0000-000000000.wav      track, number, start in samples
//! system-0000-000000000.wav
//! gaps.txt                    track, reason, start_ms, end_ms
//! audio.ogg                   after compression
//! ```

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::wav;
use crate::{Gap, SAMPLES_PER_MS, Track};

pub const ARCHIVE: &str = "audio.ogg";
const GAPS: &str = "gaps.txt";

#[derive(Clone, Debug, PartialEq)]
pub struct AudioFile {
    pub track: Track,
    pub path: PathBuf,
    pub start: i64,
    pub samples: i64,
}

pub fn file_name(track: Track, number: usize, start: i64) -> String {
    format!("{}-{number:04}-{start:09}.wav", track.name())
}

fn parse_name(name: &str) -> Option<(Track, i64)> {
    let mut parts = name.strip_suffix(".wav")?.split('-');
    let track = Track::from_name(parts.next()?)?;
    parts.next()?.parse::<usize>().ok()?;
    let start = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((track, start))
}

/// Finds the segment's audio, ordered by time. Changes nothing, so it is safe while recording.
pub fn scan(folder: &Path) -> io::Result<Vec<AudioFile>> {
    find(folder, |path| {
        Ok(fs::metadata(path)?.len().saturating_sub(wav::HEADER as u64) / 2)
    })
}

/// As `scan`, and also repairs any file a crash left unfinished. Never use it on a segment
/// that is still being written.
pub fn scan_and_repair(folder: &Path) -> io::Result<Vec<AudioFile>> {
    find(folder, wav::repair)
}

fn find(folder: &Path, count: fn(&Path) -> io::Result<u64>) -> io::Result<Vec<AudioFile>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Some((track, start)) = entry.file_name().to_str().and_then(parse_name) else {
            continue;
        };
        let samples = count(&entry.path())? as i64;
        if samples > 0 {
            files.push(AudioFile {
                track,
                path: entry.path(),
                start,
                samples,
            });
        }
    }
    files.sort_by_key(|f| (f.start, f.track as u8));
    Ok(files)
}

/// The end of the longer track.
pub fn length(files: &[AudioFile]) -> i64 {
    files.iter().map(|f| f.start + f.samples).max().unwrap_or(0)
}

pub fn to_ms(samples: i64) -> i64 {
    samples / SAMPLES_PER_MS
}

pub fn add_gap(folder: &Path, gap: &Gap) -> io::Result<()> {
    let line = format!(
        "{} {} {} {}\n",
        gap.track.name(),
        gap.reason,
        gap.start_ms,
        gap.end_ms
    );
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(GAPS))?
        .write_all(line.as_bytes())
}

/// Skips a line that a crash cut short.
pub fn gaps(folder: &Path) -> io::Result<Vec<Gap>> {
    let text = match fs::read_to_string(folder.join(GAPS)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        other => other?,
    };
    Ok(text
        .split_inclusive('\n')
        .filter_map(|line| {
            let mut parts = line.strip_suffix('\n')?.split(' ');
            Some(Gap {
                track: Track::from_name(parts.next()?)?,
                reason: parts.next()?.to_owned(),
                start_ms: parts.next()?.parse().ok()?,
                end_ms: parts.next()?.parse().ok()?,
            })
        })
        .collect())
}

/// Reads one track, with silence wherever it has no audio.
pub fn read_track(
    files: &[AudioFile],
    track: Track,
    from: i64,
    count: usize,
) -> io::Result<Vec<i16>> {
    let mut out = vec![0; count];
    let to = from + count as i64;
    for file in files.iter().filter(|f| f.track == track) {
        let (start, end) = (from.max(file.start), to.min(file.start + file.samples));
        if start < end {
            let audio = wav::read(
                &file.path,
                (start - file.start) as u64,
                (end - start) as usize,
            )?;
            let at = (start - from) as usize;
            out[at..at + audio.len()].copy_from_slice(&audio);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_carry_the_place_in_time() {
        let name = file_name(Track::System, 3, 1_440_000);
        assert_eq!(name, "system-0003-001440000.wav");
        assert_eq!(parse_name(&name), Some((Track::System, 1_440_000)));
        for other in ["audio.ogg", "mic-0001.wav", "x-0-0.wav", "mic-0-0-0.wav"] {
            assert_eq!(parse_name(other), None, "{other}");
        }
    }

    #[test]
    fn a_gap_line_cut_short_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let gap = Gap {
            track: Track::Mic,
            reason: "sleep".into(),
            start_ms: 5,
            end_ms: 90,
        };
        add_gap(dir.path(), &gap).unwrap();
        let path = dir.path().join(GAPS);
        let text = fs::read_to_string(&path).unwrap() + "mic sleep 100 2";
        fs::write(&path, text).unwrap();
        assert_eq!(gaps(dir.path()).unwrap(), vec![gap]);
    }
}
