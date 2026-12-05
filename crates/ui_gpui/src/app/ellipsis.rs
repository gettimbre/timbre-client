//! Single-line text that ends in an ellipsis when it does not fit.

use gpui::{Div, SharedString, Stateful, prelude::*, px};

/// Adds a child line of text that is cut with an ellipsis at the parent width.
///
/// gpui 0.2.2 reuses the first size it measured for a no-wrap text node, and
/// inside a flex row that first pass has no definite width, so `.truncate()`
/// clips the text with no ellipsis. Wrapping text is re-measured whenever its
/// width changes, so the line is clamped to one wrapped line instead.
pub(crate) trait EllipsisExt: ParentElement + Styled + Sized {
    fn child_ellipsis(self, text: impl Into<SharedString>) -> Self {
        self.min_w(px(0.0))
            .whitespace_normal()
            .line_clamp(1)
            .text_ellipsis()
            .child(text.into())
    }
}

impl EllipsisExt for Div {}
impl EllipsisExt for Stateful<Div> {}
