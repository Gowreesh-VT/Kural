//! Searching, editing, the dictionary, Trash, exports and backups, with a stand-in for the
//! models. It says "நான் பேசறேன் 4" for every piece of sound, and isn't sure of the second word.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kural_engine::*;
use rusqlite::Connection;

const DAY: i64 = 86_400_000;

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
    let listener = Arc::new(Events(Mutex::new(tx)));
    let start = || {
        Engine::open(
            folder.to_str().unwrap().into(),
            Some(Helpers {
                speech: vec![helper()],
                voices: vec![helper()],
            }),
            None,
            listener.clone(),
        )
    };
    // One that was just closed may still be finishing a piece of work.
    let mut engine = start();
    for _ in 0..100 {
        if !matches!(engine, Err(Error::AlreadyOpen)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        engine = start();
    }
    let engine = engine.unwrap();
    let settings = Settings {
        consent_given: true,
        ..engine.settings().unwrap()
    };
    engine.save_settings(settings).unwrap();
    App { engine, events }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{what} never happened");
}

impl App {
    fn talk(&self, from_s: i64) {
        for i in 0..200i64 {
            let call = (0..1600i32).map(|n| {
                let noise = (n * 7919 + i as i32 * 31) % 200 - 100;
                (if i % 50 < 36 { noise * 60 } else { 0 }) as i16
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

    /// Twenty seconds of one voice: four lines.
    fn meeting(&self, title: &str) -> String {
        let options = StartOptions {
            title: title.into(),
            source_app: None,
            mode: CaptureMode::App,
        };
        let id = self.engine.start_recording(options).unwrap();
        self.talk(0);
        self.engine.stop_recording().unwrap();
        self.ready();
        id
    }

    fn lines(&self, meeting: &str) -> Vec<Line> {
        self.engine.transcript(meeting, Letters::Tamil).unwrap()
    }

    fn texts(&self, meeting: &str) -> Vec<String> {
        self.lines(meeting).into_iter().map(|l| l.text).collect()
    }

    fn found(&self, query: &str) -> Vec<Hit> {
        self.engine.search(query, Letters::Tamil).unwrap()
    }

    fn set(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.engine.settings().unwrap();
        change(&mut settings);
        self.engine.save_settings(settings).unwrap();
    }

    fn titles(&self) -> Vec<String> {
        let all = self.engine.list_meetings().unwrap();
        all.into_iter().map(|m| m.title).collect()
    }
}

/// Changes the closed app's database, to make time pass.
fn tamper(folder: &Path, sql: &str) {
    let db = Connection::open(folder.join("kural.db")).unwrap();
    db.execute_batch(sql).unwrap();
}

fn on_disk(folder: &Path, text: &str) -> bool {
    ["kural.db", "kural.db-wal"].iter().any(|name| {
        let bytes = std::fs::read(folder.join(name)).unwrap_or_default();
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    })
}

#[test]
fn edits_a_line_undoes_and_restores_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let line = app.lines(&id).remove(1);
    let first = line.text.clone();
    assert!(!line.changed);

    let change = app
        .engine
        .edit_line(&line.id, "  நான் Kural பேசறேன் ")
        .unwrap();
    let edited = app.lines(&id).remove(1);
    assert_eq!(
        (edited.text.as_str(), edited.changed),
        ("நான் Kural பேசறேன்", true)
    );
    let text = app.engine.line_text(&line.id).unwrap();
    assert_eq!(
        (text.text.as_str(), &text.original),
        ("நான் Kural பேசறேன்", &first)
    );

    app.engine.undo(change).unwrap();
    assert_eq!(app.lines(&id)[1], line);

    app.engine.edit_line(&line.id, "x").unwrap();
    app.engine.restore_line(&line.id).unwrap();
    assert_eq!(app.lines(&id)[1].text, first);
    assert!(app.engine.edit_line(&line.id, " \n ").is_err());
    assert!(app.engine.edit_line("nobody", "x").is_err());

    // Tanglish is only a way to show it, so editing still gets the Tamil.
    let shown = app.engine.transcript(&id, Letters::Tanglish).unwrap();
    assert_ne!(shown[1].text, first);
    assert_eq!(app.engine.line_text(&line.id).unwrap().text, first);
}

#[test]
fn deletes_a_line_with_undo() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let before = app.lines(&id);
    let change = app.engine.delete_line(&before[0].id).unwrap();
    assert_eq!(app.lines(&id), before[1..]);
    assert_eq!(app.found("பேசறேன்").len(), before.len() - 1);
    app.engine.undo(change).unwrap();
    assert_eq!(app.lines(&id), before);
}

#[test]
fn searches_text_titles_and_people_with_partial_words() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let first = app.meeting("Budget review");
    let second = app.meeting("Weekend plan");
    let line = app.lines(&first).remove(2);
    app.engine
        .edit_line(&line.id, "Screen share பண்றேன், 100% okay_da")
        .unwrap();

    // Partial words, either script, any case.
    for query in ["scree", "SHARE", "பண்ற", "றேன், 100", "100%", "okay_", "sc"] {
        let hits = app.found(query);
        assert_eq!(hits.len(), 1, "{query}");
        let hit = &hits[0];
        assert_eq!(
            (&hit.meeting_id, &hit.line_id),
            (&first, &Some(line.id.clone()))
        );
        assert_eq!(
            (hit.title.as_str(), hit.start_ms),
            ("Budget review", line.start_ms)
        );
        assert_eq!(hit.speaker.as_deref(), Some("Speaker 1"));
        assert!(hit.text.starts_with("Screen"));
    }
    // Tanglish spelling finds Tamil, and the result is shown in the chosen letters.
    let hits = app.engine.search("panren", Letters::Tanglish).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].text.contains("panren"));

    assert_eq!(app.found("weekend").len(), 1);
    assert_eq!(app.found("weekend")[0].line_id, None);
    let speaker = app.engine.speakers(&second).unwrap().remove(0);
    let who = WhoIs::New {
        name: "Anu".into(),
        note: None,
    };
    app.engine
        .assign_speaker(&speaker.id, who, false, false)
        .unwrap();
    assert_eq!(app.found("anu")[0].meeting_id, second);

    for nothing in ["", "  ", "%", "_", "\"", "zebra", "\\"] {
        let hits = app.found(nothing);
        assert!(
            hits.iter()
                .all(|h| h.text.contains(nothing) && !nothing.trim().is_empty()),
            "{nothing}"
        );
    }

    // Trash isn't searched.
    app.engine.delete_meeting(&first).unwrap();
    assert!(app.found("scree").is_empty());
}

