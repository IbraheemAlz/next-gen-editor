//! Issue #408 — the code of a field, written from the model.
//!
//! A field inside another one's code stands in the model as Word's code view
//! shows it, `IF { MERGEFIELD Sex } = "m" "Mr" "Ms"` (issue #350). In the file
//! it is a field too: as letters, Word would show the braces and work out
//! nothing.

use super::push_escaped;
use crate::parts::document::MAX_FIELD_NESTING;

/// The runs of `code`, its text in `<{tag}>` elements.
pub(super) fn push(code: &str, tag: &str, out: &mut String) {
    let mark = |kind: &str, out: &mut String| {
        out.push_str("<w:r><w:fldChar w:fldCharType=\"");
        out.push_str(kind);
        out.push_str("\"/></w:r>");
    };
    let text = |piece: &str, out: &mut String| {
        if !piece.is_empty() {
            out.push_str(&format!("<w:r><{tag} xml:space=\"preserve\">"));
            push_escaped(piece, out);
            out.push_str(&format!("</{tag}></w:r>"));
        }
    };
    let (mut from, mut depth) = (0, 1);
    for (at, opens) in braces(code) {
        if opens {
            depth += 1;
        }
        /* Deeper than the reader follows, it stays letters. */
        if depth <= MAX_FIELD_NESTING {
            if opens {
                text(&code[from..at], out);
                mark("begin", out);
                from = at + OPEN.len();
            } else {
                text(&code[from..at], out);
                mark("end", out);
                from = at + CLOSE.len();
            }
        }
        if !opens {
            depth -= 1;
        }
    }
    text(&code[from..], out);
}

const OPEN: &str = "{ ";
const CLOSE: &str = " }";

/// Where the fields inside `code` open and close, in order: each [`OPEN`] with
/// a [`CLOSE`] of its own and a code between them. Any other brace is a letter.
fn braces(code: &str) -> Vec<(usize, bool)> {
    let mut open: Vec<usize> = Vec::new();
    let mut found: Vec<(usize, bool)> = Vec::new();
    for (at, _) in code.match_indices(['{', '}']) {
        if code[at..].starts_with(OPEN) {
            open.push(at);
        } else if code[..=at].ends_with(CLOSE)
            && let Some(from) = open.pop()
        {
            let end = at + 1 - CLOSE.len();
            let inner = code.get(from + OPEN.len()..end).unwrap_or("");
            if inner.starts_with(|c: char| c == '=' || c.is_ascii_alphabetic()) {
                found.extend([(from, true), (end, false)]);
            }
        }
    }
    engine::sort::natural(&mut found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `code` as it is written, short: `[` a field begins, `]` it ends, `|`
    /// one run of text.
    fn written(code: &str) -> String {
        let mut out = String::new();
        push(code, "w:instrText", &mut out);
        out.replace("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>", "[")
            .replace("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>", "]")
            .replace("<w:r><w:instrText xml:space=\"preserve\">", "")
            .replace("</w:instrText></w:r>", "|")
    }

    #[test]
    fn a_field_in_the_code_is_a_field() {
        assert_eq!(written("PAGE \\* MERGEFORMAT"), "PAGE \\* MERGEFORMAT|");
        assert_eq!(
            written("IF { MERGEFIELD Sex } = \"m\" \"{ = 1 + { PAGE } }\" \"Ms\""),
            "IF |[MERGEFIELD Sex|] = \"m\" \"|[= 1 + |[PAGE|]]\" \"Ms\"|"
        );
        assert_eq!(written("{ PAGE }"), "[PAGE|]");
    }

    #[test]
    fn a_brace_that_is_no_field_stays_a_letter() {
        for code in [
            "QUOTE \"{a}\"",
            "a } b",
            "{ ",
            " }",
            "x { y",
            "{  }",
            "{ \"a\" }",
            "",
        ] {
            let want = if code.is_empty() {
                String::new()
            } else {
                format!("{code}|")
            };
            assert_eq!(written(code), want, "{code:?}");
        }
        /* An open brace in front of a field does not take its end. */
        assert_eq!(written("\"{ \" { PAGE }"), "\"{ \" |[PAGE|]");
    }

    #[test]
    fn nesting_stops_where_the_reader_does() {
        let deep = |n: usize| format!("{}PAGE{}", "{ IF ".repeat(n), " }".repeat(n));
        let fields = |n: usize| written(&deep(n)).matches('[').count();
        assert_eq!(fields(MAX_FIELD_NESTING - 1), MAX_FIELD_NESTING - 1);
        assert_eq!(fields(5000), MAX_FIELD_NESTING - 1);
        assert_eq!(
            written(&deep(5000)).matches(']').count(),
            MAX_FIELD_NESTING - 1
        );
    }
}
