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

use crate::forms::{self, Form};
use crate::reader::ParaOut;

/// A field that has begun.
#[derive(Debug, Default)]
struct Open {
    instruction: String,
    /// Where its result starts: the paragraph of the story, the byte in it.
    /// `None` while its instruction is being read.
    result: Option<(usize, u32)>,
    /// The form field it is.
    form: Option<Form>,
}

/// A field that has ended, its result `from` .. byte `end` of the paragraph
/// it ended in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Closed {
    pub(crate) instruction: String,
    from: (usize, u32),
    end: u32,
    pub(crate) locked: bool,
    pub(crate) form: Option<Form>,
}

impl Closed {
    /// `true` when it ended, in paragraph `para` of the story, without having
    /// shown anything.
    pub(crate) fn is_empty(&self, para: usize) -> bool {
        self.from == (para, self.end)
    }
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

    /// The instruction of the innermost field, while it is being read.
    pub(crate) fn code(&self) -> Option<&str> {
        let top = self.stack.last().filter(|_| self.deeper == 0)?;
        top.result.is_none().then_some(&top.instruction)
    }

    /// The innermost field is `form`.
    pub(crate) fn is_form(&mut self, form: Option<Form>) {
        if let Some(top) = self.stack.last_mut() {
            top.form = form.or(top.form.take());
        }
    }

    /// The innermost field ends at byte `end` of paragraph `para`, `locked` or
    /// not: what it was, when it stands in the text and has a result or is a
    /// form field.
    pub(crate) fn end(&mut self, (para, end): (usize, u32), locked: bool) -> Option<Closed> {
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
        let is_form = field.form.is_some() || forms::needs_data(instruction);
        Some(Closed {
            instruction: instruction.to_owned(),
            from: field.result.or(is_form.then_some((para, end)))?,
            end,
            locked,
            form: field.form,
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

/// `field`, which is `form` and keeps the result it has when it is `locked`
/// (issue #1205).
fn sourced(field: Field, form: Option<&Form>, locked: bool) -> Field {
    let source = match form {
        Some(form) => Some(Box::new(form.source(&field.instruction, locked))),
        None => FieldSource::of_lock(locked),
    };
    Field { source, ..field }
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
        form,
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
                let first = sourced(first, form.as_ref(), locked);
                head.paragraph.add_outer_head(first);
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
            out.fields.extend([sourced(head, None, locked), tail]);
            continue;
        }
        if end <= start || matches!(keyword.as_str(), "EMBED" | "SHAPE") {
            /* What an EMBED or SHAPE field shows is the object itself, and
            that is in the text. */
            continue;
        }
        let field = overlay(start, end, instruction, None);
        let field = sourced(field, form.as_ref(), locked);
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
        assert_eq!(f.end((0, 0), false), None);
        code(&mut f, " = 1 \"a\" ");
        f.separate(0, 0);
        assert!(!f.hides_text());
        let closed = f.end((0, 1), false).expect("the outer field");
        assert_eq!(closed.instruction, "IF { PAGE } = 1 \"a\"");
        assert_eq!((closed.from, closed.end), ((0, 0), 1));
    }

    #[test]
    fn fields_past_the_cap_pair_with_themselves_and_stray_characters_do_nothing() {
        let mut f = OpenFields::default();
        f.separate(0, 0);
        assert_eq!(f.end((0, 0), false), None);
        for _ in 0..MAX_FIELD_NESTING + 3 {
            f.begin();
            f.separate(0, 0);
        }
        assert!(f.hides_text());
        for _ in 0..3 {
            assert_eq!(f.end((0, 0), false), None);
        }
        assert!(!f.hides_text());
        for _ in 0..MAX_FIELD_NESTING {
            assert!(f.end((0, 0), false).is_some());
        }
        assert_eq!(f.end((0, 0), false), None);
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
        assert!(f.end((0, 2), false).is_some_and(|c| c.from == (0, 3)));
    }
}
