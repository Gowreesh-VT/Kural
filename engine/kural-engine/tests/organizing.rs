//! Stars, folders, tags, notes and invited people, with a stand-in for the models.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kural_engine::*;

struct Events(Mutex<Sender<Event>>);

impl Listener for Events {
    fn on_event(&self, event: Event) {
        let _ = self.0.lock().unwrap().send(event);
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
    let helpers = Helpers {
        speech: vec![helper()],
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
    App { engine, events }
}

impl App {
    fn start(&self, title: &str) -> String {
        let options = StartOptions {
            title: title.into(),
            source_app: None,
            mode: CaptureMode::App,
        };
        self.engine.start_recording(options).unwrap()
    }

    /// Tenths of a second. One voice, with a pause every 5 seconds.
    fn talk(&self, tenths: std::ops::Range<i64>) {
        for i in tenths {
            let call = (0..1600i32).map(|n| {
                let noise = (n * 7919 + i as i32 * 31) % 200 - 100;
                (if i % 50 < 36 { noise * 60 } else { 0 }) as i16
            });
            let end = ((i + 1) * 100) as f64;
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

    /// Twenty seconds of one voice: four lines.
    fn meeting(&self, title: &str) -> String {
        let id = self.start(title);
        self.talk(0..200);
        self.engine.stop_recording().unwrap();
        self.ready();
        id
    }

    fn lines(&self, meeting: &str) -> Vec<Line> {
        self.engine.transcript(meeting, Letters::Tamil).unwrap()
    }

    fn stars(&self, meeting: Option<&str>) -> Vec<Moment> {
        let meeting = meeting.map(str::to_owned);
        self.engine.moments(meeting, Letters::Tamil).unwrap()
    }

    fn found(&self, query: &str) -> Vec<Hit> {
        self.engine.search(query, Letters::Tamil).unwrap()
    }
}

#[test]
fn a_star_set_during_a_call_finds_what_was_just_said() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    assert!(matches!(app.engine.star_now(), Err(Error::NotRecording)));
    let id = app.start("Call");
    app.talk(0..80);
    // The sound is on its way to the disk.
    std::thread::sleep(Duration::from_millis(500));
    app.engine.star_now().unwrap();
    app.talk(80..200);
    app.engine.stop_recording().unwrap();
    app.ready();

    let star = app.stars(None).remove(0);
    // Pressed 8 seconds in, a little after hearing it.
    assert!((4500..=6500).contains(&star.at_ms), "{}", star.at_ms);
    let line = app.lines(&id).remove(1);
    assert_eq!(star.line_id.as_ref(), Some(&line.id));
    assert_eq!(
        (star.meeting_id.as_str(), star.title.as_str(), star.text),
        (id.as_str(), "Call", line.text)
    );
}

#[test]
fn stars_a_line_undoes_and_survives_a_new_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let line = app.lines(&id).remove(2);
    let change = app.engine.star_line(&line.id).unwrap();
    assert_eq!(app.stars(Some(&id))[0].line_id, Some(line.id.clone()));
    app.engine.undo(change).unwrap();
    assert!(app.stars(None).is_empty());

    app.engine.star_line(&line.id).unwrap();
    app.engine.transcribe_again(&id).unwrap();
    app.ready();
    let again = app.lines(&id).remove(2);
    assert_ne!(again.id, line.id);
    assert_eq!(app.stars(Some(&id))[0].line_id, Some(again.id.clone()));

    // Taking a star off takes all of them off that line.
    app.engine.star_line(&again.id).unwrap();
    let change = app.engine.unstar_line(&again.id).unwrap();
    assert!(app.stars(None).is_empty());
    app.engine.undo(change).unwrap();
    assert!(!app.stars(None).is_empty());

    app.engine.delete_meeting(&id).unwrap();
    assert!(app.stars(None).is_empty(), "not from Trash");
}

#[test]
fn folders_hold_meetings_and_deleting_one_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let (a, b) = (app.meeting("A"), app.meeting("B"));
    let folder = |id: &str| app.engine.meeting(id).unwrap().folder_id;
    app.engine
        .add_folder(" Client  work ", Some(a.clone()))
        .unwrap();
    let made = app.engine.list_folders().unwrap().remove(0);
    assert_eq!((made.name.as_str(), made.meetings), ("Client work", 1));
    assert_eq!(folder(&a), Some(made.id.clone()));

    // The same name is the same folder.
    app.engine
        .add_folder("client WORK", Some(b.clone()))
        .unwrap();
    let all = app.engine.list_folders().unwrap();
    assert_eq!((all.len(), all[0].meetings), (1, 2));

    let change = app.engine.move_to_folder(&b, None).unwrap();
    assert_eq!(folder(&b), None);
    app.engine.undo(change).unwrap();
    assert_eq!(folder(&b), Some(made.id.clone()));

    app.engine.rename_folder(&made.id, "Clients").unwrap();
    assert_eq!(
        app.found("client").len(),
        2,
        "its meetings are found by its name"
    );
    let change = app.engine.delete_folder(&made.id).unwrap();
    assert!(app.engine.list_folders().unwrap().is_empty());
    assert_eq!(
        (folder(&a), app.engine.list_meetings().unwrap().len()),
        (None, 2)
    );
    app.engine.undo(change).unwrap();
    assert_eq!(folder(&a), Some(made.id.clone()));

    assert!(app.engine.add_folder("  ", None).is_err());
    assert!(
        app.engine
            .move_to_folder(&a, Some("nowhere".into()))
            .is_err()
    );
}

#[test]
fn tags_are_cleaned_found_and_undone() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let (a, b) = (app.meeting("A"), app.meeting("B"));
    let tags = |id: &str| app.engine.meeting(id).unwrap().tags;
    let set = |id: &str, tags: &[&str]| {
        let tags = tags.iter().map(|t| (*t).to_owned()).collect();
        app.engine.set_tags(id, tags)
    };
    set(&a, &["#Design", " design ", "", "வேலை"]).unwrap();
    assert_eq!(tags(&a), ["Design", "வேலை"]);
    // Spelled as before.
    let change = set(&b, &["DESIGN"]).unwrap();
    assert_eq!(tags(&b), ["Design"]);
    assert_eq!(app.found("#desi").len(), 2);
    app.engine.undo(change).unwrap();
    assert!(tags(&b).is_empty());
    assert!(set(&a, &["x".repeat(60).as_str()]).is_err());
}

