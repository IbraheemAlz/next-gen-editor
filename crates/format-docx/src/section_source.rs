//! Issue #102 — a section that got another header or footer keeps everything
//! else its source `<w:sectPr>` says: the vertical alignment of a cover page,
//! the line grid, and whatever the model does not know.

use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// `src`, one `<w:sectPr>` element, with `references` in place of the header
/// and footer references it has. `None` when it is an empty element (there is
/// nothing to keep) or cannot be read.
pub(crate) fn with_references(src: &str, references: &str) -> Option<String> {
    let mut reader = Reader::from_str(src);
    reader.config_mut().trim_text(false);
    let is_reference =
        |name: &[u8]| matches!(name, b"w:headerReference" | b"w:footerReference");
    let mut out = String::with_capacity(src.len() + references.len());
    /* What of `src` is in `out`, or left out of it, up to here. */
    let mut done = None;
    let (mut depth, mut pos) = (0usize, 0usize);
    let mut in_reference = false;
    loop {
        let event = reader.read_event().ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                depth += 1;
                if depth == 1 {
                    /* The references are the first children (CT_SectPr). */
                    out.push_str(src.get(..end)?);
                    out.push_str(references);
                    done = Some(end);
                } else if depth == 2 && is_reference(e.name().as_ref()) {
                    out.push_str(src.get(done?..pos)?);
                    in_reference = true;
                }
            }
            Event::Empty(e) if depth == 1 && is_reference(e.name().as_ref()) => {
                out.push_str(src.get(done?..pos)?);
                done = Some(end);
            }
            Event::End(_) => {
                if depth == 2 && in_reference {
                    done = Some(end);
                    in_reference = false;
                }
                depth = depth.checked_sub(1)?;
            }
            _ => {}
        }
        pos = end;
    }
    out.push_str(src.get(done?..)?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &str = "<w:headerReference w:type=\"first\" r:id=\"new\"/>";

    #[test]
    fn only_the_references_change() {
        let rest = "<w:pgSz w:w=\"11906\"/> <w:vAlign w:val=\"center\"/>\
<w:sectPrChange w:id=\"1\"><w:sectPr><w:headerReference r:id=\"old\"/></w:sectPr></w:sectPrChange>";
        let open = "<w:sectPr w:rsidR=\"00A1\">";
        for old in [
            "",
            "<w:headerReference w:type=\"default\" r:id=\"a\"/>",
            "<w:headerReference r:id=\"a\"></w:headerReference><w:footerReference r:id=\"b\"/>",
        ] {
            let src = format!("{open}{old}{rest}</w:sectPr>");
            assert_eq!(
                with_references(&src, NEW).as_deref(),
                Some(format!("{open}{NEW}{rest}</w:sectPr>").as_str())
            );
        }
        let src = format!("{open}{rest}<w:footerReference r:id=\"b\"/></w:sectPr>");
        assert_eq!(
            with_references(&src, ""),
            Some(format!("{open}{rest}</w:sectPr>"))
        );
    }

    #[test]
    fn an_empty_or_broken_element_is_written_anew() {
        assert_eq!(with_references("<w:sectPr/>", NEW), None);
        assert_eq!(with_references("<w:sectPr w:rsidR=\"1\"/>", NEW), None);
        assert_eq!(with_references("<w:sectPr><w:pgSz></w:sectPr>", NEW), None);
        assert_eq!(with_references("", NEW), None);
    }
}
