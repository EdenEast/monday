//! The settings window (ARCHITECTURE D17): audio devices, the recording
//! shortcut and, on Windows, the graphics card.
//!
//! The window only shows [`AppState::settings`] and sends a changed copy to
//! the shell as [`Input::Settings`]; the shell applies, saves and reports
//! back through the state, like every other window action.

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use monday_core::capture::cpal;
use monday_core::{Compute, GPU_SUPPORTED};

use crate::Input;
use crate::settings::{self, DEFAULT_HOTKEY, Held, Settings, SettingsChange};
use crate::state::AppState;
use crate::theme::Palette;

pub struct SettingsView {
    state: Entity<AppState>,
    inputs: UnboundedSender<Input>,
    /// Listed when the window opens and on "Refresh".
    devices: Result<cpal::Devices, String>,
    /// Takes the key press while recording a shortcut.
    focus: FocusHandle,
    /// Why the last key press could not be a shortcut.
    shortcut_problem: Option<String>,
    _subscriptions: [Subscription; 3],
}

/// Which device setting a list edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mic,
    Output,
}

impl SettingsView {
    pub fn new(
        state: Entity<AppState>,
        inputs: UnboundedSender<Input>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        // Stop recording a shortcut when the window goes to the background
        // or closes, so the old shortcut works again.
        let deactivate = cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                view.capture_shortcut(false, cx);
            }
        });
        let release = cx.on_release(|view, cx| {
            view.state.update(cx, |state, cx| {
                state.capturing_shortcut = false;
                cx.notify();
            });
        });
        Self {
            state,
            inputs,
            devices: list_devices(),
            focus: cx.focus_handle(),
            shortcut_problem: None,
            _subscriptions: [observe, deactivate, release],
        }
    }

    fn change(&self, change: SettingsChange) {
        let _ = self.inputs.unbounded_send(Input::Settings(change));
    }

    fn capture_shortcut(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shortcut_problem = None;
        self.state.update(cx, |state, cx| {
            if state.capturing_shortcut != on {
                state.capturing_shortcut = on;
                cx.notify();
            }
        });
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).capturing_shortcut {
            return;
        }
        cx.stop_propagation();
        let keystroke = &event.keystroke;
        let mods = keystroke.modifiers;
        if keystroke.key == "escape" && !mods.modified() {
            self.capture_shortcut(false, cx);
            return;
        }
        if matches!(
            keystroke.key.as_str(),
            "control" | "alt" | "shift" | "platform" | "function"
        ) {
            // Still choosing the modifiers.
            return;
        }
        let held = Held {
            control: mods.control,
            alt: mods.alt,
            shift: mods.shift,
            platform: mods.platform,
        };
        match settings::shortcut(held, &keystroke.key) {
            Ok(hotkey) => {
                self.change(SettingsChange::Hotkey(hotkey));
                self.capture_shortcut(false, cx);
            }
            Err(problem) => {
                self.shortcut_problem = Some(problem);
                cx.notify();
            }
        }
    }

    /// A list of devices to pick from, with "System default" first. A
    /// chosen device that is not connected stays in the list, marked.
    fn device_list(&self, kind: Kind, settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let (chosen, names) = match (&self.devices, kind) {
            (Ok(devices), Kind::Mic) => (&settings.mic, devices.inputs.as_slice()),
            (Ok(devices), Kind::Output) => (&settings.output, devices.outputs.as_slice()),
            (Err(error), _) => {
                return palette
                    .muted_text(format!("Could not list devices: {error}"))
                    .into_any_element();
            }
        };
        let mut options: Vec<(Option<String>, String)> = vec![(None, "System default".into())];
        options.extend(names.iter().map(|n| (Some(n.clone()), n.clone())));
        if let Some(missing) = chosen.as_ref().filter(|c| !names.contains(c)) {
            options.push((Some(missing.clone()), format!("{missing} (not connected)")));
        }
        let rows: Vec<AnyElement> = options
            .into_iter()
            .enumerate()
            .map(|(n, (value, label))| {
                let selected = *chosen == value;
                div()
                    .id(SharedString::from(format!("{kind:?}-{n}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .when(selected, |d| d.bg(palette.selected))
                    .hover(|style| style.bg(palette.button_hover))
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(14.))
                            .text_color(if selected {
                                palette.accent
                            } else {
                                palette.muted
                            })
                            .child(if selected { "●" } else { "○" }),
                    )
                    .child(div().flex_1().min_w(px(0.)).truncate().child(label))
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                        view.change(match kind {
                            Kind::Mic => SettingsChange::Mic(value.clone()),
                            Kind::Output => SettingsChange::Output(value.clone()),
                        });
                    }))
                    .into_any_element()
            })
            .collect();
        div().flex().flex_col().children(rows).into_any_element()
    }

    /// "Processor" or "Graphics card", as two choices like the device lists.
    fn compute(settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let rows: Vec<AnyElement> = [
            (Compute::Cpu, "Processor (CPU)"),
            (Compute::Gpu, "Graphics card (GPU)"),
        ]
        .into_iter()
        .map(|(compute, label)| {
            let selected = settings.compute() == compute;
            div()
                .id(SharedString::from(format!("compute-{compute:?}")))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded_md()
                .when(selected, |d| d.bg(palette.selected))
                .hover(|style| style.bg(palette.button_hover))
                .cursor_pointer()
                .child(
                    div()
                        .w(px(14.))
                        .text_color(if selected {
                            palette.accent
                        } else {
                            palette.muted
                        })
                        .child(if selected { "●" } else { "○" }),
                )
                .child(label)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                    view.change(SettingsChange::Compute(compute));
                }))
                .into_any_element()
        })
        .collect();
        // Checked only once the GPU is chosen; the result is cached.
        let problem = (settings.compute() == Compute::Gpu)
            .then(monday_core::gpu_ready)
            .and_then(Result::err);
        div()
            .flex()
            .flex_col()
            .children(rows)
            .when_some(problem, |d, problem| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(palette.amber)
                        .child(format!("The CPU will be used: {problem}")),
                )
            })
            .into_any_element()
    }

    fn shortcut(&self, state: &AppState, cx: &Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let capturing = state.capturing_shortcut;
        let current = state.settings.hotkey.clone();
        let shown: AnyElement = if capturing {
            div()
                .text_color(palette.amber)
                .child("Press the new shortcut… (Esc to cancel)")
                .into_any_element()
        } else {
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(palette.panel)
                .border_1()
                .border_color(palette.line)
                .child(current.clone())
                .into_any_element()
        };
        let change: AnyElement = if capturing {
            palette
                .button(
                    "cancel-shortcut",
                    "Cancel",
                    cx.listener(|view, _: &ClickEvent, _, cx| view.capture_shortcut(false, cx)),
                )
                .into_any_element()
        } else {
            palette
                .button(
                    "change-shortcut",
                    "Change",
                    cx.listener(|view, _: &ClickEvent, window, cx| {
                        window.focus(&view.focus, cx);
                        view.capture_shortcut(true, cx);
                    }),
                )
                .into_any_element()
        };
        let problem = self
            .shortcut_problem
            .clone()
            .or_else(|| state.hotkey_error.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(shown)
                    .child(div().flex_1())
                    .child(change)
                    .when(!capturing && current != DEFAULT_HOTKEY, |d| {
                        d.child(palette.button(
                            "default-shortcut",
                            format!("Use {DEFAULT_HOTKEY}"),
                            cx.listener(|view, _: &ClickEvent, _, _| {
                                view.change(SettingsChange::Hotkey(DEFAULT_HOTKEY.to_owned()));
                            }),
                        ))
                    }),
            )
            .when_some(problem, |d, problem| {
                d.child(div().text_sm().text_color(palette.amber).child(problem))
            })
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let state = self.state.read(cx);
        let settings = state.settings.clone();
        let recording = state.is_recording();
        let shortcut = if settings::OWN_SHORTCUT {
            self.shortcut(state, cx).into_any_element()
        } else {
            compositor_shortcut(palette).into_any_element()
        };
        div()
            .id("settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .bg(palette.bg)
            .text_color(palette.text)
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Settings"),
            )
            .child(palette.card().flex_none().p_4().child(section(
                palette,
                "Recording shortcut",
                "Starts and stops recording from any app.",
                shortcut,
            )))
            .child(
                palette
                    .card()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_4()
                    .p_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Audio devices"),
                            )
                            .child(palette.button(
                                "refresh-devices",
                                "Refresh devices",
                                cx.listener(|view, _: &ClickEvent, _, cx| {
                                    view.devices = list_devices();
                                    cx.notify();
                                }),
                            )),
                    )
                    .when(recording, |d| {
                        d.child(palette.muted_text("Device changes apply to the next recording."))
                    })
                    .child(section(
                        palette,
                        "Microphone",
                        "Recorded as \"Me\".",
                        self.device_list(Kind::Mic, &settings, cx),
                    ))
                    .child(section(
                        palette,
                        "Output",
                        "Monday records what plays here, and plays meeting audio here.",
                        self.device_list(Kind::Output, &settings, cx),
                    )),
            )
            .when(GPU_SUPPORTED, |d| {
                d.child(palette.card().flex_none().p_4().child(section(
                    palette,
                    "Speech processing",
                    "Where transcription and speaker separation run. The graphics card                      frees up the processor but is rarely faster. Applies to the next                      recording.",
                    Self::compute(&settings, cx),
                )))
            })
    }
}

fn list_devices() -> Result<cpal::Devices, String> {
    cpal::devices().map_err(|error| error.to_string())
}

/// Linux: the compositor owns global shortcuts, so the window explains how
/// to bind one instead of recording it (`settings::OWN_SHORTCUT`).
fn compositor_shortcut(palette: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(palette.muted_text(
            "On Wayland, configure the recording shortcut in your desktop environment. \
             Add a custom shortcut that runs this command:",
        ))
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(palette.panel)
                .border_1()
                .border_color(palette.line)
                .child(settings::TOGGLE_COMMAND),
        )
        .child(palette.muted_text(
            "Choose any key combination, such as Ctrl+Alt+R. Monday must be running. \
             Use the full path to monday-desktop if your desktop cannot find it.",
        ))
}

fn section(
    palette: &Palette,
    title: &'static str,
    hint: &'static str,
    body: AnyElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(palette.muted_text(hint)),
        )
        .child(body)
}
