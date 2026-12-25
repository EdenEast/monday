//! Doing part of a `Ready` meeting's processing again, for all of it or for
//! one stretch: transcribing it, such as after switching to a better speech
//! model or where the text came out wrong, or finding who spoke.
//!
//! ```text
//! transcript: each track ─► read the stretch back ─► SpeechPath ─► new lines
//!             old system lines ─► speaker turns ─► a speaker for each new word
//! speakers:   system track ─► read the stretch back ─► diarizer ─► turns
//!             turns ─► a speaker for each word ─► matched to the old speakers
//! then: the changes land in one transaction
//! ```
//!
//! The audio is read back from the meeting's tracks. Each change lands in
//! one transaction, so a failure, a shutdown or a crash leaves the
//! transcript as it was. The meeting stays `Ready` throughout, and nothing
//! needs recovering at the next start.
//!
//! A stretch is widened so that it never cuts a line in two: every line it
//! touches, on either track, is done again whole. Each track is read with a
//! little audio either side, so the first and last words are not clipped,
//! but never into a line that stays.
//!
//! **Transcribing again** sends the audio through the same voice detection
//! and speech model a recording does ([`SpeechPath`]). Speakers and their
//! names are kept: the old lines of the system track serve as speaker
//! turns, and each new word takes the speaker of the old line it overlaps,
//! as diarization does ([`diarize::by_speaker`]). Speech where no line was
//! before gets no speaker; finding the speakers again gives it one.
//!
//! **Finding speakers again** diarizes the stretch afresh and gives each
//! word the speaker it overlaps, splitting lines as after a recording
//! ([`diarize::attach`]). The diarizer numbers its speakers anew, so each
//! number is matched to the meeting's speaker it shares the most time with,
//! who keeps their name. A number left over becomes a new speaker, and a
//! speaker left without lines is removed.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::asr::Transcriber;
use crate::audio::opus_file;
use crate::dedupe;
use crate::diarize::{self, Turn};
use crate::meeting::{
    MeetingId, MeetingState, Segment, SegmentId, Source, Span, SpeakerId, Track, Voice,
};
use crate::models::SpeechModel;
use crate::pipeline::{self, Models, ProcessError, SpeechPath};
use crate::store::{self, NewLine, NewSegment, Relabel, Store, Transcribed, WordedSegment};
use crate::vad::SpeechChunk;

/// Audio read either side of a stretch, so its edge words are whole.
const MARGIN: Duration = Duration::from_millis(250);

/// What to do again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redo {
    /// Transcribe the speech again, keeping the speakers.
    Transcript,
    /// Find who spoke again, keeping the text.
    Speakers,
}

/// Does `redo` again for `meeting`: all of it, or the lines within `part`.
/// Transcribing uses `speech`. `progress` runs from 0 to 1. Stops with
/// [`ProcessError::Cancelled`] once `cancel` is set, changing nothing.
#[expect(clippy::too_many_arguments, reason = "one job's settings")]
pub fn redo(
    store: &Store,
    models: &dyn Models,
    speech: SpeechModel,
    meeting: MeetingId,
    redo: Redo,
    part: Option<Span>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), ProcessError> {
    let found = store
        .meeting(meeting)?
        .ok_or_else(|| ProcessError::Failed("the meeting no longer exists".into()))?;
    if !matches!(found.state, MeetingState::Ready { .. }) {
        return Err(ProcessError::Failed(
            "only a ready meeting can be processed again".into(),
        ));
    }
    let transcript = store.transcript(meeting)?;
    let tracks: Vec<Track> = store
        .tracks(meeting)?
        .into_iter()
        .filter(|track| track.audio_path.exists())
        .collect();
    if tracks.is_empty() {
        return Err(ProcessError::Failed(
            "this meeting's audio is missing".into(),
        ));
    }
    let stretch = match part {
        Some(part) => Stretch::around(&transcript, part),
        None => Stretch::whole(&transcript, &tracks),
    };
    let job = Job {
        store,
        models,
        meeting,
        transcript: &transcript,
        stretch: &stretch,
        whole: part.is_none(),
        cancel,
    };
    match redo {
        Redo::Transcript => job.transcribe(speech, &tracks, progress)?,
        Redo::Speakers => job.find_speakers(&tracks, progress)?,
    }
    progress(1.0);
    Ok(())
}

