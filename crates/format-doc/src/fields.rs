//! Fields ([MS-DOC] 2.8.25 `Plcfld`, 2.9.88 `Fld`): a begin character
//! (0x13), the instruction, a separator (0x14), the result as it was last
//! shown, an end character (0x15); a field without a result has no
//! separator. Fields nest in either part.
//!
//! The rules are the `.docx` reader's (`w:fldChar`, issues #81 and #350), so
//! a field reads the same whichever file it comes from: what stands in an
//! instruction is never text of the document; a field inside another's
//! instruction becomes part of that instruction; an instruction ends with
//! its paragraph at the latest, a result may run on into later ones.

use engine::{Field, FieldInstruction, FieldSource, FieldSpan, Hyperlink};
use format_docx::parts::document::MAX_FIELD_NESTING;

use crate::reader::ParaOut;

/// A field that has begun.
#[derive(Debug, Default)]
struct Open {
    instruction: String,
    /// Where its result starts: the paragraph of the story, the byte in it.
    /// `None` while its instruction is being read.
    result: Option<(usize, u32)>,
}

/// A field that has ended, its result `from` .. byte `end` of the paragraph
/// it ended in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Closed {
    instruction: String,
    from: (usize, u32),
    end: u32,
    locked: bool,
}

/// The fields open at one place of a story.
#[derive(Debug, Default)]
pub(crate) struct OpenFields {
    stack: Vec<Open>,
    /// Fields nested deeper than the model goes: only counted, so that
    /// their characters pair with them.
    deeper: u32,
}

impl OpenFields {
    pub(crate) fn begin(&mut self) {
        if self.deeper > 0 || self.stack.len() >= MAX_FIELD_NESTING {
            self.deeper = self.deeper.saturating_add(1);
        } else {
            self.stack.push(Open::default());
        }
    }

    /// The result starts at byte `at` of paragraph `para`.
    pub(crate) fn separate(&mut self, para: usize, at: u32) {
        if self.deeper == 0
            && let Some(top) = self.stack.last_mut()
        {
            top.result = Some((para, at));
        }
    }

    /// The innermost field ends at byte `end`, `locked` or not: what it was,
    /// when it stands in the text and has a result.
    pub(crate) fn end(&mut self, end: u32, locked: bool) -> Option<Closed> {
        if self.deeper > 0 {
            self.deeper -= 1;
            return None;
        }
        let field = self.stack.pop()?;
        let instruction = field.instruction.trim();
        if let Some(outer) = self.stack.last_mut().filter(|f| f.result.is_none()) {
            outer.instruction.push_str("{ ");
            outer.instruction.push_str(instruction);
            outer.instruction.push_str(" }");
            return None;
        }
        if self.hides_text() {
            return None;
        }
        Some(Closed {
            instruction: instruction.to_owned(),
            from: field.result?,
            end,
            locked,
        })
    }

    /// `true` inside an instruction, a nested field's result there included.
    pub(crate) fn hides_text(&self) -> bool {
        self.deeper > 0 || self.stack.iter().any(|f| f.result.is_none())
    }

    /// A character of hidden text: part of the innermost field's
    /// instruction while that is being read.
    pub(crate) fn hidden_char(&mut self, c: char) {
        if self.deeper == 0
            && let Some(top) = self.stack.last_mut().filter(|f| f.result.is_none())
        {
            top.instruction.push(c);
        }
    }

    /// The paragraph ends: a field still in its instruction ends with it (a
    /// stray begin character must not hide the rest of the document).
    pub(crate) fn paragraph_ends(&mut self) {
        self.deeper = 0;
        if let Some(i) = self.stack.iter().position(|f| f.result.is_none()) {
            self.stack.truncate(i);
        }
    }
}

/// What the fields that ended in one paragraph are in the model.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Overlays {
    pub(crate) fields: Vec<Field>,
    pub(crate) hyperlinks: Vec<Hyperlink>,
}

fn overlay(start: u32, end: u32, instruction: String, span: Option<FieldSpan>) -> Field {
    Field {
        start,
        end,
        instruction,
        span,
        source: None,
    }
}

