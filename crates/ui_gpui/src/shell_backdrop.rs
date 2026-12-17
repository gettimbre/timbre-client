//! Shell opacity over the window's native compositor blur.
//!
//! On local sessions the window requests `WindowBackgroundAppearance::Blurred`
//! (Windows Acrylic or Wayland `ext-background-effect` / compositor blur such
//! as Niri `background-effect { blur true; }`), so a partly translucent shell
//! reads as frosted glass and nothing behind it stays legible. Remote desktop
//! sessions replace that blur with a flat fill, so there the shell is painted
//! fully opaque and the ambient gradient carries the depth on its own.

use std::sync::OnceLock;
use timbre_client_kernel::ThemeMode;

/// Whether this process runs inside a remote desktop session.
///
/// Reads `SESSIONNAME` (`RDP-Tcp#N` for remote sessions, `Console` locally),
/// which needs no Win32 call. The value is fixed at process start, so a
/// session that later reconnects from the console keeps the opaque shell.
pub(crate) fn remote_session() -> bool {
    static REMOTE: OnceLock<bool> = OnceLock::new();
    *REMOTE.get_or_init(|| {
        std::env::var("SESSIONNAME").is_ok_and(|name| is_remote_session_name(&name))
    })
}

fn is_remote_session_name(name: &str) -> bool {
    name.get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("rdp-"))
}

/// Alpha of the ambient shell for `theme`.
///
/// gpui's DX11 blend adds alpha (`DestBlendAlpha = ONE`), so the card and
/// player bar stacked on the shell end up more opaque than this value.
pub(crate) fn shell_alpha(theme: ThemeMode, remote: bool) -> u8 {
    match (remote, theme) {
        (true, _) => 255,
        (false, ThemeMode::Light) => 232,
        (false, _) => 222,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_sessions_are_detected_by_name() {
        assert!(is_remote_session_name("RDP-Tcp#0"));
        assert!(is_remote_session_name("rdp-tcp#12"));
        assert!(!is_remote_session_name("Console"));
        assert!(!is_remote_session_name(""));
        assert!(!is_remote_session_name("RDP"));
    }

    #[test]
    fn remote_shell_is_opaque_and_console_shell_stays_frosted() {
        for theme in [ThemeMode::Mono, ThemeMode::Song, ThemeMode::Light] {
            assert_eq!(shell_alpha(theme, true), 255);
            let console = shell_alpha(theme, false);
            assert!((200..255).contains(&console), "{theme:?} {console}");
        }
    }
}
