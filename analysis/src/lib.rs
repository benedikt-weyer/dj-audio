//! Analysing tracks for DJ software, as Open Engine Lib and Open DJ Lighting do it:
//!
//! - [`beats`]: the beats and downbeats (Beat This!, a neural network, through `beat-this`) and
//!   the key (libKeyFinder), from one decoding of the file (feature `beats-and-key`); and
//!   a steadier grid without the holes and extra beats the network leaves (`regularize`).
//! - [`structure`]: where the track's parts are on its beatgrid: mix in, breakdowns, drops,
//!   mix out, from the levels of three bands per bar.
//! - [`character`]: how energetic the track is and whether it has vocals, from Essentia's
//!   models run with ONNX Runtime (feature `character`; [`onnx`] loads the runtime).
//! - [`waveform`]: the levels of the low, mid and high bands, 100 columns a second, for a
//!   scrolling waveform; [`overview`]: the same for a whole-track overview.
//! - [`parts`]: the parts (intro, groove, build-up, drop, breakdown, outro) from the
//!   structure's sections and the bands' levels on the beats, with bars that start again where
//!   a drop comes back.
//! - [`events`]: short moments in the full parts: drop-outs (the kick pulled for a beat to two
//!   bars) and ratchets (rolls of kick hits), from the low band of the waveform's peaks.
//! - [`decode`]: decoding and resampling with ffmpeg, for the analyses that need it.
//!
//! The models are files, not part of the crate (their licences differ, and they are big): the
//! caller says where they are.

pub mod beats;
#[cfg(feature = "character")]
pub mod character;
pub mod decode;
pub mod events;
#[cfg(feature = "character")]
pub mod onnx;
pub mod overview;
pub mod parts;
pub mod structure;
pub mod waveform;
