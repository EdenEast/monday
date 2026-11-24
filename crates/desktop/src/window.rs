//! The on-demand window: recording controls, the live transcript, processing
//! progress, the model download and problems, beside the meeting browser
//! ([`crate::browse`]).
//!
//! Closing it changes nothing in the engine; a recording keeps going.

use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Hsla,
    KeyBinding, PathPromptOptions, Role, ScrollHandle, Subscription, Task, Toggled, Window,
    actions, div, prelude::*, px,
};
use monday_core::Command;
use monday_core::meeting::{Pause, Segment, Voice};
use monday_core::transcript::{self, Row};

use crate::Input;
use crate::browse::Browse;
use crate::settings::{self, SettingsChange, Shortcut, ThemeMode};
use crate::state::{AppState, ModelState, clock};

use crate::theme::{ButtonTone, Palette};

const KEY_CONTEXT: &str = "MondayMain";
actions!(monday_main, [FocusNext, FocusPrevious]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(KEY_CONTEXT)),
    ]);
}

pub struct MainView {
    pub(crate) state: Entity<AppState>,
    commands: UnboundedSender<Input>,
    pub(crate) browse: Browse,
    live_scroll: ScrollHandle,
    focus: FocusHandle,
    _observe: Subscription,
    /// Re-renders every second while recording or playing, so the clock
    /// moves and a finished segment's button resets.
    _ticker: Task<()>,
}

