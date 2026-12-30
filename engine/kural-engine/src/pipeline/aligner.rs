//! Puts both tracks on one timeline (PRD 11.9 B). The start never moves, so a long gap in one
//! track can't push it out of step with the other.

use crate::{SAMPLES_PER_MS, Track};

const DEADBAND: i64 = 20 * SAMPLES_PER_MS;
/// Longer gaps start a new file instead of being filled with silence.
const PAD_CAP: i64 = 300_000 * SAMPLES_PER_MS;

#[derive(Default)]
pub struct TrackAligner {
    start_ms: Option<f64>,
    position: [i64; 2],
}

#[derive(Debug, PartialEq)]
pub enum Placement<'a> {
    /// Write `pad` samples of silence, then the audio.
    Append { pad: i64, audio: &'a [i16] },
    /// Start a new file at `start` samples, then write the audio. Nothing fills `gap`.
    NewFile {
        start: i64,
        gap: i64,
        audio: &'a [i16],
    },
    /// This audio is already on the timeline.
    Drop,
}

impl TrackAligner {
    /// Use a new aligner for each segment.
    pub fn place<'a>(
        &mut self,
        track: Track,
        captured_end_ms: f64,
        audio: &'a [i16],
    ) -> Placement<'a> {
        let len = audio.len() as i64;
        let start_ms = captured_end_ms - len as f64 / SAMPLES_PER_MS as f64;
        let zero = *self.start_ms.get_or_insert(start_ms);
        let target = ((start_ms - zero) * SAMPLES_PER_MS as f64).round() as i64;
        let position = &mut self.position[track as usize];
        let drift = target - *position;

        if drift.abs() <= DEADBAND {
            *position += len;
            Placement::Append { pad: 0, audio }
        } else if drift > PAD_CAP {
            *position = target + len;
            Placement::NewFile {
                start: target,
                gap: drift,
                audio,
            }
        } else if drift > 0 {
            *position = target + len;
            Placement::Append { pad: drift, audio }
        } else if -drift >= len {
            Placement::Drop
        } else {
            *position += len + drift;
            Placement::Append {
                pad: 0,
                audio: &audio[-drift as usize..],
            }
        }
    }

    /// Where the track has reached, in samples.
    #[cfg(test)]
    pub fn position(&self, track: Track) -> i64 {
        self.position[track as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: [i16; 1600] = [1; 1600]; // 100 ms

    /// Runs both tracks for `total_s`, with the mic missing between the two times.
    fn run(total_s: i64, mic_gap_s: std::ops::Range<i64>) -> (TrackAligner, bool) {
        let mut aligner = TrackAligner::default();
        let mut new_file = false;
        for i in 1..=total_s * 10 {
            let end_ms = 5_000.0 + (i * 100) as f64;
            aligner.place(Track::System, end_ms, &BLOCK);
            if !mic_gap_s.contains(&((i - 1) / 10)) {
                let placed = aligner.place(Track::Mic, end_ms, &BLOCK);
                new_file |= matches!(placed, Placement::NewFile { .. });
            }
        }
        (aligner, new_file)
    }

    #[test]
    fn tracks_stay_together_after_short_and_long_gaps() {
        for (gap_s, expect_new_file) in [(290, false), (310, true), (360, true)] {
            let (aligner, new_file) = run(1000, 100..100 + gap_s);
            assert_eq!(new_file, expect_new_file, "{gap_s} s");
            let apart = aligner.position(Track::Mic) - aligner.position(Track::System);
            assert!(apart.abs() <= 20 * SAMPLES_PER_MS, "{gap_s} s: {apart}");
        }
    }

    #[test]
    fn a_slow_clock_never_drifts_past_the_deadband() {
        let mut aligner = TrackAligner::default();
        // 100 parts per million is worse than real hardware: 720 ms over 2 hours.
        for i in 1..=72_000 {
            let real = (i * 100) as f64;
            aligner.place(Track::System, real, &BLOCK);
            aligner.place(Track::Mic, real * 1.0001, &BLOCK);
        }
        let truth = (7_200_000.0 * 1.0001 * 16.0) as i64;
        assert!((aligner.position(Track::Mic) - truth).abs() <= 21 * SAMPLES_PER_MS);
    }

    #[test]
    fn repeated_audio_is_dropped_or_trimmed() {
        let mut aligner = TrackAligner::default();
        aligner.place(Track::Mic, 100.0, &BLOCK);
        assert_eq!(aligner.place(Track::Mic, 100.0, &BLOCK), Placement::Drop);
        let placed = aligner.place(Track::Mic, 150.0, &BLOCK);
        assert!(matches!(placed, Placement::Append { pad: 0, audio } if audio.len() == 800));
    }
}
