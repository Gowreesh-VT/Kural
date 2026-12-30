//! Level meters, and noticing when a track has gone silent (REC-8, REC-9, REC-19).

use std::time::{Duration, Instant};

use crate::{Level, Track, Warning};

const LEVEL_EVERY: Duration = Duration::from_millis(67);
/// Leaves time to run the tap check in PRD 11.9 G within REC-9's 10 seconds.
const ZEROS_FOR: Duration = Duration::from_secs(6);
const QUIET_FOR: Duration = Duration::from_secs(30);
const QUIET_DBFS: f32 = -70.0;
const FLOOR_DBFS: f32 = -100.0;

fn dbfs(value: f32) -> f32 {
    (20.0 * (value / 32768.0).log10()).max(FLOOR_DBFS)
}

pub struct Monitor {
    track: Track,
    peak: u16,
    energy: f64,
    count: u64,
    last_level: Instant,
    last_sound: Instant,
    last_loud: Instant,
    zeros: bool,
    quiet: bool,
}

impl Monitor {
    pub fn new(track: Track, now: Instant) -> Self {
        Self {
            track,
            peak: 0,
            energy: 0.0,
            count: 0,
            last_level: now,
            last_sound: now,
            last_loud: now,
            zeros: false,
            quiet: false,
        }
    }

    /// Returns a level when one is due.
    pub fn hear(&mut self, audio: &[i16], now: Instant) -> Option<Level> {
        let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        let energy: f64 = audio.iter().map(|&s| f64::from(s).powi(2)).sum();
        self.peak = self.peak.max(peak);
        self.energy += energy;
        self.count += audio.len() as u64;
        if peak > 0 {
            self.last_sound = now;
        }
        if dbfs((energy / audio.len().max(1) as f64).sqrt() as f32) >= QUIET_DBFS {
            self.last_loud = now;
        }
        if now - self.last_level < LEVEL_EVERY {
            return None;
        }
        let level = Level {
            track: self.track,
            rms_dbfs: dbfs((self.energy / self.count.max(1) as f64).sqrt() as f32),
            peak_dbfs: dbfs(f32::from(self.peak)),
        };
        (self.peak, self.energy, self.count, self.last_level) = (0, 0.0, 0, now);
        Some(level)
    }

    /// Warnings that have just started or just ended. Call about twice a second.
    pub fn check(&mut self, now: Instant) -> Vec<(Warning, bool)> {
        let zeros = now - self.last_sound >= ZEROS_FOR;
        // Only the microphone: a quiet call is normal. Zeros already have their own warning.
        let quiet = self.track == Track::Mic && !zeros && now - self.last_loud >= QUIET_FOR;
        let mut changed = Vec::new();
        if zeros != self.zeros {
            changed.push((Warning::NoSound, zeros));
        }
        if quiet != self.quiet {
            changed.push((Warning::MicTooQuiet, quiet));
        }
        (self.zeros, self.quiet) = (zeros, quiet);
        changed
    }

    /// Starts the timers again, for example after sleep (REC-21).
    pub fn restart(&mut self, now: Instant) {
        (self.last_sound, self.last_loud) = (now, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, seconds: f32) -> Instant {
        start + Duration::from_secs_f32(seconds)
    }

    #[test]
    fn warns_about_zeros_in_time_and_clears() {
        let t = Instant::now();
        let mut monitor = Monitor::new(Track::System, t);
        monitor.hear(&[0; 1600], after(t, 5.0));
        assert!(monitor.check(after(t, 5.0)).is_empty());
        assert_eq!(monitor.check(after(t, 6.5)), [(Warning::NoSound, true)]);
        assert!(monitor.check(after(t, 7.0)).is_empty(), "only says it once");
        monitor.hear(&[0, 3, 0], after(t, 8.0));
        assert_eq!(monitor.check(after(t, 8.0)), [(Warning::NoSound, false)]);
    }

    #[test]
    fn a_nearly_dead_mic_warns_but_a_quiet_call_does_not() {
        let t = Instant::now();
        for (track, expected) in [(Track::Mic, 1), (Track::System, 0)] {
            let mut monitor = Monitor::new(track, t);
            let mut warnings = 0;
            for i in 0..400 {
                let now = after(t, i as f32 / 10.0);
                monitor.hear(&[3, -3], now); // about -81 dBFS
                warnings += monitor.check(now).len();
            }
            assert_eq!(warnings, expected);
        }
    }

    #[test]
    fn sleep_does_not_count_as_silence() {
        let t = Instant::now();
        let mut monitor = Monitor::new(Track::Mic, t);
        monitor.restart(after(t, 3600.0));
        assert!(monitor.check(after(t, 3601.0)).is_empty());
    }

    #[test]
    fn levels_are_limited_and_correct() {
        let t = Instant::now();
        let mut monitor = Monitor::new(Track::Mic, t);
        let levels: Vec<_> = (1..=1000)
            .filter_map(|i| monitor.hear(&[16384, -16384], after(t, i as f32 / 100.0)))
            .collect();
        assert!((100..=150).contains(&levels.len()), "{}", levels.len());
        assert!((levels[0].rms_dbfs + 6.02).abs() < 0.05);
        assert!((levels[0].peak_dbfs + 6.02).abs() < 0.05);
    }
}
