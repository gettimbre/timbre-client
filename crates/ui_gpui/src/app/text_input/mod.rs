//! Focusable GPUI text input view (`TextInput`) wrapping [`TextInputState`].

mod buffer;

pub use buffer::{TextInputAction, TextInputState};

use crate::theme::tokens_for_with_palette;
use gpui::{
    Context, FocusHandle, KeyDownEvent, MouseDownEvent, Render, SharedString, Subscription, Window,
    div, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Callback invoked whenever the input value changes or is submitted.
pub type TextCallback = Arc<dyn Fn(&str, &mut Window, &mut gpui::App) + Send + Sync>;
/// Callback invoked when the user presses Escape inside a text input.
pub type EscapeCallback = Arc<dyn Fn(&mut Window, &mut gpui::App) + Send + Sync>;

/// Focusable GPUI text input view wrapping [`TextInputState`].
pub struct TextInput {
    id: SharedString,
    focus: FocusHandle,
    state: TextInputState,
    theme: ThemeMode,
    song_palette: Option<SmokedPalette>,
    radius_px: f32,
    embedded: bool,
    on_change: Option<TextCallback>,
    on_submit: Option<TextCallback>,
    on_escape: Option<EscapeCallback>,
    _focus_subs: [Subscription; 2],
}

impl TextInput {
    /// Construct a GPUI text input view.
    #[expect(
        clippy::too_many_arguments,
        reason = "configures input identity, placeholder, initial value, masking, theme, radius, and focus listeners"
    )]
    pub fn new(
        id: impl Into<SharedString>,
        placeholder: impl Into<String>,
        initial: impl Into<String>,
        masked: bool,
        theme: ThemeMode,
        radius_px: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let on_focus = cx.on_focus(&focus, window, |_, _, cx| cx.notify());
        let on_blur = cx.on_blur(&focus, window, |_, _, cx| cx.notify());
        Self {
            id: id.into(),
            focus,
            state: TextInputState::with_value(placeholder, initial, masked),
            theme,
            song_palette: None,
            radius_px,
            embedded: false,
            on_change: None,
            on_submit: None,
            on_escape: None,
            _focus_subs: [on_focus, on_blur],
        }
    }

    /// Render without an outer box border or background (for embedding inside Search).
    pub fn set_embedded(&mut self, embedded: bool) {
        self.embedded = embedded;
    }

    /// Attach a callback fired whenever the text changes.
    pub fn set_on_change(&mut self, cb: TextCallback) {
        self.on_change = Some(cb);
    }

    /// Attach a callback fired when the user presses Enter.
    pub fn set_on_submit(&mut self, cb: TextCallback) {
        self.on_submit = Some(cb);
    }

    /// Attach a callback fired when the user presses Escape (for returning root focus).
    pub fn set_on_escape(&mut self, cb: EscapeCallback) {
        self.on_escape = Some(cb);
    }

    /// Focus handle for checking focus state or programmatically focusing this input.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Returns `true` when this text input currently has keyboard focus.
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Borrow the underlying text value.
    pub fn value(&self) -> &str {
        self.state.value()
    }

    /// Replace the current text value and repaint.
    pub fn set_value(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        self.state.set_value(next);
        cx.notify();
    }

    /// Update theme and repaint only if changed.
    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.set_theme_and_palette(theme, self.song_palette, cx);
    }

    /// Update theme and song palette, repainting only if changed.
    pub fn set_theme_and_palette(
        &mut self,
        theme: ThemeMode,
        song_palette: Option<SmokedPalette>,
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && self.song_palette == song_palette {
            return;
        }
        self.theme = theme;
        self.song_palette = song_palette;
        cx.notify();
    }

    /// Update masked mode and placeholder and repaint.
    pub fn configure(
        &mut self,
        placeholder: impl Into<String>,
        masked: bool,
        cx: &mut Context<Self>,
    ) {
        self.state.set_placeholder(placeholder);
        self.state.set_masked(masked);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        if ctrl_or_cmd && event.keystroke.key.eq_ignore_ascii_case("k") {
            return;
        }
        let clipboard = if ctrl_or_cmd && event.keystroke.key.eq_ignore_ascii_case("v") {
            cx.read_from_clipboard().and_then(|item| item.text())
        } else {
            None
        };

        let action = self.state.handle_key(
            &event.keystroke.key,
            event.keystroke.key_char.as_deref(),
            ctrl_or_cmd,
            clipboard.as_deref(),
        );
        cx.stop_propagation();
        cx.notify();

        // Defer callbacks until after GPUI releases this `TextInput` entity lease so
        // parent handlers can safely read or update inputs via `sync_leaf_views`.
        match action {
            TextInputAction::Changed => {
                if let Some(cb) = self.on_change.clone() {
                    let val = self.state.value().to_owned();
                    window.defer(cx, move |window, cx| cb(&val, window, cx));
                }
            }
            TextInputAction::Submit => {
                if let Some(cb) = self.on_submit.clone() {
                    let val = self.state.value().to_owned();
                    window.defer(cx, move |window, cx| cb(&val, window, cx));
                }
            }
            TextInputAction::Escape => {
                if let Some(cb) = self.on_escape.clone() {
                    window.defer(cx, move |window, cx| cb(window, cx));
                } else {
                    window.blur();
                }
            }
            TextInputAction::None => {}
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for_with_palette(self.theme, self.song_palette);
        let focused = self.focus.is_focused(window);
        let empty = self.state.value().is_empty();
        let (before, after) = self.state.display_segments();
        let all_selected = self.state.is_all_selected();
        let placeholder = self.state.placeholder().to_owned();
        let focus_clone = self.focus.clone();

        let base = div()
            .id(self.id.clone())
            .track_focus(&self.focus)
            .w_full()
            .h(px(36.0))
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor_text()
            .on_mouse_down(
                gpui::MouseButton::Left,
                move |_: &MouseDownEvent, window, cx| {
                    focus_clone.focus(window);
                    cx.stop_propagation();
                },
            )
            .on_key_down(cx.listener(Self::on_key_down));

        let framed = if self.embedded {
            base
        } else {
            base.px(px(12.0))
                .rounded(px(self.radius_px))
                .border_1()
                .border_color(if focused {
                    tokens.accent
                } else {
                    tokens.line_hi
                })
                .bg(tokens.pane_card)
        };

        framed.child(if empty {
            div()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_sm()
                .text_color(tokens.ink_faint)
                .when(focused, |row| {
                    row.child(
                        div()
                            .w(px(1.5))
                            .h(px(15.0))
                            .mr(px(2.0))
                            .flex_shrink_0()
                            .bg(tokens.accent),
                    )
                })
                .child(placeholder)
        } else {
            div()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_sm()
                .text_color(tokens.ink_primary)
                .when(all_selected, |row| row.bg(tokens.active_fill))
                .child(before)
                .when(focused, |row| {
                    row.child(
                        div()
                            .w(px(1.5))
                            .h(px(15.0))
                            .flex_shrink_0()
                            .bg(tokens.accent),
                    )
                })
                .child(after)
        })
    }
}
