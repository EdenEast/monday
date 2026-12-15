//! Windows per-application audio capture through WASAPI process loopback (#17).
//!
//! Lists applications with active audio sessions on active render endpoints
//! (excluding Monday itself), and captures one application (and its child
//! processes) using `ActivateAudioInterfaceAsync` with
//! `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`.

#![allow(
    unsafe_code,
    reason = "Windows WASAPI process loopback and Win32 process APIs"
)]

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::mem::{ManuallyDrop, size_of};
use std::num::{NonZeroU16, NonZeroU32};
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, E_FAIL, HANDLE, MAX_PATH, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_S_BUFFER_EMPTY, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, AudioSessionStateActive, AudioSessionStateInactive,
    DEVICE_STATE_ACTIVE, IActivateAudioInterfaceCompletionHandler, IAudioCaptureClient,
    IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
    TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows_core::{Interface, PWSTR};

use super::{AudioApp, app_matches, deduplicate_apps, normalize_app_key};
use crate::BoxError;
use crate::capture::{Buffer, Feed, Format};
use crate::meeting::Source;

/// Format requested from WASAPI process loopback (`GetMixFormat` is not
/// implemented for `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`).
const SAMPLE_RATE_HZ: u32 = 48_000;
const CHANNELS: u16 = 2;
const BITS_PER_SAMPLE: u16 = 32;
/// `WAVE_FORMAT_IEEE_FLOAT` (0x0003) from `<mmreg.h>`.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// Maximum time to wait for `ActivateAudioInterfaceAsync` to finish.
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Poll interval for `WaitForMultipleObjects` in the capture loop.
const WAIT_TIMEOUT_MS: u32 = 100;

