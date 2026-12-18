//! Sign-in link row of the setup card: open, copy, and the note about apps that
//! take the link over.

use crate::app::TimbreApp;
use crate::app::widgets::{secondary_button, secondary_icon_button};
use crate::app::widgets_links::{is_claimed_by_app, opens_link, url_link};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, div, prelude::*};

/// `Open in Browser` (unless the sign-in window is already open), `Copy URL`,
/// and the link itself.
pub(super) fn login_link_row(
    url: &str,
    offer_open: bool,
    copied: bool,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let copy = if copied {
        secondary_icon_button("auth-copy-url", Icon::Check, "Copied", true, tokens)
    } else {
        secondary_button("auth-copy-url", "Copy URL", false, tokens)
    };
    let value = url.to_owned();
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .when(offer_open, |row| {
                    row.child(opens_link(
                        secondary_icon_button(
                            "auth-browser",
                            Icon::ArrowRight,
                            "Open in Browser",
                            false,
                            tokens,
                        ),
                        url,
                    ))
                })
                .child(copy.on_click(cx.listener(move |this, _, _, cx| {
                    this.action_copy_setup_value(value.clone(), cx);
                })))
                .child(url_link("auth-login-url", url, 12.0, tokens)),
        )
        .when(cfg!(windows) && is_claimed_by_app(url), |col| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child(
                        "This link opens in Edge or Chrome. If the Apple Music app takes it, press Copy URL and paste the link into the address bar of your browser.",
                    ),
            )
        })
        .into_any_element()
}