impl MainView {
    pub fn new(
        state: Entity<AppState>,
        commands: UnboundedSender<Input>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let live_scroll = ScrollHandle::new();
        let scroll = live_scroll.clone();
        let observe = cx.observe(&state, move |_, _, cx| {
            // Follow the live transcript as lines arrive.
            scroll.scroll_to_bottom();
            cx.notify();
        });
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let recording = this.update(cx, |view, cx| {
                    // Also notice when a played segment has finished.
                    let playing = view.browse.playing.as_ref();
                    if view.state.read(cx).is_recording() || playing.is_some() {
                        if playing.is_some_and(|(_, p)| p.is_finished()) {
                            view.browse.playing = None;
                        }
                        cx.notify();
                    }
                });
                if recording.is_err() {
                    break;
                }
            }
        });
        Self {
            browse: Browse::new(cx),
            state,
            commands,
            live_scroll,
            focus,
            _observe: observe,
            _ticker: ticker,
        }
    }

    pub(crate) fn send(
        &self,
        command: Command,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        let commands = self.commands.clone();
        move |_, _, _| {
            let _ = commands.unbounded_send(Input::Command(command.clone()));
        }
    }

    pub(crate) fn command(&self, command: Command) {
        let _ = self.commands.unbounded_send(Input::Command(command));
    }

    /// A click handler that opens the settings window.
    pub(crate) fn open_settings(
        &self,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        let inputs = self.commands.clone();
        move |_, _, _| {
            let _ = inputs.unbounded_send(Input::OpenSettings);
        }
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    fn header(&self, state: &AppState, palette: &Palette) -> impl IntoElement {
        // While recording, the chip shows the pause shortcut and says so.
        let (which, action) = match (state.is_recording(), state.is_paused()) {
            (false, _) => (Shortcut::Record, ""),
            (true, false) => (Shortcut::Pause, "Pause · "),
            (true, true) => (Shortcut::Pause, "Resume · "),
        };
        let shortcut = if !settings::OWN_SHORTCUT {
            String::new()
        } else if state.hotkey_errors.get(which).is_some() {
            "No shortcut".to_owned()
        } else {
            format!("{action}{}", state.settings.hotkey(which))
        };
        let settings = palette.button("settings", "Settings", self.open_settings());
        let (dot, label) = if let Some(live) = &state.recording {
            if live.is_paused() {
                (
                    palette.accent,
                    format!(
                        "Paused · nothing is recorded · {}",
                        clock(live.recorded().as_secs())
                    ),
                )
            } else {
                (
                    palette.red,
                    format!("Recording · {}", clock(live.recorded().as_secs())),
                )
            }
        } else if let Some(import) = &state.import {
            (palette.amber, import.status(&state.processing))
        } else if let Some(p) = state.processing.first() {
            (
                palette.amber,
                format!(
                    "Processing meeting {} · {:.0}%",
                    p.meeting,
                    p.progress * 100.0
                ),
            )
        } else {
            (palette.muted, "Idle".to_owned())
        };
        let pause = state.is_recording().then(|| {
            if state.is_paused() {
                palette.button_with_tone(
                    "resume",
                    "Resume",
                    ButtonTone::Primary,
                    self.send(Command::ResumeRecording),
                )
            } else {
                palette.button("pause", "Pause", self.send(Command::PauseRecording))
            }
        });
        let action = if state.is_recording() {
            palette.button_with_tone(
                "stop",
                "Stop recording",
                ButtonTone::Danger,
                self.send(Command::StopRecording),
            )
        } else {
            palette.button_with_tone(
                "start",
                "Start recording",
                ButtonTone::Primary,
                self.send(Command::StartRecording),
            )
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_none()
            .px_5()
            .h(px(60.))
            .bg(palette.panel)
            .border_b_1()
            .border_color(palette.line)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Monday"),
            )
            .child(
                div()
                    .flex()
                    .min_w(px(0.))
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .bg(palette.bg)
                    .rounded_full()
                    .text_sm()
                    .text_color(dot)
                    .child(div().size(px(7.)).flex_none().rounded_full().bg(dot))
                    .child(div().min_w(px(0.)).truncate().child(label)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .max_w(px(168.))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(palette.line)
                    .text_sm()
                    .text_color(palette.muted)
                    .truncate()
                    .child(shortcut),
            )
            .children(pause)
            .child(action)
            .child(self.import_button(state, palette))
            .child(settings)
            .child(self.theme_switch(state.settings.theme, palette))
    }

    /// A file dropped anywhere on the window is imported, as with "Import
    /// file". Folders are skipped. Only one file is imported at a time, so
    /// of several the first is taken and the user told.
    fn import_dropped(&self) -> impl Fn(&ExternalPaths, &mut Window, &mut App) + 'static {
        let (inputs, state) = (self.commands.clone(), self.state.clone());
        move |dropped, _, cx| {
            let files: Vec<_> = dropped.paths().iter().filter(|p| p.is_file()).collect();
            let note = match files.as_slice() {
                [] => Some("Drop an audio file to import it; folders cannot be imported.".into()),
                [_] => None,
                [first, ..] => Some(format!(
                    "Monday imports one file at a time; importing {}.",
                    first.file_name().unwrap_or_default().to_string_lossy()
                )),
            };
            if let Some(note) = note {
                state.update(cx, |state, cx| {
                    state.problem(note);
                    cx.notify();
                });
            }
            if let Some(file) = files.first() {
                let command = Command::ImportFile((*file).clone());
                let _ = inputs.unbounded_send(Input::Command(command));
            }
        }
    }

    /// Covers the window while files are dragged over it, saying what a
    /// drop will do. It has no hitbox, so the drop still reaches the window.
    fn drop_overlay(state: &AppState, palette: &Palette) -> impl IntoElement {
        let (title, detail) = if state.is_importing() {
            (
                "Another file is being imported",
                "Wait for it to finish, or cancel it, then drop this file again.",
            )
        } else {
            (
                "Drop to import as a meeting",
                "WAV, MP3, M4A, FLAC, Ogg or Opus",
            )
        };
        div().absolute().inset_0().p_6().flex().child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .rounded_lg()
                .border_2()
                .border_color(palette.accent)
                .bg(gpui::Rgba {
                    a: 0.92,
                    ..palette.bg
                })
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(palette.muted).child(detail)),
        )
    }

    /// "Import file" asks for an audio file and imports it (#16). While an
    /// import runs, the button cancels it instead.
    fn import_button(&self, state: &AppState, palette: &Palette) -> AnyElement {
        if state.is_importing() {
            return palette
                .button("import", "Cancel import", self.send(Command::CancelImport))
                .into_any_element();
        }
        let inputs = self.commands.clone();
        palette
            .button("import", "Import file", move |_, _, cx| {
                let picked = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import".into()),
                });
                let inputs = inputs.clone();
                cx.spawn(async move |_| {
                    // The dialog was closed, or could not open (the error
                    // is GPUI's to log).
                    let Ok(Ok(Some(paths))) = picked.await else {
                        return;
                    };
                    if let Some(file) = paths.into_iter().next() {
                        let _ = inputs.unbounded_send(Input::Command(Command::ImportFile(file)));
                    }
                })
                .detach();
            })
            .into_any_element()
    }

    fn theme_switch(&self, theme: ThemeMode, palette: &Palette) -> impl IntoElement {
        let dark = theme == ThemeMode::Dark;
        let target = if dark {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        let inputs = self.commands.clone();
        div()
            .id("theme-switch")
            .tab_index(0)
            .role(Role::Switch)
            .aria_label("Dark mode")
            .aria_toggled(if dark { Toggled::True } else { Toggled::False })
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.accent))
            .hover(|style| style.bg(palette.button_hover))
            .cursor_pointer()
            .text_sm()
            .child(
                div()
                    .text_color(if dark { palette.muted } else { palette.text })
                    .child("Light"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(dark, gpui::Styled::justify_end)
                    .w(px(28.))
                    .h(px(16.))
                    .px(px(3.))
                    .rounded_full()
                    .bg(palette.selected)
                    .child(div().size(px(10.)).rounded_full().bg(palette.accent)),
            )
            .child(
                div()
                    .text_color(if dark { palette.text } else { palette.muted })
                    .child("Dark"),
            )
            .on_click(move |_, _, _| {
                let _ = inputs.unbounded_send(Input::Settings(SettingsChange::Theme(target)));
            })
    }

    fn problems(&self, state: &AppState, palette: &Palette) -> Option<AnyElement> {
        let newest = state.problems.first()?;
        let more = state.problems.len() - 1;
        let entity = self.state.clone();
        let dismiss = move |_: &ClickEvent, _: &mut Window, cx: &mut gpui::App| {
            entity.update(cx, |state, cx| {
                state.problems.clear();
                cx.notify();
            });
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .flex_none()
                .px_6()
                .py_2()
                .bg(Hsla::from(palette.red).opacity(0.18))
                .child(div().flex_1().child(newest.clone()).when(more > 0, |d| {
                    d.child(
                        div()
                            .text_sm()
                            .text_color(palette.muted)
                            .child(format!("and {more} earlier")),
                    )
                }))
                .child(palette.button("dismiss", "Dismiss", dismiss))
                .into_any_element(),
        )
    }

    fn models(&self, state: &AppState, palette: &Palette) -> Option<AnyElement> {
        let (title, detail, retry) = match &state.models {
            ModelState::Ready => return None,
            ModelState::Downloading(progress) => (
                "Downloading the speech models",
                format!(
                    "{:.0} of {:.0} MB. This happens once; nothing else leaves your device.",
                    megabytes(progress.done),
                    megabytes(progress.total)
                ),
                false,
            ),
            ModelState::Missing { failed: None } => (
                "Speech models needed",
                "Monday needs about 1.1 GB of models to transcribe on this device.".to_owned(),
                true,
            ),
            ModelState::Missing {
                failed: Some(error),
            } => ("Model download failed", error.clone(), true),
        };
        let fraction = match &state.models {
            ModelState::Downloading(progress) => progress.fraction(),
            _ => 0.0,
        };
        Some(
            palette
                .card()
                .flex_none()
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_sm().text_color(palette.muted).child(detail))
                .child(progress_bar(fraction, palette))
                .when(retry, |d| {
                    d.child(div().flex().child(palette.button(
                        "download",
                        "Download models",
                        self.send(Command::DownloadModels),
                    )))
                })
                .into_any_element(),
        )
    }

    fn transcript(&self, state: &AppState, palette: &Palette) -> impl IntoElement {
        let live = state.recording.as_ref().or(state.last.as_ref());
        let lines: Vec<AnyElement> = live
            .map(|live| {
                transcript::rows(&live.segments, &live.pauses)
                    .into_iter()
                    .map(|row| match row {
                        Row::Line(segment) => line(segment, palette),
                        Row::Pause(pause) => pause_mark(pause, "Paused now", palette),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let title = match live {
            Some(_) if state.is_recording() => "Live transcript",
            Some(_) => "Last recording",
            None => "Live transcript",
        };
        let detail = live.map(|live| format!("Meeting {}", live.meeting));
        let empty = match live {
            Some(live) if live.is_paused() && live.segments.is_empty() => {
                Some(("Paused", "Nothing is being recorded. Resume to carry on."))
            }
            Some(live) if live.segments.is_empty() && state.is_recording() => {
                Some(("Listening…", "Speech will appear here as it’s transcribed."))
            }
            Some(live) if live.segments.is_empty() => Some((
                "No transcript yet",
                "Open the meeting from the sidebar to see its status.",
            )),
            None => Some((
                "Ready to record",
                "Start a recording to see the live transcript here.",
            )),
            _ => None,
        };
        div()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_6()
                    .py_4()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when_some(detail, |heading, text| {
                        heading.child(div().text_sm().text_color(palette.muted).child(text))
                    }),
            )
            .child(
                div()
                    .id("live")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&self.live_scroll)
                    .px_6()
                    .pb_4()
                    .flex()
                    .flex_col()
                    .when_some(empty, |body, (title, detail)| {
                        body.child(
                            palette
                                .card()
                                .p_6()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                                .child(div().text_sm().text_color(palette.muted).child(detail)),
                        )
                    })
                    .children(lines),
            )
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let palette = Palette::current(cx);
        let header = self.header(state, palette);
        let models = self.models(state, palette);
        let main: AnyElement = match &state.library.selected {
            Some(detail) => self.meeting_view(state, detail, cx).into_any_element(),
            None => self.transcript(state, palette).into_any_element(),
        };
        let sidebar = self.sidebar(state, cx);
        let notice = state.notice.clone();
        let problems = self.problems(state, palette);
        // Monday starts no drags of its own, so any drag is files from outside.
        let overlay = cx
            .has_active_drag()
            .then(|| Self::drop_overlay(state, palette));
        div()
            .id("monday-main")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_drop(self.import_dropped())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.bg)
            .text_color(palette.text)
            .child(header)
            .children(problems)
            .child(
                div().flex_1().min_h(px(0.)).flex().child(sidebar).child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .h_full()
                        .flex()
                        .flex_col()
                        .when_some(models, |workspace, models| {
                            workspace.child(div().flex_none().px_6().pt_4().child(models))
                        })
                        .child(main),
                ),
            )
            .when_some(notice, |d, notice| {
                d.child(
                    div()
                        .flex_none()
                        .px_5()
                        .py_2()
                        .text_sm()
                        .text_color(palette.muted)
                        .border_t_1()
                        .border_color(palette.line)
                        .child(notice),
                )
            })
            .children(overlay)
    }
}

