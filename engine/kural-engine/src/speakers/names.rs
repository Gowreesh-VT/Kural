//! Decides whose saved voice a speaker has, and which sound is good enough to save (PRD 11.6).

use std::collections::HashMap;

use crate::SAMPLE_RATE;

/// Between two real calls, the same person scored 0.96 and everyone else at most 0.58.
const SCORE: f32 = 0.70;
const LEAD: f32 = 0.10;
/// With one saved person there is no lead to check.
const SCORE_ALONE: f32 = 0.80;
/// Less alike than this isn't worth suggesting.
const WORTH_SUGGESTING: f32 = 0.50;
/// A clip further than this from the others is probably someone else.
const SPREAD: f32 = 0.35;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Match {
    /// Person and score. `None` leaves them "Speaker N" (NAM-6).
    pub person: Option<(String, f32)>,
    /// The best two, for "Who is this?".
    pub suggestions: Vec<(String, f32)>,
}

pub struct Print {
    pub person: String,
    pub vector: Vec<f32>,
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let size = (dot(a, a) * dot(b, b)).sqrt();
    if size > 0.0 && a.len() == b.len() {
        dot(a, b) / size
    } else {
        0.0
    }
}

/// People compete, not prints: each one counts with their best print.
pub fn who(voice: &[f32], prints: &[Print]) -> Match {
    let mut best: HashMap<&str, f32> = HashMap::new();
    for print in prints {
        let score = cosine(voice, &print.vector);
        let known = best.entry(&print.person).or_insert(score);
        *known = known.max(score);
    }
    let mut ranked: Vec<(String, f32)> = best.into_iter().map(|(p, s)| (p.to_owned(), s)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let sure = match ranked.as_slice() {
        [] => false,
        [(_, score)] => *score >= SCORE_ALONE,
        [(_, score), (_, next), ..] => *score >= SCORE && score - next >= LEAD,
    };
    let person = if sure { ranked.first().cloned() } else { None };
    ranked.truncate(2);
    ranked.retain(|(_, score)| *score >= WORTH_SUGGESTING);
    Match {
        person,
        suggestions: ranked,
    }
}

/// `clip` is the voice to save and `other` is the opposite track at the same time.
pub fn is_clean(clip: &[i16], other: &[i16], clip_is_mic: bool) -> bool {
    let second = SAMPLE_RATE as usize;
    if clip.len() < 3 * second || dbfs(clip) <= -50.0 {
        return false;
    }
    let frames = other.chunks(second / 50);
    let count = frames.len();
    let loud = frames.filter(|f| dbfs(f) > -45.0).count();
    if loud * 50 > count {
        return false; // over 2%: both are talking, or one is heard through the other
    }
    // Call apps send exact zeros between words, so this only means trouble on the mic.
    !(clip_is_mic
        && clip
            .split(|&s| s != 0)
            .any(|zeros| zeros.len() > second / 20))
}

fn dbfs(audio: &[i16]) -> f64 {
    let sum: f64 = audio
        .iter()
        .map(|&s| (f64::from(s) / 32768.0).powi(2))
        .sum();
    10.0 * (sum / audio.len().max(1) as f64).max(1e-12).log10()
}

/// One print from several clips of one person. `None` if they don't sound like one person.
pub fn blend(clips: &[Vec<f32>]) -> Option<Vec<f32>> {
    let average = |clips: &[&Vec<f32>]| {
        let mut sum = vec![0.0; clips.first().map_or(0, |c| c.len())];
        for clip in clips {
            let size = clip.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            for (total, x) in sum.iter_mut().zip(clip.iter()) {
                *total += x / size;
            }
        }
        let size = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
        (size > 0.0).then(|| sum.iter().map(|x| x / size).collect::<Vec<f32>>())
    };
    let mut kept: Vec<&Vec<f32>> = clips.iter().collect();
    loop {
        let middle = average(&kept)?;
        let (worst, likeness) = kept
            .iter()
            .map(|c| cosine(c, &middle))
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        if likeness >= 1.0 - SPREAD {
            return Some(middle);
        }
        kept.remove(worst);
        if kept.len() * 2 < clips.len() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(person: &str, vector: [f32; 3]) -> Print {
        Print {
            person: person.into(),
            vector: vector.to_vec(),
        }
    }

    #[test]
    fn someone_with_several_prints_is_known_by_the_best_one() {
        let prints = [
            print("a", [1.0, 0.05, 0.0]),
            print("a", [0.95, 0.3, 0.0]),
            print("b", [0.0, 1.0, 0.0]),
        ];
        let found = who(&[1.0, 0.0, 0.0], &prints);
        assert_eq!(found.person.unwrap().0, "a");
        assert_eq!(found.suggestions.len(), 1, "b isn't alike at all");
    }

    #[test]
    fn close_scores_and_strangers_stay_unnamed() {
        let close = [print("a", [1.0, 0.3, 0.0]), print("b", [1.0, 0.0, 0.3])];
        let found = who(&[1.0, 0.0, 0.0], &close);
        assert_eq!(found.person, None);
        assert_eq!(found.suggestions.len(), 2, "both are suggested");
        assert_eq!(who(&[0.0, 0.0, 1.0], &close[..1]), Match::default());
        assert_eq!(who(&[1.0, 0.0, 0.0], &[]), Match::default());
    }

    #[test]
    fn a_single_saved_person_needs_a_higher_score() {
        // 0.76, enough with a rival far behind but not alone.
        let one = print("a", [0.76, 0.65, 0.0]);
        assert_eq!(who(&[1.0, 0.0, 0.0], &[one]).person, None);
        let both = [print("a", [0.76, 0.65, 0.0]), print("b", [0.0, 0.0, 1.0])];
        assert!(who(&[1.0, 0.0, 0.0], &both).person.is_some());
    }

    #[test]
    fn only_clear_sound_of_one_person_is_saved() {
        let speech: Vec<i16> = (0..64_000)
            .map(|i| (i * 7919 % 4000 - 2000) as i16)
            .collect();
        let quiet = vec![0; speech.len()];
        assert!(is_clean(&speech, &quiet, false));
        assert!(
            !is_clean(&speech[..40_000], &quiet[..40_000], false),
            "short"
        );
        assert!(!is_clean(&speech, &speech, false), "both talk");
        assert!(!is_clean(&quiet, &quiet, false), "silence");
        let mut broken = speech.clone();
        broken[30_000..31_000].fill(0);
        assert!(!is_clean(&broken, &quiet, true), "a hole on the mic");
        assert!(is_clean(&broken, &quiet, false), "normal on a call");
    }

    #[test]
    fn a_stray_clip_is_left_out_of_a_print() {
        let own = vec![1.0, 0.1];
        let other = vec![-0.2, 1.0];
        let mixed = blend(&[own.clone(), own.clone(), other.clone()]).unwrap();
        assert!(cosine(&mixed, &own) > 0.99);
        assert_eq!(blend(&[]), None);
        assert_eq!(blend(&[vec![0.0, 0.0]]), None);
    }
}
