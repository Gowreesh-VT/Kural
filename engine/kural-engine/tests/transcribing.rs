//! From sound to transcript, with a stand-in for the models.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kural_engine::*;

struct Events(Mutex<Sender<Event>>);

impl Listener for Events {
    fn on_event(&self, event: Event) {
        let _ = self.0.lock().unwrap().send(event);
    }
}

fn helper() -> String {
    // target/debug/build/…/transcribing-1a2b is beside or below target/debug/examples.
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/fake_helper{}", std::env::consts::EXE_SUFFIX);
    let found: Option<PathBuf> = test.ancestors().map(|a| a.join(&name)).find(|p| p.exists());
    found
        .expect("cargo builds examples with tests")
        .to_str()
        .unwrap()
        .into()
}

fn open(folder: &Path, speech: &[&str]) -> (Arc<Engine>, Receiver<Event>) {
    let (tx, rx) = channel();
    let mut command = vec![helper()];
    command.extend(speech.iter().map(|s| s.to_string()));
    let helpers = Helpers {
        speech: command,
        voices: vec![helper()],
    };
    let engine = Engine::open(
        folder.to_str().unwrap().into(),
        Some(helpers),
        None,
        Arc::new(Events(Mutex::new(tx))),
    )
    .unwrap();
    let settings = Settings {
        consent_given: true,
        ..engine.settings().unwrap()
    };
    engine.save_settings(settings).unwrap();
    (engine, rx)
}

/// Talking for 3 of every 4 seconds: the call first, then the mic, in turns.
fn talk(engine: &Engine, from_s: i64, to_s: i64) {
    for i in from_s * 10..to_s * 10 {
        for (t, track) in [Track::System, Track::Mic].into_iter().enumerate() {
            let second = i / 10;
            let speaking = second % 4 != 3 && (second / 4) % 2 == t as i64;
            let audio = (0..1600i32).map(|n| {
                let noise = (n * 7919 + i as i32 * 31) % 200 - 100;
                (if speaking { noise * 60 } else { noise / 50 }) as i16
            });
            engine.push_audio(track, ((i + 1) * 100) as f64, audio.collect());
        }
    }
}

fn start(engine: &Engine) -> String {
    engine
        .start_recording(StartOptions {
            title: "Test".into(),
            source_app: None,
            mode: CaptureMode::App,
        })
        .unwrap()
}

fn outcome(events: &Receiver<Event>) -> std::result::Result<(), String> {
    loop {
        match events.recv_timeout(Duration::from_secs(120)).unwrap() {
            Event::MeetingReady { .. } => return Ok(()),
            Event::MeetingFailed { error_code, .. } => return Err(error_code),
            _ => {}
        }
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(120);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn makes_a_transcript_with_speakers_in_both_letters() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), &[]);
    let id = start(&engine);
    talk(&engine, 0, 60);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();

    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    assert_eq!(lines.len(), 15);
    let speakers: Vec<&str> = lines.iter().map(|l| l.speaker.as_str()).collect();
    assert_eq!(speakers[..4], ["Speaker 1", "You", "Speaker 1", "You"]);
    assert_eq!(speakers[14], "Speaker 2");
    assert_eq!(lines[1].text, "நான் பேசறேன் 3");
    assert!((lines[1].start_ms - 4000).abs() < 200);

    let shown = engine.transcript(&id, Letters::Tanglish).unwrap();
    assert_eq!(shown[1].text, "naan pesaren 3");
    assert_eq!(
        engine
            .copy_text(
                &id,
                vec![lines[0].id.clone(), lines[1].id.clone()],
                Letters::Tanglish
            )
            .unwrap(),
        "Speaker 1: naan pesaren 3\nYou: naan pesaren 3"
    );

    // Then the originals make way for the checked archive, and playback still works.
    let folder = dir.path().join(format!("meetings/{id}/segment-0"));
    wait("originals removed", || {
        !folder.join("mic-0000-000000000.wav").exists()
    });
    assert!(folder.join("audio.ogg").exists());
    assert!(!dir.path().join(format!("meetings/{id}/work")).exists());
    let sound = engine.read_sound(&id, 4000, 2000).unwrap();
    assert!(sound.mic.iter().any(|s| s.abs() > 2000));

    // Adding to the meeting keeps the first part and its speakers.
    engine.resume_recording(id.clone()).unwrap();
    talk(&engine, 100, 120);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
    let longer = engine.transcript(&id, Letters::Tamil).unwrap();
    assert_eq!(longer.len(), 20);
    assert_eq!(longer[1].text, lines[1].text);
    assert_eq!(engine.meeting(&id).unwrap().duration_ms, 80_000);
}

#[test]
fn a_crash_of_the_helper_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("crashed");
    let (engine, events) = open(dir.path(), &["--crash-once", marker.to_str().unwrap()]);
    let id = start(&engine);
    talk(&engine, 0, 20);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
    assert!(marker.exists());
    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    assert_eq!(lines.len(), 5);
    assert!(lines.iter().all(|l| !l.failed));
}

