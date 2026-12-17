# dj-audio

Audio for DJ software, in two crates that are released together:

- [`dj-audio-analysis`](https://crates.io/crates/dj-audio-analysis): analysing tracks: beats and
  downbeats (Beat This!), key (libKeyFinder), structure (mix in, breakdowns, drops, mix out),
  energy and vocals (Essentia's models through ONNX Runtime), waveforms and overviews.
- [`dj-audio-playback`](https://crates.io/crates/dj-audio-playback): playing tracks: a play
  queue on its own audio thread, seeking, scratching, and Engine DJ's stems files (decrypted
  with a key the user gives, which is not part of this crate).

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

## Releases

A push to `main` whose version is not on crates.io yet publishes both crates (through crates.io's
trusted publishing, `.github/workflows/release.yml`) and tags it `vX.Y.Z`.

## License

AGPL-3.0-only.
