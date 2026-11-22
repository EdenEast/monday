//! Browsing and labelling (delivery step 6): the meeting list and search in
//! a sidebar, and the selected meeting's transcript with its speakers.
//!
//! Every change goes to the engine as a [`Command`]; the store is re-read
//! when the engine reports it (`MeetingChanged`, `MeetingDeleted`).

use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, ScrollHandle, Subscription, Window, div, prelude::*,
    px,
};
use monday_core::Command;
use monday_core::audio::{opus_file, playback};
use monday_core::meeting::{
    MeetingId, MeetingState, Segment, SegmentId, SpeakerId, Voice, format_utc,
};

use crate::library::{Detail, meeting_title, speaker_name};
use crate::state::{AppState, clock};
use crate::text_field::{FieldEvent, TextField};
use crate::window::{MainView, button, palette};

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
}

pub struct Browse {
    pub search: Entity<TextField>,
    pub edit: Entity<TextField>,
    pub mode: Mode,
    pub playing: Option<(SegmentId, playback::Playback)>,
    /// A line opened from a search hit: scrolled to and highlighted.
    pub revealed: Option<SegmentId>,
    pub scroll: ScrollHandle,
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
        self.state.update(cx, |state, cx| {
            if let Err(error) = state.library.select(meeting) {
                state.problem(error.to_string());
            }
            cx.notify();
        });
    }

    /// Scrolls the selected meeting to a segment and highlights it.
    fn reveal(&mut self, segment: SegmentId, cx: &mut Context<Self>) {
        let index = self
            .state
            .read(cx)
            .library
            .selected
            .as_ref()
            .and_then(|d| d.segments.iter().position(|s| s.id == segment));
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

    pub(crate) fn sidebar(&self, state: &AppState, cx: &Context<Self>) -> impl IntoElement {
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
                list_item("live", label, None, selected.is_none())
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.select(None, cx)))
                    .into_any_element(),
            );
        }
        if library.query.is_empty() {
            for meeting in &library.meetings {
                let id = meeting.id;
                let detail = format!(
                    "{} · {}",
                    format_utc(meeting.started_at),
                    state_label(&meeting.state)
                );
                items.push(
                    list_item(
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
            items.push(muted("No matches.").into_any_element());
        } else {
            for (n, hit) in library.hits.iter().enumerate() {
                let id = hit.meeting;
                let title = format!("{} · {}", library.title_of(id), clock(hit.start.as_secs()));
                let segment = hit.segment;
                items.push(
                    list_item(format!("hit-{n}"), title, Some(hit.snippet.clone()), false)
                        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                            view.select(Some(id), cx);
                            view.reveal(segment, cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        div()
            .w(px(270.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(palette::line())
            .child(div().p_2().child(self.browse.search.clone()))
            .child(
                div()
                    .id("meetings")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(items),
            )
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    pub(crate) fn meeting_view(&self, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let meeting = &detail.meeting;
        let id = meeting.id;
        let mode = self.browse.mode;
        let title: AnyElement = if mode == Mode::RenameMeeting {
            div()
                .w(px(320.))
                .child(self.browse.edit.clone())
                .into_any_element()
        } else {
            div()
                .text_lg()
                .child(meeting_title(meeting))
                .into_any_element()
        };
        let current_title = meeting.title.clone().unwrap_or_default();
        let length = meeting
            .state
            .ended_at()
            .and_then(|end| end.duration_since(meeting.started_at).ok())
            .map(|d| format!(" · {}", clock(d.as_secs())))
            .unwrap_or_default();

        let mut actions: Vec<AnyElement> = vec![
            button(
                "rename-meeting",
                "Rename",
                cx.listener(move |view, _: &ClickEvent, window, cx| {
                    view.edit(Mode::RenameMeeting, &current_title, window, cx);
                }),
            )
            .into_any_element(),
        ];
        match &meeting.state {
            MeetingState::Interrupted => actions.push(
                button(
                    "finalise",
                    "Finalise",
                    self.send(Command::ProcessMeeting(id)),
                )
                .into_any_element(),
            ),
            MeetingState::Failed { .. } => actions.push(
                button(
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
                button(
                    "confirm-delete",
                    "Delete transcript and audio",
                    self.send(Command::DeleteMeeting(id)),
                )
                .into_any_element(),
            );
            actions.push(Self::cancel_button(cx).into_any_element());
        } else if deletable {
            actions.push(
                button(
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
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .pt_3()
                    .child(title)
                    .child(div().flex_1())
                    .children(actions),
            )
            .child(
                div()
                    .px_4()
                    .text_sm()
                    .text_color(palette::muted())
                    .child(format!(
                        "{}{length} · {}",
                        format_utc(meeting.started_at),
                        state_label(&meeting.state)
                    )),
            )
            .when_some(failure, |d, text| {
                d.child(div().px_4().pt_1().text_color(palette::amber()).child(text))
            })
            .child(self.speakers(detail, cx))
            .child(self.lines(detail, cx))
    }

    fn cancel_button(cx: &Context<Self>) -> impl IntoElement {
        button(
            "cancel",
            "Cancel",
            cx.listener(|view, _: &ClickEvent, _, cx| {
                view.browse.mode = Mode::Normal;
                cx.notify();
            }),
        )
    }

    fn speakers(&self, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let mode = self.browse.mode;
        let mut chips: Vec<AnyElement> = Vec::new();
        for speaker in &detail.speakers {
            let id = speaker.id;
            let name = speaker_name(speaker);
            let mut chip = div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(palette::panel());
            chip = match mode {
                Mode::RenameSpeaker(editing) if editing == id => {
                    chip.child(div().w(px(180.)).child(self.browse.edit.clone()))
                }
                Mode::Merge(from) if from == id => chip
                    .child(
                        div()
                            .text_color(palette::amber())
                            .child(format!("Merge {name} into…")),
                    )
                    .child(Self::cancel_button(cx)),
                Mode::Merge(from) => chip.child(button(
                    format!("merge-into-{id}"),
                    format!("Into {name}"),
                    Self::send_then_reset(Command::MergeSpeakers { from, into: id }, cx),
                )),
                _ => {
                    let current = speaker.name.clone().unwrap_or_default();
                    chip.child(div().text_color(palette::remote()).child(name))
                        .child(button(
                            format!("rename-{id}"),
                            "Rename",
                            cx.listener(move |view, _: &ClickEvent, window, cx| {
                                view.edit(Mode::RenameSpeaker(id), &current, window, cx);
                            }),
                        ))
                        .when(detail.speakers.len() > 1, |chip| {
                            chip.child(button(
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
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(palette::line())
            .child(muted(if detail.speakers.is_empty() {
                "No remote speakers yet."
            } else {
                "Speakers:"
            }))
            .children(chips)
    }

    #[expect(clippy::too_many_lines, reason = "one declarative layout")]
    fn lines(&self, detail: &Detail, cx: &Context<Self>) -> impl IntoElement {
        let mode = self.browse.mode;
        let playing = self
            .browse
            .playing
            .as_ref()
            .filter(|(_, p)| !p.is_finished())
            .map(|(id, _)| *id);
        let mut rows: Vec<AnyElement> = Vec::new();
        for segment in &detail.segments {
            let id = segment.id;
            let remote = matches!(segment.voice, Voice::Remote(_));
            let color = if remote {
                palette::remote()
            } else {
                palette::me()
            };
            let play_segment = segment.clone();
            let who = div()
                .id(format!("who-{id}"))
                .w(px(96.))
                .flex_none()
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
                    .flex()
                    .items_start()
                    .gap_3()
                    .rounded_md()
                    .when(revealed, |row| row.bg(palette::button()))
                    .child(button(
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
                            .text_color(palette::muted())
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
                        button(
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
                        .items_center()
                        .gap_2()
                        .pl(px(170.))
                        .child(muted("Move this line to:"))
                        .children(targets)
                        .child(Self::cancel_button(cx))
                        .into_any_element(),
                );
            }
        }
        if rows.is_empty() {
            rows.push(muted("No transcript.").into_any_element());
        }
        div()
            .id("transcript")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.browse.scroll)
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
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
    id: impl Into<gpui::SharedString>,
    title: String,
    detail: Option<String>,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(palette::line())
        .when(selected, |d| d.bg(palette::button()))
        .hover(|style| style.bg(palette::button_hover()))
        .cursor_pointer()
        .child(div().truncate().child(title))
        .when_some(detail, |d, detail| {
            d.child(
                div()
                    .text_sm()
                    .text_color(palette::muted())
                    .line_clamp(2)
                    .child(detail),
            )
        })
}

fn muted(text: impl Into<gpui::SharedString>) -> impl IntoElement {
    div()
        .text_sm()
        .text_color(palette::muted())
        .child(text.into())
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
