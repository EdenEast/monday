//! Ogg Opus track files (D10, D14).
//!
//! Tracks are encoded at 48 kHz (Opus's native rate) with the device's
//! channels, mono or stereo. An Ogg page is closed and flushed to the OS
//! every second, and every page is self-delimiting and checksummed. So a
//! killed recorder leaves a file that decodes up to its last full page, and
//! [`read`] treats a torn last page as the end of the file. A paused
//! recording closes its page early ([`OpusWriter::flush`]), so a crash
//! during a long pause loses nothing from before it.
//!
//! The encoder is libopus (the `opus` crate, which builds the reference C
//! library). There is no mature pure-Rust Opus encoder yet.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::num::NonZeroU16;
use std::ops::ControlFlow;
use std::path::Path;
use std::time::Duration;

use ogg::{PacketReader, PacketWriteEndInfo, PacketWriter};

/// Opus always runs at 48 kHz internally; tracks are stored at this rate.
pub const RATE: u32 = 48_000;
/// 20 ms, Opus's usual frame.
const FRAME: usize = 960;
/// Packets per Ogg page: one page per second.
const PAGE_PACKETS: u32 = 50;
/// Per channel. About 15 MB per hour for a mono track, as D10 plans.
const BITRATE_PER_CHANNEL: i32 = 32_000;
const SERIAL: u32 = 0x4d6f_6e64; // "Mond"
const MAX_PACKET: usize = 4_000;

fn opus_error(error: &opus::Error) -> io::Error {
    io::Error::other(error.to_string())
}

fn ogg_error(error: &ogg::OggReadError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn channel_layout(channels: u16) -> io::Result<opus::Channels> {
    match channels {
        1 => Ok(opus::Channels::Mono),
        2 => Ok(opus::Channels::Stereo),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Opus tracks are mono or stereo, not {other} channels"),
        )),
    }
}

/// Writes one track incrementally.
pub struct OpusWriter {
    encoder: opus::Encoder,
    ogg: PacketWriter<'static, BufWriter<File>>,
    channels: usize,
    pre_skip: u64,
    /// Interleaved samples not yet encoded (less than one frame).
    pending: Vec<f32>,
    /// Frames (per channel) handed to the writer, padding excluded.
    frames: u64,
    /// Frames encoded so far, padding included.
    encoded: u64,
    packets_in_page: u32,
    packet: Vec<u8>,
    /// The newest encoded packet and its granule position, not yet handed
    /// to the Ogg writer. An Ogg page can only end on a packet, so keeping
    /// one back lets [`OpusWriter::flush`] end the page at any time.
    held: Option<(Vec<u8>, u64)>,
}

impl OpusWriter {
    /// Creates the file and writes its headers, flushed at once, so even a
    /// track that never receives audio is a valid, empty file.
    pub fn create(path: &Path, channels: u16) -> io::Result<Self> {
        let layout = channel_layout(channels)?;
        let mut encoder = opus::Encoder::new(RATE, layout, opus::Application::Audio)
            .map_err(|e| opus_error(&e))?;
        encoder
            .set_bitrate(opus::Bitrate::Bits(
                BITRATE_PER_CHANNEL * i32::from(channels),
            ))
            .map_err(|e| opus_error(&e))?;
        let pre_skip =
            u16::try_from(encoder.get_lookahead().map_err(|e| opus_error(&e))?).unwrap_or(312);

        let mut ogg = PacketWriter::new(BufWriter::new(File::create(path)?));
        // RFC 7845 identification header.
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1); // version
        head.push(u8::try_from(channels).unwrap_or(1));
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&RATE.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        head.push(0); // mapping family: mono or stereo
        ogg.write_packet(head, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
        let vendor = b"monday";
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&u32::try_from(vendor.len()).unwrap_or(0).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes()); // no comments
        ogg.write_packet(tags, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
        ogg.inner_mut().flush()?;

        Ok(Self {
            encoder,
            ogg,
            channels: usize::from(channels),
            pre_skip: u64::from(pre_skip),
            pending: Vec::with_capacity(FRAME * 2),
            frames: 0,
            encoded: 0,
            packets_in_page: 0,
            packet: vec![0; MAX_PACKET],
            held: None,
        })
    }

