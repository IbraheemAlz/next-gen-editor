//! Issue #1133 — a paragraph mark in the result of a field.
//!
//! Enter, a page break or a pasted line break inside a date cuts its result:
//! the field goes on over both paragraphs, as Word writes one, with its two
//! ends for overlays ([`FieldSpan`]). When the mark goes again (Backspace, a
//! rejected change) the field is within one paragraph again, with the code and
//! the markup it had. A table of contents keeps its two ends wherever they
//! stand: it is brought up to date as a stretch of paragraphs.

use crate::{Field, FieldSource, FieldSpan, Paragraph};

impl FieldSource {
    /// A `<w:fldSimple>`, which holds its result: it cannot reach out of its
    /// paragraph.
    pub fn is_element(&self) -> bool {
        self.open.starts_with(b"<w:fldSimple")
    }
}

impl Field {
    /// This local field with its result cut at the byte `at`: its beginning,
    /// for the paragraph that ends there, and its end, for the one behind.
    pub(crate) fn cut_at(&self, at: u32) -> (Field, Field) {
        let close = |s: &FieldSource| {
            let close = Some(&s.close).filter(|c| !c.is_empty() && !s.is_element());
            close.map(|close| FieldSource {
                close: close.clone(),
                ..FieldSource::default()
            })
        };
        let head = Field {
            end: at,
            span: Some(FieldSpan::Head),
            ..self.clone()
        };
        let tail = Field {
            start: 0,
            end: self.end - at,
            instruction: String::new(),
            span: Some(FieldSpan::Tail),
            source: self.source.as_deref().and_then(close).map(Box::new),
        };
        (head, tail)
    }

    /// The field that begins with `self` and ends with `tail`, both in one
    /// paragraph.
    fn whole_with(&self, tail: &Field) -> Field {
        let mut whole = Field {
            end: tail.end,
            span: None,
            ..self.clone()
        };
        if let (Some(own), Some(end)) = (whole.source.as_deref_mut(), &tail.source)
            && own.close.is_empty()
        {
            own.close.clone_from(&end.close);
        }
        /* What was typed around the mark stays, too. */
        whole.note_by_hand();
        whole
    }
}

/// The fields of a paragraph joined from two, the first `front` of them from
/// the first one: one cut by the mark between them is whole again.
pub(crate) fn join_cut_fields(fields: &mut Vec<Field>, front: usize) {
    if fields[..front].iter().all(Field::is_local) {
        return;
    }
    let ends = Paragraph {
        fields: std::mem::take(fields),
        ..Paragraph::default()
    };
    let order = ends.field_ends();
    *fields = ends.fields;
    let mut open = Vec::new();
    let mut gone = Vec::new();
    for (_, i) in order {
        if fields[i].span == Some(FieldSpan::Head) {
            open.push(i);
        } else if let Some(head) = open.pop()
            && head < front
            && front <= i
            && fields[head].keyword() != "TOC"
        {
            fields[head] = fields[head].whole_with(&fields[i]);
            gone.push(i);
        }
    }
    let mut index = 0;
    fields.retain(|f| {
        let ended = gone.contains(&index);
        index += 1;
        !ended && (!f.is_local() || f.start < f.end)
    });
}

#[cfg(test)]
#[path = "cut_fields_tests.rs"]
mod tests;
