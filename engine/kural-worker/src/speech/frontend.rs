//! Turns sound into what the model listens to: 128 log-mel bands every 10 ms, normalised per band.
//! The window and filters are the ones the model was trained with (NeMo: a 25 ms Hann window and
//! Slaney mel bands). They match the file that comes with the Mac's model to 4 parts in a million.

use std::f64::consts::PI;

use super::RATE;

const BANDS: usize = 128;
const HOP: usize = 160;
const WINDOW: usize = 400;
const FFT: usize = 512;
const BINS: usize = FFT / 2 + 1;

pub struct Frontend {
    window: Vec<f32>,
    /// For each band, its first bin and its weights.
    filters: Vec<(usize, Vec<f32>)>,
    /// cos and sin for the Fourier transform.
    turns: Vec<(f32, f32)>,
}

fn to_hz(mel: f64) -> f64 {
    if mel >= 15.0 {
        1000.0 * (6.4f64.ln() / 27.0 * (mel - 15.0)).exp()
    } else {
        mel * 200.0 / 3.0
    }
}

impl Frontend {
    pub fn new() -> Self {
        let wave = |i: usize| 0.5 - 0.5 * (2.0 * PI * i as f64 / (WINDOW - 1) as f64).cos();
        let top = 15.0 + 8f64.ln() / (6.4f64.ln() / 27.0); // 8 kHz
        let edge = |i: usize| to_hz(top * i as f64 / (BANDS + 1) as f64);
        let filter = |band: usize| {
            let (low, middle, high) = (edge(band), edge(band + 1), edge(band + 2));
            let weight = |bin: usize| {
                let hz = bin as f64 * RATE as f64 / FFT as f64;
                let height = ((hz - low) / (middle - low)).min((high - hz) / (high - middle));
                (height.max(0.0) * 2.0 / (high - low)) as f32
            };
            let first = (0..BINS).find(|&b| weight(b) > 0.0).unwrap_or(0);
            let weights = (first..BINS).map(weight).take_while(|&w| w > 0.0);
            (first, weights.collect())
        };
        let turn = |k: usize| {
            let angle = -2.0 * PI * k as f64 / FFT as f64;
            (angle.cos() as f32, angle.sin() as f32)
        };
        Self {
            window: (0..WINDOW).map(|i| wave(i) as f32).collect(),
            filters: (0..BANDS).map(filter).collect(),
            turns: (0..FFT / 2).map(turn).collect(),
        }
    }

    /// The Fourier transform, in place.
    fn transform(&self, re: &mut [f32; FFT], im: &mut [f32; FFT]) {
        let bits = FFT.trailing_zeros();
        for i in 0..FFT {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < FFT {
            for start in (0..FFT).step_by(half * 2) {
                for k in 0..half {
                    let (c, s) = self.turns[k * (FFT / 2 / half)];
                    let (a, b) = (start + k, start + k + half);
                    let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                    (re[b], im[b]) = (re[a] - x, im[a] - y);
                    (re[a], im[a]) = (re[a] + x, im[a] + y);
                }
            }
            half *= 2;
        }
    }

    /// Band after band, and the number of frames in each.
    pub fn compute(&self, samples: &[f32]) -> (Vec<f32>, usize) {
        // The model wants a second at least.
        let mut sound = samples.to_vec();
        if sound.len() < RATE {
            let before = ((RATE - sound.len()) as f64 / 2.0).round_ties_even() as usize;
            sound.splice(0..0, std::iter::repeat_n(0.0, before));
            sound.resize(RATE, 0.0);
        }
        let last = sound.len() - 1;
        let sharp = |i: usize| sound[i] - if i > 0 { 0.97 * sound[i - 1] } else { 0.0 };
        let frames = sound.len() / HOP + 1;
        let mut mel = vec![0f32; BANDS * frames];
        for frame in 0..frames {
            let (mut re, mut im) = ([0f32; FFT], [0f32; FFT]);
            let margin = (FFT - WINDOW) / 2;
            for (j, window) in self.window.iter().enumerate() {
                // The sound is mirrored at both ends.
                let at = (frame * HOP + j + margin).abs_diff(FFT / 2);
                let at = if at > last { 2 * last - at } else { at };
                re[j + margin] = sharp(at) * window;
            }
            self.transform(&mut re, &mut im);
            for (band, (first, weights)) in self.filters.iter().enumerate() {
                let bins = re[*first..].iter().zip(&im[*first..]);
                let power: f32 = weights
                    .iter()
                    .zip(bins)
                    .map(|(w, (r, i))| w * (r * r + i * i))
                    .sum();
                mel[band * frames + frame] = (power + 2f32.powi(-24)).ln();
            }
        }
        for band in mel.chunks_mut(frames) {
            let mean = band.iter().sum::<f32>() / frames as f32;
            band.iter_mut().for_each(|x| *x -= mean);
            let spread = band.iter().map(|x| x * x).sum::<f32>() / (frames - 1) as f32;
            let spread = spread.sqrt() + 1e-5;
            band.iter_mut().for_each(|x| *x /= spread);
        }
        (mel, frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_loudest_in_its_own_band() {
        let front = Frontend::new();
        let tone = |hz: f32| -> Vec<f32> {
            let at = |i: usize| (i as f32 / RATE as f32 * hz * 2.0 * PI as f32).sin();
            (0..RATE).map(at).collect()
        };
        // Half a second of each, so that the bands differ over time.
        let sound = [&tone(500.0)[..RATE / 2], &tone(3000.0)[..RATE / 2]].concat();
        let (mel, frames) = front.compute(&sound);
        assert_eq!((mel.len(), frames), (128 * 101, 101));
        let band_of = |hz: f64| {
            (0..BANDS).find(|&b| {
                let (first, weights) = &front.filters[b];
                let bin = (hz * FFT as f64 / RATE as f64) as usize;
                (*first..first + weights.len()).contains(&bin)
            })
        };
        let (low, high) = (band_of(500.0).unwrap(), band_of(3000.0).unwrap());
        assert!(mel[low * frames + 20] > 0.5 && mel[low * frames + 80] < -0.5);
        assert!(mel[high * frames + 20] < -0.5 && mel[high * frames + 80] > 0.5);
        assert!(mel.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn short_sound_is_made_a_second_long() {
        assert_eq!(Frontend::new().compute(&[0.1; 200]).1, 101);
    }
}
