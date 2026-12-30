//! Tries the real thing. A PC without sound, such as GitHub's, must not make Kural crash.
#![cfg(windows)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use capture::{Listener, Output, Recorder, Source, Track};

#[derive(Default)]
struct Notes(Mutex<Vec<String>>, Mutex<Vec<(Track, f64, usize)>>);

impl Notes {
    fn note(&self, text: String) {
        self.0.lock().unwrap().push(text);
    }
}

impl Listener for Notes {
    fn sound(&self, track: Track, end_ms: f64, audio: Vec<i16>) {
        self.1.lock().unwrap().push((track, end_ms, audio.len()));
    }
    fn interrupted(&self, track: Track, reason: &'static str) {
        self.note(format!("{track:?} interrupted: {reason}"));
    }
    fn using(&self, source: Source) {
        self.note(format!("using {source:?}"));
    }
    fn broken(&self, track: Track, code: Option<&'static str>) {
        self.note(format!("{track:?} broken: {code:?}"));
    }
    fn output(&self, output: Output) {
        self.note(format!("output {output:?}"));
    }
}

#[test]
fn lists_and_records_without_crashing() {
    println!("one app works: {}", capture::one_app_works());
    println!("microphones: {:?}", capture::microphones());
    println!("apps: {:?}", capture::call_apps());
    println!("call: {:?}", capture::current_call());
    let notes = Arc::new(Notes::default());
    let recorder = Recorder::start(Source::Everything, None, notes.clone());
    std::thread::sleep(Duration::from_secs(4));
    recorder.change_source(Source::Nothing);
    recorder.restart(Track::Mic);
    std::thread::sleep(Duration::from_secs(2));
    drop(recorder);
    let said = notes.0.lock().unwrap();
    let sound = notes.1.lock().unwrap();
    println!("{said:#?}\n{} parts of sound", sound.len());
    assert!(said.contains(&format!("using {:?}", Source::Everything)));
    assert!(said.contains(&format!("using {:?}", Source::Nothing)));
    // Times only go forward.
    for track in [Track::Mic, Track::Call] {
        let ends: Vec<_> = sound.iter().filter(|x| x.0 == track).map(|x| x.1).collect();
        assert!(ends.is_sorted(), "{track:?}: {ends:?}");
    }
}
