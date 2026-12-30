//! The engine from the outside, as an app uses it. All sound here is made up.

use std::path::Path;
use std::process::{Command, Stdio};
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

fn open(folder: &Path) -> (Arc<Engine>, Receiver<Event>) {
    let (tx, rx) = channel();
    let engine = Engine::open(
        folder.to_str().unwrap().into(),
        None,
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

fn options() -> StartOptions {
    StartOptions {
        title: "Test".into(),
        source_app: Some("test.app".into()),
        mode: CaptureMode::App,
    }
}

/// Sends 100 ms blocks: a low tone from the mic, a higher one from the call.
fn send(engine: &Engine, from_s: f64, to_s: f64) {
    let blocks = ((to_s - from_s) * 10.0).round() as usize;
    for i in 0..blocks {
        let end_ms = from_s * 1000.0 + (i + 1) as f64 * 100.0;
        for (track, step) in [(Track::Mic, 0.1f32), (Track::System, 0.3)] {
            let tone = (0..1600).map(|n| ((n as f32 * step).sin() * 9000.0) as i16);
            engine.push_audio(track, end_ms, tone.collect());
        }
    }
}

fn wait_ready(events: &Receiver<Event>) {
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::MeetingReady { .. } => return,
            Event::MeetingFailed { error_code, .. } => panic!("{error_code}"),
            _ => {}
        }
    }
    panic!("never ready");
}

/// Compression comes after the meeting is ready.
fn wait_for(path: &Path) {
    let until = Instant::now() + Duration::from_secs(120);
    while !path.exists() {
        assert!(Instant::now() < until, "{} never came", path.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn loud(sound: &[i16]) -> bool {
    sound.iter().any(|s| s.unsigned_abs() > 4000)
}

#[test]
fn records_pauses_resumes_and_plays_back() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path());
    let id = engine.start_recording(options()).unwrap();
    assert!(matches!(
        engine.start_recording(options()),
        Err(Error::AlreadyRecording)
    ));
    send(&engine, 100.0, 140.0);
    // Listening while recording must not touch the files being written.
    while engine.read_sound(&id, 0, 1000).unwrap().mic.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.pause_recording().unwrap();
    send(&engine, 140.0, 150.0); // ignored
    assert!(matches!(engine.pause_recording(), Err(Error::NotNow)));
    engine.resume_recording(id.clone()).unwrap();
    send(&engine, 500.0, 505.0);
    engine.track_interrupted(Track::Mic, "device".into());
    send(&engine, 507.0, 520.0);
    let meeting = engine.stop_recording().unwrap();
    assert_eq!(meeting.duration_ms, 60_000);
    wait_ready(&events);

    // Adding to a finished meeting.
    engine.resume_recording(id.clone()).unwrap();
    send(&engine, 900.0, 905.0);
    engine.stop_recording().unwrap();
    wait_ready(&events);
    let meeting = engine.meeting(&id).unwrap();
    assert_eq!(meeting.duration_ms, 65_000);
    assert_eq!(meeting.state, MeetingState::Ready);
    for part in 0..3 {
        let folder = dir.path().join(format!("meetings/{id}/segment-{part}"));
        wait_for(&folder.join("audio.ogg"));
        // With no transcript yet, the originals stay.
        assert!(folder.join("mic-0000-000000000.wav").exists());
    }

    // The gap is on the meeting's timeline, after the first 40 seconds.
    let gap = Gap {
        track: Track::Mic,
        reason: "device".into(),
        start_ms: 45_000,
        end_ms: 47_000,
    };
    assert_eq!(engine.gaps(&id).unwrap(), [gap]);

    // Playback across the join, and past the end.
    let sound = engine.read_sound(&id, 35_000, 10_000).unwrap();
    assert_eq!(sound.mic.len(), 160_000);
    assert!(loud(&sound.mic[..1600]) && loud(&sound.system[158_000..]));
    let sound = engine.read_sound(&id, 64_000, 10_000).unwrap();
    assert_eq!(sound.mic.len(), 16_000);
}

#[test]
fn asks_for_consent_first_and_checks_settings() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open(
        dir.path().to_str().unwrap().into(),
        None,
        None,
        Arc::new(Events(Mutex::new(channel().0))),
    )
    .unwrap();
    assert!(matches!(
        engine.start_recording(options()),
        Err(Error::ConsentNeeded)
    ));
    let settings = Settings {
        max_hours: 9,
        ..engine.settings().unwrap()
    };
    assert!(matches!(
        engine.save_settings(settings),
        Err(Error::BadSetting)
    ));
}

#[test]
fn only_one_engine_can_use_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (_engine, _events) = open(dir.path());
    let second = Engine::open(
        dir.path().to_str().unwrap().into(),
        None,
        None,
        Arc::new(Events(Mutex::new(channel().0))),
    );
    assert!(matches!(second, Err(Error::AlreadyOpen)));
}

