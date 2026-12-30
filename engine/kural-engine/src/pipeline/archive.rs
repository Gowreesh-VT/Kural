//! Compresses a finished segment to stereo Ogg Opus: microphone on the left, call on the right.
//! About 22 MB an hour. Raw audio may go only after `verify` has decoded the whole result.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom};
use std::path::Path;

use ogg::{PacketReader, PacketWriteEndInfo, PacketWriter};
use unsafe_libopus as unsafe_opus;

use super::segment::{self, AudioFile};
use crate::{SAMPLE_RATE, Track};

/// 20 ms.
const FRAME: usize = SAMPLE_RATE as usize / 50;
/// Opus counts time at 48 kHz whatever the input rate.
const TICKS: u64 = 48_000 / SAMPLE_RATE as u64;
const BITRATE: i32 = 48_000;
const SERIAL: u32 = 0x4b75_7261;

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

struct Encoder(*mut unsafe_opus::OpusEncoder);

impl Encoder {
    fn new() -> io::Result<Self> {
        let mut error = 0;
        // SAFETY: a plain constructor; the result is checked before use.
        let raw = unsafe {
            unsafe_opus::opus_encoder_create(
                SAMPLE_RATE as i32,
                2,
                unsafe_opus::OPUS_APPLICATION_AUDIO,
                &mut error,
            )
        };
        if raw.is_null() || error != 0 {
            return Err(bad("opus encoder"));
        }
        let encoder = Self(raw);
        // SAFETY: the encoder is alive.
        unsafe {
            unsafe_opus::opus_encoder_ctl!(raw, unsafe_opus::OPUS_SET_BITRATE_REQUEST, BITRATE)
        };
        Ok(encoder)
    }

    /// Samples of delay the encoder adds, at the input rate.
    fn delay(&mut self) -> i32 {
        let mut delay = 0;
        // SAFETY: the encoder is alive and `delay` outlives the call.
        unsafe {
            unsafe_opus::opus_encoder_ctl!(
                self.0,
                unsafe_opus::OPUS_GET_LOOKAHEAD_REQUEST,
                &mut delay
            )
        };
        delay
    }