/// One meeting's stretch to do again.
struct Job<'a> {
    store: &'a Store,
    models: &'a dyn Models,
    meeting: MeetingId,
    transcript: &'a [Segment],
    stretch: &'a Stretch,
    /// The stretch is the whole meeting.
    whole: bool,
    cancel: &'a AtomicBool,
}

impl Job<'_> {
    /// Transcribes each track's window and swaps the stretch's lines for
    /// the new ones.
    fn transcribe(
        &self,
        speech: SpeechModel,
        tracks: &[Track],
        progress: &mut dyn FnMut(f32),
    ) -> Result<(), ProcessError> {
        let windows: Vec<(&Track, Span)> = tracks
            .iter()
            .map(|track| (track, self.stretch.window(self.transcript, track.source)))
            .collect();
        let total: Duration = windows.iter().map(|(_, window)| window.len).sum();
        let mut done = Duration::ZERO;
        let mut transcriber = self.models.transcriber(speech)?;
        let mut heard: Vec<(Source, NewSegment)> = Vec::new();
        for &(track, window) in &windows {
            let lines = transcribe_track(
                self.models,
                transcriber.as_mut(),
                track,
                window,
                self.cancel,
                &mut |read| {
                    let fraction = (done + read).as_secs_f32() / total.as_secs_f32().max(0.001);
                    progress(fraction.min(0.99));
                },
            )?;
            done += window.len;
            heard.extend(lines.into_iter().map(|line| (track.source, line)));
        }

        let lines = label(self.transcript, &self.stretch.replaced, heard);
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ProcessError::Cancelled);
        }
        let by = Transcribed {
            speech,
            whole: self.whole,
        };
        self.store
            .replace_lines(self.meeting, &self.stretch.replaced, &lines, by)?;
        Ok(())
    }

    /// Diarizes the system track's window and gives the stretch's system
    /// lines its speakers.
    fn find_speakers(
        &self,
        tracks: &[Track],
        progress: &mut dyn FnMut(f32),
    ) -> Result<(), ProcessError> {
        let system = tracks
            .iter()
            .find(|track| track.source == Source::System)
            .ok_or_else(|| {
                ProcessError::Failed("this meeting has no audio of other speakers".into())
            })?;
        let window = self.stretch.window(self.transcript, Source::System);
        let mut diarizer = self.models.diarizer()?;
        let turns = pipeline::diarize_track(
            &system.audio_path,
            window,
            diarizer.as_mut(),
            self.cancel,
            progress,
        )?;
        let turns = diarize::merge_turns(turns);
        let lines: Vec<WordedSegment> = self
            .store
            .system_segments(self.meeting)?
            .into_iter()
            .filter(|line| self.stretch.replaced.contains(&line.id))
            .collect();
        let relabels = diarize::attach(&lines, &turns);
        let known = match_speakers(self.transcript, &lines, &relabels);
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ProcessError::Cancelled);
        }
        self.store.relabel_lines(self.meeting, &relabels, &known)?;
        Ok(())
    }
}

