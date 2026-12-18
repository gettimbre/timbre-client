//! Compact `-0.25s` / offset reset / `+0.25s` calibration bar for synced `LyricsView`.

use crate::app::tooltip::TipExt;
use crate::scale::px;
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::lyrics::{LyricsOffsetCallback, LyricsView};
use gpui::{AnyElement, Context, FontWeight, SharedString, Stateful, div, prelude::*};
use std::sync::Arc;
use timbre_client_core::{
    LYRICS_OFFSET_MAX_MS, LYRICS_OFFSET_MIN_MS, format_lyrics_offset, step_lyrics_offset_ms,
};
use timbre_client_kernel::ThemeMode;

pub(super) fn render_offset_bar(
    view_id: &SharedString,
    theme: ThemeMode,
    offset_ms: i32,
    on_offset_change: Option<&LyricsOffsetCallback>,
    cx: &mut Context<LyricsView>,
) -> AnyElement {
    let tokens = tokens_for(theme);
    let dec_target = step_lyrics_offset_ms(offset_ms, -1);
    let inc_target = step_lyrics_offset_ms(offset_ms, 1);
    let at_min = offset_ms <= LYRICS_OFFSET_MIN_MS;
    let at_max = offset_ms >= LYRICS_OFFSET_MAX_MS;
    let shifted = offset_ms != 0;

    let dec_btn = offset_step_button(
        SharedString::from(format!("{view_id}-offset-dec")),
        "-0.25s",
        "Shift lyrics -0.25s",
        dec_target,
        at_min,
        theme,
        &tokens,
        on_offset_change,
        cx,
    );
    let inc_btn = offset_step_button(
        SharedString::from(format!("{view_id}-offset-inc")),
        "+0.25s",
        "Shift lyrics +0.25s",
        inc_target,
        at_max,
        theme,
        &tokens,
        on_offset_change,
        cx,
    );
    let reset_tip = if shifted {
        "Reset lyrics sync offset to 0.0s"
    } else {
        "Lyrics sync offset"
    };
    let reset_base = div()
        .id(SharedString::from(format!("{view_id}-offset-reset")))
        .min_w(px(50.0))
        .h(px(20.0))
        .px(px(6.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(if shifted {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if shifted {
            tokens.ink_primary
        } else {
            tokens.ink_faint
        })
        .when(shifted, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(tokens.hover_fill))
                .active(|s| s.bg(tokens.active_fill))
        })
        .tip(reset_tip, theme)
        .child(format_lyrics_offset(offset_ms));
    let reset_btn = if shifted {
        bind_offset_click(reset_base, 0, on_offset_change, cx)
    } else {
        reset_base
    };

    div()
        .w_full()
        .pt(px(6.0))
        .flex_shrink_0()
        .flex()
        .justify_center()
        .child(
            div()
                .h(px(26.0))
                .px(px(4.0))
                .rounded_full()
                .bg(tokens.control_fill)
                .border_1()
                .border_color(tokens.surface_line)
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(dec_btn)
                .child(reset_btn)
                .child(inc_btn),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "step button bundles id, label, tooltip, target, bound state, theme, tokens, and hook"
)]
fn offset_step_button(
    id: SharedString,
    label: &'static str,
    tooltip: &'static str,
    target_ms: i32,
    disabled: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    on_offset_change: Option<&LyricsOffsetCallback>,
    cx: &mut Context<LyricsView>,
) -> Stateful<gpui::Div> {
    let hover_bg = tokens.hover_fill;
    let active_bg = tokens.active_fill;
    let hover_ink = tokens.ink_primary;
    let base = div()
        .id(id)
        .h(px(20.0))
        .px(px(7.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if disabled {
            tokens.ink_faint.opacity(0.45)
        } else {
            tokens.ink_secondary
        })
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_ink))
                .active(move |s| s.bg(active_bg))
        })
        .tip(tooltip, theme)
        .child(label);
    if disabled {
        base
    } else {
        bind_offset_click(base, target_ms, on_offset_change, cx)
    }
}

fn bind_offset_click(
    el: Stateful<gpui::Div>,
    target_ms: i32,
    on_offset_change: Option<&LyricsOffsetCallback>,
    cx: &mut Context<LyricsView>,
) -> Stateful<gpui::Div> {
    if let Some(cb) = on_offset_change {
        let cb = Arc::clone(cb);
        // Dispatch without borrowing LyricsView so the host callback can safely
        // mirror the offset across both drawer and Expand leaves synchronously.
        el.on_click(move |_, _, cx| cb(target_ms, cx))
    } else {
        el.on_click(cx.listener(move |this, _, _, cx| {
            this.set_offset_ms(target_ms, cx);
        }))
    }
}
