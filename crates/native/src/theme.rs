//! The desktop palettes and shared GPUI surfaces and controls.

use std::sync::LazyLock;

use gpui::{
    App, ClickEvent, Div, Global, Rgba, SharedString, Stateful, Window, WindowAppearance, div,
    prelude::*, rgb,
};

use crate::settings::ThemeMode;

impl Global for ThemeMode {}

pub fn apply(mode: ThemeMode, cx: &mut App) {
    cx.set_global(mode);
    cx.set_window_appearance(Some(match mode {
        ThemeMode::Light => WindowAppearance::Light,
        ThemeMode::Dark => WindowAppearance::Dark,
    }));
    cx.refresh_windows();
}

pub struct Palette {
    pub bg: Rgba,
    pub panel: Rgba,
    pub line: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub red: Rgba,
    pub amber: Rgba,
    pub accent: Rgba,
    pub me: Rgba,
    pub remote: Rgba,
    pub button_hover: Rgba,
    pub selected: Rgba,
    button_bg: Rgba,
    accent_hover: Rgba,
    on_accent: Rgba,
    danger_hover: Rgba,
    on_danger: Rgba,
}

static DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    bg: rgb(0x0011_1722),
    panel: rgb(0x0019_2232),
    line: rgb(0x002d_3a50),
    text: rgb(0x00ed_f2fa),
    muted: rgb(0x00a4_b1c6),
    red: rgb(0x00ff_929f),
    amber: rgb(0x00ff_ca7c),
    accent: rgb(0x00a4_b7ff),
    me: rgb(0x00b8_c8ff),
    remote: rgb(0x008e_e2c4),
    button_hover: rgb(0x0034_435e),
    selected: rgb(0x0028_365c),
    button_bg: rgb(0x0025_3146),
    accent_hover: rgb(0x00c0_cdff),
    on_accent: rgb(0x0015_2040),
    danger_hover: rgb(0x00ff_b4bd),
    on_danger: rgb(0x003b_1620),
});

static LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    bg: rgb(0x00f6_f8fc),
    panel: rgb(0x00ff_ffff),
    line: rgb(0x00cf_d7e7),
    text: rgb(0x0018_243a),
    muted: rgb(0x004a_596e),
    red: rgb(0x00a3_213e),
    amber: rgb(0x0080_510b),
    accent: rgb(0x0038_4dc0),
    me: rgb(0x0030_469e),
    remote: rgb(0x0019_644d),
    button_hover: rgb(0x00d9_e1f1),
    selected: rgb(0x00e1_e8ff),
    button_bg: rgb(0x00e8_edf6),
    accent_hover: rgb(0x002c_3ea4),
    on_accent: rgb(0x00ff_ffff),
    danger_hover: rgb(0x0084_1a32),
    on_danger: rgb(0x00ff_ffff),
});

#[derive(Clone, Copy)]
pub enum ButtonTone {
    Neutral,
    Primary,
    Danger,
}

impl Palette {
    pub fn current(cx: &App) -> &'static Self {
        match cx.global::<ThemeMode>() {
            ThemeMode::Light => &LIGHT,
            ThemeMode::Dark => &DARK,
        }
    }

    pub fn card(&self) -> Div {
        div()
            .rounded_lg()
            .border_1()
            .border_color(self.line)
            .bg(self.panel)
    }

    pub fn muted_text(&self, text: impl Into<SharedString>) -> Div {
        div().text_sm().text_color(self.muted).child(text.into())
    }

    pub fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        self.button_with_tone(id, label, ButtonTone::Neutral, on_click)
    }

    pub fn button_with_tone(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: ButtonTone,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let (fill, hover, text) = match tone {
            ButtonTone::Neutral => (self.button_bg, self.button_hover, self.text),
            ButtonTone::Primary => (self.accent, self.accent_hover, self.on_accent),
            ButtonTone::Danger => (self.red, self.danger_hover, self.on_danger),
        };
        let id: SharedString = id.into();
        div()
            .id(id)
            .flex_none()
            .px_3()
            .py_1()
            .rounded_md()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(text)
            .bg(fill)
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(fill))
            .cursor_pointer()
            .child(label.into())
            .on_click(on_click)
    }
}