/// Thread-safe RAII wrapper around a Win32 kernel handle (`HANDLE`).
struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel handles (events, process handles) are safe to pass
// between threads and signal via `SetEvent` / `WaitForMultipleObjects`.
unsafe impl Send for OwnedHandle {}
// SAFETY: Win32 event handles can be signaled concurrently from another thread.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn create_event(manual_reset: bool) -> Result<Self, String> {
        // SAFETY: Passing `None` for security attributes and name creates an
        // anonymous unnamed event handle.
        let handle = unsafe { CreateEventW(None, manual_reset, false, None) }
            .map_err(|e| format!("CreateEventW failed: {e}"))?;
        Ok(Self(handle))
    }

    fn set_event(&self) {
        // SAFETY: `self.0` is a valid event handle owned by this wrapper.
        let _ = unsafe { SetEvent(self.0) };
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is uniquely owned by this wrapper (or shared
            // via `Arc` and dropped once all references are gone).
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Ensures `CoUninitialize` is called only when this guard initialized COM.
struct ComGuard {
    uninit: bool,
}

impl ComGuard {
    fn init_mta() -> Result<Self, String> {
        // SAFETY: Standard COM initialization on the current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // COM is already initialized on this thread (for example STA on a
            // UI thread). We can still create COM objects without uninitializing.
            Ok(Self { uninit: false })
        } else {
            Err(format!("CoInitializeEx failed: {hr:?}"))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: Matches a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) struct WasapiAppStream {
    stop_event: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WasapiAppStream {
    fn drop(&mut self) {
        self.stop_event.set_event();
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
            && thread.join().is_err()
        {
            log::error!("the WASAPI app capture thread panicked");
        }
    }
}

#[derive(Debug, Clone)]
struct SessionInfo {
    pid: u32,
    exe_name: String,
    display_name: Option<String>,
    active: bool,
}

/// Lists applications currently playing audio on Windows, excluding Monday.
pub(super) fn list_apps() -> Result<Vec<AudioApp>, BoxError> {
    let _com = ComGuard::init_mta()?;
    let sessions = enumerate_sessions()?;
    let apps = sessions
        .into_iter()
        .filter(|s| s.active)
        .map(session_to_audio_app)
        .collect();
    Ok(deduplicate_apps(apps))
}

/// Starts capturing audio from `app` (and its child processes) through WASAPI
/// process loopback.
pub(super) fn start(
    app: &str,
    origin: Instant,
    from: Duration,
    sink: mpsc::SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
    on_lost: Box<dyn FnOnce(String) + Send>,
) -> Result<(WasapiAppStream, Format, String), String> {
    let target = app.trim().to_owned();
    if target.is_empty() {
        return Err("no application name was given".to_owned());
    }

    let stop_event = Arc::new(OwnedHandle::create_event(true)?);
    let stop_for_thread = Arc::clone(&stop_event);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(Format, String), String>>(1);

    let thread = thread::Builder::new()
        .name("capture-app".into())
        .spawn(move || {
            run_capture(
                &target,
                origin,
                from,
                &sink,
                &dropped,
                on_lost,
                &stop_for_thread,
                &ready_tx,
            );
        })
        .map_err(|e| e.to_string())?;

    match ready_rx.recv() {
        Ok(Ok((format, matched))) => Ok((
            WasapiAppStream {
                stop_event,
                thread: Some(thread),
            },
            format,
            matched,
        )),
        Ok(Err(reason)) => {
            let _ = thread.join();
            Err(reason)
        }
        Err(_) => {
            let _ = thread.join();
            Err("the WASAPI app capture thread stopped while starting".to_owned())
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "internal thread entrypoint")]
fn run_capture(
    target: &str,
    origin: Instant,
    from: Duration,
    sink: &mpsc::SyncSender<Feed>,
    dropped: &AtomicU64,
    on_lost: Box<dyn FnOnce(String) + Send>,
    stop_event: &OwnedHandle,
    ready_tx: &mpsc::SyncSender<Result<(Format, String), String>>,
) {
    let _com = match ComGuard::init_mta() {
        Ok(guard) => guard,
        Err(reason) => {
            let _ = ready_tx.send(Err(reason));
            return;
        }
    };

    let matched = match find_target_session(target) {
        Ok(Some(session)) => session,
        Ok(None) => {
            let _ = ready_tx.send(Err(format!("{target} is not playing audio")));
            return;
        }
        Err(reason) => {
            let _ = ready_tx.send(Err(reason));
            return;
        }
    };

    let root_pid = resolve_app_tree_root(matched.pid);
    let label = session_to_audio_app(matched.clone()).name;

    let (audio_client, capture_client, audio_event, format) =
        match start_process_loopback(root_pid) {
            Ok(resources) => resources,
            Err(reason) => {
                let _ = ready_tx.send(Err(reason));
                return;
            }
        };

    let process_handle = open_process_sync(root_pid).or_else(|| open_process_sync(matched.pid));

    if ready_tx.send(Ok((format, label.clone()))).is_err() {
        // SAFETY: `audio_client` was started above.
        let _ = unsafe { audio_client.Stop() };
        return;
    }

    let mut clock_anchor: Option<(i128, i128)> = None;
    let mut handles = Vec::with_capacity(3);
    handles.push(stop_event.raw());
    handles.push(audio_event.raw());
    let process_index = if let Some(ref proc_handle) = process_handle {
        handles.push(proc_handle.raw());
        Some(2u32)
    } else {
        None
    };

    let lost_reason = loop {
        // SAFETY: All handles in `handles` remain valid for the duration of the wait.
        let wait = unsafe { WaitForMultipleObjects(&handles, false, WAIT_TIMEOUT_MS) };
        if wait == WAIT_OBJECT_0 {
            // Stop requested by caller.
            break None;
        }
        if let Some(idx) = process_index
            && wait.0 == WAIT_OBJECT_0.0 + idx
        {
            break Some(format!("{label} exited"));
        }
        if wait.0 == WAIT_OBJECT_0.0 + 1 || wait == WAIT_TIMEOUT {
            if let Err(reason) = drain_packets(
                &capture_client,
                format,
                origin,
                from,
                sink,
                dropped,
                &mut clock_anchor,
            ) {
                break Some(reason);
            }
            if process_index.is_none() && !process_exists(root_pid) {
                break Some(format!("{label} exited"));
            }
            continue;
        }
        break Some(format!("WASAPI wait failed (code {})", wait.0));
    };

    // SAFETY: `audio_client` was started above.
    let _ = unsafe { audio_client.Stop() };

    if let Some(reason) = lost_reason {
        on_lost(reason);
    }
}

fn find_target_session(target: &str) -> Result<Option<SessionInfo>, String> {
    let sessions = enumerate_sessions()?;
    // Prefer an actively playing session; fall back to an inactive session for
    // the same app so pausing playback briefly right before recording still works.
    let mut inactive_match: Option<SessionInfo> = None;
    for session in sessions {
        if session_matches(target, &session) {
            if session.active {
                return Ok(Some(session));
            }
            if inactive_match.is_none() {
                inactive_match = Some(session);
            }
        }
    }
    Ok(inactive_match)
}

fn session_matches(target: &str, session: &SessionInfo) -> bool {
    if app_matches(target, &session.exe_name) {
        return true;
    }
    if let Some(ref display) = session.display_name
        && app_matches(target, display)
    {
        return true;
    }
    false
}

fn session_to_audio_app(session: SessionInfo) -> AudioApp {
    let stem = Path::new(&session.exe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&session.exe_name);
    let name = session
        .display_name
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| stem.to_owned());
    AudioApp {
        id: session.exe_name,
        name,
    }
}

fn enumerate_sessions() -> Result<Vec<SessionInfo>, String> {
    // SAFETY: COM is initialized on the current thread by `ComGuard`.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("IMMDeviceEnumerator creation failed: {e}"))?;

    // SAFETY: `eRender` and `DEVICE_STATE_ACTIVE` are valid enum values.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .map_err(|e| format!("EnumAudioEndpoints failed: {e}"))?;

    // SAFETY: `collection` is a valid COM interface pointer.
    let device_count = unsafe { collection.GetCount() }
        .map_err(|e| format!("IMMDeviceCollection::GetCount failed: {e}"))?;

    let self_pid = std::process::id();
    let mut sessions = Vec::new();

    for dev_idx in 0..device_count {
        // SAFETY: `dev_idx < device_count`.
        let Ok(device) = (unsafe { collection.Item(dev_idx) }) else {
            continue;
        };
        // SAFETY: Activating `IAudioSessionManager2` on a valid `IMMDevice`.
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
        else {
            continue;
        };
        // SAFETY: `manager` is a valid `IAudioSessionManager2`.
        let Ok(session_enum) = (unsafe { manager.GetSessionEnumerator() }) else {
            continue;
        };
        // SAFETY: `session_enum` is a valid `IAudioSessionEnumerator`.
        let Ok(count) = (unsafe { session_enum.GetCount() }) else {
            continue;
        };

        for idx in 0..count {
            // SAFETY: `idx < count`.
            let Ok(control) = (unsafe { session_enum.GetSession(idx) }) else {
                continue;
            };
            // SAFETY: `control` is a valid `IAudioSessionControl`.
            let Ok(state) = (unsafe { control.GetState() }) else {
                continue;
            };
            let active = if state == AudioSessionStateActive {
                true
            } else if state == AudioSessionStateInactive {
                false
            } else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            // SAFETY: `IsSystemSoundsSession` returns `S_OK` for system sounds.
            if unsafe { control2.IsSystemSoundsSession() } == S_OK {
                continue;
            }
            // SAFETY: `GetProcessId` returns the owning process id.
            let Ok(pid) = (unsafe { control2.GetProcessId() }) else {
                continue;
            };
            if pid == 0 || pid == self_pid {
                continue;
            }
            let Some(exe_name) = process_exe_name(pid) else {
                continue;
            };
            let display_name = session_display_name(&control2);
            sessions.push(SessionInfo {
                pid,
                exe_name,
                display_name,
                active,
            });
        }
    }

    Ok(sessions)
}

fn session_display_name(control: &IAudioSessionControl2) -> Option<String> {
    // SAFETY: `GetDisplayName` returns a `CoTaskMemAlloc`-allocated UTF-16 string.
    let raw: PWSTR = unsafe { control.GetDisplayName() }.ok()?;
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is a valid null-terminated UTF-16 string until freed below.
    let text = unsafe { raw.to_string() }.ok();
    // SAFETY: `raw` was allocated by `GetDisplayName` with `CoTaskMemAlloc`.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };

    let text = text?;
    let trimmed = text.trim();
    // Indirect resource references like `@%SystemRoot%\System32\AudioSrv.Dll,-202`
    // are not human-readable names; fall back to the executable stem.
    if trimmed.is_empty() || trimmed.starts_with('@') {
        return None;
    }
    Some(trimmed.to_owned())
}

fn process_exe_name(pid: u32) -> Option<String> {
    // SAFETY: Opens the process with minimal query permissions.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = OwnedHandle(handle);

    let mut buf = vec![0u16; MAX_PATH as usize * 4];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: `buf` has space for `len` UTF-16 code units.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    let path_str = OsString::from_wide(&buf[..len as usize]);
    let file_name = Path::new(&path_str).file_name()?.to_string_lossy();
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn open_process_sync(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: Opens a waitable handle to detect when `pid` exits.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok()?;
    Some(OwnedHandle(handle))
}

fn process_exists(pid: u32) -> bool {
    snapshot_processes().contains_key(&pid)
}

/// Walks up to the topmost ancestor sharing the same executable name as `pid`
/// so multi-process apps (browsers, Electron, Teams) capture their entire tree.
fn resolve_app_tree_root(pid: u32) -> u32 {
    let table = snapshot_processes();
    find_tree_root(pid, &table)
}

/// Pure process-tree root walker: given `(pid -> (parent_pid, exe_name))`,
/// returns the highest ancestor sharing the same normalized executable name.
fn find_tree_root(pid: u32, table: &HashMap<u32, (u32, String)>) -> u32 {
    let Some((_, exe)) = table.get(&pid) else {
        return pid;
    };
    let target_key = normalize_app_key(exe);
    if target_key.is_empty() {
        return pid;
    }
    let mut current = pid;
    let mut visited = HashSet::new();
    for _ in 0..64 {
        if !visited.insert(current) {
            break;
        }
        let Some(&(parent, _)) = table.get(&current) else {
            break;
        };
        if parent == 0 || parent == current {
            break;
        }
        let Some((_, parent_exe)) = table.get(&parent) else {
            break;
        };
        if normalize_app_key(parent_exe) != target_key {
            break;
        }
        current = parent;
    }
    current
}

fn snapshot_processes() -> HashMap<u32, (u32, String)> {
    let mut map = HashMap::new();
    // SAFETY: `TH32CS_SNAPPROCESS` with pid 0 snapshots all processes.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return map;
    };
    let _guard = OwnedHandle(snap);

    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `entry.dwSize` is initialized to the struct size.
    if unsafe { Process32FirstW(snap, &raw mut entry) }.is_err() {
        return map;
    }
    loop {
        let name_len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
        map.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
        // SAFETY: Iterating the valid toolhelp snapshot.
        if unsafe { Process32NextW(snap, &raw mut entry) }.is_err() {
            break;
        }
    }
    map
}

#[allow(
    clippy::ref_as_ptr,
    clippy::inline_always,
    reason = "generated by windows_core::implement"
)]
mod activation_handler {
    use std::sync::{Mutex, mpsc};

    use windows::Win32::Media::Audio::{
        IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
        IActivateAudioInterfaceCompletionHandler_Impl,
    };
    use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl};
    use windows_core::implement;

    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    pub(super) struct ActivationHandler {
        pub(super) done: Mutex<Option<mpsc::SyncSender<()>>>,
    }

    impl IAgileObject_Impl for ActivationHandler_Impl {}

    impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
        fn ActivateCompleted(
            &self,
            _activateoperation: windows_core::Ref<'_, IActivateAudioInterfaceAsyncOperation>,
        ) -> windows_core::Result<()> {
            if let Ok(mut guard) = self.done.lock()
                && let Some(tx) = guard.take()
            {
                let _ = tx.send(());
            }
            Ok(())
        }
    }
}

