//! Like button of local search hits.

use crate::app::TimbreApp;
use crate::app::tooltip::TipExt;
use crate::app::widgets::favorite_icon_button;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, ElementId, prelude::*};
use timbre_client_kernel::TrackId;

/// Hover group of a local search row.
pub(super) const SEARCH_ROW_GROUP: &str = "srch-row-grp";

impl TimbreApp {
    /// Heart of a local search hit. `on_hover` hides it until the row is
    /// hovered, unless the track is liked.
    pub(super) fn render_search_heart(
        &self,
        id: impl Into<ElementId>,
        track_id: &TrackId,
        on_hover: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let liked = self.state.catalog.is_track_favorite(track_id);
        let tip = if liked {
            "Remove from favorites"
        } else {
            "Like"
        };
        let track_id = track_id.clone();
        favorite_icon_button(id, liked, 14.0, 28.0, tokens)
            .tip(tip, self.state.theme)
            .when(on_hover && !liked, |heart| {
                heart
                    .opacity(0.0)
                    .group_hover(SEARCH_ROW_GROUP, |s| s.opacity(1.0))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.action_toggle_track_favorite(&track_id, cx);
            }))
            .into_any_element()
    }
}
