//! Runs the speaker models outside the main app (PRD 11.9 H). It opens no network connection
//! and no database. One JSON request a line on stdin, one reply a line on stdout.
//!
//! usage: kural-worker <segmentation.onnx> <voice.onnx> <threshold> <step>
//! `step` is how far the 10-second window moves each time, as a share of its length.

use std::io::{BufRead, Write};

use serde_json::{Value, json};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerDiarizationSegment, OfflineSpeakerSegmentationModelConfig,
    OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor,
    SpeakerEmbeddingExtractorConfig, Wave,
};

const RATE: i32 = 16_000;

/// A voice needs this much sound before its features can be trusted.
const ENOUGH: f32 = 1.0;
/// More sound than this makes little difference.
const PLENTY: f32 = 20.0;

/// Prints made by another model can't be compared, so this goes with each one.
const VOICE_MODEL: &str = "wespeaker-resnet34-lm";

struct Tools {
    finder: OfflineSpeakerDiarization,
    features: SpeakerEmbeddingExtractor,
}

fn load(segmentation: &str, voice: &str, threshold: f32, step: f32) -> Option<Tools> {
    let threads = 4;
    let embedding = SpeakerEmbeddingExtractorConfig {
        model: Some(voice.to_owned()),
        num_threads: threads,
        ..Default::default()
    };
    let features = SpeakerEmbeddingExtractor::create(&embedding)?;
    let finder = OfflineSpeakerDiarization::create(&OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(segmentation.to_owned()),
                window_shift_ratio: step,
            },
            num_threads: threads,
            ..Default::default()
        },
        embedding,
        clustering: FastClusteringConfig {
            num_clusters: -1, // as many people as there are (SPK-2)
            threshold,
            ..Default::default()
        },
        ..Default::default()
    })?;
    Some(Tools { finder, features })
}

/// What one voice sounds like, from the parts where nobody else is talking.
fn features(
    tool: &SpeakerEmbeddingExtractor,
    sound: &[f32],
    turns: &[OfflineSpeakerDiarizationSegment],
    voice: i32,
) -> Option<(Vec<f32>, f32)> {
    let mut alone: Vec<(f32, f32)> = turns
        .iter()
        .filter(|t| t.speaker == voice)
        .map(|t| (t.start, t.end))
        .collect();
    for other in turns.iter().filter(|t| t.speaker != voice) {
        alone = alone
            .into_iter()
            .flat_map(|(a, b)| [(a, b.min(other.start)), (a.max(other.end), b)])
            .filter(|(a, b)| b > a)
            .collect();
        alone.dedup();
    }
    alone.sort_by(|x, y| (y.1 - y.0).total_cmp(&(x.1 - x.0)));
    let stream = tool.create_stream()?;
    let mut seconds = 0.0;
    for (a, b) in alone {
        let b = b.min(a + PLENTY - seconds);
        let at = |s: f32| ((s * RATE as f32) as usize).min(sound.len());
        stream.accept_waveform(RATE, &sound[at(a)..at(b)]);
        seconds += b - a;
        if seconds >= PLENTY {
            break;
        }
    }
    if seconds < ENOUGH {
        return None;
    }
    stream.input_finished();
    Some((tool.compute(&stream)?, seconds))
}

fn whole(tool: &SpeakerEmbeddingExtractor, sound: &[f32]) -> Option<Vec<f32>> {
    if (sound.len() as f32) < ENOUGH * RATE as f32 {
        return None;
    }
    let stream = tool.create_stream()?;
    stream.accept_waveform(RATE, sound);
    stream.input_finished();
    tool.compute(&stream)
}

fn answer(line: &str, tools: &Tools) -> Value {
    let request: Value = serde_json::from_str(line).unwrap_or_default();
    let id = &request["id"];
    let refuse = |code: &str| json!({ "id": id, "ok": false, "error": code });
    let op = request["op"].as_str().unwrap_or_default();
    if op != "diarize" && op != "embed" {
        return refuse("unknown_op");
    }
    let Some(path) = request["path"].as_str() else {
        return refuse("bad_request");
    };
    let Some(sound) = Wave::read(path).filter(|w| w.sample_rate() == RATE) else {
        return refuse("bad_audio");
    };
    if op == "embed" {
        // One clip of one person.
        return match whole(&tools.features, sound.samples()) {
            Some(vector) => json!({ "id": id, "ok": true, "vector": vector, "model": VOICE_MODEL }),
            None => refuse("no_speech"),
        };
    }
    let Some(found) = tools.finder.process(sound.samples()) else {
        return refuse("no_speech");
    };
    let found = found.sort_by_start_time();
    let ms = |seconds: f32| (f64::from(seconds) * 1000.0) as i64;
    let turns: Vec<Value> = found
        .iter()
        .map(|t| json!({ "start_ms": ms(t.start), "end_ms": ms(t.end), "voice": t.speaker }))
        .collect();
    let mut names: Vec<i32> = found.iter().map(|t| t.speaker).collect();
    names.sort_unstable();
    names.dedup();
    let voices: Vec<Value> = names
        .into_iter()
        .filter_map(|voice| {
            let (vector, seconds) = features(&tools.features, sound.samples(), &found, voice)?;
            Some(json!({ "voice": voice, "seconds": seconds, "vector": vector }))
        })
        .collect();
    json!({ "id": id, "ok": true, "turns": turns, "voices": voices, "model": VOICE_MODEL })
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [segmentation, voice, threshold, step] = arguments.as_slice() else {
        eprintln!("usage: kural-worker <segmentation.onnx> <voice.onnx> <threshold> <step>");
        std::process::exit(2);
    };
    let say = |reply: Value| {
        let mut out = std::io::stdout().lock();
        // If the engine is gone, there is nobody left to answer.
        if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
            std::process::exit(0);
        }
    };
    let numbers = threshold.parse().ok().zip(step.parse().ok());
    let tool = numbers.and_then(|(threshold, step)| load(segmentation, voice, threshold, step));
    let Some(tool) = tool else {
        say(json!({ "ready": false, "error": "model_failed" }));
        std::process::exit(1);
    };
    say(
        json!({ "ready": true, "protocol": 1, "engine": format!("pyannote-3.0+wespeaker@{threshold}") }),
    );
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        say(answer(&line, &tool));
    }
}
