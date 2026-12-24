//! Issue #853 - where the facts of one `<w:drawing>` stand in its bytes.
//!
//! [`super::drawing_patch`] changes a picture inside its source markup.
//! [`Places::of`] finds the few elements that hold what the model knows (the
//! placement element and its children, the picture's crop and transform);
//! the functions below re-write one start tag, every byte that is not the
//! changed attribute kept.

use core::ops::Range;

use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// A child element of `<wp:inline>` / `<wp:anchor>`.
pub(super) struct Child {
    name: Vec<u8>,
    /// Its start (or empty) tag.
    pub tag: Range<usize>,
    /// The whole element.
    pub span: Range<usize>,
}

/// Byte ranges inside one `<w:drawing>`. Of elements that repeat, the first:
/// that is the one [`super::drawing::scan_drawing`] reads.
#[derive(Default)]
pub(super) struct Places {
    /// The `<wp:inline …>` / `<wp:anchor …>` start tag.
    pub open: Range<usize>,
    /// Its end tag.
    pub close: Range<usize>,
    pub children: Vec<Child>,
    /// The picture's own `<a:blip>`, whole.
    pub blip: Option<Range<usize>>,
    /// Its `<a:srcRect>` tag, and the `<a:fillRect>` it is stretched over.
    pub src_rect: Option<Range<usize>>,
    pub fill_rect: Option<Range<usize>>,
    /// The tag of its `<pic:spPr>` (a shape's `<wps:spPr>`, a group's
    /// `<wpg:grpSpPr>`), of the `<a:xfrm>` in it, and of that one's
    /// `<a:ext>`.
    pub properties: Option<Range<usize>>,
    pub transform: Option<Range<usize>>,
    pub extent: Option<Range<usize>>,
    /// The object is a group.
    pub group: bool,
    /// Where a group whose transform names no space for its members
    /// (`<a:chExt>`) would name it.
    pub member_space: Option<usize>,
}

/// An element the walk is inside of: its name and its start tag.
type Open = (Vec<u8>, Range<usize>);

impl Places {
    /// `None` for markup that is no `<w:drawing>` with a placement element.
    pub fn of(text: &str) -> Option<Self> {
        let mut out = Self::default();
        let mut reader = Reader::from_reader(text.as_bytes());
        reader.config_mut().trim_text(false);
        let mut buf = Vec::new();
        let mut path: Vec<Open> = Vec::new();
        let mut prev = 0usize;
        loop {
            let ev = reader.read_event_into(&mut buf).ok()?;
            let pos = reader.buffer_position() as usize;
            match ev {
                Event::Eof => break,
                Event::Start(e) => path.push((e.name().as_ref().to_vec(), prev..pos)),
                Event::Empty(e) => {
                    path.push((e.name().as_ref().to_vec(), prev..pos));
                    out.found(&path, prev..pos);
                    path.pop();
                }
                Event::End(_) => {
                    let start = path.last()?.1.start;
                    if path.len() == 2 && out.close.is_empty() {
                        out.open = path.last()?.1.clone();
                        out.close = prev..pos;
                    }
                    out.found(&path, start..pos);
                    path.pop();
                }
                _ => {}
            }
            prev = pos;
            buf.clear();
        }
        (!out.close.is_empty()).then_some(out)
    }

    /// The element that ends `path` is complete: `span`.
    fn found(&mut self, path: &[Open], span: Range<usize>) {
        let Some((name, tag)) = path.last() else {
            return;
        };
        if path.len() == 3 {
            /* One placement element is the object's. */
            if self.close.is_empty() {
                self.children.push(Child {
                    name: name.clone(),
                    tag: tag.clone(),
                    span,
                });
            }
            return;
        }
        let names: Vec<&[u8]> = path.iter().skip(2).map(|(n, _)| n.as_slice()).collect();
        let [b"a:graphic", b"a:graphicData", object, rest @ ..] = names.as_slice() else {
            return;
        };
        let own = |properties: &[u8]| {
            matches!(
                (*object, properties),
                (b"pic:pic", b"pic:spPr")
                    | (b"wps:wsp", b"wps:spPr")
                    | (b"wpg:wgp", b"wpg:grpSpPr")
            )
        };
        let slot = match rest {
            [b"pic:blipFill", b"a:blip"] => {
                self.blip.get_or_insert(span);
                return;
            }
            [b"pic:blipFill", b"a:srcRect"] => &mut self.src_rect,
            [b"pic:blipFill", b"a:stretch", b"a:fillRect"] => &mut self.fill_rect,
            [p] if own(p) => {
                self.group = *object == b"wpg:wgp";
                &mut self.properties
            }
            [p, b"a:xfrm"] if own(p) => &mut self.transform,
            [p, b"a:xfrm", b"a:ext"] if own(p) => {
                self.member_space = Some(span.end);
                &mut self.extent
            }
            [p, b"a:xfrm", b"a:chOff"] if own(p) => {
                self.member_space = Some(span.end);
                return;
            }
            [p, b"a:xfrm", b"a:chExt"] if own(p) => {
                self.member_space = None;
                return;
            }
            _ => return,
        };
        slot.get_or_insert_with(|| tag.clone());
    }

