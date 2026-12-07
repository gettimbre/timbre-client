//! Transport bar helper controls: mode buttons with `3px` active dot, idle
//! metadata placeholder, and volume mute/slider group.

use crate::app::TimbreApp;
use crate::app::volume_slider::{VolumeCallback, VolumeSliderElement};
use crate::app::widgets::borderless_icon_button;
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, div, prelude::*, px};
use timbre_client_kernel::ThemeMode;

pub(crate) fn render_mode_dot_button(
    id: &'static str,
    which: Icon,
    active: bool,
    tokens: &ThemeTokens,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .relative()
        .w(px(32.0))
        .h(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .child(borderless_icon_button(id, which, 16.0, 32.0, active, tokens).on_click(on_click))
        .when(active, |slot| {
            slot.child(
                div()
                    .absolute()
                    .bottom(px(1.0))
                    .w(px(3.0))
                    .h(px(3.0))
                    .rounded_full()
                    .bg(tokens.accent),
            )
        })
        .into_any_element()
}

pub(crate) fn render_idle_transport_meta(tokens: &ThemeTokens) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(48.0))
                .h(px(48.0))
                .rounded(px(6.0))
                .bg(tokens.control_fill)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Albums, 16.0, tokens.ink_faint)),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.ink_faint)
                .child("Nothing playing"),
        )
        .into_any_element()
}

pub(crate) fn render_volume_group(
    volume: f32,
    theme: ThemeMode,
    on_preview: VolumeCallback,
    on_commit: VolumeCallback,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let vol_icon = if volume <= 0.01 {
        Icon::VolumeMute
    } else {
        Icon::Volume
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .mr(px(6.0))
        .child(
            borderless_icon_button("bar-vol-mute", vol_icon, 15.0, 32.0, false, tokens).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.action_toggle_mute(volume, cx);
                }),
            ),
        )
        .child(VolumeSliderElement::new(
            "bar-vol-slider",
            volume,
            theme,
            on_preview,
            on_commit,
        ))
        .into_any_element()
}
