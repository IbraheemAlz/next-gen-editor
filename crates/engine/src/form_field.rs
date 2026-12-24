//! Issue #275 — the legacy form fields that hold no text of their own: a check
//! box (`FORMCHECKBOX`) and a drop-down list (`FORMDROPDOWN`). What they show
//! is drawn from the `<w:ffData>` of the field's first run.
//!
//! In the model one is an object on a U+FFFC (`InlineKind::FormField`), so the
//! caret, a selection, a copy and a deletion take it as one thing. The bytes
//! of the whole field (`begin` … `end`, `InlineObject::source_xml`) stay the
//! stored truth: an untouched one is written as it was, a changed one rewrites
//! `<w:checked>` / `<w:result>` alone ([`with_checked`], [`with_selected`]).

use serde::{Deserialize, Serialize};

use crate::content_control::Head;
use crate::{DocumentTree, InlineKind, InlineObject, LogicalPos, Paragraph};

/// A check box or a list, as its `<w:ffData>` says.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub enum FormField {
    CheckBox {
        checked: bool,
        /// `<w:size>` in half-points; `None` = the size of the text
        /// (`<w:sizeAuto/>`).
        size_half_pt: Option<u32>,
    },
    DropDown {
        entries: Vec<String>,
        /// Index of the shown entry (`<w:result>`, else `<w:default>`).
        selected: u32,
    },
}

/// Index of the element `name` in the `<w:ffData>` of the field's own
/// `begin` character (a field nested in the instruction has one of its own).
fn data(h: &Head<'_>, name: &[u8]) -> Option<usize> {
    let begin = (0..h.nodes.len()).find(|&i| h.name(i) == b"fldChar")?;
    h.child(h.child(begin, b"ffData")?, name)
}

impl FormField {
    /// From the bytes of a whole field. `None` for a text field and for one
    /// without `<w:ffData>`.
    pub fn parse(field_xml: &[u8]) -> Option<Self> {
        let h = Head::of_field(field_xml);
        if let Some(b) = data(&h, b"checkBox") {
            let on = |name: &[u8]| h.child(b, name).map(|i| h.on(i));
            return Some(Self::CheckBox {
                checked: on(b"checked").or_else(|| on(b"default")).unwrap_or(false),
                size_half_pt: h
                    .child(b, b"size")
                    .and_then(|i| h.val(i))
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .map(|v| {
                        v.clamp(
                            (crate::MIN_FONT_SIZE_PT * 2.0) as u32,
                            (crate::MAX_FONT_SIZE_PT * 2.0) as u32,
                        )
                    }),
            });
        }
        let list = data(&h, b"ddList")?;
        let entries: Vec<String> = h
            .children(list)
            .filter(|&i| h.name(i) == b"listEntry")
            .map(|i| h.val(i).unwrap_or_default())
            .collect();
        let index = |name: &[u8]| {
            h.child(list, name)
                .and_then(|i| h.val(i))
                .and_then(|v| v.trim().parse::<u32>().ok())
        };
        let last = (entries.len() as u32).saturating_sub(1);
        Some(Self::DropDown {
            selected: index(b"result")
                .or_else(|| index(b"default"))
                .unwrap_or(0)
                .min(last),
            entries,
        })
    }

    /// What it reads as: ☐ / ☒, or the chosen entry.
    pub fn shown_text(&self) -> String {
        match self {
            Self::CheckBox { checked: true, .. } => "\u{2612}".to_owned(),
            Self::CheckBox { checked: false, .. } => "\u{2610}".to_owned(),
            Self::DropDown { entries, selected } => {
                entries.get(*selected as usize).cloned().unwrap_or_default()
            }
        }
    }
}

/// `<w:name>`; empty when it has none.
pub fn name(field_xml: &[u8]) -> String {
    let h = Head::of_field(field_xml);
    data(&h, b"name").and_then(|i| h.val(i)).unwrap_or_default()
}

/// Whether the field takes a value in a protected form (`<w:enabled>`).
pub fn is_enabled(field_xml: &[u8]) -> bool {
    let h = Head::of_field(field_xml);
    data(&h, b"enabled").is_none_or(|i| h.on(i))
}

/// One check box or list of the document.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedField {
    pub start: LogicalPos,
    pub end: LogicalPos,
    pub field: FormField,
    pub name: String,
    pub enabled: bool,
}

