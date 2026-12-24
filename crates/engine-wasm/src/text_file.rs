//! Issue #398 - a `.txt` or `.html` file: which characters its bytes are is
//! [`engine::text_encoding`]'s to say, with the browser behind it.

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
