//! Stands in for the model helpers in tests. It never looks at the words, only at the sound.
//! usage: fake_helper [--crash-once <marker file>] [--always-crash] [--nonsense]

use std::io::{BufRead, Write};
use std::path::Path;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| arguments.iter().any(|a| a == name);
    let marker = arguments
        .iter()
        .position(|a| a == "--crash-once")
        .map(|i| arguments[i + 1].clone());
    let say = |line: String| {
        println!("{line}");
        std::io::stdout().flush().unwrap();
    };
    say(r#"{"ready":true,"protocol":1,"engine":"fake-1","words":false}"#.into());
    for line in std::io::stdin().lock().lines() {
        let request: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &request["id"];
        let bytes = std::fs::read(request["path"].as_str().unwrap()).unwrap();
        let seconds = (bytes.len() - 44) as f64 / 32_000.0;
        // Voices here differ only in loudness.
        let peak = |from: usize, to: usize| {
            let bytes = &bytes[44..];
            let (samples, _) = bytes[from.min(bytes.len())..to.min(bytes.len())].as_chunks::<2>();
            let loudest = samples
                .iter()
                .map(|b| i16::from_le_bytes(*b).unsigned_abs());
            loudest.max().unwrap_or(0)
        };
        if request["op"] == "embed" {
            let vector = if peak(0, bytes.len()) > 9000 {
                "[0.1,1]"
            } else {
                "[1,0.1]"
            };
            say(format!(
                r#"{{"id":{id},"ok":true,"vector":{vector},"model":"fake"}}"#
            ));
            continue;
        }
        if request["op"] == "diarize" {
            // A faint first voice is a stranger.
            let one = if peak(0, 30 * 32_000) < 4000 {
                "[-1,0.2]"
            } else {
                "[1,0.1]"
            };
            // Two voices: the second one starts at 30 seconds.
            let end = (seconds * 1000.0) as i64;
            let first = end.min(30_000);
            say(format!(
                r#"{{"id":{id},"ok":true,"turns":[{{"start_ms":0,"end_ms":{first},"voice":7}},{{"start_ms":{first},"end_ms":{end},"voice":3}}],"voices":[{{"voice":7,"seconds":9,"vector":{one}}},{{"voice":3,"seconds":9,"vector":[0.1,1]}}],"model":"fake"}}"#
            ));
            continue;
        }
        if has("--always-crash") {
            std::process::exit(1);
        }
        if let Some(marker) = &marker
            && !Path::new(marker).exists()
        {
            std::fs::write(marker, "").unwrap();
            std::process::exit(1);
        }
        if has("--nonsense") && seconds > 4.0 {
            say(format!(
                r#"{{"id":{id},"ok":false,"error":"invented_text"}}"#
            ));
            continue;
        }
        say(format!(
            r#"{{"id":{id},"ok":true,"segments":[{{"start_ms":0,"end_ms":1,"text":"நான் பேசறேன் {seconds:.0}","sure":[0.99,0.2,0.98]}}]}}"#
        ));
    }
}
