//! Issues #857 / #1027 — what the span over a formula says: that it is hidden
//! text, its size and its colour.
//!
//! In a file a formula has no formatting of its own: each of its runs says
//! `<w:vanish/>`, `<w:sz>` and `<w:color>` in its `<w:rPr>`, and each object
//! in its `<m:ctrlPr>`, the formatting a fraction's bar is drawn with. In the
//! model it is one object, formatted by the span over it as a picture is
//! hidden by it. The reader makes that span of what the parts agree on
//! ([`look_span`]); a save writes the span's word into the bytes where they
//! say something else ([`with_look`]).

use super::{Walk, object, read_formula};
use crate::schema::ct_rpr::rpr_child_rank;
use engine::math::MathFormula;
use engine::{InlineKind, InlineObject, SpanStyle, StyleRun};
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

/// Is this element in `xml`? Almost no formula has the ones asked for here:
/// the others are not read again.
fn holds(xml: &[u8], name: &str) -> bool {
    xml.windows(name.len()).any(|w| w == name.as_bytes())
}

fn said(xml: &[u8]) -> Said {
    if holds(xml, "w:vanish") {
        Walk::over(xml, false, false).said
    } else {
        Said::default()
    }
}

/// The span over a formula just read: what its parts agree on, when that is
/// anything.
pub(crate) fn look_span(object: &InlineObject) -> Option<StyleRun> {
    let InlineKind::Math { formula } = &object.kind else {
        return None;
    };
    let common = formula.common_look();
    let size = common.half_points.map(|h| f32::from(h) / 2.0);
    let style = SpanStyle {
        vanish: said(object.source_xml.as_deref()?).whole(),
        font_size: size,
        font_size_cs: size,
        color: common.color,
        ..SpanStyle::default()
    };
    (style != SpanStyle::default()).then(|| StyleRun {
        start: object.at,
        end: object.at + '\u{FFFC}'.len_utf8() as u32,
        style,
    })
}

/// The bytes of `formula` under a span that says `over`. They stay as they
/// are while they say the same, and while the span says nothing and the parts
/// of the formula, not all alike, keep their own.
pub(super) fn with_look<'a>(
    xml: Cow<'a, [u8]>,
    formula: &MathFormula,
    over: &SpanStyle,
) -> Cow<'a, [u8]> {
    let xml = with_vanish(xml, over.vanish);
    let says = |name: &str| holds(&xml, name);
    if over.font_size.is_none() && !over.names_color() && !says("w:sz") && !says("w:color") {
        return xml;
    }
    let now = read_formula(&xml);
    let common = now.common_look();
    let size_stays = match over.half_points() {
        None => formula.names_a_size() || !now.names_a_size(),
        size => common.half_points == size,
    };
    let color_stays = match over.color {
        None => !over.names_color() && (formula.names_a_color() || !now.names_a_color()),
        color => common.color == color,
    };
    let xml = match size_stays {
        true => xml,
        false => {
            let word = over.half_points().map_or_else(String::new, |size| {
                format!("<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>")
            });
            saying(xml, &["w:sz", "w:szCs"], &word)
        }
    };
    match color_stays {
        true => xml,
        false => saying(xml, &["w:color"], &crate::writer::color_xml(over)),
    }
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
    saying(xml, &["w:vanish"], word)
}

fn saying<'a>(xml: Cow<'a, [u8]>, names: &[&str], word: &str) -> Cow<'a, [u8]> {
    match rewritten(&xml, names, word) {
        Some(new) => Cow::Owned(new.into_bytes()),
        None => xml,
    }
}

/// `xml` with `word`, elements of the given `names`, in the formatting of
/// every run and every object. Only elements of these names change, and what
/// one needs around it is added. They follow one another in the schema.
fn rewritten(xml: &[u8], names: &[&str], word: &str) -> Option<String> {
    let within = |name: &str, inner: &str| match inner {
        "" => String::new(),
        _ => format!("<{name}>{inner}</{name}>"),
    };
    let formatting = within("w:rPr", word);
    let control = within("m:ctrlPr", &formatting);
    let rank = |name: &str| rpr_child_rank(name.as_bytes());
    let last = names.iter().map(|name| rank(name)).max()?;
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
                let replaced = names.contains(&name);
                if !empty && (replaced || matches!(name, "w:rPrChange" | "m:rPr")) {
                    reader.read_to_end(e.to_end().name()).ok()?;
                }
                if replaced {
                    continue;
                }
                if let Some((_, word)) = owed.take_if(|(of, _)| of == "w:rPr" && rank(name) > last)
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
