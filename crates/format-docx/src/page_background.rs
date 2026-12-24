//! Issue #860 — the page colour: `<w:background w:color="RRGGBB"/>`
//! (ECMA-376 §17.2.1), the one element between the root start tag of
//! `document.xml` and its `<w:body>`.
//!
//! The reader keeps everything between the two tags verbatim
//! ([`engine::DocumentEnvelope`]), so an unchanged colour writes the source
//! bytes back, the VML picture or gradient a background may carry included.
//! A changed one replaces the element by the plain colour (or drops it) and
//! nothing else.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// The colour a background in `root_to_body` names. `None` without one, and
/// for `auto`.
pub(crate) fn read_color(root_to_body: &[u8]) -> Option<[u8; 3]> {
    scan(root_to_body)?.color
}

/// `<w:background>` as Word writes a plain colour.
pub(crate) fn element([r, g, b]: [u8; 3]) -> String {
    format!("<w:background w:color=\"{r:02X}{g:02X}{b:02X}\"/>")
}

/// `root_to_body` with the page colour `live`: the source bytes when they
/// say that already.
pub(crate) fn patched(root_to_body: &[u8], live: Option<[u8; 3]>) -> Cow<'_, [u8]> {
    let found = scan(root_to_body);
    if found.as_ref().and_then(|f| f.color) == live {
        return Cow::Borrowed(root_to_body);
    }
    let new = live.map(element).unwrap_or_default();
    /* A document without one gets it right before the body. */
    let (start, end) = found.map_or((root_to_body.len(), root_to_body.len()), |f| f.range);
    let mut out = Vec::with_capacity(root_to_body.len() + new.len());
    out.extend_from_slice(&root_to_body[..start]);
    out.extend_from_slice(new.as_bytes());
    out.extend_from_slice(&root_to_body[end..]);
    Cow::Owned(out)
}

struct Found {
    range: (usize, usize),
    color: Option<[u8; 3]>,
}

fn color_of(e: &BytesStart<'_>) -> Option<[u8; 3]> {
    let v = e
        .attributes()
        .flatten()
        .find(|a| a.key.as_ref() == b"w:color")?
        .unescape_value()
        .ok()?;
    let hex = v.trim();
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// The first `<w:background>` of the fragment.
fn scan(fragment: &[u8]) -> Option<Found> {
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut pos = 0usize;
    let mut open: Option<(usize, Option<[u8; 3]>, usize)> = None;
    loop {
        let ev = reader.read_event_into(&mut buf).ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match ev {
            Event::Eof => return None,
            Event::Empty(e) if open.is_none() && e.name().as_ref() == b"w:background" => {
                return Some(Found {
                    range: (pos, end),
                    color: color_of(&e),
                });
            }
            Event::Start(e) => match &mut open {
                Some((_, _, depth)) => *depth += 1,
                None if e.name().as_ref() == b"w:background" => {
                    open = Some((pos, color_of(&e), 0));
                }
                None => {}
            },
            Event::End(_) => match &mut open {
                Some((start, color, 0)) => {
                    return Some(Found {
                        range: (*start, end),
                        color: *color,
                    });
                }
                Some((_, _, depth)) => *depth -= 1,
                None => {}
            },
            _ => {}
        }
        pos = end;
        buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YELLOW: [u8; 3] = [0xFF, 0xF2, 0xCC];

    #[test]
    fn reads_the_colour_and_keeps_the_bytes_that_say_it() {
        let plain: &[u8] = b"\r\n<w:background w:color=\"fff2cc\"/>";
        assert_eq!(read_color(plain), Some(YELLOW));
        assert!(matches!(patched(plain, Some(YELLOW)), Cow::Borrowed(b) if b == plain));
        assert_eq!(read_color(b"<w:background w:color=\"auto\"/>"), None);
        assert_eq!(read_color(b"<w:background w:color=\"F2CC\"/>"), None);
        assert_eq!(read_color(b"  "), None);
        assert_eq!(read_color(b""), None);
    }

    #[test]
    fn a_changed_colour_touches_only_the_element() {
        let filled: &[u8] = b"<!-- a --><w:background w:color=\"FFFFFF\"><v:background id=\"_x\">\
<v:fill r:id=\"rId4\" type=\"frame\"/></v:background></w:background><!-- b -->";
        assert_eq!(read_color(filled), Some([255; 3]));
        assert_eq!(
            &*patched(filled, Some(YELLOW)),
            b"<!-- a --><w:background w:color=\"FFF2CC\"/><!-- b -->"
        );
        assert_eq!(&*patched(filled, None), b"<!-- a --><!-- b -->");
        assert_eq!(
            &*patched(b"\r\n", Some(YELLOW)),
            b"\r\n<w:background w:color=\"FFF2CC\"/>"
        );
        assert_eq!(&*patched(b"\r\n", None), b"\r\n");
    }
}
