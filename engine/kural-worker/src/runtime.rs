//! ONNX Runtime for the speech model: Microsoft's own library, which lies beside this program.
//! The one inside sherpa-onnx has no fast code for this model.

use ort::environment::Environment;

const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else {
    "libonnxruntime.dylib"
};

/// Keep what this returns until the end. On Windows, Microsoft's library can report usage events
/// to the system. Kural reports nothing, so that is off.
pub fn start() -> Result<Environment, Box<dyn std::error::Error>> {
    // By its full path: Windows has an older one of its own, which would be found first.
    let library = std::env::current_exe()?.with_file_name(LIBRARY);
    Ok(ort::init_from(library)?.with_telemetry(false).build()?)
}
