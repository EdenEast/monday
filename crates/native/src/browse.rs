//! Browsing and labelling (delivery step 6): the meeting list and search in
//! a sidebar, and the selected meeting's transcript with its speakers.
//!
//! Every change goes to the engine as a [`Command`]; the store is re-read
//! when the engine reports it (`MeetingChanged`, `MeetingDeleted`).

use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Entity, FontWeight, ScrollHandle, Subscription,
    Window, div, prelude::*, px,
};
use monday_core::Command;
use monday_core::audio::{opus_file, playback};
use monday_core::meeting::{
    MeetingId, MeetingState, NoteId, Segment, SegmentId, SpeakerId, Voice, format_local,
};
use monday_core::notes::{NoteKind, Notes, TemplateId};

use monday_core::transcript::{self, Format, Row, meeting_title, speaker_name};

use crate::library::Detail;
use crate::state::{AppState, clock};
use crate::text_field::{FieldEvent, TextField};
use crate::theme::{ButtonTone, Palette};
use crate::window::{MainView, pause_mark};

/// What the meeting view is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    RenameMeeting,
    RenameSpeaker(SpeakerId),
    /// Choosing the speaker to merge this one into.
    Merge(SpeakerId),
    /// Choosing the speaker to give this segment to.
    Move(SegmentId),
    ConfirmDelete,
    EditNote(NoteId),
    /// Rewriting would replace notes the user edited.
    ConfirmRewrite,
}

pub struct Browse {
    pub search: Entity<TextField>,
    pub edit: Entity<TextField>,
    pub mode: Mode,
    pub playing: Option<(SegmentId, playback::Playback)>,
    /// A line opened from a search hit: scrolled to and highlighted.
    pub revealed: Option<SegmentId>,
    pub scroll: ScrollHandle,
    /// What the last copy or save did, shown under the meeting's actions.
    pub exported: Option<String>,
    _subscriptions: [Subscription; 2],
}

/// Audio played around a segment, so its first and last words are whole.
const PLAY_MARGIN: Duration = Duration::from_millis(250);

impl Browse {
    pub fn new(cx: &mut Context<MainView>) -> Self {
        let search = cx.new(|cx| TextField::new("Search all meetings", cx));
        let edit = cx.new(|cx| TextField::new("Name", cx));
        let on_search = cx.subscribe(&search, |view: &mut MainView, _, event, cx| {
            if let FieldEvent::Changed(query) | FieldEvent::Submit(query) = event {
                let query = query.clone();
                view.state.update(cx, |state, cx| {
                    if let Err(error) = state.library.search(&query) {
                        state.problem(error.to_string());
                    }
                    cx.notify();
                });
            }
        });
        let on_edit = cx.subscribe(&edit, |view: &mut MainView, _, event, cx| {
            match event {
                FieldEvent::Submit(text) => view.finish_edit(text, cx),
                FieldEvent::Cancel => view.browse.mode = Mode::Normal,
                FieldEvent::Changed(_) => return,
            }
            cx.notify();
        });
        Self {
            search,
            edit,
            mode: Mode::Normal,
            playing: None,
            revealed: None,
            scroll: ScrollHandle::new(),
            exported: None,
            _subscriptions: [on_search, on_edit],
        }
    }
}

impl MainView {
    fn finish_edit(&mut self, text: &str, cx: &mut Context<Self>) {
        let name = Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        let meeting = self
            .state
            .read(cx)
            .library
            .selected
            .as_ref()
            .map(|d| d.meeting.id);
        let command = match (self.browse.mode, meeting) {
            (Mode::RenameMeeting, Some(meeting)) => Some(Command::RenameMeeting {
                meeting,
                title: name,
            }),
            (Mode::RenameSpeaker(speaker), _) => Some(Command::RenameSpeaker { speaker, name }),
            // Blank text removes the note.
            (Mode::EditNote(note), _) => Some(Command::EditNote {
                note,
                text: text.trim().to_owned(),
            }),
            _ => None,
        };
        if let Some(command) = command {
            self.command(command);
        }
        self.browse.mode = Mode::Normal;
    }

    fn select(&mut self, meeting: Option<MeetingId>, cx: &mut Context<Self>) {
        self.browse.mode = Mode::Normal;
        self.browse.revealed = None;
        self.browse.playing = None;
        self.browse.exported = None;
        self.state.update(cx, |state, cx| {
            if let Err(error) = state.library.select(meeting) {
                state.problem(error.to_string());
            }
            cx.notify();
        });
    }

