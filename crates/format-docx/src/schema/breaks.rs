//! The breaks of a run: which character of a paragraph's text a `<w:br>` is,
//! and how a save spells it (issue #871).
//!
//! What a break says beyond its kind (`w:clear`, an explicit
//! `w:type="textWrapping"`) is not in the model. The source element stands in
//! the paragraph's markup as an [`engine::MarkerRole::Break`] at the
//! character's offset and is written again while the text still has that break
//! there ([`BreakKind::is_spelled_by`]).

use engine::run_content::CARRIAGE_RETURN;
use engine::text_input::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// A break character of a paragraph's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    /// `<w:br/>`.
    Line,
    Page,
    Column,
    /// Issue #357 — `<w:cr/>`: a line break written as the element it was
    /// read from.
    CarriageReturn,
}

impl BreakKind {
    /// The break `ch` is, `None` for text.
    pub fn of(ch: char) -> Option<Self> {
        Some(match ch {
            LINE_BREAK => Self::Line,
            PAGE_BREAK => Self::Page,
            COLUMN_BREAK => Self::Column,
            CARRIAGE_RETURN => Self::CarriageReturn,
            _ => return None,
        })
    }

    /// The character it is in the text.
    pub fn character(self) -> char {
        match self {
            Self::Line => LINE_BREAK,
            Self::Page => PAGE_BREAK,
            Self::Column => COLUMN_BREAK,
            Self::CarriageReturn => CARRIAGE_RETURN,
        }
    }

    /// The break a `<w:br>` start tag makes (ECMA-376 §17.18.3, `ST_BrType`:
    /// what is neither a page nor a column break is a line break).
    pub fn of_br(e: &BytesStart) -> Self {
        let kind = e
            .try_get_attribute(b"w:type")
            .ok()
            .flatten()
            .and_then(|a| a.unescape_value().ok());
        match kind.as_deref().map(str::trim) {
            Some("page") => Self::Page,
            Some("column") => Self::Column,
            _ => Self::Line,
        }
    }

    /// The element as Word writes it.
    pub fn element(self) -> &'static str {
        match self {
            Self::Line => "<w:br/>",
            Self::Page => "<w:br w:type=\"page\"/>",
            Self::Column => "<w:br w:type=\"column\"/>",
            Self::CarriageReturn => "<w:cr/>",
        }
    }

    /// Whether `xml` is one `<w:br …/>` that makes this break.
    pub fn is_spelled_by(self, xml: &[u8]) -> bool {
        let mut reader = Reader::from_reader(xml);
        let mut buf = Vec::new();
        let ours = matches!(
            reader.read_event_into(&mut buf),
            Ok(Event::Empty(e)) if e.name().as_ref() == b"w:br" && Self::of_br(&e) == self
        );
        buf.clear();
        ours && matches!(reader.read_event_into(&mut buf), Ok(Event::Eof))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_and_its_character_name_each_other() {
        for kind in [
            BreakKind::Line,
            BreakKind::Page,
            BreakKind::Column,
            BreakKind::CarriageReturn,
        ] {
            assert_eq!(BreakKind::of(kind.character()), Some(kind));
            assert_eq!(
                kind.is_spelled_by(kind.element().as_bytes()),
                kind != BreakKind::CarriageReturn,
                "{kind:?}: `<w:cr/>` has no attributes to keep"
            );
        }
        assert_eq!(BreakKind::of('a'), None);
    }

    #[test]
    fn a_source_element_spells_one_kind_of_break() {
        for (xml, kind) in [
            (r#"<w:br w:clear="all"/>"#, BreakKind::Line),
            (
                r#"<w:br w:type="textWrapping" w:clear="left"/>"#,
                BreakKind::Line,
            ),
            (r#"<w:br  w:type="page" />"#, BreakKind::Page),
            (
                r#"<w:br w:clear="all" w:type=" column "/>"#,
                BreakKind::Column,
            ),
        ] {
            assert!(kind.is_spelled_by(xml.as_bytes()), "{xml}");
        }
        for xml in [
            r#"<w:br w:type="page"/>"#,
            r#"<w:br/><w:br/>"#,
            "<w:br>",
            "<w:tab/>",
            "",
            "text",
        ] {
            assert!(!BreakKind::Line.is_spelled_by(xml.as_bytes()), "{xml}");
        }
    }
}
