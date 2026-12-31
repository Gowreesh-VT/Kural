use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};

use crate::pipeline::segment;
use crate::pipeline::transcriber::read_both;
use crate::pipeline::writer::{Message, Report, StopReason, Writer};
use crate::processing::{self, Processor};
use crate::store::{Segment, Store, now_ms};
use crate::{
    CaptureMode, Error, Event, Gap, Helpers, Letters, Line, Listener, Meeting, MeetingState,
    OutputRoute, Result, SAMPLES_PER_MS, Settings, Sound, StartOptions, Track, VoiceLock,
};

/// Below this, the app asks whether to keep the recording.
const SHORT_MS: i64 = 10_000;

#[cfg_attr(feature = "uniffi", derive(uniffi::Object))]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) root: PathBuf,
    pub(crate) store: Mutex<Store>,
    /// Held while a recording starts, pauses or stops, so those can't overlap.
    pub(crate) session: Mutex<Option<Session>>,
    /// Kept apart from `session`, so sound never waits for a start or stop to finish.
    inbox: Mutex<Option<Sender<Message>>>,
    /// Current audio output route reported by the capture layer.
    output_route: Mutex<OutputRoute>,
    /// The computer is too hot or short of memory to transcribe during a call.
    pub(crate) struggling: AtomicBool,
    /// Meetings recorded only on headphones since Kural opened. Any other may hold echo.
    headphones_only: Mutex<HashSet<String>>,
    jobs: Sender<String>,
    /// Starts the helper that knows voices.
    pub(crate) voices: Vec<String>,
    pub(crate) voice_lock: Option<Arc<dyn VoiceLock>>,
    /// Held while voices are being saved, so only one helper does that.
    pub(crate) saving_voices: Mutex<()>,
    pub(crate) listener: Arc<dyn Listener>,
    _lock: File,
}

pub(crate) struct Session {
    meeting: String,
    source: StartOptions,
    /// `None` while paused.
    running: Option<(Segment, JoinHandle<()>)>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// Without `helpers`, meetings are recorded but not transcribed.
    ///
    /// Without `voice_lock`, no voice is saved or recognised.
    ///
    /// Opens the folder, repairs any recording a crash cut short, and continues unfinished work.
    #[cfg_attr(feature = "uniffi", uniffi::constructor)]
    pub fn open(
        folder: String,
        helpers: Option<Helpers>,
        voice_lock: Option<Arc<dyn VoiceLock>>,
        listener: Arc<dyn Listener>,
    ) -> Result<Arc<Self>> {
        let root = PathBuf::from(folder);
        fs::create_dir_all(root.join("meetings"))?;
        // Two engines would each "repair" the other's live recording.
        let lock_file = File::create(root.join("kural.lock"))?;
        lock_file.try_lock().map_err(|_| Error::AlreadyOpen)?;

        let store = Store::open(&root.join("kural.db"))?;
        let (jobs, todo) = channel();
        let inner = Arc::new(Inner {
            root,
            store: Mutex::new(store),
            session: Mutex::new(None),
            inbox: Mutex::new(None),
            output_route: Mutex::new(OutputRoute::Unknown),
            struggling: AtomicBool::new(false),
            headphones_only: Mutex::default(),
            jobs,
            voices: helpers
                .as_ref()
                .map(|h| h.voices.clone())
                .unwrap_or_default(),
            voice_lock,
            saving_voices: Mutex::default(),
            listener,
            _lock: lock_file,
        });
        inner.recover()?;
        let weak = Arc::downgrade(&inner);
        let shared = Mutex::new(helpers.and_then(Processor::new));
        thread::Builder::new()
            .name("kural-processing".into())
            .spawn(move || processing::run(&weak, &todo, &shared))?;
        inner.save_voices();
        Ok(Arc::new(Self { inner }))
    }

    pub fn start_recording(&self, options: StartOptions) -> Result<String> {
        let mut session = lock(&self.inner.session);
        if session.is_some() {
            return Err(Error::AlreadyRecording);
        }
        let meeting = {
            let mut store = lock(&self.inner.store);
            if !store.settings()?.consent_given {
                return Err(Error::ConsentNeeded);
            }
            store.add_meeting(&options, now_ms())?
        };
        if *lock(&self.inner.output_route) == OutputRoute::Headphones {
            lock(&self.inner.headphones_only).insert(meeting.clone());
        }
        self.inner
            .begin(&mut session, meeting.clone(), options, true)?;
        Ok(meeting)
    }