    /// Scrolls the selected meeting to a segment and highlights it.
    fn reveal(&mut self, segment: SegmentId, cx: &mut Context<Self>) {
        let index = self.state.read(cx).library.selected.as_ref().and_then(|d| {
            // The transcript's children are the notes, if any, then the
            // lines and pause marks.
            let notes = usize::from(d.notes.is_some());
            transcript::rows(&d.segments, &d.pauses)
                .iter()
                .position(|row| matches!(row, Row::Line(s) if s.id == segment))
                .map(|index| index + notes)
        });
        if let Some(index) = index {
            self.browse.revealed = Some(segment);
            self.browse.scroll.scroll_to_top_of_item(index);
            cx.notify();
            // GPUI scrolls using the children laid out in the previous
            // frame. A meeting opened just now has none yet, so render once
            // more after it has been laid out.
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let _ = view.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    /// Copies the selected meeting with speaker names and times.
    fn copy_meeting(&mut self, format: Format, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(detail) = &state.library.selected else {
            return;
        };
        let text = detail.transcript().render(format);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.browse.exported = Some(
            match format {
                Format::Markdown => "Copied as Markdown.",
                Format::Text => "Copied as plain text.",
            }
            .to_owned(),
        );
        cx.notify();
    }

    /// Asks where to save the selected meeting, then writes it there: plain
    /// text for a `.txt` name, and Markdown otherwise.
    fn save_meeting(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(detail) = &state.library.selected else {
            return;
        };
        let transcript = detail.transcript();
        let name = transcript.file_name(Format::Markdown);
        // Both, because the format is known only once the name is chosen.
        let markdown = transcript.render(Format::Markdown);
        let text = transcript.render(Format::Text);
        let folder = state
            .settings
            .export_folder
            .clone()
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        let picked = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |view, cx| {
            // The dialog was closed, or could not open.
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let contents = match Format::for_path(&path) {
                Format::Markdown => markdown,
                Format::Text => text,
            };
            let message = match std::fs::write(&path, contents) {
                Ok(()) => format!("Saved to {}.", path.display()),
                Err(error) => format!("Could not save to {}: {error}", path.display()),
            };
            let _ = view.update(cx, |view, cx| {
                view.browse.exported = Some(message);
                cx.notify();
            });
        })
        .detach();
    }

    fn edit(&mut self, mode: Mode, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.browse.mode = mode;
        self.browse
            .edit
            .update(cx, |field, cx| field.start(text, window, cx));
        cx.notify();
    }

    /// Plays one segment from its track, or stops it if it is playing.
    fn play(&mut self, segment: &Segment, cx: &mut Context<Self>) {
        if self
            .browse
            .playing
            .take()
            .is_some_and(|(id, _)| id == segment.id)
        {
            cx.notify();
            return;
        }
        let state = self.state.read(cx);
        let output = state.settings.output.clone();
        let source = segment.voice.source();
        let track = state
            .library
            .selected
            .as_ref()
            .and_then(|d| d.tracks.iter().find(|t| t.source == source))
            .map(|t| t.audio_path.clone());
        let result = track
            .ok_or_else(|| "this meeting has no audio for that track".to_owned())
            .and_then(|path| {
                let from = segment.span.start.saturating_sub(PLAY_MARGIN);
                let to = segment.span.end() + PLAY_MARGIN;
                opus_file::read_range(&path, from, to).map_err(|e| e.to_string())
            })
            .and_then(|audio| {
                playback::play(
                    &audio.samples,
                    opus_file::RATE,
                    audio.channels,
                    output.as_deref(),
                )
                .map_err(|e| e.to_string())
            });
        match result {
            Ok(playing) => self.browse.playing = Some((segment.id, playing)),
            Err(error) => self.state.update(cx, |state, _| {
                state.problem(format!("could not play: {error}"));
            }),
        }
        cx.notify();
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    pub(crate) fn sidebar(&self, state: &AppState, cx: &Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let library = &state.library;
        let selected = library.selected_id();
        let live = state.recording.as_ref().or(state.last.as_ref());
        let mut items: Vec<AnyElement> = Vec::new();
        if let Some(live) = live {
            let label = if state.is_recording() {
                format!("● Live · meeting {}", live.meeting)
            } else {
                format!("Last recording · meeting {}", live.meeting)
            };
            items.push(
                list_item(palette, "live", label, None, selected.is_none())
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.select(None, cx)))
                    .into_any_element(),
            );
        }
        if library.query.is_empty() {
            for meeting in &library.meetings {
                let id = meeting.id;
                let detail = format!(
                    "{} · {}",
                    format_local(meeting.started_at),
                    state_label(&meeting.state)
                );
                items.push(
                    list_item(
                        palette,
                        format!("meeting-{id}"),
                        meeting_title(meeting),
                        Some(detail),
                        selected == Some(id),
                    )
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.select(Some(id), cx);
                    }))
                    .into_any_element(),
                );
            }
        } else if library.hits.is_empty() {
            items.push(
                palette
                    .muted_text("No matches.")
                    .px_3()
                    .py_2()
                    .into_any_element(),
            );
        } else {
            for (n, hit) in library.hits.iter().enumerate() {
                let id = hit.meeting;
                let at_line = hit.line;
                let title = match at_line {
                    Some((_, start)) => {
                        format!("{} · {}", library.title_of(id), clock(start.as_secs()))
                    }
                    None => library.title_of(id),
                };
                items.push(
                    list_item(
                        palette,
                        format!("hit-{n}"),
                        title,
                        (!hit.snippet.is_empty()).then(|| hit.snippet.clone()),
                        false,
                    )
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.select(Some(id), cx);
                        if let Some((segment, _)) = at_line {
                            view.reveal(segment, cx);
                        }
                    }))
                    .into_any_element(),
                );
            }
        }
        div()
            .w(gpui::relative(0.27))
            .min_w(px(190.))
            .max_w(px(248.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.panel)
            .border_r_1()
            .border_color(palette.line)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Meetings"))
                    .child(self.browse.search.clone()),
            )
            .child(
                div()
                    .id("meetings")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .pb_3()
                    .children(items),
            )
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    pub(crate) fn meeting_view(
        &self,
        state: &AppState,
        detail: &Detail,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = Palette::current(cx);
        let meeting = &detail.meeting;
        let id = meeting.id;
        let mode = self.browse.mode;
        let title: AnyElement = if mode == Mode::RenameMeeting {
            div()
                .w_full()
                .max_w(px(320.))
                .child(self.browse.edit.clone())
                .into_any_element()
        } else {
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(meeting_title(meeting))
                .into_any_element()
        };
        let current_title = meeting.title.clone().unwrap_or_default();
        let paused: Duration = detail.pauses.iter().filter_map(|p| p.length).sum();
        let length = meeting
            .state
            .ended_at()
            .and_then(|end| end.duration_since(meeting.started_at).ok())
            .map(|d| {
                if paused.is_zero() {
                    format!(" · {}", clock(d.as_secs()))
                } else {
                    format!(
                        " · {} ({} paused)",
                        clock(d.as_secs()),
                        clock(paused.as_secs())
                    )
                }
            })
            .unwrap_or_default();

        let mut actions: Vec<AnyElement> = vec![
            palette
                .button(
                    "rename-meeting",
                    "Rename",
                    cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.edit(Mode::RenameMeeting, &current_title, window, cx);
                    }),
                )
                .into_any_element(),
            palette
                .button(
                    "copy-markdown",
                    "Copy Markdown",
                    cx.listener(|view, _: &ClickEvent, _, cx| {
                        view.copy_meeting(Format::Markdown, cx);
                    }),
                )
                .into_any_element(),
            palette
                .button(
                    "copy-text",
                    "Copy text",
                    cx.listener(|view, _: &ClickEvent, _, cx| view.copy_meeting(Format::Text, cx)),
                )
                .into_any_element(),
            palette
                .button(
                    "save-meeting",
                    "Save…",
                    cx.listener(|view, _: &ClickEvent, _, cx| view.save_meeting(cx)),
                )
                .into_any_element(),
        ];
        actions.extend(self.notes_actions(state, detail, cx));
        match &meeting.state {
            MeetingState::Interrupted => actions.push(
                palette
                    .button(
                        "finalise",
                        "Finalise",
                        self.send(Command::ProcessMeeting(id)),
                    )
                    .into_any_element(),
            ),
            MeetingState::Failed { .. } => actions.push(
                palette
                    .button(
                        "retry",
                        "Retry processing",
                        self.send(Command::ProcessMeeting(id)),
                    )
                    .into_any_element(),
            ),
            _ => {}
        }
        let deletable = !matches!(
            meeting.state,
            MeetingState::Recording | MeetingState::Processing { .. }
        );
        if deletable && mode == Mode::ConfirmDelete {
            actions.push(
                palette
                    .button_with_tone(
                        "confirm-delete",
                        "Delete transcript and audio",
                        ButtonTone::Danger,
                        self.send(Command::DeleteMeeting(id)),
                    )
                    .into_any_element(),
            );
            actions.push(Self::cancel_button(cx).into_any_element());
        } else if deletable {
            actions.push(
                palette
                    .button(
                        "delete",
                        "Delete…",
                        cx.listener(|view, _: &ClickEvent, _, cx| {
                            view.browse.mode = Mode::ConfirmDelete;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }

        let failure = match &meeting.state {
            MeetingState::Failed { error, .. } => Some(format!("Processing failed: {error}")),
            MeetingState::Interrupted => {
                Some("The app stopped while recording. Finalise to separate the speakers.".into())
            }
            _ => None,
        };
        let notes_status = notes_status(state, id);

        // Zero minimum sizes keep the column inside the window, so the
        // transcript scrolls instead of growing past the bottom.
        div()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_6()
                    .py_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(title)
                            .child(palette.muted_text(format!(
                                "{}{length} · {}",
                                format_local(meeting.started_at),
                                state_label(&meeting.state)
                            ))),
                    )
                    .child(div().flex().flex_wrap().gap_2().children(actions))
                    .when_some(self.browse.exported.clone(), |heading, text| {
                        heading.child(palette.muted_text(text))
                    })
                    .when_some(notes_status, |heading, (text, warn)| {
                        heading.child(
                            div()
                                .text_sm()
                                .text_color(if warn { palette.amber } else { palette.muted })
                                .child(text),
                        )
                    })
                    .when_some(failure, |heading, text| {
                        heading.child(div().text_sm().text_color(palette.amber).child(text))
                    }),
            )
            .child(self.speakers(detail, cx))
            .child(self.lines(detail, cx))
    }

    /// The button that writes notes, for a ready meeting. A provider that
    /// sends the transcript away names where in its label (D4). Rewriting
    /// edited notes asks first.
    fn notes_actions(
        &self,
        state: &AppState,
        detail: &Detail,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = Palette::current(cx);
        let id = detail.meeting.id;
        if !matches!(detail.meeting.state, MeetingState::Ready { .. })
            || state.writing_notes.contains(&id)
        {
            return Vec::new();
        }
        let Some(provider) = state.settings.notes_provider() else {
            return vec![
                palette
                    .button("setup-notes", "Set up notes…", self.open_settings())
                    .into_any_element(),
            ];
        };
        // The only template this app has.
        let write = Command::WriteNotes {
            meeting: id,
            template: TemplateId::default(),
        };
        if self.browse.mode == Mode::ConfirmRewrite {
            return vec![
                palette
                    .button_with_tone(
                        "confirm-rewrite",
                        "Replace my edited notes",
                        ButtonTone::Danger,
                        Self::send_then_reset(write, cx),
                    )
                    .into_any_element(),
                Self::cancel_button(cx).into_any_element(),
            ];
        }
        let label = if !provider.stays_on_device() {
            format!("Send to {}", provider.kind().name())
        } else if detail.notes.is_some() {
            "Rewrite notes".to_owned()
        } else {
            "Write notes".to_owned()
        };
        let edited = detail.notes.as_ref().is_some_and(|notes| notes.edited);
        let button = if edited {
            palette.button(
                "write-notes",
                label,
                cx.listener(|view, _: &ClickEvent, _, cx| {
                    view.browse.mode = Mode::ConfirmRewrite;
                    cx.notify();
                }),
            )
        } else {
            palette.button("write-notes", label, self.send(write))
        };
        vec![button.into_any_element()]
    }

    /// The meeting's notes, each kind under its heading, with who wrote
    /// them. Each note can be edited in place.
    fn notes_card(&self, notes: &Notes, cx: &Context<Self>) -> AnyElement {
        let palette = Palette::current(cx);
        let edited = if notes.edited { ", then edited" } else { "" };
        let mut card = palette
            .card()
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .mb_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Notes"))
                    .child(palette.muted_text(format!("Written by {}{edited}", notes.author))),
            );
        for kind in NoteKind::ALL {
            let mut items = notes.of_kind(kind).peekable();
            if items.peek().is_none() {
                continue;
            }
            let mut section = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(palette.muted_text(kind.heading()));
            for note in items {
                let id = note.id;
                let row = div().flex().items_start().gap_2().child("•");
                let row = if self.browse.mode == Mode::EditNote(id) {
                    row.child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(self.browse.edit.clone())
                            .child(palette.muted_text(
                                "Enter saves. Clear the text to remove the note. Esc cancels.",
                            )),
                    )
                } else {
                    let text = note.text.clone();
                    row.child(div().flex_1().min_w(px(0.)).child(note.text.clone()))
                        .child(palette.button(
                            format!("edit-note-{id}"),
                            "Edit",
                            cx.listener(move |view, _: &ClickEvent, window, cx| {
                                view.edit(Mode::EditNote(id), &text, window, cx);
                            }),
                        ))
                };
                section = section.child(row);
            }
            card = card.child(section);
        }
        card.into_any_element()
    }

    fn cancel_button(cx: &Context<Self>) -> impl IntoElement {
        Palette::current(cx).button(
            "cancel",
            "Cancel",
            cx.listener(|view, _: &ClickEvent, _, cx| {
                view.browse.mode = Mode::Normal;
                cx.notify();
            }),
        )
    }

    fn speakers(&self, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let mode = self.browse.mode;
        let mut chips: Vec<AnyElement> = Vec::new();
        for speaker in &detail.speakers {
            let id = speaker.id;
            let name = speaker_name(speaker);
            let mut chip = palette.card().flex().items_center().gap_1().px_2().py_1();
            chip = match mode {
                Mode::RenameSpeaker(editing) if editing == id => {
                    chip.child(div().w(px(180.)).child(self.browse.edit.clone()))
                }
                Mode::Merge(from) if from == id => chip
                    .child(
                        div()
                            .text_color(palette.amber)
                            .child(format!("Merge {name} into…")),
                    )
                    .child(Self::cancel_button(cx)),
                Mode::Merge(from) => chip.child(palette.button(
                    format!("merge-into-{id}"),
                    format!("Into {name}"),
                    Self::send_then_reset(Command::MergeSpeakers { from, into: id }, cx),
                )),
                _ => {
                    let current = speaker.name.clone().unwrap_or_default();
                    chip.child(div().text_color(palette.remote).child(name))
                        .child(palette.button(
                            format!("rename-{id}"),
                            "Rename",
                            cx.listener(move |view, _: &ClickEvent, window, cx| {
                                view.edit(Mode::RenameSpeaker(id), &current, window, cx);
                            }),
                        ))
                        .when(detail.speakers.len() > 1, |chip| {
                            chip.child(palette.button(
                                format!("merge-{id}"),
                                "Merge…",
                                cx.listener(move |view, _: &ClickEvent, _, cx| {
                                    view.browse.mode = Mode::Merge(id);
                                    cx.notify();
                                }),
                            ))
                        })
                }
            };
            chips.push(chip.into_any_element());
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_6()
            .pb_3()
            .border_b_1()
            .border_color(palette.line)
            .child(palette.muted_text(if detail.speakers.is_empty() {
                "No remote speakers yet."
            } else {
                "Speakers"
            }))
            .children(chips)
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    fn lines(&self, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let palette = Palette::current(cx);
        let mode = self.browse.mode;
        let playing = self
            .browse
            .playing
            .as_ref()
            .filter(|(_, p)| !p.is_finished())
            .map(|(id, _)| *id);
        // A pause with no length is still going on, or the app stopped
        // during it.
        let open_pause = if detail.meeting.state == MeetingState::Recording {
            "Paused now"
        } else {
            "Paused until the app stopped"
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in transcript::rows(&detail.segments, &detail.pauses) {
            let segment = match row {
                Row::Line(segment) => segment,
                Row::Pause(pause) => {
                    rows.push(pause_mark(pause, open_pause, palette));
                    continue;
                }
            };
            let id = segment.id;
            let remote = matches!(segment.voice, Voice::Remote(_));
            let color = if remote { palette.remote } else { palette.me };
            let play_segment = segment.clone();
            let who = div()
                .id(format!("who-{id}"))
                .w(px(88.))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .truncate()
                .child(detail.voice_name(segment.voice))
                .when(remote && detail.speakers.len() > 1, |who| {
                    who.cursor_pointer()
                        .hover(gpui::Styled::underline)
                        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                            view.browse.mode = Mode::Move(id);
                            cx.notify();
                        }))
                });
            let revealed = self.browse.revealed == Some(id);
            rows.push(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.line)
                    .when(revealed, |row| row.rounded_md().bg(palette.selected))
                    .child(palette.button(
                        format!("play-{id}"),
                        if playing == Some(id) { "■" } else { "▶" },
                        cx.listener(move |view, _: &ClickEvent, _, cx| {
                            view.play(&play_segment, cx);
                        }),
                    ))
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .text_sm()
                            .text_color(palette.muted)
                            .child(clock(segment.span.start.as_secs())),
                    )
                    .child(who)
                    .child(div().flex_1().min_w(px(0.)).child(segment.text.clone()))
                    .into_any_element(),
            );
            if mode == Mode::Move(id) {
                let current = match segment.voice {
                    Voice::Remote(speaker) => speaker,
                    Voice::Me => None,
                };
                let targets: Vec<AnyElement> = detail
                    .speakers
                    .iter()
                    .filter(|s| Some(s.id) != current)
                    .map(|s| {
                        palette
                            .button(
                                format!("move-{id}-{}", s.id),
                                speaker_name(s),
                                Self::send_then_reset(
                                    Command::MoveSegment {
                                        segment: id,
                                        speaker: s.id,
                                    },
                                    cx,
                                ),
                            )
                            .into_any_element()
                    })
                    .collect();
                rows.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_2()
                        .child(palette.muted_text("Move this line to"))
                        .children(targets)
                        .child(Self::cancel_button(cx))
                        .into_any_element(),
                );
            }
        }
        // First, so `reveal` counts it.
        let notes = detail
            .notes
            .as_ref()
            .map(|notes| self.notes_card(notes, cx));
        div()
            .id("transcript")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.browse.scroll)
            .px_6()
            .py_4()
            .flex()
            .flex_col()
            .children(notes)
            .when(rows.is_empty(), |transcript| {
                transcript.child(
                    palette
                        .card()
                        .p_4()
                        .child(palette.muted_text("No transcript yet.")),
                )
            })
            .children(rows)
    }

    /// Sends a command and leaves the current mode.
    fn send_then_reset(
        command: Command,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.command(command.clone());
            view.browse.mode = Mode::Normal;
            cx.notify();
        })
    }
}

