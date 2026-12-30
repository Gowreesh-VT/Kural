//! Finds speech and cuts it at pauses. The rules are the ones tested in Phase 0
//! (`eval/data.py`), changed to work while the call is still going on.

use std::ops::Range;

use crate::SAMPLE_RATE;

/// 20 ms.
pub const FRAME: usize = SAMPLE_RATE as usize / 50;
const PAUSE: usize = 15; // 0.3 s
const SHORTEST: usize = 5; // clicks under 0.1 s are ignored
const LONGEST: usize = 1385; // the model takes at most 30 s, and a little is added around it
const LOOK_BACK: usize = 400; // where to cut when nobody pauses
const NOISE_WINDOW: usize = 6000; // 2 minutes
/// About -64 dBFS.
const QUIETEST: u32 = 20;

#[derive(Default)]
pub struct Cutter {
    levels: Vec<u16>,
    /// Everything before this frame has been handed out or was silence.
    done: usize,
}

impl Cutter {
    /// Takes whole frames.
    pub fn hear(&mut self, audio: &[i16]) {
        self.levels
            .extend(audio.as_chunks::<FRAME>().0.iter().map(|frame| {
                let sum: f64 = frame.iter().map(|&s| f64::from(s).powi(2)).sum();
                (sum / FRAME as f64).sqrt() as u16
            }));
    }

    /// Speech louder than steady noise by 6 dB, or the model invents words for the noise.
    fn threshold(&self) -> u32 {
        let from = self
            .levels
            .len()
            .saturating_sub(NOISE_WINDOW)
            .min(self.done);
        let mut ranked = self.levels[from..].to_vec();
        ranked.sort_unstable();
        let at = |part: usize| u32::from(ranked[(ranked.len() * part / 100).min(ranked.len() - 1)]);
        let (floor, top) = (at(5), at(95));
        (floor + (top - floor) * 6 / 100)
            .max(floor * 2)
            .max(QUIETEST)
    }

    /// The pieces that are finished, in samples. At the end of the sound, everything is.
    pub fn take(&mut self, at_end: bool) -> Vec<Range<i64>> {
        if self.done >= self.levels.len() {
            return vec![];
        }
        let threshold = self.threshold();
        let loud = |i: usize| u32::from(self.levels[i]) > threshold;
        let mut spans: Vec<Range<usize>> = Vec::new();
        for i in (self.done..self.levels.len()).filter(|&i| loud(i)) {
            match spans.last_mut() {
                Some(last) if i - last.end <= PAUSE => last.end = i + 1,
                _ => spans.push(i..i + 1),
            }
        }
        let mut pieces: Vec<Range<usize>> = Vec::new();
        let mut open = None;
        for mut span in spans.into_iter().filter(|s| s.len() >= SHORTEST) {
            while span.len() > LONGEST {
                let cut = (span.start + LONGEST - LOOK_BACK..span.start + LONGEST)
                    .min_by_key(|&i| self.levels[i])
                    .unwrap_or(span.start + LONGEST);
                pieces.push(span.start..cut);
                span.start = cut;
            }
            if at_end || span.end + PAUSE < self.levels.len() {
                pieces.push(span);
            } else {
                open = Some(span.start);
            }
        }
        // Keep a little sound on both sides, without running into the neighbour.
        let mut before = self.done;
        let mut out = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let after = pieces
                .get(i + 1)
                .map(|next| next.start)
                .or(open)
                .unwrap_or(self.levels.len());
            let start = piece
                .start
                .saturating_sub(5)
                .max((piece.start + before) / 2);
            let end = (piece.end + 8).min((piece.end + after) / 2);
            out.push((start * FRAME) as i64..(end * FRAME) as i64);
            before = piece.end;
        }
        if at_end {
            self.done = self.levels.len();
        } else if let Some(last) = out.last() {
            self.done = last.end as usize / FRAME;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (seconds, level) parts, as a square wave.
    fn sound(parts: &[(f32, i16)]) -> Vec<i16> {
        parts
            .iter()
            .flat_map(|&(seconds, level)| {
                let frames = (seconds * 50.0).round() as usize;
                (0..frames * FRAME).map(move |i| if i % 2 == 0 { level } else { -level })
            })
            .collect()
    }

    fn cut(parts: &[(f32, i16)]) -> Vec<Range<i64>> {
        let mut cutter = Cutter::default();
        cutter.hear(&sound(parts));
        cutter.take(true)
    }

    #[test]
    fn cuts_at_pauses_and_skips_silence_and_clicks() {
        let pieces = cut(&[
            (1.0, 0),
            (2.0, 3000),
            (0.2, 0),
            (1.0, 3000),
            (0.5, 0),
            (1.0, 3000),
            (1.0, 0),
            (0.06, 9000),
            (1.0, 0),
        ]);
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces[0].start < 16_000 && pieces[0].start > 14_000);
        assert!(pieces[0].end > 16_000 * 42 / 10 && pieces[0].end < 16_000 * 47 / 10);
        assert!(cut(&[(20.0, 0)]).is_empty());
        assert!(cut(&[(20.0, 300)]).is_empty(), "steady noise isn't speech");
    }

    #[test]
    fn speech_without_a_pause_is_cut_where_it_is_quietest() {
        let pieces = cut(&[(4.0, 0), (24.0, 3000), (0.1, 900), (30.0, 3000), (4.0, 0)]);
        assert!(pieces.iter().all(|p| p.end - p.start < 30 * 16_000));
        let cut_at = pieces[0].end as f32 / 16_000.0;
        assert!((28.0..28.2).contains(&cut_at), "{cut_at}");
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "nothing lost");
        }
    }

    #[test]
    fn cutting_live_gives_the_same_pieces() {
        let parts: Vec<_> = (0..60)
            .flat_map(|i| [(1.0 + (i % 7) as f32, 3000), (0.4 + (i % 3) as f32, 10)])
            .collect();
        let audio = sound(&parts);
        let whole = cut(&parts);
        let mut cutter = Cutter::default();
        let mut live = Vec::new();
        for block in audio.chunks(FRAME * 100) {
            cutter.hear(block);
            live.extend(cutter.take(false));
        }
        live.extend(cutter.take(true));
        assert_eq!(live.len(), whole.len());
        for (a, b) in live.iter().zip(&whole) {
            assert!((a.start - b.start).abs() <= 1600 && (a.end - b.end).abs() <= 1600);
        }
    }
}