#[test]
fn only_short_recordings_can_be_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path());
    for (seconds, allowed) in [(5.0, true), (12.0, false)] {
        let id = engine.start_recording(options()).unwrap();
        send(&engine, 0.0, seconds);
        assert!(engine.discard_short_recording(id.clone()).is_err());
        engine.stop_recording().unwrap();
        wait_ready(&events);
        assert_eq!(engine.discard_short_recording(id.clone()).is_ok(), allowed);
        let folder = dir.path().join("meetings").join(&id);
        assert_eq!(folder.exists(), !allowed);
    }
}

/// Not a test of its own: the process that the next test kills.
#[test]
fn recorder_to_be_killed() {
    let Ok(folder) = std::env::var("KURAL_TEST_FOLDER") else {
        return;
    };
    let (engine, _events) = open(Path::new(&folder));
    engine.start_recording(options()).unwrap();
    let start = Instant::now();
    for i in 0..600 {
        send(&engine, i as f64 / 10.0, (i + 1) as f64 / 10.0);
        let next = start + Duration::from_millis(100 * (i + 1));
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}

#[test]
fn a_force_quit_loses_under_five_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["recorder_to_be_killed", "--exact"])
        .env("KURAL_TEST_FOLDER", dir.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let meetings = dir.path().join("meetings");
    while std::fs::read_dir(&meetings).map_or(0, Iterator::count) == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(8));
    child.kill().unwrap(); // SIGKILL, as "Force Quit" does
    let recorded = start.elapsed().as_millis() as i64;
    child.wait().unwrap();

    let (engine, events) = open(dir.path());
    let meeting = engine.list_meetings().unwrap().remove(0);
    assert_eq!(meeting.state, MeetingState::Failed);
    assert_eq!(meeting.error_code.as_deref(), Some("interrupted"));
    let lost = recorded - meeting.duration_ms;
    println!("recorded {recorded} ms, lost {lost} ms");
    assert!(lost < 5000);

    engine.retry_meeting(meeting.id.clone()).unwrap();
    wait_ready(&events);
    let kept = engine.meeting(&meeting.id).unwrap();
    assert_eq!(kept.duration_ms, meeting.duration_ms);
    let sound = engine.read_sound(&meeting.id, 1000, 2000).unwrap();
    assert!(loud(&sound.mic) && loud(&sound.system));
}

/// Two hours, with the mic's clock running fast and a 6-minute dropout. Each track has a click
/// every 10 minutes at the same real moment, and the clicks must stay within 100 ms.
/// Needs about 1 GB of free disk: `cargo test --release -- --ignored two_hours`
#[test]
#[ignore = "slow"]
fn two_hours_stay_in_step() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path());
    let settings = Settings {
        max_hours: 3,
        ..engine.settings().unwrap()
    };
    engine.save_settings(settings).unwrap();
    let id = engine.start_recording(options()).unwrap();
    let click_every = 600.0;
    let start = Instant::now();
    // A block holds 1600 samples, but a fast clock takes a little less real time to fill it.
    for (track, block_ms) in [(Track::Mic, 100.0 * (1.0 - 50e-6)), (Track::System, 100.0)] {
        let mut clock = 0.0;
        while clock < 7_200_000.0 {
            let end = clock + block_ms;
            let lost = track == Track::Mic && (3_000_000.0..3_360_000.0).contains(&clock);
            if lost {
                engine.track_interrupted(track, "device".into());
            } else {
                let block = (0..1600)
                    .map(|n| {
                        let at = (clock + block_ms * f64::from(n) / 1600.0) / 1000.0 % click_every;
                        if (300.0..300.05).contains(&at) {
                            12_000
                        } else {
                            n as i16 % 7
                        }
                    })
                    .collect();
                engine.push_audio(track, end, block);
            }
            clock = end;
        }
    }
    let meeting = engine.stop_recording().unwrap();
    println!("saved after {:?}", start.elapsed());
    assert!((meeting.duration_ms - 7_200_000).abs() < 200);
    wait_ready(&events);
    let archive = dir
        .path()
        .join(format!("meetings/{id}/segment-0/audio.ogg"));
    wait_for(&archive);
    println!("compressed after {:?}", start.elapsed());
    println!(
        "archive {} MB",
        archive.metadata().unwrap().len() / 1_000_000
    );
    let first = |sound: &[i16]| {
        sound
            .iter()
            .position(|s| s.abs() > 6000)
            .map(|i| i as i64 / 16)
    };
    // The sixth click falls inside the dropout.
    for click in (0..12).filter(|&c| c != 5) {
        let sound = engine
            .read_sound(&id, click * 600_000 + 299_000, 3000)
            .unwrap();
        let (mic, system) = (first(&sound.mic), first(&sound.system));
        println!("{} min: mic {mic:?} ms, call {system:?} ms", click * 10 + 5);
        assert!((system.unwrap() - 1000).abs() < 30);
        assert!((mic.unwrap() - system.unwrap()).abs() < 100);
    }
}
