//! Artist page pieces: the biography with its More/Less toggle and the
//! Albums / Singles & EPs discography that slides between halves.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::motion::motion_wrap_flow;
use crate::app::state::remote::{DiscographyTab, split_discography};
use crate::app::widgets::{section_heading, text_tab};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::{ArtId, ProviderArtistPage, ProviderItem};

const BIO_PREVIEW_CHARS: usize = 280;

/// Biography cut at a word boundary near `max_chars`; `true` when shortened.
pub(crate) fn bio_preview(text: &str, max_chars: usize) -> (String, bool) {
    let text = text.trim();
    if text.chars().count() <= max_chars {
        return (text.to_owned(), false);
    }
    let cut: String = text.chars().take(max_chars).collect();
    let head = cut.rsplit_once(' ').map_or(cut.as_str(), |(h, _)| h);
    (
        format!("{}...", head.trim_end_matches([',', ';', '.', ' '])),
        true,
    )
}

impl TimbreApp {
    pub(crate) fn render_artist_bio(
        &self,
        description: Option<&str>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let bio = description.unwrap_or("").trim().to_owned();
        if bio.is_empty() {
            return None;
        }
        let expanded = self.state.sources.remote.bio_expanded;
        let (bio_text, shortened) = if expanded {
            (bio, true)
        } else {
            bio_preview(&bio, BIO_PREVIEW_CHARS)
        };
        Some(
            div()
                .max_w(px(720.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .text_color(tokens.ink_secondary)
                        .child(bio_text),
                )
                .when(shortened, |c| {
                    c.child(
                        div()
                            .id("rar-bio-toggle")
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .child(if expanded { "Less" } else { "More" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let r = &mut this.state.sources.remote;
                                r.bio_expanded = !r.bio_expanded;
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    pub(crate) fn render_discography(
        &self,
        page: &ProviderArtistPage,
        sample: Option<(f32, f32)>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (albums, singles) = split_discography(&page.albums);
        let tab = if singles.is_empty() {
            DiscographyTab::Albums
        } else if albums.is_empty() {
            DiscographyTab::Singles
        } else {
            self.state.sources.remote.discography
        };
        let shown = if tab == DiscographyTab::Albums {
            &albums
        } else {
            &singles
        };
        let mut grid = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap_x(px(20.0))
            .gap_y(px(22.0));
        for (idx, release) in shown.iter().enumerate() {
            grid = grid.child(self.render_release_card(idx, release, tokens, cx));
        }
        let veil: Background = sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );
        let mut tabs = div().flex().items_center().gap(px(14.0));
        if !albums.is_empty() && !singles.is_empty() {
            for (id, label, which) in [
                ("rar-tab-albums", "Albums", DiscographyTab::Albums),
                ("rar-tab-singles", "Singles & EPs", DiscographyTab::Singles),
            ] {
                tabs = tabs.child(text_tab(id, label, tab == which, tokens).on_click(
                    cx.listener(move |this, _, _, cx| this.action_set_discography(which, cx)),
                ));
            }
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(18.0))
                    .child(section_heading("Discography", tokens))
                    .child(tabs),
            )
            .child(motion_wrap_flow(grid.into_any_element(), sample, veil, 8.0))
            .into_any_element()
    }

    fn render_release_card(
        &self,
        idx: usize,
        release: &ProviderItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = 148.0;
        let art_id = release
            .art_id
            .as_deref()
            .and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Thumb, cx);
        let year = release
            .meta
            .release_year()
            .or(release.year)
            .map_or_default(|y| y.to_string());
        let kind =
            crate::app::state::format_meta::release_type_badge(release.meta.album_type.as_deref())
                .unwrap_or("");
        let sub = crate::app::state::join_meta_parts(&[&year, kind]);
        let target = self.state.sources.item_page(release);
        div()
            .id(("rar-rel", idx))
            .w(px(side))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when_some(target, |card, page| {
                card.cursor_pointer()
                    .hover(|s| s.opacity(0.86))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_remote_page(page.clone(), Some(window), cx);
                    }))
            })
            .child(render_cover_box(
                art,
                &release.id,
                &release.title,
                side,
                8.0,
                false,
                self.state.theme,
                tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(release.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_secondary)
                            .child(sub),
                    ),
            )
            .into_any_element()
    }
}
