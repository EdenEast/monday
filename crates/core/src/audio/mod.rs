//! Audio plumbing shared by capture and processing: placing buffers on the
//! meeting clock, resampling, Ogg Opus track files, playback, and reading WAV
//! files.

pub mod opus_file;
pub mod playback;
pub mod resample;
pub mod timeline;
pub mod wav;
