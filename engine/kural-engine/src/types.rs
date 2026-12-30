//! What the apps see.

/// Defines an enum whose values are saved under fixed names.
macro_rules! named {
    ($(#[$meta:meta])* $name:ident { $($(#[$inner:meta])* $value:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
        #[cfg_attr(feature = "web", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
        pub enum $name {
            $($(#[$inner])* #[cfg_attr(feature = "web", serde(rename = $text))] $value),+
        }

        impl $name {
            pub fn name(self) -> &'static str {
                match self { $(Self::$value => $text),+ }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($text => Some(Self::$value),)+ _ => None }
            }
        }
    };
}

named!(Track { Mic = "mic", System = "system" });
named!(CaptureMode { App = "app", Browser = "browser", All = "all", MicOnly = "mic_only" });
named!(
    /// How the call's sound is played out. Only `Headphones` is treated as echo-free.
    OutputRoute { Speakers = "speakers", Headphones = "headphones", Unknown = "unknown" }
);
named!(MeetingState {
    Recording = "recording",
    Paused = "paused",
    Stopping = "stopping",
    Processing = "processing",
    Ready = "ready",
    Failed = "failed",
});
named!(Warning {
    /// Nothing but zeros. On the call's track, run the check in PRD 11.9 G before saying why.
    NoSound = "no_sound",
    MicTooQuiet = "mic_too_quiet",
    /// The app should restart this track's capture.
    ClockWrong = "clock_wrong",
    DiskLow = "disk_low",
    TimeLimitSoon = "time_limit_soon",
});

named!(
    /// How Tamil words are shown (VIEW-11).
    Letters { Tamil = "tamil", Tanglish = "tanglish" }
);

impl Track {
    pub const ALL: [Track; 2] = [Track::Mic, Track::System];
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct StartOptions {
    pub title: String,
    pub source_app: Option<String>,
    pub mode: CaptureMode,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub source_app: Option<String>,
    pub mode: Option<CaptureMode>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub duration_ms: i64,
    pub state: MeetingState,
    pub error_code: Option<String>,
    /// In Trash since then.
    pub deleted_at: Option<i64>,
    /// False once its recording was deleted.
    pub has_audio: bool,
    /// Those who spoke and have a name, the user first.
    pub people: Vec<String>,
    /// How many speakers have no name yet, without those who hardly spoke (NAM-15).
    pub unnamed: u32,
    pub folder_id: Option<String>,
    pub tags: Vec<String>,
    /// From the calendar. Only to suggest names.
    pub invited: Vec<String>,
    /// Edits that don't fit the newest transcript. It isn't used until the user answers with
    /// `use_new_transcript`.
    pub lost_edits: u32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Settings {
    /// 1 to 4.
    pub max_hours: u32,
    pub consent_given: bool,
    pub letters: Letters,
    pub shortcut: String,
    /// Delete recordings after this many days. 0 keeps them.
    pub keep_audio_days: u32,
    /// `None` means the "backups" folder beside the database.
    pub backup_folder: Option<String>,
    pub backup_audio: bool,
    /// Mark words the model wasn't sure of (VIEW-9).
    pub show_unclear: bool,
    /// Offer to record when a call starts.
    pub detect_calls: bool,
    pub auto_start: bool,
    /// Apps that are never offered (DET-7), by the system's id for them.
    pub never_ask: Vec<String>,
    /// Show meetings from this computer's calendars.
    pub calendar: bool,
    /// Stars what was just said. Works only while recording.
    pub star_shortcut: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_hours: 2,
            consent_given: false,
            letters: Letters::Tamil,
            shortcut: if cfg!(windows) {
                // Win+Alt+M is taken by Windows' own Game Bar.
                "Control+Alt+K"
            } else {
                "Alt+M"
            }
            .into(),
            keep_audio_days: 0,
            backup_folder: None,
            backup_audio: false,
            show_unclear: true,
            detect_calls: true,
            auto_start: false,
            never_ask: vec![],
            calendar: false,
            star_shortcut: "Alt+S".into(),
        }
    }
}

/// A stretch where a track was really lost, to show in the transcript.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Gap {
    pub track: Track,
    /// A fixed code, such as "sleep" or "device".
    pub reason: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

named!(
    /// Why a speaker has their name (NAM-7). Earlier ones win.
    NameSource { User = "user", Window = "window", Voice = "voice", Remaining = "remaining" }
);

/// One voice in one meeting.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Speaker {
    pub id: String,
    /// The person's name, or `label` if nobody knows it.
    pub name: String,
    /// "You" or "Speaker 2".
    pub label: String,
    pub person_id: Option<String>,
    pub is_you: bool,
    pub source: Option<NameSource>,
    /// 0 to 1, if the name came from a saved voice.
    pub likeness: Option<f32>,
    pub talked_ms: i64,
    /// The user asked to remember this voice from this meeting.
    pub remembered: bool,
    /// Up to two people with a similar voice.
    pub suggestions: Vec<Suggestion>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Suggestion {
    pub person_id: String,
    pub likeness: f32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// Tells apart people with the same name, such as "college".
    pub note: Option<String>,
    pub is_you: bool,
    pub meetings: u32,
    pub has_voice: bool,
}

/// The user's answer to "Who is this?".
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(
        tag = "kind",
        rename_all = "camelCase",
        rename_all_fields = "camelCase"
    )
)]
pub enum WhoIs {
    Known {
        person_id: String,
    },
    New {
        name: String,
        note: Option<String>,
    },
    Me,
    /// Not the person Kural named.
    Nobody,
}

