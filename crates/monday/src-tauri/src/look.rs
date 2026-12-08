//! How the tray icon shows the app's state.
//!
//! Android has no tray: it uses [`Look`] only, for the recording
//! notification (see `recorder`).
#![cfg_attr(
    mobile,
    expect(dead_code, reason = "the icon and labels are the tray's")
)]

/// The tray icon's colour and shape, and its menu's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Idle,
    Recording,
    /// Recording, but paused: nothing is captured.
    Paused,
    /// Processing a meeting or downloading models.
    Busy,
    /// Listening for dictation, or turning it into text.
    Dictating,
}

/// The icon's width and height, in pixels.
pub const ICON_SIZE: u32 = 32;

const IDLE_RGB: [u8; 3] = [0x9a, 0x9a, 0x9a];
const RECORDING_RGB: [u8; 3] = [0xe5, 0x48, 0x4d];
const BUSY_RGB: [u8; 3] = [0xf0, 0xa3, 0x3a];
const PAUSED_RGB: [u8; 3] = [0x5b, 0x8d, 0xf6];
const DICTATING_RGB: [u8; 3] = [0x3f, 0x9f, 0x73];

impl Look {
    /// The menu item that starts and stops recording.
    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Idle | Self::Busy | Self::Dictating => "Start recording",
            Self::Recording | Self::Paused => "Stop recording",
        }
    }

    /// The menu item that pauses and resumes.
    pub fn pause_label(self) -> &'static str {
        match self {
            Self::Paused => "Resume recording",
            Self::Idle | Self::Recording | Self::Busy | Self::Dictating => "Pause recording",
        }
    }

    pub fn can_pause(self) -> bool {
        matches!(self, Self::Recording | Self::Paused)
    }

    /// The icon's pixels. Paused and dictating differ in shape, not only
    /// colour, so they read at a glance and without colour vision.
    pub fn rgba(self) -> Vec<u8> {
        match self {
            Self::Idle => dot(IDLE_RGB),
            Self::Recording => dot(RECORDING_RGB),
            Self::Paused => bars(PAUSED_RGB),
            Self::Busy => dot(BUSY_RGB),
            Self::Dictating => ring(DICTATING_RGB),
        }
    }
}

/// A filled circle in the given colour.
fn dot(rgb: [u8; 3]) -> Vec<u8> {
    let center = f64::from(ICON_SIZE) / 2.0;
    let radius_sq = (center - 2.0).powi(2);
    pixels(rgb, |x, y| {
        let (dx, dy) = (f64::from(x) + 0.5 - center, f64::from(y) + 0.5 - center);
        dx * dx + dy * dy <= radius_sq
    })
}

/// A circle's outline in the given colour.
fn ring(rgb: [u8; 3]) -> Vec<u8> {
    let center = f64::from(ICON_SIZE) / 2.0;
    let outer = (center - 2.0).powi(2);
    let inner = (center - 8.0).powi(2);
    pixels(rgb, |x, y| {
        let (dx, dy) = (f64::from(x) + 0.5 - center, f64::from(y) + 0.5 - center);
        (inner..=outer).contains(&(dx * dx + dy * dy))
    })
}

/// Two upright bars, the usual pause sign, in the given colour.
fn bars(rgb: [u8; 3]) -> Vec<u8> {
    pixels(rgb, |x, y| {
        (4..28).contains(&y) && ((6..13).contains(&x) || (19..26).contains(&x))
    })
}

/// Opaque where `inside` holds.
fn pixels([r, g, b]: [u8; 3], inside: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    (0..ICON_SIZE)
        .flat_map(|y| (0..ICON_SIZE).map(move |x| (x, y)))
        .flat_map(|(x, y)| [r, g, b, if inside(x, y) { 255 } else { 0 }])
        .collect()
}