fn list_item(
    palette: &Palette,
    id: impl Into<gpui::SharedString>,
    title: String,
    detail: Option<String>,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(gpui::transparent_black())
        .when(selected, |d| {
            d.bg(palette.selected).border_color(palette.line)
        })
        .hover(|style| style.bg(palette.button_hover))
        .cursor_pointer()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(title),
        )
        .when_some(detail, |d, detail| {
            d.child(
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .line_clamp(2)
                    .child(detail),
            )
        })
}

/// What is happening with the meeting's notes, if anything worth saying,
/// and whether it is a warning. While notes are written by a provider that
/// sends the transcript away, it says where it went (D4).
fn notes_status(state: &AppState, meeting: MeetingId) -> Option<(String, bool)> {
    if state.writing_notes.contains(&meeting) {
        let text = match state.settings.notes_provider() {
            Some(provider) if provider.stays_on_device() => format!(
                "Writing notes with {} on this device…",
                provider.kind().name()
            ),
            Some(provider) => format!(
                "Writing notes with {}. The transcript was sent to {}.",
                provider.kind().name(),
                provider.kind().company().unwrap_or("another computer")
            ),
            None => "Writing notes…".to_owned(),
        };
        return Some((text, false));
    }
    state
        .notes_failure
        .as_ref()
        .filter(|failure| failure.meeting == meeting)
        .map(|failure| {
            (
                format!("Notes could not be written: {}", failure.error),
                true,
            )
        })
}

fn state_label(state: &MeetingState) -> &'static str {
    match state {
        MeetingState::Recording => "recording",
        MeetingState::Interrupted => "interrupted",
        MeetingState::Processing { .. } => "processing",
        MeetingState::Ready { .. } => "ready",
        MeetingState::Failed { .. } => "failed",
    }
}
