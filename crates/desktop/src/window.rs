//! The on-demand window. It shows the recording state from engine events.

use gpui::{Context, Entity, Subscription, Window, div, prelude::*, rgb};
use monday_core::Event;
use monday_core::meeting::MeetingId;

/// What the UI knows about the engine, built only from its events.
#[derive(Default)]
pub struct Status {
    /// The meeting being recorded, if any.
    pub recording: Option<MeetingId>,
    /// The most recent meeting that finished processing.
    pub last_ready: Option<MeetingId>,
}

impl Status {
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::RecordingStarted { meeting } => self.recording = Some(*meeting),
            Event::RecordingStopped { .. } => self.recording = None,
            Event::MeetingReady { meeting } => self.last_ready = Some(*meeting),
            Event::Error(error) => log!("engine error: {error}"),
            // The window grows to show these in the next commits.
            _ => {}
        }
    }
}

pub struct StatusView {
    status: Entity<Status>,
    _observe: Subscription,
}

impl StatusView {
    pub fn new(status: Entity<Status>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&status, |_, _, cx| cx.notify());
        Self {
            status,
            _observe: observe,
        }
    }
}

impl Render for StatusView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.read(cx);
        let (label, color) = match status.recording {
            Some(meeting) => (format!("Recording meeting {meeting}"), rgb(0x00e5_484d)),
            None => ("Idle".to_owned(), rgb(0x009a_9a9a)),
        };
        let last = match status.last_ready {
            Some(meeting) => format!("Meeting {meeting} is ready"),
            None => "No meetings yet".to_owned(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .justify_center()
            .items_center()
            .bg(rgb(0x001e_1e1e))
            .text_color(rgb(0x00ff_ffff))
            .child(div().text_2xl().text_color(color).child(label))
            .child(last)
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0x009a_9a9a))
                    .child("Ctrl+Alt+R toggles recording"),
            )
    }
}