/// `field`, which keeps the result it has when it is `locked` (issue #1205).
fn with_lock(field: Field, locked: bool) -> Field {
    Field {
        source: FieldSource::of_lock(locked),
        ..field
    }
}

/// The model of the fields that ended in the paragraph that comes after
/// `before` in its story: `in_table` says whether it stands in a table. A
/// result that began in an earlier paragraph puts the field's head there.
pub(crate) fn overlays(closed: Vec<Closed>, in_table: bool, before: &mut [ParaOut]) -> Overlays {
    let mut out = Overlays::default();
    for Closed {
        instruction,
        from: (para, start),
        end,
        locked,
    } in closed
    {
        if instruction.is_empty() {
            continue;
        }
        if para < before.len() {
            /* Neither end stands in a table: a cell's text is no result of
            a field outside it. */
            let head = &mut before[para];
            if !in_table && head.mark.depth == 0 {
                let len = head.paragraph.text.len() as u32;
                let first = overlay(start.min(len), len, instruction, Some(FieldSpan::Head));
                head.paragraph.add_outer_head(with_lock(first, locked));
                let tail = overlay(0, end, String::new(), Some(FieldSpan::Tail));
                out.fields.push(tail);
            }
            continue;
        }
        let keyword = FieldInstruction::parse(&instruction).keyword;
        if keyword == "TOC" && !in_table {
            /* A table of contents is a region, even in one paragraph. */
            let head = overlay(start, end.max(start), instruction, Some(FieldSpan::Head));
            let tail = overlay(0, end, String::new(), Some(FieldSpan::Tail));
            out.fields.extend([with_lock(head, locked), tail]);
            continue;
        }
        if end <= start || matches!(keyword.as_str(), "EMBED" | "SHAPE") {
            /* What an EMBED or SHAPE field shows is the object itself, and
            that is in the text. */
            continue;
        }
        let field = with_lock(overlay(start, end, instruction, None), locked);
        match field.as_hyperlink() {
            Some(link) => out.hyperlinks.push(link),
            None => out.fields.push(field),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(f: &mut OpenFields, text: &str) {
        text.chars().for_each(|c| f.hidden_char(c));
    }

    #[test]
    fn a_field_inside_an_instruction_joins_it() {
        let mut f = OpenFields::default();
        f.begin();
        code(&mut f, " IF ");
        f.begin();
        code(&mut f, " PAGE ");
        f.separate(0, 0);
        assert!(f.hides_text());
        code(&mut f, "7");
        assert_eq!(f.end(0, false), None);
        code(&mut f, " = 1 \"a\" ");
        f.separate(0, 0);
        assert!(!f.hides_text());
        let closed = f.end(1, false).expect("the outer field");
        assert_eq!(closed.instruction, "IF { PAGE } = 1 \"a\"");
        assert_eq!((closed.from, closed.end), ((0, 0), 1));
    }

    #[test]
    fn fields_past_the_cap_pair_with_themselves_and_stray_characters_do_nothing() {
        let mut f = OpenFields::default();
        f.separate(0, 0);
        assert_eq!(f.end(0, false), None);
        for _ in 0..MAX_FIELD_NESTING + 3 {
            f.begin();
            f.separate(0, 0);
        }
        assert!(f.hides_text());
        for _ in 0..3 {
            assert_eq!(f.end(0, false), None);
        }
        assert!(!f.hides_text());
        for _ in 0..MAX_FIELD_NESTING {
            assert!(f.end(0, false).is_some());
        }
        assert_eq!(f.end(0, false), None);
    }

    #[test]
    fn a_paragraph_end_closes_what_is_still_an_instruction() {
        let mut f = OpenFields::default();
        f.begin();
        f.separate(0, 3);
        f.begin();
        code(&mut f, " never closed");
        f.paragraph_ends();
        assert!(!f.hides_text());
        assert!(f.end(2, false).is_some_and(|c| c.from == (0, 3)));
    }
}
