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

/// What the runs of a formula say about hidden text, those that show any.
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

    /// Some of the formula is hidden, some of it is not.
    pub(super) fn in_part(self) -> bool {
        self.hidden && (self.shown || self.nothing)
    }

    /// The word they all have; `None` when that is none, or not the same one.
    fn whole(self) -> Option<bool> {
        match (self.hidden, self.shown, self.nothing) {
            (true, false, false) => Some(true),
            (false, true, false) => Some(false),
            _ => None,
        }
    }
}

fn said(xml: &[u8]) -> Said {
    /* Almost no formula has the element: the others are not read again. */
    if xml.windows(8).any(|w| w == b"w:vanish") {
        Walk::over(xml, false, false).said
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

/// The bytes of a formula under a span that says `want`. They stay as they
/// are while they say the same, and while a formula hidden only in part is
/// not to be hidden as a whole: the page leaves out what they hide.
pub(super) fn with_vanish(xml: Cow<'_, [u8]>, want: Option<bool>) -> Cow<'_, [u8]> {
    let said = said(&xml);
    if said.whole() == want || (said.in_part() && want != Some(true)) {
        return xml;
    }
    let word = match want {
        Some(true) => "<w:vanish/>",
        Some(false) => "<w:vanish w:val=\"0\"/>",
        None => "",
    };
    saying(&xml, word).map_or(xml, |new| Cow::Owned(new.into_bytes()))
}

/// `xml` with `word` in the formatting of every run and every object. Only
/// `<w:vanish>` elements change, and what one needs around it is added.
fn saying(xml: &[u8], word: &str) -> Option<String> {
    let within = |name: &str, inner: &str| match inner {
        "" => String::new(),
        _ => format!("<{name}>{inner}</{name}>"),
    };
    let formatting = within("w:rPr", word);
    let control = within("m:ctrlPr", &formatting);
    let rank = |name: &str| rpr_child_rank(name.as_bytes());
    let xml = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::with_capacity(xml.len() * 2);
    /* The element just opened should begin with the one named here; the text
    goes in front of its content when it does not. */
    let mut due: Option<(String, String)> = None;
    /* What the open element named here has not got yet, and gets before its
    end. */
    let mut owed: Option<(String, &str)> = None;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(event, Event::Empty(_));
                let name = std::str::from_utf8(e.name().0).ok()?;
                /* Taken whole: nothing in them is formatting in force. */
                if !empty && matches!(name, "w:vanish" | "w:rPrChange" | "m:rPr") {
                    reader.read_to_end(e.to_end().name()).ok()?;
                }
                if name == "w:vanish" {
                    continue;
                }
                if let Some((_, word)) =
                    owed.take_if(|(of, _)| of == "w:rPr" && rank(name) > rank("w:vanish"))
                {
                    out.push_str(word);
                }
                /* `<m:rPr>` stands in front of a run's `<w:rPr>`, a tracked
                change of an object around the object's. */
                let mut expected = false;
                if !matches!(name, "m:rPr" | "w:ins" | "w:del")
                    && let Some((first, missing)) = due.take()
                {
                    expected = first == name;
                    if !expected {
                        out.push_str(&missing);
                    }
                }
                let inner: &str = match name {
                    "w:rPr" => word,
                    "m:ctrlPr" => &formatting,
                    /* An object's properties, `<m:ctrlPr>` last. */
                    _ if expected => &control,
                    _ => "",
                };
                if empty && !inner.is_empty() {
                    out.push_str(&within(name, inner));
                } else {
                    out.push_str(xml.get(start..reader.buffer_position() as usize)?);
                }
                if name == "m:ctrlPr" {
                    owed = None;
                }
                if empty {
                    continue;
                }
                match name {
                    "m:r" | "w:r" | "m:ctrlPr" => due = Some(("w:rPr".into(), formatting.clone())),
                    _ if !inner.is_empty() => owed = Some((name.into(), inner)),
                    "m:mr" => {}
                    _ if object(name.as_bytes()).is_some() => {
                        let properties = format!("{name}Pr");
                        let missing = within(&properties, &control);
                        due = Some((properties, missing));
                    }
                    _ => {}
                }
            }
            Event::Eof => return Some(out),
            _ => {
                if let Event::End(e) = &event {
                    if let Some((_, missing)) = due.take() {
                        out.push_str(&missing);
                    }
                    if let Some((_, text)) = owed.take_if(|(of, _)| of.as_bytes() == e.name().0) {
                        out.push_str(text);
                    }
                }
                out.push_str(xml.get(start..reader.buffer_position() as usize)?);
            }
        }
    }
}
