//! Audio plumbing shared by capture and processing: placing buffers on the
//! meeting clock, resampling, changing speed, Ogg Opus track files, mixing them, playback,
//! reading WAV files, and decoding imported files.

pub mod decode;
pub mod mix;
pub mod opus_file;
pub mod playback;
pub mod resample;
pub mod stretch;
pub mod timeline;
pub mod wav;