#[test]
fn a_broken_helper_stops_processing_but_not_recording() {
    let dir = tempfile::tempdir().unwrap();
    let id = {
        let (engine, events) = open(dir.path(), &["--always-crash"]);
        let id = start(&engine);
        talk(&engine, 0, 20);
        assert_eq!(engine.stop_recording().unwrap().duration_ms, 20_000);
        assert_eq!(outcome(&events), Err("helper_stopped".into()));
        assert!(engine.transcript(&id, Letters::Tamil).unwrap().is_empty());
        id
    };
    // With a working helper, the user tries again.
    let (engine, events) = open_again(dir.path(), &[]);
    engine.retry_meeting(id.clone()).unwrap();
    outcome(&events).unwrap();
    assert_eq!(engine.transcript(&id, Letters::Tamil).unwrap().len(), 5);
}

/// The old engine's thread may need a moment to let go of the folder.
fn open_again(folder: &Path, speech: &[&str]) -> (Arc<Engine>, Receiver<Event>) {
    wait("folder is free", || {
        std::fs::File::open(folder.join("kural.lock"))
            .unwrap()
            .try_lock()
            .is_ok()
    });
    open(folder, speech)
}

#[test]
fn nonsense_is_tried_in_halves_and_never_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), &["--nonsense"]);
    let id = start(&engine);
    // One stretch of 10 seconds without a pause.
    for i in 0..120i64 {
        let level = if (10..110).contains(&i) { 60 } else { 0 };
        let audio = (0..1600i32).map(|n| (((n * 7919 + i as i32) % 200 - 100) * level) as i16);
        engine.push_audio(Track::System, ((i + 1) * 100) as f64, audio.collect());
        engine.push_audio(Track::Mic, ((i + 1) * 100) as f64, vec![0; 1600]);
    }
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    assert!(lines.len() >= 3, "{}", lines.len());
    assert!(lines.iter().all(|l| l.failed == l.text.is_empty()));
}

#[test]
fn transcribes_during_the_call_and_finishes_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let id = {
        let (engine, _events) = open(dir.path(), &[]);
        let id = start(&engine);
        talk(&engine, 0, 60);
        let work = dir.path().join(format!("meetings/{id}/work"));
        // The small files come and go while the call is still on.
        wait("a chunk was made", || work.exists());
        wait("chunks were transcribed", || {
            std::fs::read_dir(&work).unwrap().count() == 0
        });
        assert_eq!(engine.meeting(&id).unwrap().state, MeetingState::Recording);
        id
        // Quits here, mid-call.
    };
    let (engine, events) = open_again(dir.path(), &[]);
    outcome(&events).unwrap();
    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    assert_eq!(lines.len(), 15, "nothing lost, nothing twice");
}

#[test]
fn finds_voices_during_the_call_and_knows_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), &[]);
    let id = start(&engine);
    talk(&engine, 0, 400);
    let work = dir.path().join(format!("meetings/{id}/work"));
    let blocks = || {
        let names = std::fs::read_dir(&work).into_iter().flatten().flatten();
        names
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .count()
    };
    wait("two blocks were heard during the call", || blocks() == 2);
    assert_eq!(engine.meeting(&id).unwrap().state, MeetingState::Recording);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
    // The stand-in hears a second voice from 30 seconds into each block.
    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    let at = |second: i64| {
        let near = |l: &&Line| l.speaker != "You" && l.start_ms / 1000 >= second;
        lines.iter().find(near).unwrap().speaker.as_str()
    };
    assert_eq!(
        [at(8), at(40), at(128), at(160), at(248), at(280)],
        [
            "Speaker 1",
            "Speaker 2",
            "Speaker 1",
            "Speaker 2",
            "Speaker 1",
            "Speaker 2",
        ]
    );
    // Voice features don't outlive the work.
    assert!(!work.exists());
}

#[test]
fn waits_with_the_transcript_while_the_computer_is_struggling() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), &[]);
    engine.go_easy(true);
    start(&engine);
    talk(&engine, 0, 60);
    let pieces = || {
        let facts: serde_json::Value =
            serde_json::from_str(&engine.diagnostics().unwrap()).unwrap();
        facts["chunks"].as_object().unwrap().len()
    };
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(pieces(), 0);
    engine.go_easy(false);
    wait("catches up", || pieces() > 0);
    // Once the call is over, nothing waits.
    engine.go_easy(true);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
}

#[test]
fn a_leftover_file_does_not_stop_a_meeting_from_finishing() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), &[]);
    let id = start(&engine);
    // Kural closed in the middle of finding voices, the last time.
    let work = dir.path().join(format!("meetings/{id}/work"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("voices.wav"), b"half").unwrap();
    talk(&engine, 0, 20);
    engine.stop_recording().unwrap();
    outcome(&events).unwrap();
}
