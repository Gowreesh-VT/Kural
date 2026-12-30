//! Starting, pausing and stopping, and what the pages show meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use capture::{App, Output, Recorder, Source};
use kural_engine::{
    CaptureMode, Engine, Event, Meeting, MeetingState, OutputRoute, StartOptions, Track, Warning,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use ts_rs::TS;

use crate::kural::{Answer, Kural, describe, lock};
use crate::{News, tray};

const NOT_NOW: &str = "That isn't possible right now.";
/// How much of the user's voice is needed to know it.
const SAMPLE: Duration = Duration::from_secs(10);
/// A shorter recording may have been a slip (REC-23).
const SHORT_MS: i64 = 10_000;

/// What to record besides the microphone, as the pages see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Choice {
    App {
        id: String,
        name: String,
        is_browser: bool,
    },
    Everything,
    Nothing,
}

impl Choice {
    fn app_name(&self) -> Option<String> {
        match self {
            Self::App { name, .. } => Some(name.clone()),
            _ => None,
        }
    }

    fn mode(&self) -> CaptureMode {
        match self {
            Self::App {
                is_browser: true, ..
            } => CaptureMode::Browser,
            Self::App { .. } => CaptureMode::App,
            Self::Everything => CaptureMode::All,
            Self::Nothing => CaptureMode::MicOnly,
        }
    }
}

impl From<App> for Choice {
    fn from(app: App) -> Self {
        Self::App {
            id: app.id,
            name: app.name,
            is_browser: app.is_browser,
        }
    }
}

impl From<Source> for Choice {
    fn from(source: Source) -> Self {
        match source {
            Source::App(app) => app.into(),
            Source::Everything => Self::Everything,
            Source::Nothing => Self::Nothing,
        }
    }
}

impl From<Choice> for Source {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::App {
                id,
                name,
                is_browser,
            } => Self::App(App {
                id,
                name,
                is_browser,
            }),
            Choice::Everything => Self::Everything,
            Choice::Nothing => Self::Nothing,
        }
    }
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct Mic {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    Mic,
    Call,
    Disk,
    Time,
}

/// Something the user should know about the recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
    pub serious: bool,
}

/// The recording that is going on.
#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub id: String,
    pub title: String,
    pub paused: bool,
    /// What is really being recorded besides the microphone.
    pub using: Choice,
    /// What the user or Kural chose. If it can't be recorded, `using` is everything.
    pub asked: Choice,
    /// Recorded before `since`, which is a time like `Date.now()`.
    pub before_ms: i64,
    pub since: i64,
    pub notices: Vec<Notice>,
}

impl Live {
    fn put(&mut self, kind: NoticeKind, notice: Option<(&str, bool)>) {
        self.notices.retain(|x| x.kind != kind);
        self.notices.extend(notice.map(|(text, serious)| Notice {
            kind,
            text: text.into(),
            serious,
        }));
    }
}

#[derive(Default)]
pub struct Recording {
    live: Mutex<Option<Live>>,
    /// Never dropped while `live` is locked: its threads may be waiting for that.
    recorder: Mutex<Option<Recorder>>,
    /// Held while a recording starts, pauses or stops, so those can't overlap.
    acting: Mutex<()>,
    levels: Mutex<[f32; 2]>,
    /// The pill is asking whether to discard a short recording.
    pub asking: AtomicBool,
}

impl Recording {
    pub fn change_microphone(&self, id: Option<String>) {
        if let Some(recorder) = &*lock(&self.recorder) {
            recorder.change_microphone(id);
        }
    }

    fn silence(&self) {
        let recorder = lock(&self.recorder).take();
        drop(recorder);
    }
}

pub fn call_apps() -> Vec<Choice> {
    capture::call_apps().into_iter().map(Into::into).collect()
}

pub fn microphones() -> Vec<Mic> {
    let all = capture::microphones().into_iter();
    all.map(|x| Mic {
        id: x.id,
        name: x.name,
    })
    .collect()
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |x| x.as_millis() as i64)
}

fn track(track: capture::Track) -> Track {
    match track {
        capture::Track::Mic => Track::Mic,
        capture::Track::Call => Track::System,
    }
}

