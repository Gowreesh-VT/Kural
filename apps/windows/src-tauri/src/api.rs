//! Every command that Kural's pages can call. One list makes both the commands and their
//! TypeScript, in `src/api.ts`.

use kural_engine::*;
use tauri::State;
use tauri::ipc::Response;
use tauri_plugin_dialog::DialogExt;

use crate::Pc;
use crate::kural::{Answer, Kural, Prefs, State as Shown, describe};
use crate::recording::{Choice, Live, Mic};
use crate::setup::Download;

/// `name(argument: Type) -> Type => what to do`. Each runs on a thread of its own, so a slow one
/// never holds up the window.
macro_rules! commands {
    ($($name:ident($($arg:ident: $type:ty),*) -> $out:ty => |$kural:ident| $does:expr;)+) => {
        $(#[tauri::command(async)]
        #[allow(clippy::too_many_arguments)]
        pub fn $name($kural: State<'_, Kural>, $($arg: $type),*) -> Answer<$out> { $does })+

        #[cfg(test)]
        fn typescript(config: &ts_rs::Config) -> String {
            use ts_rs::TS;
            let mut out = String::new();
            $({
                let arguments: Vec<(&str, String)> = vec![$((stringify!($arg), <$type as TS>::name(config))),*];
                out += &one(stringify!($name), &arguments, &<$out as TS>::name(config));
            })+
            out
        }
    };
}

/// Shortens a command that only asks the engine.
macro_rules! ask {
    ($kural:ident, $engine:ident => $does:expr) => {{
        let $engine = $kural.engine()?;
        $does.map_err(|error| describe(&error))
    }};
}

commands! {
    // The app
    state() -> Shown => |kural| kural.state();
    save_settings(settings: Settings) -> () => |kural| kural.save_settings(settings);
    save_prefs(prefs: Prefs) -> () => |kural| kural.save_prefs(prefs);
    this_pc() -> Pc => |kural| { let _ = kural; Ok(Pc::look()) };
    show_window() -> () => |kural| { kural.show_window(); Ok(()) };
    close_pill() -> () => |kural| { kural.close_pill(); Ok(()) };

    // Recording
    live() -> Option<Live> => |kural| Ok(kural.live());
    record(from: Option<Choice>) -> () => |kural| kural.record(from);
    record_more(meeting_id: String) -> () => |kural| kural.record_more(&meeting_id);
    pause_or_resume() -> () => |kural| kural.pause_or_resume();
    stop() -> Option<Meeting> => |kural| kural.stop();
    change_source(to: Choice) -> () => |kural| kural.change_source(&to);
    call_apps() -> Vec<Choice> => |kural| { let _ = kural; Ok(crate::recording::call_apps()) };
    microphones() -> Vec<Mic> => |kural| { let _ = kural; Ok(crate::recording::microphones()) };
    sample_my_voice() -> () => |kural| kural.sample_my_voice();

    // The models
    download() -> Download => |kural| Ok(kural.download());
    start_download() -> () => |kural| kural.start_download();
    pause_download() -> () => |kural| { kural.pause_download(); Ok(()) };

    // Meetings
    list_meetings() -> Vec<Meeting> => |kural| ask!(kural, e => e.list_meetings());
    rename_meeting(meeting_id: String, title: String) -> i64 => |kural| ask!(kural, e => e.rename_meeting(&meeting_id, &title));
    delete_meeting(meeting_id: String) -> i64 => |kural| ask!(kural, e => e.delete_meeting(&meeting_id));
    list_trash() -> Vec<Meeting> => |kural| ask!(kural, e => e.list_trash());
    restore_meeting(meeting_id: String) -> () => |kural| ask!(kural, e => e.restore_meeting(&meeting_id));
    delete_meeting_now(meeting_id: String) -> () => |kural| ask!(kural, e => e.delete_meeting_now(&meeting_id));
    discard_short_recording(meeting_id: String) -> () => |kural| ask!(kural, e => e.discard_short_recording(meeting_id));
    delete_recording(meeting_id: String) -> () => |kural| ask!(kural, e => e.delete_recording(&meeting_id));
    delete_all_recordings() -> u32 => |kural| ask!(kural, e => e.delete_all_recordings());
    retry_meeting(meeting_id: String) -> () => |kural| ask!(kural, e => e.retry_meeting(meeting_id));
    transcribe_again(meeting_id: String) -> () => |kural| ask!(kural, e => e.transcribe_again(&meeting_id));
    use_new_transcript(meeting_id: String, use_it: bool) -> () => |kural| ask!(kural, e => e.use_new_transcript(&meeting_id, use_it));

    // A transcript
    transcript(meeting_id: String, letters: Letters) -> Vec<Line> => |kural| ask!(kural, e => e.transcript(&meeting_id, letters));
    gaps(meeting_id: String) -> Vec<Gap> => |kural| ask!(kural, e => e.gaps(&meeting_id));
    copy_text(meeting_id: String, line_ids: Vec<String>, letters: Letters) -> String => |kural| ask!(kural, e => e.copy_text(&meeting_id, line_ids, letters));
    find_in_meeting(meeting_id: String, query: String, letters: Letters) -> Vec<String> => |kural| ask!(kural, e => e.find_in_meeting(&meeting_id, &query, letters));
    line_text(line_id: String) -> LineText => |kural| ask!(kural, e => e.line_text(&line_id));
    edit_line(line_id: String, text: String) -> i64 => |kural| ask!(kural, e => e.edit_line(&line_id, &text));
    restore_line(line_id: String) -> i64 => |kural| ask!(kural, e => e.restore_line(&line_id));
    delete_line(line_id: String) -> i64 => |kural| ask!(kural, e => e.delete_line(&line_id));
    move_line(line_id: String, speaker_id: Option<String>) -> i64 => |kural| ask!(kural, e => e.move_line(&line_id, speaker_id));
    changed_word(before: String, after: String) -> Option<WordChange> => |kural| { let _ = kural; Ok(changed_words(&before, &after)) };
    undo(change: i64) -> () => |kural| kural.engine()?.undo(change).map_err(|_| {
        "That can't be undone any more, because something changed since.".to_owned()
    });

    // Finding
    search(query: String, letters: Letters) -> Vec<Hit> => |kural| ask!(kural, e => e.search(&query, letters));
    search_person(person_id: String, query: String, letters: Letters) -> Vec<Hit> => |kural| ask!(kural, e => e.search_person(&person_id, &query, letters));

    // People
    speakers(meeting_id: String) -> Vec<Speaker> => |kural| ask!(kural, e => e.speakers(&meeting_id));
    speaker_clips(speaker_id: String) -> Vec<Clip> => |kural| ask!(kural, e => e.speaker_clips(&speaker_id));
    assign_speakers(speaker_ids: Vec<String>, who: WhoIs, remember: bool, agreed: bool) -> i64 => |kural| ask!(kural, e => e.assign_speakers(speaker_ids, who, remember, agreed));
    merge_speakers(from: String, into: String) -> i64 => |kural| ask!(kural, e => e.merge_speakers(&from, &into));
    list_people() -> Vec<Person> => |kural| ask!(kural, e => e.list_people());
    rename_person(person_id: String, name: String, note: Option<String>) -> i64 => |kural| ask!(kural, e => e.rename_person(&person_id, &name, note));
    merge_people(from: String, into: String) -> i64 => |kural| ask!(kural, e => e.merge_people(&from, &into));
    delete_voice(person_id: String) -> () => |kural| ask!(kural, e => e.delete_voice(&person_id));
    delete_person(person_id: String) -> () => |kural| ask!(kural, e => e.delete_person(&person_id));

    // Dictionary
    list_terms() -> Vec<Term> => |kural| ask!(kural, e => e.list_terms());
    save_term(id: Option<String>, term: String, misheard: Vec<String>) -> i64 => |kural| ask!(kural, e => e.save_term(id, &term, misheard));
    learn_term(term: String, misheard: String) -> i64 => |kural| ask!(kural, e => e.learn_term(&term, &misheard));
    delete_term(id: String) -> i64 => |kural| ask!(kural, e => e.delete_term(&id));

    // Files and backups
    storage() -> Storage => |kural| ask!(kural, e => e.storage());
    list_backups() -> Vec<Backup> => |kural| ask!(kural, e => e.list_backups());
    check_backup(path: String) -> BackupCheck => |kural| ask!(kural, e => e.check_backup(&path));
    back_up_now() -> () => |kural| ask!(kural, e => e.back_up_now());
    restore_backup(path: String) -> () => |kural| ask!(kural, e => e.restore_backup(&path));
    choose_folder(title: String) -> Option<String> => |kural| Ok(
        kural.app.dialog().file().set_title(title).blocking_pick_folder().map(|x| x.to_string())
    );
    choose_backup() -> Option<String> => |kural| Ok(
        kural.app.dialog().file().set_title("Choose a backup").blocking_pick_file().map(|x| x.to_string())
    );
    export_meeting(meeting_id: String, format: ExportFormat) -> bool => |kural| kural.export_meeting(&meeting_id, format);
    export_all(folder: String) -> u32 => |kural| {
        let engine = kural.engine()?;
        let letters = engine.settings().map_err(|e| describe(&e))?.letters;
        engine.export_all(&folder, letters).map_err(|e| describe(&e))
    };
    export_diagnostics() -> bool => |kural| kural.export_diagnostics();
}

/// 16 kHz sound of both tracks together, as 16-bit numbers. Not JSON, because it is large.
#[tauri::command(async)]
pub fn read_sound(
    kural: State<'_, Kural>,
    meeting_id: String,
    from_ms: i64,
    length_ms: i64,
) -> Answer<Response> {
    let engine = kural.engine()?;
    let sound = engine.read_sound(&meeting_id, from_ms, length_ms);
    Ok(Response::new(mix(&sound.map_err(|e| describe(&e))?)))
}

fn mix(sound: &Sound) -> Vec<u8> {
    let at = |track: &[i16], i: usize| track.get(i).copied().unwrap_or(0);
    (0..sound.mic.len().max(sound.system.len()))
        .flat_map(|i| {
            at(&sound.mic, i)
                .saturating_add(at(&sound.system, i))
                .to_le_bytes()
        })
        .collect()
}

macro_rules! handler {
    ($($name:ident)+) => {
        pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![read_sound, $($name),+]
        }
        #[cfg(test)]
        const HANDLED: &[&str] = &[$(stringify!($name)),+];
    };
}

handler! {
    state save_settings save_prefs this_pc show_window close_pill
    live record record_more pause_or_resume stop change_source call_apps microphones sample_my_voice
    download start_download pause_download
    list_meetings rename_meeting delete_meeting list_trash restore_meeting delete_meeting_now
    discard_short_recording delete_recording delete_all_recordings retry_meeting transcribe_again
    use_new_transcript
    transcript gaps copy_text find_in_meeting line_text edit_line restore_line delete_line move_line
    changed_word undo
    search search_person
    speakers speaker_clips assign_speakers merge_speakers list_people rename_person merge_people
    delete_voice delete_person
    list_terms save_term learn_term delete_term
    storage list_backups check_backup back_up_now restore_backup choose_folder choose_backup
    export_meeting export_all export_diagnostics
}

#[cfg(test)]
fn camel(name: &str) -> String {
    let mut parts = name.split('_');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |all, part| {
        all + &part[..1].to_uppercase() + &part[1..]
    })
}

