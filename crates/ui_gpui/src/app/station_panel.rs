//! Running station surfaces: the wave card atop the Queue drawer and the
//! like / not-for-me / skip feedback row, whose acknowledged icon regrows on a
//! spring while the filled icon and accent color stay as the static cue.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::motion_wrap_flow;
use crate::app::tooltip::TipExt;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, FontWeight, canvas, div, prelude::*};
use std::time::Instant;
use timbre_client_kernel::StationEvent;

const FEEDBACK: [(StationEvent, &str, &str); 3] = [
    (StationEvent::Like, "st-like", "More like this"),
    (StationEvent::Dislike, "st-dislike", "Not for me"),
    (StationEvent::Skip, "st-skip", "Skip"),
];

impl TimbreApp {
    /// Feedback row for the playing station track; `None` when the playing
    /// track did not come from the running station.
    pub(crate) fn render_station_feedback(
        &mut self,
        id_suffix: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let track_id = self.playback.active_track()?.id.as_str().to_owned();
        let pulse = self
            .state
            .sources
            .remote
            .feedback_pulse
            .sample(Instant::now());
        let station = self.state.sources.remote.station.as_ref()?;
        if station.session.is_none() || !station.owns(&track_id) {
            return None;
        }
        let given = station.feedback_for(&track_id);
        let theme = self.state.theme;
        let mut row = div().flex().items_center().gap(px(6.0));
        for (event, id, tip) in FEEDBACK {
            let on = given == Some(event) && event != StationEvent::Skip;
            let which = match (event, on) {
                (StationEvent::Like, true) => Icon::HeartFill,
                (StationEvent::Like, false) => Icon::Heart,
                (StationEvent::Dislike, _) => Icon::Ban,
                _ => Icon::Next,
            };
            let fg = match (event, on) {
                (StationEvent::Like, true) => tokens.heart_active,
                (_, true) => tokens.accent,
                _ => tokens.ink_secondary,
            };
            let scale = pulse.filter(|(e, _)| *e == event).map_or(1.0, |(_, s)| s);
            row = row.child(
                div()
                    .id((id, id_suffix))
                    .w(px(34.0))
                    .h(px(34.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(on, |b| b.bg(tokens.control_fill))
                    .hover(|s| s.bg(tokens.hover_fill))
                    .active(|s| s.bg(tokens.active_fill))
                    .tip(tip, theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_station_feedback(event, cx);
                    }))
                    .child(icon(which, 15.0 * scale, fg).opacity(scale.clamp(0.0, 1.0))),
            );
        }
        if pulse.is_some() {
            row = row.child(
                canvas(
                    |_, _, _| {},
                    |_, (), window, _| window.request_animation_frame(),
                )
                .absolute()
                .size_0(),
            );
        }
        Some(row.into_any_element())
    }

    /// Wave card shown above the queue while a station runs.
    pub(crate) fn render_station_card(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sample = self
            .state
            .sources
            .remote
            .station_motion
            .sample(Instant::now());
        let feedback = self.render_station_feedback(0, tokens, cx);
        let station = self.state.sources.remote.station.as_ref()?;
        let provider = self
            .state
            .sources
            .provider(&station.provider)
            .map_or_else(|| station.provider.clone(), |p| p.display_name.clone());
        let status = if station.session.is_none() {
            "Tuning in...".to_owned()
        } else {
            provider
        };
        let veil: Background = sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );
        let card = div()
            .mx(px(4.0))
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(30.0))
                            .h(px(30.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(tokens.accent_soft_fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::Wave, 15.0, tokens.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_primary)
                                    .child_ellipsis(station.label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.ink_faint)
                                    .child_ellipsis(status),
                            ),
                    )
                    .child(
                        div()
                            .id("st-stop")
                            .w(px(28.0))
                            .h(px(28.0))
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(tokens.hover_fill))
                            .tip("End wave", self.state.theme)
                            .on_click(cx.listener(|this, _, _, cx| this.action_stop_station(cx)))
                            .child(icon(Icon::Close, 12.0, tokens.ink_secondary)),
                    ),
            )
            .when_some(feedback, gpui::ParentElement::child);
        Some(motion_wrap_flow(
            card.into_any_element(),
            sample,
            veil,
            10.0,
        ))
    }
}
