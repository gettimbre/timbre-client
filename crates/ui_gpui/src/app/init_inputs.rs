//! Text input entity construction helpers extracted from `init_leaves.rs`.

use crate::app::TimbreApp;
use crate::app::text_input::TextInput;
use gpui::{Context, Entity, Window, prelude::*};
use timbre_client_kernel::ThemeMode;

pub(crate) struct InputEntities {
    pub(crate) server_url: Entity<TextInput>,
    pub(crate) credential: Entity<TextInput>,
    pub(crate) search: Entity<TextInput>,
    pub(crate) new_playlist: Entity<TextInput>,
    pub(crate) provider_link: Entity<TextInput>,
}

type InputSpec = (&'static str, &'static str, bool, bool, f32);

fn new_input(
    (id, placeholder, masked, embedded, radius_px): InputSpec,
    initial: String,
    theme: ThemeMode,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new(
            id,
            placeholder,
            initial,
            masked,
            theme,
            radius_px,
            window,
            cx,
        );
        if embedded {
            input.set_embedded(true);
        }
        input
    })
}

pub(crate) fn create_inputs(
    initial_url: String,
    theme: ThemeMode,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> InputEntities {
    let empty = String::new;
    InputEntities {
        server_url: new_input(
            (
                "onboarding-url",
                "https://127.0.0.1:4533",
                false,
                true,
                10.0,
            ),
            initial_url,
            theme,
            window,
            cx,
        ),
        credential: new_input(
            ("onboarding-cred", "Device key (tbk_...)", true, true, 10.0),
            empty(),
            theme,
            window,
            cx,
        ),
        search: new_input(
            (
                "global-search-input",
                "Search albums and tracks...",
                false,
                true,
                9.0,
            ),
            empty(),
            theme,
            window,
            cx,
        ),
        new_playlist: new_input(
            ("new-playlist-input", "New playlist name", false, false, 8.0),
            empty(),
            theme,
            window,
            cx,
        ),
        provider_link: new_input(
            (
                "provider-link-input",
                "Paste code or token",
                true,
                false,
                8.0,
            ),
            empty(),
            theme,
            window,
            cx,
        ),
    }
}