#[cfg(test)]
fn one(name: &str, arguments: &[(&str, String)], out: &str) -> String {
    let out = if out == "null" { "void" } else { out };
    let list = |f: &dyn Fn(&(&str, String)) -> String| {
        arguments.iter().map(f).collect::<Vec<_>>().join(", ")
    };
    let typed = list(&|(name, kind)| format!("{}: {kind}", camel(name)));
    let names = list(&|(name, _)| camel(name));
    let given = if names.is_empty() {
        String::new()
    } else {
        format!(", {{ {names} }}")
    };
    let api = camel(name);
    format!("  {api}: ({typed}) => call<{out}>(\"{name}\"{given}),\n")
}

#[cfg(test)]
mod tests {
    use ts_rs::TS;

    use super::*;
    use crate::News;
    use crate::kural::Theme;
    use crate::recording::{Notice, NoticeKind};
    use crate::setup::DownloadState;

    macro_rules! types {
        ($config:expr, $($type:ty)+) => {
            [$(format!("export {}\n", <$type as TS>::decl($config))),+].concat()
        };
    }

    /// Run with KURAL_WRITE=1 after changing a command or a type.
    #[test]
    fn typescript_is_up_to_date() {
        let config = &ts_rs::Config::new().with_large_int("number");
        let types = types!(config,
            Track CaptureMode MeetingState Letters NameSource ExportFormat
            Meeting Settings Gap Speaker Suggestion Person WhoIs Clip Line LineText Hit Term
            WordChange Backup BackupCheck Storage
            Shown Prefs Theme Pc Choice Mic Live Notice NoticeKind Download DownloadState News
        );
        let text = format!(
            "// Made from src-tauri/src/api.rs by its test. Don't change it by hand.\n\
             import {{ call }} from \"./call\";\n\n{types}\nexport const api = {{\n{}}};\n",
            typescript(config)
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/api.ts");
        if std::env::var_os("KURAL_WRITE").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let now = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            now.replace("\r\n", "\n") == text,
            "run the tests with KURAL_WRITE=1"
        );
        for name in HANDLED {
            assert!(text.contains(&format!("(\"{name}\"")), "{name}");
        }
        assert_eq!(text.matches("=> call<").count(), HANDLED.len());
    }

    #[test]
    fn mixes_both_tracks() {
        let sound = Sound {
            mic: vec![1, i16::MAX],
            system: vec![2, 5, -7],
        };
        let expected: Vec<u8> = [3i16, i16::MAX, -7]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        assert_eq!(mix(&sound), expected);
    }
}
