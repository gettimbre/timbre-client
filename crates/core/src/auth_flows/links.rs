//! Web links inside server-provided setup text. The text comes from plugins,
//! so only well-formed http(s) URLs become clickable and everything else stays
//! plain text.

/// One piece of a text split around its links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextSpan<'a> {
    /// Plain text, spaces included.
    Text(&'a str),
    /// A URL that passed [`is_safe_link`].
    Link(&'a str),
}

const MAX_LINK_LEN: usize = 2048;

/// Whether `url` may be handed to the OS opener: absolute http(s), a plain
/// host, no whitespace or control characters, bounded length.
#[must_use]
pub fn is_safe_link(url: &str) -> bool {
    let Some(rest) = strip_scheme(url) else {
        return false;
    };
    if url.len() > MAX_LINK_LEN
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '`'))
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    !host.is_empty()
        && !host.starts_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
}

fn strip_scheme(url: &str) -> Option<&str> {
    ["https://", "http://"].iter().find_map(|scheme| {
        url.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .and_then(|_| url.get(scheme.len()..))
    })
}

/// Split `text` into plain runs and safe links, in order. Trailing sentence
/// punctuation and an unbalanced closing bracket stay outside the link.
#[must_use]
pub fn split_links(text: &str) -> Vec<TextSpan<'_>> {
    let mut spans = Vec::new();
    let mut plain_from = 0;
    let mut cursor = 0;
    while let Some(start) = next_scheme(text, cursor) {
        let tail = text.get(start..).unwrap_or_default();
        let raw_len = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '`'))
            .unwrap_or(tail.len());
        let link = trim_link(tail.get(..raw_len).unwrap_or_default());
        if is_safe_link(link) {
            if start > plain_from
                && let Some(plain) = text.get(plain_from..start)
            {
                spans.push(TextSpan::Text(plain));
            }
            spans.push(TextSpan::Link(link));
            plain_from = start + link.len();
        }
        cursor = start + raw_len.max(1);
    }
    if let Some(plain) = text.get(plain_from..).filter(|p| !p.is_empty()) {
        spans.push(TextSpan::Text(plain));
    }
    spans
}

fn next_scheme(text: &str, from: usize) -> Option<usize> {
    let lower = text.get(from..)?.to_ascii_lowercase();
    let at = lower.find("http")?;
    let rest = lower.get(at..)?;
    if rest.starts_with("https://") || rest.starts_with("http://") {
        Some(from + at)
    } else {
        next_scheme(text, from + at + 4)
    }
}

fn trim_link(mut link: &str) -> &str {
    loop {
        let Some(last) = link.chars().last() else {
            return link;
        };
        let unbalanced = match last {
            ')' => link.matches('(').count() < link.matches(')').count(),
            ']' => link.matches('[').count() < link.matches(']').count(),
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' => true,
            _ => false,
        };
        if !unbalanced {
            return link;
        }
        link = link.get(..link.len() - last.len_utf8()).unwrap_or_default();
    }
}

/// Short display form of a link: scheme dropped, cut at `max_chars` with a
/// trailing "...".
#[must_use]
pub fn link_label(url: &str, max_chars: usize) -> String {
    let bare = strip_scheme(url).unwrap_or(url).trim_end_matches('/');
    if bare.chars().count() <= max_chars {
        return bare.to_owned();
    }
    let mut out: String = bare.chars().take(max_chars.saturating_sub(3)).collect();
    out.push_str("...");
    out
}
