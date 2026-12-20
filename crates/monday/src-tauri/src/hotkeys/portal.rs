//! Wayland global shortcuts through the XDG Desktop Portal
//! (`org.freedesktop.portal.GlobalShortcuts`), used on KDE Plasma, GNOME 48+,
//! Hyprland and other compositors that implement it.
//!
//! Desktop entry and icon setup lives in [`super::desktop_entry`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use zbus::MatchRule;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::message::Type as MessageType;
use zbus::names::OwnedUniqueName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::desktop_entry::{APP_ID, ensure_host_desktop_entry};
use crate::hotkeys::{PortalState, PortalTriggers};
use crate::settings::{PerShortcut, Settings, Shortcut};

const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const REGISTRY_IFACE: &str = "org.freedesktop.host.portal.Registry";
const SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
const SESSION_IFACE: &str = "org.freedesktop.portal.Session";
const DBUS_DEST: &str = "org.freedesktop.DBus";

/// A portal shortcut event delivered to the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalAction {
    Shortcut(Shortcut),
    CancelDictation,
}

/// Callback interface from the portal thread into the shell.
pub trait PortalSink: Send + Sync + 'static {
    /// Atomically publishes the initial handle and portal state once a session
    /// has been opened.
    fn on_connected(&self, handle: PortalHandle, state: PortalState);
    fn on_state(&self, state: PortalState);
    fn on_action(&self, action: PortalAction, pressed: bool, at: Instant);
    /// Called when the portal session closes unexpectedly or the portal service
    /// restarts/exits (never on intentional app shutdown).
    fn on_disconnected(&self);
}

/// Handle held by the shell to open the desktop's shortcut configuration
/// dialog and to close the portal session cleanly on exit.
#[derive(Clone)]
pub struct PortalHandle {
    inner: Arc<PortalInner>,
}

struct SessionState {
    path: OwnedObjectPath,
    /// `GlobalShortcuts.BindShortcuts` may only be called once per session on
    /// strict backends (such as GNOME 48); retries therefore open a fresh one.
    bind_attempted: bool,
    bound: bool,
}

struct PortalInner {
    conn: Connection,
    portal_owner: OwnedUniqueName,
    session: Mutex<SessionState>,
    version: u32,
    bind_lock: Mutex<()>,
    closing: AtomicBool,
    preferred: PerShortcut<String>,
    next_token: AtomicU64,
    sink: Arc<dyn PortalSink>,
}

type RawShortcutList = Vec<(String, HashMap<String, OwnedValue>)>;

const PORTAL_IDS: [(PortalAction, &str, &str); 8] = [
    (
        PortalAction::Shortcut(Shortcut::Record),
        "record",
        "Start or stop recording",
    ),
    (
        PortalAction::Shortcut(Shortcut::Pause),
        "pause",
        "Pause or resume recording",
    ),
    (
        PortalAction::Shortcut(Shortcut::Mark),
        "mark",
        "Mark a moment in the recording",
    ),
    (
        PortalAction::Shortcut(Shortcut::Dictate),
        "dictate",
        "Dictate into any app",
    ),
    (
        PortalAction::Shortcut(Shortcut::PasteLast),
        "paste-last",
        "Paste last dictation",
    ),
    (
        PortalAction::Shortcut(Shortcut::Command),
        "command",
        "Rewrite the selected text",
    ),
    (
        PortalAction::Shortcut(Shortcut::ChangeMode),
        "change-mode",
        "Change the mode while dictating",
    ),
    (PortalAction::CancelDictation, "cancel", "Cancel dictation"),
];

