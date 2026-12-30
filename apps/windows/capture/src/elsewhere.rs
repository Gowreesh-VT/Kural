//! Kural for Windows only records on Windows. This lets the rest of it be built and checked on
//! other computers.

use std::sync::Arc;

use crate::{App, Listener, Microphone, Output, Source, Track};

pub struct Recorder;

impl Recorder {
    pub fn start(source: Source, _microphone: Option<String>, to: Arc<dyn Listener>) -> Self {
        to.using(source);
        to.broken(Track::Mic, Some("no_microphone"));
        Self
    }
    pub fn change_source(&self, _source: Source) {}
    pub fn change_microphone(&self, _id: Option<String>) {}
    pub fn restart(&self, _track: Track) {}
}

pub fn one_app_works() -> bool {
    false
}
pub fn call_apps() -> Vec<App> {
    vec![]
}
pub fn current_call() -> Option<App> {
    None
}
pub fn microphones() -> Vec<Microphone> {
    vec![]
}
pub fn output() -> Output {
    Output::Unknown
}

/// So that whoever stops a recorder reads the same as on Windows.
impl Drop for Recorder {
    fn drop(&mut self) {}
}