#[test]
fn finds_in_a_meeting_by_what_is_shown_and_by_the_tamil() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let line = app.lines(&id).remove(1);
    app.engine
        .edit_line(&line.id, "Screen share பண்றேன்")
        .unwrap();
    for (query, letters) in [
        ("SCREEN", Letters::Tamil),
        ("பண்", Letters::Tamil),
        ("panr", Letters::Tanglish),
        ("பண்", Letters::Tanglish),
    ] {
        let found = app.engine.find_in_meeting(&id, query, letters).unwrap();
        assert_eq!(found, std::slice::from_ref(&line.id), "{query}");
    }
    assert!(
        app.engine
            .find_in_meeting(&id, " ", Letters::Tamil)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_dictionary_corrects_whole_words_and_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let old = app.meeting("Before");
    let original = app.texts(&old);
    let kept = app.lines(&old).remove(3);
    app.engine.edit_line(&kept.id, "என் பேசறேன்").unwrap();

    let change = app
        .engine
        .save_term(None, "Pesaren", vec!["பேசறேன்".into(), " ".into()])
        .unwrap();
    let terms = app.engine.list_terms().unwrap();
    assert_eq!(
        (terms.len(), terms[0].misheard.as_slice()),
        (1, ["பேசறேன்".to_owned()].as_slice())
    );
    // Lines the user edited are left alone.
    let texts = app.texts(&old);
    assert!(
        texts[..3]
            .iter()
            .all(|t| t.contains("Pesaren") && !t.contains("பேசறேன்"))
    );
    assert_eq!(texts[3], "என் பேசறேன்");
    let line = app.lines(&old).remove(0);
    assert!(line.changed);
    assert_eq!(
        app.engine.line_text(&line.id).unwrap().original,
        original[0]
    );

    // New meetings too.
    let new = app.meeting("After");
    assert!(app.texts(&new).iter().all(|t| t.contains("Pesaren")));

    app.engine.undo(change).unwrap();
    assert_eq!(app.texts(&old)[..3], original[..3]);
    assert!(app.engine.list_terms().unwrap().is_empty());

    // Only whole words.
    app.engine.save_term(None, "X", vec!["பேச".into()]).unwrap();
    assert_eq!(app.texts(&old)[..3], original[..3]);
    let term = app.engine.list_terms().unwrap().remove(0);
    app.engine.delete_term(&term.id).unwrap();
    assert!(app.engine.list_terms().unwrap().is_empty());
    assert!(app.engine.save_term(None, " ", vec![]).is_err());
}

