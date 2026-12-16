use gpui_kit::component::{Theme, ThemeColor, ThemeMode};
use gpui_kit::{App, Global, Hsla, Window, WindowAppearance, px, rgb};

pub const FONT_SIZE: f32 = 13.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub paper: Hsla,
    pub surface: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
    pub connected: Hsla,
    pub connecting: Hsla,
    pub error: Hsla,
    pub focus: Hsla,
    pub hover: Hsla,
    pub scrim: Hsla,
}

impl Global for Tokens {}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

impl Tokens {
    pub fn light() -> Self {
        let ink = hex(0x18202b);
        Self {
            paper: hex(0xeef1f4),
            surface: hex(0xf8fafc),
            ink,
            muted: hex(0x5b6676),
            line: hex(0xd3d9e1),
            connected: hex(0x1f8a70),
            connecting: hex(0xb07d16),
            error: hex(0xb4413c),
            focus: hex(0x2f6fdb),
            hover: ink.alpha(0.05),
            scrim: hex(0x0c1016).alpha(0.32),
        }
    }

    pub fn dark() -> Self {
        let ink = hex(0xe6eaf0);
        Self {
            paper: hex(0x12171e),
            surface: hex(0x1a212b),
            ink,
            muted: hex(0x8c97a6),
            line: hex(0x2a3340),
            connected: hex(0x3fbf9a),
            connecting: hex(0xe0a93a),
            error: hex(0xe06a63),
            focus: hex(0x6ea0ff),
            hover: ink.alpha(0.06),
            scrim: hex(0x000000).alpha(0.5),
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        if mode.is_dark() {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

pub fn paint(colors: &mut ThemeColor, tokens: &Tokens) {
    let t = tokens;
    colors.background = t.paper;
    colors.foreground = t.ink;
    colors.border = t.line;
    colors.input = t.line;
    colors.ring = t.focus;
    colors.caret = t.ink;
    colors.selection = t.focus.alpha(0.3);
    colors.muted = t.hover;
    colors.muted_foreground = t.muted;
    colors.popover = t.surface;
    colors.popover_foreground = t.ink;
    colors.accent = t.hover;
    colors.accent_foreground = t.ink;
    colors.link = t.focus;
    colors.link_hover = t.focus;
    colors.link_active = t.focus;
    colors.overlay = t.scrim;
    colors.title_bar = t.paper;
    colors.title_bar_border = t.line;
    colors.window_border = t.line;
    colors.scrollbar_thumb = t.muted.alpha(0.5);
    colors.scrollbar_thumb_hover = t.muted;

    let primary_hover = t.paper.blend(t.ink.alpha(0.86));
    colors.primary = t.ink;
    colors.primary_foreground = t.paper;
    colors.primary_hover = primary_hover;
    colors.primary_active = primary_hover;
    colors.button_primary = t.ink;
    colors.button_primary_foreground = t.paper;
    colors.button_primary_hover = primary_hover;
    colors.button_primary_active = primary_hover;

    let secondary_hover = t.surface.blend(t.ink.alpha(0.05));
    colors.secondary = t.surface;
    colors.secondary_foreground = t.ink;
    colors.secondary_hover = secondary_hover;
    colors.secondary_active = secondary_hover;
    colors.button = t.surface;
    colors.button_foreground = t.ink;
    colors.button_hover = secondary_hover;
    colors.button_active = secondary_hover;
    colors.button_secondary = t.surface;
    colors.button_secondary_foreground = t.ink;
    colors.button_secondary_hover = secondary_hover;
    colors.button_secondary_active = secondary_hover;

    colors.danger = t.error;
    colors.danger_foreground = t.paper;
    colors.danger_hover = t.error;
    colors.danger_active = t.error;
    colors.button_danger = t.error;
    colors.button_danger_foreground = t.paper;
    colors.button_danger_hover = t.error;
    colors.button_danger_active = t.error;

    colors.success = t.connected;
    colors.success_foreground = t.paper;
    colors.success_hover = t.connected;
    colors.success_active = t.connected;
    colors.warning = t.connecting;
    colors.warning_foreground = t.paper;
    colors.warning_hover = t.connecting;
    colors.warning_active = t.connecting;
    colors.info = t.focus;
    colors.info_foreground = t.paper;
    colors.info_hover = t.focus;
    colors.info_active = t.focus;
}

pub fn apply(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    let tokens = Tokens::for_mode(mode);
    Theme::update(cx, |theme| {
        paint(&mut theme.colors, &tokens);
        theme.font_size = px(FONT_SIZE);
    });
    cx.set_global(tokens);
}

pub fn apply_appearance(appearance: WindowAppearance, cx: &mut App) {
    apply(appearance.into(), cx);
}

pub fn init(cx: &mut App) {
    apply_appearance(cx.window_appearance(), cx);
}

pub fn follow_appearance(window: &mut Window, cx: &mut App) {
    apply_appearance(window.appearance(), cx);
    window
        .observe_window_appearance(|window, cx| apply_appearance(window.appearance(), cx))
        .detach();
}