    /// Frames written so far, per channel.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Appends interleaved samples at 48 kHz.
    pub fn write(&mut self, interleaved: &[f32]) -> io::Result<()> {
        self.push(interleaved)?;
        self.frames += (interleaved.len() / self.channels) as u64;
        Ok(())
    }

    /// Encodes samples without counting them as track frames.
    fn push(&mut self, interleaved: &[f32]) -> io::Result<()> {
        let frame_len = FRAME * self.channels;
        let mut rest = interleaved;
        while !rest.is_empty() {
            let take = (frame_len - self.pending.len()).min(rest.len());
            self.pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.pending.len() == frame_len {
                self.encode_pending(PacketWriteEndInfo::NormalPacket)?;
            }
        }
        Ok(())
    }

    /// Appends `frames` frames of silence.
    pub fn write_silence(&mut self, frames: u64) -> io::Result<()> {
        let block = vec![0f32; FRAME * self.channels];
        let mut left = frames;
        while left > 0 {
            let n = usize::try_from(left.min(FRAME as u64)).unwrap_or(FRAME);
            self.write(&block[..n * self.channels])?;
            left -= n as u64;
        }
        Ok(())
    }

    /// Closes the current Ogg page and flushes it to the OS, so everything
    /// encoded so far survives a crash. Samples short of a whole Opus frame
    /// (under 20 ms) wait for the next write. Used when a recording pauses.
    pub fn flush(&mut self) -> io::Result<()> {
        self.write_held(true)
    }

    /// Encodes what is left, marks the end of the stream and flushes.
    /// Returns the track length in frames.
    pub fn finish(mut self) -> io::Result<u64> {
        // The encoder holds back `pre_skip` frames of look-ahead. Push them
        // out with silence, then pad the last packet to a whole frame.
        let lookahead = vec![0f32; usize::try_from(self.pre_skip).unwrap_or(0) * self.channels];
        self.push(&lookahead)?;
        self.pending.resize(FRAME * self.channels, 0.0);
        self.encode_pending(PacketWriteEndInfo::EndStream)?;
        let mut file = self.ogg.into_inner();
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(self.frames)
    }

    /// Encodes the pending frame. A normal packet is held back (see
    /// `held`); the last packet of the stream is written at once.
    fn encode_pending(&mut self, end: PacketWriteEndInfo) -> io::Result<()> {
        let len = self
            .encoder
            .encode_float(&self.pending, &mut self.packet)
            .map_err(|e| opus_error(&e))?;
        self.pending.clear();
        self.encoded += FRAME as u64;
        self.write_held(false)?;
        let packet = self.packet[..len].to_vec();
        if end == PacketWriteEndInfo::EndStream {
            // The final page's granule counts real frames only, so decoders
            // trim the padding (RFC 7845 end trimming).
            let granule = self.pre_skip + self.frames;
            self.ogg.write_packet(packet, SERIAL, end, granule)?;
            self.packets_in_page = 0;
            self.ogg.inner_mut().flush()?;
        } else {
            self.held = Some((packet, self.pre_skip + self.encoded));
        }
        Ok(())
    }

    /// Hands the held packet to the Ogg writer. The page ends with it once
    /// it holds a second of packets, or when `end_page` asks.
    fn write_held(&mut self, end_page: bool) -> io::Result<()> {
        let Some((packet, granule)) = self.held.take() else {
            return Ok(());
        };
        self.packets_in_page += 1;
        let end = if end_page || self.packets_in_page >= PAGE_PACKETS {
            PacketWriteEndInfo::EndPage
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        self.ogg.write_packet(packet, SERIAL, end, granule)?;
        if end == PacketWriteEndInfo::EndPage {
            self.packets_in_page = 0;
            self.ogg.inner_mut().flush()?;
        }
        Ok(())
    }
}

/// A decoded track.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub channels: u16,
    /// Interleaved samples at 48 kHz.
    pub samples: Vec<f32>,
}

/// Decodes a whole track, calling `sink` with interleaved 48 kHz samples as
/// they are decoded, so a long track need not fit in memory. `sink` can
/// stop early with `ControlFlow::Break`. Returns the channel count. A torn
/// final page (the recorder was killed) ends the track quietly.
pub fn read(path: &Path, sink: &mut dyn FnMut(&[f32]) -> ControlFlow<()>) -> io::Result<u16> {
    read_stream(BufReader::new(File::open(path)?), &mut |_, samples| {
        sink(samples)
    })
    .map(NonZeroU16::get)
}

