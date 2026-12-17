//! Playing tracks for DJ software, as Open Engine Lib does it:
//!
//! - [`engine`]: a play queue on an audio thread of its own: play, pause, seek, next and
//!   previous, its status, scratching, stems.
//! - [`player`]: the audio output behind a trait ([`player::Output`]), rodio's in the program
//!   and a recording one in tests.
//! - [`scratch`]: scratching: a window of the track decoded around the playhead and played at
//!   the speed and direction of the hand.
//! - [`stems`]: Engine DJ's stems files (four stereo stems in one encrypted 8-channel AAC file):
//!   decrypted with the key the user gives (it is not part of this crate), decoded with ffmpeg
//!   and mixed per stem; and written the way Engine writes them.
//! - [`ffmpeg`]: which ffmpeg is used.

pub mod engine;
pub mod ffmpeg;
pub mod player;
pub mod scratch;
pub mod stems;
