//! Capture with `cpal` (D15), following the rules learned in spike S2:
//!
//! - System audio: `build_input_stream` on the output device turns on
//!   WASAPI loopback. It uses the device's mix format.
//! - Every buffer is stamped with cpal's capture timestamp on the meeting
//!   clock. Frames from before the capture's start point (the meeting start,
//!   or the pause point on a resume) are dropped, so a stream's first
//!   buffer never brings in sound from before the user resumed.
//! - The callback only converts, stamps and `try_send`s (D12). A full queue
//!   drops the buffer and counts it; it never blocks.
//! - cpal reports `StreamInvalidated` (twice) when the default device
//!   changes, and does not follow it. The stream is rebuilt on the current
//!   device after a short debounce, with that device's format.
//! - On macOS cpal reports neither a new default device nor, for a device
//!   Stenna taps itself, one that goes away. Nor does a microphone the user
//!   refuses give an error, only silence. So there the capture looks every
//!   second (see [`LOOK_EVERY`] and [`stale`]).
//! - A missing device is retried every second; the track gets silence
//!   meanwhile (the timeline fills it).
//! - `Xrun` fires whenever loopback restarts after silence. It marks a gap,
//!   not lost audio, so it is ignored.
//! - Android lets no app record what others play, and its app records
//!   in-person meetings (D1). There the mic feeds the system track, the one
//!   diarization splits into speakers, as an import does. The mic track
//!   opens no stream and stays silent, so no one is "Me".

use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    DeviceId, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, SupportedStreamConfig,
};

#[cfg(target_os = "macos")]
use super::tap::OutputTap;
use super::{Buffer, Capture, CaptureSource, Feed, Format, Notice, Sinks};
use crate::BoxError;
use crate::meeting::Source;

/// Wait this long after a device-change error before rebuilding, so the
/// second of cpal's two events does not cause a second rebuild.
const DEBOUNCE: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(1);
/// How often to check that each track's stream is still good, where the
/// system does not say when it stops being so.
const LOOK_EVERY: Option<Duration> = if cfg!(target_os = "macos") {
    Some(Duration::from_secs(1))
} else {
    None
};
/// Used for a track whose device is missing at start.
const FALLBACK: Format = Format {
    sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
    channels: NonZeroU16::new(1).unwrap(),
};

/// The devices to capture from. `None` follows the system default; a name
/// picks that device (see [`find`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CpalSource {
    pub mic: Option<String>,
    pub system: Option<String>,
}

impl CaptureSource for CpalSource {
    fn start(
        &self,
        origin: Instant,
        from: Duration,
        sinks: Sinks,
    ) -> Result<Box<dyn Capture>, BoxError> {
        let start = Start {
            origin,
            from,
            mic_only: false,
        };
        self.begin(start, sinks)
    }

    fn start_mic(&self, origin: Instant, sinks: Sinks) -> Result<Box<dyn Capture>, BoxError> {
        let start = Start {
            origin,
            from: Duration::ZERO,
            mic_only: true,
        };
        self.begin(start, sinks)
    }
}

impl CpalSource {
    fn begin(&self, start: Start, sinks: Sinks) -> Result<Box<dyn Capture>, BoxError> {
        let (control, inbox) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let filters = self.clone();
        let errors = control.clone();
        let thread = thread::Builder::new()
            .name("capture".into())
            .spawn(move || run(start, &sinks, &filters, &ready, &inbox, &errors))?;
        let formats = started
            .recv()
            .map_err(|_| "the capture thread stopped while starting")?;
        Ok(Box::new(Running {
            control,
            thread: Some(thread),
            formats,
        }))
    }
}

/// The devices that can be captured, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    /// Microphones and other inputs.
    pub inputs: Vec<String>,
    /// Outputs, captured through loopback and used for playback.
    pub outputs: Vec<String>,
}

/// Lists the input and output devices that report a usable format.
pub fn devices() -> Result<Devices, BoxError> {
    let host = cpal::default_host();
    let names = |devices: Vec<cpal::Device>, output: bool| {
        devices
            .into_iter()
            .filter(|d| {
                if output {
                    d.default_output_config().is_ok()
                } else {
                    d.default_input_config().is_ok()
                }
            })
            .filter(|d| listed(d, output))
            .map(|d| d.to_string())
            .collect()
    };
    Ok(Devices {
        inputs: names(host.input_devices()?.collect(), false),
        outputs: names(host.output_devices()?.collect(), true),
    })
}