    /// Starts a meeting from a sound file. Hand over its sound with `push_audio` on the
    /// microphone's track, as if from one microphone in a room, then call `stop_recording`.
    /// The time limit doesn't count.
    pub fn start_import(&self, title: &str, started_at: i64) -> Result<String> {
        let mut session = lock(&self.inner.session);
        if session.is_some() {
            return Err(Error::AlreadyRecording);
        }
        let options = StartOptions {
            title: title.into(),
            source_app: None,
            mode: CaptureMode::MicOnly,
        };
        let meeting = lock(&self.inner.store).add_meeting(&options, started_at)?;
        self.inner
            .begin(&mut session, meeting.clone(), options, false)?;
        Ok(meeting)
    }

    /// Hands over captured sound: 16 kHz, one channel, about 100 ms at a time. Never blocks on
    /// the disk or the database. Sound that arrives while nothing is recording is ignored.
    ///
    /// `captured_end_ms` is when the last sample was captured, from one clock for both tracks.
    /// That clock must keep counting during sleep (on a Mac, `mach_continuous_time`).
    /// Never call this from the real-time audio thread.
    pub fn push_audio(&self, track: Track, captured_end_ms: f64, audio: Vec<i16>) {
        self.inner.send(Message::Audio {
            track,
            captured_end_ms,
            audio,
        });
    }

    /// Says that a track really was lost for a moment, so its next gap is shown to the user.
    /// `reason` is a fixed code such as "device" or "app_restarted".
    pub fn track_interrupted(&self, track: Track, reason: String) {
        let reason = reason
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        self.inner.send(Message::Interrupted { track, reason });
    }

    /// While this is on, a call isn't transcribed until it ends (TRN-9). Recording isn't affected.
    pub fn go_easy(&self, struggling: bool) {
        self.inner.struggling.store(struggling, Ordering::Relaxed);
    }

    /// Reports how the call's sound is played out so echo cancellation can adapt.
    pub fn set_output_route(&self, route: OutputRoute) {
        *lock(&self.inner.output_route) = route;
        if route != OutputRoute::Headphones
            && let Some(session) = &*lock(&self.inner.session)
        {
            lock(&self.inner.headphones_only).remove(&session.meeting);
        }
    }

    /// The user picked another app to record.
    pub fn change_source(&self, source_app: Option<String>, mode: CaptureMode) -> Result<()> {
        let mut session = lock(&self.inner.session);
        let session = session.as_mut().ok_or(Error::NotRecording)?;
        lock(&self.inner.store).set_source(&session.meeting, source_app.as_deref(), mode)?;
        session.source.source_app = source_app;
        session.source.mode = mode;
        Ok(())
    }

    pub fn pause_recording(&self) -> Result<()> {
        let (meeting, segment, thread) = {
            let mut session = lock(&self.inner.session);
            let session = session.as_mut().ok_or(Error::NotRecording)?;
            let Some((segment, thread)) = session.running.take() else {
                return Err(Error::NotNow);
            };
            (session.meeting.clone(), segment, thread)
        };
        if let Some(inbox) = lock(&self.inner.inbox).take() {
            let _ = inbox.send(Message::Stop);
        }
        let _ = thread.join();
        self.inner.save_segment(&meeting, &segment)?;
        self.inner.set_state(&meeting, MeetingState::Paused, None)
    }

    /// Continues the paused recording, or adds to a finished meeting.
    pub fn resume_recording(&self, meeting_id: String) -> Result<()> {
        let mut session = lock(&self.inner.session);
        let options = match &*session {
            Some(s) if s.meeting != meeting_id || s.running.is_some() => {
                return Err(Error::AlreadyRecording);
            }
            Some(s) => s.source.clone(),
            None => {
                let meeting = self.meeting(&meeting_id)?;
                // The transcript is made from the whole recording.
                if !meeting.has_audio {
                    return Err(Error::NotNow);
                }
                StartOptions {
                    title: meeting.title,
                    source_app: meeting.source_app,
                    mode: meeting.mode.unwrap_or(CaptureMode::All),
                }
            }
        };
        self.inner.begin(&mut session, meeting_id, options, true)
    }

    pub fn stop_recording(&self) -> Result<Meeting> {
        let id = self.inner.stop(None)?;
        self.meeting(&id)
    }