#[test]
fn marks_the_words_the_model_is_unsure_of() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let line = app.lines(&id).remove(0);
    assert_eq!(line.unclear, [1]);
    app.engine.edit_line(&line.id, "நான் பேசறேன் சரி").unwrap();
    assert!(
        app.lines(&id)[0].unclear.is_empty(),
        "the user has checked it"
    );
}

#[test]
fn renames_meetings_and_shows_who_was_there() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Untitled meeting");
    let change = app.engine.rename_meeting(&id, "  Project   sync ").unwrap();
    assert_eq!(app.titles(), ["Project sync"]);
    app.engine.undo(change).unwrap();
    assert_eq!(app.titles(), ["Untitled meeting"]);
    assert!(app.engine.rename_meeting(&id, " ").is_err());

    let meeting = app.engine.meeting(&id).unwrap();
    assert_eq!((meeting.unnamed, meeting.people.len()), (1, 0));
    let speaker = app.engine.speakers(&id).unwrap().remove(0);
    let who = WhoIs::New {
        name: "Anu".into(),
        note: None,
    };
    app.engine
        .assign_speaker(&speaker.id, who, false, false)
        .unwrap();
    let meeting = app.engine.list_meetings().unwrap().remove(0);
    assert_eq!(
        (meeting.unnamed, meeting.people.as_slice()),
        (0, ["Anu".to_owned()].as_slice())
    );
}

#[test]
fn trash_keeps_a_meeting_and_delete_now_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Secret");
    let line = app.lines(&id).remove(0);
    app.engine.edit_line(&line.id, "zebracrossing").unwrap();
    app.engine
        .save_term(None, "Zebra", vec!["பேசறேன்".into()])
        .unwrap();

    let change = app.engine.delete_meeting(&id).unwrap();
    assert!(app.titles().is_empty());
    let trash = app.engine.list_trash().unwrap();
    assert!(trash[0].deleted_at.is_some());
    app.engine.undo(change).unwrap();
    assert_eq!(app.titles(), ["Secret"]);

    app.engine.delete_meeting(&id).unwrap();
    app.engine.restore_meeting(&id).unwrap();
    assert_eq!(app.lines(&id)[0].text, "zebracrossing");

    app.engine.delete_meeting(&id).unwrap();
    app.engine.delete_meeting_now(&id).unwrap();
    assert!(app.engine.list_trash().unwrap().is_empty());
    assert!(!dir.path().join("meetings").join(&id).exists());
    for text in ["zebracrossing", "Secret", "பேசறேன்"] {
        // The dictionary still holds the last one, once.
        let left = text == "பேசறேன்";
        assert_eq!(on_disk(dir.path(), text), left, "{text}");
    }
    assert!(app.engine.restore_meeting(&id).is_err());
}

#[test]
fn a_recording_in_progress_cannot_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let options = StartOptions {
        title: "Live".into(),
        source_app: None,
        mode: CaptureMode::App,
    };
    let id = app.engine.start_recording(options).unwrap();
    assert!(app.engine.delete_meeting(&id).is_err());
    assert!(app.engine.delete_meeting_now(&id).is_err());
    assert!(app.engine.delete_recording(&id).is_err());
    assert!(app.engine.rename_meeting(&id, "Still going").is_ok());
}

#[test]
fn deletes_recordings_by_hand_and_keeps_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let lines = app.lines(&id);
    assert!(app.engine.meeting(&id).unwrap().has_audio);
    assert!(app.engine.storage().unwrap().recordings > 0);
    app.engine.delete_recording(&id).unwrap();
    assert!(!app.engine.meeting(&id).unwrap().has_audio);
    assert_eq!(app.lines(&id), lines);
    assert_eq!(app.engine.storage().unwrap().recordings, 0);
    // There is nothing to transcribe or add to any more.
    assert!(app.engine.transcribe_again(&id).is_err());
    assert!(app.engine.resume_recording(id).is_err());
}

