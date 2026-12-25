//! Speaker examples use actual speech spans and only the system track.

use std::io;
use std::time::Duration;

use stenna_core::audio::mix::Mix;
use stenna_core::meeting::{Pause, Segment, SegmentId, Source, Span, SpeakerId, Track, Voice};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Example {
    pub segment: SegmentId,
    pub span: Span,
}

/// Longer speech first, with stable ordering for equally long examples.
/// Mic interjections and silence after a segment do not affect its length.
pub fn for_speaker(segments: &[Segment], pauses: &[Pause], speaker: SpeakerId) -> Vec<Example> {
    let mut examples: Vec<_> = segments
        .iter()
        .filter_map(|segment| {
            if segment.voice != Voice::Remote(Some(speaker)) || segment.text.trim().is_empty() {
                return None;
            }
            let start = segment.span.start;
            let end = pauses
                .iter()
                .map(|pause| pause.at)
                .filter(|&at| at > start)
                .fold(
                    segment.span.end().min(start + Duration::from_secs(8)),
                    Duration::min,
                );
            (end > start).then_some(Example {
                segment: segment.id,
                span: Span::between(start, end),
            })
        })
        .collect();
    examples.sort_by(|a, b| {
        b.span
            .len
            .cmp(&a.span.len)
            .then(a.span.start.cmp(&b.span.start))
            .then(a.segment.cmp(&b.segment))
    });
    examples
}

impl Example {
    /// Opens only the recorded source that contains diarized speakers.
    pub fn open(self, tracks: &[Track], from: Duration) -> io::Result<Mix> {
        let paths: Vec<_> = tracks
            .iter()
            .filter(|track| track.source == Source::System)
            .map(|track| &track.audio_path)
            .collect();
        if paths.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "this speaker has no recorded audio",
            ));
        }
        let from = from.clamp(self.span.start, self.span.end());
        Ok(Mix::open(&paths, from)?.take(self.span.end().saturating_sub(from)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stenna_core::meeting::MeetingId;

    fn line(id: u64, start: u64, len: u64, voice: Voice) -> Segment {
        Segment {
            id: SegmentId::new(id),
            meeting: MeetingId::new(1),
            span: Span {
                start: Duration::from_millis(start),
                len: Duration::from_millis(len),
            },
            text: "Spoken words".into(),
            voice,
            dictation: false,
        }
    }

    #[test]
    fn speech_wins_over_silence_and_mic_overlap_does_not_cut_it_short() {
        let speaker = SpeakerId::new(1);
        let remote = Voice::Remote(Some(speaker));
        let segments = [
            line(1, 0, 300, remote),
            line(2, 10_000, 6_000, remote),
            line(3, 10_000, 1_000, Voice::Me),
            line(4, 30_000, 20_000, remote),
        ];
        let examples = for_speaker(&segments, &[], speaker);
        assert_eq!(
            examples
                .iter()
                .map(|e| (e.segment.get(), e.span.len.as_millis()))
                .collect::<Vec<_>>(),
            [(4, 8_000), (2, 6_000), (1, 300)]
        );
    }

    #[test]
    fn examples_end_at_pauses_and_skip_empty_or_other_speakers() {
        let speaker = SpeakerId::new(1);
        let mut empty = line(2, 9_000, 3_000, Voice::Remote(Some(speaker)));
        empty.text.clear();
        let examples = for_speaker(
            &[
                line(1, 1_000, 6_000, Voice::Remote(Some(speaker))),
                empty,
                line(3, 8_000, 1_000, Voice::Remote(Some(SpeakerId::new(2)))),
            ],
            &[Pause {
                at: Duration::from_secs(3),
                length: Some(Duration::from_secs(10)),
            }],
            speaker,
        );
        assert_eq!(
            examples,
            [Example {
                segment: SegmentId::new(1),
                span: Span::between(Duration::from_secs(1), Duration::from_secs(3))
            }]
        );
    }

    #[test]
    fn a_preview_excludes_the_mic_and_ends_at_the_real_speech_boundary() {
        use std::num::{NonZeroU16, NonZeroU32};
        use stenna_core::audio::opus_file::OpusWriter;
        let dir = tempfile::tempdir().unwrap();
        let make_track = |source: Source, loud: bool| {
            let path = dir.path().join(format!("{}.opus", source.name()));
            let mut writer = OpusWriter::create(&path, 1).unwrap();
            let samples: Vec<_> = (0..48_000)
                .map(|i| {
                    if loud {
                        if i % 100 < 50 { 0.5 } else { -0.5 }
                    } else {
                        0.0
                    }
                })
                .collect();
            writer.write(&samples).unwrap();
            writer.finish().unwrap();
            Track {
                meeting: MeetingId::new(1),
                source,
                audio_path: path,
                sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
                channels: NonZeroU16::new(1).unwrap(),
            }
        };
        let tracks = [
            make_track(Source::Mic, true),
            make_track(Source::System, false),
        ];
        let clip = Example {
            segment: SegmentId::new(1),
            span: Span::between(Duration::from_millis(250), Duration::from_millis(400)),
        };
        let decode = || {
            let mut mix = clip.open(&tracks, Duration::from_millis(300)).unwrap();
            std::iter::from_fn(|| mix.next_block())
                .flatten()
                .collect::<Vec<_>>()
        };
        let silent = decode();
        assert_eq!(silent.len(), 9_600); // 100 ms of stereo, from the scrub point.
        assert!(silent.iter().all(|s| s.abs() < 0.001));
        make_track(Source::System, true);
        assert!(decode().iter().any(|s| s.abs() > 0.1));
        assert!(clip.open(&tracks[..1], Duration::ZERO).is_err());
    }
}
