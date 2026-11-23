//! Decoding imported files (#16) in every supported format, from small real
//! files in `tests/fixtures`: one second of a 440 Hz tone at half scale,
//! written by `FFmpeg` (MP3, AAC, Opus) and `libsndfile` (FLAC, Vorbis).
#![allow(
    clippy::cast_precision_loss,
    reason = "test measurements on small numbers"
)]

use std::path::{Path, PathBuf};

use monday_core::audio::decode;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// What came out: rate, channels, seconds and loudness (RMS).
struct Decoded {
    rate: u32,
    channels: u16,
    seconds: f64,
    rms: f64,
}

fn decode_file(path: &Path) -> Result<Decoded, monday_core::BoxError> {
    let (mut rate, mut channels, mut frames, mut squares, mut samples) = (0, 0, 0u64, 0f64, 0u64);
    decode::decode(path, &mut |block| {
        rate = block.rate.get();
        channels = block.channels.get();
        frames += (block.samples.len() / usize::from(channels)) as u64;
        samples += block.samples.len() as u64;
        squares += block
            .samples
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum::<f64>();
        assert!((0.0..=1.0).contains(&block.progress));
        Ok(())
    })?;
    Ok(Decoded {
        rate,
        channels,
        seconds: frames as f64 / f64::from(rate.max(1)),
        rms: (squares / samples.max(1) as f64).sqrt(),
    })
}

#[test]
fn every_supported_format_decodes_to_the_tone() {
    for (name, rate, channels) in [
        ("tone.mp3", 44_100, 1),
        ("tone.m4a", 44_100, 1),
        ("tone.flac", 44_100, 2),
        ("tone.ogg", 44_100, 1),
        ("tone.opus", 48_000, 1),
    ] {
        let decoded = decode_file(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(decoded.rate, rate, "{name}");
        assert_eq!(decoded.channels, channels, "{name}");
        // Lossy encoders add up to a few tens of milliseconds of padding.
        assert!(
            (decoded.seconds - 1.0).abs() < 0.1,
            "{name}: {} s",
            decoded.seconds
        );
        // A half-scale sine has an RMS of about 0.35.
        assert!(
            (decoded.rms - 0.35).abs() < 0.05,
            "{name}: RMS {}",
            decoded.rms
        );
    }
}

#[test]
fn a_file_cut_short_decodes_up_to_the_cut() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["tone.mp3", "tone.flac", "tone.opus"] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let cut = dir.path().join(name);
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        let decoded = decode_file(&cut).unwrap_or_else(|e| panic!("{name}: {e}"));
        // This Opus file is one Ogg page, so half of it holds no audio; it
        // must still not be refused.
        if name != "tone.opus" {
            assert!(
                (0.2..0.8).contains(&decoded.seconds),
                "{name}: {} s",
                decoded.seconds
            );
        }
    }
}

#[test]
fn opus_outside_ogg_and_files_that_are_not_audio_are_refused() {
    let error = decode_file(&fixture("tone-opus.mp4")).err().unwrap();
    assert!(error.to_string().contains("Ogg"), "{error}");

    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.mp3");
    std::fs::write(&text, "not audio at all").unwrap();
    assert!(decode_file(&text).is_err());
}

#[test]
fn an_error_from_the_sink_stops_decoding() {
    let mut blocks = 0;
    let result = decode::decode(&fixture("tone.flac"), &mut |_| {
        blocks += 1;
        Err("stop".into())
    });
    assert_eq!(result.unwrap_err().to_string(), "stop");
    assert_eq!(blocks, 1);
}