#[test]
fn old_trash_and_old_recordings_go_by_themselves() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let (gone, trashed, old, new) = (
        app.meeting("Gone"),
        app.meeting("Trashed"),
        app.meeting("Old"),
        app.meeting("New"),
    );
    app.engine.delete_meeting(&gone).unwrap();
    app.engine.delete_meeting(&trashed).unwrap();
    app.set(|s| s.keep_audio_days = 30);
    drop(app);
    tamper(
        dir.path(),
        &format!(
            "UPDATE meetings SET deleted_at = deleted_at - {} WHERE id = '{gone}';
             UPDATE meetings SET deleted_at = deleted_at - {} WHERE id = '{trashed}';
             UPDATE meetings SET ended_at = ended_at - {} WHERE id = '{old}';",
            31 * DAY,
            29 * DAY,
            31 * DAY
        ),
    );
    let app = open(dir.path());
    wait("the clean-up", || {
        !app.engine.meeting(&old).unwrap().has_audio
    });
    let trash = app.engine.list_trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, trashed);
    assert_eq!(app.lines(&old).len(), app.lines(&new).len());
    assert!(app.engine.meeting(&new).unwrap().has_audio);
    let folder = |id: &str| dir.path().join("meetings").join(id).exists();
    assert!(!folder(&gone) && !folder(&old) && folder(&new) && folder(&trashed));
}

/// Keeps a meeting's files from being deleted, like another program that has one open.
#[cfg(windows)]
fn hold(meeting: &Path) -> impl FnOnce() + use<> {
    use std::os::windows::fs::OpenOptionsExt;
    let sound = compressed(meeting).join("audio.ogg");
    let mut held = None;
    // A virus scanner may be looking at the new file.
    wait("the sound to be free", || {
        let mut options = std::fs::OpenOptions::new();
        held = options.read(true).share_mode(0).open(&sound).ok();
        held.is_some()
    });
    move || drop(held)
}

#[cfg(unix)]
fn hold(meeting: &Path) -> impl FnOnce() + use<> {
    use std::os::unix::fs::PermissionsExt;
    let allow = |part: &Path, mode| {
        std::fs::set_permissions(part, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let part = compressed(meeting);
    allow(&part, 0o500);
    move || allow(&part, 0o700)
}

/// The first part of a meeting, once its sound is compressed. That goes on for a moment after the
/// transcript is ready.
fn compressed(meeting: &Path) -> PathBuf {
    let part = meeting.join("segment-0");
    wait("the sound to be compressed", || {
        let files = std::fs::read_dir(&part).unwrap();
        let names: Vec<_> = files.map(|x| x.unwrap().file_name()).collect();
        names.iter().any(|n| n == "audio.ogg")
            && !names.iter().any(|n| n.to_string_lossy().ends_with(".wav"))
    });
    part
}

#[test]
fn a_recording_that_could_not_be_deleted_is_not_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let (sound, all) = (app.meeting("Sound"), app.meeting("All"));
    let folder = |id: &str| dir.path().join("meetings").join(id);

    let let_go = hold(&folder(&sound));
    assert!(app.engine.delete_recording(&sound).is_err());
    assert!(app.engine.meeting(&sound).unwrap().has_audio);
    let_go();
    app.engine.delete_recording(&sound).unwrap();
    assert!(!app.engine.meeting(&sound).unwrap().has_audio && !folder(&sound).exists());

    // This one is gone at once, and its files at the next clean-up.
    let let_go = hold(&folder(&all));
    assert!(app.engine.delete_meeting_now(&all).is_err());
    assert!(app.engine.meeting(&all).is_err() && folder(&all).exists());
    let_go();
    drop(app);
    let unknown = folder("unknown");
    std::fs::create_dir(&unknown).unwrap();
    let _app = open(dir.path());
    wait("the files to go", || !folder(&all).exists());
    // Kural never deleted this one, so it isn't Kural's to clean up.
    assert!(unknown.exists());
    wait("the note to go", || {
        std::fs::read_dir(dir.path().join("meetings"))
            .unwrap()
            .count()
            == 1
    });
}

#[test]
fn edits_stay_after_transcribing_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let before = app.lines(&id);
    app.engine.edit_line(&before[0].id, "என் வரி").unwrap();
    app.engine.delete_line(&before[2].id).unwrap();
    app.engine.transcribe_again(&id).unwrap();
    app.ready();
    let after = app.lines(&id);
    assert_eq!(after.len(), before.len() - 1);
    assert_ne!(after[0].id, before[0].id, "a new transcript");
    assert_eq!((after[0].text.as_str(), after[0].changed), ("என் வரி", true));
    assert_eq!(app.engine.meeting(&id).unwrap().lost_edits, 0);
}