impl PortalHandle {
    /// Opens the desktop's native shortcut configuration dialog (portal v2),
    /// or binds shortcuts on a fresh session when initial approval was
    /// dismissed or failed.
    pub fn configure(&self) -> Result<(), String> {
        let (path, bound) = {
            let state = self.inner.session_state();
            (state.path.clone(), state.bound)
        };
        if bound && self.inner.version >= 2 {
            let portal = Proxy::new(&self.inner.conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE)
                .map_err(|error| error.to_string())?;
            let options: HashMap<&str, Value<'_>> = HashMap::new();
            portal
                .call::<_, _, ()>("ConfigureShortcuts", &(&path, "", options))
                .map_err(|error| format!("could not open desktop shortcut settings: {error}"))?;
            return Ok(());
        }
        let Ok(_guard) = self.inner.bind_lock.try_lock() else {
            return Ok(());
        };
        bind_active_session(&self.inner)
    }

    /// Closes the portal session on app shutdown so the compositor releases
    /// active shortcut listeners cleanly.
    pub fn close(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        let path = self.inner.session_state().path.clone();
        close_session(&self.inner.conn, &path);
    }
}

impl PortalInner {
    fn session_state(&self) -> std::sync::MutexGuard<'_, SessionState> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn current_session_path(&self) -> OwnedObjectPath {
        self.session_state().path.clone()
    }
}

/// Starts the XDG `GlobalShortcuts` portal listener on a background thread so
/// a first-run approval dialog never delays opening Monday's window.
pub fn start(settings: &Settings, sink: Arc<dyn PortalSink>) {
    let preferred = PerShortcut {
        record: settings.hotkey(Shortcut::Record).to_owned(),
        pause: settings.hotkey(Shortcut::Pause).to_owned(),
        mark: settings.hotkey(Shortcut::Mark).to_owned(),
        dictate: settings.hotkey(Shortcut::Dictate).to_owned(),
        paste_last: settings.hotkey(Shortcut::PasteLast).to_owned(),
        command: settings.hotkey(Shortcut::Command).to_owned(),
        change_mode: settings.hotkey(Shortcut::ChangeMode).to_owned(),
    };

    let spawned = thread::Builder::new()
        .name("portal-hotkeys".into())
        .spawn(move || run_portal(preferred, sink));
    if let Err(error) = spawned {
        log::warn!("could not start XDG GlobalShortcuts thread: {error}");
    }
}

fn run_portal(preferred: PerShortcut<String>, sink: Arc<dyn PortalSink>) {
    if let Err(error) = ensure_host_desktop_entry(APP_ID) {
        log::warn!("could not prepare desktop entry for portal registration: {error}");
    }
    let conn = match Connection::session() {
        Ok(conn) => conn,
        Err(error) => {
            log::info!("XDG GlobalShortcuts portal unavailable (no session bus): {error}");
            return;
        }
    };
    register_host_app_id(&conn, APP_ID);
    let portal = match Proxy::new(&conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE) {
        Ok(portal) => portal,
        Err(error) => {
            log::info!("XDG GlobalShortcuts portal unavailable: {error}");
            return;
        }
    };
    let version: u32 = match portal.get_property("version") {
        Ok(version) => version,
        Err(error) => {
            log::info!("XDG GlobalShortcuts portal unavailable: {error}");
            return;
        }
    };
    let portal_owner = match portal_unique_owner(&conn) {
        Ok(owner) => owner,
        Err(error) => {
            log::warn!("could not resolve XDG portal bus owner: {error}");
            return;
        }
    };
    let next_token = AtomicU64::new(1);
    let signals = match subscribe_portal_signals(&conn) {
        Ok(signals) => signals,
        Err(error) => {
            log::warn!("could not subscribe to GlobalShortcuts signals: {error}");
            return;
        }
    };
    let session = match create_session(&conn, &portal_owner, &next_token) {
        Ok(session) => session,
        Err(error) => {
            log::warn!("could not open XDG GlobalShortcuts session: {error}");
            return;
        }
    };

    log::info!(
        "connected to XDG GlobalShortcuts portal v{version} (session {})",
        session.as_str()
    );

    let existing = list_shortcuts(&conn, &portal_owner, &session, &next_token).unwrap_or_default();
    let handle = PortalHandle {
        inner: Arc::new(PortalInner {
            conn,
            portal_owner,
            session: Mutex::new(SessionState {
                path: session,
                bind_attempted: false,
                bound: false,
            }),
            version,
            bind_lock: Mutex::new(()),
            closing: AtomicBool::new(false),
            preferred,
            next_token,
            sink: Arc::clone(&sink),
        }),
    };

    // Atomically publish the handle and portal mode before potentially waiting
    // on a first-run BindShortcuts approval dialog.
    sink.on_connected(
        handle.clone(),
        PortalState {
            can_configure: true,
            triggers: existing,
            error: None,
        },
    );

    {
        let _guard = handle
            .inner
            .bind_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(error) = bind_active_session(&handle.inner) {
            log::error!("could not bind XDG GlobalShortcuts: {error}");
        }
    }

    listen_signals(&handle.inner, signals);
    if !handle.inner.closing.load(Ordering::SeqCst) {
        log::warn!("XDG GlobalShortcuts session lost; falling back to external shortcuts");
        handle.inner.sink.on_disconnected();
    }
}

