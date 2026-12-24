//! Issues #246 / #274 — the opening of a field (`begin` … `separate`, or a
//! `<w:fldSimple>` start tag) on its way back into the file.
//!
//! The source of a field ([`FieldSource`]) holds what the model does not know:
//! the `<w:ffData>` of a text form field with its name bookmark, `w:fldLock`
//! and `w:dirty`, the ids and the look of its runs, the spaces around its
//! code, the runs of a field nested in the code. A code that was edited is
//! put INTO these bytes: the letters that changed, nothing else. The bytes are
//! read again afterwards, and only what then says exactly the new code is
//! written; where a nested field would have to come or go there is no such
//! change, and the writer builds the standard form.

use std::borrow::Cow;
use std::ops::Range;

use engine::FieldSource;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

use super::{push_escaped, push_escaped_attr};
use crate::schema::ct_rpr::attr_val;
use crate::schema::drawing_places::attr_range;

const SIMPLE: &str = "<w:fldSimple";

pub(super) fn is_simple(source: &FieldSource) -> bool {
    source.is_element()
}

/// The opening of a field whose code is `code` now, as a place inside or
/// outside a tracked deletion spells it. `None`: it has no source, or none
/// that can say this code there.
pub(super) fn opening<'a>(
    source: &'a FieldSource,
    code: &str,
    in_del: bool,
) -> Option<Cow<'a, str>> {
    /* `<w:del>` holds runs, never a `<w:fldSimple>`; of the other changes
    `simple_field_nests` says so. */
    if source.open.is_empty() || (in_del && is_simple(source)) {
        return None;
    }
    let open = String::from_utf8_lossy(&source.open);
    let open = if source.is_current(code) {
        open
    } else {
        Cow::Owned(with_code(&open, &source.instruction, code)?)
    };
    Some(in_place(open, in_del))
}

