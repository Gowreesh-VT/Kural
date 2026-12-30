//! Indic-Transcribe Flex on ONNX Runtime, on the processor.

use std::error::Error;
use std::path::Path;

use ort::session::Session;
use ort::session::builder::{AutoDevicePolicy, GraphOptimizationLevel};
use ort::value::{Tensor, TensorRef};

use super::Heard;
use super::frontend::Frontend;

/// `<|startofcontext|><|startoftranscript|><|emo:undefined|><|ta|><|ta|><|pnc|><|itn|>...`: Tamil,
/// with English words in English letters. Its own default (Hindi) writes Tamil in Hindi letters.
/// The pieces of words that the model writes.
pub const PIECES: &str = "bodhan_vocab.json";
const PROMPT: [i64; 10] = [7, 4, 18, 185, 185, 5, 8, 11, 13, 15];
const END: i64 = 3;
/// Pieces below this are signs, not text.
const FIRST_PIECE: i64 = 1152;
const MOST_PIECES: usize = 256;

pub struct Flex {
    encoder: Session,
    decoder: Session,
    pieces: Vec<String>,
    frontend: Frontend,
}

impl Flex {
    pub fn open(folder: &Path) -> Result<Self, Box<dyn Error>> {
        let runtime = crate::runtime::start()?;
        let threads = threads();
        let load = |name: &str| -> Result<Session, Box<dyn Error>> {
            let builder = Session::builder(&runtime)?
                .with_optimization_level(GraphOptimizationLevel::All)?
                // Left to itself it may pick a graphics chip, and then needs minutes to start.
                .with_auto_device(AutoDevicePolicy::PreferCPU)?
                .with_intra_threads(threads)?;
            Ok({ builder }.commit_from_file(folder.join(name))?)
        };
        let pieces = std::fs::read(folder.join(PIECES))?;
        Ok(Self {
            encoder: load("encoder.onnx")?,
            decoder: load("decoder.onnx")?,
            pieces: serde_json::from_slice(&pieces)?,
            frontend: Frontend::new(),
        })
    }

    pub fn transcribe(&mut self, samples: &[f32]) -> Result<Heard, &'static str> {
        match self.decode(samples) {
            Ok(Some(heard)) => Ok(heard),
            Ok(None) => Err("token_limit"),
            Err(_) => Err("model_failed"),
        }
    }

    /// `None` if the text never ended.
    fn decode(&mut self, samples: &[f32]) -> Result<Option<Heard>, Box<dyn Error>> {
        let (mel, frames) = self.frontend.compute(samples);
        let mel = Tensor::from_array(([1, mel.len() / frames, frames], mel))?;
        let heard = self.encoder.run(ort::inputs!["feats" => mel])?;
        let mut ids = PROMPT.to_vec();
        let mut sure = Vec::new();
        while sure.len() < MOST_PIECES {
            let so_far = TensorRef::from_array_view(([1, ids.len()], ids.as_slice()))?;
            let inputs = ort::inputs!["input_ids" => so_far, "encoder_hidden_states" => &heard[0]];
            let next = self.decoder.run(inputs)?;
            let (_, scores) = next[0].try_extract_tensor::<f32>()?;
            let last = &scores[scores.len().saturating_sub(self.pieces.len())..];
            let (id, share) = best(last).ok_or("no scores")?;
            if id as i64 == END {
                return Ok(Some(text(&self.pieces, &ids[PROMPT.len()..], &sure)));
            }
            ids.push(id as i64);
            sure.push(share);
        }
        Ok(None)
    }
}

/// What these pieces say together.
fn text(all: &[String], ids: &[i64], sure: &[f32]) -> Heard {
    let said: Vec<(&str, f32)> = ids
        .iter()
        .zip(sure)
        .filter(|(id, _)| **id >= FIRST_PIECE)
        .filter_map(|(&id, &sure)| Some((all.get(id as usize)?.as_str(), sure)))
        .collect();
    let text: String = said.iter().map(|(piece, _)| *piece).collect();
    (text.replace('▁', " "), word_sureness(&said))
}

/// As many threads as there are real processor cores, up to 6. More makes them wait for each other.
fn threads() -> usize {
    let logical = std::thread::available_parallelism().map_or(4, usize::from);
    // Most PCs count each core twice.
    let cores = if cfg!(target_arch = "x86_64") {
        logical.div_ceil(2)
    } else {
        logical
    };
    cores.clamp(2, 6)
}

/// The best score's place, and its share of all of them (softmax).
fn best(scores: &[f32]) -> Option<(usize, f32)> {
    let (id, &top) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let all: f32 = scores.iter().map(|s| (s - top).exp()).sum();
    Some((id, 1.0 / all))
}

/// A word is as sure as its least sure piece. "▁" starts a new word.
fn word_sureness(pieces: &[(&str, f32)]) -> Vec<f32> {
    let mut words: Vec<f32> = Vec::new();
    let mut in_word = false;
    for (piece, sure) in pieces {
        for (i, part) in piece.split('▁').enumerate() {
            in_word &= i == 0;
            if part.is_empty() {
                continue;
            }
            match words.last_mut().filter(|_| in_word) {
                Some(word) => *word = word.min(*sure),
                None => words.push(*sure),
            }
            in_word = true;
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_as_sure_as_its_least_sure_piece() {
        let pieces = [
            ("▁scr", 0.9),
            ("een", 0.5),
            ("▁ப", 0.8),
            ("ண்", 0.3),
            ("றேன்", 0.7),
            ("▁", 1.0),
            ("ok", 0.6),
            (".", 0.95),
        ];
        assert_eq!(word_sureness(&pieces), [0.5, 0.3, 0.6]);
        assert_eq!(word_sureness(&[("a", 0.1), ("▁b▁c", 0.2)]), [0.1, 0.2, 0.2]);
        assert!(word_sureness(&[]).is_empty());
    }

    #[test]
    fn the_best_score_and_its_share() {
        let (id, share) = best(&[1.0, 3.0, 1.0]).unwrap();
        assert_eq!(id, 1);
        assert!((share - 0.787).abs() < 0.001, "{share}");
    }
}