/// Binds Monday's shortcuts on the active portal session. If `BindShortcuts`
/// has already been attempted on the current session (e.g. a retry after a
/// cancelled or failed bind), opens a fresh session first so strict backends
/// such as GNOME 48 accept the retry.
fn bind_active_session(inner: &PortalInner) -> Result<(), String> {
    let session_path = prepare_session_for_bind(inner)?;
    match bind_shortcuts(
        &inner.conn,
        &inner.portal_owner,
        &session_path,
        &inner.preferred,
        &inner.next_token,
    ) {
        Ok(BindOutcome::Bound(triggers)) => {
            {
                let mut state = inner.session_state();
                if state.path == session_path {
                    state.bound = true;
                }
            }
            log::info!(
                "XDG GlobalShortcuts bound: record={:?}, pause={:?}, mark={:?}, dictate={:?}, paste-last={:?}, command={:?}, change-mode={:?}, cancel={:?}",
                triggers.shortcuts.record,
                triggers.shortcuts.pause,
                triggers.shortcuts.mark,
                triggers.shortcuts.dictate,
                triggers.shortcuts.paste_last,
                triggers.shortcuts.command,
                triggers.shortcuts.change_mode,
                triggers.cancel,
            );
            inner.sink.on_state(PortalState {
                can_configure: inner.version >= 2,
                triggers,
                error: None,
            });
            Ok(())
        }
        Ok(BindOutcome::Cancelled) => {
            log::info!("XDG GlobalShortcuts binding dismissed by user");
            let triggers = list_shortcuts(
                &inner.conn,
                &inner.portal_owner,
                &session_path,
                &inner.next_token,
            )
            .unwrap_or_default();
            inner.sink.on_state(PortalState {
                can_configure: true,
                triggers,
                error: Some(
                    "Shortcuts were not approved. Click Configure shortcuts to set them up."
                        .to_owned(),
                ),
            });
            Ok(())
        }
        Err(error) => {
            let triggers = list_shortcuts(
                &inner.conn,
                &inner.portal_owner,
                &session_path,
                &inner.next_token,
            )
            .unwrap_or_default();
            inner.sink.on_state(PortalState {
                can_configure: true,
                triggers,
                error: Some(error.clone()),
            });
            Err(error)
        }
    }
}

