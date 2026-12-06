//! Multi-library root switcher, directory navigation with SVG folder/track
//! icons, and inline `LibraryPermissionBanner` inside Folders.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::widgets::segment_button;
use crate::icons::{Icon, icon};
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_kernel::{Folder, FolderEntry, FolderId, TrackId};

impl TimbreApp {
    pub(crate) fn render_folders_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let roots_bar = self.render_folder_roots_bar(&tokens, cx);
        let banner = self
            .state
            .folder_banner
            .clone()
            .map(|b| self.render_banner_recovery(&b, cx).into_any_element());
        let body = self.render_folders_body(banner, &tokens, cx);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .when_some(roots_bar, gpui::ParentElement::child)
            .child(body)
    }

    fn render_folder_roots_bar(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.state.folder_roots.is_empty() {
            return None;
        }
        let active_root_id = self
            .state
            .current_folder
            .as_ref()
            .map(|f| f.root_id.clone());

        let mut root_pills = div()
            .p(px(3.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .gap(px(2.0));
        for (idx, root) in self.state.folder_roots.iter().enumerate() {
            let selected = active_root_id.as_deref() == Some(root.id.as_str());
            let fid = root.folder_id.clone();
            root_pills = root_pills.child(
                segment_button(
                    SharedString::from(format!("fld-root-{idx}")),
                    root.name.clone(),
                    selected,
                    tokens,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.folder_history.clear();
                    this.action_open_folder(fid.clone(), false, cx);
                })),
            );
        }

        Some(
            div()
                .px(px(28.0))
                .pt(px(4.0))
                .pb(px(14.0))
                .border_b_1()
                .border_color(tokens.line)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_faint)
                        .child("LIBRARY ROOTS"),
                )
                .child(root_pills)
                .into_any_element(),
        )
    }

    fn render_folders_body(
        &self,
        banner: Option<AnyElement>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &self.state.current_folder {
            Some(folder) => {
                let rows = render_folder_entries(folder, tokens, cx);
                div()
                    .id("folders-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(20.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1060.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .when_some(banner, gpui::ParentElement::child)
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_primary)
                                    .child(folder.name.clone()),
                            )
                            .child(rows),
                    )
                    .into_any_element()
            }
            None => div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .p(px(24.0))
                .when_some(banner, gpui::ParentElement::child)
                .child(div().text_xs().text_color(tokens.ink_faint).child(
                    if self.state.offline_mode {
                        "Folder browsing requires an online connection"
                    } else {
                        "No library roots configured"
                    },
                ))
                .into_any_element(),
        }
    }
}

fn render_folder_entries(
    folder: &Folder,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut rows = div().w_full().flex().flex_col().gap(px(3.0));
    if let Some(parent_id) = folder.parent_id.clone() {
        rows = rows.child(render_folder_up_row(parent_id, tokens, cx));
    }

    for (idx, entry) in folder.children.items.iter().enumerate() {
        match entry {
            FolderEntry::Folder { id, name } => {
                rows = rows.child(render_folder_dir_row(idx, id.clone(), name, tokens, cx));
            }
            FolderEntry::Audio { name, track_id } => {
                rows = rows.child(render_folder_audio_row(
                    idx,
                    track_id.clone(),
                    name,
                    tokens,
                    cx,
                ));
            }
            FolderEntry::Image { .. } | FolderEntry::Lyrics { .. } => {}
        }
    }
    rows.into_any_element()
}

fn render_folder_up_row(
    parent_id: FolderId,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .id("fld-up")
        .w_full()
        .h(px(42.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_open_folder(parent_id.clone(), false, cx);
        }))
        .child(icon(Icon::ChevronLeft, 13.0, tokens.ink_secondary))
        .child("Up")
        .into_any_element()
}

fn render_folder_dir_row(
    idx: usize,
    next_id: FolderId,
    name: &str,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("fld-dir-{idx}")))
        .w_full()
        .h(px(42.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_open_folder(next_id.clone(), true, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(icon(Icon::Folders, 15.0, tokens.ink_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(name.to_owned()),
                ),
        )
        .child(div().text_xs().text_color(tokens.ink_faint).child("Folder"))
        .into_any_element()
}

fn render_folder_audio_row(
    idx: usize,
    track_id: TrackId,
    name: &str,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("fld-aud-{idx}")))
        .w_full()
        .h(px(42.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_play_track_id(track_id.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(icon(Icon::Tracks, 14.0, tokens.ink_faint))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .text_color(tokens.ink_secondary)
                        .child_ellipsis(name.to_owned()),
                ),
        )
        .child(icon(Icon::Play, 11.0, tokens.ink_faint))
        .into_any_element()
}
