//! Issue #862 — what an emptied content control shows: the text of the
//! glossary entry its `<w:placeholder><w:docPart w:val>` names, in the
//! character style `PlaceholderText`.

use engine::{DocumentTree, SpanStyle};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// Where Word keeps the entries.
pub const GLOSSARY_PART: &str = "word/glossary/document.xml";

/// The style id Word gives the placeholder's runs.
pub const PLACEHOLDER_STYLE: &str = "PlaceholderText";

fn attr(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// The text of the glossary entry called `name` (its first paragraph).
/// `None` when the part holds no such entry or the entry no text.
pub fn placeholder_text(glossary: &[u8], name: &str) -> Option<String> {
    let mut reader = Reader::from_reader(glossary);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = false;
    let mut buf = Vec::new();
    let (mut wanted, mut in_props, mut in_text, mut in_body) = (false, false, false, false);
    let mut text = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"docPart" => {
                    wanted = false;
                    text.clear();
                }
                b"docPartPr" => in_props = true,
                b"docPartBody" => in_body = true,
                b"name" if in_props => wanted |= attr(&e, b"val").as_deref() == Some(name),
                b"t" => in_text = wanted && in_body,
                _ => {}
            },
            Ok(Event::Empty(e)) if in_props && e.local_name().as_ref() == b"name" => {
                wanted |= attr(&e, b"val").as_deref() == Some(name);
            }
            Ok(Event::Text(t)) if in_text => {
                if let Ok(s) = t.unescape() {
                    text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"docPartPr" => in_props = false,
                b"t" => in_text = false,
                b"p" if wanted && in_body && !text.trim().is_empty() => return Some(text),
                b"docPartBody" => in_body = false,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// The look of a placeholder: `doc`'s own style for it, as Word writes it
/// (`<w:rStyle>` and nothing beside it), or Word's grey where the document has
/// none.
pub fn placeholder_style(doc: &DocumentTree) -> SpanStyle {
    let by_id = doc.char_styles.get(PLACEHOLDER_STYLE);
    let id = by_id
        .map(|s| s.id.clone())
        .or_else(|| doc.char_style_named("Placeholder Text"));
    let color = id.is_none().then_some([0x66, 0x66, 0x66, 0xFF]);
    SpanStyle {
        char_style: id,
        color,
        ..SpanStyle::default()
    }
}

/// The look of text typed into a control: `<w:sdtPr><w:rPr>`.
pub fn control_run_style(run_props: Option<&[u8]>) -> SpanStyle {
    run_props
        .map(crate::schema::ct_rpr::mark_rpr_style)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLOSSARY: &str = r#"<w:glossaryDocument xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docParts>
<w:docPart><w:docPartPr><w:name w:val="ONE"/></w:docPartPr><w:docPartBody><w:p><w:r><w:t>First</w:t></w:r></w:p></w:docPartBody></w:docPart>
<w:docPart><w:docPartPr><w:name w:val="TWO"/></w:docPartPr><w:docPartBody><w:p><w:r><w:rPr><w:rStyle w:val="PlaceholderText"/></w:rPr><w:t xml:space="preserve">Name &amp; </w:t></w:r><w:r><w:t>date</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p></w:docPartBody></w:docPart>
</w:docParts></w:glossaryDocument>"#;

    #[test]
    fn the_named_entry_gives_the_text() {
        let text = |n| placeholder_text(GLOSSARY.as_bytes(), n);
        assert_eq!(text("ONE").as_deref(), Some("First"));
        assert_eq!(text("TWO").as_deref(), Some("Name & date"));
        assert_eq!(text("THREE"), None);
        assert_eq!(placeholder_text(b"<not xml", "ONE"), None);
    }

    #[test]
    fn the_placeholder_takes_the_documents_style_or_grey() {
        let grey = Some([0x66, 0x66, 0x66, 0xFF]);
        for (id, name) in [
            ("PlaceholderText", "Placeholder Text"),
            ("Platzhaltertext", "Placeholder Text"),
            ("Other", "Other"),
        ] {
            let mut doc = DocumentTree::from_text("");
            let style = engine::char_styles::CharacterStyle {
                id: id.into(),
                name: name.into(),
                run: SpanStyle {
                    color: Some([0x11, 0x22, 0x33, 0xFF]),
                    ..SpanStyle::default()
                },
                ..Default::default()
            };
            doc.char_styles.insert(id.into(), style);
            let named = (id != "Other").then(|| id.to_owned());
            let look = placeholder_style(&doc);
            let color = named.is_none().then_some(grey).flatten();
            assert_eq!((look.char_style, look.color), (named, color), "{id}");
        }
    }
}