#[test]
fn asks_before_replacing_an_edit_that_does_not_fit() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Test");
    let line = app.lines(&id).remove(0);
    app.engine.edit_line(&line.id, "என் வரி").unwrap();
    drop(app);
    // As if the line had been cut elsewhere the first time.
    tamper(
        dir.path(),
        &format!(
            "UPDATE lines SET end_ms = end_ms - 2000 WHERE id = '{}'",
            line.id
        ),
    );
    let app = open(dir.path());
    app.engine.transcribe_again(&id).unwrap();
    app.ready();
    assert_eq!(app.engine.meeting(&id).unwrap().lost_edits, 1);
    assert_eq!(app.lines(&id)[0].text, "என் வரி", "nothing is replaced yet");

    app.engine.use_new_transcript(&id, false).unwrap();
    assert_eq!(app.engine.meeting(&id).unwrap().lost_edits, 0);
    assert_eq!(app.lines(&id)[0].text, "என் வரி");
    assert!(app.engine.use_new_transcript(&id, true).is_err());

    app.engine.transcribe_again(&id).unwrap();
    app.ready();
    app.engine.use_new_transcript(&id, true).unwrap();
    app.ready();
    assert_eq!(app.engine.meeting(&id).unwrap().lost_edits, 0);
    assert_eq!(app.lines(&id)[0].text, line.text);
}

#[test]
fn exports_in_three_formats_and_the_letters_shown() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Plan: a/b *new*");
    let line = app.lines(&id).remove(0);
    app.engine
        .edit_line(&line.id, "Screen share பண்றேன்")
        .unwrap();
    let export = |format, letters| app.engine.export_meeting(&id, format, letters).unwrap();

    let markdown = export(ExportFormat::Markdown, Letters::Tamil);
    assert!(
        markdown.starts_with("# Plan: a/b \\*new\\*\n"),
        "{markdown}"
    );
    assert!(markdown.contains("**Speaker 1**") && markdown.contains("Screen share பண்றேன்"));
    let text = export(ExportFormat::Text, Letters::Tanglish);
    assert!(
        text.starts_with("Plan: a/b *new*\n") && text.contains("Speaker 1: Screen share panren")
    );
    let srt = export(ExportFormat::Srt, Letters::Tanglish);
    let first: Vec<&str> = srt.lines().take(3).collect();
    assert_eq!(
        (first[0], first[2]),
        ("1", "Speaker 1: Screen share panren")
    );
    let (from, to) = first[1].split_once(" --> ").unwrap();
    assert!(from.len() == 12 && to.len() == 12 && from < to && &from[8..9] == ",");

    app.meeting("Plan: a/b *new*");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    assert_eq!(
        app.engine
            .export_all(out.to_str().unwrap(), Letters::Tamil)
            .unwrap(),
        2
    );
    let names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(
        names
            .iter()
            .all(|n| n.contains("Plan") && n.ends_with(".md") && !n.contains(['/', ':', '*']))
    );
}