use activation_handler::ActivationHandler;

fn start_process_loopback(
    target_pid: u32,
) -> Result<(IAudioClient, IAudioCaptureClient, OwnedHandle, Format), String> {
    let mut activation_params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: target_pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };

    // Wrap in `ManuallyDrop` so `PROPVARIANT::drop` does NOT call
    // `PropVariantClear` -> `CoTaskMemFree` on our stack-allocated params.
    let prop = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: u32::try_from(size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>())
                            .map_err(|e| e.to_string())?,
                        pBlobData: (&raw mut activation_params).cast::<u8>(),
                    },
                },
            }),
        },
    });

    let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
    let handler: IActivateAudioInterfaceCompletionHandler = ActivationHandler {
        done: Mutex::new(Some(done_tx)),
    }
    .into();

    // SAFETY: `prop` points to `activation_params` which stays alive across
    // `ActivateAudioInterfaceAsync` (which copies the activation parameters
    // before returning). `handler` implements `IAgileObject`.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const *prop),
            &handler,
        )
    }
    .map_err(|e| format!("ActivateAudioInterfaceAsync failed: {e}"))?;

    done_rx
        .recv_timeout(ACTIVATE_TIMEOUT)
        .map_err(|_| "timed out activating WASAPI process loopback".to_owned())?;

    let mut activate_hr = E_FAIL;
    let mut activated = None;
    // SAFETY: `operation` has completed; retrieve the activated interface.
    unsafe { operation.GetActivateResult(&raw mut activate_hr, &raw mut activated) }
        .map_err(|e| format!("GetActivateResult failed: {e}"))?;
    activate_hr
        .ok()
        .map_err(|e| format!("WASAPI process loopback activation failed: {e}"))?;

    let audio_client: IAudioClient = activated
        .ok_or_else(|| "WASAPI process loopback returned no audio client".to_owned())?
        .cast()
        .map_err(|e| format!("could not cast activated interface to IAudioClient: {e}"))?;

    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
    let wave_format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: CHANNELS,
        nSamplesPerSec: SAMPLE_RATE_HZ,
        nAvgBytesPerSec: SAMPLE_RATE_HZ * u32::from(block_align),
        nBlockAlign: block_align,
        wBitsPerSample: BITS_PER_SAMPLE,
        cbSize: 0,
    };

    // SAFETY: `wave_format` is a valid `WAVEFORMATEX` for 48 kHz stereo f32.
    unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            0,
            0,
            &raw const wave_format,
            None,
        )
    }
    .map_err(|e| format!("IAudioClient::Initialize failed: {e}"))?;

    let audio_event = OwnedHandle::create_event(false)?;
    // SAFETY: `audio_event` stays alive for the lifetime of the capture loop.
    unsafe { audio_client.SetEventHandle(audio_event.raw()) }
        .map_err(|e| format!("IAudioClient::SetEventHandle failed: {e}"))?;

    // SAFETY: `audio_client` is initialized.
    let capture_client: IAudioCaptureClient = unsafe { audio_client.GetService() }
        .map_err(|e| format!("IAudioClient::GetService(IAudioCaptureClient) failed: {e}"))?;

    // SAFETY: `audio_client` is initialized with event handle set.
    unsafe { audio_client.Start() }.map_err(|e| format!("IAudioClient::Start failed: {e}"))?;

    let format = Format {
        sample_rate_hz: NonZeroU32::new(SAMPLE_RATE_HZ).unwrap(),
        channels: NonZeroU16::new(CHANNELS).unwrap(),
    };
    Ok((audio_client, capture_client, audio_event, format))
}

