//! Kural's engine. The apps capture sound and draw screens; everything else happens here.

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

mod backup;
mod engine;
mod export;
mod library;
#[cfg(feature = "download")]
pub mod models;
mod naming;
mod organizing;
mod pipeline;
mod processing;
mod speakers;
mod speech;
mod store;
mod text;
mod types;

pub use engine::Engine;
pub use library::{changed_words, in_letters, take_back, tidied};
use text::dictionary;
pub use text::tanglish::tanglish;
pub use types::*;

pub const SAMPLE_RATE: u32 = 16_000;
const SAMPLES_PER_MS: i64 = SAMPLE_RATE as i64 / 1000;
