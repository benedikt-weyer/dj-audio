//! Decoding a file with ffmpeg, which reads every format and resamples, for the analyses that
//! want the audio at a rate of their own (energy and vocals, structure).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static FFMPEG: OnceLock<PathBuf> = OnceLock::new();

/// Uses the ffmpeg at `path` from now on (call it before anything is decoded; later calls are
/// ignored). Without it: `$DJ_AUDIO_FFMPEG`, else the one the build was told of (the same
/// variable at build time), else `ffmpeg` on the `PATH`.
pub fn set_ffmpeg(path: PathBuf) {
    let _ = FFMPEG.set(path);
}

/// The ffmpeg used.
pub fn path_of_ffmpeg() -> PathBuf {
    FFMPEG
        .get_or_init(|| {
            std::env::var_os("DJ_AUDIO_FFMPEG")
                .map(PathBuf::from)
                .or_else(|| option_env!("DJ_AUDIO_FFMPEG").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("ffmpeg"))
        })
        .clone()
}

/// The audio of the file at `path`, at `rate`, with `channels` interleaved, as ffmpeg
/// decodes and resamples it.
pub fn decode(path: &Path, rate: u32, channels: u32) -> Result<Vec<f32>, String> {
    if !path.is_file() {
        return Err(format!("there is no file at {}", path.display()));
    }
    let output = std::process::Command::new(path_of_ffmpeg())
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-f",
            "f32le",
            "-acodec",
            "pcm_f32le",
            "-ac",
        ])
        .arg(channels.to_string())
        .arg("-ar")
        .arg(rate.to_string())
        .arg("pipe:1")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("could not start ffmpeg: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "ffmpeg could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect())
}