    /// Tries a failed meeting again, finishes one that a crash cut short, or transcribes one
    /// that was recorded before the models were there.
    pub fn retry_meeting(&self, meeting_id: String) -> Result<()> {
        let Meeting {
            state, has_audio, ..
        } = self.meeting(&meeting_id)?;
        let mut store = lock(&self.inner.store);
        let untouched = state == MeetingState::Ready && !store.has_transcript(&meeting_id)?;
        if !has_audio || state != MeetingState::Failed && !untouched {
            return Err(Error::NotNow);
        }
        store.forget_failures(&meeting_id)?;
        store.again(&meeting_id)?;
        drop(store);
        self.inner.queue(meeting_id);
        Ok(())
    }

    /// Deletes a recording of under 10 seconds for good. Anything longer is refused.
    pub fn discard_short_recording(&self, meeting_id: String) -> Result<()> {
        let session = lock(&self.inner.session);
        if session.as_ref().is_some_and(|s| s.meeting == meeting_id)
            || self.meeting(&meeting_id)?.duration_ms >= SHORT_MS
        {
            return Err(Error::NotNow);
        }
        self.inner.delete_for_good(&meeting_id)
    }

    /// Newest first.
    pub fn list_meetings(&self) -> Result<Vec<Meeting>> {
        lock(&self.inner.store).meetings()
    }

    pub fn meeting(&self, meeting_id: &str) -> Result<Meeting> {
        lock(&self.inner.store)
            .meeting(meeting_id)?
            .ok_or(Error::NoSuchMeeting)
    }

    /// Reads up to 30 seconds for playback. Shorter at the end of the meeting.
    pub fn read_sound(&self, meeting_id: &str, from_ms: i64, length_ms: i64) -> Result<Sound> {
        self.inner.read_sound(meeting_id, from_ms, length_ms)
    }

    /// The transcript, in Tamil script or Tanglish. Empty until the meeting is ready.
    pub fn transcript(&self, meeting_id: &str, letters: Letters) -> Result<Vec<Line>> {
        lock(&self.inner.store).lines(meeting_id, letters)
    }

    /// Parts of the meeting where sound was lost, in time order.
    pub fn gaps(&self, meeting_id: &str) -> Result<Vec<Gap>> {
        lock(&self.inner.store).gaps(meeting_id)
    }

    /// `Name: text` for the chosen lines, or for all of them if none are given (VIEW-6).
    pub fn copy_text(
        &self,
        meeting_id: &str,
        line_ids: Vec<String>,
        letters: Letters,
    ) -> Result<String> {
        let mut out = String::new();
        let mut speaker = None;
        for line in self.transcript(meeting_id, letters)? {
            if line.failed || !(line_ids.is_empty() || line_ids.contains(&line.id)) {
                continue;
            }
            if speaker.as_ref() == Some(&line.speaker) {
                out.push(' ');
            } else {
                if speaker.is_some() {
                    out.push('\n');
                }
                out.push_str(&line.speaker);
                out.push_str(": ");
                speaker = Some(line.speaker);
            }
            out.push_str(&line.text);
        }
        Ok(out)
    }

    pub fn settings(&self) -> Result<Settings> {
        lock(&self.inner.store).settings()
    }

    pub fn save_settings(&self, settings: Settings) -> Result<()> {
        if !(1..=4).contains(&settings.max_hours) || settings.keep_audio_days > 3650 {
            return Err(Error::BadSetting);
        }
        lock(&self.inner.store).save_settings(&settings)
    }
}

impl Drop for Engine {
    /// Quitting mid-recording keeps everything recorded so far.
    fn drop(&mut self) {
        let _ = self.inner.stop(None);
    }
}

impl Inner {
    pub(crate) fn folder(&self, meeting: &str) -> PathBuf {
        self.root.join("meetings").join(meeting)
    }

    pub(crate) fn segment_folder(&self, meeting: &str, segment: &Segment) -> PathBuf {
        self.folder(meeting)
            .join(format!("segment-{}", segment.position))
    }

