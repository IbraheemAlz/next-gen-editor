//! Issue #860 — the page colour: `<w:background w:color="RRGGBB"/>`
//! (ECMA-376 §17.2.1), the one element between the root start tag of
//! `document.xml` and its `<w:body>`.
//!
//! The reader keeps everything between the two tags verbatim
//! ([`engine::DocumentEnvelope`]), so an unchanged colour writes the source
//! bytes back, the VML picture or gradient a background may carry included.
//! A changed one replaces the element by the plain colour (or drops it) and
//! nothing else.
//!
//! Issue #938 — `w:themeColor` (with `w:themeTint` / `w:themeShade`) says which
//! theme colour it is; `w:color` beside it is the value the last program saw,
//! and the theme decides, as for the colour of text.

use engine::{DocumentSettings, DocumentTheme, DocumentTree, ThemeColorRef};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// The colour a background in `root_to_body` names. `None` without one, and
/// for `auto`.
pub(crate) fn read_color(root_to_body: &[u8]) -> Option<[u8; 3]> {
    scan(root_to_body)?.color
}

/// The page colour of a document whose theme is known by now: a reference is
/// kept, and shown as this theme says it.
pub(crate) fn refer_to_theme(doc: &mut DocumentTree) {
    let Some(found) = scan(&doc.document_envelope.root_to_body) else {
        return;
    };
    doc.settings.page_color = found.shown(doc.theme.as_deref());
    doc.settings.page_color_theme = found.theme;
}

/// `<w:background>` as Word writes a colour; empty without one.
pub(crate) fn element(settings: &DocumentSettings) -> String {
    let Some([r, g, b]) = settings.page_color else {
        return String::new();
    };
    let mut out = format!("<w:background w:color=\"{r:02X}{g:02X}{b:02X}\"");
    if let Some(theme) = &settings.page_color_theme {
        crate::schema::ct_shd::push_theme_ref(Some(theme), ["Color", "Tint", "Shade"], &mut out);
    }
    out.push_str("/>");
    out
}

/// `root_to_body` with the page colour of `live`: the source bytes when they
/// say that already.
pub(crate) fn patched<'a>(
    root_to_body: &'a [u8],
    live: &DocumentSettings,
    theme: Option<&DocumentTheme>,
) -> Cow<'a, [u8]> {
    let found = scan(root_to_body);
    let says = match &found {
        Some(f) => {
            (f.color == live.page_color || f.shown(theme) == live.page_color)
                && (live.page_color_theme.is_none() || live.page_color_theme == f.theme)
        }
        None => live.page_color.is_none(),
    };
    if says {
        return Cow::Borrowed(root_to_body);
    }
    let new = element(live);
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
    theme: Option<ThemeColorRef>,
}

impl Found {
    fn new(e: &BytesStart<'_>) -> Self {
        Self {
            range: (0, 0),
            color: color_of(e),
            theme: crate::parts::theme::theme_color_ref(e).map(|r| *r),
        }
    }

    fn at(self, start: usize, end: usize) -> Self {
        Self {
            range: (start, end),
            ..self
        }
    }

    fn shown(&self, theme: Option<&DocumentTheme>) -> Option<[u8; 3]> {
        let of_theme = theme.zip(self.theme.as_ref());
        let of_theme = of_theme.and_then(|(t, r)| t.resolve_color(r));
        of_theme.map(|[r, g, b, _]| [r, g, b]).or(self.color)
    }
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
    let mut open: Option<(usize, Found, usize)> = None;
    loop {
        let ev = reader.read_event_into(&mut buf).ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match ev {
            Event::Eof => return None,
            Event::Empty(e) if open.is_none() && e.name().as_ref() == b"w:background" => {
                return Some(Found::new(&e).at(pos, end));
            }
            Event::Start(e) => match &mut open {
                Some((_, _, depth)) => *depth += 1,
                None if e.name().as_ref() == b"w:background" => {
                    open = Some((pos, Found::new(&e), 0));
                }
                None => {}
            },
            Event::End(_) => match open.take() {
                Some((start, found, 0)) => return Some(found.at(start, end)),
                Some((start, found, depth)) => open = Some((start, found, depth - 1)),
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

    fn patched(root_to_body: &[u8], color: Option<[u8; 3]>) -> Cow<'_, [u8]> {
        let live = DocumentSettings {
            page_color: color,
            ..Default::default()
        };
        super::patched(root_to_body, &live, None)
    }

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