#[test]
fn a_backup_restores_into_an_empty_app() {
    let (from, to, disk) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let app = open(from.path());
    let id = app.meeting("Kept");
    let line = app.lines(&id).remove(0);
    app.engine
        .edit_line(&line.id, "Screen share பண்றேன்")
        .unwrap();
    app.engine.save_term(None, "Kural", vec![]).unwrap();
    wait("the archive", || {
        from.path()
            .join(format!("meetings/{id}/segment-0/audio.ogg"))
            .exists()
    });
    app.set(|s| {
        s.backup_folder = Some(disk.path().to_str().unwrap().into());
        s.backup_audio = true;
    });
    app.engine.back_up_now().unwrap();
    let backups = app.engine.list_backups().unwrap();
    assert_eq!(backups.len(), 1);
    let check = app.engine.check_backup(&backups[0].path).unwrap();
    assert_eq!(
        (check.meetings, check.lines),
        (1, app.lines(&id).len() as u32)
    );
    assert!(app.engine.storage().unwrap().last_backup.is_some());

    let new = open(to.path());
    new.set(|s| s.max_hours = 4);
    new.engine.restore_backup(&backups[0].path).unwrap();
    assert_eq!(new.titles(), ["Kept"]);
    assert_eq!(new.lines(&id), app.lines(&id));
    assert_eq!(new.found("பண்றேன்").len(), 1);
    assert_eq!(new.engine.list_terms().unwrap().len(), 1);
    assert_eq!(
        new.engine.settings().unwrap().max_hours,
        4,
        "this computer's settings stay"
    );
    assert!(new.engine.meeting(&id).unwrap().has_audio);
    let sound = new.engine.read_sound(&id, 0, 3000).unwrap();
    assert!(sound.system.iter().any(|s| s.abs() > 500));
    assert!(
        !to.path().join("backups").join("Before restore.db").exists(),
        "it was empty"
    );
    // It still works, and after a restart too.
    new.meeting("Next");
    drop(new);
    assert_eq!(open(to.path()).titles(), ["Next", "Kept"]);
}

#[test]
fn restoring_without_recordings_or_from_a_broken_file_is_safe() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = open(from.path());
    let id = app.meeting("Kept");
    app.engine.back_up_now().unwrap();
    let backup = app.engine.list_backups().unwrap().remove(0).path;
    assert!(Path::new(&backup).starts_with(from.path().join("backups")));

    let new = open(to.path());
    new.meeting("Mine");
    let broken = to.path().join("broken.db");
    let mut bytes = std::fs::read(&backup).unwrap();
    for byte in bytes.iter_mut().skip(8000).step_by(3) {
        *byte = 7;
    }
    std::fs::write(&broken, bytes).unwrap();
    for bad in [broken.to_str().unwrap(), "/nowhere/x.db"] {
        assert!(new.engine.check_backup(bad).is_err());
        assert!(new.engine.restore_backup(bad).is_err());
    }
    std::fs::write(&broken, "not a database").unwrap();
    assert!(new.engine.restore_backup(broken.to_str().unwrap()).is_err());
    assert_eq!(new.titles(), ["Mine"]);

    new.engine.restore_backup(&backup).unwrap();
    assert_eq!(new.titles(), ["Kept"]);
    let meeting = new.engine.meeting(&id).unwrap();
    assert!(!meeting.has_audio && meeting.state == MeetingState::Ready);
    // What was here before can still be brought back.
    let before = to.path().join("backups/Before restore.db");
    new.engine.restore_backup(before.to_str().unwrap()).unwrap();
    assert_eq!(new.titles(), ["Mine"]);
}

#[test]
fn backs_up_daily_and_keeps_fourteen() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("backups");
    std::fs::create_dir(&folder).unwrap();
    for day in 1..=20 {
        std::fs::write(folder.join(format!("Kural 2020-01-{day:02}.db")), "old").unwrap();
    }
    std::fs::write(folder.join("Kural notes.db"), "mine").unwrap();
    let app = open(dir.path());
    app.meeting("Test");
    wait("the daily backup", || {
        app.engine.storage().unwrap().last_backup.is_some()
    });
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 15);
    assert!(names.contains(&"Kural notes.db".into()));
    assert_eq!(names[0], "Kural 2020-01-08.db");

    // A disk that isn't there is reported, and nothing is made in its place.
    let disk = tempfile::tempdir().unwrap();
    let missing = disk.path().join("unplugged");
    app.set(|s| s.backup_folder = Some(missing.to_str().unwrap().into()));
    assert!(app.engine.back_up_now().is_err());
    assert!(app.engine.storage().unwrap().backup_failed && !missing.exists());
}

#[test]
fn diagnostics_hold_no_names_or_text() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let id = app.meeting("Secret plan");
    app.set(|s| s.backup_folder = Some("/Users/somebody/Private".into()));
    let speaker = app.engine.speakers(&id).unwrap().remove(0);
    let who = WhoIs::New {
        name: "Anu".into(),
        note: None,
    };
    app.engine
        .assign_speaker(&speaker.id, who, false, false)
        .unwrap();
    let text = app.engine.diagnostics().unwrap();
    assert!(text.contains("\"ready\": 1"), "{text}");
    for secret in ["Secret", "Anu", "somebody", "பேசறேன்", &id] {
        assert!(!text.contains(secret), "{secret}");
    }
}