#[test]
fn notes_are_saved_during_the_call_found_and_exported() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.start("Plan");
    app.engine
        .save_notes(&id, "Ask about the invoice\nBook a room")
        .unwrap();
    app.talk(0..200);
    app.engine.stop_recording().unwrap();
    app.ready();
    assert_eq!(
        app.engine.notes(&id).unwrap(),
        "Ask about the invoice\nBook a room"
    );

    let hits = app.found("book a");
    assert_eq!((hits.len(), hits[0].text.as_str()), (1, "Book a room"));
    assert!(hits[0].in_notes && hits[0].line_id.is_none());

    app.engine.set_tags(&id, vec!["money".into()]).unwrap();
    app.engine.star_line(&app.lines(&id)[1].id).unwrap();
    for format in [ExportFormat::Markdown, ExportFormat::Text] {
        let text = app
            .engine
            .export_meeting(&id, format, Letters::Tamil)
            .unwrap();
        for part in ["Ask about the invoice", "Book a room", "#money", "Starred"] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
    let srt = app
        .engine
        .export_meeting(&id, ExportFormat::Srt, Letters::Tamil)
        .unwrap();
    assert!(!srt.contains("invoice"));

    app.engine.save_notes(&id, "").unwrap();
    assert!(app.found("invoice").is_empty());
    assert!(app.engine.save_notes("nobody", "x").is_err());
}

