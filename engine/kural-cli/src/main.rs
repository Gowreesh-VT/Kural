//! Runs the engine on sound files, without an app. For tests and evaluation.
//!
//! usage: kural-cli <mic.wav> <system.wav> <new folder> <out.json>
//! Set KURAL_LIVE to let the work that is done during a call finish before the call ends.
//! Set KURAL_REMEMBER to a number to name that many speakers, those who talked most, and
//! remember their voices. A second run in the same folder should then recognise them. The
//! voices aren't encrypted here, so delete the folder afterwards.
//! Set KURAL_SPEECH and KURAL_VOICES to the helper commands, with spaces between the parts.
//!
//! It prints times only. The transcript goes to out.json, so keep that file private.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kural_engine::*;
use serde_json::json;

struct Events(Mutex<Sender<Event>>);

impl Listener for Events {
    fn on_event(&self, event: Event) {
        let _ = self.0.lock().unwrap().send(event);
    }
}

struct NoLock;

impl VoiceLock for NoLock {
    fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>> {
        Some(plain)
    }
    fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>> {
        Some(sealed)
    }
}

fn samples(path: &str) -> std::io::Result<Vec<i16>> {
    let bytes = std::fs::read(path)?;
    let data = bytes
        .windows(4)
        .position(|w| w == b"data")
        .ok_or_else(|| std::io::Error::other(format!("{path} isn't a WAV file")))?;
    Ok(bytes[data + 8..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [mic, system, folder, out] = arguments.as_slice() else {
        return Err("usage: kural-cli <mic.wav> <system.wav> <new folder> <out.json>".into());
    };
    let command = |name: &str| -> std::result::Result<Vec<String>, std::env::VarError> {
        Ok(std::env::var(name)?.split(' ').map(str::to_owned).collect())
    };
    let helpers = Helpers {
        speech: command("KURAL_SPEECH")?,
        voices: command("KURAL_VOICES")?,
    };
    let (tx, events) = channel();
    let engine = Engine::open(
        folder.clone(),
        Some(helpers),
        Some(Arc::new(NoLock)),
        Arc::new(Events(Mutex::new(tx))),
    )?;
    engine.save_settings(Settings {
        consent_given: true,
        max_hours: 4,
        ..engine.settings()?
    })?;
    let id = engine.start_recording(StartOptions {
        title: "File".into(),
        source_app: None,
        mode: CaptureMode::App,
    })?;
    for (track, path) in [(Track::Mic, mic), (Track::System, system)] {
        for (i, block) in samples(path)?.chunks(1600).enumerate() {
            let end_ms = i as f64 * 100.0 + block.len() as f64 / 16.0;
            engine.push_audio(track, end_ms, block.to_vec());
        }
    }
    // In a real call, most of the work is done by the time it ends. Wait for that here.
    if std::env::var_os("KURAL_LIVE").is_some() {
        let work = std::path::Path::new(folder).join(format!("meetings/{id}/work"));
        let names = || -> Vec<_> {
            let files = std::fs::read_dir(&work).into_iter().flatten().flatten();
            files.map(|f| f.file_name()).collect()
        };
        let (mut last, mut since) = (names(), Instant::now());
        while since.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(200));
            let now = names();
            if now != last {
                (last, since) = (now, Instant::now());
            }
        }
    }
    let start = Instant::now();
    let meeting = engine.stop_recording()?;
    loop {
        match events.recv_timeout(Duration::from_secs(3600))? {
            Event::MeetingReady { .. } => break,
            Event::MeetingFailed { error_code, .. } => return Err(error_code.into()),
            _ => {}
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    let lines = engine.transcript(&id, Letters::Tamil)?;
    println!(
        "{:.0} s of sound, {} lines, ready in {seconds:.1} s",
        meeting.duration_ms as f64 / 1000.0,
        lines.len()
    );
    let mut speakers = engine.speakers(&id)?;
    speakers.sort_by_key(|s| -s.talked_ms);
    for s in &speakers {
        println!(
            "{}: {} s, likeness {:?}, suggestions {:?}",
            s.name,
            s.talked_ms / 1000,
            s.likeness,
            s.suggestions.iter().map(|x| x.likeness).collect::<Vec<_>>()
        );
    }
    if let Ok(count) = std::env::var("KURAL_REMEMBER") {
        let others = speakers.iter().filter(|s| !s.is_you).take(count.parse()?);
        for (i, speaker) in others.enumerate() {
            let who = WhoIs::New {
                name: format!("Person {}", i + 1),
                note: None,
            };
            let from = Instant::now();
            engine.assign_speaker(&speaker.id, who, true, true)?;
            let saved = loop {
                if let Event::VoiceRemembered { saved, .. } =
                    events.recv_timeout(Duration::from_secs(120))?
                {
                    break saved;
                }
            };
            println!(
                "Person {} was {}: saved {saved} in {:.1} s",
                i + 1,
                speaker.label,
                from.elapsed().as_secs_f64()
            );
        }
    }
    let lines: Vec<_> = lines
        .iter()
        .map(|l| {
            json!({ "start_ms": l.start_ms, "end_ms": l.end_ms, "speaker": l.speaker,
                    "text": l.text, "failed": l.failed, "overlap": l.overlap })
        })
        .collect();
    std::fs::write(
        out,
        json!({ "seconds": seconds, "lines": lines }).to_string(),
    )?;
    Ok(())
}
