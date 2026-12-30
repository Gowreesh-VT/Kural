//! Naming people and remembering their voices, with a stand-in for the models. In these tests
//! a voice is only a loudness: `ANU` and `BALA` are two people, and `STRANGER` is a third.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kural_engine::*;

const ANU: i32 = 60;
const BALA: i32 = 120;
const STRANGER: i32 = 25;

struct Events(Mutex<Sender<Event>>);

impl Listener for Events {
    fn on_event(&self, event: Event) {
        let _ = self.0.lock().unwrap().send(event);
    }
}

/// Not real encryption, but the saved bytes differ from the plain ones.
struct Flip;

impl VoiceLock for Flip {
    fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>> {
        Some(plain.into_iter().map(|b| b ^ 0x5a).collect())
    }
    fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>> {
        self.seal(sealed)
    }
}

struct App {
    engine: Arc<Engine>,
    events: Receiver<Event>,
}

fn helper() -> String {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/fake_helper{}", std::env::consts::EXE_SUFFIX);
    let found: Option<PathBuf> = test.ancestors().map(|a| a.join(&name)).find(|p| p.exists());
    found.unwrap().to_str().unwrap().into()
}

fn open(folder: &Path) -> App {
    let (tx, events) = channel();
    let engine = Engine::open(
        folder.to_str().unwrap().into(),
        Some(Helpers {
            speech: vec![helper()],
            voices: vec![helper()],
        }),
        Some(Arc::new(Flip)),
        Arc::new(Events(Mutex::new(tx))),
    )
    .unwrap();
    let settings = Settings {
        consent_given: true,
        ..engine.settings().unwrap()
    };
    engine.save_settings(settings).unwrap();
    App { engine, events }
}

impl App {
    /// The call talks for 3.6 of every 5 seconds. The first voice changes to the second at 30 s.
    fn talk(&self, from_s: i64, first: i32, second: i32) {
        for i in 0..600i64 {
            let speaking = i % 50 < 36;
            let level = if i < 300 { first } else { second };
            let call = (0..1600i32).map(|n| {
                let noise = (n * 7919 + i as i32 * 31) % 200 - 100;
                (if speaking { noise * level } else { 0 }) as i16
            });
            let end = ((from_s * 10 + i + 1) * 100) as f64;
            self.engine.push_audio(Track::System, end, call.collect());
            self.engine.push_audio(Track::Mic, end, vec![0; 1600]);
        }
    }

    fn ready(&self) {
        loop {
            match self.events.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::MeetingReady { .. } => return,
                Event::MeetingFailed { error_code, .. } => panic!("{error_code}"),
                _ => {}
            }
        }
    }

    fn meeting(&self, first: i32, second: i32) -> String {
        let options = StartOptions {
            title: "Test".into(),
            source_app: None,
            mode: CaptureMode::App,
        };
        let id = self.engine.start_recording(options).unwrap();
        self.talk(0, first, second);
        self.engine.stop_recording().unwrap();
        self.ready();
        id
    }

    fn names(&self, meeting: &str) -> Vec<String> {
        let speakers = self.engine.speakers(meeting).unwrap();
        speakers.into_iter().map(|s| s.name).collect()
    }

    fn speaker(&self, meeting: &str, i: usize) -> Speaker {
        self.engine.speakers(meeting).unwrap().remove(i)
    }

    fn name(&self, speaker: &str, name: &str, remember: bool) -> i64 {
        let who = WhoIs::New {
            name: name.into(),
            note: None,
        };
        self.engine
            .assign_speaker(speaker, who, remember, remember)
            .unwrap()
    }

    fn remembered(&self) -> bool {
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(20)).unwrap();
            if let Event::VoiceRemembered { saved, .. } = event {
                return saved;
            }
        }
    }

    fn has_voice(&self, name: &str) -> bool {
        let people = self.engine.list_people().unwrap();
        people.iter().any(|p| p.name == name && p.has_voice)
    }
}

