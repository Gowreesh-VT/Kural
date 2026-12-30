//! Records the microphone and the call's sound on Windows, as two tracks. Knows nothing of the
//! engine or the screens, so its rules can be tested on any computer.

// Elsewhere, only the tests use the rules.
#![cfg_attr(not(windows), allow(dead_code))]

mod apps;
mod outputs;
mod packets;

#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
pub use wasapi::{Recorder, call_apps, current_call, microphones, one_app_works, output};

#[cfg(not(windows))]
mod elsewhere;
#[cfg(not(windows))]
pub use elsewhere::{Recorder, call_apps, current_call, microphones, one_app_works, output};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Mic,
    Call,
}

/// An app whose sound can be recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// The name of its program, in small letters, such as "zoom.exe".
    pub id: String,
    pub name: String,
    /// Other tabs may be heard as well (REC-16).
    pub is_browser: bool,
}

/// What to record besides the microphone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    App(App),
    Everything,
    /// Talking in person (REC-13).
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

/// How the call's sound is played out. Only `Headphones` counts as free of echo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Speakers,
    Headphones,
    Unknown,
}

/// Called from the recorder's own threads, never from Windows' real-time audio thread. Windows
/// keeps a second of sound for us, so nothing is lost if a call takes a moment.
pub trait Listener: Send + Sync + 'static {
    /// 16 kHz sound, one channel. `end_ms` is when its last sample was captured, on one clock for
    /// both tracks that goes on during sleep.
    fn sound(&self, track: Track, end_ms: f64, audio: Vec<i16>);
    /// The track was really lost for a moment. `reason` is a fixed code.
    fn interrupted(&self, track: Track, reason: &'static str);
    /// What is really being recorded, which may be more than was asked for.
    fn using(&self, source: Source);
    /// A fixed code, or `None` when it works again.
    fn broken(&self, track: Track, code: Option<&'static str>);
    fn output(&self, output: Output);
}