/// The check boxes and lists of a paragraph, by offset.
fn fields_of(p: &Paragraph) -> impl Iterator<Item = (&InlineObject, &FormField)> {
    p.inline_objects.iter().filter_map(|o| match &o.kind {
        InlineKind::FormField { field } => Some((o, field)),
        _ => None,
    })
}

impl DocumentTree {
    /// The legacy check box or list that starts at `at`.
    pub fn form_field_at(&self, at: &LogicalPos) -> Option<PlacedField> {
        let p = self.paragraph_at_path(&at.path)?;
        let (o, field) = fields_of(p).find(|(o, _)| o.at == at.offset)?;
        let xml = o.source_xml.as_deref().unwrap_or_default();
        Some(PlacedField {
            start: at.clone(),
            end: LogicalPos::new(at.path.clone(), o.at + 3),
            field: field.clone(),
            name: name(xml),
            enabled: is_enabled(xml),
        })
    }

    /// The legacy check boxes and lists of the paragraph at `at`.
    pub fn form_fields_beside(&self, at: &LogicalPos) -> Vec<PlacedField> {
        let offsets: Vec<u32> = self
            .paragraph_at_path(&at.path)
            .map(|p| fields_of(p).map(|(o, _)| o.at).collect())
            .unwrap_or_default();
        offsets
            .into_iter()
            .filter_map(|o| self.form_field_at(&LogicalPos::new(at.path.clone(), o)))
            .collect()
    }

