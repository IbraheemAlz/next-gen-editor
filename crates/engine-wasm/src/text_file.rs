//! Issue #398 - a `.txt` or `.html` file: which characters its bytes are is
//! [`engine::text_encoding`]'s to say, with the browser behind it.

/// Issue #653 - so many lines of a `.txt` file, or tags of a `.html` one, are
/// too many. Each can become a paragraph, and with as many the engine is out of
/// memory (seen with a paste, `ts/src/input/paste-plan.ts`).
const TOO_MANY: usize = 500_000;
pub(crate) const TOO_MUCH: &str =
    "OpenDocument: the file has 500000 lines or tags, or more than that";

/// Whether the `text` of such a file is too much for one document: counted, so
/// that nothing is made of it yet.
pub(crate) fn holds_too_much(text: &str, page: bool) -> bool {
    let bytes = text.as_bytes();
    let begins_one = |at: &usize| {
        let next = bytes.get(at + 1);
        match bytes[*at] {
            b'<' => page && next.is_some_and(u8::is_ascii_alphabetic),
            b'\n' => !page,
            b'\r' => !page && next != Some(&b'\n'),
            _ => false,
        }
    };
    let mut pieces = (0..bytes.len()).filter(begins_one);
    pieces.nth(TOO_MANY - 1).is_some()
}

/// The text of a `.txt` file, or of a `.html` one (`page`).
pub(crate) fn read(bytes: &[u8], page: bool) -> String {
    engine::text_encoding::text_of_file(bytes, page, named)
}

/// `bytes` in the encoding a page calls `label`: the browser knows them all.
#[cfg(target_arch = "wasm32")]
fn named(label: &str, bytes: &[u8]) -> Option<String> {
    let decoder = web_sys::TextDecoder::new_with_label(label).ok()?;
    decoder.decode_with_u8_array(bytes).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn named(_label: &str, _bytes: &[u8]) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_end_is_one_and_only_a_tag_that_opens_counts() {
        let lines = "a\r\n".repeat(TOO_MANY - 1);
        assert!(!holds_too_much(&lines, false));
        assert!(holds_too_much(&[lines.as_str(), "\r"].concat(), false));
        let tags = "<p>1 < 2\n</p>".repeat(TOO_MANY - 1);
        assert!(!holds_too_much(&tags, true));
        assert!(holds_too_much(&[tags.as_str(), "<P>"].concat(), true));
    }
}