fn drain_packets(
    capture_client: &IAudioCaptureClient,
    format: Format,
    origin: Instant,
    from: Duration,
    sink: &mpsc::SyncSender<Feed>,
    dropped: &AtomicU64,
    clock_anchor: &mut Option<(i128, i128)>,
) -> Result<(), String> {
    let ch = usize::from(format.channels.get());
    let rate_i128 = i128::from(format.sample_rate_hz.get());

    loop {
        // SAFETY: `capture_client` is valid on this thread.
        let packet_frames = unsafe { capture_client.GetNextPacketSize() }
            .map_err(|e| format!("WASAPI GetNextPacketSize failed: {e}"))?;
        if packet_frames == 0 {
            break;
        }

        let mut data_ptr = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        let mut qpc_pos = 0u64;
        // SAFETY: Out pointers are valid for the duration of the call.
        let hr = unsafe {
            capture_client.GetBuffer(
                &raw mut data_ptr,
                &raw mut frames,
                &raw mut flags,
                None,
                Some(&raw mut qpc_pos),
            )
        };
        if let Err(err) = hr {
            if err.code() == AUDCLNT_S_BUFFER_EMPTY {
                break;
            }
            return Err(format!("WASAPI GetBuffer failed: {err}"));
        }

        let frame_count = usize::try_from(frames).unwrap_or(0);
        let sample_count = frame_count.saturating_mul(ch);
        let is_silent = (flags & u32::try_from(AUDCLNT_BUFFERFLAGS_SILENT.0).unwrap_or(0)) != 0;

        let all_samples = if sample_count == 0 {
            Vec::new()
        } else if is_silent || data_ptr.is_null() {
            vec![0.0f32; sample_count]
        } else {
            let byte_len = sample_count.saturating_mul(size_of::<f32>());
            // SAFETY: WASAPI guarantees `data_ptr` holds `frame_count` frames
            // of 32-bit float stereo samples until `ReleaseBuffer` is called.
            let bytes = unsafe { slice::from_raw_parts(data_ptr, byte_len) };
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| f32::from_ne_bytes(b))
                .collect()
        };

        // SAFETY: Matches the successful `GetBuffer` call above.
        unsafe { capture_client.ReleaseBuffer(frames) }
            .map_err(|e| format!("WASAPI ReleaseBuffer failed: {e}"))?;

        if frame_count == 0 {
            continue;
        }

        let elapsed_ns = i128::try_from(origin.elapsed().as_nanos()).unwrap_or(0);
        let from_ns = i128::try_from(from.as_nanos()).unwrap_or(0);
        let capture_ns = if qpc_pos > 0 {
            // `qpc_pos` is expressed in 100-nanosecond units.
            let qpc_ns = i128::from(qpc_pos) * 100;
            let (anchor_qpc, anchor_elapsed) =
                *clock_anchor.get_or_insert((qpc_ns, elapsed_ns));
            anchor_elapsed + (qpc_ns - anchor_qpc)
        } else {
            let buf_ns = i128::try_from(frame_count).unwrap_or(0) * 1_000_000_000 / rate_i128;
            elapsed_ns - buf_ns
        };

        let mut offset_from_start = capture_ns - from_ns;
        let skip = if offset_from_start < 0 {
            usize::try_from((-offset_from_start * rate_i128 + 999_999_999) / 1_000_000_000)
                .unwrap_or(frame_count)
                .min(frame_count)
        } else {
            0
        };
        if skip == frame_count {
            continue;
        }
        offset_from_start += i128::try_from(skip).unwrap_or(0) * 1_000_000_000 / rate_i128;
        let at = from + Duration::from_nanos(u64::try_from(offset_from_start.max(0)).unwrap_or(0));
        let samples = if skip == 0 {
            all_samples
        } else {
            all_samples[skip * ch..].to_vec()
        };

        let buf = Buffer {
            source: Source::System,
            at,
            sample_rate_hz: format.sample_rate_hz,
            channels: format.channels,
            samples,
        };
        match sink.try_send(Feed::Audio(buf)) {
            Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => {}
            Err(mpsc::TrySendError::Full(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_tree_root_walks_same_exe_and_stops_at_parent_app_or_cycle() {
        let table = HashMap::from([
            (10, (1, "explorer.exe".into())),
            (100, (10, "chrome.exe".into())),
            (101, (100, "chrome.exe".into())),
            (102, (101, "CHROME.EXE".into())),
            (200, (201, "loop.exe".into())),
            (201, (200, "loop.exe".into())),
        ]);
        assert_eq!(find_tree_root(102, &table), 100);
        assert_eq!(find_tree_root(100, &table), 100);
        assert_eq!(find_tree_root(999, &table), 999);
        // Cycles terminate without hanging.
        let root = find_tree_root(200, &table);
        assert!(root == 200 || root == 201);
    }

    #[test]
    fn session_to_audio_app_prefers_display_name_and_falls_back_to_stem() {
        let with_display = session_to_audio_app(SessionInfo {
            pid: 42,
            exe_name: "firefox.exe".into(),
            display_name: Some("Mozilla Firefox".into()),
            active: true,
        });
        assert_eq!(with_display.id, "firefox.exe");
        assert_eq!(with_display.name, "Mozilla Firefox");

        let without_display = session_to_audio_app(SessionInfo {
            pid: 43,
            exe_name: "ms-teams.exe".into(),
            display_name: None,
            active: true,
        });
        assert_eq!(without_display.id, "ms-teams.exe");
        assert_eq!(without_display.name, "ms-teams");
    }

    #[test]
    fn session_matches_exe_stem_and_display_name() {
        let session = SessionInfo {
            pid: 42,
            exe_name: "ms-teams.exe".into(),
            display_name: Some("Microsoft Teams".into()),
            active: true,
        };
        assert!(session_matches("ms-teams", &session));
        assert!(session_matches("MS-TEAMS.EXE", &session));
        assert!(session_matches("Microsoft Teams", &session));
        assert!(!session_matches("firefox", &session));
    }

    #[test]
    #[ignore = "live Windows audio test; plays a quiet 440 Hz tone in a child process"]
    fn live_process_loopback_and_exit_fallback() {
        use std::f32::consts::TAU;
        use std::process::Command;
        use std::sync::mpsc;

        // Write a quiet 4-second 440 Hz sine WAV file so we don't blast speakers.
        let dir = tempfile::tempdir().expect("tempdir");
        let wav_path = dir.path().join("tone.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&wav_path, spec).expect("wav writer");
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "test tone synthesis"
        )]
        for i in 0..(48_000 * 4) {
            let t = i as f32 / 48_000.0;
            let sample = (t * 440.0 * TAU).sin() * 0.05;
            writer
                .write_sample((sample * f32::from(i16::MAX)) as i16)
                .expect("write sample");
        }
        writer.finalize().expect("finalize wav");

        let ps_cmd = format!(
            "$p = New-Object System.Media.SoundPlayer '{}'; $p.PlaySync()",
            wav_path.display()
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .spawn()
            .expect("spawn powershell SoundPlayer");

        // Wait up to 3 s for the active session to appear in `list_apps()`.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            let apps = list_apps().expect("list_apps");
            if apps.iter().any(|a| app_matches("powershell", &a.id)) {
                found = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(found, "expected powershell.exe in list_apps()");

        let origin = Instant::now();
        let (tx, rx) = mpsc::sync_channel(64);
        let dropped = Arc::new(AtomicU64::new(0));
        let (lost_tx, lost_rx) = mpsc::sync_channel(1);
        let (_stream, format, matched) = start(
            "powershell",
            origin,
            Duration::ZERO,
            tx,
            dropped,
            Box::new(move |reason| {
                let _ = lost_tx.send(reason);
            }),
        )
        .expect("start WASAPI process loopback");

        assert_eq!(format.sample_rate_hz.get(), 48_000);
        assert_eq!(format.channels.get(), 2);
        assert!(app_matches("powershell", &matched));

        // Collect ~1 s of audio and verify we receive real non-silent samples.
        let mut buffers = 0usize;
        let mut max_abs = 0.0f32;
        let collect_until = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < collect_until {
            if let Ok(Feed::Audio(buf)) = rx.recv_timeout(Duration::from_millis(100)) {
                buffers += 1;
                for s in buf.samples {
                    max_abs = max_abs.max(s.abs());
                }
                if max_abs > 0.005 && buffers >= 5 {
                    break;
                }
            }
        }
        assert!(buffers > 0, "expected audio buffers from process loopback");
        assert!(
            max_abs > 0.005,
            "expected non-silent audio from powershell, got peak {max_abs}"
        );

        // Terminate the target process and verify `on_lost` fires promptly.
        let _ = child.kill();
        let _ = child.wait();
        let reason = lost_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("expected on_lost when target process exits");
        assert!(
            reason.contains("exited"),
            "expected exit reason, got: {reason}"
        );
    }
}