    /// The child element `name`. Word wraps a position relative to the page
    /// size in an `<mc:AlternateContent>` of its own (`wp14:pctPosHOffset`
    /// beside a plain offset): the wrapper stands for the position in it.
    pub fn child(&self, text: &str, name: &str) -> Option<&Child> {
        self.children.iter().find(|c| {
            c.name == name.as_bytes()
                || c.name == b"mc:AlternateContent"
                    && text
                        .get(c.span.clone())
                        .is_some_and(|x| x.contains(&format!("<{name} ")))
        })
    }

    /// The child that says how text wraps.
    pub fn wrap(&self) -> Option<&Child> {
        self.children
            .iter()
            .find(|c| super::wp_anchor::is_wrap_element(&c.name))
    }
}

/// One attribute of a start tag, as byte ranges in it.
struct Attr<'a> {
    name: &'a str,
    /// The white space in front of it, the name, and the quoted value.
    whole: Range<usize>,
    value: Range<usize>,
}

/// The attributes of a start (or empty) tag. Stops at anything that is no
/// attribute.
fn attributes(tag: &str) -> impl Iterator<Item = Attr<'_>> {
    let bytes = tag.as_bytes();
    let ws = |b: u8| b.is_ascii_whitespace();
    /* Past the element's name. */
    let mut i = bytes
        .iter()
        .position(|&b| ws(b) || b == b'>' || b == b'/')
        .unwrap_or(bytes.len());
    core::iter::from_fn(move || {
        let before = i;
        while i < bytes.len() && ws(bytes[i]) {
            i += 1;
        }
        let name_at = i;
        while i < bytes.len() && !ws(bytes[i]) && !matches!(bytes[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = tag.get(name_at..i).filter(|n| !n.is_empty())?;
        while i < bytes.len() && (ws(bytes[i]) || bytes[i] == b'=') {
            i += 1;
        }
        let quote = *bytes.get(i).filter(|q| matches!(q, b'"' | b'\''))?;
        let start = i + 1;
        let end = start + bytes.get(start..)?.iter().position(|&b| b == quote)?;
        i = end + 1;
        Some(Attr {
            name,
            whole: before..i,
            value: start..end,
        })
    })
}

/// Where the value of attribute `name` stands in `tag`, between its quotes.
pub(crate) fn attr_range(tag: &str, name: &str) -> Option<Range<usize>> {
    Some(attributes(tag).find(|a| a.name == name)?.value)
}

/// Attribute `name` of `tag` as its source spells it.
pub(crate) fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.get(attr_range(tag, name)?)
}

pub(super) fn int_attr(tag: &str, name: &str) -> Option<i64> {
    attr(tag, name)?.trim().parse().ok()
}

/// The attributes of `tag` the drawing vocabulary does not own: namespace
/// declarations and those of a later namespace (`wp14:anchorId`), each with
/// the white space in front of it.
pub(super) fn foreign_attrs(tag: &str) -> String {
    attributes(tag)
        .filter(|a| a.name.contains(':') || a.name == "xmlns")
        .filter_map(|a| tag.get(a.whole))
        .collect()
}

/// `tag` with attribute `name` set to `value` (nothing in it to escape), its
/// spelling and place kept; appended when the tag does not have it.
pub(crate) fn with_attr(tag: &str, name: &str, value: &str) -> String {
    let mut out = tag.to_string();
    let found = attributes(tag).find(|a| a.name == name).map(|a| a.value);
    match found {
        Some(r) => out.replace_range(r, value),
        None => {
            let close = if tag.ends_with("/>") {
                tag.len() - 2
            } else {
                tag.len() - 1
            };
            out.insert_str(
                tag[..close].trim_end().len(),
                &format!(" {name}=\"{value}\""),
            );
        }
    }
    out
}

