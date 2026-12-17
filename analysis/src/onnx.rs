//! ONNX Runtime, which runs the Essentia models of `character`. It is loaded at run time from a
//! library file the caller names (`load`), once per process; this crate never downloads it.

use std::path::Path;
use std::sync::OnceLock;

static RUNTIME: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

/// Loads ONNX Runtime from the library at `path` (`libonnxruntime.so`, `.dylib` or `.dll`),
/// unless it is loaded already: the environment, or why it could not be loaded. Only the first
/// call's `path` counts.
pub fn load(path: &Path) -> Result<&'static ort::environment::Environment, String> {
    RUNTIME
        .get_or_init(|| {
            ort::init_from(path)
                .map_err(|error| error.to_string())
                .and_then(|builder| builder.build().map_err(|error| error.to_string()))
                .map_err(|error| {
                    format!(
                        "ONNX Runtime could not be loaded from {}: {error}",
                        path.display()
                    )
                })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// ONNX Runtime, if `load` has loaded it.
pub fn runtime() -> Result<&'static ort::environment::Environment, String> {
    match RUNTIME.get() {
        Some(loaded) => loaded.as_ref().map_err(Clone::clone),
        None => Err("ONNX Runtime has not been loaded (dj_audio_analysis::onnx::load)".to_owned()),
    }
}