/// How many bytes of the folder's files hold this text.
fn on_disk(folder: &Path, text: &str) -> bool {
    ["kural.db", "kural.db-wal"].iter().any(|name| {
        let bytes = std::fs::read(folder.join(name)).unwrap_or_default();
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    })
}

#[test]
fn a_remembered_person_is_known_in_the_next_meeting_and_a_stranger_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let first = app.meeting(ANU, BALA);
    assert_eq!(app.names(&first), ["Speaker 1", "Speaker 2"]);
    let clips = app
        .engine
        .speaker_clips(&app.speaker(&first, 0).id)
        .unwrap();
    assert_eq!(clips.len(), 3);
    assert!(clips.iter().all(|c| c.end_ms - c.start_ms >= 3000));

    // Every line changes at once, and copied text too.
    app.name(&app.speaker(&first, 0).id, " Anu ", true);
    assert!(app.remembered());
    let lines = app.engine.transcript(&first, Letters::Tamil).unwrap();
    assert_eq!(lines.iter().filter(|l| l.speaker == "Anu").count(), 6);
    assert!(lines.iter().all(|l| l.speaker != "Speaker 1"));
    let text = app
        .engine
        .copy_text(&first, vec![], Letters::Tamil)
        .unwrap();
    assert!(text.starts_with("Anu: "));

    let second = app.meeting(ANU, BALA);
    assert_eq!(app.names(&second), ["Anu", "Speaker 2"]);
    let anu = app.speaker(&second, 0);
    assert_eq!(anu.source, Some(NameSource::Voice));
    assert!(anu.likeness.unwrap() > 0.9);
    // A match never adds a print. Confirming it does.
    let person_id = anu.person_id.unwrap();
    let known = WhoIs::Known {
        person_id: person_id.clone(),
    };
    app.engine
        .assign_speaker(&anu.id, known, true, true)
        .unwrap();
    assert!(app.remembered());

    let third = app.meeting(STRANGER, ANU);
    assert_eq!(
        app.names(&third),
        ["Speaker 1", "Speaker 2"],
        "BALA's place"
    );
    let fourth = app.meeting(ANU, ANU);
    assert_eq!(app.names(&fourth)[0], "Anu", "with two saved prints");

    let people = app.engine.list_people().unwrap();
    assert_eq!((people.len(), people[0].meetings), (1, 3));

    // Deleting is for good: nothing of the name or the voice stays, and the lines do.
    app.engine.delete_person(&person_id).unwrap();
    assert_eq!(app.names(&first), ["Speaker 1", "Speaker 2"]);
    assert!(app.engine.list_people().unwrap().is_empty());
    assert!(!on_disk(dir.path(), "Anu"));
    assert_eq!(app.names(&app.meeting(ANU, BALA))[0], "Speaker 1");
}

#[test]
fn all_voices_of_one_person_are_named_at_once_and_undone_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting(ANU, BALA);
    let both = vec![app.speaker(&id, 0).id, app.speaker(&id, 1).id];
    let who = |name: &str| WhoIs::New {
        name: name.into(),
        note: None,
    };
    let consent = app
        .engine
        .assign_speakers(both.clone(), who("Anu"), true, false);
    assert!(matches!(consent, Err(Error::ConsentNeeded)));
    assert!(
        app.engine
            .assign_speakers(vec![], who("Anu"), false, false)
            .is_err()
    );
    let change = app
        .engine
        .assign_speakers(both, who("Anu"), false, false)
        .unwrap();
    assert_eq!(app.names(&id), ["Anu", "Anu"]);
    assert_eq!(app.engine.list_people().unwrap().len(), 1, "one person");
    app.engine.undo(change).unwrap();
    assert_eq!(app.names(&id), ["Speaker 1", "Speaker 2"]);
    assert!(app.engine.list_people().unwrap().is_empty());
}

