//! A minimal one-line text field: type, Backspace, Enter to submit, Escape
//! to cancel. Enough for names and search; no cursor movement, selection or
//! IME yet (GPUI ships no input widget; its full example is ~900 lines).

use gpui::{
    Context, EventEmitter, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::window::palette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEvent {
    Changed(String),
    Submit(String),
    Cancel,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
        }
    }

    /// Replaces the text and takes the keyboard focus.
    pub fn start(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        text.clone_into(&mut self.text);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "enter" => cx.emit(FieldEvent::Submit(self.text.clone())),
            "escape" => cx.emit(FieldEvent::Cancel),
            "backspace" => {
                self.text.pop();
                cx.emit(FieldEvent::Changed(self.text.clone()));
            }
            _ => {
                let shortcut = keystroke.modifiers.control && !keystroke.modifiers.alt
                    || keystroke.modifiers.platform;
                let Some(typed) = keystroke.key_char.as_ref().filter(|_| !shortcut) else {
                    return;
                };
                if typed.chars().any(char::is_control) {
                    return;
                }
                self.text.push_str(typed);
                cx.emit(FieldEvent::Changed(self.text.clone()));
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let empty = self.text.is_empty();
        let shown: SharedString = if empty && !focused {
            self.placeholder.clone()
        } else if focused {
            format!("{}▏", self.text).into()
        } else {
            self.text.clone().into()
        };
        div()
            .id("text-field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|field, _, window, cx| window.focus(&field.focus, cx)))
            .min_w(px(120.))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                palette::me()
            } else {
                palette::line()
            })
            .bg(palette::panel())
            .text_color(if empty && !focused {
                palette::muted()
            } else {
                palette::text()
            })
            .cursor_text()
            .child(shown)
    }
}