/// Whether a device belongs in the list a user picks from.
///
/// cpal's `PipeWire` host adds devices that follow the system default, which the
/// "System default" choice already covers. It also offers every output
/// (sink) as an input, since an input stream on a sink records what plays
/// there: that is how the system track is captured, but it is not a mic.
#[cfg(target_os = "linux")]
fn listed(device: &cpal::Device, output: bool) -> bool {
    /// The node names cpal gives its follow-the-default devices.
    const PIPEWIRE_DEFAULTS: [&str; 3] = ["sink_default", "input_default", "output_default"];
    let Ok(id) = device.id() else {
        return true;
    };
    if id.host() != cpal::HostId::PipeWire {
        return true;
    }
    let follows_default = PIPEWIRE_DEFAULTS.contains(&id.id());
    let output_as_input = !output && device.supports_output();
    !follows_default && !output_as_input
}

/// Core Audio also lists the devices that record the system track.
#[cfg(target_os = "macos")]
fn listed(device: &cpal::Device, _: bool) -> bool {
    !device.id().is_ok_and(|id| super::tap::is_tap(id.id()))
}

/// Other hosts list only real devices.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn listed(_: &cpal::Device, _: bool) -> bool {
    true
}

/// The input (or output) device named `name`, or else the first whose name
/// contains it. The exact match comes first so "Speakers" does not pick
/// "Speakers (2)"; the fallback lets the CLI take part of a name.
pub fn find(host: &cpal::Host, output: bool, name: &str) -> Result<Option<cpal::Device>, BoxError> {
    let mut devices: Vec<cpal::Device> = if output {
        host.output_devices()?.collect()
    } else {
        host.input_devices()?.collect()
    };
    // Resolve names from the same eligible devices shown in the picker.
    // PipeWire sinks also support input and may share a name with a microphone.
    devices.retain(|device| listed(device, output));
    let exact = devices.iter().position(|d| d.to_string() == name);
    let index = exact.or_else(|| devices.iter().position(|d| d.to_string().contains(name)));
    Ok(index.map(|i| devices.swap_remove(i)))
}

/// The name of the input `filter` picks (see [`find`]), or of the default
/// input when there is no filter. `None` if there is no such device.
pub fn input_name(filter: Option<&str>) -> Result<Option<String>, BoxError> {
    let host = cpal::default_host();
    let device = match filter {
        Some(name) => find(&host, false, name)?,
        None => host.default_input_device(),
    };
    Ok(device.map(|d| d.to_string()))
}

/// The host's own id for the input (or output) device named `name` (see
/// [`find`]). On Android it is the device's `AudioDeviceInfo` id.
pub fn device_id(output: bool, name: &str) -> Result<Option<String>, BoxError> {
    let host = cpal::default_host();
    let Some(device) = find(&host, output, name)? else {
        return Ok(None);
    };
    Ok(Some(device.id()?.id().to_owned()))
}

enum Control {
    Stop,
    StreamError {
        source: Source,
        kind: ErrorKind,
        message: String,
    },
}

struct Running {
    control: Sender<Control>,
    thread: Option<JoinHandle<()>>,
    formats: [Format; 2],
}

impl Capture for Running {
    fn format(&self, source: Source) -> Format {
        self.formats[index(source)]
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the capture thread panicked");
        }
    }
}

fn index(source: Source) -> usize {
    match source {
        Source::Mic => 0,
        Source::System => 1,
    }
}

/// The meeting clock's zero, and where on it this capture begins.
#[derive(Debug, Clone, Copy)]
struct Start {
    origin: Instant,
    from: Duration,
    /// Opens the microphone and leaves the system output alone, for
    /// dictation.
    mic_only: bool,
}

/// A stream, and what it records from.
struct Opened {
    stream: Stream,
    format: Format,
    name: String,
    /// The host's id of the device.
    device: Option<DeviceId>,
    /// Dropped after the stream, which reads from it.
    #[cfg(target_os = "macos")]
    _tap: Option<OutputTap>,
}

