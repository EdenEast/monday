//! Android's way to export a meeting: its share sheet. The desktop saves
//! files in a dialog instead (`commands::save_meeting`).
//!
//! The files to share are copied into `<cache>/share`, which the app's
//! `FileProvider` serves (`res/xml/file_paths.xml`). Each share replaces the
//! last one's files. The Kotlin half is `SharePlugin.kt` in `gen/android`.
//!
//! On Android the mic feeds the system track, so that speaker separation
//! splits the room into people, and the mic track stays silent
//! (ARCHITECTURE D6). The share leaves the silent track out and names the
//! other after the mic, which is what it heard.

use std::fs;
use std::path::{Path, PathBuf};

use monday_core::meeting::{Source, Track};
use monday_core::transcript::{Format, Loaded};

#[cfg(mobile)]
pub use plugin::{Share, init};

#[cfg(mobile)]
mod plugin {
    use std::path::{Path, PathBuf};

    use monday_core::meeting::Track;
    use monday_core::transcript::{Loaded, meeting_title};
    use serde::Serialize;
    use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
    use tauri::{Manager, Wry};

    pub struct Share(PluginHandle<Wry>);

    #[derive(Serialize)]
    struct Args<'a> {
        paths: Vec<PathBuf>,
        /// Names the chooser and becomes the subject of an email.
        title: &'a str,
        mime: &'static str,
    }

    pub fn init() -> TauriPlugin<Wry> {
        Builder::new("share")
            .setup(|app, api| {
                let plugin = api.register_android_plugin("app.monday", "SharePlugin")?;
                app.manage(Share(plugin));
                Ok(())
            })
            .build()
    }

    impl Share {
        /// Opens the share sheet with the meeting as Markdown, notes
        /// included, and each of `tracks` that has audio. Waits for the UI thread, so it
        /// must not run on it.
        pub fn meeting(
            &self,
            cache: &Path,
            loaded: &Loaded,
            tracks: &[Track],
        ) -> Result<(), String> {
            let android = cfg!(target_os = "android");
            let paths = super::stage(&cache.join("share"), loaded, tracks, android)
                .map_err(|error| format!("could not prepare the files to share: {error}"))?;
            // Text reaches the most apps: mail, chat and notes take it.
            let mime = if paths.len() == 1 {
                "text/plain"
            } else {
                "*/*"
            };
            let args = Args {
                paths,
                title: &meeting_title(&loaded.meeting),
                mime,
            };
            self.0
                .run_mobile_plugin::<()>("share", args)
                .map_err(|error| format!("could not open the share sheet: {error}"))
        }
    }
}

/// What a track is called in the shared files, or `None` for one that
/// records nothing on this platform. `android` says where it was recorded.
fn label(source: Source, android: bool) -> Option<&'static str> {
    match source {
        Source::Mic if android => None,
        Source::System if android => Some("mic"),
        Source::Mic => Some("mic"),
        Source::System => Some("system"),
    }
}

/// Empties `folder`, then writes the meeting and copies its tracks with
/// audio into it, named after the meeting, such as
/// `2026-11-22 1400 Standup mic.opus`.
#[cfg_attr(not(any(mobile, test)), expect(dead_code, reason = "Android only"))]
fn stage(
    folder: &Path,
    loaded: &Loaded,
    tracks: &[Track],
    android: bool,
) -> std::io::Result<Vec<PathBuf>> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let transcript = loaded.transcript();
    let text = transcript.save_into(folder, Format::Markdown)?;
    let stem = text
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut paths = vec![text];
    for track in tracks {
        let Some(label) = label(track.source, android) else {
            continue;
        };
        let path = folder.join(format!("{stem} {label}.opus"));
        fs::copy(&track.audio_path, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU16, NonZeroU32};
    use std::time::UNIX_EPOCH;

    use monday_core::data_dir::DataDir;
    use monday_core::meeting::MeetingId;
    use monday_core::store::Store;

    use super::*;

    /// Stages a meeting with a mic and a system track, each holding its own
    /// name, after an earlier share. Returns each staged file's name and
    /// contents.
    fn staged(android: bool) -> Vec<(String, String)> {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDir::new(dir.path())).unwrap();
        let id: MeetingId = store.create_meeting(UNIX_EPOCH).unwrap();
        let loaded = Loaded::load(&store, id).unwrap();
        let tracks = Source::ALL.map(|source| {
            let audio = dir.path().join(format!("{}.opus", source.name()));
            fs::write(&audio, source.name()).unwrap();
            Track {
                meeting: id,
                source,
                audio_path: audio,
                sample_rate_hz: NonZeroU32::MIN,
                channels: NonZeroU16::MIN,
            }
        });
        let folder = dir.path().join("share");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old.md"), "last time").unwrap();

        let paths = stage(&folder, &loaded, &tracks, android).unwrap();

        assert!(!folder.join("old.md").exists());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), paths.len());
        let stem = paths[0].file_stem().unwrap().to_string_lossy().into_owned();
        paths[1..]
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                let name = name.strip_prefix(&stem).unwrap().to_owned();
                (name, fs::read_to_string(path).unwrap())
            })
            .collect()
    }

    #[test]
    fn a_desktop_meeting_shares_both_tracks() {
        assert_eq!(
            staged(false),
            [
                (" mic.opus".to_owned(), "mic".to_owned()),
                (" system.opus".to_owned(), "system".to_owned()),
            ]
        );
    }

    #[test]
    fn a_phone_meeting_shares_what_the_mic_heard_as_the_mic() {
        assert_eq!(
            staged(true),
            [(" mic.opus".to_owned(), "system".to_owned())]
        );
    }
}
