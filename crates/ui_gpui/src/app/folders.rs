//! Multi-library root switcher, directory navigation, and inline
//! `LibraryPermissionBanner` inside Folders.

use crate::app::TimbreApp;
use crate::app::widgets::secondary_button;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use timbre_client_kernel::{Folder, FolderEntry};

impl TimbreApp {
    pub(crate) fn render_folders_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_root_id = self
            .state
            .current_folder
            .as_ref()
            .map(|f| f.root_id.clone());

        let mut roots_bar = div()
            .h(px(46.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .gap(px(8.0));
        for (idx, root) in self.state.folder_roots.iter().enumerate() {
            let selected = active_root_id.as_deref() == Some(root.id.as_str());
            let fid = root.folder_id.clone();
            roots_bar = roots_bar.child(
                secondary_button(
                    SharedString::from(format!("fld-root-{idx}")),
                    root.name.clone(),
                    selected,
                    tokens,
                )
                .h(px(28.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.folder_history.clear();
                    this.action_open_folder(fid.clone(), false, cx);
                })),
            );
        }

        let banner = self
            .state
            .folder_banner
            .clone()
            .map(|b| self.render_banner_recovery(&b, cx).into_any_element());

        let body = match &self.state.current_folder {
            Some(folder) => {
                let rows = render_folder_entries(folder, tokens, cx);
                div()
                    .id("folders-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(20.0))
                    .child(
                        div()
                            .max_w(px(1060.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .when_some(banner, gpui::ParentElement::child)
                            .child(
                                div()
                                    .text_sm()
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
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(roots_bar)
            .child(body)
    }
}

fn render_folder_entries(
    folder: &Folder,
    tokens: ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut rows = div().flex().flex_col().gap(px(2.0));
    if let Some(parent_id) = folder.parent_id.clone() {
        rows = rows.child(
            div()
                .id("fld-up")
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(2.0))
                .hover(|s| s.bg(tokens.hover_fill))
                .flex()
                .items_center()
                .text_xs()
                .text_color(tokens.ink_secondary)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_open_folder(parent_id.clone(), false, cx);
                }))
                .child(".. (Up)"),
        );
    }

    for (idx, entry) in folder.children.items.iter().enumerate() {
        match entry {
            FolderEntry::Folder { id, name } => {
                let next_id = id.clone();
                rows = rows.child(
                    div()
                        .id(SharedString::from(format!("fld-dir-{idx}")))
                        .h(px(36.0))
                        .px(px(10.0))
                        .rounded(px(2.0))
                        .hover(|s| s.bg(tokens.hover_fill))
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_open_folder(next_id.clone(), true, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_primary)
                                .child(format!("{name}/")),
                        )
                        .child(div().text_xs().text_color(tokens.ink_faint).child("Folder")),
                );
            }
            FolderEntry::Audio { name, track_id } => {
                let tid = track_id.clone();
                rows = rows.child(
                    div()
                        .id(SharedString::from(format!("fld-aud-{idx}")))
                        .h(px(36.0))
                        .px(px(10.0))
                        .rounded(px(2.0))
                        .hover(|s| s.bg(tokens.hover_fill))
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.action_play_track_id(tid.clone(), cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_secondary)
                                .truncate()
                                .child(name.clone()),
                        )
                        .child(div().text_xs().text_color(tokens.ink_faint).child("Play")),
                );
            }
            FolderEntry::Image { .. } | FolderEntry::Lyrics { .. } => {}
        }
    }
    rows.into_any_element()
}