/// Matches the diarizer's speaker numbers in `relabels` to the speakers who
/// held the same lines before: the pair sharing the most time first, then
/// the next pair of those left, and so on. Numbers left over are not
/// matched.
fn match_speakers(
    transcript: &[Segment],
    lines: &[WordedSegment],
    relabels: &[Relabel],
) -> Vec<(NonZeroU32, SpeakerId)> {
    let mut shared: Vec<(NonZeroU32, SpeakerId, Duration)> = Vec::new();
    let mut add = |number: Option<NonZeroU32>, before: Option<SpeakerId>, time: Duration| {
        let (Some(number), Some(before)) = (number, before) else {
            return;
        };
        match shared
            .iter_mut()
            .find(|(n, b, _)| *n == number && *b == before)
        {
            Some((_, _, total)) => *total += time,
            None => shared.push((number, before, time)),
        }
    };
    // `attach` gives one relabel for each line, in order.
    for (line, relabel) in lines.iter().zip(relabels) {
        let before = transcript
            .iter()
            .find(|segment| segment.id == line.id)
            .and_then(|segment| match segment.voice {
                Voice::Remote(speaker) => speaker,
                Voice::Me => None,
            });
        match relabel {
            Relabel::Whole { speaker, .. } => add(*speaker, before, line.span.len),
            Relabel::Split { pieces, .. } => {
                for (speaker, words) in pieces {
                    if let (Some(first), Some(last)) = (words.first(), words.last()) {
                        add(
                            *speaker,
                            before,
                            last.span.end().saturating_sub(first.span.start),
                        );
                    }
                }
            }
        }
    }
    // Most shared time first; ties in a fixed order.
    shared.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    let mut matched: Vec<(NonZeroU32, SpeakerId)> = Vec::new();
    for (number, before, _) in shared {
        if !matched.iter().any(|&(n, b)| n == number || b == before) {
            matched.push((number, before));
        }
    }
    matched
}

/// What to do again: a span on the meeting clock, and the lines in it.
struct Stretch {
    span: Span,
    replaced: Vec<SegmentId>,
}

impl Stretch {
    /// The whole meeting: every line, as far as the longest track.
    fn whole(transcript: &[Segment], tracks: &[Track]) -> Self {
        let audio = opus_file::longest(tracks.iter().map(|track| &track.audio_path));
        let speech = transcript
            .iter()
            .map(|s| s.span.end())
            .max()
            .unwrap_or_default();
        Self {
            span: Span::between(Duration::ZERO, audio.max(speech)),
            replaced: transcript.iter().map(|segment| segment.id).collect(),
        }
    }

    /// `part`, widened until no line on either track crosses its edges.
    fn around(transcript: &[Segment], part: Span) -> Self {
        let touches = |span: Span, segment: &Segment| {
            segment.span.start <= span.end() && segment.span.end() >= span.start
        };
        let mut span = part;
        let mut taken = vec![false; transcript.len()];
        // A widened stretch can touch further lines; repeat until it holds.
        loop {
            let mut grew = false;
            for (segment, taken) in transcript.iter().zip(&mut taken) {
                if !*taken && touches(span, segment) {
                    *taken = true;
                    grew = true;
                    span = Span::between(
                        span.start.min(segment.span.start),
                        span.end().max(segment.span.end()),
                    );
                }
            }
            if !grew {
                break;
            }
        }
        let replaced = transcript
            .iter()
            .zip(&taken)
            .filter(|(_, taken)| **taken)
            .map(|(segment, _)| segment.id)
            .collect();
        Self { span, replaced }
    }

    /// The audio of one track to read: the stretch plus [`MARGIN`] either
    /// side, stopping short of that track's lines that stay.
    fn window(&self, transcript: &[Segment], source: Source) -> Span {
        let kept: Vec<Span> = transcript
            .iter()
            .filter(|s| s.voice.source() == source && !self.replaced.contains(&s.id))
            .map(|s| s.span)
            .collect();
        let start = kept
            .iter()
            .map(|s| s.end())
            .filter(|&end| end <= self.span.start)
            .fold(self.span.start.saturating_sub(MARGIN), Duration::max);
        let end = kept
            .iter()
            .map(|s| s.start)
            .filter(|&start| start >= self.span.end())
            .fold(self.span.end() + MARGIN, Duration::min);
        Span::between(start, end)
    }
}

