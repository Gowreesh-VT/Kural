//! Recording with WASAPI, Windows' own way to reach sound.

mod devices;
mod stream;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

use crate::packets::Packets;
use crate::{App, Listener, Microphone, Output, Source, Track, apps};
use stream::{Stream, Target};

/// Looks for changed devices and apps this often. A change counts when it is still there the next
/// time, so that a Bluetooth headset can finish connecting (REC-22).
const LOOK_MS: f64 = 750.0;
/// A microphone that gives nothing at all for this long has stopped.
const STUCK_MS: f64 = 3000.0;
/// If a loop takes this long, the PC was asleep.
const SLEPT_MS: f64 = 2500.0;
const RETRY_MS: f64 = 1000.0;

/// Milliseconds on the clock that WASAPI uses for its packets. It goes on during sleep.
fn now_ms() -> f64 {
    let (mut count, mut rate) = (0, 0);
    // Safety: both only write to these numbers, and never fail on Windows XP or later.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut rate);
    }
    count as f64 * 1000.0 / rate.max(1) as f64
}

/// Windows' objects may be used on this thread while this exists.
struct Com;

impl Com {
    fn new() -> Self {
        // Safety: undone when this is dropped, on the same thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // Safety: see `new`.
        unsafe { CoUninitialize() };
    }
}

/// Runs on a thread of its own, because a screen's thread uses Windows' objects differently.
fn apart<T: Send + Default>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        s.spawn(|| {
            let _com = Com::new();
            work()
        })
        .join()
        .unwrap_or_default()
    })
}

/// Can one app be recorded by itself? Only on Windows 11 (REC-14).
pub fn one_app_works() -> bool {
    windows_version::OsVersion::current().build >= 20348
}

/// Apps that use sound now, call apps first.
pub fn call_apps() -> Vec<App> {
    apart(|| found().into_iter().map(|x| x.app).collect())
}

pub fn current_call() -> Option<App> {
    apart(|| apps::current(&found()).map(|x| x.app.clone()))
}

pub fn microphones() -> Vec<Microphone> {
    apart(|| devices::microphones().unwrap_or_default())
}

/// How sound is played out now.
pub fn output() -> Output {
    apart(|| Some(devices::output())).unwrap_or(Output::Unknown)
}

fn found() -> Vec<apps::Found> {
    apps::find(
        &devices::processes(),
        &devices::sounds().unwrap_or_default(),
        std::process::id(),
    )
}

struct Wanted {
    source: Source,
    microphone: Option<String>,
    restart: [bool; 2],
}

struct Shared {
    wanted: Mutex<Wanted>,
    stop: AtomicBool,
    to: Arc<dyn Listener>,
}

