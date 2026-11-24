//! The settings window (ARCHITECTURE D17): audio devices, the recording and
//! pause shortcuts, who writes meeting notes, the export folder and, on
//! Windows, the graphics card.
//!
//! The window only shows [`AppState::settings`] and sends a changed copy to
//! the shell as [`Input::Settings`]; the shell applies, saves and reports
//! back through the state, like every other window action.

use std::fs;
use std::path::{Path, PathBuf};

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, KeyDownEvent,
    PathPromptOptions, SharedString, Subscription, Window, div, prelude::*, px,
};
use monday_core::capture::cpal;
use monday_core::notes::{self, ollama};
use monday_core::{Compute, GPU_SUPPORTED};

use crate::Input;
use crate::settings::{self, Held, NotesChoice, Settings, SettingsChange, Shortcut};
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
    /// The models Ollama has, listed when the window opens, when Ollama is
    /// chosen and on "Refresh". `None` while listing.
    ollama_models: Option<Result<Vec<String>, String>>,
    /// The user's prompt for notes, `notes-prompt.md` in the data folder.
    prompt_path: PathBuf,
    /// Whether that file holds a prompt. Checked when the window opens and
    /// each time it comes back to the front, as the file is edited outside.
    custom_prompt: bool,
    /// Why the prompt could not be opened or reset.
    prompt_problem: Option<String>,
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
        prompt_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        // Stop recording a shortcut when the window goes to the background
        // or closes, so the old shortcut works again. Coming back, the user
        // may have edited their prompt.
        let deactivate = cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.custom_prompt = has_prompt(&view.prompt_path);
                cx.notify();
            } else {
                view.capture_shortcut(None, cx);
            }
        });
        let release = cx.on_release(|view, cx| {
            view.state.update(cx, |state, cx| {
                state.capturing_shortcut = None;
                cx.notify();
            });
        });
        let mut view = Self {
            state,
            inputs,
            devices: list_devices(),
            focus: cx.focus_handle(),
            shortcut_problem: None,
            ollama_models: None,
            custom_prompt: has_prompt(&prompt_path),
            prompt_path,
            prompt_problem: None,
            _subscriptions: [observe, deactivate, release],
        };
        view.list_ollama_models(cx);
        view
    }

    fn change(&self, change: SettingsChange) {
        let _ = self.inputs.unbounded_send(Input::Settings(change));
    }

    /// Asks Ollama for its models off the UI thread.
    fn list_ollama_models(&mut self, cx: &mut Context<Self>) {
        self.ollama_models = None;
        let url = self.state.read(cx).settings.ollama_url.clone();
        cx.spawn(async move |view, cx| {
            let models = cx
                .background_executor()
                .spawn(async move { ollama::models(&url).map_err(|error| error.to_string()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.ollama_models = Some(models);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Who writes meeting notes, and what that means for the transcript
    /// (D4): Ollama keeps it on the device and may write notes without
    /// asking; the others send it away, only when asked. Then the prompt.
    fn notes(&self, settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let choices: Vec<AnyElement> = [
            (NotesChoice::Off, "Off"),
            (NotesChoice::Ollama, "Ollama, on this device"),
            (NotesChoice::Claude, "Claude, with your subscription"),
            (NotesChoice::Codex, "Codex, with your subscription"),
        ]
        .into_iter()
        .map(|(choice, label)| {
            choice_row(
                palette,
                format!("notes-{choice:?}"),
                label.to_owned(),
                settings.notes == choice,
            )
            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                view.change(SettingsChange::Notes(choice));
                if choice == NotesChoice::Ollama {
                    view.list_ollama_models(cx);
                }
            }))
            .into_any_element()
        })
        .collect();
        let detail: AnyElement = match settings.notes {
            NotesChoice::Off => palette
                .muted_text("Meetings get no notes.")
                .into_any_element(),
            NotesChoice::Ollama => self.ollama(settings, cx),
            NotesChoice::Claude | NotesChoice::Codex => {
                let (name, company, command) = if settings.notes == NotesChoice::Claude {
                    ("Claude", "Anthropic", "claude")
                } else {
                    ("Codex", "OpenAI", "codex")
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().text_color(palette.amber).child(format!(
                        "The transcript is sent to {company} each time you click \
                         \"Send to {name}\" on a meeting. Nothing is sent without that click."
                    )))
                    .child(palette.muted_text(format!(
                        "Monday runs the {command} command, so it must be installed and \
                         signed in. Notes count against your subscription."
                    )))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().flex_col().children(choices))
            .child(detail)
            .when(settings.notes != NotesChoice::Off, |d| {
                d.child(self.prompt(cx))
            })
            .into_any_element()
    }

    /// The prompt notes are written with: the default, or the user's own
    /// file, edited in their text editor.
    fn prompt(&self, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let which = if self.custom_prompt {
            "Notes use your prompt in notes-prompt.md."
        } else {
            "Notes use the default prompt."
        };
        let names: Vec<&str> = notes::PLACEHOLDERS.iter().map(|(name, _)| *name).collect();
        let placeholders = format!(
            "A prompt can use {}. Without {{{{TRANSCRIPT}}}}, the transcript goes at the end. \
             Notes always have a summary, decisions and actions, each linked to the transcript.",
            names.join(", ")
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Prompt"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(self.custom_prompt, |d| {
                                d.child(palette.button(
                                    "default-prompt",
                                    "Use the default",
                                    cx.listener(|view, _: &ClickEvent, _, cx| {
                                        view.reset_prompt(cx);
                                    }),
                                ))
                            })
                            .child(palette.button(
                                "edit-prompt",
                                "Edit prompt",
                                cx.listener(|view, _: &ClickEvent, _, cx| view.edit_prompt(cx)),
                            )),
                    ),
            )
            .child(palette.muted_text(which))
            .child(palette.muted_text(placeholders))
            .when_some(self.prompt_problem.clone(), |d, problem| {
                d.child(div().text_sm().text_color(palette.amber).child(problem))
            })
            .into_any_element()
    }

    /// Opens the prompt in the user's editor, first writing the default
    /// there to start from.
    fn edit_prompt(&mut self, cx: &mut Context<Self>) {
        self.prompt_problem = None;
        if !has_prompt(&self.prompt_path)
            && let Err(error) = fs::write(&self.prompt_path, notes::DEFAULT_PROMPT)
        {
            self.prompt_problem = Some(format!("Could not write the prompt: {error}"));
            cx.notify();
            return;
        }
        self.custom_prompt = true;
        cx.open_with_system(&self.prompt_path);
        cx.notify();
    }

    /// Goes back to the default prompt. The user's file is kept beside it
    /// as `notes-prompt.old.md`, replacing an older one.
    fn reset_prompt(&mut self, cx: &mut Context<Self>) {
        let old = self.prompt_path.with_extension("old.md");
        self.prompt_problem = fs::rename(&self.prompt_path, &old)
            .err()
            .map(|error| format!("Could not reset the prompt: {error}"));
        self.custom_prompt = has_prompt(&self.prompt_path);
        cx.notify();
    }

    /// Ollama's models to choose from, and what Ollama does with the
    /// transcript.
    fn ollama(&self, settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let local = settings
            .notes_provider()
            .is_none_or(|provider| provider.stays_on_device());
        let when: AnyElement = if local {
            let rows: Vec<AnyElement> = [
                (false, "When I click \"Write notes\""),
                (true, "As soon as a meeting is ready"),
            ]
            .into_iter()
            .map(|(automatic, label)| {
                choice_row(
                    palette,
                    format!("auto-notes-{automatic}"),
                    label.to_owned(),
                    settings.auto_notes == automatic,
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                    view.change(SettingsChange::AutoNotes(automatic));
                }))
                .into_any_element()
            })
            .collect();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(palette.muted_text(
                    "The transcript stays on this device. Notes for a long meeting can keep \
                     the computer busy for several minutes.",
                ))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Write notes"))
                .child(div().flex().flex_col().children(rows))
                .into_any_element()
        } else {
            palette
                .muted_text(
                    "This Ollama runs on another computer, so notes are written only when you ask.",
                )
                .into_any_element()
        };
        let models: AnyElement = match &self.ollama_models {
            None => palette
                .muted_text("Asking Ollama for its models…")
                .into_any_element(),
            Some(Err(error)) => div()
                .text_sm()
                .text_color(palette.amber)
                .child(error.clone())
                .into_any_element(),
            Some(Ok(names)) if names.is_empty() => div()
                .text_sm()
                .text_color(palette.amber)
                .child("Ollama has no models yet. Install one with \"ollama pull\", then refresh.")
                .into_any_element(),
            Some(Ok(names)) => {
                let rows: Vec<AnyElement> = names
                    .iter()
                    .enumerate()
                    .map(|(n, name)| {
                        let chosen = settings.ollama_model.as_ref() == Some(name);
                        let name = name.clone();
                        choice_row(palette, format!("ollama-{n}"), name.clone(), chosen)
                            .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                                view.change(SettingsChange::OllamaModel(name.clone()));
                            }))
                            .into_any_element()
                    })
                    .collect();
                div().flex().flex_col().children(rows).into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(when)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Model"))
                    .child(palette.button(
                        "refresh-ollama",
                        "Refresh models",
                        cx.listener(|view, _: &ClickEvent, _, cx| view.list_ollama_models(cx)),
                    )),
            )
            .when(settings.ollama_model.is_none(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(palette.amber)
                        .child("Choose a model. Until then, no notes are written."),
                )
            })
            .child(models)
            .into_any_element()
    }

    /// Starts (`Some`) or stops (`None`) waiting for new keys.
    fn capture_shortcut(&mut self, which: Option<Shortcut>, cx: &mut Context<Self>) {
        self.shortcut_problem = None;
        self.state.update(cx, |state, cx| {
            if state.capturing_shortcut != which {
                state.capturing_shortcut = which;
                cx.notify();
            }
        });
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(which) = self.state.read(cx).capturing_shortcut else {
            return;
        };
        cx.stop_propagation();
        let keystroke = &event.keystroke;
        let mods = keystroke.modifiers;
        if keystroke.key == "escape" && !mods.modified() {
            self.capture_shortcut(None, cx);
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
                self.change(SettingsChange::Hotkey(which, hotkey));
                self.capture_shortcut(None, cx);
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

    /// The folder each ready meeting is saved into as Markdown, with
    /// buttons to choose one or turn it off.
    fn export_folder(&self, settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let inputs = self.inputs.clone();
        let choose = palette.button("choose-export", "Choose folder…", move |_, _, cx| {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Save meetings here".into()),
            });
            let inputs = inputs.clone();
            cx.spawn(async move |_| {
                let Ok(Ok(Some(paths))) = picked.await else {
                    return;
                };
                if let Some(folder) = paths.into_iter().next() {
                    let change = SettingsChange::ExportFolder(Some(folder));
                    let _ = inputs.unbounded_send(Input::Settings(change));
                }
            })
            .detach();
        });
        let current = settings
            .export_folder
            .as_ref()
            .map_or_else(|| "Off".to_owned(), |folder| folder.display().to_string());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().truncate().child(current))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(choose)
                    .when(settings.export_folder.is_some(), |d| {
                        d.child(palette.button(
                            "export-off",
                            "Turn off",
                            cx.listener(|view, _: &ClickEvent, _, _| {
                                view.change(SettingsChange::ExportFolder(None));
                            }),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn shortcut(&self, which: Shortcut, state: &AppState, cx: &Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let capturing = state.capturing_shortcut == Some(which);
        let current = state.settings.hotkey(which).to_owned();
        let default = which.default_keys();
        let id = |name: &str| SharedString::from(format!("{name}-{which:?}"));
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
                    id("cancel-shortcut"),
                    "Cancel",
                    cx.listener(|view, _: &ClickEvent, _, cx| view.capture_shortcut(None, cx)),
                )
                .into_any_element()
        } else {
            palette
                .button(
                    id("change-shortcut"),
                    "Change",
                    cx.listener(move |view, _: &ClickEvent, window, cx| {
                        window.focus(&view.focus, cx);
                        view.capture_shortcut(Some(which), cx);
                    }),
                )
                .into_any_element()
        };
        let problem = self
            .shortcut_problem
            .clone()
            .filter(|_| capturing)
            .or_else(|| state.hotkey_errors.get(which).clone());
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
                    .when(!capturing && current != default, |d| {
                        d.child(palette.button(
                            id("default-shortcut"),
                            format!("Use {default}"),
                            cx.listener(move |view, _: &ClickEvent, _, _| {
                                view.change(SettingsChange::Hotkey(which, default.to_owned()));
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
    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let state = self.state.read(cx);
        let settings = state.settings.clone();
        let recording = state.is_recording();
        let shortcut = |which: Shortcut| {
            if settings::OWN_SHORTCUT {
                self.shortcut(which, state, cx).into_any_element()
            } else {
                compositor_shortcut(which, palette).into_any_element()
            }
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
            .child(
                palette
                    .card()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_4()
                    .p_4()
                    .child(section(
                        palette,
                        "Recording shortcut",
                        "Starts and stops recording from any app.",
                        shortcut(Shortcut::Record),
                    ))
                    .child(section(
                        palette,
                        "Pause shortcut",
                        "Pauses and resumes a recording. Nothing is recorded while paused.",
                        shortcut(Shortcut::Pause),
                    )),
            )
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
            .child(palette.card().flex_none().p_4().child(section(
                palette,
                "Meeting notes",
                "Who writes a summary, decisions and action items from each transcript.",
                self.notes(&settings, cx),
            )))
            .child(palette.card().flex_none().p_4().child(section(
                palette,
                "Save meetings as Markdown",
                "When a meeting is ready, Monday saves it as a Markdown file in this folder, \
                 such as an Obsidian vault.",
                self.export_folder(&settings, cx),
            )))
            .when(GPU_SUPPORTED, |d| {
                d.child(palette.card().flex_none().p_4().child(section(
                    palette,
                    "Speech processing",
                    "Where transcription and speaker separation run. The graphics card \
                     frees up the processor but is rarely faster. Applies to the next \
                     recording.",
                    Self::compute(&settings, cx),
                )))
            })
    }
}

/// One choice in a list: a filled dot when chosen, then its label.
fn choice_row(
    palette: &Palette,
    id: String,
    label: String,
    chosen: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .when(chosen, |d| d.bg(palette.selected))
        .hover(|style| style.bg(palette.button_hover))
        .cursor_pointer()
        .child(
            div()
                .w(px(14.))
                .text_color(if chosen {
                    palette.accent
                } else {
                    palette.muted
                })
                .child(if chosen { "●" } else { "○" }),
        )
        .child(div().flex_1().min_w(px(0.)).truncate().child(label))
}

/// Whether the user's prompt file holds anything. A blank one means the
/// default, as when notes are written.
fn has_prompt(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| !text.trim().is_empty())
}

fn list_devices() -> Result<cpal::Devices, String> {
    cpal::devices().map_err(|error| error.to_string())
}

/// Linux: the compositor owns global shortcuts, so the window explains how
/// to bind one instead of recording it (`settings::OWN_SHORTCUT`).
fn compositor_shortcut(which: Shortcut, palette: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(palette.muted_text(format!(
            "On Wayland, configure the {} in your desktop environment. \
             Add a custom shortcut that runs this command:",
            which.name()
        )))
        .child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(palette.panel)
                .border_1()
                .border_color(palette.line)
                .child(which.command()),
        )
        .child(palette.muted_text(format!(
            "Choose any key combination, such as {}. Monday must be running. \
             Use the full path to monday-desktop if your desktop cannot find it.",
            which.default_keys()
        )))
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
