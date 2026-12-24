//! Issue #899 — a formula put in or deleted as a whole while Word recorded
//! changes.
//!
//! Word writes such a change INTO the formula: `<w:ins>` / `<w:del>` around
//! each of its runs, and in the `<m:ctrlPr>` of each object. In the model the
//! formula is one character with one change over it, as when it is recorded
//! here, so the reader takes the marks out of the formula and puts one around
//! it. A formula that was changed in part keeps its marks: it reads as the
//! changed one, and a save writes them back.

use super::is_formula;
use crate::parts::document::mark_revision;
use engine::{Revision, RevisionKind};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

fn kind_of(name: &[u8]) -> Option<RevisionKind> {
    match name {
        b"w:ins" => Some(RevisionKind::Insert),
        b"w:del" => Some(RevisionKind::Delete),
        _ => None,
    }
}

/// The change every run of the formula `xml` is part of (without a range), and
/// the formula without its marks. `None` when there is none, or more than one:
/// another reviewer's, or a run outside.
pub(crate) fn whole_change(xml: &[u8]) -> Option<(Revision, Vec<u8>)> {
    /* Almost every formula. */
    let marked = |tag: &[u8]| xml.windows(tag.len()).any(|w| w == tag);
    if !(marked(b"<w:ins") || marked(b"<w:del")) {
        return None;
    }
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut out = Vec::with_capacity(xml.len());
    let mut whole: Option<Revision> = None;
    let (mut depth, mut open, mut root_seen) = (0_usize, false, false);
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let bytes = xml.get(start..reader.buffer_position() as usize)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(event, Event::Empty(_));
                let name = e.name();
                if !root_seen && !is_formula(name.as_ref()) {
                    return None;
                }
                root_seen = true;
                depth += usize::from(!empty);
                if let Some(kind) = kind_of(name.as_ref()) {
                    let change = mark_revision(kind, e);
                    let whole = whole.get_or_insert_with(|| change.clone());
                    /* One inside the other: decided one after the other. */
                    if open || (whole.kind, &whole.author) != (change.kind, &change.author) {
                        return None;
                    }
                    open = !empty;
                    continue;
                }
                /* A run's or an object's own past. */
                if matches!(name.as_ref(), b"w:moveFrom" | b"w:moveTo") {
                    return None;
                }
            }
            Event::End(e) => {
                depth = depth.checked_sub(1)?;
                if kind_of(e.name().as_ref()).is_some() {
                    open = false;
                    continue;
                }
            }
            /* Text of a run that is no part of the change. */
            Event::Text(t) if !open && !t.iter().all(u8::is_ascii_whitespace) => return None,
            Event::CData(_) if !open => return None,
            Event::Eof => break,
            _ => {}
        }
        out.extend_from_slice(bytes);
    }
    (depth == 0).then_some((whole?, out))
}
