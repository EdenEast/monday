//! The on-demand window: recording controls, the live transcript, processing
//! progress, the model download and problems, beside the meeting browser
//! ([`crate::browse`]).
//!
//! Closing it changes nothing in the engine; a recording keeps going.

use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, Hsla, ScrollHandle, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};
use monday_core::Command;
use monday_core::meeting::{Segment, Voice};

use crate::Input;
use crate::browse::Browse;
use crate::state::{AppState, ModelState, clock};

pub mod palette {
    use gpui::{Rgba, rgb};

    pub fn bg() -> Rgba {
        rgb(0x001e_1e1e)
    }
    pub fn panel() -> Rgba {
        rgb(0x0027_2727)
    }
    pub fn line() -> Rgba {
        rgb(0x0038_3838)
    }
    pub fn text() -> Rgba {
        rgb(0x00ee_eeee)
    }
    pub fn muted() -> Rgba {
        rgb(0x009a_9a9a)
    }
    pub fn red() -> Rgba {
        rgb(0x00e5_484d)
    }
    pub fn amber() -> Rgba {
        rgb(0x00f0_a33a)
    }
    pub fn me() -> Rgba {
        rgb(0x0063_b3ed)
    }
    pub fn remote() -> Rgba {
        rgb(0x0081_c784)
    }
    pub fn button() -> Rgba {
        rgb(0x0033_3a44)
    }
    pub fn button_hover() -> Rgba {
        rgb(0x0040_4a57)
    }
}

pub struct MainView {
    pub(crate) state: Entity<AppState>,
    commands: UnboundedSender<Input>,
    pub(crate) browse: Browse,
    live_scroll: ScrollHandle,
    _observe: Subscription,
    /// Re-renders every second while recording or playing, so the clock
    /// moves and a finished segment's button resets.
    _ticker: Task<()>,
}

impl MainView {
    pub fn new(
        state: Entity<AppState>,
        commands: UnboundedSender<Input>,
        cx: &mut Context<Self>,
    ) -> Self {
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

    fn header(&self, state: &AppState) -> impl IntoElement {
        let shortcut = if state.hotkey_error.is_some() {
            "No shortcut".to_owned()
        } else {
            state.settings.hotkey.clone()
        };
        let inputs = self.commands.clone();
        let settings = button("settings", "Settings", move |_, _, _| {
            let _ = inputs.unbounded_send(Input::OpenSettings);
        });
        let (dot, label) = if let Some(live) = &state.recording {
            (
                palette::red(),
                format!("Recording · {}", clock(live.since.elapsed().as_secs())),
            )
        } else if let Some(p) = state.processing.first() {
            (
                palette::amber(),
                format!(
                    "Processing meeting {} · {:.0}%",
                    p.meeting,
                    p.progress * 100.0
                ),
            )
        } else {
            (palette::muted(), "Idle".to_owned())
        };
        let action = if state.is_recording() {
            button("stop", "Stop recording", self.send(Command::StopRecording))
        } else {
            button(
                "start",
                "Start recording",
                self.send(Command::StartRecording),
            )
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(palette::line())
            .child(div().size(px(10.)).rounded_full().bg(dot))
            .child(div().flex_1().text_lg().child(label))
            .child(div().text_sm().text_color(palette::muted()).child(shortcut))
            .child(action)
            .child(settings)
    }

    fn problems(&self, state: &AppState) -> Option<AnyElement> {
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
                .px_4()
                .py_2()
                .bg(Hsla::from(palette::red()).opacity(0.18))
                .child(div().flex_1().child(newest.clone()).when(more > 0, |d| {
                    d.child(
                        div()
                            .text_sm()
                            .text_color(palette::muted())
                            .child(format!("and {more} earlier")),
                    )
                }))
                .child(button("dismiss", "Dismiss", dismiss))
                .into_any_element(),
        )
    }

    fn models(&self, state: &AppState) -> Option<AnyElement> {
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
            div()
                .m_4()
                .p_4()
                .rounded_md()
                .bg(palette::panel())
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_lg().child(title))
                .child(div().text_sm().text_color(palette::muted()).child(detail))
                .child(progress_bar(fraction))
                .when(retry, |d| {
                    d.child(div().flex().child(button(
                        "download",
                        "Download models",
                        self.send(Command::DownloadModels),
                    )))
                })
                .into_any_element(),
        )
    }

    fn transcript(&self, state: &AppState) -> impl IntoElement {
        let live = state.recording.as_ref().or(state.last.as_ref());
        let lines: Vec<AnyElement> = live
            .map(|live| live.segments.iter().map(line).collect())
            .unwrap_or_default();
        let empty = match live {
            Some(live) if live.segments.is_empty() && state.recording.is_some() => {
                Some(format!("Meeting {}: listening…", live.meeting))
            }
            None => Some("Start a recording to see the live transcript here.".to_owned()),
            _ => None,
        };
        div()
            .id("live")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.live_scroll)
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .when_some(empty, |d, text| {
                d.child(div().text_color(palette::muted()).child(text))
            })
            .children(lines)
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let header = self.header(state);
        let models = self.models(state);
        let main: AnyElement = match &state.library.selected {
            Some(detail) => self.meeting_view(detail, cx).into_any_element(),
            None => self.transcript(state).into_any_element(),
        };
        let sidebar = self.sidebar(state, cx);
        let notice = state.notice.clone();
        let problems = self.problems(state);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette::bg())
            .text_color(palette::text())
            .child(header)
            .children(problems)
            .children(models)
            .child(
                div().flex_1().min_h(px(0.)).flex().child(sidebar).child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(main),
                ),
            )
            .when_some(notice, |d, notice| {
                d.child(
                    div()
                        .px_4()
                        .py_1()
                        .text_sm()
                        .text_color(palette::muted())
                        .border_t_1()
                        .border_color(palette::line())
                        .child(notice),
                )
            })
    }
}

/// One transcript line: "Me" in blue, remote speakers in green.
pub fn line(segment: &Segment) -> AnyElement {
    let (who, color) = match segment.voice {
        Voice::Me => ("Me", palette::me()),
        Voice::Remote(_) => ("Remote", palette::remote()),
    };
    div()
        .w_full()
        .flex()
        .gap_3()
        .child(
            div()
                .w(px(48.))
                .flex_none()
                .text_sm()
                .text_color(palette::muted())
                .child(clock(segment.span.start.as_secs())),
        )
        .child(div().w(px(70.)).flex_none().text_color(color).child(who))
        // A zero minimum width lets the text shrink and wrap.
        .child(div().flex_1().min_w(px(0.)).child(segment.text.clone()))
        .into_any_element()
}

pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let id: SharedString = id.into();
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(palette::button())
        .hover(|style| style.bg(palette::button_hover()))
        .cursor_pointer()
        .child(label.into())
        .on_click(on_click)
}

pub fn progress_bar(fraction: f32) -> impl IntoElement {
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(palette::line())
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(palette::me())
                .w(gpui::relative(fraction.clamp(0.0, 1.0))),
        )
}

#[expect(clippy::cast_precision_loss, reason = "megabytes for display")]
fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