#[test]
fn a_voice_needs_consent_and_enough_clear_sound() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting(ANU, BALA);
    let speaker = app.speaker(&id, 0).id;
    let who = WhoIs::New {
        name: "Anu".into(),
        note: None,
    };
    let refused = app.engine.assign_speaker(&speaker, who, true, false);
    assert!(matches!(refused, Err(Error::ConsentNeeded)));
    assert!(app.engine.list_people().unwrap().is_empty());
    // Without "remember", the next meeting knows nobody.
    app.name(&speaker, "Anu", false);
    assert!(!app.has_voice("Anu"));
    assert_eq!(app.names(&app.meeting(ANU, BALA))[0], "Speaker 1");
    // Keep only two lines, which is too little.
    let lines = app.engine.transcript(&id, Letters::Tamil).unwrap();
    let own = lines.iter().filter(|l| l.speaker_id == speaker);
    let other = app.speaker(&id, 1).id;
    for line in own.skip(1) {
        app.engine.move_line(&line.id, Some(other.clone())).unwrap();
    }
    app.name(&speaker, "Anu", true);
    assert!(!app.remembered());
    assert!(!app.has_voice("Anu"));
}

#[test]
fn correcting_or_undoing_a_name_takes_back_the_saved_voice() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting(ANU, BALA);
    let speaker = app.speaker(&id, 0).id;
    let named = app.name(&speaker, "Wrong", true);
    assert!(app.remembered());
    assert!(app.has_voice("Wrong"));

    let corrected = app.name(&speaker, "Anu", true);
    assert!(app.remembered());
    assert!(app.has_voice("Anu") && !app.has_voice("Wrong"));
    // An older action can't be undone past a newer one.
    assert!(matches!(app.engine.undo(named), Err(Error::NotNow)));

    app.engine.undo(corrected).unwrap();
    assert_eq!(app.names(&id)[0], "Wrong");
    assert!(app.remembered(), "their voice is made again");
    assert!(app.has_voice("Wrong"));
    assert!(matches!(app.engine.undo(corrected), Err(Error::NotNow)));
    app.engine.undo(named).unwrap();
    assert_eq!(app.names(&id)[0], "Speaker 1");
    assert!(app.engine.list_people().unwrap().is_empty());
}

#[test]
fn merges_moves_and_undoes_speakers_and_people() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting(ANU, BALA);
    let engine = &app.engine;
    let (one, two) = (app.speaker(&id, 0).id, app.speaker(&id, 1).id);

    let merged = engine.merge_speakers(&two, &one).unwrap();
    assert_eq!(app.names(&id), ["Speaker 1"]);
    engine.undo(merged).unwrap();
    assert_eq!(app.names(&id), ["Speaker 1", "Speaker 2"]);

    let line = engine.transcript(&id, Letters::Tamil).unwrap().remove(0).id;
    let moved = engine.move_line(&line, None).unwrap();
    assert_eq!(app.names(&id), ["Speaker 3", "Speaker 1", "Speaker 2"]);
    engine.undo(moved).unwrap();
    assert_eq!(app.names(&id).len(), 2);
    assert!(matches!(
        engine.merge_speakers(&one, &one),
        Err(Error::NotNow)
    ));

    // Two people with one name, told apart by a note, who turn out to be one.
    app.name(&one, "Priya", true);
    assert!(app.remembered());
    app.name(&two, "Priya", false);
    let people = engine.list_people().unwrap();
    assert_eq!(people.len(), 2);
    let without = people.iter().find(|p| !p.has_voice).unwrap().id.clone();
    let with = people.iter().find(|p| p.has_voice).unwrap().id.clone();
    engine
        .rename_person(&without, "Priya", Some("college".into()))
        .unwrap();
    assert_eq!(app.names(&id), ["Priya", "Priya (college)"]);
    let merged = engine.merge_people(&with, &without).unwrap();
    assert_eq!(app.names(&id), ["Priya (college)", "Priya (college)"]);
    let people = engine.list_people().unwrap();
    assert!(people.len() == 1 && people[0].has_voice);
    engine.undo(merged).unwrap();
    assert_eq!(app.names(&id), ["Priya", "Priya (college)"]);

    // A deleted voice can't come back through an undo.
    let renamed = engine.rename_person(&with, "P", None).unwrap();
    engine.delete_voice(&with).unwrap();
    assert!(matches!(engine.undo(renamed), Err(Error::NotNow)));
    assert!(!app.has_voice("P"));
    assert!(matches!(
        engine.rename_person(&with, "  ", None),
        Err(Error::BadName)
    ));
}