    fn encode(&mut self, frame: &[i16]) -> io::Result<Vec<u8>> {
        debug_assert_eq!(frame.len(), FRAME * 2);
        let mut out = vec![0; 1500];
        // SAFETY: `frame` holds FRAME stereo samples and `out` has the length given.
        let n = unsafe {
            unsafe_opus::opus_encode(
                self.0,
                frame.as_ptr(),
                FRAME as i32,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        let n = usize::try_from(n).map_err(|_| bad("opus encode"))?;
        out.truncate(n);
        Ok(out)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created by `opus_encoder_create` and freed once.
        unsafe { unsafe_opus::opus_encoder_destroy(self.0) };
    }
}

struct Decoder(*mut unsafe_opus::OpusDecoder);

impl Decoder {
    fn new() -> io::Result<Self> {
        let mut error = 0;
        // SAFETY: a plain constructor; the result is checked before use.
        let raw = unsafe { unsafe_opus::opus_decoder_create(SAMPLE_RATE as i32, 2, &mut error) };
        if raw.is_null() || error != 0 {
            return Err(bad("opus decoder"));
        }
        Ok(Self(raw))
    }

    fn decode(&mut self, packet: &[u8]) -> io::Result<Vec<i16>> {
        const LONGEST: usize = SAMPLE_RATE as usize * 120 / 1000;
        let mut out = vec![0; LONGEST * 2];
        // SAFETY: the lengths match the buffers.
        let n = unsafe {
            unsafe_opus::opus_decode(
                &mut *self.0,
                packet.as_ptr(),
                packet.len() as i32,
                out.as_mut_ptr(),
                LONGEST as i32,
                0,
            )
        };
        let n = usize::try_from(n).map_err(|_| bad("opus decode"))?;
        out.truncate(n * 2);
        Ok(out)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created by `opus_decoder_create` and freed once.
        unsafe { unsafe_opus::opus_decoder_destroy(self.0) };
    }
}

/// Writes `audio.ogg` for the segment, checks it, and moves it into place.
pub fn compress(folder: &Path, files: &[AudioFile]) -> io::Result<()> {
    let target = folder.join(segment::ARCHIVE);
    let temporary = folder.join(format!("{}.tmp", segment::ARCHIVE));
    let length = segment::length(files);
    write(&temporary, files, length)?;
    let archived = verify(&temporary)?;
    if (archived - length).abs() > i64::from(SAMPLE_RATE) {
        return Err(bad("the compressed file has the wrong length"));
    }
    if target.exists() && !may_replace(verify(&target).unwrap_or(0), archived) {
        return Err(bad(
            "the new file is much shorter than the one it would replace",
        ));
    }
    fs::rename(&temporary, &target)
}

/// REC-18: never swap a good recording for a much shorter one. In samples.
fn may_replace(existing: i64, new: i64) -> bool {
    existing < 120 * i64::from(SAMPLE_RATE) || new * 2 >= existing
}

fn write(path: &Path, files: &[AudioFile], length: i64) -> io::Result<()> {
    let mut encoder = Encoder::new()?;
    let delay = encoder.delay() as i64;
    let mut out = PacketWriter::new(BufWriter::new(File::create(path)?));

    let mut head = b"OpusHead\x01\x02".to_vec();
    head.extend(((delay as u64 * TICKS) as u16).to_le_bytes());
    head.extend(SAMPLE_RATE.to_le_bytes());
    head.extend([0, 0, 0]); // no gain, plain stereo
    let mut tags = b"OpusTags".to_vec();
    tags.extend(5u32.to_le_bytes());
    tags.extend(b"Kural");
    tags.extend(0u32.to_le_bytes());
    for packet in [head, tags] {
        out.write_packet(packet, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
    }

    // The delay pushes the last audio out by a little, so encode that much extra.
    let total = length + delay;
    let mut at = 0;
    while at < total {
        const BLOCK: usize = FRAME * 500; // 10 s, so files are opened rarely
        let mic = segment::read_track(files, Track::Mic, at, BLOCK)?;
        let system = segment::read_track(files, Track::System, at, BLOCK)?;
        let stereo: Vec<i16> = mic
            .iter()
            .zip(&system)
            .flat_map(|(&m, &s)| [m, s])
            .collect();
        for (i, frame) in stereo.as_chunks::<{ FRAME * 2 }>().0.iter().enumerate() {
            let end = at + ((i + 1) * FRAME) as i64;
            let last = end >= total;
            let info = if last {
                PacketWriteEndInfo::EndStream
            } else if (end / FRAME as i64) % 50 == 0 {
                PacketWriteEndInfo::EndPage // once a second, for quick seeking
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            let ticks = end.min(total) as u64 * TICKS;
            out.write_packet(encoder.encode(frame)?, SERIAL, info, ticks)?;
            if last {
                break;
            }
        }
        at += BLOCK as i64;
    }
    out.into_inner()
        .into_inner()
        .map_err(|e| e.into_error())?
        .sync_all()
}

/// Decodes the whole file. Returns its length in samples, or an error if any of it is damaged.
pub fn verify(path: &Path) -> io::Result<i64> {
    let mut samples = 0;
    let end = for_each_block(path, 0, |block| {
        samples += block.len() as i64 / 2;
        true
    })?;
    let end = end.ok_or_else(|| bad("the file has no end marker"))?;
    // The last page says how much of the final block is real.
    if samples < end || samples - end > FRAME as i64 {
        return Err(bad("the file is missing audio"));
    }
    Ok(end)
}

/// The length in samples, from the end marker. Quick, and only for files `verify` has passed.
pub fn length(path: &Path) -> io::Result<i64> {
    let mut file = File::open(path)?;
    let mut head = [0; 128];
    file.read_exact(&mut head)?;
    let at = head
        .windows(8)
        .position(|w| w == b"OpusHead")
        .ok_or_else(|| bad("not an Opus file"))?;
    let delay = i64::from(u16::from_le_bytes([head[at + 10], head[at + 11]])) / TICKS as i64;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(65_536)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let page = tail
        .windows(14)
        .rposition(|w| w.starts_with(b"OggS") && w[4] == 0 && w[5] & 4 != 0)
        .ok_or_else(|| bad("the file has no end marker"))?;
    let ticks = tail[page + 6..page + 14]
        .iter()
        .rev()
        .fold(0i64, |n, &b| n << 8 | i64::from(b));
    Ok(ticks / TICKS as i64 - delay)
}

/// Reads `count` stereo samples from `from`, as (mic, system). Shorter at the end of the file.
pub fn read(path: &Path, from: i64, count: usize) -> io::Result<(Vec<i16>, Vec<i16>)> {
    let (mut mic, mut system) = (Vec::with_capacity(count), Vec::with_capacity(count));
    for_each_block(path, from, |block| {
        for pair in block.as_chunks::<2>().0.iter().take(count - mic.len()) {
            mic.push(pair[0]);
            system.push(pair[1]);
        }
        mic.len() < count
    })?;
    Ok((mic, system))
}

/// Calls `visit` with interleaved audio from `from` on, until it returns false.
/// Returns the file's length if its end was reached and marked.
fn for_each_block(
    path: &Path,
    from: i64,
    mut visit: impl FnMut(&[i16]) -> bool,
) -> io::Result<Option<i64>> {
    /// Opus needs a little audio before a jump to settle.
    const PREROLL: i64 = SAMPLE_RATE as i64 / 10;
    let mut reader = PacketReader::new(BufReader::new(File::open(path)?));
    let as_io = |e: ogg::OggReadError| io::Error::new(io::ErrorKind::InvalidData, e.to_string());
    let head = reader.read_packet().map_err(as_io)?;
    let head = head
        .filter(|p| p.data.len() >= 19 && p.data.starts_with(b"OpusHead"))
        .ok_or_else(|| bad("not an Opus file"))?;
    let delay = i64::from(u16::from_le_bytes([head.data[10], head.data[11]])) / TICKS as i64;
    reader.read_packet().map_err(as_io)?; // the tags

    let mut decoder = Decoder::new()?;
    let mut skip = from + delay;
    let first_page = (skip - PREROLL) / i64::from(SAMPLE_RATE);
    let mut packets_to_pass = 0;
    if first_page > 0 {
        // Pages end on whole seconds, so the next packet starts exactly there.
        let page_end = first_page * i64::from(SAMPLE_RATE);
        packets_to_pass = page_end / FRAME as i64;
        skip -= page_end;
    }
    while let Some(packet) = reader.read_packet().map_err(as_io)? {
        let end = packet
            .last_in_stream()
            .then(|| packet.absgp_page() as i64 / TICKS as i64 - delay);
        if packets_to_pass > 0 {
            packets_to_pass -= 1;
        } else {
            let block = decoder.decode(&packet.data)?;
            let passed = skip.min(block.len() as i64 / 2);
            skip -= passed;
            if passed * 2 < block.len() as i64 && !visit(&block[passed as usize * 2..]) {
                return Ok(end);
            }
        }
        if end.is_some() {
            return Ok(end);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::wav::WavWriter;

    /// A tone that rises in pitch, so any shift in time shows up.
    fn sweep(samples: usize, base: f32) -> Vec<i16> {
        let mut phase = 0.0f32;
        (0..samples)
            .map(|i| {
                phase = (phase + (base + i as f32 / 2000.0) / 16000.0).fract();
                ((phase * std::f32::consts::TAU).sin() * 8000.0) as i16
            })
            .collect()
    }

    fn save(folder: &Path, track: Track, number: usize, start: i64, audio: &[i16]) {
        let name = segment::file_name(track, number, start);
        let mut wav = WavWriter::create(&folder.join(name)).unwrap();
        wav.write(audio).unwrap();
        wav.flush().unwrap();
    }

    fn likeness(a: &[i16], b: &[i16]) -> f64 {
        let dot = |x: &[i16], y: &[i16]| -> f64 {
            x.iter()
                .zip(y)
                .map(|(&p, &q)| f64::from(p) * f64::from(q))
                .sum()
        };
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    }

    #[test]
    fn keeps_both_tracks_in_time() {
        let dir = tempfile::tempdir().unwrap();
        let (mic, system) = (sweep(16_000 * 12 + 77, 200.0), sweep(16_000 * 5, 500.0));
        save(dir.path(), Track::Mic, 0, 0, &mic);
        save(dir.path(), Track::System, 0, 16_000 * 4, &system);
        let files = segment::scan(dir.path()).unwrap();
        compress(dir.path(), &files).unwrap();

        let path = dir.path().join(segment::ARCHIVE);
        assert!(!dir.path().join("audio.ogg.tmp").exists());
        assert_eq!(verify(&path).unwrap(), mic.len() as i64);
        assert_eq!(length(&path).unwrap(), mic.len() as i64);
        for from in [0usize, 100, 16_000 * 6 + 5] {
            let (left, right) = read(&path, from as i64, 16_000).unwrap();
            assert!(likeness(&left, &mic[from..from + 16_000]) > 0.95, "{from}");
            if from >= 16_000 * 4 {
                let at = from - 16_000 * 4;
                assert!(likeness(&right, &system[at..at + 16_000]) > 0.95, "{from}");
            }
        }
        let (left, _) = read(&path, mic.len() as i64 - 500, 16_000).unwrap();
        assert!(left.len() >= 500);
    }

    #[test]
    fn a_damaged_or_cut_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), Track::Mic, 0, 0, &sweep(48_000, 300.0));
        let files = segment::scan(dir.path()).unwrap();
        compress(dir.path(), &files).unwrap();
        let path = dir.path().join(segment::ARCHIVE);
        let good = fs::read(&path).unwrap();

        fs::write(&path, &good[..good.len() / 2]).unwrap();
        assert!(verify(&path).is_err());
        let mut flipped = good.clone();
        flipped[good.len() / 2] ^= 0xff;
        fs::write(&path, flipped).unwrap();
        assert!(verify(&path).is_err());
        fs::write(&path, b"not audio").unwrap();
        assert!(verify(&path).is_err());
    }

    #[test]
    fn a_long_recording_is_never_replaced_by_a_short_one() {
        let s = i64::from(SAMPLE_RATE);
        assert!(!may_replace(120 * s, 59 * s));
        assert!(may_replace(120 * s, 60 * s));
        assert!(may_replace(119 * s, s));
    }
}