/// One line of the live transcript.
fn line(segment: &Segment, palette: &Palette) -> AnyElement {
    let (who, color) = match segment.voice {
        Voice::Me => ("Me", palette.me),
        Voice::Remote(_) => ("Remote", palette.remote),
    };
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_start()
        .gap_3()
        .px_2()
        .py_2()
        .border_b_1()
        .border_color(palette.line)
        .child(
            div()
                .w(px(48.))
                .flex_none()
                .text_sm()
                .text_color(palette.muted)
                .child(clock(segment.span.start.as_secs())),
        )
        .child(
            div()
                .w(px(70.))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(who),
        )
        // A zero minimum width lets the text shrink and wrap.
        .child(div().flex_1().min_w(px(0.)).child(segment.text.clone()))
        .into_any_element()
}

/// Where a recording paused, between the lines around it. `open` labels a
/// pause with no length: still going on, or cut short by the app stopping.
pub fn pause_mark(pause: Pause, open: &str, palette: &Palette) -> AnyElement {
    let text = match pause.length {
        Some(length) => format!("Paused for {}", clock(length.as_secs())),
        None => open.to_owned(),
    };
    let rule = || div().flex_1().h(px(1.)).bg(palette.line);
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_2()
        .text_sm()
        .text_color(palette.accent)
        .child(
            div()
                .w(px(48.))
                .flex_none()
                .text_color(palette.muted)
                .child(clock(pause.at.as_secs())),
        )
        .child(div().flex_none().child(text))
        .child(rule())
        .into_any_element()
}

fn progress_bar(fraction: f32, palette: &Palette) -> impl IntoElement {
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(palette.line)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(palette.accent)
                .w(gpui::relative(fraction.clamp(0.0, 1.0))),
        )
}

#[expect(clippy::cast_precision_loss, reason = "megabytes for display")]
fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