/// [`read`] from an open stream, such as an imported file being counted
/// for progress. `sink` also gets the channel count. A packet that fails to
/// decode, as in a damaged file from elsewhere, is concealed with libopus's
/// packet loss concealment, so the audio after it keeps its timing.
pub fn read_stream(
    stream: impl Read + Seek,
    sink: &mut dyn FnMut(NonZeroU16, &[f32]) -> ControlFlow<()>,
) -> io::Result<NonZeroU16> {
    let mut reader = PacketReader::new(stream);
    let head = reader
        .read_packet()
        .map_err(|e| ogg_error(&e))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "empty Opus file"))?;
    let (channels, pre_skip) = parse_head(&head.data)?;
    let mut skip = usize::from(pre_skip);
    let mut decoder =
        opus::Decoder::new(RATE, channel_layout(channels)?).map_err(|e| opus_error(&e))?;
    let count = NonZeroU16::new(channels)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Opus header has no channels"))?;
    let width = usize::from(channels);
    let mut out = vec![0f32; 5_760 * width]; // 120 ms, the longest Opus packet
    let mut produced: u64 = 0;
    let mut first = true;
    let mut concealed = 0u64;
    loop {
        let packet = match reader.read_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // A torn or missing last page: the recorder stopped mid-write.
            Err(_) if !first => break,
            Err(error) => return Err(ogg_error(&error)),
        };
        if first {
            // The comment header.
            first = false;
            continue;
        }
        let frames = decode(&mut decoder, &packet.data, &mut out, width).unwrap_or_else(|lost| {
            concealed += 1;
            lost
        });
        let mut start = skip.min(frames);
        skip -= start;
        let mut end = frames;
        if packet.last_in_stream() {
            // End trimming: the final granule counts real frames only.
            let total = packet.absgp_page().saturating_sub(u64::from(pre_skip));
            let keep = usize::try_from(total.saturating_sub(produced)).unwrap_or(frames);
            end = (start + keep).min(frames);
            start = start.min(end);
        }
        produced += (end - start) as u64;
        if sink(count, &out[start * width..end * width]).is_break() || packet.last_in_stream() {
            break;
        }
    }
    if concealed > 0 {
        log::warn!("concealed {concealed} damaged Opus packets");
    }
    Ok(count)
}

/// Decodes one packet into `out` and returns its frames. If it is damaged,
/// returns as `Err` the frames that conceal it: as many as the packet says it
/// held (20 ms if even that is unreadable), or that much silence.
fn decode(
    decoder: &mut opus::Decoder,
    packet: &[u8],
    out: &mut [f32],
    width: usize,
) -> Result<usize, usize> {
    decoder.decode_float(packet, out, false).map_err(|_| {
        let lost = decoder.get_nb_samples(packet).unwrap_or(FRAME);
        let lost = lost.min(out.len() / width);
        decoder
            .decode_float(&[], &mut out[..lost * width], false)
            .unwrap_or_else(|_| {
                out[..lost * width].fill(0.0);
                lost
            })
    })
}

/// Decodes a whole track into memory. For short tracks and tests.
pub fn read_all(path: &Path) -> io::Result<Decoded> {
    let mut samples = Vec::new();
    let channels = read(path, &mut |chunk| {
        samples.extend_from_slice(chunk);
        ControlFlow::Continue(())
    })?;
    Ok(Decoded { channels, samples })
}

/// Decodes the part of a track between `from` and `to`.
pub fn read_range(path: &Path, from: Duration, to: Duration) -> io::Result<Decoded> {
    let mut reader = Reader::open(path, from)?;
    let channels = reader.channels();
    let wanted = usize::try_from(frames(to.saturating_sub(from)))
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(channels));
    let mut samples = Vec::new();
    while samples.len() < wanted
        && let Some(decoded) = reader.next_samples()
    {
        samples.extend_from_slice(decoded);
    }
    samples.truncate(wanted);
    Ok(Decoded { channels, samples })
}

/// Frames in a length of time.
fn frames(length: Duration) -> u64 {
    u64::try_from(length.as_micros() * u128::from(RATE) / 1_000_000).unwrap_or(u64::MAX)
}