fn prepare_session_for_bind(inner: &PortalInner) -> Result<OwnedObjectPath, String> {
    let needs_fresh = {
        let mut state = inner.session_state();
        if state.bind_attempted {
            true
        } else {
            state.bind_attempted = true;
            return Ok(state.path.clone());
        }
    };
    debug_assert!(needs_fresh);
    let fresh = create_session(&inner.conn, &inner.portal_owner, &inner.next_token)?;
    let old = {
        let mut state = inner.session_state();
        let old = std::mem::replace(&mut state.path, fresh.clone());
        state.bind_attempted = true;
        state.bound = false;
        old
    };
    // Close the old session only after `state.path` points to the fresh one so
    // `listen_signals` ignores the old session's `Session.Closed` signal.
    close_session(&inner.conn, &old);
    log::info!(
        "opened fresh XDG GlobalShortcuts session {} for retry",
        fresh.as_str()
    );
    Ok(fresh)
}

fn listen_signals(inner: &PortalInner, signals: MessageIterator) {
    for message in signals {
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                if !inner.closing.load(Ordering::SeqCst) {
                    log::warn!("XDG GlobalShortcuts signal stream ended: {error}");
                }
                break;
            }
        };
        if message.message_type() != MessageType::Signal {
            continue;
        }
        let header = message.header();
        let interface = header.interface().map(zbus::names::InterfaceName::as_str);
        let member = header.member().map(zbus::names::MemberName::as_str);
        let sender = header.sender();

        match (interface, member) {
            (Some(SHORTCUTS_IFACE), Some("Activated" | "Deactivated"))
                if sender == Some(&inner.portal_owner) =>
            {
                let pressed = member == Some("Activated");
                let at = Instant::now();
                let Ok((sig_session, id, _timestamp, _options)) =
                    message
                        .body()
                        .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>(
                        )
                else {
                    continue;
                };
                if sig_session == inner.current_session_path()
                    && let Some(action) = action_for_id(&id)
                {
                    inner.sink.on_action(action, pressed, at);
                }
            }
            (Some(SHORTCUTS_IFACE), Some("ShortcutsChanged"))
                if sender == Some(&inner.portal_owner) =>
            {
                let Ok((sig_session, list)) = message
                    .body()
                    .deserialize::<(OwnedObjectPath, RawShortcutList)>()
                else {
                    continue;
                };
                if sig_session == inner.current_session_path() {
                    let triggers = parse_triggers(&list);
                    log::info!(
                        "XDG GlobalShortcuts updated: record={:?}, pause={:?}, mark={:?}, dictate={:?}, paste-last={:?}, command={:?}, change-mode={:?}, cancel={:?}",
                        triggers.shortcuts.record,
                        triggers.shortcuts.pause,
                        triggers.shortcuts.mark,
                        triggers.shortcuts.dictate,
                        triggers.shortcuts.paste_last,
                        triggers.shortcuts.command,
                        triggers.shortcuts.change_mode,
                        triggers.cancel,
                    );
                    inner.session_state().bound = true;
                    inner.sink.on_state(PortalState {
                        can_configure: inner.version >= 2,
                        triggers,
                        error: None,
                    });
                }
            }
            (Some(SESSION_IFACE), Some("Closed")) if sender == Some(&inner.portal_owner) => {
                if header.path() == Some(&*inner.current_session_path()) {
                    log::info!("XDG GlobalShortcuts session closed by desktop portal");
                    break;
                }
            }
            (Some(DBUS_DEST), Some("NameOwnerChanged")) => {
                if let Ok((name, _old_owner, new_owner)) =
                    message.body().deserialize::<(String, String, String)>()
                    && name == PORTAL_DEST
                    && new_owner != inner.portal_owner.as_str()
                {
                    log::info!("XDG Desktop Portal owner changed ({new_owner:?}); ending session");
                    break;
                }
            }
            _ => {}
        }
    }
}

fn portal_unique_owner(conn: &Connection) -> Result<OwnedUniqueName, String> {
    let dbus = DBusProxy::new(conn).map_err(|error| error.to_string())?;
    let name = zbus::names::BusName::try_from(PORTAL_DEST).map_err(|error| error.to_string())?;
    dbus.get_name_owner(name).map_err(|error| error.to_string())
}

