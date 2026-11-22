//! The editing rules behind [`crate::text_field::TextField`]: one line of
//! text, a selection, IME composition and undo. Plain Rust with no GPUI
//! types, so the rules are unit-tested.
//!
//! Offsets are UTF-8 byte offsets that always sit on a grapheme boundary.
//! The platform's input handler speaks UTF-16, so conversions live here too.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Undo steps kept per field.
const MAX_UNDO: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Snapshot {
    text: String,
    selection: Range<usize>,
}

/// What the last edit was, so a run of typing undoes as one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edit {
    Typing,
    Other,
}

#[derive(Debug, Default)]
pub struct Editor {
    text: String,
    /// `start <= end`. The cursor is at `end`, or at `start` if `reversed`.
    selection: Range<usize>,
    reversed: bool,
    /// Text the IME is still composing, shown underlined.
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// `None` after the cursor moves, which ends a run of typing.
    last_edit: Option<Edit>,
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn reversed(&self) -> bool {
        self.reversed
    }

    pub fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    /// Replaces everything and selects it, so typing replaces it. Clears
    /// the undo history: this is a new edit, not a step in the old one.
    pub fn reset(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.selection = 0..self.text.len();
        self.reversed = false;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
    }

    // Cursor movement. `select` extends the selection instead of moving.

    pub fn left(&mut self, select: bool) {
        if !select && !self.selection.is_empty() {
            self.move_to(self.selection.start);
        } else {
            self.go(self.previous_boundary(self.cursor()), select);
        }
    }

    pub fn right(&mut self, select: bool) {
        if !select && !self.selection.is_empty() {
            self.move_to(self.selection.end);
        } else {
            self.go(self.next_boundary(self.cursor()), select);
        }
    }

    pub fn word_left(&mut self, select: bool) {
        self.go(self.previous_word(self.cursor()), select);
    }

    pub fn word_right(&mut self, select: bool) {
        self.go(self.next_word(self.cursor()), select);
    }

    pub fn home(&mut self, select: bool) {
        self.go(0, select);
    }

    pub fn end(&mut self, select: bool) {
        self.go(self.text.len(), select);
    }

    pub fn select_all(&mut self) {
        self.move_to(0);
        self.select_to(self.text.len());
    }

    /// Selects the word (or run of spaces or punctuation) around `offset`.
    pub fn select_word_at(&mut self, offset: usize) {
        let word = self
            .text
            .split_word_bound_indices()
            .map(|(start, word)| start..start + word.len())
            .find(|range| range.contains(&offset))
            .unwrap_or(self.text.len()..self.text.len());
        self.move_to(word.start);
        self.select_to(word.end);
    }

    /// Moves the cursor, clearing the selection.
    pub fn move_to(&mut self, offset: usize) {
        self.selection = offset..offset;
        self.reversed = false;
        self.last_edit = None;
    }

    /// Moves the cursor end of the selection, keeping the other end.
    pub fn select_to(&mut self, offset: usize) {
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        self.last_edit = None;
    }

    fn go(&mut self, offset: usize, select: bool) {
        if select {
            self.select_to(offset);
        } else {
            self.move_to(offset);
        }
    }

    // Editing. Each returns whether the text changed.

    /// Deletes the selection, or the grapheme before the cursor.
    pub fn backspace(&mut self) -> bool {
        if self.selection.is_empty() {
            self.select_to(self.previous_boundary(self.cursor()));
        }
        self.delete_selection()
    }

    /// Deletes the selection, or the grapheme after the cursor.
    pub fn delete(&mut self) -> bool {
        if self.selection.is_empty() {
            self.select_to(self.next_boundary(self.cursor()));
        }
        self.delete_selection()
    }

    pub fn backspace_word(&mut self) -> bool {
        if self.selection.is_empty() {
            self.select_to(self.previous_word(self.cursor()));
        }
        self.delete_selection()
    }

    pub fn delete_word(&mut self) -> bool {
        if self.selection.is_empty() {
            self.select_to(self.next_word(self.cursor()));
        }
        self.delete_selection()
    }

    fn delete_selection(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        self.replace(self.selection(), "", Edit::Other);
        true
    }

    /// Types or pastes `text` over the composition, or else the selection.
    /// Line breaks become spaces: the field is one line.
    pub fn insert(&mut self, text: &str) {
        self.replace_range(None, text);
    }