/// Decodes a track from any point to its end, a packet at a time. It seeks by
/// granule position instead of decoding from the start, so it is quick
/// anywhere in a long meeting. Decoding begins 80 ms early, as RFC 7845
/// recommends, so the decoder has settled by then.
pub struct Reader {
    packets: PacketReader<BufReader<File>>,
    decoder: opus::Decoder,
    channels: u16,
    /// The first position to return. Positions count frames from the start of
    /// the stream, pre-skip included.
    start: u64,
    /// The end of the last packet decoded.
    position: u64,
    /// Read while seeking and not yet decoded.
    queued: VecDeque<ogg::Packet>,
    /// One decoded packet.
    out: Vec<f32>,
    done: bool,
}

impl Reader {
    pub fn open(path: &Path, from: Duration) -> io::Result<Self> {
        const PREROLL: Duration = Duration::from_millis(80);
        let mut reader = PacketReader::new(BufReader::new(File::open(path)?));
        let head = reader
            .read_packet()
            .map_err(|e| ogg_error(&e))?
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "empty Opus file"))?;
        let (channels, pre_skip) = parse_head(&head.data)?;
        let pre_skip = u64::from(pre_skip);
        let goal = pre_skip + frames(from.saturating_sub(PREROLL));
        let decoder =
            opus::Decoder::new(RATE, channel_layout(channels)?).map_err(|e| opus_error(&e))?;

        // If the seek starts on an audio page, buffer it to recover the
        // starting position from its granule and packet durations.
        let mut queued: VecDeque<ogg::Packet> = VecDeque::new();
        let mut position = 0;
        if goal > pre_skip && reader.seek_absgp(None, goal).map_err(|e| ogg_error(&e))? {
            while let Some(packet) = reader.read_packet().map_err(|e| ogg_error(&e))? {
                let granule = packet.absgp_page();
                // A seek near the beginning can land on the headers. After
                // OpusTags, the next packet starts at decoded position zero.
                if granule == 0 && packet.data.starts_with(b"OpusHead") {
                    continue;
                }
                if granule == 0 && packet.data.starts_with(b"OpusTags") {
                    break;
                }
                let last = packet.last_in_page();
                queued.push_back(packet);
                if last {
                    let mut length = 0u64;
                    for packet in &queued {
                        length += decoder
                            .get_nb_samples(&packet.data)
                            .map_err(|e| opus_error(&e))? as u64;
                    }
                    position = granule.saturating_sub(length);
                    break;
                }
            }
        } else {
            // From the start: skip the comment header.
            let _ = reader.read_packet();
        }
        Ok(Self {
            packets: reader,
            decoder,
            channels,
            start: pre_skip + frames(from),
            position,
            queued,
            out: vec![0f32; 5_760 * usize::from(channels)], // 120 ms, the longest Opus packet
            done: false,
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// The next interleaved samples at 48 kHz. `None` at the end of the
    /// track; a torn last page ends it quietly. Damaged packets are concealed.
    pub fn next_samples(&mut self) -> Option<&[f32]> {
        let width = usize::from(self.channels);
        while !self.done {
            let next = self.queued.pop_front();
            let Some(packet) = next.or_else(|| self.packets.read_packet().ok().flatten()) else {
                self.done = true;
                break;
            };
            let frames = decode(&mut self.decoder, &packet.data, &mut self.out, width)
                .unwrap_or_else(|concealed| concealed);
            // The final page's granule counts real frames only (end trimming).
            self.done = packet.last_in_stream();
            let end = if self.done {
                packet.absgp_page()
            } else {
                u64::MAX
            };
            let begin = self.position;
            self.position += frames as u64;
            let within = |at: u64| {
                usize::try_from(at.saturating_sub(begin))
                    .unwrap_or(frames)
                    .min(frames)
            };
            let (keep_from, keep_to) = (within(self.start), within(end));
            if keep_from < keep_to {
                return Some(&self.out[keep_from * width..keep_to * width]);
            }
        }
        None
    }
}

/// A track's channel count, from its header.
pub fn channels(path: &Path) -> io::Result<u16> {
    let mut reader = PacketReader::new(BufReader::new(File::open(path)?));
    let head = reader
        .read_packet()
        .map_err(|e| ogg_error(&e))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "empty Opus file"))?;
    parse_head(&head.data).map(|(channels, _)| channels)
}

