//! Issue #1237 — another file in the place of a picture. The object keeps its
//! source markup, which still names the old file; here the new one is put
//! there, so that outline, effects, link and title keep their bytes. What the
//! markup knew of the old file goes with it: its address when it was linked,
//! the picture behind it in another format, its crop in VML.

use std::borrow::Cow;
use std::collections::HashSet;

use engine::{InlineKind, InlineObject};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

use super::drawing_patch::Edits;
use super::drawing_places::{Places, attr, with_attr, without_attr};
use super::vml_patch::is_vml;

/// Where a picture's markup names its file: a `<a:blip>` with all that is in
/// it, or the tag of a `<v:imagedata>`.
struct Named<'a> {
    text: &'a str,
    at: core::ops::Range<usize>,
    /// Its own start tag, from the front of `at`.
    tag: usize,
    vml: bool,
}

impl<'a> Named<'a> {
    fn of(xml: &'a [u8]) -> Option<Self> {
        let text = core::str::from_utf8(xml).ok()?;
        let vml = is_vml(xml);
        let at = if vml {
            let from = text.find("<v:imagedata")?;
            from..from + tag_end(text.get(from..)?)?
        } else if text.starts_with("<w:drawing") {
            Places::of(text)?.blip?
        } else {
            return None;
        };
        let tag = tag_end(text.get(at.clone())?)?;
        Some(Self { text, at, tag, vml })
    }

    fn element(&self) -> &'a str {
        &self.text[self.at.clone()]
    }

    fn id(&self) -> Option<&'a str> {
        let name = if self.vml { "r:id" } else { "r:embed" };
        attr(&self.element()[..self.tag], name)
    }

    /// Whether that is the file `id`: by its relationship or, in markup that
    /// was pasted, by the key of the file itself (`/nge_img_2`).
    fn is(&self, id: &str) -> bool {
        let own = self.id();
        own.is_some_and(|own| own == id || own.strip_prefix('/') == Some(id))
    }

    /// The element with the file `id`.
    fn with(&self, id: &str) -> Option<String> {
        let (tag, inside) = self.element().split_at(self.tag);
        if self.vml {
            const OF_THE_OLD: [&str; 6] = [
                "r:href",
                "o:href",
                "cropleft",
                "croptop",
                "cropright",
                "cropbottom",
            ];
            let tag = OF_THE_OLD
                .iter()
                .fold(tag.to_string(), |tag, name| without_attr(&tag, name));
            return Some(with_attr(&tag, "r:id", id));
        }
        let tag = without_attr(&without_attr(tag, "r:link"), "cstate");
        Some(with_attr(&tag, "r:embed", id) + &without_extensions(inside)?)
    }
}

/// The length of the tag `text` begins with.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, b) in text.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            None if b == b'>' => return Some(at + 1),
            None => {}
        }
    }
    None
}

/// What stands in a `<a:blip>` (its end tag included) without its own
/// `<a:extLst>`: the drawing behind a bitmap, the file an effect was made of.
fn without_extensions(inside: &str) -> Option<String> {
    let mut reader = Reader::from_reader(inside.as_bytes());
    reader.config_mut().check_end_names = false;
    reader.config_mut().allow_unmatched_ends = true;
    let (mut depth, mut from, mut prev) = (0usize, None, 0usize);
    loop {
        let event = reader.read_event().ok()?;
        let pos = reader.buffer_position() as usize;
        match event {
            Event::Eof => return Some(inside.to_string()),
            Event::Start(e) => {
                if depth == 0 && e.name().as_ref() == b"a:extLst" {
                    from = Some(prev);
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(from) = from
                {
                    return Some([inside.get(..from)?, inside.get(pos..)?].concat());
                }
            }
            _ => {}
        }
        prev = pos;
    }
}

/// The key or id of the file `obj` shows, when it is one that was put into
/// the document here and `obj` has markup of its own.
fn new_file(obj: &InlineObject) -> Option<(&str, &[u8])> {
    match &obj.kind {
        InlineKind::Image {
            rel_id,
            media_key: None,
            ..
        } if !rel_id.is_empty() && obj.drawing.is_none() => {
            Some((rel_id, obj.source_xml.as_deref()?))
        }
        _ => None,
    }
}

/// `obj` with markup that names the file it shows; `None` when it names it
/// already, or is none that could.
pub(crate) fn naming_its_file(obj: &InlineObject) -> Option<InlineObject> {
    let (id, xml) = new_file(obj)?;
    let named = Named::of(xml)?;
    if named.id() == Some(id) {
        return None;
    }
    let mut edits = Edits::of(named.text);
    edits.set(&named.at, named.with(id)?);
    let xml = edits.apply()?.into_bytes();
    Some(InlineObject {
        source_xml: Some(xml),
        ..obj.clone()
    })
}

/// Issue #1397 - the markup of `obj` as a save will write it, as far as files
/// go. Markup that was pasted names its files itself, also the one that
/// another took the place of: who asks which files a save needs asks here.
pub(crate) fn markup_to_write(obj: &InlineObject) -> Cow<'_, [u8]> {
    let named = new_file(obj).and_then(|(id, xml)| Some((id, Named::of(xml)?)));
    let written = match named {
        Some((id, named)) if !named.is(id) => naming_its_file(obj),
        _ => None,
    };
    match written.and_then(|obj| obj.source_xml) {
        Some(xml) => Cow::Owned(xml),
        None => Cow::Borrowed(obj.source_xml.as_deref().unwrap_or_default()),
    }
}