#[test]
fn invited_people_are_kept_with_the_meeting_and_never_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.start("Sync");
    let names = ["Anu", " Bala  K ", "anu", ""].map(str::to_owned).to_vec();
    app.engine.save_invited(&id, names).unwrap();
    app.talk(0..200);
    app.engine.stop_recording().unwrap();
    app.ready();
    let meeting = app.engine.meeting(&id).unwrap();
    assert_eq!(meeting.invited, ["Anu", "Bala K"]);
    assert_eq!(app.engine.speakers(&id).unwrap()[0].name, "Speaker 1");
    assert!(app.engine.list_people().unwrap().is_empty());
}

#[test]
fn voices_that_hardly_spoke_are_not_counted_as_unnamed() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    assert_eq!(app.engine.meeting(&id).unwrap().unnamed, 1);
    let line = app.lines(&id).remove(3);
    app.engine.move_line(&line.id, None).unwrap();
    assert_eq!(app.engine.speakers(&id).unwrap().len(), 2);
    assert_eq!(app.engine.meeting(&id).unwrap().unnamed, 1);
}

#[test]
fn a_backup_holds_stars_folders_tags_and_notes() {
    let (dir, copy) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = open(dir.path());
    let id = app.meeting("Test");
    app.engine.save_notes(&id, "Remember").unwrap();
    app.engine.set_tags(&id, vec!["a".into()]).unwrap();
    app.engine.add_folder("Work", Some(id.clone())).unwrap();
    app.engine.star_line(&app.lines(&id)[0].id).unwrap();
    let mut settings = app.engine.settings().unwrap();
    settings.backup_folder = Some(copy.path().to_str().unwrap().into());
    app.engine.save_settings(settings).unwrap();
    app.engine.back_up_now().unwrap();
    let backup = app.engine.list_backups().unwrap().remove(0);

    let fresh = tempfile::tempdir().unwrap();
    let other = open(fresh.path());
    other.engine.restore_backup(&backup.path).unwrap();
    let meeting = other.engine.meeting(&id).unwrap();
    assert_eq!((meeting.tags.len(), meeting.folder_id.is_some()), (1, true));
    assert_eq!(other.engine.notes(&id).unwrap(), "Remember");
    assert_eq!(other.stars(None).len(), 1);
}

#[test]
fn a_rule_files_new_meetings_with_the_same_title() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let first = app.meeting("Standup");
    app.engine.add_folder("Team", Some(first)).unwrap();
    let team = app.engine.list_folders().unwrap().remove(0);
    assert!(team.titles.is_empty());
    app.engine.file_always("standup ", &team.id).unwrap();
    assert_eq!(app.engine.list_folders().unwrap()[0].titles, ["standup"]);

    let folder = |id: &str| app.engine.meeting(id).unwrap().folder_id;
    let second = app.meeting("Standup");
    assert_eq!(folder(&second), Some(team.id.clone()));
    let third = app.meeting("Untitled meeting");
    assert_eq!(folder(&third), None);
    // The title often comes later, from the call's window.
    app.engine.rename_meeting(&third, "STANDUP").unwrap();
    assert_eq!(folder(&third), Some(team.id.clone()));
    // A folder the user chose stays.
    app.engine.add_folder("Other", Some(third.clone())).unwrap();
    app.engine.rename_meeting(&third, "Standup").unwrap();
    assert_ne!(folder(&third), Some(team.id.clone()));

    let off = app.engine.stop_filing("Standup").unwrap();
    assert_eq!(folder(&app.meeting("Standup")), None);
    app.engine.undo(off).unwrap();
    assert_eq!(folder(&app.meeting("Standup")), Some(team.id.clone()));
    app.engine.delete_folder(&team.id).unwrap();
    assert_eq!(folder(&app.meeting("Standup")), None);
}