/// Channels and pre-skip from an `OpusHead` packet.
fn parse_head(data: &[u8]) -> io::Result<(u16, u16)> {
    if data.len() < 19 || &data[..8] != b"OpusHead" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not an Ogg Opus file",
        ));
    }
    Ok((u16::from(data[9]), u16::from_le_bytes([data[10], data[11]])))
}

/// A track's length, read from its page headers without decoding. For a
/// killed recorder's file, the length up to its last complete page.
pub fn duration(path: &Path) -> io::Result<Duration> {
    let mut reader = PacketReader::new(BufReader::new(File::open(path)?));
    let mut pre_skip = 0;
    let mut granule = 0;
    let mut first = true;
    // A torn last page ends the scan, like the end of the file.
    while let Ok(Some(packet)) = reader.read_packet() {
        if first {
            first = false;
            pre_skip = u64::from(parse_head(&packet.data)?.1);
        } else if packet.last_in_page() {
            granule = packet.absgp_page();
        }
    }
    Ok(Duration::from_micros(
        granule.saturating_sub(pre_skip) * 1_000_000 / u64::from(RATE),
    ))
}

/// The length of the longest of these tracks that can be read.
pub fn longest<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Duration {
    let lengths = paths
        .into_iter()
        .filter_map(|path| duration(path.as_ref()).ok());
    lengths.max().unwrap_or_default()
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "test signal arithmetic on small numbers"
)]
mod tests {
    use super::*;

