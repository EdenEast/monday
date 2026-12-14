//! Android's stand-in for the tray: a foreground service with a
//! notification (ARCHITECTURE D6).
//!
//! Android stops a backgrounded app's process when it needs the memory, and
//! it cuts off the microphone of an app that is not in view. A foreground
//! service prevents both, for as long as Monday records or processes. Its
//! Kotlin half is `RecorderPlugin.kt` and `RecordingService.kt` in
//! `gen/android`.
//!
//! It also turns on a Bluetooth headset's microphone before a recording
//! opens it (`BluetoothMic.kt`), and turns it off once the mic is no longer
//! in use.

use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use monday_core::capture::cpal;

use serde::Serialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Wry};

use crate::look::Look;

/// Takes each change to the notification and the mic. Calls to Kotlin wait
/// for the UI thread, so they run on their own thread, in order.
pub struct Recorder(Sender<Call>);

enum Call {
    Show(Look, String),
    /// Turns on this mic's Bluetooth link, if it has one, then replies.
    UseMic(Option<i32>, Sender<()>),
    ReleaseMic,
}

#[derive(Serialize)]
struct Mic {
    /// The mic's `AudioDeviceInfo` id; -1 for the default mic.
    id: i32,
}

/// Longer than `BluetoothMic.kt` waits for the headset.
const MIC_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize)]
struct Show<'a> {
    text: &'a str,
    /// The service's type: the microphone, or only work to finish.
    microphone: bool,
}

pub fn init() -> TauriPlugin<Wry> {
    Builder::new("recorder")
        .setup(|app, api| {
            let plugin = api.register_android_plugin("app.monday", "RecorderPlugin")?;
            let (sender, calls) = mpsc::channel::<Call>();
            thread::Builder::new()
                .name("recorder".into())
                .spawn(move || {
                    for call in calls {
                        match call {
                            Call::Show(look, text) => show(&plugin, look, &text),
                            Call::UseMic(id, done) => {
                                let id = id.unwrap_or(-1);
                                if let Err(error) =
                                    plugin.run_mobile_plugin::<()>("useMic", Mic { id })
                                {
                                    log::error!("could not turn on the Bluetooth mic: {error}");
                                }
                                let _ = done.send(());
                            }
                            Call::ReleaseMic => {
                                if let Err(error) = plugin.run_mobile_plugin::<()>("releaseMic", ())
                                {
                                    log::error!("could not release the Bluetooth mic: {error}");
                                }
                            }
                        }
                    }
                })?;
            app.manage(Recorder(sender));
            Ok(())
        })
        .build()
}

impl Recorder {
    /// Shows the app's state in the notification. Never waits.
    pub fn show(&self, look: Look, text: String) {
        // The thread ends only with the app.
        let _ = self.0.send(Call::Show(look, text));
    }

    /// Gets the mic named `mic` (or the default) ready to record: a
    /// Bluetooth headset's mic records nothing until its voice link is on.
    /// Waits for the link, for a few seconds at most, so it must not run
    /// on the main thread.
    pub fn use_mic(&self, mic: Option<&str>) {
        let id = mic.and_then(|name| match cpal::device_id(false, name) {
            Ok(id) => id.and_then(|id| id.parse().ok()),
            Err(error) => {
                log::warn!("could not look up the mic {name}: {error}");
                None
            }
        });
        let (done, wait) = mpsc::channel();
        if self.0.send(Call::UseMic(id, done)).is_ok() && wait.recv_timeout(MIC_TIMEOUT).is_err() {
            log::warn!("the Bluetooth mic took too long; recording anyway");
        }
    }

    /// Turns off a Bluetooth mic's link that [`Self::use_mic`] turned on.
    /// Never waits.
    pub fn release_mic(&self) {
        let _ = self.0.send(Call::ReleaseMic);
    }
}

fn show(plugin: &PluginHandle<Wry>, look: Look, text: &str) {
    let shown = match look {
        Look::Idle | Look::Dictating => plugin.run_mobile_plugin::<()>("hide", ()),
        Look::Recording | Look::Paused | Look::Busy => plugin.run_mobile_plugin(
            "show",
            Show {
                text,
                microphone: look != Look::Busy,
            },
        ),
    };
    if let Err(error) = shown {
        log::error!("could not update the recording notification: {error}");
    }
}
