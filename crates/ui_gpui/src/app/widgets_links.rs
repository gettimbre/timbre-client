//! Clickable web links: inline links inside server-provided setup text and
//! standalone link rows. Plugin text is untrusted, so every open goes through
//! `is_safe_link`.

use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, App, Div, ElementId, Hsla, MouseButton, Stateful, div, prelude::*};
use timbre_client_core::auth_flows::{TextSpan, is_safe_link, link_label, split_links};
use timbre_edge_auth::open_in_browser;

const INLINE_LABEL_CHARS: usize = 64;

/// Whether the Apple Music app for Windows registers itself for `url`.
pub(crate) fn is_claimed_by_app(url: &str) -> bool {
    url.strip_prefix("https://music.apple.com")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

/// Open `url` in the default browser when it is a safe http(s) link. A link
/// that an installed app would take goes to Edge or Chrome directly.
pub(crate) fn open_link(url: &str, cx: &mut App) {
    if !is_safe_link(url) {
        return;
    }
    if cfg!(windows) && is_claimed_by_app(url) && open_in_browser(url) {
        return;
    }
    cx.open_url(url);
}

/// Make `button` open `url`, keeping the click away from its ancestors.
pub(crate) fn opens_link(button: Stateful<Div>, url: &str) -> Stateful<Div> {
    let target = url.to_owned();
    button.on_click(move |_, _, cx| {
        cx.stop_propagation();
        open_link(&target, cx);
    })
}

/// A single clickable link showing `label`; the click stays on the link so a
/// clickable ancestor never sees it.
pub(crate) fn link(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    url: &str,
    size: f32,
    tokens: &ThemeTokens,
) -> Stateful<Div> {
    let target = url.to_owned();
    let hover = tokens.ink_primary;
    let accent = tokens.accent;
    div()
        .id(id)
        .flex_shrink_0()
        .max_w_full()
        .text_size(px(size))
        .text_color(accent)
        .text_decoration_1()
        .text_decoration_solid()
        .text_decoration_color(accent.opacity(0.45))
        .cursor_pointer()
        .hover(move |s| s.text_color(hover).text_decoration_color(hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            open_link(&target, cx);
        })
        .child(label.into())
}

/// A link row that shows the short form of `url`.
pub(crate) fn url_link(
    id: impl Into<ElementId>,
    url: &str,
    size: f32,
    tokens: &ThemeTokens,
) -> AnyElement {
    if !is_safe_link(url) {
        return div()
            .text_size(px(size))
            .text_color(tokens.ink_faint)
            .child(url.to_owned())
            .into_any_element();
    }
    link(id, link_label(url, INLINE_LABEL_CHARS), url, size, tokens).into_any_element()
}

enum Piece<'a> {
    Word(&'a str),
    Link(&'a str),
}

/// Words glued without whitespace, so "(see URL)." keeps its brackets attached.
fn word_groups(text: &str) -> Vec<Vec<Piece<'_>>> {
    let mut groups = Vec::new();
    let mut current = Vec::new();
    for span in split_links(text) {
        match span {
            TextSpan::Link(url) => current.push(Piece::Link(url)),
            TextSpan::Text(plain) => {
                for (n, chunk) in plain.split(char::is_whitespace).enumerate() {
                    if n > 0 && !current.is_empty() {
                        groups.push(std::mem::take(&mut current));
                    }
                    if !chunk.is_empty() {
                        current.push(Piece::Word(chunk));
                    }
                }
            }
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

/// Whether `text` holds at least one safe link.
pub(crate) fn has_link(text: &str) -> bool {
    split_links(text)
        .iter()
        .any(|s| matches!(s, TextSpan::Link(_)))
}

/// `text` with every safe URL in it turned into a link. `scope` keeps the
/// link ids unique across the view.
pub(crate) fn linked_text(
    scope: &str,
    text: &str,
    size: f32,
    color: Hsla,
    tokens: &ThemeTokens,
) -> AnyElement {
    if !has_link(text) {
        return div()
            .text_size(px(size))
            .text_color(color)
            .child(text.to_owned())
            .into_any_element();
    }
    let mut row = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(px(size * 0.3))
        .gap_y(px(2.0))
        .text_size(px(size))
        .text_color(color);
    let mut link_idx = 0_usize;
    for group in word_groups(text) {
        let mut glued = div().flex().items_baseline().max_w_full();
        for piece in group {
            glued = match piece {
                Piece::Word(word) => glued.child(word.to_owned()),
                Piece::Link(url) => {
                    let id = ElementId::Name(format!("{scope}-lnk-{link_idx}").into());
                    link_idx += 1;
                    glued.child(link(
                        id,
                        link_label(url, INLINE_LABEL_CHARS),
                        url,
                        size,
                        tokens,
                    ))
                }
            };
        }
        row = row.child(glued);
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::is_claimed_by_app;

    #[test]
    fn only_the_apple_music_host_is_claimed() {
        assert!(is_claimed_by_app("https://music.apple.com"));
        assert!(is_claimed_by_app("https://music.apple.com/us/login"));
        assert!(!is_claimed_by_app("https://music.apple.com.example.org/"));
        assert!(!is_claimed_by_app("https://soundcloud.com/"));
    }
}