    /// Replaces `range` (or the composition, or the selection) and ends any
    /// composition. The platform's input handler sends typed text here.
    pub fn replace_range(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or(self.selection());
        // One character that is not a space continues a run of typing.
        let mut chars = text.chars();
        let kind = match (chars.next(), chars.next()) {
            (Some(ch), None) if !ch.is_whitespace() => Edit::Typing,
            _ => Edit::Other,
        };
        self.replace(range, &one_line(text), kind);
    }

    /// Updates the IME composition: `text` replaces `range` (or the current
    /// composition, or the selection) and stays marked. `selected` is the
    /// cursor within the new text, in UTF-16 units. A whole composition
    /// undoes as one step.
    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or(self.selection());
        if self.marked.is_none() {
            self.checkpoint(Edit::Other);
        }
        let text = one_line(text);
        self.text.replace_range(range.clone(), &text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let start_utf16 = self.offset_to_utf16(range.start);
        let len_utf16 = text.encode_utf16().count();
        self.selection = if let Some(sel) = selected {
            let from = self.utf16_to_offset(start_utf16 + sel.start.min(len_utf16));
            let to = self.utf16_to_offset(start_utf16 + sel.end.min(len_utf16));
            from..to
        } else {
            let end = range.start + text.len();
            end..end
        };
        self.reversed = false;
        self.last_edit = Some(Edit::Other);
    }

    /// Keeps the composed text as it is.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// Sets the selection from the input handler, in UTF-8 offsets.
    pub fn set_selection(&mut self, range: Range<usize>) {
        self.selection = range;
        self.reversed = false;
        self.last_edit = None;
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.redo.push(current);
        self.restore(previous);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.undo.push(current);
        self.restore(next);
        true
    }

    fn replace(&mut self, range: Range<usize>, text: &str, kind: Edit) {
        // A composition saved its own undo step when it began.
        if self.marked.is_none() {
            self.checkpoint(kind);
        }
        self.text.replace_range(range.clone(), text);
        let end = range.start + text.len();
        self.selection = end..end;
        self.reversed = false;
        self.marked = None;
        self.last_edit = Some(kind);
    }

    /// Saves the state before an edit, unless it continues a run of typing.
    fn checkpoint(&mut self, kind: Edit) {
        let continues = kind == Edit::Typing && self.last_edit == Some(Edit::Typing);
        if !continues {
            let snapshot = self.snapshot();
            self.undo.push(snapshot);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            selection: self.selection(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.text = snapshot.text;
        self.selection = snapshot.selection;
        self.reversed = false;
        self.marked = None;
        self.last_edit = None;
    }

    // Boundaries.

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < offset).then_some(i))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.text.len())
    }

    /// The start of the word before `offset`, skipping spaces.
    fn previous_word(&self, offset: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .rev()
            .find(|(i, word)| *i < offset && !word.trim().is_empty())
            .map_or(0, |(i, _)| i)
    }

    /// The end of the word after `offset`, skipping spaces.
    fn next_word(&self, offset: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .map(|(i, word)| (i + word.len(), word))
            .find(|(end, word)| *end > offset && !word.trim().is_empty())
            .map_or(self.text.len(), |(end, _)| end)
    }

    // UTF-16, for the platform input handler.

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())]
            .encode_utf16()
            .count()
    }

    pub fn utf16_to_offset(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        for (i, ch) in self.text.char_indices() {
            if utf16 >= offset {
                return i;
            }
            utf16 += ch.len_utf16();
        }
        self.text.len()
    }

    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_to_offset(range.start)..self.utf16_to_offset(range.end)
    }

    pub fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }
}

fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Editor {
        let mut editor = Editor::default();
        for ch in text.chars() {
            editor.insert(&ch.to_string());
        }
        editor
    }

    #[test]
    fn typing_moves_the_cursor_and_backspace_removes_graphemes() {
        let mut editor = typed("hé");
        // A family emoji is one grapheme of several chars.
        editor.insert("👨‍👩‍👧");
        assert_eq!(editor.text(), "hé👨‍👩‍👧");
        assert!(editor.backspace());
        assert_eq!(editor.text(), "hé");
        assert!(editor.backspace());
        assert_eq!(editor.text(), "h");
        editor.home(false);
        assert!(!editor.backspace(), "nothing before the cursor");
    }

    #[test]
    fn movement_and_selection() {
        let mut editor = typed("one two");
        editor.home(false);
        editor.right(false);
        editor.right(true);
        editor.right(true);
        assert_eq!(editor.selected_text(), "ne");
        // Left without shift collapses to the start of the selection.
        editor.left(false);
        assert_eq!(editor.cursor(), 1);
        // Selecting left past the anchor reverses the selection.
        editor.right(true);
        editor.left(true);
        editor.left(true);
        assert_eq!(editor.selection(), 0..1);
        assert!(editor.reversed());
        editor.end(true);
        assert_eq!(editor.selected_text(), "ne two");
        editor.select_all();
        assert_eq!(editor.selected_text(), "one two");
    }

    #[test]
    fn word_movement_skips_spaces() {
        let mut editor = typed("alpha  beta gamma");
        editor.word_left(false);
        assert_eq!(editor.cursor(), 12);
        editor.word_left(false);
        assert_eq!(editor.cursor(), 7);
        editor.word_left(false);
        assert_eq!(editor.cursor(), 0);
        editor.word_right(false);
        assert_eq!(editor.cursor(), 5);
        editor.word_right(true);
        assert_eq!(editor.selected_text(), "  beta");
        editor.end(false);
        assert!(editor.backspace_word());
        assert_eq!(editor.text(), "alpha  beta ");
        editor.home(false);
        assert!(editor.delete_word());
        assert_eq!(editor.text(), "  beta ");
    }

    #[test]
    fn double_click_selects_a_word() {
        let mut editor = typed("hello big world");
        editor.select_word_at(7);
        assert_eq!(editor.selected_text(), "big");
    }

    #[test]
    fn insert_replaces_the_selection_on_one_line() {
        let mut editor = Editor::default();
        editor.reset("old name");
        editor.insert("new\r\nname");
        assert_eq!(editor.text(), "new name");
        assert_eq!(editor.cursor(), 8);
    }

    #[test]
    fn a_run_of_typing_undoes_as_one_step() {
        let mut editor = typed("hello");
        editor.insert(" ");
        for ch in "world".chars() {
            editor.insert(&ch.to_string());
        }
        assert!(editor.undo());
        assert_eq!(editor.text(), "hello ");
        assert!(editor.undo());
        assert_eq!(editor.text(), "hello");
        assert!(editor.undo());
        assert_eq!(editor.text(), "");
        assert!(!editor.undo());
        assert!(editor.redo());
        assert!(editor.redo());
        assert_eq!(editor.text(), "hello ");
        // A new edit drops what could be redone.
        editor.insert("!");
        assert!(!editor.redo());
    }

    #[test]
    fn moving_the_cursor_ends_a_typing_run() {
        let mut editor = typed("ab");
        editor.left(false);
        editor.insert("x");
        assert_eq!(editor.text(), "axb");
        assert!(editor.undo());
        assert_eq!(editor.text(), "ab");
        assert_eq!(editor.selection(), 1..1);
    }

    #[test]
    fn reset_clears_the_history() {
        let mut editor = typed("draft");
        editor.reset("Speaker 1");
        assert!(!editor.undo());
        assert_eq!(editor.selected_text(), "Speaker 1");
    }

    #[test]
    fn ime_composition_is_marked_then_committed() {
        let mut editor = typed("a");
        // Composing "にほん" for 日本: the IME updates the marked text.
        editor.compose(None, "に", None);
        editor.compose(None, "にほ", None);
        assert_eq!(editor.text(), "aにほ");
        assert_eq!(editor.marked(), Some(1..7));
        assert_eq!(editor.cursor(), 7);
        // Committing replaces the marked text and ends the composition.
        editor.replace_range(None, "日本");
        assert_eq!(editor.text(), "a日本");
        assert_eq!(editor.marked(), None);
        assert_eq!(editor.cursor(), editor.text().len());
        // The whole composition undoes as one step.
        assert!(editor.undo());
        assert_eq!(editor.text(), "a");
    }

    #[test]
    fn composition_cursor_is_given_in_utf16() {
        let mut editor = Editor::default();
        editor.compose(None, "😀x", Some(2..2));
        // The emoji is 2 UTF-16 units and 4 UTF-8 bytes.
        assert_eq!(editor.selection(), 4..4);
    }

    #[test]
    fn utf16_offsets_round_trip() {
        let mut editor = Editor::default();
        editor.reset("a😀é");
        assert_eq!(editor.len_utf16(), 4);
        assert_eq!(editor.offset_to_utf16(5), 3);
        assert_eq!(editor.utf16_to_offset(3), 5);
        assert_eq!(editor.range_from_utf16(&(1..3)), 1..5);
        assert_eq!(editor.range_to_utf16(&(0..7)), 0..4);
    }
}
