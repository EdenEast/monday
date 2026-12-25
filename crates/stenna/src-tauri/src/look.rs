//! How the tray icon shows the app's state.
//!
//! Android has no tray: it uses [`Look`] only, for the recording
//! notification (see `recorder`).
#![cfg_attr(
    mobile,
    expect(dead_code, reason = "the icon and labels are the tray's")
)]

/// The tray icon's tint and its menu's words.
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

#[cfg(debug_assertions)]
const APP_ICON: tauri::image::Image<'static> = tauri::include_image!("icons/icon-debug.png");
#[cfg(not(debug_assertions))]
const APP_ICON: tauri::image::Image<'static> = tauri::include_image!("icons/icon.png");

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

    /// Stenna's icon, with a status tint while active. Keep the source's
    /// brightness and alpha so the M and rounded corners stay intact.
    pub fn icon(self) -> tauri::image::Image<'static> {
        let tint = match self {
            Self::Idle => return APP_ICON.clone(),
            Self::Recording => RECORDING_RGB,
            Self::Paused => PAUSED_RGB,
            Self::Busy => BUSY_RGB,
            Self::Dictating => DICTATING_RGB,
        };
        let mut rgba = APP_ICON.rgba().to_vec();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let brightness = pixel[0].max(pixel[1]).max(pixel[2]);
            for (channel, tint) in pixel[..3].iter_mut().zip(tint) {
                *channel = u8::try_from(u16::from(tint) * u16::from(brightness) / 255)
                    .expect("a scaled colour channel fits in a byte");
            }
        }
        tauri::image::Image::new_owned(rgba, APP_ICON.width(), APP_ICON.height())
    }
}
