//! 16 kHz mono 16-bit WAV files, written so that a crash loses very little.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::SAMPLE_RATE;

pub const HEADER: usize = 44;
const FLUSH_EVERY: Duration = Duration::from_millis(1500);

pub struct WavWriter {
    file: File,
    samples: u64,
    saved: u64,
    last_flush: Instant,
}

fn header(samples: u64) -> [u8; HEADER] {
    let data = (samples * 2) as u32;
    let mut h = [0; HEADER];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(data + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

impl WavWriter {
    /// Fails if the file exists, so a recording can never be overwritten.
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(&header(0))?;
        Ok(Self {
            file,
            samples: 0,
            saved: 0,
            last_flush: Instant::now(),
        })
    }

    pub fn write(&mut self, audio: &[i16]) -> io::Result<()> {
        let bytes: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.file.write_all(&bytes)?;
        self.samples += audio.len() as u64;
        self.flush_if_due()
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Call often, even when no audio arrives.
    pub fn flush_if_due(&mut self) -> io::Result<()> {
        if self.last_flush.elapsed() >= FLUSH_EVERY {
            self.flush()?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        if self.samples != self.saved {
            self.file.seek(SeekFrom::Start(0))?;
            self.file.write_all(&header(self.samples))?;
            self.file.seek(SeekFrom::End(0))?;
            self.file.sync_data()?;
            self.saved = self.samples;
        }
        self.last_flush = Instant::now();
        Ok(())
    }
}

/// Number of samples, if the header is sound and matches the file.
pub fn check(path: &Path) -> io::Result<Option<u64>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size <= HEADER as u64 {
        return Ok(None);
    }
    let mut found = [0; HEADER];
    file.read_exact(&mut found)?;
    let samples = (size - HEADER as u64) / 2;
    let sound = found == header(samples) && size == HEADER as u64 + samples * 2;
    Ok(sound.then_some(samples))
}

/// Makes the header match the audio that reached the disk. Returns the number of samples.
/// Only ever changes the header, and drops half a sample if the last write was cut short.
pub fn repair(path: &Path) -> io::Result<u64> {
    if let Some(samples) = check(path)? {
        return Ok(samples);
    }
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let samples = file.metadata()?.len().saturating_sub(HEADER as u64) / 2;
    if samples > 0 {
        file.set_len(HEADER as u64 + samples * 2)?;
        file.write_all(&header(samples))?;
        file.sync_all()?;
    }
    Ok(samples)
}

/// Reads up to `count` samples starting at `from`.
pub fn read(path: &Path, from: u64, count: usize) -> io::Result<Vec<i16>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(HEADER as u64 + from * 2))?;
    let mut bytes = Vec::new();
    file.take(count as u64 * 2).read_to_end(&mut bytes)?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_a_file_cut_off_mid_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let mut wav = WavWriter::create(&path).unwrap();
        wav.write(&[7; 1000]).unwrap();
        // No flush: the header still says there is no audio. Then half a sample.
        drop(wav);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[1])
            .unwrap();
        assert_eq!(check(&path).unwrap(), None);
        assert_eq!(repair(&path).unwrap(), 1000);
        assert_eq!(check(&path).unwrap(), Some(1000));
        assert_eq!(read(&path, 990, 100).unwrap(), vec![7; 10]);
    }

    #[test]
    fn never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        WavWriter::create(&path).unwrap();
        assert!(WavWriter::create(&path).is_err());
    }

    #[test]
    fn an_empty_file_has_no_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, b"RIFF").unwrap();
        assert_eq!(check(&path).unwrap(), None);
        assert_eq!(repair(&path).unwrap(), 0);
    }
}
