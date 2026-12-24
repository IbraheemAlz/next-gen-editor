//! Issue #225 — the pictures a part only links to (Word's "Link to File"): an
//! image relationship that leads out of the package. The page shows a frame
//! with the name of the file (`parts::shape`).
//!
//! An address in a document somebody sent is looked at as text and never
//! opened: a picture on a server says to it who reads the document, and when.

use crate::media_plan::{IMAGE_REL_TYPE, Package};
use crate::opc::part_names::percent_decode;
use crate::opc::relationships::TargetMode;
use crate::schema::family::same_uri;
use engine::drawing::MAX_FILE_NAME;
use std::collections::HashMap;

/// Relationship id → the name of the file, where its address says one.
pub(crate) type ExternalPictures = HashMap<String, Option<String>>;

/// The pictures `source_part` links to. Each address is read once, however
/// many pictures name it.
pub(crate) fn external_pictures(package: &Package<'_>, source_part: &str) -> ExternalPictures {
    let rows = package.rows_of(source_part).into_iter();
    rows.filter(|(row, _)| {
        row.target_mode == TargetMode::External && same_uri(&row.rel_type, IMAGE_REL_TYPE)
    })
    .map(|(row, _)| (row.id, file_name(&row.target)))
    .collect()
}

/// `photo.png` of `file:///C:\Users\a\photo.png`, of
/// `https://example.com/a/photo.png?v=2` and of `photo.png`; of a web address
/// without a path its host. `None` for one that holds the picture itself.
fn file_name(address: &str) -> Option<String> {
    let address = address.trim();
    let is = |scheme: &str| {
        let start = address.get(..scheme.len());
        start.is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    };
    if is("data:") {
        return None;
    }
    /* On a disk these two can be part of a name. */
    let path = match is("http:") || is("https:") {
        true => address.split(['?', '#']).next()?,
        false => address,
    };
    let last = path.rsplit(['/', '\\']).find(|s| !s.is_empty())?;
    let name: String = percent_decode(last)
        .chars()
        .filter(|c| !turns_or_breaks(*c))
        .take(MAX_FILE_NAME)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// A character that would show the name in another order than it has, break its
/// line, or stand for an object.
fn turns_or_breaks(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FFFC}'
        )
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn the_name_of_a_linked_file() {
        for (address, name) in [
            ("file:///C:\\Users\\a\\My%20photo.png", "My photo.png"),
            (
                "file:///\\\\server\\share\\%D8%B5%D9%88%D8%B1%D8%A9.jpg",
                "صورة.jpg",
            ),
            ("https://example.com/a/photo.png?v=2#top", "photo.png"),
            ("HTTPS://example.com/", "example.com"),
            ("../Pictures/a#1?.png", "a#1?.png"),
            ("photo.png", "photo.png"),
            /* What would read "photogpj.exe" with its end turned round. */
            ("https://example.com/photo%E2%80%AEgpj.exe", "photogpj.exe"),
            ("a\u{2028}b\u{FFFC}.png", "ab.png"),
        ] {
            assert_eq!(file_name(address).as_deref(), Some(name), "{address}");
        }
        for address in ["", " / ", "data:image/png;base64,AAAA", "%0A"] {
            assert_eq!(file_name(address), None, "{address}");
        }
        assert_eq!(file_name(&"ب".repeat(9000)).unwrap(), "ب".repeat(255));
    }
}
