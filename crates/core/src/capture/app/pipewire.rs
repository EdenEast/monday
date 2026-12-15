//! Linux per-application audio capture through `PipeWire` (#17).
//!
//! Lists applications that have a `Stream/Output/Audio` node in `PipeWire`, and
//! captures one application (plus any child processes it spawns) by creating
//! a `PipeWire` input stream without `AUTOCONNECT` and linking every matching
//! node's output ports directly into it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::num::{NonZeroU16, NonZeroU32};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::link::Link;
use pipewire::main_loop::MainLoopRc;
use pipewire::properties::properties;
use pipewire::spa::param::ParamType;
use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pipewire::spa::param::format::{MediaSubtype, MediaType};
use pipewire::spa::param::format_utils;
use pipewire::spa::pod::serialize::PodSerializer;
use pipewire::spa::pod::{Object, Pod, Value};
use pipewire::spa::sys::{
    SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR, SPA_AUDIO_MAX_CHANNELS, SPA_ID_INVALID,
};
use pipewire::spa::utils::{Direction, SpaTypes};
use pipewire::stream::{StreamFlags, StreamRc, StreamState};
use pipewire::types::ObjectType;

use super::{AudioApp, PortInfo, app_matches, deduplicate_apps, is_descendant, match_ports};
use crate::BoxError;
use crate::capture::{Buffer, Feed, Format};
use crate::meeting::Source;

/// Default capture format requested from `PipeWire`. Buffers carry their own
/// negotiated format once `PipeWire` links the stream.
const SAMPLE_RATE_HZ: u32 = 48_000;
const CHANNELS: u32 = 2;

/// Maximum time to wait for `PipeWire`'s initial registry sync.
const SYNC_TIMEOUT: Duration = Duration::from_secs(2);

/// How often to check whether a tracked app's process has exited once its
/// audio streams disappear.
const EXIT_CHECK_INTERVAL: Duration = Duration::from_secs(1);

enum AppCommand {
    Stop,
}

