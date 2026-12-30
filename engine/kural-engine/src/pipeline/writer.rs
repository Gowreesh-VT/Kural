//! Writes both tracks to disk. It runs on its own thread, and touches only audio files, so
//! nothing else in the engine can make it wait.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use super::aligner::{Placement, TrackAligner};
use super::monitor::Monitor;
use super::segment;
use super::wav::WavWriter;
use crate::{Gap, Level, SAMPLE_RATE, SAMPLES_PER_MS, Track, Warning};

const FILE_SAMPLES: i64 = 30 * SAMPLE_RATE as i64;
const TICK: Duration = Duration::from_millis(500);
const DISK_EVERY: Duration = Duration::from_secs(5);
const DISK_WARN: u64 = 2_000_000_000;
const DISK_STOP: u64 = 500_000_000;
const WARN_BEFORE_LIMIT_MS: i64 = 5 * 60 * 1000;
/// REC-21: a bigger jump of the wall clock than this means the computer slept.
const SLEPT: Duration = Duration::from_millis(2000);

pub enum Message {
    Audio {
        track: Track,
        captured_end_ms: f64,
        audio: Vec<i16>,
    },
    /// The app lost this track for a while. The next gap in it gets this reason.
    Interrupted {
        track: Track,
        reason: String,
    },
    Stop,
}

/// What the writer tells the engine. None of these may block.
pub enum Report {
    Level(Level),
    Warning {
        track: Option<Track>,
        warning: Warning,
        active: bool,
    },
    /// The recording must stop now. The writer keeps going until it is told to.
    MustStop(StopReason),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StopReason {
    TimeLimit,
    DiskFull,
    DiskError,
}

pub struct Writer<F: FnMut(Report)> {
    folder: PathBuf,
    aligner: TrackAligner,
    tracks: [TrackFile; 2],
    monitors: [Monitor; 2],
    /// Samples this segment may still hold, or `None` for no limit.
    limit: Option<i64>,
    warned_limit: bool,
    warned_disk: bool,
    stopping: bool,
    last_disk: Option<Instant>,
    clocks: (Instant, SystemTime),
    free_space: fn(&Path) -> io::Result<u64>,
    report: F,
}

struct TrackFile {
    track: Track,
    active: bool,
    file: Option<WavWriter>,
    number: usize,
    position: i64,
    interrupted: Option<String>,
    dropped: i64,
}

impl TrackFile {
    fn new(track: Track, active: bool) -> Self {
        Self {
            track,
            active,
            file: None,
            number: 0,
            position: 0,
            interrupted: None,
            dropped: 0,
        }
    }

    fn close(&mut self) -> io::Result<()> {
        match self.file.take() {
            Some(mut file) => file.flush(),
            None => Ok(()),
        }
    }

    fn write(&mut self, folder: &Path, mut audio: &[i16]) -> io::Result<()> {
        while !audio.is_empty() {
            let file = match &mut self.file {
                Some(file) => file,
                None => {
                    let name = segment::file_name(self.track, self.number, self.position);
                    self.number += 1;
                    self.file.insert(WavWriter::create(&folder.join(name))?)
                }
            };
            let room = (FILE_SAMPLES - file.samples() as i64) as usize;
            let (now, rest) = audio.split_at(room.min(audio.len()));
            file.write(now)?;
            self.position += now.len() as i64;
            audio = rest;
            if now.len() == room {
                self.close()?;
            }
        }
        Ok(())
    }

    fn write_silence(&mut self, folder: &Path, mut samples: i64) -> io::Result<()> {
        static QUIET: [i16; 16_000] = [0; 16_000];
        while samples > 0 {
            let now = samples.min(QUIET.len() as i64);
            self.write(folder, &QUIET[..now as usize])?;
            samples -= now;
        }
        Ok(())
    }
}

impl<F: FnMut(Report)> Writer<F> {
    /// `tracks` are the ones this recording will have; only those are watched for silence.
    pub fn new(folder: PathBuf, tracks: &[Track], limit_ms: Option<i64>, report: F) -> Self {
        let now = Instant::now();
        Self {
            folder,
            aligner: TrackAligner::default(),
            tracks: Track::ALL.map(|t| TrackFile::new(t, tracks.contains(&t))),
            monitors: Track::ALL.map(|t| Monitor::new(t, now)),
            limit: limit_ms.map(|ms| ms * SAMPLES_PER_MS),
            warned_limit: false,
            warned_disk: false,
            stopping: false,
            last_disk: None,
            clocks: (now, SystemTime::now()),
            free_space: |path| fs4::available_space(path),
            report,
        }
    }