/// `tag` without attribute `name`.
pub(crate) fn without_attr(tag: &str, name: &str) -> String {
    let mut out = tag.to_string();
    let found = attributes(tag).find(|a| a.name == name).map(|a| a.whole);
    if let Some(r) = found {
        out.replace_range(r, "");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_set_in_place() {
        assert_eq!(
            with_attr("<a:ext  cx = '1' cy=\"2\" />", "cx", "9"),
            "<a:ext  cx = '9' cy=\"2\" />"
        );
        assert_eq!(
            with_attr("<a:ext cy=\"2\"/>", "cx", "9"),
            "<a:ext cy=\"2\" cx=\"9\"/>"
        );
        assert_eq!(with_attr("<a:ext>", "cx", "9"), "<a:ext cx=\"9\">");
        /* A name inside a value, or a longer name, is no match. */
        assert_eq!(
            with_attr("<p a=\"cx='3'\" ccx=\"4\" cx=\"5\">", "cx", "9"),
            "<p a=\"cx='3'\" ccx=\"4\" cx=\"9\">"
        );
    }

    #[test]
    fn an_attribute_goes_with_the_space_before_it() {
        assert_eq!(
            without_attr("<a:srcRect l=\"1\" t='2'\n r=\"3\"/>", "t"),
            "<a:srcRect l=\"1\"\n r=\"3\"/>"
        );
        assert_eq!(without_attr("<a:srcRect l=\"1\"/>", "l"), "<a:srcRect/>");
        assert_eq!(without_attr("<a:srcRect />", "l"), "<a:srcRect />");
        assert_eq!(attr("<a:xfrm rot='54'>", "rot"), Some("54"));
        assert_eq!(attr("<a:xfrm rot>", "rot"), None);
        assert_eq!(int_attr("<a:xfrm rot=' 54 '>", "rot"), Some(54));
    }

    #[test]
    fn foreign_attributes_are_told_from_the_drawing_s_own() {
        assert_eq!(
            foreign_attrs(
                "<wp:inline xmlns:wp=\"urn:x\" distT=\"0\" wp14:anchorId=\"1A\" distL='3' wp14:editId=\"2B\">"
            ),
            " xmlns:wp=\"urn:x\" wp14:anchorId=\"1A\" wp14:editId=\"2B\""
        );
        assert_eq!(foreign_attrs("<wp:inline>"), "");
    }

    #[test]
    fn places_are_the_first_of_their_kind() {
        let text = concat!(
            r#"<w:drawing><wp:inline distT="0"><wp:extent cx="1" cy="2"/><wp:docPr id="1" name="P"/>"#,
            r#"<a:graphic><a:graphicData uri="u"><pic:pic><pic:blipFill><a:blip r:embed="rId5"><a:extLst><a:ext uri="x"/></a:extLst></a:blip>"#,
            r#"<a:srcRect l="5"/><a:srcRect l="6"/></pic:blipFill><pic:spPr bwMode="auto"><a:xfrm rot="7"><a:off x="0" y="0"/><a:ext cx="1" cy="2"/></a:xfrm></pic:spPr>"#,
            r#"</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#
        );
        let at = Places::of(text).expect("a drawing");
        let of = |r: Option<Range<usize>>| r.map(|r| &text[r]);
        assert_eq!(&text[at.open.clone()], r#"<wp:inline distT="0">"#);
        assert_eq!(&text[at.close.clone()], "</wp:inline>");
        assert_eq!(at.children.len(), 3);
        assert_eq!(of(at.src_rect.clone()), Some(r#"<a:srcRect l="5"/>"#));
        assert_eq!(
            of(at.blip.clone()),
            Some(r#"<a:blip r:embed="rId5"><a:extLst><a:ext uri="x"/></a:extLst></a:blip>"#)
        );
        assert_eq!(
            of(at.properties.clone()),
            Some(r#"<pic:spPr bwMode="auto">"#)
        );
        assert_eq!(of(at.transform.clone()), Some(r#"<a:xfrm rot="7">"#));
        assert_eq!(of(at.extent.clone()), Some(r#"<a:ext cx="1" cy="2"/>"#));
        assert!(at.wrap().is_none());
        assert!(Places::of("<w:drawing/>").is_none());
        assert!(Places::of("<w:drawing><wp:inline/></w:drawing>").is_none());
    }
}