pub(super) struct PipeWireAppStream {
    control: pipewire::channel::Sender<AppCommand>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for PipeWireAppStream {
    fn drop(&mut self) {
        let _ = self.control.send(AppCommand::Stop);
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
            && thread.join().is_err()
        {
            log::error!("the PipeWire app capture thread panicked");
        }
    }
}

/// Lists applications currently playing audio in `PipeWire`, excluding Monday.
pub(super) fn list_apps() -> Result<Vec<AudioApp>, BoxError> {
    pipewire::init();
    let mainloop = MainLoopRc::new(None)?;
    let context = ContextRc::new(&mainloop, None)?;
    let Ok(core) = context.connect_rc(None) else {
        // PipeWire is not running (for example plain ALSA or headless host).
        return Ok(Vec::new());
    };
    let registry = core.get_registry_rc()?;
    let self_pid = std::process::id();
    let apps: Rc<RefCell<Vec<AudioApp>>> = Rc::default();
    let apps_cb = Rc::clone(&apps);

    let _registry_listener = registry
        .add_listener_local()
        .global(move |global| {
            if global.type_ != ObjectType::Node {
                return;
            }
            let Some(props) = global.props else {
                return;
            };
            if props.get("media.class") != Some("Stream/Output/Audio") {
                return;
            }
            let pid = props
                .get("application.process.id")
                .and_then(|s| s.parse::<u32>().ok());
            if let Some(app) = node_to_audio_app(
                props.get("application.name"),
                props.get("application.process.binary"),
                props.get("node.name"),
                pid,
                self_pid,
            ) {
                apps_cb.borrow_mut().push(app);
            }
        })
        .register();

    let pending = core.sync(0)?;
    let loop_done = mainloop.clone();
    let loop_err = mainloop.clone();
    let _core_listener = core
        .add_listener_local()
        .done(move |id, seq| {
            if id == PW_ID_CORE && seq == pending {
                loop_done.quit();
            }
        })
        .error(move |_id, _seq, _res, _msg| {
            loop_err.quit();
        })
        .register();

    let loop_timeout = mainloop.clone();
    let timer = mainloop.loop_().add_timer(move |_| loop_timeout.quit());
    timer.update_timer(Some(SYNC_TIMEOUT), None);

    mainloop.run();

    let collected = apps.borrow_mut().drain(..).collect();
    Ok(deduplicate_apps(collected))
}

/// Starts capturing audio from `app` (and its child processes) in `PipeWire`.
pub(super) fn start(
    app: &str,
    origin: Instant,
    from: Duration,
    sink: SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
    on_lost: Box<dyn FnOnce(String) + Send>,
) -> Result<(PipeWireAppStream, Format, String), String> {
    let target = app.trim().to_owned();
    if target.is_empty() {
        return Err("no application name was given".to_owned());
    }
    let (control, receiver) = pipewire::channel::channel::<AppCommand>();
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(Format, String), String>>(1);

    let thread = thread::Builder::new()
        .name("capture-app".into())
        .spawn(move || {
            run_capture(
                &target,
                origin,
                from,
                sink,
                dropped,
                on_lost,
                receiver,
                &ready_tx,
            );
        })
        .map_err(|error| error.to_string())?;

    match ready_rx.recv() {
        Ok(Ok((format, matched))) => Ok((
            PipeWireAppStream {
                control,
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
            Err("the PipeWire app capture thread stopped while starting".to_owned())
        }
    }
}

#[derive(Debug, Clone)]
struct AppNode {
    app_name: Option<String>,
    binary: Option<String>,
    node_name: Option<String>,
    pid: Option<u32>,
    matched: bool,
}

#[derive(Debug, Clone)]
struct TrackedPort {
    node_id: u32,
    is_output: bool,
    info: PortInfo,
}

struct GraphState {
    target: String,
    self_pid: u32,
    our_node_id: Option<u32>,
    /// All known `Stream/Output/Audio` nodes keyed by `PipeWire` global id.
    nodes: HashMap<u32, AppNode>,
    /// Matched root/app PIDs so child processes spawned later also match.
    matched_pids: HashSet<u32>,
    /// All known audio ports keyed by `PipeWire` global id.
    ports: HashMap<u32, TrackedPort>,
    /// Live `PipeWire` link proxies keyed by `(output_port_id, input_port_id)`.
    links: HashMap<(u32, u32), Link>,
    /// Display name of the first matched node.
    matched_name: Option<String>,
    /// Whether initial registry sync completed and we reported ready.
    started: bool,
    /// Callback invoked at most once when the app exits or capture fails.
    on_lost: Option<Box<dyn FnOnce(String) + Send>>,
}

impl GraphState {
    fn new(target: String, on_lost: Box<dyn FnOnce(String) + Send>) -> Self {
        Self {
            target,
            self_pid: std::process::id(),
            our_node_id: None,
            nodes: HashMap::new(),
            matched_pids: HashSet::new(),
            ports: HashMap::new(),
            links: HashMap::new(),
            matched_name: None,
            started: false,
            on_lost: Some(on_lost),
        }
    }

    fn matches_node(&self, node: &AppNode) -> bool {
        if node.pid == Some(self.self_pid) {
            return false;
        }
        let by_name = [
            node.app_name.as_deref(),
            node.binary.as_deref(),
            node.node_name.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|candidate| app_matches(&self.target, candidate));
        if by_name {
            return true;
        }
        node.pid
            .is_some_and(|pid| is_descendant(pid, &self.matched_pids, linux_parent_pid))
    }

    fn record_matched_pid(&mut self, pid: u32) {
        self.matched_pids.insert(pid);
        // Walk up to the highest ancestor sharing the same executable name so
        // sibling child processes (for example browser tabs / audio workers)
        // are recognized as part of the same app tree.
        if let Some(root) = app_tree_root(pid) {
            self.matched_pids.insert(root);
        }
    }

    fn has_matched_nodes(&self) -> bool {
        self.nodes.values().any(|n| n.matched)
    }

    fn any_matched_process_alive(&self) -> bool {
        self.matched_pids.iter().copied().any(process_alive)
    }

    fn fire_lost(&mut self, reason: String, mainloop: &MainLoopRc) {
        if let Some(cb) = self.on_lost.take() {
            cb(reason);
        }
        mainloop.quit();
    }

    fn reconcile_links(&mut self, core: &CoreRc) {
        let Some(our_node_id) = self.our_node_id else {
            return;
        };
        let mut our_inputs: Vec<PortInfo> = self
            .ports
            .values()
            .filter(|p| p.node_id == our_node_id && !p.is_output)
            .map(|p| p.info.clone())
            .collect();
        our_inputs.sort_by_key(|p| p.id);
        if our_inputs.is_empty() {
            return;
        }

        let mut desired: HashMap<(u32, u32), u32> = HashMap::new();
        for (&node_id, node) in &self.nodes {
            if !node.matched {
                continue;
            }
            let mut outputs: Vec<PortInfo> = self
                .ports
                .values()
                .filter(|p| p.node_id == node_id && p.is_output)
                .map(|p| p.info.clone())
                .collect();
            outputs.sort_by_key(|p| p.id);
            for (out_port, in_port) in match_ports(&outputs, &our_inputs) {
                desired.insert((out_port, in_port), node_id);
            }
        }

        self.links.retain(|pair, _| desired.contains_key(pair));

        for ((out_port, in_port), out_node) in desired {
            if self.links.contains_key(&(out_port, in_port)) {
                continue;
            }
            let out_node_str = out_node.to_string();
            let out_port_str = out_port.to_string();
            let in_node_str = our_node_id.to_string();
            let in_port_str = in_port.to_string();
            let props = properties! {
                "link.output.node" => out_node_str,
                "link.output.port" => out_port_str,
                "link.input.node" => in_node_str,
                "link.input.port" => in_port_str,
                "object.linger" => "false",
            };
            match core.create_object::<Link>("link-factory", &props) {
                Ok(link) => {
                    self.links.insert((out_port, in_port), link);
                }
                Err(error) => {
                    log::warn!(
                        "could not link PipeWire port {out_port} to {in_port}: {error}"
                    );
                }
            }
        }
    }
}

struct ProcessState {
    origin: Instant,
    from: Duration,
    sink: SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
    format: AudioInfoRaw,
    /// `(pw_now_ns, origin_elapsed_ns)` captured on the first valid stream time
    /// so subsequent buffers use `PipeWire`'s monotonic hardware timestamps
    /// without needing `clock_gettime`.
    clock_anchor: Option<(i128, i128)>,
}

#[expect(clippy::too_many_arguments, reason = "internal thread entrypoint")]
fn run_capture(
    target: &str,
    origin: Instant,
    from: Duration,
    sink: SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
    on_lost: Box<dyn FnOnce(String) + Send>,
    receiver: pipewire::channel::Receiver<AppCommand>,
    ready_tx: &SyncSender<Result<(Format, String), String>>,
) {
    pipewire::init();
    let (mainloop, _context, core, registry) = match open_pipewire() {
        Ok(pw) => pw,
        Err(reason) => {
            let _ = ready_tx.send(Err(reason));
            return;
        }
    };

    let state = Rc::new(RefCell::new(GraphState::new(target.to_owned(), on_lost)));
    let (_stream, _stream_listener) = match connect_stream(
        &core,
        &mainloop,
        &state,
        origin,
        from,
        sink,
        dropped,
    ) {
        Ok(pair) => pair,
        Err(reason) => {
            let _ = ready_tx.send(Err(reason));
            return;
        }
    };
    let _registry_listener = attach_registry(&registry, &core, &mainloop, &state);

    let loop_ctrl = mainloop.clone();
    let _ctrl = receiver.attach(mainloop.loop_(), move |cmd| match cmd {
        AppCommand::Stop => loop_ctrl.quit(),
    });

    // Periodically check whether the app exited after its last audio stream
    // closed (for example a browser whose audio node closed a moment before
    // the process exited).
    let state_timer = Rc::clone(&state);
    let loop_timer = mainloop.clone();
    let exit_timer = mainloop.loop_().add_timer(move |_| {
        let mut graph = state_timer.borrow_mut();
        if graph.started && !graph.has_matched_nodes() && !graph.any_matched_process_alive() {
            let label = graph
                .matched_name
                .clone()
                .unwrap_or_else(|| graph.target.clone());
            graph.fire_lost(format!("{label} exited"), &loop_timer);
        }
    });
    exit_timer.update_timer(Some(EXIT_CHECK_INTERVAL), Some(EXIT_CHECK_INTERVAL));

    let Ok(pending) = core.sync(0) else {
        let _ = ready_tx.send(Err("PipeWire sync failed".to_owned()));
        return;
    };
    let _core_listener = attach_core_sync(&core, &mainloop, &state, pending, ready_tx);

    let state_timeout = Rc::clone(&state);
    let loop_timeout = mainloop.clone();
    let ready_timeout = ready_tx.clone();
    let startup_timer = mainloop.loop_().add_timer(move |_| {
        let graph = state_timeout.borrow();
        if !graph.started {
            let _ = ready_timeout.send(Err("timed out waiting for PipeWire".to_owned()));
            loop_timeout.quit();
        }
    });
    startup_timer.update_timer(Some(SYNC_TIMEOUT), None);

    mainloop.run();
}

fn open_pipewire()
-> Result<(MainLoopRc, ContextRc, CoreRc, pipewire::registry::RegistryRc), String> {
    let mainloop = MainLoopRc::new(None).map_err(|e| format!("PipeWire main loop failed: {e}"))?;
    let context =
        ContextRc::new(&mainloop, None).map_err(|e| format!("PipeWire context failed: {e}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|e| format!("PipeWire is not available: {e}"))?;
    let registry = core
        .get_registry_rc()
        .map_err(|e| format!("PipeWire registry failed: {e}"))?;
    Ok((mainloop, context, core, registry))
}

fn connect_stream(
    core: &CoreRc,
    mainloop: &MainLoopRc,
    state: &Rc<RefCell<GraphState>>,
    origin: Instant,
    from: Duration,
    sink: SyncSender<Feed>,
    dropped: Arc<AtomicU64>,
) -> Result<(StreamRc, pipewire::stream::StreamListener<ProcessState>), String> {
    let stream = StreamRc::new(
        core.clone(),
        "monday-app-capture",
        properties! {
            *pipewire::keys::MEDIA_TYPE => "Audio",
            *pipewire::keys::MEDIA_CATEGORY => "Capture",
            *pipewire::keys::MEDIA_ROLE => "Communication",
            *pipewire::keys::APP_NAME => "Monday",
            *pipewire::keys::NODE_NAME => "monday-app-capture",
            *pipewire::keys::NODE_AUTOCONNECT => "false",
            *pipewire::keys::NODE_DONT_RECONNECT => "true",
        },
    )
    .map_err(|e| format!("PipeWire stream failed: {e}"))?;

    let initial_info = default_audio_info();
    let process_state = ProcessState {
        origin,
        from,
        sink,
        dropped,
        format: initial_info,
        clock_anchor: None,
    };

    let state_for_stream = Rc::clone(state);
    let core_for_stream = core.clone();
    let loop_for_stream = mainloop.clone();
    let listener = stream
        .add_local_listener_with_user_data(process_state)
        .param_changed(|_stream, user_data, id, param| {
            let Some(param) = param else {
                return;
            };
            if id != ParamType::Format.as_raw() {
                return;
            }
            let Ok((MediaType::Audio, MediaSubtype::Raw)) = format_utils::parse_format(param)
            else {
                return;
            };
            let _ = user_data.format.parse(param);
        })
        .state_changed(move |stream, _user_data, _old, new| {
            let mut graph = state_for_stream.borrow_mut();
            let id = stream.node_id();
            if id != SPA_ID_INVALID && graph.our_node_id != Some(id) {
                graph.our_node_id = Some(id);
                graph.reconcile_links(&core_for_stream);
            }
            if let StreamState::Error(msg) = new {
                let reason = format!("PipeWire stream error: {msg}");
                if graph.started {
                    graph.fire_lost(reason, &loop_for_stream);
                } else {
                    loop_for_stream.quit();
                }
            }
        })
        .process(process_buffer)
        .register()
        .map_err(|e| format!("PipeWire stream listener failed: {e}"))?;

    let format_obj = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: initial_info.into(),
    };
    let (cursor, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(format_obj))
        .map_err(|_| "could not serialize PipeWire audio format".to_owned())?;
    let format_bytes = cursor.into_inner();
    let format_pod = Pod::from_bytes(&format_bytes)
        .ok_or_else(|| "could not build PipeWire format pod".to_owned())?;
    let mut params = [format_pod];
    stream
        .connect(
            Direction::Input,
            None,
            StreamFlags::MAP_BUFFERS | StreamFlags::DONT_RECONNECT,
            &mut params,
        )
        .map_err(|e| format!("PipeWire stream connect failed: {e}"))?;

    Ok((stream, listener))
}

fn default_audio_info() -> AudioInfoRaw {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(SAMPLE_RATE_HZ);
    info.set_channels(CHANNELS);
    let mut positions = [0u32; SPA_AUDIO_MAX_CHANNELS as usize];
    positions[0] = SPA_AUDIO_CHANNEL_FL;
    positions[1] = SPA_AUDIO_CHANNEL_FR;
    info.set_position(positions);
    info
}

fn process_buffer(stream: &pipewire::stream::Stream, user_data: &mut ProcessState) {
    let channels = user_data.format.channels();
    let rate = user_data.format.rate();
    let (Some(sample_rate_hz), Some(channels_nz)) = (
        NonZeroU32::new(rate),
        u16::try_from(channels).ok().and_then(NonZeroU16::new),
    ) else {
        return;
    };
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let datas = buffer.datas_mut();
    if datas.is_empty() {
        return;
    }
    let data = &mut datas[0];
    let chunk = data.chunk();
    let offset = usize::try_from(chunk.offset()).unwrap_or(0);
    let size = usize::try_from(chunk.size()).unwrap_or(0);
    let Some(bytes) = data.data() else {
        return;
    };
    let end = offset.saturating_add(size).min(bytes.len());
    if end <= offset {
        return;
    }
    let all_samples: Vec<f32> = bytes[offset..end]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| f32::from_ne_bytes(b))
        .collect();
    let ch = usize::from(channels_nz.get());
    let frames = all_samples.len() / ch;
    if frames == 0 {
        return;
    }

    let elapsed_ns = i128::try_from(user_data.origin.elapsed().as_nanos()).unwrap_or(0);
    let from_ns = i128::try_from(user_data.from.as_nanos()).unwrap_or(0);
    let capture_ns = match stream.time() {
        Ok(t) if t.now() > 0 && t.rate().denom != 0 => {
            let pw_now = i128::from(t.now());
            let delay_ns = (i128::from(t.delay()) * 1_000_000_000
                / i128::from(t.rate().denom))
            .max(0);
            let (anchor_pw, anchor_elapsed) = *user_data
                .clock_anchor
                .get_or_insert((pw_now, elapsed_ns));
            anchor_elapsed + (pw_now - anchor_pw) - delay_ns
        }
        _ => {
            let buf_ns = i128::try_from(frames).unwrap_or(0) * 1_000_000_000
                / i128::from(sample_rate_hz.get());
            elapsed_ns - buf_ns
        }
    };

    let mut offset_from_start = capture_ns - from_ns;
    let rate_i128 = i128::from(sample_rate_hz.get());
    let skip = if offset_from_start < 0 {
        usize::try_from((-offset_from_start * rate_i128 + 999_999_999) / 1_000_000_000)
            .unwrap_or(frames)
            .min(frames)
    } else {
        0
    };
    if skip == frames {
        return;
    }
    offset_from_start += i128::try_from(skip).unwrap_or(0) * 1_000_000_000 / rate_i128;
    let at = user_data.from
        + Duration::from_nanos(u64::try_from(offset_from_start.max(0)).unwrap_or(0));
    let samples = if skip == 0 {
        all_samples[..frames * ch].to_vec()
    } else {
        all_samples[skip * ch..frames * ch].to_vec()
    };

    let buf = Buffer {
        source: Source::System,
        at,
        sample_rate_hz,
        channels: channels_nz,
        samples,
    };
    match user_data.sink.try_send(Feed::Audio(buf)) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(_)) => {
            user_data.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn attach_registry(
    registry: &pipewire::registry::RegistryRc,
    core: &CoreRc,
    mainloop: &MainLoopRc,
    state: &Rc<RefCell<GraphState>>,
) -> pipewire::registry::Listener {
    let state_global = Rc::clone(state);
    let state_remove = Rc::clone(state);
    let core_global = core.clone();
    let loop_remove = mainloop.clone();
    registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props else {
                return;
            };
            let mut graph = state_global.borrow_mut();
            if global.type_ == ObjectType::Node {
                if props.get("media.class") != Some("Stream/Output/Audio") {
                    return;
                }
                let mut node = AppNode {
                    app_name: props.get("application.name").map(str::to_owned),
                    binary: props.get("application.process.binary").map(str::to_owned),
                    node_name: props.get("node.name").map(str::to_owned),
                    pid: props
                        .get("application.process.id")
                        .and_then(|s| s.parse::<u32>().ok()),
                    matched: false,
                };
                if graph.matches_node(&node) {
                    node.matched = true;
                    if let Some(pid) = node.pid {
                        graph.record_matched_pid(pid);
                    }
                    if graph.matched_name.is_none() {
                        graph.matched_name = node
                            .app_name
                            .clone()
                            .or_else(|| node.node_name.clone())
                            .or_else(|| node.binary.clone());
                    }
                }
                let matched = node.matched;
                graph.nodes.insert(global.id, node);
                if matched {
                    graph.reconcile_links(&core_global);
                }
            } else if global.type_ == ObjectType::Port {
                let Some(node_id) = props
                    .get("node.id")
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    return;
                };
                let is_output = props.get("port.direction") == Some("out");
                let channel = props
                    .get("audio.channel")
                    .or_else(|| props.get("port.alias"))
                    .map(str::to_owned);
                graph.ports.insert(
                    global.id,
                    TrackedPort {
                        node_id,
                        is_output,
                        info: PortInfo {
                            id: global.id,
                            channel,
                        },
                    },
                );
                let relevant = graph.our_node_id == Some(node_id)
                    || graph.nodes.get(&node_id).is_some_and(|n| n.matched);
                if relevant {
                    graph.reconcile_links(&core_global);
                }
            }
        })
        .global_remove(move |id| {
            let mut graph = state_remove.borrow_mut();
            graph.ports.remove(&id);
            graph.links.retain(|&(out_p, in_p), _| out_p != id && in_p != id);
            if let Some(removed) = graph.nodes.remove(&id)
                && removed.matched
                && graph.started
                && !graph.has_matched_nodes()
                && !graph.any_matched_process_alive()
            {
                let label = graph
                    .matched_name
                    .clone()
                    .unwrap_or_else(|| graph.target.clone());
                graph.fire_lost(format!("{label} exited"), &loop_remove);
            }
        })
        .register()
}

fn attach_core_sync(
    core: &CoreRc,
    mainloop: &MainLoopRc,
    state: &Rc<RefCell<GraphState>>,
    pending: pipewire::spa::utils::result::AsyncSeq,
    ready_tx: &SyncSender<Result<(Format, String), String>>,
) -> pipewire::core::Listener {
    let state_sync = Rc::clone(state);
    let core_sync = core.clone();
    let loop_sync = mainloop.clone();
    let loop_err = mainloop.clone();
    let state_err = Rc::clone(state);
    let ready_done = ready_tx.clone();
    let ready_err = ready_tx.clone();
    core.add_listener_local()
        .done(move |id, seq| {
            if id != PW_ID_CORE || seq != pending {
                return;
            }
            let mut graph = state_sync.borrow_mut();
            if graph.started {
                return;
            }
            if !graph.has_matched_nodes() {
                let target = graph.target.clone();
                let _ = ready_done.send(Err(format!("{target} is not playing audio")));
                loop_sync.quit();
                return;
            }
            graph.started = true;
            graph.reconcile_links(&core_sync);
            let matched = graph
                .matched_name
                .clone()
                .unwrap_or_else(|| graph.target.clone());
            let format = Format {
                sample_rate_hz: NonZeroU32::new(SAMPLE_RATE_HZ).unwrap(),
                channels: NonZeroU16::new(2).unwrap(),
            };
            let _ = ready_done.send(Ok((format, matched)));
        })
        .error(move |_id, _seq, _res, msg| {
            let mut graph = state_err.borrow_mut();
            if graph.started {
                graph.fire_lost(format!("PipeWire error: {msg}"), &loop_err);
            } else {
                let _ = ready_err.send(Err(format!("PipeWire error: {msg}")));
                loop_err.quit();
            }
        })
        .register()
}

/// Converts `PipeWire` node properties into an [`AudioApp`], excluding Monday's
/// own process and unnamed nodes.
fn node_to_audio_app(
    app_name: Option<&str>,
    binary: Option<&str>,
    node_name: Option<&str>,
    pid: Option<u32>,
    self_pid: u32,
) -> Option<AudioApp> {
    fn clean(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    if pid == Some(self_pid) {
        return None;
    }
    let name = clean(app_name).or_else(|| clean(node_name)).or_else(|| clean(binary))?;
    let id = clean(app_name).or_else(|| clean(binary)).or_else(|| clean(node_name))?;
    Some(AudioApp {
        id: id.to_owned(),
        name: name.to_owned(),
    })
}

fn linux_parent_pid(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_ppid_from_status(&status)
}

fn parse_ppid_from_status(status: &str) -> Option<u32> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

fn process_comm(pid: u32) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

/// Walks up the parent chain while ancestors share the same executable name,
/// so a browser audio worker resolves to the main browser process.
fn app_tree_root(pid: u32) -> Option<u32> {
    let comm = process_comm(pid)?;
    let mut root = pid;
    let mut visited = HashSet::from([pid]);
    for _ in 0..32 {
        let Some(parent) = linux_parent_pid(root) else {
            break;
        };
        if parent <= 1 || !visited.insert(parent) {
            break;
        }
        if process_comm(parent).as_deref() == Some(comm.as_str()) {
            root = parent;
        } else {
            break;
        }
    }
    Some(root)
}

fn process_alive(pid: u32) -> bool {
    fs::metadata(format!("/proc/{pid}")).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_to_audio_app_skips_self_and_picks_display_name() {
        assert_eq!(
            node_to_audio_app(Some("Monday"), Some("monday"), Some("monday"), Some(42), 42),
            None
        );
        assert_eq!(
            node_to_audio_app(Some("Firefox"), Some("firefox"), Some("Firefox"), Some(99), 42),
            Some(AudioApp {
                id: "Firefox".into(),
                name: "Firefox".into(),
            })
        );
        assert_eq!(
            node_to_audio_app(None, Some("vlc"), None, Some(99), 42),
            Some(AudioApp {
                id: "vlc".into(),
                name: "vlc".into(),
            })
        );
    }

    #[test]
    fn parse_ppid_reads_proc_status_field() {
        let sample = "Name:\tfirefox\nState:\tS (sleeping)\nPid:\t1234\nPPid:\t567\n";
        assert_eq!(parse_ppid_from_status(sample), Some(567));
        assert_eq!(parse_ppid_from_status("Name:\tinit\n"), None);
    }
}