    pub fn run(mut self, inbox: Receiver<Message>) {
        loop {
            let result = match inbox.recv_timeout(TICK) {
                Ok(Message::Audio {
                    track,
                    captured_end_ms,
                    audio,
                }) => self.audio(track, captured_end_ms, &audio),
                Ok(Message::Interrupted { track, reason }) => self.interrupted(track, reason),
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            if result.is_err() {
                self.must_stop(StopReason::DiskError);
            }
            self.tick(Instant::now(), SystemTime::now());
        }
        self.finish();
    }

    fn audio(&mut self, track: Track, captured_end_ms: f64, audio: &[i16]) -> io::Result<()> {
        if let Some(level) = self.monitors[track as usize].hear(audio, Instant::now()) {
            (self.report)(Report::Level(level));
        }
        let file = &mut self.tracks[track as usize];
        let before = file.position;
        let gap = match self.aligner.place(track, captured_end_ms, audio) {
            Placement::Append { pad, audio } => {
                file.write_silence(&self.folder, pad)?;
                file.write(&self.folder, audio)?;
                pad
            }
            Placement::NewFile { start, gap, audio } => {
                file.close()?;
                file.position = start;
                file.write(&self.folder, audio)?;
                gap
            }
            Placement::Drop => {
                file.dropped += audio.len() as i64;
                if file.dropped > i64::from(SAMPLE_RATE) {
                    file.dropped = 0;
                    file.interrupted = Some("clock".into());
                    (self.report)(Report::Warning {
                        track: Some(track),
                        warning: Warning::ClockWrong,
                        active: true,
                    });
                }
                return Ok(());
            }
        };
        file.dropped = 0;
        if gap > 0
            && let Some(reason) = file.interrupted.take()
        {
            segment::add_gap(
                &self.folder,
                &Gap {
                    track,
                    reason,
                    start_ms: segment::to_ms(before),
                    end_ms: segment::to_ms(before + gap),
                },
            )?;
        }
        Ok(())
    }

    fn interrupted(&mut self, track: Track, reason: String) -> io::Result<()> {
        let file = &mut self.tracks[track as usize];
        file.interrupted.get_or_insert(reason);
        self.monitors[track as usize].restart(Instant::now());
        match &mut file.file {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }

    fn tick(&mut self, now: Instant, wall: SystemTime) {
        self.watch_for_sleep(now, wall);
        for i in 0..2 {
            let file = &mut self.tracks[i];
            if let Some(wav) = &mut file.file
                && wav.flush_if_due().is_err()
            {
                self.must_stop(StopReason::DiskError);
            }
            if self.tracks[i].active {
                for (warning, active) in self.monitors[i].check(now) {
                    let track = Some(self.tracks[i].track);
                    (self.report)(Report::Warning {
                        track,
                        warning,
                        active,
                    });
                }
            }
        }
        self.watch_limit();
        if self.last_disk.is_none_or(|at| now - at >= DISK_EVERY) {
            self.last_disk = Some(now);
            self.watch_disk();
        }
    }

    fn watch_for_sleep(&mut self, now: Instant, wall: SystemTime) {
        let awake = now - self.clocks.0;
        let passed = wall.duration_since(self.clocks.1).unwrap_or(awake);
        self.clocks = (now, wall);
        // On a Mac, `Instant` stops during sleep and the wall clock doesn't.
        if passed.saturating_sub(awake) > SLEPT {
            for file in &mut self.tracks {
                file.interrupted = Some("sleep".into());
            }
            for monitor in &mut self.monitors {
                monitor.restart(now);
            }
        }
    }

    fn watch_limit(&mut self) {
        let Some(limit) = self.limit else { return };
        let left = limit - self.tracks[0].position.max(self.tracks[1].position);
        if left <= WARN_BEFORE_LIMIT_MS * SAMPLES_PER_MS && !self.warned_limit {
            self.warned_limit = true;
            (self.report)(Report::Warning {
                track: None,
                warning: Warning::TimeLimitSoon,
                active: true,
            });
        }
        if left <= 0 {
            self.must_stop(StopReason::TimeLimit);
        }
    }

    fn watch_disk(&mut self) {
        // Not knowing is no reason to stop a recording.
        let Ok(free) = (self.free_space)(&self.folder) else {
            return;
        };
        if free < DISK_STOP {
            self.must_stop(StopReason::DiskFull);
        } else if (free < DISK_WARN) != self.warned_disk {
            self.warned_disk = !self.warned_disk;
            (self.report)(Report::Warning {
                track: None,
                warning: Warning::DiskLow,
                active: self.warned_disk,
            });
        }
    }

    fn must_stop(&mut self, reason: StopReason) {
        if !self.stopping {
            self.stopping = true;
            (self.report)(Report::MustStop(reason));
        }
    }

    /// Whatever can't be saved here is repaired from the folder afterwards.
    fn finish(&mut self) {
        let end = self.tracks[0].position.max(self.tracks[1].position);
        for file in &mut self.tracks {
            let _ = file.close();
            if let Some(reason) = file.interrupted.take()
                && file.active
                && file.position < end
            {
                let _ = segment::add_gap(
                    &self.folder,
                    &Gap {
                        track: file.track,
                        reason,
                        start_ms: segment::to_ms(file.position),
                        end_ms: segment::to_ms(end),
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::pipeline::segment::{gaps, length, read_track, scan};

    const SECOND: usize = SAMPLE_RATE as usize;

    /// Sends 100 ms blocks for the given seconds. Each sample is the second it was captured in.
    fn send<F: FnMut(Report)>(w: &mut Writer<F>, track: Track, seconds: std::ops::Range<i64>) {
        for i in seconds.start * 10..seconds.end * 10 {
            let block = [(i / 10 + 1) as i16; 1600];
            w.audio(track, ((i + 1) * 100) as f64, &block).unwrap();
        }
    }

    #[test]
    fn both_tracks_line_up_after_a_six_minute_dropout() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Writer::new(dir.path().into(), &Track::ALL, None, |_| {});
        for minute in 0..15 {
            send(&mut w, Track::System, minute * 60..(minute + 1) * 60);
            if !(3..9).contains(&minute) {
                send(&mut w, Track::Mic, minute * 60..(minute + 1) * 60);
            } else if minute == 3 {
                w.interrupted(Track::Mic, "device".into()).unwrap();
            }
        }
        w.finish();

        let files = scan(dir.path()).unwrap();
        assert!(files.iter().all(|f| f.samples <= FILE_SAMPLES));
        assert_eq!(length(&files), 15 * 60 * SECOND as i64);
        for second in [0, 179, 540, 700, 899] {
            for track in Track::ALL {
                let audio = read_track(&files, track, second * SECOND as i64, SECOND).unwrap();
                assert!(audio.iter().all(|&s| s == second as i16 + 1), "{second}");
            }
        }
        let quiet = read_track(&files, Track::Mic, 300 * SECOND as i64, SECOND).unwrap();
        assert!(quiet.iter().all(|&s| s == 0));
        let found = gaps(dir.path()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start_ms, found[0].end_ms), (180_000, 540_000));
        assert_eq!(found[0].reason, "device");
    }

    #[test]
    fn a_quiet_app_is_not_a_gap_but_a_lost_track_is() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Writer::new(dir.path().into(), &Track::ALL, None, |_| {});
        send(&mut w, Track::Mic, 0..60);
        send(&mut w, Track::System, 20..25);
        w.interrupted(Track::System, "app_restarted".into())
            .unwrap();
        w.finish();
        let found = gaps(dir.path()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start_ms, found[0].end_ms), (25_000, 60_000));
    }

    fn reports() -> (Rc<RefCell<Vec<Report>>>, impl FnMut(Report)) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let copy = seen.clone();
        (seen, move |r| copy.borrow_mut().push(r))
    }

    #[test]
    fn sleep_marks_a_gap_on_both_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Writer::new(dir.path().into(), &Track::ALL, None, |_| {});
        send(&mut w, Track::Mic, 0..2);
        send(&mut w, Track::System, 0..2);
        let (now, wall) = w.clocks;
        // An audio stall while awake moves both clocks. Sleep moves only the wall clock.
        w.tick(now + Duration::from_secs(9), wall + Duration::from_secs(10));
        assert!(w.tracks.iter().all(|t| t.interrupted.is_none()));
        w.tick(
            now + Duration::from_secs(10),
            wall + Duration::from_secs(70),
        );
        send(&mut w, Track::Mic, 62..63);
        send(&mut w, Track::System, 62..63);
        w.finish();
        let found = gaps(dir.path()).unwrap();
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .all(|g| g.reason == "sleep" && g.start_ms == 2000)
        );
    }

