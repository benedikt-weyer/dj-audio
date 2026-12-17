//! Where ffmpeg is: it decodes Engine's stems files (no Rust decoder takes their 8-channel AAC)
//! and, as version 4.4, writes them.

use std::path::PathBuf;
use std::sync::OnceLock;

static FFMPEG: OnceLock<PathBuf> = OnceLock::new();
static FFMPEG4: OnceLock<PathBuf> = OnceLock::new();

/// Uses the ffmpeg at `path` from now on (call it before anything is played; later calls are
/// ignored). Without it: `$DJ_AUDIO_FFMPEG`, else the one the build was told of (the same
/// variable at build time), else `ffmpeg` on the `PATH`.
pub fn set_ffmpeg(path: PathBuf) {
    let _ = FFMPEG.set(path);
}

/// Uses the ffmpeg 4.4 at `path` for writing stems files. ffmpeg 4.4 is what Engine encodes its
/// stems with, and its AAC encoder lays the channels out the same way. Without it:
/// `$DJ_AUDIO_FFMPEG4`, else the one the build was told of, else the ffmpeg of `set_ffmpeg`
/// (whose layout may differ).
pub fn set_ffmpeg4(path: PathBuf) {
    let _ = FFMPEG4.set(path);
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

/// The ffmpeg used to write stems files.
pub fn path_of_ffmpeg4() -> PathBuf {
    FFMPEG4
        .get_or_init(|| {
            std::env::var_os("DJ_AUDIO_FFMPEG4")
                .map(PathBuf::from)
                .or_else(|| option_env!("DJ_AUDIO_FFMPEG4").map(PathBuf::from))
                .unwrap_or_else(path_of_ffmpeg)
        })
        .clone()
}
