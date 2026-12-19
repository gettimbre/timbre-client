//! Markdown release-notes parsing and bundled `CHANGELOG.md` fallback so
//! update banners, Settings -> Updates, and the post-upgrade "What's New"
//! modal render crisp, plain-text bullet points without raw markdown noise.

/// Bundled changelog shipped inside the binary as an offline fallback when
/// GitHub release notes were not fetched (e.g. redirect fallback or local build).
const BUNDLED_CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// Parse plain-text highlight bullets from a GitHub release body or changelog
/// section (at most `max_items` lines, stripping markdown formatting).
#[must_use]
pub fn extract_bullets(markdown: &str, max_items: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in markdown.lines() {
        if out.len() >= max_items {
            break;
        }
        let trimmed = raw.trim();
        let Some(body) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        else {
            continue;
        };
        let cleaned = strip_markdown(body);
        if !cleaned.is_empty() {
            out.push(cleaned);
        }
    }
    if out.is_empty() {
        for raw in markdown.lines() {
            if out.len() >= max_items {
                break;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cleaned = strip_markdown(trimmed);
            if !cleaned.is_empty() {
                out.push(cleaned);
            }
        }
    }
    out
}

/// Extract the bullet points for `version` (e.g. `"0.1.12"`) from the bundled
/// `CHANGELOG.md`.
#[must_use]
pub fn bundled_notes_for(version: &str, max_items: usize) -> Vec<String> {
    let needle_v = format!("## v{version}");
    let needle_plain = format!("## {version}");
    let mut in_section = false;
    let mut section = String::new();
    for line in BUNDLED_CHANGELOG.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("## ") {
            if in_section {
                break;
            }
            if trimmed.starts_with(&needle_v) || trimmed.starts_with(&needle_plain) {
                in_section = true;
                continue;
            }
        }
        if in_section {
            section.push_str(line);
            section.push('\n');
        }
    }
    extract_bullets(&section, max_items)
}

fn strip_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        if ch == '*' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            continue;
        }
        if ch == '`' {
            i += 1;
            continue;
        }
        if ch == '['
            && let Some((label, end)) = parse_md_link(&chars, i)
        {
            out.push_str(&label);
            i = end;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out.trim().to_owned()
}

fn parse_md_link(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut idx = start + 1;
    let mut label = String::new();
    while let Some(&ch) = chars.get(idx) {
        if ch == ']' {
            break;
        }
        label.push(ch);
        idx += 1;
    }
    if chars.get(idx) != Some(&']') || chars.get(idx + 1) != Some(&'(') {
        return None;
    }
    idx += 2;
    while let Some(&ch) = chars.get(idx) {
        if ch == ')' {
            return Some((label, idx + 1));
        }
        idx += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{bundled_notes_for, extract_bullets};

    #[test]
    fn extracts_clean_bullets_without_markdown_noise() {
        let md = "## Highlights\n- **Fast updates:** Fixed [self-update](https://example.com) `lock` race.\n* Second bullet.\n";
        let bullets = extract_bullets(md, 4);
        assert_eq!(
            bullets,
            vec![
                "Fast updates: Fixed self-update lock race.",
                "Second bullet.",
            ]
        );
    }

    #[test]
    fn bundled_changelog_parses_current_release_section() {
        let bullets = bundled_notes_for("0.1.12", 6);
        assert!(!bullets.is_empty(), "expected bundled bullets for 0.1.12");
        assert!(bullets.iter().any(|b| b.contains("What's New")));
    }
}