fn register_host_app_id(conn: &Connection, app_id: &str) {
    let Ok(registry) = Proxy::new(conn, PORTAL_DEST, PORTAL_PATH, REGISTRY_IFACE) else {
        return;
    };
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    match registry.call::<_, _, ()>("Register", &(app_id, options)) {
        Ok(()) => log::debug!("registered portal app id {app_id}"),
        // Sandboxed apps and connections launched from a desktop scope already
        // carry an app id; the portal rejects re-registration, which is fine.
        Err(error) => log::debug!("host portal registry skipped for {app_id}: {error}"),
    }
}

fn close_session(conn: &Connection, path: &OwnedObjectPath) {
    if let Ok(session) = Proxy::new(conn, PORTAL_DEST, path.as_ref(), SESSION_IFACE)
        && let Err(error) = session.call::<_, _, ()>("Close", &())
    {
        log::debug!("could not close GlobalShortcuts session: {error}");
    }
}

fn subscribe_portal_signals(conn: &Connection) -> zbus::Result<MessageIterator> {
    let dbus = DBusProxy::new(conn)?;
    let shortcuts_rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(PORTAL_DEST)?
        .interface(SHORTCUTS_IFACE)?
        .build();
    let session_closed_rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(PORTAL_DEST)?
        .interface(SESSION_IFACE)?
        .member("Closed")?
        .build();
    let owner_changed_rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(DBUS_DEST)?
        .interface(DBUS_DEST)?
        .member("NameOwnerChanged")?
        .add_arg(PORTAL_DEST)?
        .build();
    dbus.add_match_rule(shortcuts_rule)?;
    dbus.add_match_rule(session_closed_rule)?;
    dbus.add_match_rule(owner_changed_rule)?;
    Ok(MessageIterator::from(conn))
}

fn next_handle_token(counter: &AtomicU64) -> String {
    let n = counter.fetch_add(1, Ordering::Relaxed);
    format!("monday_{}_{n}", std::process::id())
}

fn predicted_request_path(conn: &Connection, token: &str) -> Result<OwnedObjectPath, String> {
    let unique = conn
        .unique_name()
        .ok_or_else(|| "D-Bus connection has no unique name".to_owned())?;
    let sender = unique.as_str().trim_start_matches(':').replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    OwnedObjectPath::try_from(path).map_err(|error| error.to_string())
}

fn wait_for_response<F>(
    conn: &Connection,
    portal_owner: &OwnedUniqueName,
    token: &str,
    invoke: F,
) -> Result<(u32, HashMap<String, OwnedValue>), String>
where
    F: FnOnce() -> zbus::Result<OwnedObjectPath>,
{
    let expected = predicted_request_path(conn, token)?;
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(PORTAL_DEST)
        .and_then(|b| b.path(expected.as_ref()))
        .and_then(|b| b.interface(REQUEST_IFACE))
        .and_then(|b| b.member("Response"))
        .map_err(|error| error.to_string())?
        .build();
    let mut signals =
        MessageIterator::for_match_rule(rule, conn, Some(4)).map_err(|error| error.to_string())?;
    let returned = invoke().map_err(|error| error.to_string())?;
    if returned != expected {
        let fallback_rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(PORTAL_DEST)
            .and_then(|b| b.path(returned.as_ref()))
            .and_then(|b| b.interface(REQUEST_IFACE))
            .and_then(|b| b.member("Response"))
            .map_err(|error| error.to_string())?
            .build();
        signals = MessageIterator::for_match_rule(fallback_rule, conn, Some(4))
            .map_err(|error| error.to_string())?;
    }
    for message in signals {
        let message = message.map_err(|error| error.to_string())?;
        if message.header().sender() != Some(portal_owner) {
            continue;
        }
        return message
            .body()
            .deserialize::<(u32, HashMap<String, OwnedValue>)>()
            .map_err(|error| error.to_string());
    }
    Err("portal closed without sending a response".to_owned())
}