    #[test]
    fn warns_before_the_time_limit_then_asks_to_stop_once() {
        let dir = tempfile::tempdir().unwrap();
        let (seen, report) = reports();
        let mut w = Writer::new(dir.path().into(), &Track::ALL, Some(600_000), report);
        w.free_space = |_| Ok(u64::MAX);
        let mut stopped_at = None;
        let mut warned_at = None;
        for second in 0..605 {
            send(&mut w, Track::Mic, second..second + 1);
            send(&mut w, Track::System, second..second + 1);
            let (now, wall) = w.clocks;
            w.tick(now, wall);
            for report in seen.borrow_mut().drain(..) {
                match report {
                    Report::MustStop(StopReason::TimeLimit) => {
                        assert!(stopped_at.replace(second).is_none());
                    }
                    Report::Warning {
                        warning: Warning::TimeLimitSoon,
                        ..
                    } => assert!(warned_at.replace(second).is_none()),
                    _ => {}
                }
            }
        }
        assert_eq!((warned_at, stopped_at), (Some(299), Some(599)));
    }

    #[test]
    fn warns_and_stops_when_the_disk_fills() {
        let dir = tempfile::tempdir().unwrap();
        let (seen, report) = reports();
        let mut w = Writer::new(dir.path().into(), &Track::ALL, None, report);
        w.free_space = |_| Ok(1_500_000_000);
        w.watch_disk();
        w.watch_disk();
        assert!(matches!(
            seen.borrow_mut().drain(..).as_slice(),
            [Report::Warning {
                warning: Warning::DiskLow,
                active: true,
                ..
            }]
        ));
        w.free_space = |_| Ok(400_000_000);
        w.watch_disk();
        w.watch_disk();
        assert!(matches!(
            seen.borrow().as_slice(),
            [Report::MustStop(StopReason::DiskFull)]
        ));
    }
}