#[test]
fn names_merges_and_moved_lines_stay_after_adding_to_a_meeting() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting(ANU, BALA);
    let engine = &app.engine;
    let (one, two) = (app.speaker(&id, 0).id, app.speaker(&id, 1).id);
    app.name(&one, "Anu", true);
    assert!(app.remembered());
    let line = engine.transcript(&id, Letters::Tamil).unwrap().remove(1);
    engine.move_line(&line.id, Some(two)).unwrap();
    assert!(app.remembered(), "made again without that line");

    engine.resume_recording(id.clone()).unwrap();
    app.talk(100, ANU, BALA);
    engine.stop_recording().unwrap();
    app.ready();
    let lines = engine.transcript(&id, Letters::Tamil).unwrap();
    assert_eq!(lines.len(), 24);
    assert_eq!(app.names(&id), ["Anu", "Speaker 2"]);
    assert_eq!(lines[0].speaker, "Anu");
    assert_eq!(
        (lines[1].start_ms, &*lines[1].speaker),
        (line.start_ms, "Speaker 2")
    );
    assert_eq!(lines[12].speaker, "Anu", "in the new part too");

    // The print still belongs to that speaker, so a correction removes it (NAM-9).
    app.name(&app.speaker(&id, 0).id, "Someone", false);
    assert!(!app.has_voice("Anu"));

    let (one, two) = (app.speaker(&id, 0).id, app.speaker(&id, 1).id);
    engine.merge_speakers(&two, &one).unwrap();
    engine.resume_recording(id.clone()).unwrap();
    app.talk(200, ANU, BALA);
    engine.stop_recording().unwrap();
    app.ready();
    assert_eq!(app.names(&id), ["Someone"]);
}

#[test]
fn the_users_own_voice_is_known_when_people_share_a_microphone() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let sound = |level: i32| -> Vec<i16> {
        (0..160_000i32)
            .map(|n| (((n * 7919) % 200 - 100) * level) as i16)
            .collect()
    };
    let silent = app.engine.save_my_voice(sound(0));
    assert!(matches!(silent, Err(Error::UnclearVoice)));
    app.engine.save_my_voice(sound(ANU)).unwrap();
    app.engine.save_my_voice(sound(ANU)).unwrap();
    let people = app.engine.list_people().unwrap();
    assert!(people.len() == 1 && people[0].is_you && people[0].has_voice);

    // On a call the user is on the mic, so nobody on the other side is "You".
    assert_eq!(app.names(&app.meeting(ANU, BALA))[0], "Speaker 1");

    let options = StartOptions {
        title: "Room".into(),
        source_app: None,
        mode: CaptureMode::MicOnly,
    };
    let id = app.engine.start_recording(options).unwrap();
    for i in 0..600i64 {
        let level = if i % 50 >= 36 {
            0
        } else if i < 300 {
            ANU
        } else {
            BALA
        };
        let audio = sound(level)[..1600].to_vec();
        app.engine
            .push_audio(Track::Mic, ((i + 1) * 100) as f64, audio);
    }
    app.engine.stop_recording().unwrap();
    app.ready();
    assert_eq!(app.names(&id), ["You", "Speaker 2"]);
}