fn create_session(
    conn: &Connection,
    portal_owner: &OwnedUniqueName,
    counter: &AtomicU64,
) -> Result<OwnedObjectPath, String> {
    let portal = Proxy::new(conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE)
        .map_err(|error| error.to_string())?;
    let token = next_handle_token(counter);
    let session_token = next_handle_token(counter);
    let (code, results) = wait_for_response(conn, portal_owner, &token, || {
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("handle_token", Value::from(token.as_str()));
        options.insert("session_handle_token", Value::from(session_token.as_str()));
        portal.call("CreateSession", &(options,))
    })?;
    if code != 0 {
        return Err(format!("CreateSession failed with response code {code}"));
    }
    let raw = results
        .get("session_handle")
        .ok_or_else(|| "CreateSession returned no session_handle".to_owned())?;
    let session_str = raw
        .try_clone()
        .and_then(String::try_from)
        .or_else(|_| {
            raw.try_clone()
                .and_then(OwnedObjectPath::try_from)
                .map(|path| path.to_string())
        })
        .map_err(|error| format!("invalid session_handle: {error}"))?;
    OwnedObjectPath::try_from(session_str).map_err(|error| error.to_string())
}

enum BindOutcome {
    Bound(PortalTriggers),
    Cancelled,
}

fn bind_shortcuts(
    conn: &Connection,
    portal_owner: &OwnedUniqueName,
    session: &OwnedObjectPath,
    preferred: &PerShortcut<String>,
    counter: &AtomicU64,
) -> Result<BindOutcome, String> {
    let portal = Proxy::new(conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE)
        .map_err(|error| error.to_string())?;
    let token = next_handle_token(counter);
    let preferred_triggers: Vec<Option<String>> = PORTAL_IDS
        .iter()
        .map(|(action, _, _)| match action {
            PortalAction::Shortcut(which) => to_xdg_trigger(preferred.get(*which)),
            PortalAction::CancelDictation => None,
        })
        .collect();
    let (code, results) = wait_for_response(conn, portal_owner, &token, || {
        let shortcuts: Vec<(&str, HashMap<&str, Value<'_>>)> = PORTAL_IDS
            .iter()
            .zip(preferred_triggers.iter())
            .map(|((_, id, description), trigger)| {
                let mut props: HashMap<&str, Value<'_>> = HashMap::new();
                props.insert("description", Value::from(*description));
                if let Some(trigger) = trigger.as_deref() {
                    props.insert("preferred_trigger", Value::from(trigger));
                }
                (*id, props)
            })
            .collect();
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("handle_token", Value::from(token.as_str()));
        portal.call("BindShortcuts", &(session, shortcuts, "", options))
    })?;
    match code {
        0 => Ok(BindOutcome::Bound(parse_results_triggers(&results))),
        1 => Ok(BindOutcome::Cancelled),
        other => Err(format!("BindShortcuts failed with response code {other}")),
    }
}

fn list_shortcuts(
    conn: &Connection,
    portal_owner: &OwnedUniqueName,
    session: &OwnedObjectPath,
    counter: &AtomicU64,
) -> Result<PortalTriggers, String> {
    let portal = Proxy::new(conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE)
        .map_err(|error| error.to_string())?;
    let token = next_handle_token(counter);
    let (code, results) = wait_for_response(conn, portal_owner, &token, || {
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("handle_token", Value::from(token.as_str()));
        portal.call("ListShortcuts", &(session, options))
    })?;
    if code != 0 {
        return Err(format!("ListShortcuts failed with response code {code}"));
    }
    Ok(parse_results_triggers(&results))
}

fn parse_results_triggers(results: &HashMap<String, OwnedValue>) -> PortalTriggers {
    let Some(raw) = results.get("shortcuts") else {
        return PortalTriggers::default();
    };
    let Ok(list) = raw.try_clone().and_then(RawShortcutList::try_from) else {
        return PortalTriggers::default();
    };
    parse_triggers(&list)
}

fn parse_triggers(list: &[(String, HashMap<String, OwnedValue>)]) -> PortalTriggers {
    let mut triggers = PortalTriggers::default();
    for (id, props) in list {
        let description = props
            .get("trigger_description")
            .and_then(|value| value.try_clone().ok())
            .and_then(|value| String::try_from(value).ok())
            .unwrap_or_default();
        match action_for_id(id) {
            Some(PortalAction::Shortcut(which)) => *triggers.shortcuts.get_mut(which) = description,
            Some(PortalAction::CancelDictation) => triggers.cancel = description,
            None => {}
        }
    }
    triggers
}

fn action_for_id(id: &str) -> Option<PortalAction> {
    PORTAL_IDS
        .iter()
        .find_map(|&(action, candidate, _)| (candidate == id).then_some(action))
}

/// Converts a Monday hotkey string (such as `"Ctrl+Alt+R"` or `"Alt+Super+V"`)
/// into the XDG Shortcuts specification format (`"CTRL+ALT+r"`, `"ALT+LOGO+v"`).
pub fn to_xdg_trigger(hotkey: &str) -> Option<String> {
    let tokens: Vec<&str> = hotkey
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let (key, modifiers) = tokens.split_last()?;
    if modifiers.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(tokens.len());
    for modifier in modifiers {
        let mapped = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "CTRL",
            "alt" => "ALT",
            "shift" => "SHIFT",
            "super" | "meta" | "win" | "logo" => "LOGO",
            _ => return None,
        };
        parts.push(mapped.to_owned());
    }
    parts.push(to_xkb_keysym(key)?);
    Some(parts.join("+"))
}

