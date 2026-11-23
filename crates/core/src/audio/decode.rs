//! Decodes an audio file someone imports (#16): WAV, MP3, M4A/AAC, FLAC,
//! Ogg Vorbis and Ogg Opus.
//!
//! Symphonia reads every container and every codec but Opus, which it has no
//! decoder for. An Ogg Opus file goes through [`opus_file`] instead, the
//! libopus reader Monday's own tracks use.
//!
//! Samples come out at the file's own rate and channels, block by block, so
//! a long file never needs to fit in memory. Each block says how far through
//! the file it is, by bytes read, for a progress bar.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::num::{NonZeroU16, NonZeroU32};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use super::opus_file;
use crate::BoxError;

/// Decoded samples from one stretch of the file.
#[derive(Debug, Clone, Copy)]
pub struct Block<'a> {
    pub rate: NonZeroU32,
    pub channels: NonZeroU16,
    /// Interleaved.
    pub samples: &'a [f32],
    /// How far through the file this block ends, from 0 to 1.
    pub progress: f32,
}

/// Decodes the file at `path`, handing `sink` one block at a time. An error
/// from `sink` stops decoding and is returned as it is.
///
/// A file that is cut short (a recorder that stopped mid-write) decodes up
/// to the damage. Packets that fail to decode are skipped, or concealed in
/// an Opus file, with a warning in the log.
pub fn decode(
    path: &Path,
    sink: &mut dyn FnMut(Block<'_>) -> Result<(), BoxError>,
) -> Result<(), BoxError> {
    let (source, progress) = Counted::open(path)?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
    let probed = symphonia::default::get_probe().probe(
        &hint,
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    );
    let mut format = match probed {
        Ok(format) => format,
        // Symphonia's Ogg reader refuses a file whose last page is torn,
        // as a recorder that stopped mid-write leaves it. The Opus reader
        // reads up to the tear.
        Err(_) if is_ogg_opus(path) => return decode_opus(path, sink),
        Err(_) => {
            return Err("not a supported audio file (WAV, MP3, M4A, FLAC, Ogg or Opus)".into());
        }
    };
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("the file has no audio track")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("the file's audio format is not known")?;
    if params.codec == CODEC_ID_OPUS {
        if format.format_info().short_name != "ogg" {
            return Err("Opus audio is supported in Ogg files (.opus, .ogg) only".into());
        }
        drop(format);
        return decode_opus(path, sink);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| "the file's audio codec is not supported")?;
    let track_id = track.id;
    let mut samples = Vec::new();
    let mut skipped = 0u64;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                log::warn!("{} ends early; importing up to there", path.display());
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                log::warn!(
                    "{} chains several streams; importing the first",
                    path.display()
                );
                break;
            }
            Err(error) => return Err(error.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            Err(SymphoniaError::DecodeError(why)) => {
                log::debug!("skipping a damaged packet: {why}");
                skipped += 1;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let spec = audio.spec();
        let rate = NonZeroU32::new(spec.rate()).ok_or("the audio has no sample rate")?;
        let channels = u16::try_from(spec.channels().count())
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or("the audio has no channels")?;
        audio.copy_to_vec_interleaved(&mut samples);
        sink(Block {
            rate,
            channels,
            samples: &samples,
            progress: progress.fraction(),
        })?;
    }
    if skipped > 0 {
        log::warn!("skipped {skipped} damaged packets in {}", path.display());
    }
    Ok(())
}

fn decode_opus(
    path: &Path,
    sink: &mut dyn FnMut(Block<'_>) -> Result<(), BoxError>,
) -> Result<(), BoxError> {
    let (source, progress) = Counted::open(path)?;
    let mut failure = None;
    opus_file::read_stream(BufReader::new(source), &mut |channels, samples| {
        let block = Block {
            rate: NonZeroU32::new(opus_file::RATE).unwrap_or(NonZeroU32::MIN),
            channels,
            samples,
            progress: progress.fraction(),
        };
        match sink(block) {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => {
                failure = Some(error);
                ControlFlow::Break(())
            }
        }
    })?;
    failure.map_or(Ok(()), Err)
}

/// Whether the file starts like Ogg Opus: an Ogg page holding `OpusHead`.
fn is_ogg_opus(path: &Path) -> bool {
    let mut start = [0u8; 64];
    let read = File::open(path).and_then(|mut file| file.read(&mut start));
    read.is_ok_and(|n| {
        start.starts_with(b"OggS") && start[..n].windows(8).any(|w| w == b"OpusHead")
    })
}

/// A file that counts the bytes read from it, for progress.
struct Counted {
    file: File,
    position: Arc<AtomicU64>,
}

/// How far a [`Counted`] file has been read.
struct Progress {
    position: Arc<AtomicU64>,
    len: u64,
}

impl Counted {
    fn open(path: &Path) -> io::Result<(Self, Progress)> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let position = Arc::new(AtomicU64::new(0));
        let progress = Progress {
            position: position.clone(),
            len,
        };
        Ok((Self { file, position }, progress))
    }
}

impl Progress {
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "a progress fraction"
    )]
    fn fraction(&self) -> f32 {
        if self.len == 0 {
            return 1.0;
        }
        (self.position.load(Ordering::Relaxed) as f64 / self.len as f64).min(1.0) as f32
    }
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(buf)?;
        self.position.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = self.file.seek(to)?;
        self.position.store(at, Ordering::Relaxed);
        Ok(at)
    }
}

impl MediaSource for Counted {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.file.metadata().ok().map(|meta| meta.len())
    }
}
