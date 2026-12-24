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
//!
//! Issue #935 — Word's Fill Effects stand inside the element, a `<v:fill>` in a
//! `<v:background>` (ECMA-376 part 4, 14.1.2): a gradient, a picture stretched
//! over the page (`frame`) or side by side (`tile`: a texture). The model has a
//! [`PageFill`] exactly while the element has one, also where it is not drawn (a
//! `pattern`, whose two colours stand for the dots of a picture): so a save
//! knows a fill that was taken away.

use crate::parts::{shape_tree, shape_vml};
use engine::drawing::ShapeFill;
use engine::{DocumentSettings, DocumentTheme, DocumentTree, PageFill, ThemeColorRef};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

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

/// What the background of `doc` has over its colour; `pictures` is the media
/// key behind each relationship id of the part.
pub(crate) fn read_fill(
    doc: &DocumentTree,
    pictures: &HashMap<String, String>,
) -> Option<Box<PageFill>> {
    let fragment = &doc.document_envelope.root_to_body;
    fill_in(&fragment[scan(fragment)?.range], pictures).map(Box::new)
}

/// The same for a document out of a snapshot that does not say. Its page may
/// have been given another colour since, and the fill went with the old one.
pub(crate) fn restored_fill(
    doc: &DocumentTree,
    pictures: &HashMap<String, String>,
) -> Option<Box<PageFill>> {
    let found = scan(&doc.document_envelope.root_to_body)?;
    let live = doc.settings.page_color;
    if found.color != live && found.shown(doc.theme.as_deref()) != live {
        return None;
    }
    read_fill(doc, pictures)
}

/// The fill in a `<w:background>` element; `None` without one, or when it is a
/// plain colour.
fn fill_in(element: &[u8], pictures: &HashMap<String, String>) -> Option<PageFill> {
    let element = shape_tree::parse(element).into_iter().next()?;
    let ground = element.child("background")?;
    let fill = ground.child("fill")?;
    let kind = fill.attr("type")?;
    let picture = || {
        Some(ShapeFill::Picture {
            key: pictures.get(&fill.attr("r:id")?)?.clone(),
            crop: Default::default(),
        })
    };
    let paint = match kind.as_str() {
        "gradient" | "gradientRadial" => shape_vml::fill(ground, None),
        "frame" | "tile" => picture().unwrap_or_default(),
        "pattern" => ShapeFill::None,
        _ => return None,
    };
    Some(PageFill {
        paint,
        tiled: kind == "tile",
    })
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
            let filled = fill_in(&root_to_body[f.range.clone()], &HashMap::new()).is_some();
            (f.color == live.page_color || f.shown(theme) == live.page_color)
                && (live.page_color_theme.is_none() || live.page_color_theme == f.theme)
                && filled == live.page_fill.is_some()
        }
        None => live.page_color.is_none(),
    };
    if says {
        return Cow::Borrowed(root_to_body);
    }
    let new = element(live);
    /* A document without one gets it right before the body. */
    let end = root_to_body.len();
    let old = found.map_or(end..end, |f| f.range);
    let mut out = Vec::with_capacity(root_to_body.len() + new.len());
    out.extend_from_slice(&root_to_body[..old.start]);
    out.extend_from_slice(new.as_bytes());
    out.extend_from_slice(&root_to_body[old.end..]);
    Cow::Owned(out)
}

struct Found {
    range: Range<usize>,
    color: Option<[u8; 3]>,
    theme: Option<ThemeColorRef>,
}

impl Found {
    fn new(e: &BytesStart<'_>) -> Self {
        Self {
            range: 0..0,
            color: color_of(e),
            theme: crate::parts::theme::theme_color_ref(e).map(|r| *r),
        }
    }