/// A stretch of the meeting to listen to.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Clip {
    pub start_ms: i64,
    pub end_ms: i64,
}

/// Encrypts saved voices with a key from the system's own store, such as the Keychain.
/// `None` means the key can't be used, and then no voice is saved or recognised.
#[cfg_attr(feature = "uniffi", uniffi::export(with_foreign))]
pub trait VoiceLock: Send + Sync {
    fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>>;
    fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>>;
}

/// One line of a transcript, in the letters asked for.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Line {
    pub id: String,
    /// A person's name, "You" or "Speaker 2".
    pub speaker: String,
    pub speaker_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// The model couldn't make sense of this part, so `text` is empty.
    pub failed: bool,
    /// Someone else was talking at the same time.
    pub overlap: bool,
    /// Not what the model wrote: edited, corrected by the dictionary, or partly hidden echo.
    pub changed: bool,
    /// The words the model wasn't sure of, counted between spaces from 0.
    pub unclear: Vec<u32>,
}

/// A line for editing, always in the letters it is saved in.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct LineText {
    pub text: String,
    /// What the model wrote.
    pub original: String,
}

/// Something `search` found.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Hit {
    pub meeting_id: String,
    pub title: String,
    pub started_at: i64,
    /// `None` when the meeting's title, folder, a tag, a person in it or the notes matched.
    pub line_id: Option<String>,
    /// `text` is from the user's notes.
    pub in_notes: bool,
    pub speaker: Option<String>,
    pub start_ms: i64,
    pub text: String,
}

/// A starred moment of a meeting.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Moment {
    pub id: String,
    pub meeting_id: String,
    pub title: String,
    pub started_at: i64,
    pub at_ms: i64,
    /// `None` until there is a transcript.
    pub line_id: Option<String>,
    pub speaker: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub meetings: u32,
    /// New meetings with one of these titles go here by themselves.
    pub titles: Vec<String>,
}

/// A word in the user's dictionary.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Term {
    pub id: String,
    pub term: String,
    pub misheard: Vec<String>,
    /// It came from an edit the user made.
    pub learned: bool,
}

/// One correction inside an edit.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct WordChange {
    pub from: String,
    pub to: String,
}

named!(ExportFormat { Markdown = "md", Text = "txt", Srt = "srt" });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Backup {
    pub path: String,
    /// The day it was made, such as "2026-12-30".
    pub day: String,
}

/// What a backup holds, after it was opened and checked.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct BackupCheck {
    pub meetings: u32,
    pub lines: u32,
}

/// Bytes used, and how the backups are doing.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Storage {
    pub recordings: u64,
    pub database: u64,
    pub models: u64,
    pub last_backup: Option<i64>,
    /// The last try didn't work, for example because the disk isn't connected.
    pub backup_failed: bool,
}

/// The helper programs that run the models, with the arguments each one needs.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Helpers {
    pub speech: Vec<String>,
    pub voices: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Level {
    pub track: Track,
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
}

/// 16 kHz sound for playback, one list per track.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Sound {
    pub mic: Vec<i16>,
    pub system: Vec<i16>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(
        tag = "kind",
        rename_all = "camelCase",
        rename_all_fields = "camelCase"
    )
)]
pub enum Event {
    RecordingState {
        meeting_id: String,
        state: MeetingState,
        /// Set when Kural stopped by itself: "time_limit", "disk_full" or "disk_error".
        reason: Option<String>,
    },
    AudioLevel {
        level: Level,
    },
    TrackWarning {
        track: Option<Track>,
        warning: Warning,
        /// False when the problem has gone away.
        active: bool,
    },
    /// How much of the sound has been transcribed, from 0 to 1.
    ProcessingProgress {
        meeting_id: String,
        done: f32,
    },
    MeetingReady {
        meeting_id: String,
    },
    MeetingFailed {
        meeting_id: String,
        error_code: String,
    },
    /// A voice the user asked to remember is saved, or there wasn't enough clear sound.
    VoiceRemembered {
        person_id: String,
        saved: bool,
    },
}

/// Called from the engine's own threads. Return quickly.
#[cfg_attr(feature = "uniffi", uniffi::export(with_foreign))]
pub trait Listener: Send + Sync {
    fn on_event(&self, event: Event);
}

#[derive(Debug, thiserror::Error)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Error), uniffi(flat_error))]
pub enum Error {
    #[error("Kural is already open")]
    AlreadyOpen,
    #[error("a recording is already running")]
    AlreadyRecording,
    #[error("nothing is being recorded")]
    NotRecording,
    #[error("the user hasn't seen the consent screen")]
    ConsentNeeded,
    #[error("no such meeting")]
    NoSuchMeeting,
    #[error("that isn't possible for this meeting now")]
    NotNow,
    #[error("no such person or speaker")]
    NoSuchPerson,
    #[error("a name needs 1 to 100 letters")]
    BadName,
    #[error("the sound isn't clear enough to know this voice")]
    UnclearVoice,
    #[error("the voice helper or the key for saved voices isn't available")]
    VoicesUnavailable,
    #[error("the text is empty or too long")]
    BadText,
    #[error("the backup folder can't be used")]
    BackupFolder,
    #[error("that file isn't a whole Kural backup")]
    BadBackup,
    #[error("that setting isn't allowed")]
    BadSetting,
    #[error("the database was made by a newer version of Kural")]
    NewerDatabase,
    #[error("file problem: {0}")]
    File(#[from] std::io::Error),
    #[error("database problem: {0}")]
    Database(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
