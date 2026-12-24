//! Issues #275 / #1014 — a legacy check box or drop-down list on its way back
//! into the file.
//!
//! The runs of the field, `begin` to `end`, are the stored truth
//! (`InlineObject::source_xml`): an untouched field is written as it came. Two
//! things follow the document instead. The element of the field's code: a
//! tracked deletion spells it `<w:delInstrText>`, any other place
//! `<w:instrText>` (§17.16.13). And the FORMATTING: the object has one style,
//! the reader takes it from the field's last run, and a change of it goes into
//! the `<w:rPr>` of every run, child by child ([`splice_rpr`]). What the change
//! is not about keeps its bytes, also where a run says something else than the
//! last one.

use engine::{GrabBag, InlineKind, InlineObject, SpanStyle};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::ops::Range;

use super::ppr_splice::splice_rpr;
use super::rpr_children;
use crate::schema::ct_rpr::{mark_rpr_style, unmodeled_rpr_children};

/// The runs of the form field `obj`, in the formatting `style` (`None`: as
/// they are) and as a place inside or outside a tracked deletion spells them.
/// `None` for any other object, and for a field without its runs.
pub(super) fn form_field_xml(
    obj: &InlineObject,
    style: Option<&SpanStyle>,
    in_del: bool,
) -> Option<String> {
    let (InlineKind::FormField { .. }, Some(source)) = (&obj.kind, obj.source_xml.as_deref())
    else {
        return None;
    };
    let mut runs = String::from_utf8_lossy(source).into_owned();
    if let Some(style) = style {
        runs = formatted(runs, style);
    }
    let (from, to) = if in_del {
        ("w:instrText", "w:delInstrText")
    } else {
        ("w:delInstrText", "w:instrText")
    };
    Some(
        runs.replace(&format!("<{from}"), &format!("<{to}"))
            .replace(&format!("</{from}>"), &format!("</{to}>")),
    )
}

/// `runs` with every difference between `style` and what their last run says
/// put into each of them.
fn formatted(runs: String, style: &SpanStyle) -> String {
    let places = rpr_places(&runs);
    let Some(last) = places.last() else {
        return runs;
    };
    let was = recorded(&runs[last.clone()]);
    let now = rpr_children(style).items;
    if was == now {
        return runs;
    }
    let mut out = String::with_capacity(runs.len() + 64);
    let mut done = 0;
    for place in places {
        out.push_str(&runs[done..place.start]);
        let source = &runs[place.clone()];
        done = place.end;
        let base = if source.is_empty() {
            "<w:rPr></w:rPr>"
        } else {
            source
        };
        match splice_rpr(base, &was, &now) {
            Some(rpr) if rpr == "<w:rPr></w:rPr>" => {}
            Some(rpr) => out.push_str(&rpr),
            None => out.push_str(source),
        }
    }
    out.push_str(&runs[done..]);
    out
}

/// What the `<w:rPr>` of a run says, as the writer spells a style.
fn recorded(rpr: &str) -> Vec<(u16, String)> {
    let mut style = mark_rpr_style(rpr.as_bytes());
    let fragments = unmodeled_rpr_children(rpr.as_bytes());
    if !fragments.is_empty() {
        style.grab_bag = Some(Box::new(GrabBag { fragments }));
    }
    rpr_children(&style).items
}

/// Where each run of `xml` has its `<w:rPr>`: an empty range behind the start
/// tag of a run without one.
fn rpr_places(xml: &str) -> Vec<Range<usize>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut depth = 0_usize;
    /* The open run: how deep it stands, and whether its properties came. */
    let mut run: Option<(usize, bool)> = None;
    loop {
        let from = reader.buffer_position() as usize;
        let event = match reader.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(event) => event,
        };
        let mut to = reader.buffer_position() as usize;
        let waits = run.filter(|&(at, found)| at == depth && !found);
        match event {
            Event::Start(e) if e.name().as_ref() == b"w:rPr" && waits.is_some() => {
                let end = e.to_end().into_owned();
                if reader.read_to_end(end.name()).is_err() {
                    break;
                }
                to = reader.buffer_position() as usize;
                run = Some((depth, true));
                if let Some(place) = out.last_mut() {
                    *place = from..to;
                }
            }
            Event::Empty(e) if e.name().as_ref() == b"w:rPr" && waits.is_some() => {
                run = Some((depth, true));
                if let Some(place) = out.last_mut() {
                    *place = from..to;
                }
            }
            Event::Start(e) => {
                depth += 1;
                if run.is_none() && e.name().as_ref() == b"w:r" {
                    run = Some((depth, false));
                    out.push(to..to);
                }
            }
            Event::End(_) => {
                if run.is_some_and(|(at, _)| at == depth) {
                    run = None;
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "writer_form_field_tests.rs"]
mod tests;
