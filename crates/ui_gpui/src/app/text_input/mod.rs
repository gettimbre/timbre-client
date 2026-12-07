//! Focusable GPUI text input view (`TextInput`) wrapping [`TextInputState`].

mod buffer;

pub use buffer::{TextInputAction, TextInputState};

use crate::theme::tokens_for_with_palette;
use buffer::{is_handled_input_key, is_key_c, is_key_k, is_key_v, is_key_x};
use gpui::{
    ClipboardItem, Context, FocusHandle, Hsla, KeyDownEvent, MouseDownEvent, Render, SharedString,
    Subscription, TextRun, Window, canvas, div, prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;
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
    scroll_x: f32,
    text_origin_x: Rc<Cell<f32>>,
    viewport_width: Rc<Cell<f32>>,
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
        let on_blur = cx.on_blur(&focus, window, |this, _, cx| {
            this.state.clear_selection();
            cx.notify();
        });
        Self {
            id: id.into(),
            focus,
            state: TextInputState::with_value(placeholder, initial, masked),
            theme,
            song_palette: None,
            radius_px,
            embedded: false,
            scroll_x: 0.0,
            text_origin_x: Rc::new(Cell::new(0.0)),
            viewport_width: Rc::new(Cell::new(0.0)),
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
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        // On European Windows layouts, AltGr arrives as Ctrl+Alt with a printable `key_char`.
        let alt_gr = mods.control && mods.alt && key_char.is_some();
        if mods.alt && !alt_gr {
            // Let system combos like Alt+F4 / Alt+Space propagate to the OS handler.
            return;
        }
        let ctrl_or_cmd = (mods.control && !alt_gr) || mods.platform;
        if ctrl_or_cmd && is_key_k(key) {
            return;
        }
        if ctrl_or_cmd && is_key_c(key) {
            if let Some(text) = self.state.copy_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            cx.stop_propagation();
            return;
        }
        if ctrl_or_cmd && is_key_x(key) {
            if let Some(text) = self.state.cut_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.notify();
                if let Some(cb) = self.on_change.clone() {
                    let val = self.state.value().to_owned();
                    window.defer(cx, move |window, cx| cb(&val, window, cx));
                }
            }
            cx.stop_propagation();
            return;
        }
        let clipboard = if ctrl_or_cmd && is_key_v(key) {
            cx.read_from_clipboard().and_then(|item| item.text())
        } else {
            None
        };

        if !is_handled_input_key(key, key_char, ctrl_or_cmd) {
            return;
        }
        let action = self
            .state
            .handle_key(key, key_char, ctrl_or_cmd, clipboard.as_deref());
        cx.stop_propagation();
        cx.notify();

        // Defer callbacks until after GPUI releases this `TextInput` entity lease so
        // parent handlers can safely read or update inputs via `sync_leaf_views`.
        match action {
            TextInputAction::Changed => self.defer_text_cb(self.on_change.as_ref(), window, cx),
            TextInputAction::Submit => self.defer_text_cb(self.on_submit.as_ref(), window, cx),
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

    fn defer_text_cb(
        &self,
        slot: Option<&TextCallback>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cb) = slot.cloned() {
            let val = self.state.value().to_owned();
            window.defer(cx, move |window, cx| cb(&val, window, cx));
        }
    }

    fn on_mouse_down_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window);
        self.state.clear_selection();
        let (before, after) = self.state.display_segments();
        let full = format!("{before}{after}");
        if !full.is_empty() {
            let rel_x =
                (f32::from(event.position.x) - self.text_origin_x.get() + self.scroll_x).max(0.0);
            let shaped = shape_input_text(&full, window);
            let byte_idx = shaped.closest_index_for_x(px(rel_x));
            let char_idx = full
                .get(..byte_idx)
                .map_or_else(|| full.chars().count(), |prefix| prefix.chars().count());
            self.state.set_cursor(char_idx);
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn update_horizontal_scroll(&mut self, before: &str, after: &str, window: &Window) {
        let viewport_w = self.viewport_width.get();
        if self.state.value().is_empty() || viewport_w <= 16.0 {
            self.scroll_x = 0.0;
            return;
        }
        let caret_x = if before.is_empty() {
            0.0
        } else {
            f32::from(shape_input_text(before, window).width)
        };
        let full = format!("{before}{after}");
        let total_w = f32::from(shape_input_text(&full, window).width);
        let max_scroll = (total_w - viewport_w + 10.0).max(0.0);
        if caret_x - self.scroll_x > viewport_w - 8.0 {
            self.scroll_x = caret_x - viewport_w + 10.0;
        } else if caret_x < self.scroll_x {
            self.scroll_x = (caret_x - 8.0).max(0.0);
        }
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll);
    }
}

fn shape_input_text(text: &str, window: &Window) -> gpui::ShapedLine {
    let font = window.text_style().font();
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_owned()), px(14.0), &[run], None)
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for_with_palette(self.theme, self.song_palette);
        let focused = self.focus.is_focused(window);
        let empty = self.state.value().is_empty();
        let (before, after) = self.state.display_segments();
        let all_selected = self.state.is_all_selected();
        let placeholder = self.state.placeholder().to_owned();

        self.update_horizontal_scroll(&before, &after, window);
        let scroll_x = self.scroll_x;
        let origin_slot = Rc::clone(&self.text_origin_x);
        let width_slot = Rc::clone(&self.viewport_width);
        let bounds_probe = canvas(
            move |bounds, _, _| {
                origin_slot.set(f32::from(bounds.origin.x));
                width_slot.set(f32::from(bounds.size.width));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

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
                cx.listener(Self::on_mouse_down_click),
            )
            .on_key_down(cx.listener(Self::on_key_down));

        let framed = if self.embedded {
            base
        } else {
            let mut box_el = base
                .px(px(12.0))
                .rounded(px(self.radius_px))
                .bg(tokens.control_fill);
            if focused {
                box_el = box_el.border_1().border_color(tokens.accent.opacity(0.55));
            }
            box_el
        };

        let content = if empty {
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
                .ml(px(-scroll_x))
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
        };

        framed.child(
            div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(bounds_probe)
                .child(content),
        )
    }
}
