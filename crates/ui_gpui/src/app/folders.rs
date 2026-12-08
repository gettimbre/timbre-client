//! Multi-library root switcher, directory navigation with SVG folder/track
//! icons, and inline `LibraryPermissionBanner` inside Folders.

use crate::app::TimbreApp;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::LoadPhase;
use crate::app::surface::card_page_header;
use crate::app::widgets::text_tab;
use crate::icons::{Icon, icon};
use crate::smooth_scroll::smooth_scroll_list;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, uniform_list};
use std::time::Instant;
use timbre_client_kernel::{FolderEntry, FolderId, TrackId};

impl TimbreApp {
    pub(crate) fn render_folders_view(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let roots_tabs = self.render_folder_roots_tabs(tokens, cx);
        let page_header = card_page_header("Folders", None, roots_tabs, tokens);
        let banner = self.state.recovery.folder_banner.as_ref().map(|b| {
            self.render_banner_recovery(b, tokens, cx)
                .into_any_element()
        });
        let body = self.render_folders_body(banner, tokens, cx);

        div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page_header)
            .child(body)
    }

    fn render_folder_roots_tabs(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.state.catalog.folder_roots.is_empty() {
            return None;
        }
        let active_root_id = self
            .state
            .current_folder
            .value()
            .map(|f| f.root_id.as_str());

        let mut row = div().flex().items_center().gap(px(14.0));
        for (idx, root) in self.state.catalog.folder_roots.iter().enumerate() {
            let selected = active_root_id == Some(root.id.as_str());
            let fid = root.folder_id.clone();
            let root_name = root.name.clone();
            row = row.child(
                text_tab(("fld-root", idx), root.name.clone(), selected, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.state.folder_history.clear();
                        this.action_open_folder(fid.clone(), Some(root_name.clone()), false, cx);
                    }),
                ),
            );
        }
        Some(row.into_any_element())
    }

    fn render_folders_body(
        &self,
        banner: Option<AnyElement>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(folder) = self.state.current_folder.value() else {
            return self.render_folders_pending_body(banner, tokens);
        };
        let row_count = usize::from(folder.parent_id.is_some()) + folder.children.items.len();
        let show_sub_heading = folder.parent_id.is_some();
        let folder_path = if folder.relative_path.trim().is_empty() {
            folder.name.clone()
        } else {
            folder.relative_path.clone()
        };
        let list = self.render_folder_entries_list(row_count, tokens, cx);

        div()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .px(px(24.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(banner.is_some() || show_sub_heading, |col| {
                col.child(
                    div()
                        .w_full()
                        .max_w(px(crate::app::layout::CONTENT_MAX_W_PX))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .when_some(banner, gpui::ParentElement::child)
                        .when(show_sub_heading, |inner| {
                            inner.child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_primary)
                                    .child(folder_path),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .max_w(px(crate::app::layout::CONTENT_MAX_W_PX))
                    .overflow_hidden()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_folders_pending_body(
        &self,
        banner: Option<AnyElement>,
        tokens: &ThemeTokens,
    ) -> AnyElement {
        if self.state.connection.offline_mode {
            return render_folder_centered_hint(
                banner,
                Some("Folder browsing requires an online connection"),
                tokens,
            );
        }
        let phase = self.state.current_folder.phase(Instant::now());
        if let Some(fid) = self.state.current_folder.id() {
            let pending_title = self
                .state
                .pending_folder_name
                .as_ref()
                .filter(|(id, _)| id == fid)
                .map(|(_, name)| name.clone())
                .or_else(|| {
                    self.state
                        .catalog
                        .folder_roots
                        .iter()
                        .find(|r| &r.folder_id == fid)
                        .map(|r| r.name.clone())
                });
            if let Some(title) = pending_title {
                return div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(24.0))
                    .pt(px(4.0))
                    .pb(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when_some(banner, gpui::ParentElement::child)
                    .child(
                        div()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_primary)
                            .child(title),
                    )
                    .when(phase == LoadPhase::Slow, |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_faint)
                                .child("Loading folder..."),
                        )
                    })
                    .into_any_element();
            }
        }
        let hint = match phase {
            LoadPhase::Grace => None,
            LoadPhase::Slow => Some("Loading folder..."),
            LoadPhase::Empty | LoadPhase::Ready => Some("No library roots configured"),
        };
        render_folder_centered_hint(banner, hint, tokens)
    }

    fn render_folder_entries_list(
        &self,
        row_count: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tok = *tokens;
        let scroll = self.folders_scroll.clone();
        let view = cx.entity().downgrade();

        let list = uniform_list("folders-entries-list", row_count, move |range, _, cx| {
            view.update(cx, |app, cx| {
                let Some(folder) = app.state.current_folder.value() else {
                    return Vec::new();
                };
                let parent_offset = usize::from(folder.parent_id.is_some());
                let mut rows = Vec::with_capacity(range.len());
                for row_idx in range {
                    if row_idx == 0
                        && let Some(parent_id) = folder.parent_id.clone()
                    {
                        rows.push(
                            div()
                                .w_full()
                                .pb(px(2.0))
                                .child(render_folder_up_row(parent_id, &tok, cx)),
                        );
                        continue;
                    }
                    let entry_idx = row_idx.saturating_sub(parent_offset);
                    let Some(entry) = folder.children.items.get(entry_idx) else {
                        continue;
                    };
                    let el = match entry {
                        FolderEntry::Folder { id, name } => {
                            render_folder_dir_row(entry_idx, id.clone(), name, &tok, cx)
                        }
                        FolderEntry::Audio { name, track_id } => {
                            render_folder_audio_row(entry_idx, track_id.clone(), name, &tok, cx)
                        }
                        FolderEntry::Image { .. } | FolderEntry::Lyrics { .. } => continue,
                    };
                    rows.push(div().w_full().pb(px(2.0)).child(el));
                }
                rows
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(scroll);

        smooth_scroll_list(
            &self.folders_scroll,
            &self.smooth_scrolls.folders,
            self.state.reduce_motion,
            list,
        )
    }
}

fn render_folder_centered_hint(
    banner: Option<AnyElement>,
    hint: Option<&'static str>,
    tokens: &ThemeTokens,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .p(px(24.0))
        .when_some(banner, gpui::ParentElement::child)
        .when_some(hint, |col, msg| {
            col.child(div().text_xs().text_color(tokens.ink_faint).child(msg))
        })
        .into_any_element()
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
            this.action_open_folder(parent_id.clone(), None, false, cx);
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
    let dir_name = name.to_owned();
    div()
        .id(("fld-dir", idx))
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
            this.action_open_folder(next_id.clone(), Some(dir_name.clone()), true, cx);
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
        .child(icon(Icon::ArrowRight, 12.0, tokens.ink_faint))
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
        .id(("fld-aud", idx))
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
