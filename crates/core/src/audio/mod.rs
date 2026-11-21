//! Audio plumbing shared by capture and processing: placing buffers on the
//! meeting clock, resampling, and the Ogg Opus track files.

pub mod opus_file;
pub mod resample;
pub mod timeline;
