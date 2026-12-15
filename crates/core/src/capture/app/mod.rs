//! Per-application system audio capture (#17).
//!
//! Captures only one application's audio (and its child processes) onto the
//! system track so music, notifications and Monday's own sounds stay out.
//!
//! - On Linux, [`pipewire`] enumerates `Stream/Output/Audio` nodes and links
//!   every matching node's output ports (including child processes) directly
//!   into a dedicated `PipeWire` capture stream.
//! - On Windows, [`wasapi`] enumerates active audio sessions and uses WASAPI
//!   process loopback (`ActivateAudioInterfaceAsync` with
//!   `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`).

#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(windows)]
mod wasapi;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use super::{Feed, Format};
use crate::BoxError;

/// Whether this platform supports capturing a single application's audio.
///
/// Linux uses `PipeWire` stream linking; Windows uses WASAPI process loopback.
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", windows));

/// An application currently playing audio that can be captured on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioApp {
    /// Stable identifier stored in settings (for example `PipeWire`'s
    /// `application.name` or Windows' executable name).
    pub id: String,
    /// Human-readable label shown in the picker.
    pub name: String,
}

/// A running per-application capture stream. Dropping it stops capture and
/// releases all OS audio resources.
pub struct AppStream {
    #[cfg(target_os = "linux")]
    _inner: pipewire::PipeWireAppStream,
    #[cfg(windows)]
    _inner: wasapi::WasapiAppStream,
    #[cfg(not(any(target_os = "linux", windows)))]
    _private: (),
}

impl AppStream {
    #[cfg(target_os = "linux")]
    fn from_pipewire(inner: pipewire::PipeWireAppStream) -> Self {
        Self { _inner: inner }
    }

    #[cfg(windows)]
    fn from_wasapi(inner: wasapi::WasapiAppStream) -> Self {
        Self { _inner: inner }
    }
}

/// Lists applications currently playing audio, excluding Monday itself.
///
/// Returns an empty list on platforms or audio servers that do not support
/// per-application capture.
pub fn list_apps() -> Result<Vec<AudioApp>, BoxError> {
    #[cfg(target_os = "linux")]
    {
        pipewire::list_apps()
    }
    #[cfg(windows)]
    {
        wasapi::list_apps()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Ok(Vec::new())
    }
}

/// Starts capturing audio from `app` (and its child processes) onto the
/// system track.
///
/// `on_lost` is invoked at most once if the application exits or capture
/// fails while running, so the caller can fall back to all system audio.
pub fn start(
    app: &str,
    origin: Instant,
    from: Duration,
    sink: SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
    on_lost: Box<dyn FnOnce(String) + Send>,
) -> Result<(AppStream, Format, String), String> {
    #[cfg(target_os = "linux")]
    {
        let (stream, format, matched) = pipewire::start(app, origin, from, sink, dropped, on_lost)?;
        Ok((AppStream::from_pipewire(stream), format, matched))
    }
    #[cfg(windows)]
    {
        let (stream, format, matched) = wasapi::start(app, origin, from, sink, dropped, on_lost)?;
        Ok((AppStream::from_wasapi(stream), format, matched))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (app, origin, from, sink, dropped, on_lost);
        Err("per-app audio capture is not supported on this platform".to_owned())
    }
}

/// Canonical comparison key for an application name across case and common
/// executable/desktop suffixes.
pub(crate) fn normalize_app_key(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".desktop"))
        .unwrap_or(&lower)
        .to_owned()
}

/// Whether `candidate` matches the user's chosen `target` app identifier.
pub(crate) fn app_matches(target: &str, candidate: &str) -> bool {
    let target = normalize_app_key(target);
    let candidate = normalize_app_key(candidate);
    if target.is_empty() || candidate.is_empty() {
        return false;
    }
    if target == candidate {
        return true;
    }
    // Reverse-DNS app ids (for example `org.mozilla.firefox`) match a bare
    // target (`firefox`).
    if !target.contains('.')
        && let Some((_, tail)) = candidate.rsplit_once('.')
        && tail == target
    {
        return true;
    }
    false
}

/// Deduplicates apps by normalized id and sorts them alphabetically by name.
pub(crate) fn deduplicate_apps(apps: Vec<AudioApp>) -> Vec<AudioApp> {
    let mut seen: HashMap<String, AudioApp> = HashMap::new();
    for app in apps {
        let key = normalize_app_key(&app.id);
        if key.is_empty() {
            continue;
        }
        seen.entry(key).or_insert(app);
    }
    let mut unique: Vec<AudioApp> = seen.into_values().collect();
    unique.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    unique
}