    fn at(self, start: usize, end: usize) -> Self {
        Self {
            range: start..end,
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

    fn filled(root_to_body: &str) -> Option<PageFill> {
        let range = scan(root_to_body.as_bytes()).expect("a background").range;
        let pictures = HashMap::from([("rId4".into(), "word/media/image1.jpeg".into())]);
        fill_in(&root_to_body.as_bytes()[range], &pictures)
    }

    fn with_fill(ground: &str, fill: &str) -> String {
        format!(
            "\r\n<w:background w:color=\"4472C4\"><v:background id=\"_x0000_s2049\" \
o:bwmode=\"white\" {ground}><v:fill {fill}/></v:background></w:background>"
        )
    }

    /// Issue #935.
    #[test]
    fn reads_what_lies_over_the_colour() {
        let gradient = with_fill(
            "fillcolor=\"#4472c4 [3204]\"",
            "color2=\"#ffc000\" angle=\"-90\" type=\"gradient\"",
        );
        let fill = filled(&gradient).expect("a gradient");
        let ShapeFill::Gradient(g) = &fill.paint else {
            panic!("{fill:?}")
        };
        let colors: Vec<[u8; 4]> = g.stops.iter().map(|(_, c)| *c).collect();
        assert_eq!(colors, [[0xFF, 0xC0, 0, 255], [0x44, 0x72, 0xC4, 255]]);

        let picture = ShapeFill::Picture {
            key: "word/media/image1.jpeg".into(),
            crop: Default::default(),
        };
        for (kind, paint, tiled) in [
            ("frame", picture.clone(), false),
            ("tile", picture, true),
            ("pattern", ShapeFill::None, false),
        ] {
            let shown = with_fill("", &format!("r:id=\"rId4\" type=\"{kind}\""));
            assert_eq!(filled(&shown), Some(PageFill { paint, tiled }), "{kind}");
            /* Its picture is not in the file. */
            let missing = filled(&shown.replace("rId4", "rId9")).expect("a fill");
            assert_eq!(missing.paint, ShapeFill::None, "{kind}");
        }
        assert_eq!(
            filled(&with_fill("fillcolor=\"red\"", "opacity=\".5\"")),
            None
        );
        assert_eq!(filled("<w:background w:color=\"FF0000\"/>"), None);
    }

    /// Office's presets name the colours between the two ends; `focus` is where
    /// the second one stands.
    #[test]
    fn a_gradient_runs_through_the_colours_between() {
        for (focus, want) in [
            ("", &[(0, 4), (50, 3), (75, 2), (100, 1)][..]),
            ("100%", &[(0, 1), (25, 2), (50, 3), (100, 4)]),
            (
                "50%",
                &[
                    (0, 1),
                    (12, 2),
                    (25, 3),
                    (50, 4),
                    (75, 3),
                    (87, 2),
                    (100, 1),
                ],
            ),
            (
                "-50%",
                &[
                    (0, 4),
                    (25, 3),
                    (37, 2),
                    (50, 1),
                    (62, 2),
                    (75, 3),
                    (100, 4),
                ],
            ),
        ] {
            let between = "colors=\"0 #010101;.25 #020202;50% #030303;1 #040404\"";
            let fill = format!("color2=\"#040404\" {between} focus=\"{focus}\" type=\"gradient\"");
            let fill = filled(&with_fill("fillcolor=\"#010101\"", &fill)).expect("a gradient");
            let ShapeFill::Gradient(g) = fill.paint else {
                panic!("{fill:?}")
            };
            let stops: Vec<(i64, u8)> = g.stops.iter().map(|(at, c)| (at / 1_000, c[0])).collect();
            assert_eq!(stops, want, "{focus}");
        }
    }

    /// The bytes stay while the fill is there, and go with it, also when the
    /// page keeps the colour it has under it.
    #[test]
    fn a_fill_taken_away_leaves_the_plain_colour() {
        let source = with_fill("", "r:id=\"rId4\" type=\"tile\"");
        let mut live = DocumentSettings {
            page_color: Some([0x44, 0x72, 0xC4]),
            page_fill: Some(Default::default()),
            ..Default::default()
        };
        let kept = super::patched(source.as_bytes(), &live, None);
        assert!(matches!(kept, Cow::Borrowed(b) if b == source.as_bytes()));
        live.page_fill = None;
        assert_eq!(
            &*super::patched(source.as_bytes(), &live, None),
            b"\r\n<w:background w:color=\"4472C4\"/>"
        );
        live.page_color = None;
        assert_eq!(&*super::patched(source.as_bytes(), &live, None), b"\r\n");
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
        let solid: &[u8] = b"<!-- a --><w:background w:color=\"FFFFFF\"><v:background id=\"_x\">\
<v:fill o:detectmouseclick=\"t\"/></v:background></w:background><!-- b -->";
        assert_eq!(read_color(solid), Some([255; 3]));
        assert!(matches!(patched(solid, Some([255; 3])), Cow::Borrowed(b) if b == solid));
        assert_eq!(
            &*patched(solid, Some(YELLOW)),
            b"<!-- a --><w:background w:color=\"FFF2CC\"/><!-- b -->"
        );
        assert_eq!(&*patched(solid, None), b"<!-- a --><!-- b -->");
        assert_eq!(
            &*patched(b"\r\n", Some(YELLOW)),
            b"\r\n<w:background w:color=\"FFF2CC\"/>"
        );
        assert_eq!(&*patched(b"\r\n", None), b"\r\n");
    }
}
