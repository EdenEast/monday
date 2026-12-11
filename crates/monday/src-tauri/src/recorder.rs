//! Android's stand-in for the tray: a foreground service with a
//! notification (ARCHITECTURE D6).
//!
//! Android stops a backgrounded app's process when it needs the memory, and
//! it cuts off the microphone of an app that is not in view. A foreground
//! service prevents both, for as long as Monday records or processes. Its
//! Kotlin half is `RecorderPlugin.kt` and `RecordingService.kt` in
//! `gen/android`.

use std::sync::mpsc::{self, Sender};
use std::thread;

use serde::Serialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Wry};

use crate::look::Look;

/// Takes each change to the notification. Calls to Kotlin wait for the UI
/// thread, so they run on their own thread, in order.
pub struct Recorder(Sender<(Look, String)>);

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
            let (sender, changes) = mpsc::channel::<(Look, String)>();
            thread::Builder::new()
                .name("recorder".into())
                .spawn(move || {
                    for (look, text) in changes {
                        show(&plugin, look, &text);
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
        let _ = self.0.send((look, text));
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