fn route(output: Output) -> OutputRoute {
    match output {
        Output::Speakers => OutputRoute::Speakers,
        Output::Headphones => OutputRoute::Headphones,
        Output::Unknown => OutputRoute::Unknown,
    }
}

/// Brings sound to the engine, which only puts it in a queue, and news to the app.
struct Ears {
    app: AppHandle,
    engine: Arc<Engine>,
}

impl capture::Listener for Ears {
    fn sound(&self, from: capture::Track, end_ms: f64, audio: Vec<i16>) {
        self.engine.push_audio(track(from), end_ms, audio);
    }

    fn interrupted(&self, lost: capture::Track, reason: &'static str) {
        self.engine.track_interrupted(track(lost), reason.into());
    }

    fn using(&self, source: Source) {
        let using = Choice::from(source);
        let changed = self.app.state::<Kural>().change_live(|live| {
            let changed = live.using != using;
            live.using = using.clone();
            changed
        });
        if changed == Some(true) {
            let _ = self.engine.change_source(using.app_name(), using.mode());
        }
    }

    fn broken(&self, broken: capture::Track, code: Option<&'static str>) {
        let kind = match broken {
            capture::Track::Mic => NoticeKind::Mic,
            capture::Track::Call => NoticeKind::Call,
        };
        let text = code.map(|code| match code {
            "no_microphone" => "No microphone is connected. Trying again…",
            "microphone_refused" => {
                "Windows doesn't let Kural use the microphone. Allow desktop apps to use it in Settings, under Privacy & security, Microphone."
            }
            "microphone_failed" => "The microphone won't start. Trying again…",
            "no_speakers" => "No speakers or headphones are connected, so the call can't be heard. Trying again…",
            _ => "Windows won't give Kural the call's sound. Trying again…",
        });
        let app = self.app.state::<Kural>();
        app.change_live(|live| live.put(kind, text.map(|text| (text, true))));
    }

    fn output(&self, output: Output) {
        self.engine.set_output_route(route(output));
    }
}

/// Keeps ten seconds of the user's voice, only in memory.
#[derive(Default)]
struct Sample(Mutex<Vec<i16>>);

