//! A one-line text field: cursor movement, selection with keys or the
//! mouse, copy, cut, paste, undo and redo, and IME input through the
//! platform's input handler. Enter submits and Escape cancels.
//!
//! GPUI ships no input widget. This follows its `input` example; the
//! editing rules live in [`crate::editor`], where they are unit-tested.
//! Text wider than the field scrolls to keep the cursor in view.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};

use crate::editor::Editor;
use crate::theme::Palette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEvent {
    Changed(String),
    Submit(String),
    Cancel,
}

actions!(
    text_field,
    [
        Backspace,
        Delete,
        BackspaceWord,
        DeleteWord,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        Submit,
        Cancel,
    ]
);

const CONTEXT: &str = "TextField";

/// The platform's command modifier: Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! cmd {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! cmd {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}
/// The word-movement modifier: Alt on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! word {
    ($key:literal) => {
        concat!("alt-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! word {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

/// Registers the field's keys. Call once at startup.
pub fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new(word!("backspace"), BackspaceWord, c),
        KeyBinding::new(word!("delete"), DeleteWord, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new(word!("left"), WordLeft, c),
        KeyBinding::new(word!("right"), WordRight, c),
        KeyBinding::new(word!("shift-left"), SelectWordLeft, c),
        KeyBinding::new(word!("shift-right"), SelectWordRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new(cmd!("a"), SelectAll, c),
        KeyBinding::new(cmd!("c"), Copy, c),
        KeyBinding::new(cmd!("insert"), Copy, c),
        KeyBinding::new(cmd!("x"), Cut, c),
        KeyBinding::new("shift-delete", Cut, c),
        KeyBinding::new(cmd!("v"), Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new(cmd!("z"), Undo, c),
        KeyBinding::new(cmd!("y"), Redo, c),
        KeyBinding::new(cmd!("shift-z"), Redo, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("escape", Cancel, c),
    ]);
}

pub struct TextField {
    focus: FocusHandle,
    editor: Editor,
    placeholder: SharedString,
    /// From the last paint, to map between offsets and pixels.
    layout: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the text is scrolled left to keep the cursor in view.
    scroll: Pixels,
    /// The mouse is down and dragging a selection.
    selecting: bool,
}

impl EventEmitter<FieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            editor: Editor::default(),
            placeholder: placeholder.into(),
            layout: None,
            bounds: None,
            scroll: px(0.),
            selecting: false,
        }
    }

    /// Replaces the text, selects it all and takes the keyboard focus.
    pub fn start(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.reset(text);
        window.focus(&self.focus, cx);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// After the text changed.
    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed(self.editor.text().to_owned()));
        cx.notify();
    }

    /// After only the cursor or selection moved.
    fn moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    /// Runs an editing step and reports a change if it made one.
    fn edit(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Editor) -> bool,
    ) {
        if f(&mut self.editor) {
            self.changed(window, cx);
        }
    }

    /// Runs a movement step.
    fn go(&mut self, window: &Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Editor)) {
        f(&mut self.editor);
        self.moved(window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.editor.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.edit(window, cx, |e| !e.selection().is_empty() && e.delete());
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.editor.insert(&text);
            self.changed(window, cx);
        }
    }

    /// The text offset under a mouse position.
    fn offset_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.bounds, self.layout.as_ref()) else {
            return 0;
        };
        if self.editor.text().is_empty() || line.text != self.editor.text() {
            return 0;
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let offset = self.offset_at(event.position);
        if event.click_count >= 3 {
            self.editor.select_all();
        } else if event.click_count == 2 {
            self.editor.select_word_at(offset);
        } else if event.modifiers.shift {
            self.editor.select_to(offset);
            self.selecting = true;
        } else {
            self.editor.move_to(offset);
            self.selecting = true;
        }
        self.moved(window, cx);
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.editor.select_to(self.offset_at(event.position));
            self.moved(window, cx);
        }
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.editor.range_from_utf16(&range_utf16);
        actual_range.replace(self.editor.range_to_utf16(&range));
        Some(self.editor.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.editor.range_to_utf16(&self.editor.selection()),
            reversed: self.editor.reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.editor.range_from_utf16(&range_utf16);
        self.editor.set_selection(range);
        self.moved(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.editor.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor
            .marked()
            .map(|range| self.editor.range_to_utf16(&range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.unmark();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|r| self.editor.range_from_utf16(&r));
        self.editor.replace_range(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|r| self.editor.range_from_utf16(&r));
        self.editor.compose(range, text, new_selected_range_utf16);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.layout.as_ref()?;
        if line.text != self.editor.text() {
            return None;
        }
        let range = self.editor.range_from_utf16(&range_utf16);
        let left = bounds.left() - self.scroll;
        Some(Bounds::from_corners(
            point(left + line.x_for_index(range.start), bounds.top()),
            point(left + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.bounds?.localize(&point)?;
        let line = self.layout.as_ref()?;
        if line.text != self.editor.text() {
            return None;
        }
        let offset = line.closest_index_for_x(local.x + self.scroll);
        Some(self.editor.offset_to_utf16(offset))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let focused = self.focus.is_focused(window);
        div()
            .id("text-field")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .tab_index(0)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|f, _: &Backspace, w, cx| f.edit(w, cx, Editor::backspace)))
            .on_action(cx.listener(|f, _: &Delete, w, cx| f.edit(w, cx, Editor::delete)))
            .on_action(
                cx.listener(|f, _: &BackspaceWord, w, cx| f.edit(w, cx, Editor::backspace_word)),
            )
            .on_action(cx.listener(|f, _: &DeleteWord, w, cx| f.edit(w, cx, Editor::delete_word)))
            .on_action(cx.listener(|f, _: &Undo, w, cx| f.edit(w, cx, Editor::undo)))
            .on_action(cx.listener(|f, _: &Redo, w, cx| f.edit(w, cx, Editor::redo)))
            .on_action(cx.listener(|f, _: &Left, w, cx| f.go(w, cx, |e| e.left(false))))
            .on_action(cx.listener(|f, _: &Right, w, cx| f.go(w, cx, |e| e.right(false))))
            .on_action(cx.listener(|f, _: &SelectLeft, w, cx| f.go(w, cx, |e| e.left(true))))
            .on_action(cx.listener(|f, _: &SelectRight, w, cx| f.go(w, cx, |e| e.right(true))))
            .on_action(cx.listener(|f, _: &WordLeft, w, cx| f.go(w, cx, |e| e.word_left(false))))
            .on_action(cx.listener(|f, _: &WordRight, w, cx| f.go(w, cx, |e| e.word_right(false))))
            .on_action(
                cx.listener(|f, _: &SelectWordLeft, w, cx| f.go(w, cx, |e| e.word_left(true))),
            )
            .on_action(
                cx.listener(|f, _: &SelectWordRight, w, cx| f.go(w, cx, |e| e.word_right(true))),
            )
            .on_action(cx.listener(|f, _: &Home, w, cx| f.go(w, cx, |e| e.home(false))))
            .on_action(cx.listener(|f, _: &End, w, cx| f.go(w, cx, |e| e.end(false))))
            .on_action(cx.listener(|f, _: &SelectHome, w, cx| f.go(w, cx, |e| e.home(true))))
            .on_action(cx.listener(|f, _: &SelectEnd, w, cx| f.go(w, cx, |e| e.end(true))))
            .on_action(cx.listener(|f, _: &SelectAll, w, cx| f.go(w, cx, Editor::select_all)))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|f, _: &Submit, _, cx| {
                cx.emit(FieldEvent::Submit(f.editor.text().to_owned()));
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(FieldEvent::Cancel)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .w_full()
            .min_w(px(120.))
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                palette.accent
            } else {
                palette.line
            })
            .bg(palette.bg)
            .text_color(palette.text)
            .child(TextLine { field: cx.entity() })
    }
}

/// Paints the text, selection, composition underline and cursor, and
/// registers the field as the window's input handler while focused.
struct TextLine {
    field: Entity<TextField>,
}

struct Painted {
    line: ShapedLine,
    /// Where the line starts, after scrolling.
    origin: Point<Pixels>,
    scroll: Pixels,
    selection: Option<PaintQuad>,
    cursor: Option<PaintQuad>,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = Painted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let palette = Palette::current(cx);
        let field = self.field.read(cx);
        let editor = &field.editor;
        let style = window.text_style();
        let empty = editor.text().is_empty();
        let (text, color): (SharedString, _) = if empty {
            (field.placeholder.clone(), palette.muted.into())
        } else {
            (editor.text().to_owned().into(), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match editor.marked().filter(|_| !empty) {
            Some(marked) => [
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.len(),
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);

        // Scroll just enough to keep the cursor inside the field.
        let cursor_x = if empty {
            px(0.)
        } else {
            line.x_for_index(editor.cursor())
        };
        let width = bounds.size.width - px(2.);
        let mut scroll = field.scroll;
        if cursor_x - scroll > width {
            scroll = cursor_x - width;
        }
        if cursor_x < scroll {
            scroll = cursor_x;
        }
        let overflow = (line.width - width).max(px(0.));
        scroll = scroll.clamp(px(0.), overflow);

        let origin = point(bounds.left() - scroll, bounds.top());
        let height = bounds.size.height;
        let selection = editor.selection();
        let (selection, cursor) = if selection.is_empty() || empty {
            let at = point(origin.x + cursor_x, origin.y);
            (
                None,
                Some(fill(Bounds::new(at, size(px(1.5), height)), palette.text)),
            )
        } else {
            let from = point(origin.x + line.x_for_index(selection.start), origin.y);
            let to = point(origin.x + line.x_for_index(selection.end), bounds.bottom());
            (
                Some(fill(
                    Bounds::from_corners(from, to),
                    gpui::Hsla::from(palette.accent).opacity(0.35),
                )),
                None,
            )
        };
        Painted {
            line,
            origin,
            scroll,
            selection,
            cursor,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        painted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        let line_height = window.line_height();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = painted.selection.take() {
                window.paint_quad(selection);
            }
            if let Err(error) = painted.line.paint(
                painted.origin,
                line_height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            ) {
                log!("error: could not paint text: {error}");
            }
            if focus.is_focused(window)
                && let Some(cursor) = painted.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        let line = painted.line.clone();
        let scroll = painted.scroll;
        self.field.update(cx, |field, _| {
            field.layout = Some(line);
            field.bounds = Some(bounds);
            field.scroll = scroll;
        });
    }
}