/// Reads `window` of a track and transcribes it, as a recording would.
/// `read` hears how far into the window it has got.
fn transcribe_track(
    models: &dyn Models,
    transcriber: &mut dyn Transcriber,
    track: &Track,
    window: Span,
    cancel: &AtomicBool,
    read: &mut dyn FnMut(Duration),
) -> Result<Vec<NewSegment>, ProcessError> {
    let mut reader = opus_file::Reader::open(&track.audio_path, window.start)?;
    let channels = usize::from(reader.channels());
    let mut speech = SpeechPath::new(models.vad(track.source)?);
    let mut lines = Vec::new();
    let mut transcribe = |chunks: Vec<SpeechChunk>| -> Result<(), ProcessError> {
        for mut chunk in chunks {
            if cancel.load(Ordering::Relaxed) {
                return Err(ProcessError::Cancelled);
            }
            // The VAD counts from the start of the window.
            chunk.start += window.start;
            let transcript = transcriber.transcribe(&chunk)?;
            lines.extend(pipeline::segment(&chunk, transcript));
        }
        Ok(())
    };
    let wanted = frames(window.len) * channels;
    let mut fed = 0;
    while fed < wanted
        && let Some(samples) = reader.next_samples()
    {
        let samples = &samples[..samples.len().min(wanted - fed)];
        fed += samples.len();
        transcribe(speech.feed(samples, channels)?)?;
        #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
        let fraction = fed as f64 / wanted.max(1) as f64;
        read(window.len.mul_f64(fraction));
    }
    transcribe(speech.finish()?)?;
    Ok(lines)
}

/// 48 kHz frames in a length of time.
fn frames(length: Duration) -> usize {
    usize::try_from(length.as_micros() * u128::from(opus_file::RATE) / 1_000_000)
        .unwrap_or(usize::MAX)
}

/// Gives the new system lines the speakers of the old lines they overlap,
/// splitting a line where the speaker changes, and drops new mic lines
/// that repeat remote speech (D16).
fn label(
    transcript: &[Segment],
    replaced: &[SegmentId],
    heard: Vec<(Source, NewSegment)>,
) -> Vec<NewLine> {
    // The diarizer numbers speakers; here each number is a known speaker.
    let mut speakers: Vec<SpeakerId> = Vec::new();
    let mut turns = Vec::new();
    for segment in transcript {
        let Voice::Remote(Some(speaker)) = segment.voice else {
            continue;
        };
        let index = speakers
            .iter()
            .position(|&s| s == speaker)
            .unwrap_or_else(|| {
                speakers.push(speaker);
                speakers.len() - 1
            });
        if let Some(number) = u32::try_from(index + 1).ok().and_then(NonZeroU32::new) {
            turns.push(Turn {
                speaker: number,
                span: segment.span,
            });
        }
    }
    let speaker = |number: Option<NonZeroU32>| -> Option<SpeakerId> {
        let index = usize::try_from(number?.get()).ok()? - 1;
        speakers.get(index).copied()
    };

    let mut lines = Vec::with_capacity(heard.len());
    for (source, segment) in heard {
        if source == Source::Mic {
            let dictation_overlap: Duration = transcript
                .iter()
                .filter(|s| s.dictation)
                .map(|s| s.span.overlap(segment.span))
                .sum();
            let dictation =
                !segment.span.len.is_zero() && dictation_overlap * 2 >= segment.span.len;
            lines.push(NewLine {
                source,
                speaker: None,
                dictation,
                segment,
            });
            continue;
        }
        let pieces = diarize::by_speaker(segment.span, &segment.words, &turns);
        if let [(number, _)] = pieces.as_slice() {
            lines.push(NewLine {
                source,
                speaker: speaker(*number),
                dictation: false,
                segment,
            });
            continue;
        }
        for (number, words) in pieces {
            let (Some(first), Some(last)) = (words.first(), words.last()) else {
                continue;
            };
            lines.push(NewLine {
                source,
                speaker: speaker(number),
                dictation: false,
                segment: NewSegment {
                    span: Span::between(first.span.start, last.span.end()),
                    text: store::join_words(&words),
                    words,
                },
            });
        }
    }
    without_echoes(transcript, replaced, lines)
}

