//! Turns speech into text with Indic-Transcribe Flex. Does the same as the Mac's helper.

mod check;
mod flex;
mod frontend;
mod prepare;
mod remember;

use std::path::Path;

use serde_json::{Value, json};

use check::{has_sound, looks_invented};
use flex::Flex;

pub const RATE: usize = 16_000;
/// The model takes 30 seconds at most.
const LONGEST: usize = 30 * RATE;

/// What the model heard, and how sure it was of each word, from 0 to 1.
pub type Heard = (String, Vec<f32>);

/// Reads the plain WAV files Kural writes: 16 kHz, mono, 16-bit.
fn read_wav(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut rest = &bytes[12..];
    let mut right_format = false;
    loop {
        let (name, size) = (rest.get(..4)?, rest.get(4..8)?);
        let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
        let body = rest.get(8..8 + size)?;
        if name == b"fmt " {
            right_format =
                body.get(..8)? == [1, 0, 1, 0, 0x80, 0x3e, 0, 0] && body.get(14..16)? == [16, 0];
        } else if name == b"data" {
            let samples = body.as_chunks::<2>().0.iter();
            return (right_format && size > 0).then(|| {
                samples
                    .map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0)
                    .collect()
            });
        }
        rest = rest.get(8 + size + size % 2..)?;
    }
}

/// Answers one line. `transcribe` is passed in, so this can be tested without a model.
pub fn answer(line: &str, transcribe: impl FnOnce(&[f32]) -> Result<Heard, &'static str>) -> Value {
    let request: Value = serde_json::from_str(line).unwrap_or_default();
    let id = &request["id"];
    let reply = || -> Result<Value, &'static str> {
        let op = request["op"].as_str().filter(|_| id.is_string());
        if op.ok_or("bad_request")? != "transcribe" {
            return Err("unknown_op");
        }
        if !matches!(request["lang"].as_str(), None | Some("ta" | "ta-en")) {
            return Err("bad_request");
        }
        let path = request["path"].as_str().ok_or("bad_request")?;
        let bytes = std::fs::read(path).map_err(|_| "bad_audio")?;
        let samples = read_wav(&bytes).ok_or("bad_audio")?;
        if samples.len() > LONGEST {
            return Err("too_long");
        }
        if !has_sound(&samples) {
            return Err("no_speech");
        }
        let (text, sure) = transcribe(&samples)?;
        let text = text.trim();
        if text.is_empty() {
            return Err("no_speech");
        }
        let seconds = samples.len() as f64 / RATE as f64;
        if looks_invented(text, seconds) {
            return Err("invented_text");
        }
        let end_ms = (seconds * 1000.0) as i64;
        Ok(json!([{ "start_ms": 0, "end_ms": end_ms, "text": text, "sure": sure }]))
    };
    match reply() {
        Ok(segments) => json!({ "id": id, "ok": true, "segments": segments }),
        Err(code) => json!({ "id": id, "ok": false, "error": code }),
    }
}

/// Gets a new download ready. Takes a few seconds, once.
pub fn prepare(from: &str, to: &str) {
    let ready = std::fs::create_dir_all(to).and_then(|()| {
        let (from, to) = (Path::new(from), Path::new(to));
        prepare::rewrite(&from.join("encoder.onnx"), &to.join("encoder.onnx"))?;
        let whole = to.join("whole.onnx");
        prepare::rewrite(&from.join("decoder.onnx"), &whole)?;
        remember::split(&whole, &to.join("cross.onnx"), &to.join("decoder.onnx"))?;
        std::fs::remove_file(whole)?;
        std::fs::copy(from.join(flex::PIECES), to.join(flex::PIECES)).map(drop)
    });
    if let Err(error) = ready {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

pub fn run(folder: &str) {
    let Ok(mut flex) = Flex::open(Path::new(folder)) else {
        crate::not_ready();
    };
    crate::say(
        &json!({ "ready": true, "protocol": 1, "engine": "indic-transcribe-flex-onnx-int8", "words": false }),
    );
    crate::serve(|line| answer(line, |samples| flex.transcribe(samples)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
        let size = samples.len() as u32 * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 2).to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data");
        bytes.extend(size.to_le_bytes());
        bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        bytes
    }

    fn tone() -> Vec<i16> {
        let wave = |i: i32| (3000.0 * (f64::from(i) / 10.0).sin()) as i16;
        (0..32_000).map(wave).collect()
    }

    fn ask(wav: &[u8], op: &str, text: &str) -> Value {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), wav).unwrap();
        let line = json!({ "id": "c1", "op": op, "path": file.path(), "lang": "ta-en" });
        answer(&line.to_string(), |_| {
            Ok((text.to_owned(), vec![0.5, 0.25]))
        })
    }

    #[test]
    fn answers_a_good_request() {
        let reply = ask(&wav(&tone(), 16_000), "transcribe", " சரி okay ");
        assert_eq!(
            reply,
            json!({ "id": "c1", "ok": true, "segments":
                [{ "start_ms": 0, "end_ms": 2000, "text": "சரி okay", "sure": [0.5, 0.25] }] })
        );
    }

    #[test]
    fn refuses_what_it_cannot_use() {
        let error = |wav: &[u8], op: &str, text: &str| ask(wav, op, text)["error"].clone();
        let good = wav(&tone(), 16_000);
        let again = "ம் ".repeat(20);
        assert_eq!(
            error(&wav(&[0; 32_000], 16_000), "transcribe", "a"),
            "no_speech"
        );
        assert_eq!(
            error(&wav(&[900; 31 * RATE], 16_000), "transcribe", "a"),
            "too_long"
        );
        assert_eq!(error(&wav(&tone(), 48_000), "transcribe", "a"), "bad_audio");
        assert_eq!(error(&good, "summarise", "a"), "unknown_op");
        assert_eq!(error(&good, "transcribe", " "), "no_speech");
        assert_eq!(error(&good, "transcribe", &again), "invented_text");
        for size in [0, 11, 20, 43, 44, 1000] {
            assert_eq!(
                error(&good[..size], "transcribe", "a"),
                "bad_audio",
                "{size}"
            );
        }
        assert_eq!(answer("{", |_| Err("never"))["error"], "bad_request");
    }
}
