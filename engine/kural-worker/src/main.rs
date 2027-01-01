//! Runs the models outside the main app (PRD 11.9 H). It opens no network connection and no
//! database. One JSON request a line on stdin, one reply a line on stdout. Requests and replies
//! hold transcript text, so never log them.
//!
//! usage: kural-worker <segmentation.onnx> <voice.onnx> <threshold> <step>
//!        kural-worker prepare <downloaded model folder> <new folder>
//!        kural-worker speech <Indic-Transcribe Flex folder>
//!        kural-worker light <TinyASR folder>
//!        kural-worker dictate <TinyASR folder>
//!
//! `step` is how far the 10-second window moves each time, as a share of its length. The Mac app
//! uses `light` and `dictate`. Its helper for Flex, in apps/mac/Worker, is kept but not used.

mod letters;
mod light;
mod runtime;
mod speakers;
mod speech;

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn usage() -> ! {
    eprintln!("usage: kural-worker <segmentation.onnx> <voice.onnx> <threshold> <step>");
    eprintln!("       kural-worker prepare <model folder> <new folder>");
    eprintln!("       kural-worker speech <model folder>");
    eprintln!("       kural-worker light <model folder>");
    eprintln!("       kural-worker dictate <model folder>");
    std::process::exit(2);
}

fn not_ready() -> ! {
    say(&json!({ "ready": false, "error": "model_failed" }));
    std::process::exit(1);
}

fn say(reply: &Value) {
    let mut out = std::io::stdout().lock();
    // If the engine is gone, there is nobody left to answer.
    if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn serve(mut answer: impl FnMut(&str) -> Value) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        say(&answer(&line));
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [first, folder] if first == "speech" => speech::run(folder),
        [first, folder] if first == "light" => light::run(folder),
        [first, folder] if first == "dictate" => light::dictate(folder),
        [first, from, to] if first == "prepare" => speech::prepare(from, to),
        _ => speakers::run(&arguments),
    }
}