/// Returns true if `pid` is in `roots` or has an ancestor in `roots`.
///
/// Caps the walk and tracks visited PIDs so malformed process tables cannot
/// loop forever.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn is_descendant(
    pid: u32,
    roots: &HashSet<u32>,
    parent_of: impl Fn(u32) -> Option<u32>,
) -> bool {
    if roots.is_empty() {
        return false;
    }
    let mut current = pid;
    let mut visited = HashSet::new();
    for _ in 0..64 {
        if roots.contains(&current) {
            return true;
        }
        if !visited.insert(current) {
            return false;
        }
        let Some(parent) = parent_of(current) else {
            return false;
        };
        if parent == 0 || parent == current {
            return false;
        }
        current = parent;
    }
    false
}

/// Minimal port metadata used to pair an application's output ports with our
/// capture stream's input ports.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortInfo {
    pub id: u32,
    pub channel: Option<String>,
}

/// Pairs an application node's output ports with our capture stream's input
/// ports as `(output_port_id, input_port_id)`.
///
/// Matches by `audio.channel` first (`FL` -> `FL`, `FR` -> `FR`), fans out
/// `MONO` to all capture inputs, and falls back to positional pairing for
/// unlabeled ports.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn match_ports(outputs: &[PortInfo], inputs: &[PortInfo]) -> Vec<(u32, u32)> {
    if outputs.is_empty() || inputs.is_empty() {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    for (index, out) in outputs.iter().enumerate() {
        if let Some(ch) = out.channel.as_deref() {
            if ch.eq_ignore_ascii_case("MONO") {
                for input in inputs {
                    pairs.push((out.id, input.id));
                }
                continue;
            }
            if let Some(input) = inputs
                .iter()
                .find(|i| i.channel.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(ch)))
            {
                pairs.push((out.id, input.id));
                continue;
            }
        }
        let input = &inputs[index % inputs.len()];
        pairs.push((out.id, input.id));
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_matching_ignores_case_and_suffixes() {
        assert!(app_matches("Firefox", "firefox"));
        assert!(app_matches("ms-teams", "ms-teams.exe"));
        assert!(app_matches("firefox", "org.mozilla.firefox.desktop"));
        assert!(!app_matches("zoom", "firefox"));
        assert!(!app_matches("", "firefox"));
    }

    #[test]
    fn deduplicate_apps_merges_case_and_sorts() {
        let list = deduplicate_apps(vec![
            AudioApp {
                id: "Zoom".into(),
                name: "Zoom".into(),
            },
            AudioApp {
                id: "firefox".into(),
                name: "Firefox".into(),
            },
            AudioApp {
                id: "Firefox".into(),
                name: "Firefox".into(),
            },
            AudioApp {
                id: " ".into(),
                name: "Blank".into(),
            },
        ]);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Firefox");
        assert_eq!(list[1].name, "Zoom");
    }

    #[test]
    fn is_descendant_walks_process_tree_and_stops_on_cycles() {
        let roots = HashSet::from([100]);
        let parents = HashMap::from([(101, 100), (102, 101), (200, 1), (300, 301), (301, 300)]);
        assert!(is_descendant(100, &roots, |p| parents.get(&p).copied()));
        assert!(is_descendant(102, &roots, |p| parents.get(&p).copied()));
        assert!(!is_descendant(200, &roots, |p| parents.get(&p).copied()));
        assert!(!is_descendant(300, &roots, |p| parents.get(&p).copied()));
    }

    #[test]
    fn match_ports_pairs_stereo_and_fans_out_mono() {
        let inputs = vec![
            PortInfo {
                id: 10,
                channel: Some("FL".into()),
            },
            PortInfo {
                id: 11,
                channel: Some("FR".into()),
            },
        ];
        let stereo_out = vec![
            PortInfo {
                id: 2,
                channel: Some("FR".into()),
            },
            PortInfo {
                id: 1,
                channel: Some("FL".into()),
            },
        ];
        assert_eq!(match_ports(&stereo_out, &inputs), vec![(2, 11), (1, 10)]);

        let mono_out = vec![PortInfo {
            id: 5,
            channel: Some("MONO".into()),
        }];
        assert_eq!(match_ports(&mono_out, &inputs), vec![(5, 10), (5, 11)]);
    }
}