    fn tone(frames: usize, channels: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin() * 0.5;
                std::iter::repeat_n(s, channels)
            })
            .collect()
    }

    /// Opus's look-ahead at 48 kHz is 312 frames (6.5 ms).
    fn within_lookahead(len: usize, expected: usize) -> bool {
        (expected - 400..=expected).contains(&len)
    }

    #[test]
    fn round_trips_length_and_level() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 2).unwrap();
        // An awkward length: not a whole number of Opus frames.
        let input = tone(48_000 + 123, 2);
        writer.write(&input[..1_000]).unwrap();
        writer.write(&input[1_000..]).unwrap();
        writer.write_silence(4_800).unwrap();
        assert_eq!(writer.finish().unwrap(), 48_123 + 4_800);

        let decoded = read_all(&path).unwrap();
        assert_eq!(decoded.channels, 2);
        assert_eq!(decoded.samples.len(), (48_123 + 4_800) * 2);
        assert_eq!(
            duration(&path).unwrap().as_micros(),
            52_923 * 1_000_000 / 48_000
        );
        let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        let level = rms(&decoded.samples[10_000..90_000]);
        assert!((level - 0.354).abs() < 0.02, "rms {level}");
        assert!(rms(&decoded.samples[(48_200 * 2)..]) < 0.01);
    }

    #[test]
    fn a_killed_writer_leaves_every_flushed_second() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 1).unwrap();
        writer.write(&tone(48_000 * 3 + 5_000, 1)).unwrap();
        // Simulate a kill: the process dies without finishing. Dropping the
        // writer does not flush its buffered last page.
        std::mem::forget(writer);
        let decoded = read_all(&path).unwrap();
        // Three flushed pages, less the encoder's look-ahead (pre-skip).
        assert!(within_lookahead(decoded.samples.len(), 48_000 * 3));
        // The scan reports what was recorded; decoding loses the codec delay.
        assert_eq!(duration(&path).unwrap(), Duration::from_secs(3));
    }

    #[test]
    fn a_flush_keeps_everything_encoded_through_a_kill() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 1).unwrap();
        // Half a page, as when a recording pauses mid-second.
        writer.write(&tone(48_000 + 24_000, 1)).unwrap();
        writer.flush().unwrap();
        std::mem::forget(writer);
        // 75 whole Opus frames are on disk.
        assert_eq!(duration(&path).unwrap(), Duration::from_millis(1_500));
        let decoded = read_all(&path).unwrap();
        assert!(within_lookahead(decoded.samples.len(), 72_000));
    }

    #[test]
    fn writing_carries_on_after_a_flush() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 2).unwrap();
        let input = tone(48_000 * 2 + 500, 2);
        writer.write(&input[..30_001 * 2]).unwrap();
        writer.flush().unwrap();
        // Flushing twice, or with nothing new, changes nothing.
        writer.flush().unwrap();
        writer.write(&input[30_001 * 2..]).unwrap();
        assert_eq!(writer.finish().unwrap(), 96_500);
        let decoded = read_all(&path).unwrap();
        assert_eq!(decoded.samples.len(), 96_500 * 2);
    }

    #[test]
    fn a_torn_last_page_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 1).unwrap();
        writer.write(&tone(48_000 * 2, 1)).unwrap();
        writer.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // Cut the file in the middle of the second page of audio.
        std::fs::write(&path, &bytes[..bytes.len() - 500]).unwrap();
        let decoded = read_all(&path).unwrap();
        assert!(within_lookahead(decoded.samples.len(), 48_000));
    }

    #[test]
    fn an_early_range_matches_the_full_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 1).unwrap();
        writer.write(&tone(48_000 * 2, 1)).unwrap();
        writer.finish().unwrap();

        let range = read_range(
            &path,
            Duration::from_millis(270),
            Duration::from_millis(1_200),
        )
        .unwrap();
        let full = read_all(&path).unwrap();
        assert_eq!(range.samples, full.samples[270 * 48..1_200 * 48]);
    }

    #[test]
    fn a_range_seeks_and_matches_the_full_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 2).unwrap();
        // A rising ramp, so a misplaced range shows up as a different level.
        let ramp: Vec<f32> = (0..48_000 * 6)
            .flat_map(|i| {
                let s = (i as f32 * 0.05).sin() * (i as f32 / (48_000.0 * 6.0));
                [s, s]
            })
            .collect();
        writer.write(&ramp).unwrap();
        writer.finish().unwrap();
        let full = read_all(&path).unwrap().samples;

        for (from_ms, to_ms) in [(0, 500), (2_300, 3_100), (4_990, 6_000), (5_500, 9_000)] {
            let range = read_range(
                &path,
                Duration::from_millis(from_ms),
                Duration::from_millis(to_ms),
            )
            .unwrap();
            let lo = (from_ms as usize * 48) * 2;
            let hi = ((to_ms as usize * 48) * 2).min(full.len());
            assert_eq!(range.samples.len(), hi - lo, "{from_ms}..{to_ms}");
            // Seeking restarts the decoder, so samples differ slightly at
            // first; the level must match.
            let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
            let (a, b) = (rms(&range.samples), rms(&full[lo..hi]));
            assert!((a - b).abs() < 0.02, "{from_ms}..{to_ms}: {a} vs {b}");
        }
    }

    #[test]
    fn reading_on_from_a_point_gives_the_rest_of_the_track() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let mut writer = OpusWriter::create(&path, 1).unwrap();
        // 3.5 s, rising, so audio from the wrong place has another level.
        let length = 48_000 * 7 / 2;
        let ramp: Vec<f32> = (0..length)
            .map(|i| (i as f32 * 0.05).sin() * (i as f32 / length as f32))
            .collect();
        writer.write(&ramp).unwrap();
        writer.finish().unwrap();
        let rest = |from_ms| {
            let mut reader = Reader::open(&path, Duration::from_millis(from_ms)).unwrap();
            let mut samples = Vec::new();
            while let Some(piece) = reader.next_samples() {
                samples.extend_from_slice(piece);
            }
            samples
        };
        let peak = |x: &[f32]| x.iter().fold(0f32, |peak, s| peak.max(s.abs()));
        for from_ms in [0, 40, 1_000, 2_510] {
            let samples = rest(from_ms);
            assert_eq!(samples.len(), length - from_ms as usize * 48, "{from_ms}");
            let second = &samples[..48_000.min(samples.len())];
            let expected = (from_ms as f32 / 1_000.0 + second.len() as f32 / 48_000.0) / 3.5;
            assert!((peak(second) - expected).abs() < 0.06, "{from_ms}");
        }
        // A track can end before the other one does.
        assert!(rest(3_500).is_empty());
        assert!(rest(60_000).is_empty());
    }

    #[test]
    fn a_track_that_never_got_audio_is_valid_and_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.opus");
        let writer = OpusWriter::create(&path, 2).unwrap();
        std::mem::forget(writer);
        assert!(read_all(&path).unwrap().samples.is_empty());
    }
}