fn to_xkb_keysym(key: &str) -> Option<String> {
    if key.len() == 1 {
        let ch = key.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_lowercase().to_string());
        }
        if ch.is_ascii_digit() {
            return Some(ch.to_string());
        }
    }
    let lower = key.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(num) = rest.parse::<u8>()
        && (1..=24).contains(&num)
    {
        return Some(format!("F{num}"));
    }
    let named = match lower.as_str() {
        "space" => "space",
        "enter" | "return" => "Return",
        "tab" => "Tab",
        "backspace" => "BackSpace",
        "escape" | "esc" => "Escape",
        "insert" => "Insert",
        "delete" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" | "page_up" => "Page_Up",
        "pagedown" | "page_down" => "Page_Down",
        "arrowup" | "up" => "Up",
        "arrowdown" | "down" => "Down",
        "arrowleft" | "left" => "Left",
        "arrowright" | "right" => "Right",
        "minus" => "minus",
        "equal" => "equal",
        "comma" => "comma",
        "period" => "period",
        "slash" => "slash",
        "backslash" => "backslash",
        "semicolon" => "semicolon",
        "quote" => "apostrophe",
        "backquote" => "grave",
        "bracketleft" => "bracketleft",
        "bracketright" => "bracketright",
        _ => {
            return key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                .then(|| key.to_owned());
        }
    };
    Some(named.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::hotkeys::desktop_entry::xdg_data_home;
    use crate::settings::Shortcut;

    #[test]
    fn converts_monday_hotkeys_to_xdg_triggers() {
        assert_eq!(to_xdg_trigger("Ctrl+Alt+R").as_deref(), Some("CTRL+ALT+r"));
        assert_eq!(to_xdg_trigger("Ctrl+Alt+P").as_deref(), Some("CTRL+ALT+p"));
        assert_eq!(to_xdg_trigger("Ctrl+Alt+D").as_deref(), Some("CTRL+ALT+d"));
        assert_eq!(to_xdg_trigger("Alt+Super+V").as_deref(), Some("ALT+LOGO+v"));
        assert_eq!(
            to_xdg_trigger("Ctrl+Alt+Shift+Super+F9").as_deref(),
            Some("CTRL+ALT+SHIFT+LOGO+F9")
        );
        assert_eq!(
            to_xdg_trigger("Ctrl+Alt+Space").as_deref(),
            Some("CTRL+ALT+space")
        );
        for which in Shortcut::ALL {
            assert!(to_xdg_trigger(which.default_keys()).is_some());
        }
        assert_eq!(to_xdg_trigger("R"), None);
        assert_eq!(to_xdg_trigger(""), None);
    }

    #[test]
    fn parses_portal_trigger_descriptions() {
        let entry = |id: &str, trigger: &str| {
            let mut map = HashMap::new();
            map.insert(
                "trigger_description".to_owned(),
                OwnedValue::from(zbus::zvariant::Str::from(trigger)),
            );
            (id.to_owned(), map)
        };
        let list = vec![
            entry("record", "Ctrl+Alt+R"),
            entry("pause", "Ctrl+Alt+P"),
            entry("mark", "Ctrl+Alt+M"),
            entry("dictate", "Ctrl+Alt+D"),
            entry("paste-last", "Meta+Alt+V"),
            entry("cancel", "Ctrl+Alt+Escape"),
            entry("unknown", "Ctrl+X"),
        ];
        let parsed = parse_triggers(&list);
        assert_eq!(parsed.shortcuts.record, "Ctrl+Alt+R");
        assert_eq!(parsed.shortcuts.pause, "Ctrl+Alt+P");
        assert_eq!(parsed.shortcuts.mark, "Ctrl+Alt+M");
        assert_eq!(parsed.shortcuts.dictate, "Ctrl+Alt+D");
        assert_eq!(parsed.shortcuts.paste_last, "Meta+Alt+V");
        assert_eq!(parsed.cancel, "Ctrl+Alt+Escape");
    }

    #[test]
    #[ignore = "requires a live desktop session with XDG GlobalShortcuts portal"]
    fn live_portal_handshake_registers_app_id_creates_session_and_lists_shortcuts() {
        let data_home = xdg_data_home().unwrap();
        let user_desktop = data_home
            .join("applications")
            .join(format!("{APP_ID}.desktop"));
        let user_icon = data_home
            .join("icons/hicolor/256x256/apps")
            .join(format!("{APP_ID}.png"));
        let desktop_existed = user_desktop.exists();
        let icon_existed = user_icon.exists();
        let prev_desktop = fs::read_to_string(&user_desktop).ok();
        ensure_host_desktop_entry(APP_ID).unwrap();

        let result = (|| -> Result<(u32, OwnedObjectPath, PortalTriggers), String> {
            let conn = Connection::session().map_err(|e| e.to_string())?;
            register_host_app_id(&conn, APP_ID);
            let portal = Proxy::new(&conn, PORTAL_DEST, PORTAL_PATH, SHORTCUTS_IFACE)
                .map_err(|e| e.to_string())?;
            let version: u32 = portal.get_property("version").map_err(|e| e.to_string())?;
            let owner = portal_unique_owner(&conn)?;
            let counter = AtomicU64::new(1);
            let _signals = subscribe_portal_signals(&conn).map_err(|e| e.to_string())?;
            let session = create_session(&conn, &owner, &counter)?;
            let listed = list_shortcuts(&conn, &owner, &session, &counter)?;
            close_session(&conn, &session);
            Ok((version, session, listed))
        })();

        if let Some(prev) = prev_desktop {
            let _ = fs::write(&user_desktop, prev);
        } else if !desktop_existed {
            let _ = fs::remove_file(&user_desktop);
        }
        if !icon_existed {
            let _ = fs::remove_file(&user_icon);
        }

        let (version, session, listed) = result.expect("live portal handshake should succeed");
        eprintln!(
            "verified live GlobalShortcuts portal v{version}, session={}, listed={listed:?}",
            session.as_str()
        );
        assert!(version >= 1);
    }
}
