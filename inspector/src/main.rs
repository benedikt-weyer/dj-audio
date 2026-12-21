//! dj-audio-inspector: tries out `dj-audio-analysis` (and `dj-audio-playback`) on songs.
//!
//! - `dj-audio-inspector`: the window (`gui.rs`): import songs, see what the analyses find,
//!   play them.
//! - `dj-audio-inspector mcp`: the MCP server on stdin and stdout (`mcp.rs`), on the same
//!   library.
//! - `dj-audio-inspector analyze <file>`: one song's analysis, as JSON, on stdout.
//!
//! Where the models are: `$DJ_AUDIO_MODELS` (the beat models; Essentia's in an `essentia`
//! folder), else Open Engine Lib's and Open DJ Lighting's data folders. ONNX Runtime (for
//! energy and vocals): `$DJ_AUDIO_ONNXRUNTIME`. ffmpeg: on the `PATH`, or `$DJ_AUDIO_FFMPEG`.

mod gui;
mod library;
mod mcp;
mod report;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => match gui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("dj-audio-inspector: {error}");
                ExitCode::FAILURE
            }
        },
        ["mcp"] => match mcp::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("dj-audio-inspector: {error}");
                ExitCode::FAILURE
            }
        },
        ["analyze", path] => {
            match report::analyze(std::path::Path::new(path), &|stage, share| {
                eprintln!("{:>3}% {}", (share * 100.0) as u32, stage.name());
            }) {
                Ok(report) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report.summary()).unwrap_or_default()
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("dj-audio-inspector: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("usage: dj-audio-inspector [mcp | analyze <file>]");
            ExitCode::from(2)
        }
    }
}