/// Drops new mic lines that repeat what the system track said, judged
/// against the whole transcript as it will be.
fn without_echoes(
    transcript: &[Segment],
    replaced: &[SegmentId],
    lines: Vec<NewLine>,
) -> Vec<NewLine> {
    let kept = transcript
        .iter()
        .filter(|s| !replaced.contains(&s.id))
        .cloned();
    // New lines have no ids yet. These stand in for them, above any real
    // row id, so they can be told apart.
    let stand_in = |index: usize| SegmentId::new(u64::MAX - index as u64);
    let new = lines.iter().enumerate().map(|(index, line)| Segment {
        id: stand_in(index),
        meeting: MeetingId::new(0),
        span: line.segment.span,
        text: line.segment.text.clone(),
        voice: match line.source {
            Source::Mic => Voice::Me,
            Source::System => Voice::Remote(line.speaker),
        },
        dictation: line.dictation && line.source == Source::Mic,
    });
    let all: Vec<Segment> = kept.chain(new).collect();
    let echoes = dedupe::duplicates(&all);
    lines
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !echoes.contains(&stand_in(*index)))
        .map(|(_, line)| line)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u64, source: Source, start: f64, end: f64) -> Segment {
        Segment {
            id: SegmentId::new(id),
            meeting: MeetingId::new(1),
            span: Span::between(Duration::from_secs_f64(start), Duration::from_secs_f64(end)),
            text: String::new(),
            voice: match source {
                Source::Mic => Voice::Me,
                Source::System => Voice::Remote(None),
            },
            dictation: false,
        }
    }

    fn secs(span: Span) -> (f64, f64) {
        (span.start.as_secs_f64(), span.end().as_secs_f64())
    }

    fn speaker(id: u64) -> SpeakerId {
        SpeakerId::new(id)
    }

    fn number(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).unwrap()
    }

    #[test]
    fn new_speaker_numbers_match_who_held_the_most_time() {
        let mut transcript = [
            line(1, Source::System, 0.0, 5.0),
            line(2, Source::System, 5.0, 6.0),
            line(3, Source::System, 6.0, 7.0),
        ];
        transcript[0].voice = Voice::Remote(Some(speaker(10)));
        transcript[1].voice = Voice::Remote(Some(speaker(10)));
        transcript[2].voice = Voice::Remote(Some(speaker(20)));
        let lines: Vec<WordedSegment> = transcript
            .iter()
            .map(|s| WordedSegment {
                id: s.id,
                span: s.span,
                text: String::new(),
                words: Vec::new(),
                edited: false,
            })
            .collect();
        let whole = |id: u64, n: u32| Relabel::Whole {
            segment: SegmentId::new(id),
            speaker: Some(number(n)),
        };
        // The diarizer numbers them the other way round, and hears a third
        // voice in line 2. Speaker 10 is taken by number 2's 5 s, so
        // number 3 shares no time with anyone left.
        let relabels = [whole(1, 2), whole(2, 3), whole(3, 1)];
        let matched = match_speakers(&transcript, &lines, &relabels);
        assert_eq!(
            matched,
            [(number(2), speaker(10)), (number(1), speaker(20))]
        );
    }

    #[test]
    fn a_stretch_takes_whole_lines_on_both_tracks() {
        let transcript = [
            line(1, Source::System, 0.0, 2.0),
            line(2, Source::System, 3.0, 5.0),
            // Overlaps line 2, and runs past it.
            line(3, Source::Mic, 4.5, 7.0),
            line(4, Source::System, 8.0, 9.0),
        ];
        let part = Span::between(Duration::from_secs(4), Duration::from_secs(4));
        let stretch = Stretch::around(&transcript, part);
        assert_eq!(stretch.replaced, [SegmentId::new(2), SegmentId::new(3)]);
        assert_eq!(secs(stretch.span), (3.0, 7.0));
    }

    #[test]
    fn each_track_reads_a_margin_but_not_into_a_line_that_stays() {
        let transcript = [
            // Ends 0.1 s before the stretch: the margin stops there.
            line(1, Source::System, 0.0, 2.9),
            line(2, Source::System, 3.0, 5.0),
            // On the other track, far away: the full margin applies.
            line(3, Source::Mic, 0.0, 1.0),
        ];
        let part = Span::between(Duration::from_secs(3), Duration::from_secs(5));
        let stretch = Stretch::around(&transcript, part);
        let system = secs(stretch.window(&transcript, Source::System));
        let mic = secs(stretch.window(&transcript, Source::Mic));
        assert!(
            (system.0 - 2.9).abs() < 1e-6 && (system.1 - 5.25).abs() < 1e-6,
            "{system:?}"
        );
        assert!(
            (mic.0 - 2.75).abs() < 1e-6 && (mic.1 - 5.25).abs() < 1e-6,
            "{mic:?}"
        );
    }
}