/// The runs of a field as a place inside or outside a tracked deletion spells
/// their code (§17.16.13).
pub(super) fn in_place(runs: Cow<'_, str>, in_del: bool) -> Cow<'_, str> {
    let (from, to) = if in_del {
        ("w:instrText", "w:delInstrText")
    } else {
        ("w:delInstrText", "w:instrText")
    };
    if !runs.contains(&format!("<{from}")) {
        return runs;
    }
    let runs = runs.replace(&format!("<{from}"), &format!("<{to}"));
    Cow::Owned(runs.replace(&format!("</{from}>"), &format!("</{to}>")))
}

/// One letter of a code and the bytes that spell it.
struct Letter {
    ch: char,
    at: Range<usize>,
    /// Its place in [`Code::elements`]. `None`: a brace around a nested
    /// field's code or the space beside it, which the file has as runs.
    element: Option<usize>,
}

/// One `<w:instrText>`: its start tag, and what stands behind it.
struct Element {
    tag: Range<usize>,
    text: Range<usize>,
}

/// The code of a field as the reader reads it (`parts::document`), with the
/// white space around it.
#[derive(Default)]
struct Code {
    letters: Vec<Letter>,
    elements: Vec<Element>,
}

impl Code {
    fn read(open: &str) -> Option<Self> {
        let mut code = Self::default();
        if open.starts_with(SIMPLE) {
            code.letters = letters(open, attr_range(open, "w:instr")?, 0)?;
            return Some(code);
        }
        let mut reader = Reader::from_str(open);
        reader.config_mut().trim_text(false);
        /* The open fields, this one first; `true` once the result began. */
        let mut fields: Vec<(Vec<Letter>, bool)> = Vec::new();
        let mut inside = false;
        loop {
            let from = reader.buffer_position() as usize;
            let event = reader.read_event().ok()?;
            let to = reader.buffer_position() as usize;
            match event {
                Event::Eof => break,
                Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"w:fldChar" => {
                    match attr_val(&e, b"w:fldCharType").as_deref().map(str::trim) {
                        Some("begin") => fields.push((Vec::new(), false)),
                        Some("separate") => fields.last_mut()?.1 = true,
                        Some("end") => {
                            let (nested, _) = fields.pop()?;
                            let (letters, shown) = fields.last_mut()?;
                            if !*shown {
                                join(letters, nested, from);
                            }
                        }
                        _ => {}
                    }
                }
                Event::Start(e) if is_code(e.name().as_ref()) => {
                    inside = true;
                    code.elements.push(Element {
                        tag: from..to,
                        text: to..to,
                    });
                }
                Event::End(e) if is_code(e.name().as_ref()) => {
                    inside = false;
                    code.elements.last_mut()?.text.end = from;
                }
                Event::Text(_) if inside => {
                    let element = code.elements.len() - 1;
                    let more = letters(open, from..to, element)?;
                    fields.last_mut()?.0.extend(more);
                }
                _ => {}
            }
        }
        let [(letters, _)] = <[_; 1]>::try_from(fields).ok()?;
        code.letters = letters;
        Some(code)
    }

    /// Where the code stands in the letters, without the white space around it.
    fn place(&self) -> Range<usize> {
        let letter = |l: &Letter| !l.ch.is_whitespace();
        let start = self.letters.iter().position(letter).unwrap_or(0);
        let end = self.letters.iter().rposition(letter).map_or(0, |i| i + 1);
        start..end
    }

    fn says(&self, code: &str) -> bool {
        let letters = &self.letters[self.place()];
        letters.iter().map(|l| l.ch).eq(code.chars())
    }
}

fn is_code(name: &[u8]) -> bool {
    matches!(name, b"w:instrText" | b"w:delInstrText")
}

/// The letters `open` has at `range`, a reference as the one it stands for.
fn letters(open: &str, range: Range<usize>, element: usize) -> Option<Vec<Letter>> {
    let mut out = Vec::with_capacity(range.len());
    let mut at = range.start;
    while at < range.end {
        let rest = open.get(at..range.end)?;
        let mut ch = rest.chars().next()?;
        let mut len = ch.len_utf8();
        if ch == '&' {
            len = rest.find(';')? + 1;
            let spelled = quick_xml::escape::unescape(&rest[..len]).ok()?;
            let mut chars = spelled.chars();
            ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
        }
        out.push(Letter {
            ch,
            at: at..at + len,
            element: Some(element),
        });
        at += len;
    }
    Some(out)
}

/// The code of a field that ended at byte `at`, in the code around it:
/// `{ CODE }`.
fn join(outer: &mut Vec<Letter>, mut nested: Vec<Letter>, at: usize) {
    let brace = |ch| Letter {
        ch,
        at: at..at,
        element: None,
    };
    while nested.last().is_some_and(|l| l.ch.is_whitespace()) {
        nested.pop();
    }
    outer.extend(['{', ' '].map(brace));
    outer.extend(nested.into_iter().skip_while(|l| l.ch.is_whitespace()));
    outer.extend([' ', '}'].map(brace));
}

/// Bytes that become something else.
struct Change {
    at: Range<usize>,
    with: String,
}

fn with_code(open: &str, was: &str, now: &str) -> Option<String> {
    let code = Code::read(open)?;
    if !code.says(was) {
        return None;
    }
    let mut changes = Vec::new();
    let now_letters: Vec<char> = now.chars().collect();
    find_changes(&code.letters, code.place(), &now_letters, &mut changes)?;
    let escape = if open.starts_with(SIMPLE) {
        |text: &str, out: &mut String| {
            let mut value = String::new();
            push_escaped_attr(text, &mut value);
            out.push_str(&value.replace('\'', "&apos;"));
        }
    } else {
        push_escaped
    };
    let mut out = String::with_capacity(open.len() + now.len());
    let mut done = 0;
    for change in &changes {
        out.push_str(open.get(done..change.at.start)?);
        escape(&change.with, &mut out);
        done = change.at.end;
    }
    out.push_str(open.get(done..)?);
    let changed = Code::read(&out).filter(|c| c.says(now))?;
    keep_spaces(open, &code.elements, &mut out, &changed.elements);
    Some(out)
}

/// What turns the letters `place` into `now`: what is equal at both ends
/// stays, and so does every nested field in between.
fn find_changes(
    all: &[Letter],
    place: Range<usize>,
    now: &[char],
    changes: &mut Vec<Change>,
) -> Option<()> {
    let old = &all[place.clone()];
    let (mut head, mut tail) = equal_ends(old, now);
    /* Not through the braces of a nested field. */
    let brace = |i: usize| old.get(i).is_some_and(|l| l.element.is_none());
    while head > 0 && brace(head - 1) && brace(head) {
        head -= 1;
    }
    while tail > 0 && brace(old.len() - tail) && brace(old.len() - tail - 1) {
        tail -= 1;
    }
    let mut rest = &now[head..now.len() - tail];
    let mut from = place.start + head;
    let to = place.end - tail;
    while let Some(start) = (from..to).find(|&i| all[i].element.is_none()) {
        let end = (start..to)
            .find(|&i| all[i].element.is_some())
            .unwrap_or(to);
        let braces = &all[start..end];
        let at = rest
            .windows(braces.len())
            .position(|w| braces.iter().map(|l| &l.ch).eq(w))?;
        replace(all, from..start, &rest[..at], changes)?;
        rest = &rest[at + braces.len()..];
        from = end;
    }
    replace(all, from..to, rest, changes)
}

/// How many letters `old` and `now` have in common at the start and, behind
/// that, at the end.
fn equal_ends(old: &[Letter], now: &[char]) -> (usize, usize) {
    let same = |(l, ch): &(&Letter, &char)| l.ch == **ch;
    let head = old.iter().zip(now).take_while(same).count();
    let ends = old[head..].iter().rev().zip(now[head..].iter().rev());
    (head, ends.take_while(same).count())
}

/// The letters `place`, no brace among them, become `now`. What is new stands
/// where the first letter it replaces stood, else behind the letter in front.
fn replace(
    all: &[Letter],
    place: Range<usize>,
    now: &[char],
    changes: &mut Vec<Change>,
) -> Option<()> {
    let (head, tail) = equal_ends(&all[place.clone()], now);
    let gone = place.start + head..place.end - tail;
    let with: String = now[head..now.len() - tail].iter().collect();
    if gone.is_empty() && with.is_empty() {
        return Some(());
    }
    let own = |i: usize| all.get(i).filter(|l| l.element.is_some());
    let at = if gone.is_empty() {
        let in_front = gone.start.checked_sub(1).and_then(own);
        in_front
            .map(|l| l.at.end)
            .or_else(|| own(gone.start).map(|l| l.at.start))?
    } else {
        all[gone.start].at.start
    };
    changes.push(Change { at: at..at, with });
    for letter in &all[gone] {
        match changes.last_mut() {
            Some(last) if last.at.end == letter.at.start => last.at.end = letter.at.end,
            _ => changes.push(Change {
                at: letter.at.clone(),
                with: String::new(),
            }),
        }
    }
    Some(())
}

/// Issue #199's rule for text, for a code: an element that says nothing about
/// its spaces and has some at an end only now, says that they count.
fn keep_spaces(open: &str, was: &[Element], out: &mut String, now: &[Element]) {
    let edge = |text: Option<&str>| {
        text.is_some_and(|t| t.starts_with(char::is_whitespace) || t.ends_with(char::is_whitespace))
    };
    for (was, now) in was.iter().zip(now).rev() {
        let said = out
            .get(now.tag.clone())
            .is_none_or(|tag| attr_range(tag, "xml:space").is_some());
        if !said && edge(out.get(now.text.clone())) && !edge(open.get(was.text.clone())) {
            out.insert_str(now.tag.end - 1, " xml:space=\"preserve\"");
        }
    }
}

#[cfg(test)]
#[path = "writer_field_code_tests.rs"]
mod tests;