/// The better of two, because the hourly tidying may hold the database during one of them.
fn quickest(search: impl Fn() -> Vec<Hit>) -> (u128, usize) {
    let once = || {
        let start = std::time::Instant::now();
        let hits = search().len();
        (start.elapsed().as_millis(), hits)
    };
    once().min(once())
}

/// SRC-4: 500 meetings of about 45 minutes. Run with --release --ignored.
#[test]
#[ignore = "makes a big database"]
fn searches_five_hundred_meetings_quickly() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path()));
    fill(dir.path());
    let app = open(dir.path());
    let mut slowest = 0;
    for query in [
        "zebra",
        "the",
        "பண்",
        "ச",
        "a",
        "screen share",
        "loading",
        "panren",
        "meeting 4",
        "nothing like this",
        "qz",
    ] {
        let (took, hits) = quickest(|| app.engine.search(query, Letters::Tanglish).unwrap());
        println!("{query}: {hits} hits in {took} ms");
        slowest = slowest.max(took);
    }
    // Someone who is in every meeting.
    let anu = WhoIs::New {
        name: "Anu".into(),
        note: None,
    };
    app.engine.assign_speaker("b0", anu, false, false).unwrap();
    let db = Connection::open(dir.path().join("kural.db")).unwrap();
    db.execute(
        "UPDATE speakers SET person_id = (SELECT person_id FROM speakers WHERE id = 'b0')
         WHERE label = 'Speaker 1'",
        [],
    )
    .unwrap();
    for person in app.engine.list_people().unwrap() {
        for query in ["", "the", "nothing like this"] {
            let search = || {
                app.engine
                    .search_person(&person.id, query, Letters::Tanglish)
            };
            let (took, hits) = quickest(|| search().unwrap());
            println!("one person, {query}: {hits} hits in {took} ms");
            slowest = slowest.max(took);
        }
    }
    let start = std::time::Instant::now();
    app.engine.list_meetings().unwrap();
    println!("the meeting list: {} ms", start.elapsed().as_millis());
    assert!(slowest < 200, "{slowest} ms");
}

fn fill(folder: &Path) {
    let mut db = Connection::open(folder.join("kural.db")).unwrap();
    db.create_scalar_function(
        "kural_tanglish",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
        |c| Ok(tanglish(&c.get::<String>(0)?)),
    )
    .unwrap();
    let said = [
        "சரி, நான் screen share பண்றேன், எல்லாருக்கும் தெரியுதா?",
        "Yes, the second page is still loading for me",
        "அப்போ நாளைக்கு meeting வெச்சுக்கலாம்",
        "Can you send the final numbers before Friday?",
        "இல்ல, அது வேற issue, நான் பார்த்துட்டு சொல்றேன்",
    ];
    let tx = db.transaction().unwrap();
    for m in 0..500 {
        tx.execute_batch(&format!(
            "INSERT INTO meetings (id, title, started_at, duration_ms, state, updated_at)
               VALUES ('m{m}', 'Meeting {m}', {m}000000, 2700000, 'ready', 0);
             INSERT INTO transcripts VALUES ('t{m}', 'm{m}', 'active', 'x', 1, 0);
             INSERT INTO speakers (id, transcript_id, label) VALUES
               ('a{m}', 't{m}', 'You'), ('b{m}', 't{m}', 'Speaker 1'), ('c{m}', 't{m}', 'Speaker 2');"
        ))
        .unwrap();
        for l in 0..700 {
            let text = format!("{} {}", said[(l + m) % 5], l * 7 + m);
            let text = if (l, m) == (500, 250) {
                "a zebra".to_owned()
            } else {
                text
            };
            tx.prepare_cached(
                "INSERT INTO lines (id, transcript_id, speaker_id, track, start_ms, end_ms, original_text, text, updated_at)
                 VALUES (?1, ?2, ?3, 'mic', ?4, ?4 + 3000, ?5, ?5, 0)",
            )
            .unwrap()
            .execute(rusqlite::params![
                format!("l{m}-{l}"),
                format!("t{m}"),
                format!("{}{m}", ["a", "b", "c"][l % 3]),
                l as i64 * 3800,
                text
            ])
            .unwrap();
        }
    }
    tx.commit().unwrap();
}