    pub(crate) fn read_sound(
        &self,
        meeting_id: &str,
        from_ms: i64,
        length_ms: i64,
    ) -> Result<Sound> {
        let duration = self.length_now(meeting_id)?.max(0);
        let from = from_ms.clamp(0, duration);
        let to = from
            .saturating_add(length_ms.clamp(0, 30_000))
            .min(duration);
        let mut sound = Sound {
            mic: vec![0; ((to - from) * SAMPLES_PER_MS) as usize],
            system: vec![0; ((to - from) * SAMPLES_PER_MS) as usize],
        };
        let segments = lock(&self.store).segments(meeting_id)?;
        for (i, part) in segments.iter().enumerate() {
            let end = segments.get(i + 1).map_or(duration, |next| next.offset_ms);
            let (start, end) = (from.max(part.offset_ms), to.min(end));
            if start >= end {
                continue;
            }
            let folder = self.segment_folder(meeting_id, part);
            let inside = (start - part.offset_ms) * SAMPLES_PER_MS;
            let count = ((end - start) * SAMPLES_PER_MS) as usize;
            let [mic, system] = read_both(&folder, inside, count)?;
            let at = ((start - from) * SAMPLES_PER_MS) as usize;
            sound.mic[at..at + mic.len()].copy_from_slice(&mic);
            sound.system[at..at + system.len()].copy_from_slice(&system);
        }
        Ok(sound)
    }

    pub(crate) fn may_echo(&self, meeting: &str) -> bool {
        !lock(&self.headphones_only).contains(meeting)
    }

    /// The database learns a segment's length when it ends, so look at the files while it runs.
    pub(crate) fn length_now(&self, meeting: &str) -> Result<i64> {
        let store = lock(&self.store);
        let known = store
            .meeting(meeting)?
            .ok_or(Error::NoSuchMeeting)?
            .duration_ms;
        let Some(last) = store.segments(meeting)?.pop() else {
            return Ok(known);
        };
        drop(store);
        let folder = self.segment_folder(meeting, &last);
        if !folder.exists() {
            return Ok(known);
        }
        let running = segment::to_ms(segment::length(&segment::scan(&folder)?));
        Ok(known.max(last.offset_ms + running))
    }

    /// The meeting and segment being recorded now.
    pub(crate) fn live(&self) -> Option<(String, Segment)> {
        let session = lock(&self.session);
        let session = session.as_ref()?;
        let (segment, _) = session.running.as_ref()?;
        Some((session.meeting.clone(), segment.clone()))
    }

    pub(crate) fn is_live(&self, segment: &Segment) -> bool {
        self.live().is_some_and(|(_, live)| live.id == segment.id)
    }

    fn send(&self, message: Message) {
        if let Some(inbox) = &*lock(&self.inbox) {
            let _ = inbox.send(message);
        }
    }

    /// The meeting being recorded, even while it is paused.
    pub(crate) fn session_meeting(&self) -> Option<String> {
        lock(&self.session).as_ref().map(|s| s.meeting.clone())
    }

    pub(crate) fn queue(&self, meeting: String) {
        let _ = self.jobs.send(meeting);
    }

    fn set_state(&self, meeting: &str, state: MeetingState, reason: Option<&str>) -> Result<()> {
        lock(&self.store).set_state(meeting, state, None)?;
        self.tell_state(meeting, state, reason);
        Ok(())
    }

    fn tell_state(&self, meeting: &str, state: MeetingState, reason: Option<&str>) {
        self.listener.on_event(Event::RecordingState {
            meeting_id: meeting.to_owned(),
            state,
            reason: reason.map(str::to_owned),
        });
    }

    fn begin(
        self: &Arc<Self>,
        session: &mut Option<Session>,
        meeting: String,
        source: StartOptions,
        limited: bool,
    ) -> Result<()> {
        let meeting_id = {
            let (segment, max_hours) = {
                let mut store = lock(&self.store);
                (store.add_segment(&meeting)?, store.settings()?.max_hours)
            };
            let folder = self.segment_folder(&meeting, &segment);
            fs::create_dir_all(&folder)?;

            let tracks: &[Track] = match source.mode {
                CaptureMode::MicOnly => &[Track::Mic],
                _ => &Track::ALL,
            };
            let limit = i64::from(max_hours) * 3_600_000 - segment.offset_ms;
            // A finished meeting that already used up its time gets the full time again.
            let limit = if limit > 0 {
                limit
            } else {
                limit + segment.offset_ms
            };
            let weak = Arc::downgrade(self);
            let listener = self.listener.clone();
            let writer =
                Writer::new(
                    folder,
                    tracks,
                    limited.then_some(limit),
                    move |report| match report {
                        Report::Level(level) => listener.on_event(Event::AudioLevel { level }),
                        Report::Warning {
                            track,
                            warning,
                            active,
                        } => listener.on_event(Event::TrackWarning {
                            track,
                            warning,
                            active,
                        }),
                        Report::MustStop(reason) => stop_soon(weak.clone(), reason),
                    },
                );
            let (inbox, messages) = channel();
            let thread = thread::Builder::new()
                .name("kural-writer".into())
                .spawn(move || writer.run(messages))?;
            *lock(&self.inbox) = Some(inbox);
            *session = Some(Session {
                meeting: meeting.clone(),
                source,
                running: Some((segment, thread)),
            });
            meeting
        };
        lock(&self.store).set_state(&meeting_id, MeetingState::Recording, None)?;
        Ok(())
    }