impl capture::Listener for Sample {
    fn sound(&self, from: capture::Track, _: f64, audio: Vec<i16>) {
        if from == capture::Track::Mic {
            lock(&self.0).extend(audio);
        }
    }
    fn interrupted(&self, _: capture::Track, _: &'static str) {}
    fn using(&self, _: Source) {}
    fn broken(&self, _: capture::Track, _: Option<&'static str>) {}
    fn output(&self, _: Output) {}
}

impl Kural {
    pub fn live(&self) -> Option<Live> {
        lock(&self.recording.live).clone()
    }

    fn change_live<T>(&self, change: impl FnOnce(&mut Live) -> T) -> Option<T> {
        let mut live = lock(&self.recording.live);
        let result = change(live.as_mut()?);
        let now = live.clone();
        drop(live);
        self.tell(News::Live { live: now });
        Some(result)
    }

    fn set_live(&self, new: Option<Live>) {
        *lock(&self.recording.live) = new.clone();
        *lock(&self.recording.levels) = [-100.0; 2];
        tray::show(self, new.is_some());
        self.tell(News::Live { live: new });
        self.tell(News::Changed);
        self.show_pill();
    }

    fn listen(&self, engine: &Arc<Engine>, source: &Choice) {
        let ears = Arc::new(Ears {
            app: self.app.clone(),
            engine: engine.clone(),
        });
        let recorder = Recorder::start(source.clone().into(), self.prefs().microphone, ears);
        *lock(&self.recording.recorder) = Some(recorder);
    }

    /// Without `from`, it looks for the call that is going on.
    pub fn record(&self, from: Option<Choice>) -> Answer<()> {
        let _acting = self.recording.acting.try_lock().map_err(|_| NOT_NOW)?;
        if self.live().is_some() {
            return Err(NOT_NOW.into());
        }
        let engine = self.engine()?;
        let source = from.unwrap_or_else(find_call);
        let title = match source {
            Choice::Nothing => "In-person meeting",
            _ => "Untitled meeting",
        };
        engine.set_output_route(route(capture::output()));
        let options = StartOptions {
            title: title.into(),
            source_app: source.app_name(),
            mode: source.mode(),
        };
        let id = engine.start_recording(options).map_err(|e| describe(&e))?;
        self.begin(&engine, id, title.into(), source, 0);
        Ok(())
    }

    /// Adds to a finished meeting (REC-12).
    pub fn record_more(&self, meeting_id: &str) -> Answer<()> {
        let _acting = self.recording.acting.try_lock().map_err(|_| NOT_NOW)?;
        if self.live().is_some() {
            return Err(NOT_NOW.into());
        }
        let engine = self.engine()?;
        let meeting = engine.meeting(meeting_id).map_err(|e| describe(&e))?;
        let source = match meeting.mode {
            Some(CaptureMode::MicOnly) => Choice::Nothing,
            _ => find_call(),
        };
        engine.set_output_route(route(capture::output()));
        let resumed = engine.resume_recording(meeting.id.clone());
        resumed.map_err(|e| describe(&e))?;
        if meeting.mode != Some(source.mode()) {
            let _ = engine.change_source(source.app_name(), source.mode());
        }
        self.begin(
            &engine,
            meeting.id,
            meeting.title,
            source,
            meeting.duration_ms,
        );
        Ok(())
    }

    fn begin(&self, engine: &Arc<Engine>, id: String, title: String, source: Choice, before: i64) {
        self.set_live(Some(Live {
            id,
            title,
            paused: false,
            using: source.clone(),
            asked: source.clone(),
            before_ms: before,
            since: now(),
            notices: vec![],
        }));
        self.listen(engine, &source);
    }

    /// The pill has its answer.
    pub fn close_pill(&self) {
        self.recording.asking.store(false, Ordering::Relaxed);
        self.show_pill();
    }

    pub fn change_source(&self, to: &Choice) -> Answer<()> {
        self.change_live(|live| live.asked = to.clone());
        if let Some(recorder) = &*lock(&self.recording.recorder) {
            recorder.change_source(to.clone().into());
        }
        Ok(())
    }

    pub fn pause_or_resume(&self) -> Answer<()> {
        let _acting = self.recording.acting.try_lock().map_err(|_| NOT_NOW)?;
        let live = self.live().ok_or(NOT_NOW)?;
        let engine = self.engine()?;
        if live.paused {
            engine.set_output_route(route(capture::output()));
            engine.resume_recording(live.id).map_err(|e| describe(&e))?;
            self.change_live(|live| (live.paused, live.since) = (false, now()));
            self.listen(&engine, &live.asked);
        } else {
            self.recording.silence();
            engine.pause_recording().map_err(|e| describe(&e))?;
            self.change_live(|live| {
                live.before_ms += now() - live.since;
                live.paused = true;
                live.notices.clear();
            });
        }
        Ok(())
    }

    pub fn stop(&self) -> Answer<Option<Meeting>> {
        let _acting = self.recording.acting.lock();
        if self.live().is_none() {
            return Ok(None);
        }
        let engine = self.engine()?;
        self.recording.silence();
        let result = engine.stop_recording();
        let short = matches!(&result, Ok(x) if x.duration_ms < SHORT_MS);
        self.recording.asking.store(short, Ordering::Relaxed);
        self.set_live(None);
        drop(engine);
        let meeting = result.map_err(|e| describe(&e))?;
        self.tell(News::Stopped {
            meeting: meeting.clone(),
        });
        self.use_new_models();
        Ok(Some(meeting))
    }

    /// The shortcut, the tray and the pill.
    pub fn toggle(&self) {
        if self.settings().is_ok_and(|x| !x.consent_given) {
            return self.show_window(); // It shows the welcome pages.
        }
        let result = match self.live() {
            Some(_) => self.stop().map(|_| ()),
            None => self.record(None),
        };
        if let Err(text) = result {
            self.show_window();
            self.say(text);
        }
    }

    pub fn sample_my_voice(&self) -> Answer<()> {
        let _acting = self.recording.acting.try_lock().map_err(|_| NOT_NOW)?;
        if self.live().is_some() {
            return Err(NOT_NOW.into());
        }
        let engine = self.engine()?;
        let sample = Arc::new(Sample::default());
        let recorder = Recorder::start(Source::Nothing, self.prefs().microphone, sample.clone());
        std::thread::sleep(SAMPLE);
        drop(recorder);
        let audio = std::mem::take(&mut *lock(&sample.0));
        let result = engine.save_my_voice(audio).map_err(|e| describe(&e));
        self.tell(News::Changed);
        result
    }

    /// What the engine says. Comes on the engine's own threads, so it must be quick and may not
    /// wait for the engine.
    pub fn heard(&self, event: Event) {
        match event {
            Event::AudioLevel { level } => {
                let mut levels = lock(&self.recording.levels);
                levels[level.track as usize] = level.rms_dbfs;
                let [mic, call] = *levels;
                drop(levels);
                if level.track == Track::Mic {
                    self.tell(News::Level { mic, call });
                }
            }
            Event::RecordingState {
                meeting_id,
                state,
                reason: Some(reason),
            } if !matches!(state, MeetingState::Recording | MeetingState::Paused) => {
                self.stopped_by_itself(meeting_id, &reason);
            }
            Event::RecordingState { .. } => self.tell(News::Changed),
            Event::TrackWarning {
                track,
                warning,
                active,
            } => self.warn(track, warning, active),
            Event::ProcessingProgress { meeting_id, done } => {
                self.tell(News::Progress { meeting_id, done });
            }
            Event::MeetingReady { meeting_id } => self.tell(News::Ready { meeting_id }),
            Event::MeetingFailed { .. } => self.tell(News::Changed),
            Event::VoiceRemembered { saved, .. } => {
                self.tell(News::Changed);
                if !saved {
                    self.say("They are named, but there wasn't enough clear speech to remember their voice. Try again from a meeting where they talk more.");
                }
            }
        }
    }

    /// Kural reached a limit. The sound is already saved.
    fn stopped_by_itself(&self, meeting: String, reason: &str) {
        let (app, reason) = (self.app.clone(), reason.to_owned());
        std::thread::spawn(move || {
            let kural = app.state::<Kural>();
            if kural.live().is_none_or(|live| live.id != meeting) {
                return;
            }
            kural.recording.silence();
            kural.set_live(None);
            let hours = kural.settings().map_or(2, |x| x.max_hours);
            kural.show_window();
            kural.say(match reason.as_str() {
                "time_limit" => format!("Kural stopped recording at your {hours}-hour limit. Everything is saved."),
                "disk_full" => "Kural stopped recording because the disk is almost full. Everything so far is saved.".into(),
                _ => "Kural stopped recording because it couldn't write to the disk. Everything so far is saved.".into(),
            });
            kural.use_new_models();
        });
    }

    fn warn(&self, track: Option<Track>, warning: Warning, active: bool) {
        use NoticeKind::{Call, Disk, Mic, Time};
        if warning == Warning::ClockWrong {
            let track = match track {
                Some(Track::Mic) => capture::Track::Mic,
                Some(Track::System) => capture::Track::Call,
                None => return,
            };
            if active && let Some(recorder) = &*lock(&self.recording.recorder) {
                recorder.restart(track);
            }
            return;
        }
        let (kind, text, serious) = match (warning, track) {
            (Warning::NoSound, Some(Track::System)) => (Call, "No sound from the call yet.", false),
            (Warning::NoSound, _) => (
                Mic,
                "Your microphone is giving no sound. Is it muted or switched off?",
                true,
            ),
            (Warning::MicTooQuiet, _) => (
                Mic,
                "Your microphone is almost silent. Try another one in Settings.",
                true,
            ),
            (Warning::DiskLow, _) => (Disk, "Less than 2 GB is free on this PC.", true),
            _ => (
                Time,
                "Recording stops in 5 minutes, at your time limit.",
                false,
            ),
        };
        self.change_live(|live| {
            if kind != Call || live.using != Choice::Nothing {
                live.put(kind, active.then_some((text, serious)));
            }
        });
    }

    /// A call needs the memory more than a transcript does.
    pub fn watch_memory(&self) {
        if self.live().is_some()
            && let Ok(engine) = self.engine()
        {
            engine.go_easy(crate::memory().is_some_and(|x| x.used_percent >= 92));
        }
    }

    /// Meetings recorded before the models came are written now.
    pub fn use_new_models(&self) {
        let missing = !self.can_transcribe.load(Ordering::Relaxed);
        if missing && self.live().is_none() && self.has_models() {
            self.open();
        }
    }
}

fn find_call() -> Choice {
    capture::current_call().map_or(Choice::Everything, Into::into)
}