/// One track's stream and its repair state.
struct Track {
    source: Source,
    /// `None` when this platform records nothing on the track.
    endpoint: Option<Endpoint>,
    filter: Option<String>,
    sink: SyncSender<Feed>,
    stream: Option<Opened>,
    rebuild_at: Option<Instant>,
    /// Whether the "no device" notice went out for the current outage.
    reported_missing: bool,
    dropped: Arc<AtomicU64>,
    reported_dropped: u64,
}

fn run(
    start: Start,
    sinks: &Sinks,
    filters: &CpalSource,
    ready: &SyncSender<[Format; 2]>,
    inbox: &Receiver<Control>,
    errors: &Sender<Control>,
) {
    let host = cpal::default_host();
    let mut tracks = [Source::Mic, Source::System].map(|source| Track {
        source,
        endpoint: endpoint(source).filter(|&e| !start.mic_only || e == Endpoint::Mic),
        filter: match endpoint(source) {
            Some(Endpoint::Mic) => filters.mic.clone(),
            Some(Endpoint::Loopback) => filters.system.clone(),
            None => None,
        },
        sink: sinks.track(source).clone(),
        stream: None,
        rebuild_at: None,
        reported_missing: false,
        dropped: Arc::default(),
        reported_dropped: 0,
    });
    let mut formats = [FALLBACK; 2];
    for (track, format) in tracks.iter_mut().zip(&mut formats) {
        if track.endpoint.is_none() {
            continue;
        }
        match open(&host, track, start, errors) {
            Ok(opened) => {
                log::info!(
                    "{} capture on {}, {:?}",
                    track.source.name(),
                    opened.name,
                    opened.format
                );
                *format = opened.format;
                track.stream = Some(opened);
            }
            Err(reason) => missing(track, reason, &sinks.notices),
        }
    }
    // Starting both streams only after both are built keeps their first
    // buffers close together; the meeting clock was fixed at `origin`.
    for track in &mut tracks {
        if let Some(opened) = &track.stream
            && let Err(error) = opened.stream.play()
        {
            track.stream = None;
            missing(track, error.to_string(), &sinks.notices);
        }
    }
    if ready.send(formats).is_err() {
        return;
    }

    let mut next_look = LOOK_EVERY.map(|every| Instant::now() + every);
    loop {
        match inbox.recv_timeout(Duration::from_millis(100)) {
            Ok(Control::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Control::StreamError {
                source,
                kind,
                message,
            }) => {
                let track = &mut tracks[index(source)];
                match kind {
                    ErrorKind::StreamInvalidated | ErrorKind::DeviceNotAvailable => {
                        log::info!("{} stream lost ({message}); rebuilding", source.name());
                        track.stream = None;
                        track
                            .rebuild_at
                            .get_or_insert_with(|| Instant::now() + DEBOUNCE);
                    }
                    ErrorKind::Xrun | ErrorKind::DeviceChanged => {}
                    _ => log::warn!("{} stream error: {message}", source.name()),
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let look = next_look.is_some_and(|at| now >= at);
        if look {
            next_look = LOOK_EVERY.map(|every| now + every);
        }
        for track in &mut tracks {
            if look && let Some(why) = stale(&host, track) {
                log::info!("{} {why}; rebuilding", track.source.name());
                track.stream = None;
                track.rebuild_at = Some(now + DEBOUNCE);
            }
            if track.rebuild_at.is_some_and(|at| now >= at) {
                rebuild(&host, track, start, errors, &sinks.notices);
            }
            let dropped = track.dropped.load(Ordering::Relaxed);
            if dropped > track.reported_dropped {
                let _ = sinks.notices.send(Notice::Dropped {
                    source: track.source,
                    buffers: dropped - track.reported_dropped,
                });
                track.reported_dropped = dropped;
            }
        }
    }
    // Dropping the streams drops their callbacks' senders.
    for track in &mut tracks {
        track.stream = None;
    }
}

/// Why the track's stream is no longer good, where cpal does not say so
/// (macOS, see the module docs). A rebuild then finds out what is there now:
/// another device, or none, which [`missing`] reports.
fn stale(host: &cpal::Host, track: &Track) -> Option<&'static str> {
    let (Some(endpoint), Some(opened)) = (track.endpoint, &track.stream) else {
        return None;
    };
    // Refused at the prompt that opening the stream brought up.
    #[cfg(target_os = "macos")]
    if endpoint == Endpoint::Mic && microphone_allowed().is_err() {
        return Some("microphone refused");
    }
    // Without an id there is nothing to compare.
    let id = opened.device.as_ref()?;
    // When the list of devices cannot be read, nothing is known to be gone.
    let mut devices = host.devices().ok()?;
    if !devices.any(|device| device.id().ok().as_ref() == Some(id)) {
        return Some("device went away");
    }
    let current = track
        .filter
        .is_none()
        .then(|| default_device(host, endpoint)?.id().ok())
        .flatten()?;
    (&current != id).then_some("default device changed")
}

/// What a track records from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Mic,
    /// An output device, read back.
    Loopback,
}

/// What feeds the track on this platform (see the module docs for Android).
fn endpoint(source: Source) -> Option<Endpoint> {
    match source {
        Source::Mic if cfg!(target_os = "android") => None,
        Source::Mic => Some(Endpoint::Mic),
        Source::System if cfg!(target_os = "android") => Some(Endpoint::Mic),
        Source::System => Some(Endpoint::Loopback),
    }
}

fn default_device(host: &cpal::Host, endpoint: Endpoint) -> Option<cpal::Device> {
    match endpoint {
        Endpoint::Mic => host.default_input_device(),
        Endpoint::Loopback => host.default_output_device(),
    }
}

fn missing(track: &mut Track, reason: String, notices: &Sender<Notice>) {
    track.rebuild_at = Some(Instant::now() + RETRY);
    if !track.reported_missing {
        track.reported_missing = true;
        log::warn!("no {} device: {reason}", track.source.name());
        let _ = notices.send(Notice::NoDevice {
            source: track.source,
            reason,
        });
    }
}

fn rebuild(
    host: &cpal::Host,
    track: &mut Track,
    start: Start,
    errors: &Sender<Control>,
    notices: &Sender<Notice>,
) {
    match open(host, track, start, errors).and_then(|opened| {
        opened.stream.play().map_err(|e| e.to_string())?;
        Ok(opened)
    }) {
        Ok(opened) => {
            let name = opened.name.clone();
            log::info!(
                "{} capture now on {name}, {:?}",
                track.source.name(),
                opened.format
            );
            track.stream = Some(opened);
            track.rebuild_at = None;
            track.reported_missing = false;
            let _ = notices.send(Notice::Switched {
                source: track.source,
                device: name,
            });
        }
        Err(reason) => missing(track, reason, notices),
    }
}

/// Builds (but does not start) the track's stream on its current device.
fn open(
    host: &cpal::Host,
    track: &Track,
    start: Start,
    errors: &Sender<Control>,
) -> Result<Opened, String> {
    let endpoint = track.endpoint.ok_or("this platform records nothing here")?;
    #[cfg(target_os = "macos")]
    if endpoint == Endpoint::Mic {
        microphone_allowed()?;
    }
    let device = match &track.filter {
        Some(name) => {
            find(host, endpoint == Endpoint::Loopback, name).map_err(|e| e.to_string())?
        }
        None => default_device(host, endpoint),
    }
    .ok_or("no such device")?;
    let name = device.to_string();
    let id = device.id().ok();
    // Where a device both plays and records, cpal would record its inputs.
    #[cfg(target_os = "macos")]
    let (device, endpoint, tap) = if endpoint == Endpoint::Loopback && device.supports_input() {
        let uid = id.as_ref().ok_or("the output has no id")?;
        let tap = OutputTap::new(uid.id())?;
        (tap.device(host)?, Endpoint::Mic, Some(tap))
    } else {
        (device, endpoint, None)
    };
    let config = match endpoint {
        Endpoint::Mic => device.default_input_config(),
        Endpoint::Loopback => device.default_output_config(),
    }
    .map_err(|e| e.to_string())?;
    let format = Format {
        sample_rate_hz: NonZeroU32::new(config.sample_rate()).ok_or("device rate is 0")?,
        channels: NonZeroU16::new(config.channels()).ok_or("device has no channels")?,
    };
    Ok(Opened {
        stream: build(&device, &config, format, track, start, errors)?,
        format,
        name,
        device: id,
        #[cfg(target_os = "macos")]
        _tap: tap,
    })
}

/// Why macOS keeps the microphone from Stenna, if it does. Without this the
/// stream would open and record silence. While macOS has not asked the user
/// yet, opening the stream is what makes it ask.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "macOS only says so through Objective-C")]
fn microphone_allowed() -> Result<(), String> {
    use objc2_avf_audio::{AVAudioApplication, AVAudioApplicationRecordPermission};
    // SAFETY: a plain getter on the one object for this process.
    let permission = unsafe { AVAudioApplication::sharedInstance().recordPermission() };
    if permission == AVAudioApplicationRecordPermission::Denied {
        return Err(
            "macOS does not let Stenna use it. Allow Stenna in System Settings → \
                    Privacy & Security → Microphone, then start Stenna again"
                .into(),
        );
    }
    Ok(())
}

fn build(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    format: Format,
    track: &Track,
    start: Start,
    errors: &Sender<Control>,
) -> Result<Stream, String> {
    match config.sample_format() {
        SampleFormat::F32 => build_typed::<f32>(device, config, format, track, start, errors),
        SampleFormat::F64 => build_typed::<f64>(device, config, format, track, start, errors),
        SampleFormat::I16 => build_typed::<i16>(device, config, format, track, start, errors),
        SampleFormat::I32 => build_typed::<i32>(device, config, format, track, start, errors),
        SampleFormat::U16 => build_typed::<u16>(device, config, format, track, start, errors),
        SampleFormat::U8 => build_typed::<u8>(device, config, format, track, start, errors),
        other => Err(format!("sample format {other} is not supported")),
    }
}

fn build_typed<T>(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    format: Format,
    track: &Track,
    start: Start,
    errors: &Sender<Control>,
) -> Result<Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let source = track.source;
    let sink = track.sink.clone();
    let dropped = track.dropped.clone();
    let errors = errors.clone();
    // The stream clock's reading at the capture's start point, set before
    // the stream starts.
    let zero: Arc<OnceLock<i128>> = Arc::default();
    let callback_zero = zero.clone();
    let channels = usize::from(format.channels.get());
    let rate = i128::from(format.sample_rate_hz.get());
    let stream = device
        .build_input_stream::<T, _, _>(
            config.config(),
            move |data: &[T], info| {
                let Some(&zero) = callback_zero.get() else {
                    return;
                };
                let capture = i128::try_from(info.timestamp().capture.as_nanos()).unwrap_or(0);
                let mut offset = capture - zero;
                let frames = data.len() / channels;
                // Frames captured before the start point are dropped.
                let skip = if offset < 0 {
                    usize::try_from((-offset * rate + 999_999_999) / 1_000_000_000)
                        .unwrap_or(frames)
                        .min(frames)
                } else {
                    0
                };
                if skip == frames {
                    return;
                }
                offset += i128::try_from(skip).unwrap_or(0) * 1_000_000_000 / rate;
                let buffer = Buffer {
                    source,
                    at: start.from
                        + Duration::from_nanos(u64::try_from(offset.max(0)).unwrap_or(0)),
                    sample_rate_hz: format.sample_rate_hz,
                    channels: format.channels,
                    samples: data[skip * channels..]
                        .iter()
                        .map(|&s| s.to_sample::<f32>())
                        .collect(),
                };
                match sink.try_send(Feed::Audio(buffer)) {
                    Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                    Err(TrySendError::Full(_)) => {
                        dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            },
            move |error: cpal::Error| {
                let _ = errors.send(Control::StreamError {
                    source,
                    kind: error.kind(),
                    message: error.to_string(),
                });
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    let now = i128::try_from(stream.now().as_nanos()).unwrap_or(0);
    // Nanoseconds from the start point to now on the meeting clock.
    let since_start = i128::try_from(start.origin.elapsed().as_nanos()).unwrap_or(0)
        - i128::try_from(start.from.as_nanos()).unwrap_or(0);
    let _ = zero.set(now - since_start);
    Ok(stream)
}
