# dj-audio

Audio for DJ software, in two crates that are released together:

- [`dj-audio-analysis`](https://crates.io/crates/dj-audio-analysis): analysing tracks: beats and
  downbeats (Beat This!), key (libKeyFinder), structure (mix in, breakdowns, drops, mix out),
  drop-outs and ratchets (`events`), energy and vocals (Essentia's models through ONNX
  Runtime), waveforms and overviews.
- [`dj-audio-playback`](https://crates.io/crates/dj-audio-playback): playing tracks: a play
  queue on its own audio thread, seeking, scratching, and Engine DJ's stems files (decrypted
  with a key the user gives, which is not part of this crate).

And a tool for working on them, not released: `dj-audio-inspector` (`inspector/`).

They come from [Open Engine Lib](https://github.com/benedikt-weyer/Open-Engine-Lib), which uses
them, as does Open DJ Lighting.

## What they need

- **The models are not included**: Beat This! (`mel_spectrogram.onnx`, `beat_this.onnx` or
  `beat_this_small.onnx`) and, for energy and vocals, Essentia's models (CC BY-NC-SA 4.0, in an
  `essentia` folder). The caller says where they are.
- **libKeyFinder** (with FFTW) for the key: pkg-config must find `libkeyfinder`. Without the
  feature `beats-and-key` neither it nor Beat This! is needed.
- **ONNX Runtime** for energy and vocals, loaded at run time from a library file
  (`dj_audio_analysis::onnx::load`). Without the feature `character` it is not needed.
- **ffmpeg** for decoding (analysis) and Engine's stems (playback): `ffmpeg` on the `PATH`,
  `$DJ_AUDIO_FFMPEG`, or set by the program (`decode::set_ffmpeg`, `ffmpeg::set_ffmpeg`).
- **ALSA** on Linux for playback.

With the Nix toolchain, `rten-gemm` (under Beat This!) needs the patch in `vendor/rten-gemm`
(see `Cargo.toml`), in the workspace of the program that uses the crate.

## Trying them out: the inspector

`inspector/` is a small program around the crates, for testing them on real songs:

- `cargo run --release -p dj-audio-inspector`: a window. Import songs (or drop them on it); each
  is analysed in the background, and the song picked shows what was found: tempo, key, energy
  (1 to 20) and vocals with Essentia's features, the beats and the first downbeat, a timeline
  with the waveform (each beat's low, mid and high level, as Open DJ Lighting draws it), the cues
  (mix in, breakdowns, drops, mix out), the bars, the parts (intro, groove, build-up, drop,
  breakdown, outro), the moments (drop-outs: the kick and bass pulled, all or partly, for half
  a beat to two bars; ratchets: rolls of kick hits) and the library's overview, a list of the
  moments with their times (to jump to or copy), the playhead's time to copy, and the same
  timeline zoomed in (4 to 32 bars around the playhead, following it while the song plays);
  the beats, bars and phrases as lines through both, how long each analysis took and what failed.
  It plays the song (`dj-audio-playback`); a click on the timeline moves there.
- `dj-audio-inspector mcp`: an MCP server on stdio, on the same library, with the tools
  `import_song`, `list_songs`, `get_song` (`with_beats`, `with_levels`), `analyze_song` and
  `remove_song`; for example `claude mcp add dj-audio-inspector -- <path>/dj-audio-inspector mcp`.
- `dj-audio-inspector analyze <file>`: one song's analysis as JSON.

The library is `library.json` in `$DJ_AUDIO_INSPECTOR_DATA`, else `dj-audio-inspector` in the
user's data folder. The models are looked for in `$DJ_AUDIO_MODELS` (the dev shell fetches Beat
This! there) and the data folders of Open Engine Lib and Open DJ Lighting (Essentia's in an
`essentia` folder); ONNX Runtime is `$DJ_AUDIO_ONNXRUNTIME` (set by the dev shell).
`DJ_AUDIO_INSPECTOR_SCREENSHOT=<file.ppm>` makes the window save a picture of itself after a few
seconds, where no screen capture tool works.

## Releases

A push to `main` whose version is not on crates.io yet publishes both crates (through crates.io's
trusted publishing, `.github/workflows/release.yml`) and tags it `vX.Y.Z`.

## License

AGPL-3.0-only.