impl Shared {
    fn wanted(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records until it is dropped, and starts either track again when devices or apps change.
pub struct Recorder {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Recorder {
    /// `microphone` is an id from `microphones`, or `None` for the one Windows uses for calls.
    pub fn start(source: Source, microphone: Option<String>, to: Arc<dyn Listener>) -> Self {
        let shared = Arc::new(Shared {
            wanted: Mutex::new(Wanted {
                source,
                microphone,
                restart: [false; 2],
            }),
            stop: AtomicBool::new(false),
            to,
        });
        let threads = [Track::Mic, Track::Call]
            .into_iter()
            .filter_map(|track| {
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name("kural-capture".into())
                    .spawn(move || {
                        let _com = Com::new();
                        Runner::new(&shared, track).run();
                    })
                    .ok()
            })
            .collect();
        Self { shared, threads }
    }

    pub fn change_source(&self, source: Source) {
        self.shared.wanted().source = source;
    }

    pub fn change_microphone(&self, id: Option<String>) {
        self.shared.wanted().microphone = id;
    }

    pub fn restart(&self, track: Track) {
        self.shared.wanted().restart[track as usize] = true;
    }
}

impl Drop for Recorder {
    /// Returns once the last sound has been handed over.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Records one track.
struct Runner<'a> {
    shared: &'a Shared,
    track: Track,
    open: Option<(Target, Stream)>,
    packets: Packets,
    /// Something else to record, seen at the last look.
    changed: Option<Target>,
    source: Source,
    using: Option<Source>,
    output: Option<Output>,
    code: Option<&'static str>,
    looked: f64,
    tried: f64,
    heard: f64,
}

impl<'a> Runner<'a> {
    fn new(shared: &'a Shared, track: Track) -> Self {
        let source = shared.wanted().source.clone();
        Self {
            shared,
            track,
            open: None,
            packets: Packets::default(),
            changed: None,
            source,
            using: None,
            output: None,
            code: None,
            looked: f64::MIN,
            tried: f64::MIN,
            heard: 0.0,
        }
    }

    fn run(mut self) {
        if self.track == Track::Mic {
            // Safety: only sets a flag for this thread. Keeps the PC awake (REC-10).
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        }
        let mut last = now_ms();
        while !self.shared.stop.load(Ordering::Relaxed) {
            let now = now_ms();
            if now - last > SLEPT_MS {
                self.lose("sleep");
            }
            last = now;
            if now - self.looked >= LOOK_MS {
                self.looked = now;
                self.look();
            }
            if self.open.is_none() {
                // Windows may take a while to give a device back.
                std::thread::sleep(Duration::from_millis(50));
                if now - self.tried >= RETRY_MS {
                    self.tried = now;
                    self.start();
                }
                continue;
            }
            self.read();
        }
        self.read();
        self.flush();
        // Safety: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }

    /// What this track should record now, and what to call it.
    fn target(&self) -> (Option<Target>, Source) {
        let own = std::process::id();
        if self.track == Track::Mic {
            let id = self.shared.wanted().microphone.clone();
            let found = devices::microphone(id.as_deref()).map(Target::Microphone);
            return (found, Source::Nothing);
        }
        let everything = || {
            let target = if one_app_works() {
                Some(Target::AllBut(own))
            } else {
                devices::speakers().map(Target::Speakers)
            };
            (target, Source::Everything)
        };
        match &self.source {
            Source::Nothing => (None, Source::Nothing),
            Source::App(app) if one_app_works() => match apps::place(&devices::processes(), app) {
                Some(root) => (Some(Target::App(root)), self.source.clone()),
                None => everything(),
            },
            _ => everything(),
        }
    }

    fn look(&mut self) {
        let (source, restart) = {
            let mut wanted = self.shared.wanted();
            let restart = std::mem::take(&mut wanted.restart[self.track as usize]);
            (wanted.source.clone(), restart)
        };
        if self.track == Track::Call {
            if source != self.source {
                self.source = source;
                self.lose("source_changed");
                (self.tried, self.changed) = (f64::MIN, None);
            }
            let output = devices::output();
            if self.output != Some(output) {
                self.output = Some(output);
                self.shared.to.output(output);
            }
        }
        if restart {
            self.lose("device");
            return;
        }
        let Some((open, _)) = &self.open else {
            return;
        };
        let (wanted, _) = self.target();
        if wanted.as_ref() == Some(open) {
            self.changed = None;
        } else if wanted.is_some() && wanted == self.changed {
            self.changed = None;
            self.lose(match self.track {
                Track::Mic => "device",
                Track::Call => "app_restarted",
            });
            self.tried = f64::MIN;
        } else {
            self.changed = wanted;
        }
    }

    fn start(&mut self) {
        let (target, using) = self.target();
        if self.track == Track::Call && self.using.as_ref() != Some(&using) {
            self.using = Some(using.clone());
            self.shared.to.using(using.clone());
        }
        let Some(target) = target else {
            let code = match self.track {
                Track::Mic => Some("no_microphone"),
                Track::Call if using == Source::Nothing => None,
                Track::Call => Some("no_speakers"),
            };
            return self.say(code);
        };
        match Stream::open(&target) {
            Ok(stream) => {
                self.open = Some((target, stream));
                self.heard = now_ms();
                self.say(None);
            }
            Err(error) => self.say(Some(match (self.track, stream::is_refused(&error)) {
                (Track::Mic, true) => "microphone_refused",
                (Track::Mic, false) => "microphone_failed",
                (Track::Call, _) => "system_sound_failed",
            })),
        }
    }

    fn read(&mut self) {
        let Some((_, stream)) = &self.open else {
            return;
        };
        let (packets, to, track) = (&mut self.packets, &self.shared.to, self.track);
        let mut any = false;
        let result = stream.read(|audio, start_ms| {
            any = true;
            packets.add(audio, start_ms, now_ms(), |end, audio| {
                to.sound(track, end, audio);
            });
        });
        let now = now_ms();
        if any {
            self.heard = now;
        } else if now - self.heard > 200.0 {
            self.flush();
        }
        // The call's track may give nothing while nobody speaks.
        let stuck = self.track == Track::Mic && now - self.heard > STUCK_MS;
        if result.is_err() || stuck {
            self.lose("device");
        }
    }

    fn flush(&mut self) {
        let (to, track) = (&self.shared.to, self.track);
        self.packets.flush(|end, audio| to.sound(track, end, audio));
    }

    fn lose(&mut self, reason: &'static str) {
        self.flush();
        if self.open.take().is_some() {
            self.shared.to.interrupted(self.track, reason);
        }
    }

    fn say(&mut self, code: Option<&'static str>) {
        if self.code != code {
            self.code = code;
            self.shared.to.broken(self.track, code);
        }
    }
}