/// The relationships by which the markup of `obj` names files it shows no
/// more, or the files themselves (`/word/media/image1.png`, in markup that was
/// pasted): of a picture that another one took the place of.
pub(crate) fn old_files(obj: &InlineObject, out: &mut HashSet<String>) {
    let Some((id, xml)) = new_file(obj) else {
        return;
    };
    let Some(named) = Named::of(xml).filter(|n| n.id() != Some(id)) else {
        return;
    };
    let mut reader = Reader::from_reader(named.element().as_bytes());
    while let Ok(event) = reader.read_event() {
        let (Event::Start(e) | Event::Empty(e)) = event else {
            if matches!(event, Event::Eof) {
                return;
            }
            continue;
        };
        for a in e.attributes().flatten() {
            let names_one = a.key.as_ref().starts_with(b"r:") || a.key.as_ref() == b"o:href";
            if names_one && let Ok(value) = a.unescape_value() {
                out.insert(value.into_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXT: &str = r#"<a:extLst><a:ext uri="{96DAC541-7B7A-43D3-8B79-37D633B846F1}"><asvg:svgBlip r:embed="rId9"/></a:ext></a:extLst>"#;

    fn drawing(blip: &str) -> String {
        format!(
            "<w:drawing><wp:inline><wp:extent cx=\"9\" cy=\"9\"/><a:graphic><a:graphicData>\
             <pic:pic><pic:blipFill>{blip}<a:stretch/></pic:blipFill><pic:spPr/></pic:pic>\
             </a:graphicData></a:graphic></wp:inline></w:drawing>"
        )
    }

    fn picture(xml: &str) -> InlineObject {
        InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: "rId20".into(),
                width_emu: 9,
                height_emu: 9,
                media_key: None,
                framing: Default::default(),
            },
            anchor: None,
            source_xml: Some(xml.as_bytes().to_vec()),
            drawing: None,
            look: None,
        }
    }

    fn swapped(xml: &str) -> Option<String> {
        let xml = naming_its_file(&picture(xml))?.source_xml?;
        Some(String::from_utf8(xml).unwrap())
    }

    fn old(xml: &str) -> Vec<String> {
        let mut found = HashSet::new();
        old_files(&picture(xml), &mut found);
        let mut found: Vec<_> = found.into_iter().collect();
        engine::sort::natural(&mut found);
        found
    }

    #[test]
    fn the_markup_names_the_new_file_and_nothing_of_the_old_one() {
        let was = drawing(&format!(
            "<a:blip r:embed=\"rId5\" cstate=\"print\"><a:lum bright=\"1\"/>{EXT}</a:blip>"
        ));
        let now = drawing("<a:blip r:embed=\"rId20\"><a:lum bright=\"1\"/></a:blip>");
        assert_eq!(swapped(&was), Some(now.clone()));
        assert_eq!(old(&was), ["rId5", "rId9"]);
        assert_eq!((swapped(&now), old(&now)), (None, vec![]), "it does now");
    }

    #[test]
    fn a_linked_picture_is_linked_no_more() {
        let was = drawing("<a:blip r:link=\"rId7\"/>");
        assert_eq!(swapped(&was), Some(drawing("<a:blip r:embed=\"rId20\"/>")));
        assert_eq!(old(&was), ["rId7"]);
    }

    #[test]
    fn a_vml_picture_loses_the_crop_of_the_old_one() {
        let was = "<w:pict><v:shape style=\"width:9pt\"><v:imagedata r:id=\"rId8\" \
                   o:title=\"a > b\" cropleft=\"6554f\"/><w10:wrap/></v:shape></w:pict>";
        let now = "<w:pict><v:shape style=\"width:9pt\"><v:imagedata r:id=\"rId20\" \
                   o:title=\"a > b\"/><w10:wrap/></v:shape></w:pict>";
        assert_eq!(swapped(was).as_deref(), Some(now));
        assert_eq!(old(was), ["rId8"]);
    }

    /// Issue #1397 - pasted markup names its file itself. The one that was
    /// replaced is asked for no more, with all that was made of it; a picture
    /// nobody replaced keeps what it says.
    #[test]
    fn a_save_is_not_asked_for_the_file_that_was_replaced() {
        let asked = |xml: &str| {
            let xml = markup_to_write(&picture(xml)).into_owned();
            String::from_utf8(xml).unwrap()
        };
        let pasted = |key: &str| drawing(&format!("<a:blip r:embed=\"/{key}\">{EXT}</a:blip>"));
        let now = drawing("<a:blip r:embed=\"rId20\"></a:blip>");
        assert_eq!(asked(&pasted("nge_img_2")), now);
        assert_eq!(asked(&pasted("rId20")), pasted("rId20"), "its own file");
        assert_eq!(old(&pasted("word/media/a.png"))[0], "/word/media/a.png");
    }

    /// A picture made here has no markup but what it says of itself.
    #[test]
    fn a_picture_without_markup_is_left_alone() {
        let own = "<wp:docPr id=\"1\" name=\"Picture\" descr=\"A dog\"/>";
        assert_eq!((swapped(own), old(own)), (None, vec![]));
    }
}