#[test]
fn finds_what_one_person_said() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Call");
    let said = app.lines(&id);
    let word: String = said[0].text.split_whitespace().next().unwrap().into();
    let who = |name: &str| WhoIs::New {
        name: name.into(),
        note: None,
    };
    let name = |speaker: &str, who| app.engine.assign_speaker(speaker, who, false, false);
    let other = app.meeting("Other");
    name(&said[0].speaker_id, who("Anu")).unwrap();
    name(&app.lines(&other)[0].speaker_id, who("Bala")).unwrap();
    let id_of = |name: &str| {
        let people = app.engine.list_people().unwrap();
        people.into_iter().find(|p| p.name == name).unwrap().id
    };
    let (anu, bala) = (id_of("Anu"), id_of("Bala"));
    let by = |person: &str, words: &str| {
        app.engine
            .search_person(person, words, Letters::Tamil)
            .unwrap()
    };
    assert_eq!(by(&anu, "").len(), said.len());
    assert!(!by(&anu, &word).is_empty());
    assert!(
        by(&anu, &word)
            .iter()
            .all(|h| h.speaker.as_deref() == Some("Anu"))
    );
    assert!(by(&anu, "zzzz").is_empty());
    assert!(by(&bala, "").iter().all(|h| h.meeting_id == other));
}

#[test]
fn a_word_learned_from_an_edit_is_marked() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    app.engine
        .save_term(None, "Kural", vec!["Coral".into()])
        .unwrap();
    app.engine.learn_term("Anbu", "Ambu").unwrap();
    app.engine.learn_term("Kural", "Kurral").unwrap();
    let terms = app.engine.list_terms().unwrap();
    let all: Vec<_> = terms
        .iter()
        .map(|t| (t.term.as_str(), t.misheard.join(","), t.learned))
        .collect();
    assert_eq!(
        all,
        [
            ("Anbu", "Ambu".into(), true),
            ("Kural", "Coral,Kurral".into(), false)
        ]
    );

    // Adding a word again adds to it.
    app.engine
        .save_term(None, "Kural", vec!["Kurral".into(), "Choral".into()])
        .unwrap();
    let again = app.engine.list_terms().unwrap();
    assert_eq!(again.len(), 2);
    assert_eq!(again[1].misheard, ["Coral", "Kurral", "Choral"]);

    let terms = again;
    let gone = app.engine.delete_term(&terms[0].id).unwrap();
    app.engine.undo(gone).unwrap();
    assert_eq!(app.engine.list_terms().unwrap(), terms);
}

#[test]
fn an_imported_file_becomes_a_meeting_on_its_own_day() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app
        .engine
        .start_import("Old call", 1_700_000_000_000)
        .unwrap();
    for i in 0..200i64 {
        let audio = (0..1600i32).map(|n| {
            let noise = (n * 7919 + i as i32 * 31) % 200 - 100;
            (if i % 50 < 36 { noise * 60 } else { 0 }) as i16
        });
        app.engine
            .push_audio(Track::Mic, ((i + 1) * 100) as f64, audio.collect());
    }
    let meeting = app.engine.stop_recording().unwrap();
    assert_eq!(
        (meeting.started_at, meeting.duration_ms),
        (1_700_000_000_000, 20_000)
    );
    app.ready();
    assert!(!app.lines(&id).is_empty());
}

#[test]
fn a_recording_resumed_before_its_transcript_is_ready_has_both_parts() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.start("Call");
    app.talk(0..100);
    app.engine.stop_recording().unwrap();
    app.engine.resume_recording(id.clone()).unwrap();
    app.talk(0..100);
    app.engine.stop_recording().unwrap();
    let whole = || app.lines(&id).iter().any(|l| l.start_ms > 10_000);
    for _ in 0..100 {
        if whole() && app.engine.meeting(&id).unwrap().state == MeetingState::Ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let lines = app.lines(&id);
    assert!(
        whole() && lines.iter().any(|l| l.start_ms < 5_000),
        "{lines:?}"
    );
}
