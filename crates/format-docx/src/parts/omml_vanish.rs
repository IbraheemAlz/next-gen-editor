//! Issue #857 — a formula that is hidden text.
//!
//! In a file a formula has no formatting of its own: each of its runs says
//! `<w:vanish/>` in its `<w:rPr>`, and each object in its `<m:ctrlPr>`, the
//! formatting a fraction's bar is drawn with. In the model it is one object,
//! hidden by the span over it as a picture is. The reader makes that span of
//! what the runs agree on ([`vanish_span`]); a save writes the span's word
//! into the bytes where they say something else ([`with_vanish`]).

use super::{Walk, object};
use crate::schema::ct_rpr::rpr_child_rank;
use engine::{InlineObject, SpanStyle, StyleRun};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// What the runs of a formula say about hidden text, the ones that hold any.
#[derive(Clone, Copy, Default)]
pub(super) struct Said {
    hidden: bool,
    shown: bool,
    nothing: bool,
}

impl Said {
    pub(super) fn note(&mut self, vanish: Option<bool>) {
        match vanish {
            Some(true) => self.hidden = true,
            Some(false) => self.shown = true,
            None => self.nothing = true,
        }
    }

    /// Some of the formula is hidden, some of it shows.
    pub(super) fn in_part(self) -> bool {
        self.hidden && (self.shown || self.nothing)
    }

    /// The word they all have, `None` when they have none or not the same.
    fn whole(self) -> Option<bool> {
        match (self.hidden, self.shown, self.nothing) {
            (true, false, false) => Some(true),
            (false, true, false) => Some(false),
            _ => None,
        }
    }
}

fn said(xml: &[u8]) -> Said {
    /* Almost no formula has the element; those are not read again. */
    if xml.windows(8).any(|w| w == b"w:vanish") {
        Walk::over(xml, false).said
    } else {
        Said::default()
    }
}

/// The span over a formula just read, when its runs agree about hidden text.
pub(crate) fn vanish_span(formula: &InlineObject) -> Option<StyleRun> {
    let vanish = said(formula.source_xml.as_deref()?).whole()?;
    Some(StyleRun {
        start: formula.at,
        end: formula.at + '\u{FFFC}'.len_utf8() as u32,
        style: SpanStyle {
            vanish: Some(vanish),
            ..SpanStyle::default()
        },
    })
}

/// The bytes of a formula under a span that says `want`. They stay what they
/// are while they say the same, and while a formula hidden only in part is not
/// to be hidden whole: the page leaves out what they hide.
pub(super) fn with_vanish(xml: Cow<'_, [u8]>, want: Option<bool>) -> Cow<'_, [u8]> {
    let said = said(&xml);
    if said.whole() == want || (said.in_part() && want != Some(true)) {
        return xml;
    }
    let mark = match want {
        Some(true) => "<w:vanish/>",
        Some(false) => "<w:vanish w:val=\"0\"/>",
        None => "",
    };
    marked(&xml, mark).map_or(xml, Cow::Owned)
}

/// `xml` with `mark` as the word of every run and of every object. Only
/// `<w:vanish>` elements and what one needs around it change.
fn marked(xml: &[u8], mark: &str) -> Option<Vec<u8>> {
    let within = |name: &str, inner: &str| match inner {
        "" => String::new(),
        _ => format!("<{name}>{inner}</{name}>"),
    };
    let run_format = within("w:rPr", mark);
    let control = within("m:ctrlPr", &run_format);
    let vanish_rank = rpr_child_rank(b"w:vanish");
    let mut out = Vec::with_capacity(xml.len() + 64);
    /* An element was opened that should begin with the one named here; what
    to write in front of its content when it does not. */
    let mut due: Option<(String, String)> = None;
    /* The object's properties being read, while they have no `<m:ctrlPr>`:
    it is their last child. */
    let mut properties: Option<String> = None;
    /* In a `<w:rPr>` that has not got the mark yet. */
    let mut unmarked = false;
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event_into(&mut buf).ok()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let name = std::str::from_utf8(e.name().0).ok()?.to_owned();
                /* Taken whole: they hold nothing that is to be marked. */
                if !empty && matches!(name.as_str(), "w:vanish" | "w:rPrChange" | "m:rPr") {
                    let end = e.to_end().into_owned();
                    reader.read_to_end_into(end.name(), &mut Vec::new()).ok()?;
                }
                let bytes = xml.get(start..reader.buffer_position() as usize)?;
                if unmarked && rpr_child_rank(name.as_bytes()) > vanish_rank {
                    out.extend_from_slice(mark.as_bytes());
                    unmarked = false;
                }
                let mut opened = None;
                match due.take() {
                    /* `<m:rPr>` stands in front of a run's `<w:rPr>`, a
                    tracked change of an object around it. */
                    waiting if matches!(name.as_str(), "m:rPr" | "w:ins" | "w:del") => {
                        due = waiting;
                    }
                    Some((first, _)) if first == name => opened = Some(()),
                    Some((_, missing)) => out.extend_from_slice(missing.as_bytes()),
                    None => {}
                }
                match name.as_str() {
                    "w:vanish" => {}
                    "w:rPr" | "m:ctrlPr" if empty => {
                        let filled = if name == "w:rPr" { &run_format } else { &control };
                        out.extend_from_slice(if filled.is_empty() {
                            bytes
                        } else {
                            filled.as_bytes()
                        });
                        properties = None;
                    }
                    _ => {
                        out.extend_from_slice(bytes);
                    }
                }
                let _ = opened;
            }
            Event::Eof => return Some(out),
            _ => {}
        }
        buf.clear();
    }
}
