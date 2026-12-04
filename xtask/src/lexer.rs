//! Rust source tokenization over `ra-ap-rustc_lexer`.

use ra_ap_rustc_lexer::{FrontmatterAllowed, LiteralKind, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    LineComment,
    BlockComment,
    Str,
    Char,
    Ident,
    Lifetime,
    Number,
    Punct,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind,
    pub(crate) text: &'a str,
    pub(crate) line: usize,
}

pub(crate) fn tokenize(source: &str) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut offset = 0;
    let mut line = 1;
    for item in ra_ap_rustc_lexer::tokenize(source, FrontmatterAllowed::No) {
        let len = usize::try_from(item.len).unwrap_or(source.len() - offset);
        let end = offset
            .checked_add(len)
            .ok_or_else(|| format!("token past the end of input at line {line}"))?;
        let text = source
            .get(offset..end)
            .ok_or_else(|| format!("token boundary inside a character at line {line}"))?;
        if let Some(kind) = classify(item.kind, line)? {
            tokens.push(Token { kind, text, line });
        }
        line += text.matches('\n').count();
        offset = end;
    }
    Ok(tokens)
}

fn classify(kind: TokenKind, line: usize) -> Result<Option<Kind>, String> {
    let error = |what: &str| Err(format!("{what} is unterminated (line {line})"));
    match kind {
        TokenKind::Whitespace | TokenKind::Eof | TokenKind::Frontmatter { .. } => Ok(None),
        TokenKind::LineComment { .. } => Ok(Some(Kind::LineComment)),
        TokenKind::BlockComment { terminated, .. } => {
            if terminated {
                Ok(Some(Kind::BlockComment))
            } else {
                error("block comment")
            }
        }
        TokenKind::Ident
        | TokenKind::RawIdent
        | TokenKind::ForcedKeywordIdent
        | TokenKind::InvalidIdent
        | TokenKind::UnknownPrefix => Ok(Some(Kind::Ident)),
        TokenKind::Lifetime { .. } | TokenKind::RawLifetime | TokenKind::UnknownPrefixLifetime => {
            Ok(Some(Kind::Lifetime))
        }
        TokenKind::Literal { kind, .. } => match kind {
            LiteralKind::Int { .. } | LiteralKind::Float { .. } => Ok(Some(Kind::Number)),
            LiteralKind::Char { terminated } | LiteralKind::Byte { terminated } => terminated
                .then_some(Kind::Char)
                .map(Some)
                .ok_or_else(|| format!("char literal is unterminated (line {line})")),
            LiteralKind::Str { terminated }
            | LiteralKind::ByteStr { terminated }
            | LiteralKind::CStr { terminated } => terminated
                .then_some(Kind::Str)
                .map(Some)
                .ok_or_else(|| format!("string literal is unterminated (line {line})")),
            LiteralKind::RawStr { n_hashes }
            | LiteralKind::RawByteStr { n_hashes }
            | LiteralKind::RawCStr { n_hashes } => n_hashes
                .map(|_| Kind::Str)
                .map(Some)
                .ok_or_else(|| format!("raw string literal is unterminated (line {line})")),
        },
        _ => Ok(Some(Kind::Punct)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_string_is_not_classified_as_a_comment() {
        let tokens = tokenize(r#"const S: &str = r"// not a comment";"#).unwrap();
        assert!(
            !tokens
                .iter()
                .any(|token| { matches!(token.kind, Kind::LineComment | Kind::BlockComment) })
        );
        assert_eq!(
            tokens
                .iter()
                .filter(|token| token.kind == Kind::Str)
                .count(),
            1
        );
    }

    #[test]
    fn unterminated_block_comment_reports_line() {
        let err = tokenize("let x = 1;\n/* open\nstill open").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }
}
