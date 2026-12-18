//! Mix shelf card rendering and quiet section status copy for `Home`.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, prelude::*};
use timbre_client_kernel::{ArtId, Mix, MixKind, MixSection, MixSectionState};

const MIX_CARD_SIDE_PX: f32 = 176.0;
const MIX_CARD_GROUP: &str = "home-mix-grp";

pub(crate) fn section_error_text(section: &MixSection) -> Option<&'static str> {
    match section.state {
        MixSectionState::Ok => None,
        MixSectionState::TimedOut => Some("Timed out while refreshing"),
        MixSectionState::Failed | MixSectionState::Skipped => match section.error.as_deref() {
            Some("account_not_linked") => Some("Account not connected"),
            Some("auth_expired") => Some("Sign-in expired"),
            Some("ip_blocked") => Some("Blocked by provider"),
            Some("starting") => Some("Starting up"),
            Some("degraded") => Some("Provider temporarily degraded"),
            _ => Some("Could not refresh right now"),
        },
    }
}

impl TimbreApp {
    #[expect(
        clippy::too_many_lines,
        reason = "single mix card layout combining cover, overlay badge, play button, and caption"
    )]
    pub(crate) fn render_mix_card(
        &self,
        card_id: usize,
        provider: &str,
        mix: &Mix,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_id = mix
            .item
            .art_id
            .as_deref()
            .and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Thumb, cx);
        let subtitle = mix
            .item
            .meta
            .description
            .clone()
            .unwrap_or_else(|| match mix.kind {
                MixKind::Station => "Station".to_owned(),
                MixKind::Playlist => "Mix".to_owned(),
            });
        let is_station = mix.kind == MixKind::Station;
        let provider_owned = provider.to_owned();
        let item_id = mix.item.id.clone();
        let title = mix.item.title.clone();
        let art_raw = mix.item.art_id.clone();
        let play_ref = RemoteRef {
            provider: provider_owned.clone(),
            id: item_id.clone(),
        };

        let cover = render_cover_box(
            art,
            item_id.as_str(),
            &title,
            MIX_CARD_SIDE_PX,
            8.0,
            false,
            self.state.theme,
            tokens,
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(8.0))
                .bg(hsla(0.0, 0.0, 0.0, 0.18))
                .opacity(0.0)
                .group_hover(MIX_CARD_GROUP, |s| s.opacity(1.0)),
        )
        .when(is_station, |c| {
            c.child(
                div()
                    .absolute()
                    .left(px(10.0))
                    .bottom(px(10.0))
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded_full()
                    .bg(hsla(0.0, 0.0, 0.0, 0.56))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Wave, 15.0, hsla(0.0, 0.0, 1.0, 0.96))),
            )
        })
        .when(!is_station, |c| {
            let play_r = play_ref.clone();
            c.child(
                div()
                    .id(("mix-play", card_id))
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(10.0))
                    .w(px(34.0))
                    .h(px(34.0))
                    .rounded_full()
                    .bg(tokens.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.0)
                    .group_hover(MIX_CARD_GROUP, |s| s.opacity(1.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_play_remote_collection(play_r.clone(), cx);
                    }))
                    .child(icon(Icon::Play, 14.0, tokens.on_accent)),
            )
        });

        div()
            .id(("mix-card", card_id))
            .group(MIX_CARD_GROUP)
            .w(px(MIX_CARD_SIDE_PX))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_station {
                    this.action_start_native_station(
                        provider_owned.clone(),
                        item_id.clone(),
                        title.clone(),
                        cx,
                    );
                } else {
                    let page = RemotePage::Collection {
                        reference: RemoteRef {
                            provider: provider_owned.clone(),
                            id: item_id.clone(),
                        },
                        title: title.clone(),
                        art_id: art_raw.clone(),
                    };
                    this.open_remote_page(page, Some(window), cx);
                }
            }))
            .child(cover)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(mix.item.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_secondary)
                            .child_ellipsis(subtitle),
                    ),
            )
            .into_any_element()
    }
}