    /// The field that starts at `at` with its bytes rewritten by `patch`.
    /// `None` when there is none or `patch` refuses.
    pub fn with_form_field(
        &self,
        at: &LogicalPos,
        patch: impl Fn(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        let mut out = self.clone();
        let mut done = false;
        crate::mutate_paragraph_in_top(&mut out.blocks, &at.path, |p| {
            for o in &mut p.inline_objects {
                if o.at != at.offset || !matches!(o.kind, InlineKind::FormField { .. }) {
                    continue;
                }
                let Some(xml) = o.source_xml.as_deref().and_then(&patch) else {
                    return;
                };
                if let Some(field) = FormField::parse(&xml) {
                    o.kind = InlineKind::FormField { field };
                    o.source_xml = Some(xml);
                    done = true;
                }
                return;
            }
        })?;
        done.then_some(out)
    }
}

impl DocumentTree {
    /// Issue #448 — the places of a protected form that take a value, in
    /// reading order: the old fields and the content controls. Tab goes from
    /// one to the next.
    pub fn form_stops(&self) -> Vec<(LogicalPos, LogicalPos)> {
        let mut out: Vec<(LogicalPos, LogicalPos)> = Vec::new();
        crate::fields::for_each_paragraph_deep(&self.blocks, &mut |path, p| {
            let mut stop = |start: u32, end: u32| {
                out.push((
                    LogicalPos::new(path.clone(), start),
                    LogicalPos::new(path.clone(), end),
                ));
            };
            for (o, _) in fields_of(p) {
                if is_enabled(o.source_xml.as_deref().unwrap_or_default()) {
                    stop(o.at, o.at + 3);
                }
            }
            for f in &p.fields {
                if crate::protection::takes_text(f) {
                    stop(f.start, f.end);
                }
            }
        });
        out.extend(
            self.content_controls()
                .into_iter()
                .filter(|c| !c.control.content_locked)
                .map(|c| (c.start, c.end)),
        );
        crate::sort::by(&mut out, |a, b| {
            (a.0.path.cmp_doc_order(&b.0.path)).then(a.0.offset.cmp(&b.0.offset))
        });
        out
    }
}

/// `<w:textInput><w:maxLength>` of a text field: how many characters it
/// holds at most. `None` (Word writes 0 too) = any number.
pub fn max_length(field_xml: &[u8]) -> Option<u32> {
    let h = Head::of_field(field_xml);
    let i = data(&h, b"textInput")?;
    let max = h.val(h.child(i, b"maxLength")?)?.trim().parse().ok()?;
    (max > 0).then_some(max)
}

/// The field's bytes with the box ticked or not; `None` when it is no box.
pub fn with_checked(field_xml: &[u8], on: bool) -> Option<Vec<u8>> {
    let h = Head::of_field(field_xml);
    let b = data(&h, b"checkBox")?;
    if let Some(i) = h.child(b, b"checked") {
        return Some(if h.on(i) == on {
            field_xml.to_vec()
        } else {
            h.with_attr(i, "val", Some(if on { "1" } else { "0" }))
        });
    }
    let mark: &[u8] = if on {
        b"<w:checked/>"
    } else {
        b"<w:checked w:val=\"0\"/>"
    };
    /* The last child of CT_FFCheckBox. */
    let n = &h.nodes[b];
    if n.empty {
        return None;
    }
    let at = h
        .children(b)
        .last()
        .map_or(n.tag.end, |last| h.nodes[last].end);
    Some(h.splice(at..at, mark))
}

/// The field's bytes with entry `index` chosen; `None` when it is no list or
/// has no such entry.
pub fn with_selected(field_xml: &[u8], index: u32) -> Option<Vec<u8>> {
    let h = Head::of_field(field_xml);
    let list = data(&h, b"ddList")?;
    let n = h
        .children(list)
        .filter(|&i| h.name(i) == b"listEntry")
        .count();
    if index as usize >= n {
        return None;
    }
    if let Some(i) = h.child(list, b"result") {
        return Some(h.with_attr(i, "val", Some(&index.to_string())));
    }
    /* The first child of CT_FFDDList. */
    let at = h.nodes[list].tag.end;
    Some(h.splice(at..at, format!("<w:result w:val=\"{index}\"/>").as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(data: &str) -> Vec<u8> {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"F\"/>\
             <w:enabled/>{data}</w:ffData></w:fldChar></w:r><w:r><w:instrText> X \
             </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
             <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
        .into_bytes()
    }

    fn checked(xml: &[u8]) -> Option<bool> {
        match FormField::parse(xml)? {
            FormField::CheckBox { checked, .. } => Some(checked),
            FormField::DropDown { .. } => None,
        }
    }

    #[test]
    fn a_box_is_ticked_by_checked_else_by_its_default() {
        let of = |inner: &str| checked(&field(&format!("<w:checkBox>{inner}</w:checkBox>")));
        assert_eq!(of("<w:sizeAuto/><w:default w:val=\"0\"/>"), Some(false));
        assert_eq!(of("<w:sizeAuto/><w:default w:val=\"1\"/>"), Some(true));
        assert_eq!(of("<w:default w:val=\"0\"/><w:checked/>"), Some(true));
        assert_eq!(of("<w:default/><w:checked w:val=\"0\"/>"), Some(false));
        assert_eq!(checked(&field("<w:textInput/>")), None);
    }

    #[test]
    fn ticking_adds_or_changes_the_mark_alone() {
        let plain =
            field("<w:checkBox><w:size w:val=\"40\"/><w:default w:val=\"0\"/></w:checkBox>");
        assert_eq!(
            FormField::parse(&plain),
            Some(FormField::CheckBox {
                checked: false,
                size_half_pt: Some(40)
            })
        );
        let on = with_checked(&plain, true).expect("a box");
        let grown = on.len() - plain.len();
        assert_eq!(grown, "<w:checked/>".len(), "nothing else changed");
        assert_eq!(checked(&on), Some(true));
        let off = with_checked(&on, false).expect("a box");
        assert_eq!(checked(&off), Some(false));
        assert_eq!(with_checked(&off, false).as_deref(), Some(off.as_slice()));
        assert_eq!((name(&plain).as_str(), is_enabled(&plain)), ("F", true));
        let text = String::from_utf8(plain).unwrap();
        let disabled = text.replace("<w:enabled/>", "<w:enabled w:val=\"0\"/>");
        assert!(!is_enabled(disabled.as_bytes()));
    }

    #[test]
    fn a_list_shows_its_result_and_takes_another() {
        let xml = field(
            "<w:ddList><w:result w:val=\"1\"/><w:listEntry w:val=\"North\"/>\
             <w:listEntry w:val=\"R &amp; D\"/></w:ddList>",
        );
        let shown = |xml: &[u8]| FormField::parse(xml).map(|f| f.shown_text());
        assert_eq!(shown(&xml).as_deref(), Some("R & D"));
        let first = with_selected(&xml, 0).expect("two entries");
        assert_eq!(first.len(), xml.len());
        assert_eq!(shown(&first).as_deref(), Some("North"));
        assert_eq!(with_selected(&xml, 2), None);
        let bare =
            field("<w:ddList><w:listEntry w:val=\"A\"/><w:listEntry w:val=\"B\"/></w:ddList>");
        assert_eq!(shown(&bare).as_deref(), Some("A"));
        let second = with_selected(&bare, 1).expect("two entries");
        assert_eq!(shown(&second).as_deref(), Some("B"));
    }
}