    /// Closes the files, then saves what they hold.
    fn end_segment(&self, session: &mut Session) -> Result<()> {
        let Some((segment, thread)) = session.running.take() else {
            return Ok(());
        };
        if let Some(inbox) = lock(&self.inbox).take() {
            let _ = inbox.send(Message::Stop);
        }
        let _ = thread.join();
        self.save_segment(&session.meeting, &segment)
    }

    pub(crate) fn save_segment(&self, meeting: &str, part: &Segment) -> Result<()> {
        let folder = self.segment_folder(meeting, part);
        // The app may have stopped before the folder was made.
        fs::create_dir_all(&folder)?;
        let files = segment::scan_and_repair(&folder)?;
        let gaps = segment::gaps(&folder)?;
        let length = segment::length(&files);
        lock(&self.store).save_segment(part, &files, &gaps, length)
    }

    fn stop(&self, reason: Option<&str>) -> Result<String> {
        let mut session = lock(&self.session).take().ok_or(Error::NotRecording)?;
        self.tell_state(&session.meeting, MeetingState::Stopping, reason);
        let saved = self.end_segment(&mut session);
        let meeting = session.meeting;
        // Even if saving failed, the audio is on disk and processing will look for it again.
        lock(&self.store).stop(&meeting)?;
        self.tell_state(&meeting, MeetingState::Processing, reason);
        self.queue(meeting.clone());
        saved.map(|()| meeting)
    }

    /// True if `id` is safe to join as a single directory component (no traversal).
    pub(crate) fn is_safe_id(id: &str) -> bool {
        let mut parts = Path::new(id).components();
        matches!(parts.next(), Some(Component::Normal(_)))
            && parts.next().is_none()
            && !id.contains('/')
            && !id.contains('\\')
    }

    /// Removes stale temporary files left by a prior crash.
    fn sweep_temp_files(&self) {
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(text) = name.to_str() else { continue };
                let stale = text == "voice.wav"
                    || (text.starts_with("voice-") && text.ends_with(".wav"))
                    || text.starts_with("checking.db")
                    || text.starts_with("checking-")
                    || text.starts_with("restoring.db")
                    || text.starts_with("kural.copying");
                if stale {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Repairs recordings that a crash cut short, and queues unfinished processing.
    pub(crate) fn recover(&self) -> Result<()> {
        self.sweep_temp_files();
        let meetings = lock(&self.store).meetings()?;
        for meeting in meetings {
            match meeting.state {
                MeetingState::Recording | MeetingState::Paused | MeetingState::Stopping => {
                    let segments = lock(&self.store).segments(&meeting.id)?;
                    for part in &segments {
                        if !self
                            .segment_folder(&meeting.id, part)
                            .join(crate::pipeline::segment::ARCHIVE)
                            .exists()
                        {
                            self.save_segment(&meeting.id, part)?;
                        }
                    }
                    lock(&self.store).set_state(
                        &meeting.id,
                        MeetingState::Failed,
                        Some("interrupted"),
                    )?;
                }
                MeetingState::Processing => self.queue(meeting.id),
                // Compression may have been cut short after the transcript was ready.
                MeetingState::Ready => self.queue(meeting.id),
                MeetingState::Failed => {}
            }
        }
        Ok(())
    }
}

/// The writer can't stop itself, because stopping waits for it to end.
fn stop_soon(inner: Weak<Inner>, reason: StopReason) {
    thread::spawn(move || {
        if let Some(inner) = inner.upgrade() {
            let _ = inner.stop(Some(match reason {
                StopReason::TimeLimit => "time_limit",
                StopReason::DiskFull => "disk_full",
                StopReason::DiskError => "disk_error",
            }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_meeting_ids() {
        assert!(Inner::is_safe_id("abc-123"));
        assert!(!Inner::is_safe_id(""));
        assert!(!Inner::is_safe_id(".."));
        assert!(!Inner::is_safe_id("."));
        assert!(!Inner::is_safe_id("../escape"));
        assert!(!Inner::is_safe_id("a/b"));
        assert!(!Inner::is_safe_id("a\\b"));
        assert!(!Inner::is_safe_id("/tmp/abs"));
    }
}
