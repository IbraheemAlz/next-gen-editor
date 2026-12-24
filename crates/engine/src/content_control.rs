//! Issue #862 — content controls (`<w:sdt>`): the typed view of a control
//! and the edits that go through one.
//!
//! A control has no record of its own in the model. The reader keeps the
//! opener bytes (`<w:sdt>…<w:sdtPr>…</w:sdtPr><w:sdtContent>`) where the
//! control starts: on a [`crate::MarkerRole::Open`] marker inside a
//! paragraph, on a [`crate::BodyFragment::Open`] envelope around blocks,
//! rows or cells. **Those bytes are the only truth**: [`ContentControl`]
//! is parsed from them on demand, and a changed value rewrites only the
//! attribute or element that says so ([`with_checked`],
//! [`with_full_date`], [`with_placeholder_flag`], [`with_last_value`]).
//! An untouched control therefore stays byte-identical, and history,
//! snapshots and the writer need nothing new.
//!
//! What is inside a control:
//!
//! - text typed at the closer's offset continues the content, at the
//!   opener's offset it stays in front (the marker travel rule of issue
//!   #245) — except where typing cannot continue the content (a check
//!   box, a drop-down list, a picture, locked content, a placeholder):
//!   there it lands BEHIND the control, and inside an EMPTY control it
//!   lands inside ([`markers_before_insertion`]);
//! - deleting more than a control's content takes the control along
//!   ([`drop_covered_wrappers`]); deleting exactly the content leaves it
//!   empty, and the engine brings the placeholder back.

use std::collections::HashSet;
use std::ops::Range;

use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, DateCalendar, DocumentTree, InlineKind,
    InlineObject, LogicalPos, MarkerRole, Paragraph, PathStep, SourceMarker, SourceMarkup,
    SpanStyle, Table, TextEdit,
};

/* ===========================================================
The head of a control as a small element list.
=========================================================== */

/// One element of a control's head, in document order.
pub(crate) struct Node {
    pub(crate) parent: Option<usize>,
    /// The local name (no prefix).
    pub(crate) name: Range<usize>,
    /// The start tag, `<` to `>`.
    pub(crate) tag: Range<usize>,
    /// One past the element's end tag (the end of the bytes for the two
    /// elements the opener leaves open).
    pub(crate) end: usize,
    /// `<x/>`.
    pub(crate) empty: bool,
}

/// First occurrence of `needle` in `xml` at or after `from`.
pub(crate) fn find(xml: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    xml.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

/// One past the `>` that ends the tag starting at `lt` (quoted `>` skipped).
pub(crate) fn tag_end(xml: &[u8], lt: usize) -> Option<usize> {
    let mut quote = None;
    for (i, &c) in xml.iter().enumerate().skip(lt + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return Some(i + 1),
            None => {}
        }
    }
    None
}

fn is_xml_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

/// The elements of `xml`, a control's opener. Linear, no recursion;
/// malformed bytes end the list.
fn nodes(xml: &[u8]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;
    while let Some(lt) = find(xml, i, b"<") {
        let rest = &xml[lt..];
        let special: Option<&[u8]> = if rest.starts_with(b"<!--") {
            Some(b"-->")
        } else if rest.starts_with(b"<?") {
            Some(b"?>")
        } else if rest.starts_with(b"<![CDATA[") {
            Some(b"]]>")
        } else {
            None
        };
        if let Some(end) = special {
            match find(xml, lt, end) {
                Some(e) => i = e + end.len(),
                None => break,
            }
            continue;
        }
        let Some(gt) = tag_end(xml, lt) else {
            break;
        };
        if xml.get(lt + 1) == Some(&b'/') {
            if let Some(n) = open.pop() {
                out[n].end = gt;
            }
        } else {
            let start = lt + 1;
            let stop = (start..gt)
                .find(|&k| is_xml_space(xml[k]) || matches!(xml[k], b'/' | b'>'))
                .unwrap_or(gt);
            let local = (start..stop)
                .rev()
                .find(|&k| xml[k] == b':')
                .map_or(start, |k| k + 1);
            let empty = xml.get(gt.wrapping_sub(2)) == Some(&b'/');
            out.push(Node {
                parent: open.last().copied(),
                name: local..stop,
                tag: lt..gt,
                end: gt,
                empty,
            });
            if !empty {
                open.push(out.len() - 1);
            }
        }
        i = gt;
    }
    for n in open {
        out[n].end = xml.len();
    }
    out
}

/// The byte range of the value (between the quotes) of the attribute with
/// local name `name` in the start tag `tag`.
pub(crate) fn attr_range(xml: &[u8], tag: &Range<usize>, name: &[u8]) -> Option<Range<usize>> {
    let mut i = tag.start + 1;
    while i < tag.end && !is_xml_space(xml[i]) && xml[i] != b'>' && xml[i] != b'/' {
        i += 1;
    }
    while i < tag.end {
        while i < tag.end && (is_xml_space(xml[i]) || xml[i] == b'/') {
            i += 1;
        }
        let key_start = i;
        while i < tag.end && xml[i] != b'=' && !is_xml_space(xml[i]) && xml[i] != b'>' {
            i += 1;
        }
        let key = &xml[key_start..i];
        while i < tag.end && (is_xml_space(xml[i]) || xml[i] == b'=') {
            i += 1;
        }
        let quote = *xml.get(i)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let value_start = i + 1;
        let value_end = (value_start..tag.end).find(|&k| xml[k] == quote)?;
        let local = key.rsplit(|&c| c == b':').next().unwrap_or(key);
        if local == name && !key.starts_with(b"xmlns") {
            return Some(value_start..value_end);
        }
        i = value_end + 1;
    }
    None
}

/// `&amp;`, `&#x5D;` … of an attribute value, decoded.
pub(crate) fn decode(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    if !s.contains('&') {
        return s.into_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_ref();
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest.find(';').filter(|&k| k <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=semi]),
        }
        rest = &rest[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// `text` as an attribute value.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    crate::html::escape_attr_into(text, &mut out);
    out
}

/// The parsed head: the bytes and their elements.
pub(crate) struct Head<'a> {
    xml: &'a [u8],
    pub(crate) nodes: Vec<Node>,
    /// Index of `<w:sdtPr>`.
    pr: Option<usize>,
}

impl<'a> Head<'a> {
    /// `None` when the bytes do not open a `<w:sdt>` (the same transport
    /// carries `<w:customXml>`, `<w:smartTag>` and `mc:AlternateContent`).
    pub(crate) fn parse(xml: &'a [u8]) -> Option<Self> {
        if !is_control(xml) {
            return None;
        }
        let nodes = nodes(xml);
        let pr = nodes
            .iter()
            .position(|n| n.parent == Some(0) && &xml[n.name.clone()] == b"sdtPr");
        Some(Self { xml, nodes, pr })
    }

    /// The bytes of a legacy form field (`crate::form_field`) or of a drawn
    /// object (`crate::object_props`): the same element list, no `<w:sdtPr>`.
    pub(crate) fn of_field(xml: &'a [u8]) -> Self {
        Self {
            xml,
            nodes: nodes(xml),
            pr: None,
        }
    }

    pub(crate) fn name(&self, i: usize) -> &[u8] {
        &self.xml[self.nodes[i].name.clone()]
    }

    pub(crate) fn children(&self, of: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.nodes.len()).filter(move |&i| self.nodes[i].parent == Some(of))
    }

    pub(crate) fn child(&self, of: usize, name: &[u8]) -> Option<usize> {
        self.children(of).find(|&i| self.name(i) == name)
    }

    /// The children of `<w:sdtPr>`.
    pub(crate) fn props(&self) -> impl Iterator<Item = usize> + '_ {
        self.pr.into_iter().flat_map(|pr| self.children(pr))
    }

    /// A direct child of `<w:sdtPr>`.
    fn prop(&self, name: &[u8]) -> Option<usize> {
        self.child(self.pr?, name)
    }

    pub(crate) fn attr(&self, i: usize, name: &[u8]) -> Option<String> {
        attr_range(self.xml, &self.nodes[i].tag, name).map(|r| decode(&self.xml[r]))
    }

    /// Where the value of element `i` stands.
    pub(crate) fn val_range(&self, i: usize) -> Option<Range<usize>> {
        attr_range(self.xml, &self.nodes[i].tag, b"val")
    }

    pub(crate) fn val(&self, i: usize) -> Option<String> {
        self.attr(i, b"val")
    }

    /// The text element `i` starts with (`<w:instrText>`, `<w:t>`).
    pub(crate) fn text(&self, i: usize) -> String {
        let n = &self.nodes[i];
        if n.empty {
            return String::new();
        }
        let inner = &self.xml[n.tag.end..n.end.max(n.tag.end)];
        let to = inner.iter().position(|&b| b == b'<');
        decode(&inner[..to.unwrap_or(inner.len())])
    }

    /// Element `i` from its start tag to its end tag.
    pub(crate) fn bytes(&self, i: usize) -> &'a [u8] {
        let n = &self.nodes[i];
        &self.xml[n.tag.start..n.end.max(n.tag.end)]
    }

    /// `ST_OnOff`: an element without a value is on.
    pub(crate) fn on(&self, i: usize) -> bool {
        !matches!(self.val(i).as_deref(), Some("0" | "false" | "off"))
    }

    fn prop_on(&self, name: &[u8]) -> bool {
        self.prop(name).is_some_and(|i| self.on(i))
    }

    fn prop_val(&self, name: &[u8]) -> String {
        self.prop(name)
            .and_then(|i| self.val(i))
            .unwrap_or_default()
    }

    /// The prefix of element `i`, colon included (`w14:`).
    pub(crate) fn prefix(&self, i: usize) -> &'a [u8] {
        let n = &self.nodes[i];
        &self.xml[n.tag.start + 1..n.name.start]
    }

    /// The bytes with `range` replaced by `with`.
    pub(crate) fn splice(&self, range: Range<usize>, with: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.xml.len() + with.len());
        out.extend_from_slice(&self.xml[..range.start]);
        out.extend_from_slice(with);
        out.extend_from_slice(&self.xml[range.end..]);
        out
    }

    /// The bytes without the control's properties of the names `gone`.
    fn without(&self, gone: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.xml.len());
        let mut done = 0;
        for i in self.pr.into_iter().flat_map(|pr| self.children(pr)) {
            if gone.contains(&self.name(i)) {
                out.extend_from_slice(&self.xml[done..self.nodes[i].tag.start]);
                done = self.nodes[i].end;
            }
        }
        out.extend_from_slice(&self.xml[done..]);
        out
    }

    /// `element` added to the control's properties, behind the last of those
    /// that `CT_SdtPr` has up to `behind`.
    fn with_prop(&self, element: &str, behind: &[u8]) -> Option<Vec<u8>> {
        const FIRST: [&[u8]; 7] = [
            b"rPr",
            b"alias",
            b"tag",
            b"id",
            b"lock",
            b"placeholder",
            b"temporary",
        ];
        let Some(pr) = self.pr else {
            /* A control with no properties at all. */
            let at = self.nodes.first()?.tag.end;
            let all = format!("<w:sdtPr>{element}</w:sdtPr>");
            return Some(self.splice(at..at, all.as_bytes()));
        };
        let tag = self.nodes[pr].tag.clone();
        if self.nodes[pr].empty {
            let rest = format!(">{element}</w:sdtPr>");
            return Some(self.splice(tag.end - 2..tag.end, rest.as_bytes()));
        }
        let up_to = FIRST.iter().position(|n| *n == behind)?;
        let at = self
            .children(pr)
            .filter(|&i| FIRST[..=up_to].contains(&self.name(i)))
            .map(|i| self.nodes[i].end)
            .max()
            .unwrap_or(tag.end);
        Some(self.splice(at..at, element.as_bytes()))
    }

    /// Attribute `name` of element `i` set to `value` (`None` removes it):
    /// the value alone is rewritten, a missing attribute is added at the
    /// end of the tag with the element's own prefix.
    pub(crate) fn with_attr(&self, i: usize, name: &str, value: Option<&str>) -> Vec<u8> {
        let tag = self.nodes[i].tag.clone();
        match (attr_range(self.xml, &tag, name.as_bytes()), value) {
            (Some(r), Some(v)) => self.splice(r, encode(v).as_bytes()),
            (Some(r), None) => {
                /* The attribute with the space in front of it. */
                let start = (tag.start..r.start)
                    .rev()
                    .find(|&k| is_xml_space(self.xml[k]))
                    .unwrap_or(r.start);
                self.splice(start..r.end + 1, b"")
            }
            (None, Some(v)) => {
                let at = tag.end - if self.nodes[i].empty { 2 } else { 1 };
                let prefix = String::from_utf8_lossy(self.prefix(i)).into_owned();
                let add = format!(" {prefix}{name}=\"{}\"", encode(v));
                self.splice(at..at, add.as_bytes())
            }
            (None, None) => self.xml.to_vec(),
        }
    }
}

/// Whether an opener's bytes start a `<w:sdt>`.
pub fn is_control(open_xml: &[u8]) -> bool {
    open_xml.starts_with(b"<w:sdt")
        && open_xml
            .get(6)
            .is_some_and(|&c| c == b'>' || is_xml_space(c))
}

/* ===========================================================
The typed view.
=========================================================== */

/// One state's glyph of a check box control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckGlyph {
    /// `w14:val`, the character code.
    pub code: u32,
    /// `w14:font`.
    pub font: String,
}

/// One `<w:listItem>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    /// `w:displayText`, else the value.
    pub display: String,
    /// `w:value`, else the display text.
    pub value: String,
}

/// `<w:storeMappedDataAs>`: how a date control's day stands in the data part
/// it is bound to (issue #1190).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoredDate {
    /// As the control shows it; so without the element too.
    #[default]
    Text,
    /// `2026-12-24`
    Date,
    /// `2026-12-24T00:00:00`
    DateTime,
}

/// `<w:date>`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DateSpec {
    /// `w:fullDate`: `(year, month, day)`, Gregorian.
    pub full_date: Option<(i32, u32, u32)>,
    /// `<w:dateFormat>`; Word's default when absent.
    pub format: String,
    /// `<w:lid>`.
    pub language: String,
    /// `<w:calendar>`.
    pub calendar: DateCalendar,
    pub stored_as: StoredDate,
}

/// What a control is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlKind {
    RichText,
    PlainText {
        multi_line: bool,
    },
    CheckBox {
        checked: bool,
        on: CheckGlyph,
        off: CheckGlyph,
    },
    DropDownList {
        items: Vec<ListEntry>,
    },
    ComboBox {
        items: Vec<ListEntry>,
    },
    Date(DateSpec),
    Picture,
    RepeatingSection,
    RepeatingSectionItem,
    /// `<w:group/>`: its content is fixed, the controls in it are not.
    Group,
    /// Document parts, equations, citations, bibliographies.
    Other,
}

/// `w15:appearance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlAppearance {
    #[default]
    BoundingBox,
    Tags,
    Hidden,
}

/// The typed record of one content control, read from its opener bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentControl {
    pub kind: ControlKind,
    /// `<w:alias>`.
    pub title: String,
    /// `<w:tag>`.
    pub tag: String,
    /// `<w:id>`.
    pub id: Option<i64>,
    /// `<w:lock>`: the control cannot be deleted (`sdtLocked`).
    pub control_locked: bool,
    /// `<w:lock>`: its content cannot be edited (`contentLocked`).
    pub content_locked: bool,
    /// `<w:showingPlcHdr/>`: the content is the placeholder.
    pub placeholder: bool,
    /// `<w:placeholder><w:docPart w:val>`: the glossary part that holds
    /// the placeholder text.
    pub placeholder_part: Option<String>,
    /// `<w:temporary/>`: the first edit removes the control.
    pub temporary: bool,
    pub appearance: ControlAppearance,
    /// `<w15:color>`.
    pub color: Option<[u8; 3]>,
    /// The bytes of `<w:sdtPr><w:rPr>`: the look of text typed into the
    /// control.
    pub run_props: Option<Vec<u8>>,
}

fn parse_hex_color(v: &str) -> Option<[u8; 3]> {
    let n = (v.len() == 6)
        .then(|| u32::from_str_radix(v, 16).ok())
        .flatten()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// `2026-12-24T00:00:00Z` → `(2026, 12, 24)`.
pub(crate) fn parse_full_date(v: &str) -> Option<(i32, u32, u32)> {
    let mut parts = v.split('T').next()?.splitn(3, '-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    crate::is_valid_date(y, m, d).then_some((y, m, d))
}

impl ContentControl {
    /// Read the control an opener starts; `None` for any other wrapper.
    pub fn parse(open_xml: &[u8]) -> Option<Self> {
        let h = Head::parse(open_xml)?;
        let lock = h.prop_val(b"lock");
        let kind = h.kind();
        Some(Self {
            title: h.prop_val(b"alias"),
            tag: h.prop_val(b"tag"),
            id: h.prop_val(b"id").parse().ok(),
            control_locked: matches!(lock.as_str(), "sdtLocked" | "sdtContentLocked"),
            content_locked: matches!(lock.as_str(), "contentLocked" | "sdtContentLocked")
                || kind == ControlKind::Group,
            placeholder: h.prop_on(b"showingPlcHdr"),
            placeholder_part: h
                .prop(b"placeholder")
                .and_then(|p| h.child(p, b"docPart"))
                .and_then(|p| h.val(p)),
            temporary: h.prop_on(b"temporary"),
            appearance: match h.prop_val(b"appearance").as_str() {
                "tags" => ControlAppearance::Tags,
                "hidden" => ControlAppearance::Hidden,
                _ => ControlAppearance::BoundingBox,
            },
            color: parse_hex_color(&h.prop_val(b"color")),
            run_props: h
                .prop(b"rPr")
                .map(|i| open_xml[h.nodes[i].tag.start..h.nodes[i].end].to_vec()),
            kind,
        })
    }

    /// Whether typing can change the content (locks and placeholders aside).
    pub fn typable(&self) -> bool {
        matches!(
            self.kind,
            ControlKind::RichText
                | ControlKind::PlainText { .. }
                | ControlKind::ComboBox { .. }
                | ControlKind::Date(_)
                | ControlKind::RepeatingSection
                | ControlKind::RepeatingSectionItem
                | ControlKind::Other
        )
    }

    /// Whether a paragraph more, or a table, can be in it. The others hold
    /// text alone.
    pub fn holds_blocks(&self) -> bool {
        matches!(
            self.kind,
            ControlKind::RichText
                | ControlKind::RepeatingSection
                | ControlKind::RepeatingSectionItem
                | ControlKind::Group
                | ControlKind::Other
        )
    }

    /// Whether text typed right behind the content continues it. Behind
    /// any other control it is ordinary text of the paragraph.
    pub fn continues_at_end(&self) -> bool {
        self.typable() && !self.content_locked && !self.placeholder
    }

    /// Whether an emptied control of this kind shows its placeholder.
    pub fn has_placeholder(&self) -> bool {
        matches!(
            self.kind,
            ControlKind::RichText
                | ControlKind::PlainText { .. }
                | ControlKind::DropDownList { .. }
                | ControlKind::ComboBox { .. }
                | ControlKind::Date(_)
        )
    }

    /// Word's placeholder for the kind, when the document names none.
    pub fn default_placeholder(&self) -> &'static str {
        match self.kind {
            ControlKind::DropDownList { .. } | ControlKind::ComboBox { .. } => "Choose an item.",
            ControlKind::Date(_) => "Click or tap to enter a date.",
            _ => "Click or tap here to enter text.",
        }
    }
}

impl Head<'_> {
    fn glyph(&self, of: usize, name: &[u8], code: u32) -> CheckGlyph {
        let i = self.child(of, name);
        CheckGlyph {
            code: i
                .and_then(|i| self.val(i))
                .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
                .filter(|&c| char::from_u32(c).is_some() && c != 0)
                .unwrap_or(code),
            font: i
                .and_then(|i| self.attr(i, b"font"))
                .filter(|f| !f.is_empty())
                .unwrap_or_else(|| "MS Gothic".to_owned()),
        }
    }

    fn items(&self, of: usize) -> Vec<ListEntry> {
        self.children(of)
            .filter(|&i| self.name(i) == b"listItem")
            .filter_map(|i| {
                let (display, value) = (self.attr(i, b"displayText"), self.attr(i, b"value"));
                Some(ListEntry {
                    display: display.clone().or_else(|| value.clone())?,
                    value: value.or(display)?,
                })
            })
            .collect()
    }

    fn kind(&self) -> ControlKind {
        let Some(pr) = self.pr else {
            return ControlKind::RichText;
        };
        for i in self.children(pr) {
            return match self.name(i) {
                b"text" => ControlKind::PlainText {
                    multi_line: matches!(
                        self.attr(i, b"multiLine").as_deref(),
                        Some("1" | "true" | "on")
                    ),
                },
                b"checkbox" => ControlKind::CheckBox {
                    checked: self.child(i, b"checked").is_some_and(|c| self.on(c)),
                    on: self.glyph(i, b"checkedState", 0x2612),
                    off: self.glyph(i, b"uncheckedState", 0x2610),
                },
                b"dropDownList" => ControlKind::DropDownList {
                    items: self.items(i),
                },
                b"comboBox" => ControlKind::ComboBox {
                    items: self.items(i),
                },
                b"date" => {
                    let val = |name: &[u8]| {
                        self.child(i, name)
                            .and_then(|c| self.val(c))
                            .unwrap_or_default()
                    };
                    let format = val(b"dateFormat");
                    ControlKind::Date(DateSpec {
                        full_date: self
                            .attr(i, b"fullDate")
                            .as_deref()
                            .and_then(parse_full_date),
                        format: if format.is_empty() {
                            "M/d/yyyy".to_owned()
                        } else {
                            format
                        },
                        language: val(b"lid"),
                        calendar: DateCalendar::from_token(&val(b"calendar")),
                        stored_as: match val(b"storeMappedDataAs").as_str() {
                            "date" => StoredDate::Date,
                            "dateTime" => StoredDate::DateTime,
                            _ => StoredDate::Text,
                        },
                    })
                }
                b"picture" => ControlKind::Picture,
                b"repeatingSection" => ControlKind::RepeatingSection,
                b"repeatingSectionItem" => ControlKind::RepeatingSectionItem,
                b"group" => ControlKind::Group,
                b"richText" => ControlKind::RichText,
                b"equation" | b"docPartObj" | b"docPartList" | b"citation" | b"bibliography" => {
                    ControlKind::Other
                }
                _ => continue,
            };
        }
        ControlKind::RichText
    }
}

/* ===========================================================
Changed values: only the bytes that say so.
=========================================================== */

/// The opener with `w14:checked` set to `on`; `None` when it is no check box.
pub fn with_checked(open_xml: &[u8], on: bool) -> Option<Vec<u8>> {
    let h = Head::parse(open_xml)?;
    let bx = h.prop(b"checkbox")?;
    let value = if on { "1" } else { "0" };
    if let Some(c) = h.child(bx, b"checked") {
        return Some(h.with_attr(c, "val", Some(value)));
    }
    let p = String::from_utf8_lossy(h.prefix(bx)).into_owned();
    let checked = format!("<{p}checked {p}val=\"{value}\"/>");
    let tag = h.nodes[bx].tag.clone();
    if h.nodes[bx].empty {
        return Some(h.splice(
            tag.end - 2..tag.end,
            format!(">{checked}</{p}checkbox>").as_bytes(),
        ));
    }
    Some(h.splice(tag.end..tag.end, checked.as_bytes()))
}

/// The opener with `w:fullDate` set to the Gregorian `date` (`None`
/// removes it); `None` when it is no date control.
pub fn with_full_date(open_xml: &[u8], date: Option<(i32, u32, u32)>) -> Option<Vec<u8>> {
    let h = Head::parse(open_xml)?;
    let d = h.prop(b"date")?;
    let value = date.map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}T00:00:00Z"));
    Some(h.with_attr(d, "fullDate", value.as_deref()))
}

/// The opener with an existing `w:lastValue` moved to `value`. Word for
/// the web does not write one, so none is added.
pub fn with_last_value(open_xml: &[u8], value: &str) -> Option<Vec<u8>> {
    let h = Head::parse(open_xml)?;
    let list = h.prop(b"dropDownList").or_else(|| h.prop(b"comboBox"))?;
    attr_range(open_xml, &h.nodes[list].tag, b"lastValue")?;
    Some(h.with_attr(list, "lastValue", Some(value)))
}

/// The opener with `<w:showingPlcHdr/>` present (`on`) or gone. Added at
/// its place in `CT_SdtPr`: behind the general properties, in front of
/// the data binding and the kind.
pub fn with_placeholder_flag(open_xml: &[u8], on: bool) -> Option<Vec<u8>> {
    let h = Head::parse(open_xml)?;
    if h.prop_on(b"showingPlcHdr") == on {
        return Some(open_xml.to_vec());
    }
    let flag: &[u8] = if on { b"<w:showingPlcHdr/>" } else { b"" };
    if let Some(i) = h.prop(b"showingPlcHdr") {
        return Some(h.splice(h.nodes[i].tag.start..h.nodes[i].end, flag));
    }
    if !on {
        return Some(open_xml.to_vec());
    }
    h.with_prop("<w:showingPlcHdr/>", b"temporary")
}

/// Why a control is made from another one ([`as_another`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Another {
    /// It is the rest of it, behind a cut.
    Half,
    /// It is a copy of it.
    Copy,
}

/// The ids a control made from one that says `unnamed` can get, the first one
/// first: positive, as Word writes them, and always the same, so a session
/// replayed after a crash has the ids it had.
fn ids_of(why: Another, unnamed: &[u8]) -> impl Iterator<Item = i64> {
    let first = hash(&[why as u8]) ^ hash(unnamed);
    std::iter::successors(Some(first), |h| Some(hash(&h.to_le_bytes())))
        .map(|h| i64::from((h >> 16) as i32 & i32::MAX))
        .filter(|id| *id != 0)
}

/// FNV-1a.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The opener of a control that is made from this one: it gets an id that is
/// not in `taken` (and is from now on). The rest of a cut one has no data
/// binding (one node of the custom XML is all of a control's text), a copy
/// shows the same data. `None` when it is no control.
pub(crate) fn as_another(
    open_xml: &[u8],
    why: Another,
    taken: &mut HashSet<i64>,
) -> Option<Vec<u8>> {
    let h = Head::parse(open_xml)?;
    let unnamed = h.without(&[b"id", b"dataBinding"]);
    let id = ids_of(why, &unnamed).find(|id| taken.insert(*id))?;
    let xml = match why {
        Another::Half => h.without(&[b"dataBinding"]),
        Another::Copy => open_xml.to_vec(),
    };
    let h = Head::parse(&xml)?;
    match h.prop(b"id") {
        Some(i) => Some(h.with_attr(i, "val", Some(&id.to_string()))),
        None => h.with_prop(&format!("<w:id w:val=\"{id}\"/>"), b"tag"),
    }
}

/// The opener without what it names in other parts of its file: the data it is
/// bound to, the entry its prompt is from.
pub(crate) fn without_parts(open_xml: &[u8]) -> Vec<u8> {
    let head = Head::parse(open_xml);
    head.map_or_else(
        || open_xml.to_vec(),
        |h| h.without(&[b"dataBinding", b"placeholder"]),
    )
}

/// Whether what the control shows is not its text but the control itself: its
/// prompt, a check box, a picture. It goes where that goes.
pub(crate) fn goes_with_content(open_xml: &[u8]) -> bool {
    ContentControl::parse(open_xml).is_some_and(|k| k.placeholder || !k.has_placeholder())
}

/// Whether the control `second` was cut off `first`, perhaps before the file
/// was saved: the two say the same but for the id, and its id is one that only
/// a cut gives.
pub(crate) fn is_half_of(first: &[u8], second: &[u8]) -> bool {
    /* More than anybody cuts one control. */
    const PIECES: usize = 64;
    let read = |xml: &[u8]| {
        let h = Head::parse(xml)?;
        Some((h.without(&[b"id", b"dataBinding"]), h.prop_val(b"id")))
    };
    let (Some((first, _)), Some((unnamed, id))) = (read(first), read(second)) else {
        return false;
    };
    let id: Option<i64> = id.parse().ok();
    first == unnamed
        && ids_of(Another::Half, &unnamed)
            .take(PIECES)
            .any(|half| Some(half) == id)
}

/* ===========================================================
Where controls are.
=========================================================== */

/// Where a control's opener lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlSite {
    /// Marker `marker` of the paragraph.
    Run { para: BlockPath, marker: usize },
    /// Fragment `fragment` in front of the block at `block`.
    Block { block: BlockPath, fragment: usize },
    /// Fragment `fragment` in front of row `row` of the table at `table`.
    Row {
        table: BlockPath,
        row: u32,
        fragment: usize,
    },
    /// Fragment `fragment` in front of cell `cell` (a cell index) of row
    /// `row`.
    Cell {
        table: BlockPath,
        row: u32,
        cell: u32,
        fragment: usize,
    },
}

/// A control and the content it holds, `[start, end)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedControl {
    pub control: ContentControl,
    pub site: ControlSite,
    pub start: LogicalPos,
    pub end: LogicalPos,
    /// The text the control showed as its placeholder before it was
    /// filled ([`SourceMarker::placeholder`]).
    pub placeholder_text: Option<String>,
}

impl PlacedControl {
    /// A run-level control (its content lies inside one paragraph).
    pub fn is_run_level(&self) -> bool {
        matches!(self.site, ControlSite::Run { .. })
    }

    /// The content lies in one paragraph.
    pub fn is_inline(&self) -> bool {
        self.start.path == self.end.path
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// An unparsed control on the walk.
pub(crate) struct Found<'a> {
    pub(crate) site: ControlSite,
    pub(crate) start: LogicalPos,
    pub(crate) end: LogicalPos,
    pub(crate) xml: &'a [u8],
    placeholder: Option<&'a str>,
}

impl Found<'_> {
    fn place(self) -> Option<PlacedControl> {
        Some(PlacedControl {
            control: ContentControl::parse(self.xml)?,
            site: self.site,
            start: self.start,
            end: self.end,
            placeholder_text: self.placeholder.map(str::to_owned),
        })
    }
}

pub(crate) fn first_pos(block: &Block, steps: &mut Vec<PathStep>) -> LogicalPos {
    edge_pos(block, steps, false)
}

pub(crate) fn last_pos(block: &Block, steps: &mut Vec<PathStep>) -> LogicalPos {
    edge_pos(block, steps, true)
}

/// The first / last caret position of `block`, whose path is `steps`.
fn edge_pos(block: &Block, steps: &mut Vec<PathStep>, last: bool) -> LogicalPos {
    let depth = steps.len();
    let mut block = block;
    let offset = loop {
        match block {
            Block::Paragraph(p) => break if last { p.text.len() as u32 } else { 0 },
            Block::Table(t) => {
                let Some((row, r)) = pick(t.rows.len(), last, |i| t.rows.get(i)) else {
                    break 0;
                };
                let Some((col, c)) = pick(r.cells.len(), last, |i| r.cells.get(i)) else {
                    break 0;
                };
                let Some((b, next)) = pick(c.blocks.len(), last, |i| c.blocks.get(i)) else {
                    break 0;
                };
                steps.push(PathStep::Cell { row, col });
                steps.push(PathStep::Block(b));
                block = next;
            }
        }
    };
    let pos = LogicalPos::new(
        BlockPath {
            steps: steps.clone(),
        },
        offset,
    );
    steps.truncate(depth);
    pos
}

fn pick<T>(len: usize, last: bool, get: impl FnOnce(usize) -> Option<T>) -> Option<(u32, T)> {
    let i = if last { len.checked_sub(1)? } else { 0 };
    get(i).map(|t| (i as u32, t))
}

/// The envelopes open on one level of the walk: `(id, index in out)`.
type OpenStack = Vec<(u32, Option<usize>)>;

fn open_fragments<'a>(
    bx: Option<&'a BodyPassthrough>,
    stack: &mut OpenStack,
    out: &mut Vec<Found<'a>>,
    start: &dyn Fn() -> LogicalPos,
    site: &dyn Fn(usize) -> ControlSite,
) {
    let Some(bx) = bx else {
        return;
    };
    for (k, frag) in bx.before.iter().enumerate() {
        if let BodyFragment::Open { id, open_xml, .. } = frag {
            let at = is_control(open_xml).then(|| {
                let start = start();
                out.push(Found {
                    site: site(k),
                    end: start.clone(),
                    start,
                    xml: open_xml,
                    placeholder: bx.placeholder_of(*id),
                });
                out.len() - 1
            });
            stack.push((*id, at));
        }
    }
}

fn close_fragments(
    bx: Option<&BodyPassthrough>,
    stack: &mut OpenStack,
    out: &mut [Found<'_>],
    end: &dyn Fn() -> LogicalPos,
) {
    let Some(bx) = bx else {
        return;
    };
    for frag in &bx.after {
        if let BodyFragment::Close { id } = frag
            && let Some(pos) = stack.iter().rposition(|(i, _)| i == id)
            && let (_, Some(at)) = stack.remove(pos)
        {
            out[at].end = end();
        }
    }
}

/// The run-level controls of a paragraph, outer before inner. Nothing
/// when the markup's offsets are stale.
fn run_controls<'a>(p: &'a Paragraph, steps: &[PathStep], out: &mut Vec<Found<'a>>) {
    let Some(m) = p.source_markup.as_deref() else {
        return;
    };
    if !m.offsets_valid(p.text.len()) {
        return;
    }
    let mut stack: OpenStack = Vec::new();
    let pos = |offset: u32| {
        LogicalPos::new(
            BlockPath {
                steps: steps.to_vec(),
            },
            offset,
        )
    };
    for (i, mk) in m.markers.iter().enumerate() {
        match &mk.role {
            MarkerRole::Open { id, .. } => {
                let at = is_control(&mk.xml).then(|| {
                    out.push(Found {
                        site: ControlSite::Run {
                            para: BlockPath {
                                steps: steps.to_vec(),
                            },
                            marker: i,
                        },
                        start: pos(mk.at),
                        /* One that lost its closer runs to the paragraph
                        end, where the writer closes it. */
                        end: pos(p.text.len() as u32),
                        xml: &mk.xml,
                        placeholder: mk.placeholder.as_deref(),
                    });
                    out.len() - 1
                });
                stack.push((*id, at));
            }
            MarkerRole::Close { id } => {
                if let Some(k) = stack.iter().rposition(|(i, _)| i == id)
                    && let (_, Some(at)) = stack.remove(k)
                {
                    out[at].end = pos(mk.at);
                }
            }
            _ => {}
        }
    }
}

/// Whether one of the first `end` bytes of `p` is in a control inside the
/// line.
pub(crate) fn begins_in_control(p: &Paragraph, end: u32) -> bool {
    let mut found = Vec::new();
    run_controls(p, &[], &mut found);
    found.iter().any(|f| f.start.offset < end)
}

/// The bytes of `p` that each control inside the line holds.
pub(crate) fn control_ranges(p: &Paragraph) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    run_controls(p, &[], &mut found);
    let ranges = found.iter().map(|f| (f.start.offset, f.end.offset));
    ranges.collect()
}

/// Does a control stand inside the line `p`?
pub fn holds_controls(p: &Paragraph) -> bool {
    !control_ranges(p).is_empty()
}

/// The control whose prompt is the text `[start, end)` of `p`: one inside the
/// line, or the innermost around the paragraph alone.
pub fn prompt_control(p: &Paragraph, start: u32, end: u32) -> Option<ContentControl> {
    let prompt = |xml: &[u8]| ContentControl::parse(xml).filter(|c| c.placeholder);
    let mut found = Vec::new();
    run_controls(p, &[], &mut found);
    let mut inside = found.iter().rev();
    let inside = inside.find(|f| (f.start.offset, f.end.offset) == (start, end));
    if let Some(c) = inside.and_then(|f| prompt(f.xml)) {
        return Some(c);
    }
    let around = p.body_xml.as_deref()?;
    let closes = |id: &u32| {
        let mut after = around.after.iter();
        after.any(|f| matches!(f, BodyFragment::Close { id: c } if c == id))
    };
    let mut openers = around.before.iter().rev();
    openers
        .find_map(|f| match f {
            BodyFragment::Open { id, open_xml, .. } if closes(id) => prompt(open_xml),
            _ => None,
        })
        .filter(|_| start == 0 && end as usize == p.text.len())
}

/// What a search leaves out of `p` ([`crate::find`]): the prompt of an empty
/// control, which is no text of the document, and as empty ranges the
/// boundaries of its run-level controls.
pub(crate) fn search_walls(p: &Paragraph) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let prompts = |xml: &[u8]| ContentControl::parse(xml).is_some_and(|c| c.placeholder);
    let around = p.body_xml.as_deref().is_some_and(|b| {
        b.before
            .iter()
            .any(|f| matches!(f, BodyFragment::Open { open_xml, .. } if prompts(open_xml)))
    });
    if around && !p.text.is_empty() {
        out.push((0, p.text.len() as u32));
    }
    let mut found = Vec::new();
    run_controls(p, &[], &mut found);
    for f in found {
        let (start, end) = (f.start.offset, f.end.offset);
        if start < end && prompts(f.xml) {
            out.push((start, end));
        }
        out.extend([(start, start), (end, end)]);
    }
    out
}

/// Which part of a list of blocks or cells a walk is asked about (issue
/// #1144): the steps left to its first and its last place, none where the
/// list lies on this side of it whole.
#[derive(Clone, Copy, Default)]
pub(crate) struct Reach<'p> {
    from: &'p [PathStep],
    to: &'p [PathStep],
}

impl<'p> Reach<'p> {
    fn between(start: &'p LogicalPos, end: &'p LogicalPos) -> Self {
        Self {
            from: &start.path.steps,
            to: &end.path.steps,
        }
    }

    /// The part inside the block or cell `at`; `None` when it is outside.
    fn into(self, at: PathStep) -> Option<Self> {
        let place = |step: PathStep| match step {
            PathStep::Block(n) => (n, 0),
            PathStep::Cell { row, col } => (row, col),
        };
        let left = |steps: &'p [PathStep], outside: std::cmp::Ordering| {
            let Some((first, rest)) = steps.split_first() else {
                return Some(steps);
            };
            match place(at).cmp(&place(*first)) {
                std::cmp::Ordering::Equal => Some(rest),
                order => (order != outside).then_some(&[][..]),
            }
        };
        Some(Self {
            from: left(self.from, std::cmp::Ordering::Less)?,
            to: left(self.to, std::cmp::Ordering::Greater)?,
        })
    }
}

/// The controls of `blocks` that can hold a place of `reach`: all that are
/// around blocks, rows or cells there, and those inside a paragraph it
/// touches. A key asks for one place: the cells of other tables are not read.
pub(crate) fn walk<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    reach: Reach<'_>,
    steps: &mut Vec<PathStep>,
    out: &mut Vec<Found<'a>>,
) {
    let mut stack: OpenStack = Vec::new();
    let mut last: Option<(usize, &'a Block)> = None;
    for (i, block) in blocks.enumerate() {
        let bx = block.body_xml();
        let inside = reach.into(PathStep::Block(i as u32));
        /* Every keystroke walks the document: a block without markup of
        its own costs no allocation. */
        if bx.is_none() && inside.is_none() {
            last = Some((i, block));
            continue;
        }
        if bx.is_none()
            && let Block::Paragraph(p) = block
            && p.source_markup
                .as_deref()
                .is_none_or(|m| m.markers.is_empty())
        {
            last = Some((i, block));
            continue;
        }
        steps.push(PathStep::Block(i as u32));
        let here = steps.clone();
        open_fragments(
            bx,
            &mut stack,
            out,
            &|| first_pos(block, &mut here.clone()),
            &|k| ControlSite::Block {
                block: BlockPath {
                    steps: here.clone(),
                },
                fragment: k,
            },
        );
        match (block, inside) {
            (Block::Paragraph(p), Some(_)) => run_controls(p, &here, out),
            (Block::Table(t), Some(reach)) => walk_table(t, reach, steps, out),
            _ => {}
        }
        close_fragments(bx, &mut stack, out, &|| last_pos(block, &mut here.clone()));
        steps.pop();
        last = Some((i, block));
    }
    /* An envelope whose closer an edit lost runs to the container's end. */
    if let Some((i, block)) = last
        && stack.iter().any(|(_, at)| at.is_some())
    {
        steps.push(PathStep::Block(i as u32));
        let end = last_pos(block, steps);
        steps.pop();
        for (_, at) in stack {
            if let Some(at) = at {
                out[at].end = end.clone();
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The tables whose rows were read for controls.
    pub(crate) static TABLES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn walk_table<'a>(
    t: &'a Table,
    reach: Reach<'_>,
    steps: &mut Vec<PathStep>,
    out: &mut Vec<Found<'a>>,
) {
    #[cfg(test)]
    TABLES_READ.set(TABLES_READ.get() + 1);
    let table = steps.clone();
    let cell_pos = |row: usize, cell: usize, last: bool| -> LogicalPos {
        let mut s = table.clone();
        s.push(PathStep::Cell {
            row: row as u32,
            col: cell as u32,
        });
        let blocks = &t.rows[row].cells[cell].blocks;
        let Some((b, block)) = pick(blocks.len(), last, |i| blocks.get(i)) else {
            return LogicalPos::new(BlockPath { steps: s }, 0);
        };
        s.push(PathStep::Block(b));
        edge_pos(block, &mut s, last)
    };
    let mut rows: OpenStack = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        if row.cells.is_empty() {
            continue;
        }
        let bx = row
            .source_markup
            .as_deref()
            .and_then(|m| m.body_xml.as_deref());
        open_fragments(bx, &mut rows, out, &|| cell_pos(r, 0, false), &|k| {
            ControlSite::Row {
                table: BlockPath {
                    steps: table.clone(),
                },
                row: r as u32,
                fragment: k,
            }
        });
        let row_of = |step: Option<&PathStep>| match step {
            Some(PathStep::Cell { row, .. }) => Some(*row as usize),
            _ => None,
        };
        let read = row_of(reach.from.first()).is_none_or(|from| from <= r)
            && row_of(reach.to.first()).is_none_or(|to| r <= to);
        let mut cells: OpenStack = Vec::new();
        for (c, cell) in row.cells.iter().enumerate().take_while(|_| read) {
            let cbx = cell
                .source_markup
                .as_deref()
                .and_then(|m| m.body_xml.as_deref());
            open_fragments(cbx, &mut cells, out, &|| cell_pos(r, c, false), &|k| {
                ControlSite::Cell {
                    table: BlockPath {
                        steps: table.clone(),
                    },
                    row: r as u32,
                    cell: c as u32,
                    fragment: k,
                }
            });
            let step = PathStep::Cell {
                row: r as u32,
                col: c as u32,
            };
            if let Some(reach) = reach.into(step) {
                steps.push(step);
                walk(cell.blocks.iter(), reach, steps, out);
                steps.pop();
            }
            close_fragments(cbx, &mut cells, out, &|| cell_pos(r, c, true));
        }
        close_fragments(bx, &mut rows, out, &|| {
            cell_pos(r, row.cells.len() - 1, true)
        });
    }
}

/// The controls of the story `blocks` whose opener `pick` takes, each with
/// that opener, in the order they open.
pub(crate) fn controls_where<'a>(
    blocks: &[&'a Block],
    pick: &dyn Fn(&[u8]) -> bool,
) -> Vec<(PlacedControl, &'a [u8])> {
    let mut found = Vec::new();
    let all = Reach::default();
    walk(blocks.iter().copied(), all, &mut Vec::new(), &mut found);
    let picked = found.into_iter().filter(|f| pick(f.xml));
    picked
        .filter_map(|f| {
            let xml = f.xml;
            Some((f.place()?, xml))
        })
        .collect()
}

/// `a <= b` in document order.
pub(crate) fn at_or_before(a: &LogicalPos, b: &LogicalPos) -> bool {
    match a.path.cmp_doc_order(&b.path) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Equal => a.offset <= b.offset,
        std::cmp::Ordering::Greater => false,
    }
}

/// Why an edit that touches a content control is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRefusal {
    /// `contentLocked`: the content is fixed.
    ContentLocked,
    /// `sdtLocked`: the control stays.
    ControlLocked,
    /// A list: a value is chosen, not typed.
    ChooseFromList,
    /// A check box or picture: nothing can be typed into it.
    NoTyping,
}

/// The controls of a tree that can refuse an edit, looked up once
/// ([`DocumentTree::control_guard`]).
pub struct ControlGuard {
    tree: DocumentTree,
    places: Vec<(LogicalPos, LogicalPos)>,
}

impl ControlGuard {
    /// [`DocumentTree::control_refusal`].
    pub fn refusal(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        inserts: bool,
    ) -> Option<ControlRefusal> {
        self.places
            .iter()
            .any(|(from, to)| at_or_before(from, end) && at_or_before(start, to))
            .then(|| self.tree.control_refusal(start, end, inserts))?
    }
}

impl DocumentTree {
    /// Every content control of the tree, in the order they open (an outer
    /// one before those inside it).
    pub fn content_controls(&self) -> Vec<PlacedControl> {
        let mut found = Vec::new();
        let all = Reach::default();
        walk(self.blocks.iter(), all, &mut Vec::new(), &mut found);
        found.into_iter().filter_map(Found::place).collect()
    }

    /// Those of them whose content `[start, end]` touches, not parsed yet.
    pub(crate) fn controls_touching(&self, start: &LogicalPos, end: &LogicalPos) -> Vec<Found<'_>> {
        let mut found = Vec::new();
        let reach = Reach::between(start, end);
        walk(self.blocks.iter(), reach, &mut Vec::new(), &mut found);
        found.retain(|f| at_or_before(&f.start, end) && at_or_before(start, &f.end));
        found
    }

    /// The controls whose content `[start, end]` holds (both boundaries of
    /// a control's content included), innermost first. Of two controls
    /// that meet at a collapsed position, the one in front comes first:
    /// text typed there continues it.
    pub fn content_controls_at(&self, start: &LogicalPos, end: &LogicalPos) -> Vec<PlacedControl> {
        let mut out: Vec<PlacedControl> = self
            .controls_touching(start, end)
            .into_iter()
            .filter(|f| at_or_before(&f.start, start) && at_or_before(end, &f.end))
            .filter_map(Found::place)
            .collect();
        out.reverse();
        if start == end {
            /* Strictly inside, then ending here, then starting here. A
            stable sort keeps inner before outer. */
            crate::sort::by_key(&mut out, |c| {
                if c.is_empty() || (c.start != *start && c.end != *start) {
                    0
                } else if c.end == *start {
                    1
                } else {
                    2
                }
            });
        }
        out
    }

    /// The control whose content is exactly the placeholder `[start, end)`.
    pub fn placeholder_at(&self, start: &LogicalPos, end: &LogicalPos) -> Option<PlacedControl> {
        if start == end {
            return None;
        }
        self.content_controls_at(start, end)
            .into_iter()
            .find(|c| c.control.placeholder && c.start == *start && c.end == *end)
    }

    /// `[start, end]` widened so that it covers every placeholder it
    /// touches whole: a placeholder is one object to the caret.
    pub fn widen_over_placeholders(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
    ) -> Option<(LogicalPos, LogicalPos)> {
        let inside = |c: &PlacedControl, p: &LogicalPos| {
            c.start != *p && c.end != *p && at_or_before(&c.start, p) && at_or_before(p, &c.end)
        };
        let (mut s, mut e) = (start.clone(), end.clone());
        for c in self
            .controls_touching(start, end)
            .into_iter()
            .filter_map(Found::place)
            .filter(|c| c.control.placeholder)
        {
            if inside(&c, start) && at_or_before(&c.start, &s) {
                s = c.start.clone();
            }
            if inside(&c, end) && at_or_before(&e, &c.end) {
                e = c.end.clone();
            }
        }
        (s != *start || e != *end).then_some((s, e))
    }

    /// [`Self::control_refusal`] for many places of this tree; `None` when no
    /// control in it refuses anything.
    pub fn control_guard(&self) -> Option<ControlGuard> {
        let places: Vec<(LogicalPos, LogicalPos)> = self
            .content_controls()
            .into_iter()
            .filter(|c| {
                let k = &c.control;
                k.content_locked || k.control_locked || !k.typable()
            })
            .map(|c| (c.start, c.end))
            .collect();
        (!places.is_empty()).then(|| ControlGuard {
            tree: self.clone(),
            places,
        })
    }

    /// Whether the edit "remove `[start, end)`, then insert when `inserts`"
    /// may touch the controls it reaches.
    pub fn control_refusal(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        inserts: bool,
    ) -> Option<ControlRefusal> {
        let controls: Vec<PlacedControl> = self
            .controls_touching(start, end)
            .into_iter()
            .filter_map(Found::place)
            .collect();
        /* Innermost first: the control that is hit says why. */
        for (i, c) in controls.iter().enumerate().rev() {
            let k = &c.control;
            let not_typable = |k: &ContentControl| match k.kind {
                ControlKind::DropDownList { .. } => Some(ControlRefusal::ChooseFromList),
                ControlKind::CheckBox { .. } | ControlKind::Picture => {
                    Some(ControlRefusal::NoTyping)
                }
                _ => None,
            };
            /* A group's own content is fixed, the controls in it are not. */
            let freed = || {
                k.kind == ControlKind::Group
                    && controls[i + 1..].iter().any(|inner| {
                        !inner.control.content_locked
                            && at_or_before(&inner.start, start)
                            && at_or_before(end, &inner.end)
                    })
            };
            if start == end {
                let inside = if c.is_run_level() {
                    (c.start != *start || c.is_empty())
                        && (c.end != *start || k.continues_at_end() || c.is_empty())
                } else {
                    true
                };
                if !inside || !inserts {
                    continue;
                }
                if k.content_locked && !freed() {
                    return Some(ControlRefusal::ContentLocked);
                }
                if let Some(why) = not_typable(k) {
                    return Some(why);
                }
                continue;
            }
            /* A range that only touches a boundary reaches nothing, but for the
            one that takes the empty last line of a control. */
            let takes_line =
                || c.end == *start && !c.is_run_level() && self.takes_empty_end(start, end);
            if c.start == *end || (c.end == *start && !takes_line()) {
                continue;
            }
            let whole = at_or_before(start, &c.start) && at_or_before(&c.end, end);
            let exact = c.start == *start && c.end == *end;
            if whole && !exact {
                if k.control_locked {
                    return Some(ControlRefusal::ControlLocked);
                }
                continue;
            }
            if k.content_locked && !freed() {
                return Some(ControlRefusal::ContentLocked);
            }
            if inserts || !exact {
                if let Some(why) = not_typable(k) {
                    return Some(why);
                }
            } else if k.control_locked && (k.placeholder || !k.has_placeholder()) {
                /* The keys that would take the control itself. */
                return Some(ControlRefusal::ControlLocked);
            }
        }
        None
    }

    /// Run `f` on the opener bytes (and the kept placeholder text) of the
    /// control at `site`.
    fn with_control_opener(
        &self,
        site: &ControlSite,
        f: &mut dyn FnMut(&mut Vec<u8>, &mut Option<String>),
    ) -> Option<Self> {
        fn on_fragment(
            bx: &mut Option<Box<BodyPassthrough>>,
            k: usize,
            f: &mut dyn FnMut(&mut Vec<u8>, &mut Option<String>),
        ) -> Option<()> {
            let bx = bx.as_deref_mut()?;
            let BodyFragment::Open { id, open_xml, .. } = bx.before.get_mut(k)? else {
                return None;
            };
            let id = *id;
            let mut xml = std::mem::take(open_xml);
            let mut text = bx.placeholder_of(id).map(str::to_owned);
            f(&mut xml, &mut text);
            if let Some(BodyFragment::Open { open_xml, .. }) = bx.before.get_mut(k) {
                *open_xml = xml;
            }
            bx.set_placeholder(id, text);
            Some(())
        }
        let mut out = self.clone();
        match site {
            ControlSite::Run { para, marker } => {
                let mut done = false;
                crate::mutate_paragraph_in_top(&mut out.blocks, para, |p| {
                    if let Some(mk) = p
                        .source_markup
                        .as_deref_mut()
                        .and_then(|m| m.markers.get_mut(*marker))
                    {
                        f(&mut mk.xml, &mut mk.placeholder);
                        done = true;
                    }
                })?;
                done.then_some(())?;
            }
            ControlSite::Block { block, fragment } => {
                crate::mutate_block_in_top(&mut out.blocks, block, |b| match b {
                    Block::Paragraph(p) => on_fragment(&mut p.body_xml, *fragment, f),
                    Block::Table(t) => on_fragment(&mut t.body_xml, *fragment, f),
                })?;
            }
            ControlSite::Row {
                table,
                row,
                fragment,
            } => {
                crate::mutate_block_in_top(&mut out.blocks, table, |b| {
                    let t = b.as_table_mut()?;
                    let r = t.rows.get_mut(*row as usize)?;
                    on_fragment(&mut r.source_markup.as_deref_mut()?.body_xml, *fragment, f)?;
                    t.dirty = true;
                    t.source_xml = None;
                    Some(())
                })?;
            }
            ControlSite::Cell {
                table,
                row,
                cell,
                fragment,
            } => {
                crate::mutate_block_in_top(&mut out.blocks, table, |b| {
                    let t = b.as_table_mut()?;
                    let c = t
                        .rows
                        .get_mut(*row as usize)?
                        .cells
                        .get_mut(*cell as usize)?;
                    on_fragment(&mut c.source_markup.as_deref_mut()?.body_xml, *fragment, f)?;
                    t.dirty = true;
                    t.source_xml = None;
                    Some(())
                })?;
            }
        }
        Some(out)
    }

    /// `c`'s opener rewritten by `patch` (kept as it is when that answers
    /// `None`), its content untouched.
    pub fn with_control_bytes(
        &self,
        c: &PlacedControl,
        patch: impl Fn(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        self.with_control_opener(&c.site, &mut |xml, _| {
            if let Some(new) = patch(xml) {
                *xml = new;
            }
        })
    }

    /// Replace the content of `c` by `content` and rewrite its opener by
    /// `patch`. Content in one paragraph only; `None` for anything else.
    /// Answers the new content range.
    pub fn with_control_content(
        &self,
        c: &PlacedControl,
        content: &ControlContent,
        patch: impl Fn(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<(Self, LogicalPos, LogicalPos)> {
        if !c.is_inline() {
            return None;
        }
        let old_placeholder = c.control.placeholder.then(|| {
            self.paragraph_at_path(&c.start.path)
                .and_then(|p| {
                    p.text
                        .get(c.start.offset as usize..c.end.offset as usize)
                        .map(str::to_owned)
                })
                .unwrap_or_default()
        });
        let mut out = self.with_control_opener(&c.site, &mut |xml, kept| {
            if let Some(new) = patch(xml) {
                *xml = new;
            }
            if let Some(text) = old_placeholder.as_ref().filter(|t| !t.trim().is_empty()) {
                *kept = Some(text.clone());
            }
        })?;
        let opener = match &c.site {
            ControlSite::Run { marker, .. } => Some(*marker),
            _ => None,
        };
        let (s, e) = (c.start.offset, c.end.offset);
        let mut edit = None;
        crate::mutate_paragraph_in_top(&mut out.blocks, &c.start.path, |p| {
            edit = Some(fill_range(p, s, e, content, opener));
        })?;
        let edit = edit?;
        out.remap_text_edit_record(&c.start.path, edit);
        let end = LogicalPos::new(c.start.path.clone(), edit.at + edit.inserted);
        let start = LogicalPos::new(c.start.path.clone(), edit.at);
        Some((out, start, end))
    }

    /// Take the control `c` away and keep its content.
    pub fn without_control(&self, c: &PlacedControl) -> Option<Self> {
        let mut out = self.clone();
        let strip = |bx: &mut Option<Box<BodyPassthrough>>, k: usize| -> Option<u32> {
            let b = bx.as_deref_mut()?;
            let BodyFragment::Open { id, .. } = b.before.get(k)? else {
                return None;
            };
            let id = *id;
            b.before.remove(k);
            Some(id)
        };
        let close = |bx: &mut Option<Box<BodyPassthrough>>, id: u32| {
            if let Some(b) = bx.as_deref_mut() {
                b.after
                    .retain(|f| !matches!(f, BodyFragment::Close { id: i } if *i == id));
            }
            if bx.as_deref().is_some_and(BodyPassthrough::is_empty) {
                *bx = None;
            }
        };
        match &c.site {
            ControlSite::Run { para, marker } => {
                crate::mutate_paragraph_in_top(&mut out.blocks, para, |p| {
                    if let Some(m) = p.source_markup.as_deref_mut()
                        && let Some(MarkerRole::Open { id, .. }) =
                            m.markers.get(*marker).map(|mk| &mk.role)
                    {
                        let id = *id;
                        m.markers.remove(*marker);
                        if let Some(k) = m.markers.iter().skip(*marker).position(
                            |mk| matches!(mk.role, MarkerRole::Close { id: i } if i == id),
                        ) {
                            m.markers.remove(*marker + k);
                        }
                    }
                })?;
            }
            /* One block, row or cell: the opener and the closer are on it. */
            ControlSite::Block { block, fragment } => {
                crate::mutate_block_in_top(&mut out.blocks, block, |b| {
                    let bx = match b {
                        Block::Paragraph(p) => &mut p.body_xml,
                        Block::Table(t) => &mut t.body_xml,
                    };
                    let id = strip(bx, *fragment)?;
                    close(bx, id);
                    Some(())
                })?;
            }
            ControlSite::Row { .. } | ControlSite::Cell { .. } => return None,
        }
        Some(out)
    }
}

/// New content for a control.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlContent {
    pub text: String,
    /// The exact look of the new content.
    pub style: SpanStyle,
    /// A symbol font's glyph (`<w:sym>`) in place of `text`.
    pub symbol: Option<(String, u32)>,
}

/// Replace bytes `[s, e)` of `p`, the content of the control whose opener
/// is marker `opener` (`None`: a control around the paragraph).
fn fill_range(
    p: &mut Paragraph,
    s: u32,
    e: u32,
    content: &ControlContent,
    opener: Option<usize>,
) -> TextEdit {
    const SENTINEL: &str = "\u{FFFC}";
    let text = if content.symbol.is_some() {
        SENTINEL
    } else {
        content.text.as_str()
    };
    let old_len = p.text.len() as u32;
    let (s, e) = (p.snap_offset(s.min(old_len)), p.snap_offset(e.min(old_len)));
    let len = text.len() as u32;
    crate::tracked_fields::make_way(p, s, e);
    let mut out = p.with_spliced_range(s, e, text);
    /* `with_spliced_range` keeps an object at its left edge; here the old
    content goes whole. */
    out.inline_objects = p
        .inline_objects
        .iter()
        .filter(|o| o.at < s || o.at >= e)
        .cloned()
        .map(|mut o| {
            if o.at >= e {
                o.at = o.at - (e - s) + len;
            }
            o
        })
        .collect();
    if let Some((font, code)) = &content.symbol {
        out.inline_objects.push(InlineObject {
            at: s,
            kind: InlineKind::Symbol {
                font: font.clone(),
                char: format!("{code:04X}"),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        crate::sort::by_key(&mut out.inline_objects, |o| o.at);
    }
    /* Its markers have a rule of their own. */
    out.source_markup = p.source_markup.clone();
    SourceMarkup::note_fill(&mut out.source_markup, old_len, s, e, len, opener);
    let mut out = out.set_style(s, s + len, content.style.clone());
    out.dirty = true;
    out.source_xml = None;
    *p = out;
    TextEdit {
        at: s,
        removed: e - s,
        inserted: len,
    }
}

/* ===========================================================
How markers travel around a control.
=========================================================== */

/// The marker index range `(opener, closer)` of every `<w:sdt>` pair.
pub(crate) fn pairs(markers: &[SourceMarker]) -> Vec<(usize, usize)> {
    let mut out = wrapper_pairs(markers);
    out.retain(|&(o, _)| is_control(&markers[o].xml));
    out
}

/// The same of every wrapper around text: the smart tags, custom XML
/// elements and `mc:AlternateContent` too.
pub(crate) fn wrapper_pairs(markers: &[SourceMarker]) -> Vec<(usize, usize)> {
    let mut stack: Vec<(u32, usize)> = Vec::new();
    let mut out = Vec::new();
    for (i, mk) in markers.iter().enumerate() {
        match &mk.role {
            MarkerRole::Open { id, .. } => stack.push((*id, i)),
            MarkerRole::Close { id } => {
                if let Some(k) = stack.iter().rposition(|(j, _)| j == id) {
                    let (_, o) = stack.remove(k);
                    out.push((o, i));
                }
            }
            _ => {}
        }
    }
    out
}

/// How many markers, counted from the first, stay in front of text
/// inserted at byte `off` although they sit at `off` themselves:
///
/// - an EMPTY control at `off` takes the text in (its opener stays);
/// - behind a control whose content cannot be continued there
///   ([`ContentControl::continues_at_end`]) and behind a phonetic guide,
///   which belongs to one word, the closer stays;
/// - what stands in a link, a tracked change or a field that ends at `off`
///   stays in it, for the text goes behind that end (issue #272).
///
/// `0`: every marker at `off` slides right, the general rule of #245.
pub(crate) fn markers_before_insertion(markers: &[SourceMarker], off: u32) -> usize {
    before_an_end(markers, off).max(before_control_text(markers, off))
}

/// The markers in a link, a change or a field that ends at `off`. The end of
/// a control that takes the text in goes with the text all the same, and
/// what is behind it too.
fn before_an_end(markers: &[SourceMarker], off: u32) -> usize {
    let goes_on = |closer: usize| {
        pairs(markers)
            .into_iter()
            .find(|&(_, c)| c == closer)
            .and_then(|(o, _)| ContentControl::parse(&markers[o].xml))
            .is_some_and(|c| c.continues_at_end())
    };
    let mut stay = 0;
    let beside = |m: &SourceMarker| m.at == off && m.role.stands_between_runs();
    for (i, m) in markers.iter().enumerate().filter(|(_, m)| beside(m)) {
        let closer = matches!(m.role, MarkerRole::Close { .. });
        if m.closes_after == 0 || (closer && goes_on(i)) {
            break;
        }
        stay = i + 1;
    }
    stay
}

/// The markers in front of the text an empty control takes in, or behind
/// which a control ends that takes none.
fn before_control_text(markers: &[SourceMarker], off: u32) -> usize {
    if !markers
        .iter()
        .any(|m| m.at == off && matches!(m.role, MarkerRole::Close { .. }))
    {
        return 0;
    }
    let at_off: Vec<(usize, usize)> = wrapper_pairs(markers)
        .into_iter()
        .filter(|&(_, c)| markers[c].at == off)
        .collect();
    let parsed = |o: usize| {
        Some(&markers[o].xml)
            .filter(|xml| is_control(xml))
            .and_then(|xml| ContentControl::parse(xml))
    };
    if let Some(o) = at_off
        .iter()
        .filter(|&&(o, _)| markers[o].at == off)
        .filter(|&&(o, _)| parsed(o).is_some_and(|c| c.typable() && !c.content_locked))
        .map(|&(o, _)| o)
        .min()
    {
        return o + 1;
    }
    at_off
        .iter()
        .filter(|&&(o, _)| {
            is_phonetic_guide(&markers[o].xml) || parsed(o).is_some_and(|c| !c.continues_at_end())
        })
        .map(|&(_, c)| c + 1)
        .max()
        .unwrap_or(0)
}

/// Whether `open_xml` starts a phonetic guide (issue #450): the run that
/// holds the `<w:ruby>`, the only wrapper that is a run.
pub fn is_phonetic_guide(open_xml: &[u8]) -> bool {
    open_xml.starts_with(b"<w:r")
        && open_xml
            .get(4)
            .is_some_and(|&c| c == b'>' || is_xml_space(c))
}

/// Whether the wrapper that starts with `open_xml` goes with the last of its
/// text. A control stays and shows its placeholder; a custom XML element
/// stays, its document type may ask for one without a value. Of a smart tag
/// or a phonetic guide nothing is left to say, and an `mc:AlternateContent`
/// would keep the text in the branch for older readers.
fn goes_with_its_text(open_xml: &[u8]) -> bool {
    if is_control(open_xml) {
        return goes_with_content(open_xml);
    }
    !open_xml.starts_with(b"<w:customXml")
}

/// Bytes `[s, e)` are being removed: a wrapper the range covers together
/// with something around it goes too, and one that
/// [`goes_with_its_text`] when the range is just that. An empty one goes
/// only when the range reaches past it on both sides.
pub(crate) fn drop_covered_wrappers(markers: &mut Vec<SourceMarker>, s: u32, e: u32) {
    if !markers
        .iter()
        .any(|m| m.at >= s && m.at <= e && matches!(m.role, MarkerRole::Close { .. }))
    {
        return;
    }
    let mut gone: Vec<usize> = Vec::new();
    for (o, c) in wrapper_pairs(markers) {
        let (a, b) = (markers[o].at, markers[c].at);
        let covered = s <= a && b <= e;
        let drop = if a == b {
            s < a && b < e
        } else {
            covered && (s < a || b < e || goes_with_its_text(&markers[o].xml))
        };
        if drop {
            gone.extend([o, c]);
        }
    }
    crate::sort::natural(&mut gone);
    for i in gone.into_iter().rev() {
        markers.remove(i);
    }
}

impl SourceMarkup {
    /// Issue #862 — bytes `[s, e)`, the content of the control whose
    /// opener is marker `opener`, were replaced by `len` bytes. The opener
    /// and everything in front of it stay, the closer and everything
    /// behind it follow; controls inside the old content go with it.
    /// `None`: the control is around the paragraph, nothing here is its.
    pub(crate) fn note_fill(
        slot: &mut Option<Box<Self>>,
        old_len: u32,
        s: u32,
        e: u32,
        len: u32,
        opener: Option<usize>,
    ) {
        /* The runs follow the general rule; the markers have their own. */
        let Some(m) = slot.as_deref_mut() else {
            return;
        };
        let valid = m.text_len == old_len;
        let mut markers = std::mem::take(&mut m.markers);
        Self::note_replace(slot, old_len, s, e, len);
        if !valid {
            if let Some(m) = slot.as_deref_mut() {
                m.markers = markers;
            }
            return;
        }
        let closer = opener.and_then(|o| {
            pairs(&markers)
                .into_iter()
                .find(|&(a, _)| a == o)
                .map(|(_, c)| c)
        });
        let mut index = 0;
        markers.retain_mut(|mk| {
            let i = index;
            index += 1;
            if opener.is_some_and(|o| i <= o) {
                return true;
            }
            let inside = closer.is_none_or(|c| i < c) && mk.at >= s && mk.at <= e;
            if inside {
                if !mk.role.is_verbatim() {
                    return false;
                }
                mk.at = if mk.at == s { s } else { s + len };
            } else if mk.at >= e {
                mk.at = mk.at - (e - s) + len;
            }
            true
        });
        if let Some(m) = slot.as_deref_mut() {
            m.markers = markers;
        }
    }
}

/* ===========================================================
Text that takes the place of a control's text (issue #1120).
=========================================================== */

/// The marker id of the innermost run-level control of `p` whose text the
/// bytes `[s, e)` begin and which goes on taking text.
fn begun_control(p: &Paragraph, s: u32, e: u32) -> Option<u32> {
    let mut found = Vec::new();
    run_controls(p, &[], &mut found);
    let begun = found.iter().rev().find(|f| {
        f.start.offset == s
            && s < e
            && e <= f.end.offset
            && ContentControl::parse(f.xml).is_some_and(|c| c.continues_at_end())
    })?;
    let ControlSite::Run { marker, .. } = begun.site else {
        return None;
    };
    match p.source_markup.as_deref()?.markers.get(marker)?.role {
        MarkerRole::Open { id, .. } => Some(id),
        _ => None,
    }
}

impl SourceMarkup {
    /// The `len` bytes at `at`, put in right in front of the control `id`,
    /// are its text: its opener, and what stands in front of that, goes back
    /// to `at`, and they are its first run's.
    fn take_into_control(&mut self, id: u32, at: u32, len: u32) {
        let end = at + len;
        let opens = |m: &SourceMarker| matches!(m.role, MarkerRole::Open { id: i, .. } if i == id);
        let Some(o) = self.markers.iter().position(|m| m.at == end && opens(m)) else {
            return;
        };
        for m in &mut self.markers[..=o] {
            m.at = m.at.min(at);
        }
        let front = self.runs.iter().position(|r| r.end == end);
        let own = self.runs.iter().position(|r| r.start == end);
        if let (Some(front), Some(own)) = (front, own) {
            self.runs[front].end = at;
            self.runs[own].start = at;
        }
    }
}

impl DocumentTree {
    /// The control whose text `[start, end)` begins ([`begun_control`]).
    fn control_begun_by(&self, start: &LogicalPos, end: &LogicalPos) -> Option<u32> {
        let p = self.paragraph_at_path(&start.path)?;
        let one = start.path == end.path;
        one.then(|| begun_control(p, start.offset, end.offset))?
    }

    /// `base`, where several paragraphs go in at `at` in the place of
    /// `[start, end)` of this document. Where that was how a control's text
    /// begins, the first of them is its text, as one line is
    /// ([`Self::text_in_its_control`]; issue #1296).
    pub fn with_room_in_its_control(
        &self,
        base: Self,
        (start, end): (&LogicalPos, &LogicalPos),
        at: &LogicalPos,
    ) -> Self {
        let Some(id) = self.control_begun_by(start, end) else {
            return base;
        };
        let mut out = base;
        let _ = crate::mutate_paragraph_in_top(&mut out.blocks, &at.path, |p| {
            p.begin_with_a_piece(id, at.offset);
        });
        out
    }

    /// `after`, this document with `len` bytes put in at `at` in the place of
    /// `[start, end)`. Where that was how a control's text begins, the text is
    /// the control's: put in at its opener it stands in front of the control
    /// (the travel rule of issue #245). Every command that puts text in the
    /// place of text asks here, in review mode too, where the old text stays.
    pub fn text_in_its_control(
        &self,
        after: Self,
        (start, end): (&LogicalPos, &LogicalPos),
        at: &LogicalPos,
        len: u32,
    ) -> Self {
        let Some(id) = self.control_begun_by(start, end).filter(|_| len > 0) else {
            return after;
        };
        let mut out = after;
        let _ = crate::mutate_paragraph_in_top(&mut out.blocks, &at.path, |p| {
            if let Some(m) = p.source_markup.as_deref_mut() {
                m.take_into_control(id, at.offset, len);
            }
        });
        out
    }

    /// The controls that show nothing at all although their kind has a prompt
    /// for that.
    pub fn controls_without_prompt(&self) -> Vec<PlacedControl> {
        let mut out = self.content_controls();
        out.retain(|c| c.is_empty() && !c.control.placeholder && c.control.has_placeholder());
        out
    }
}

#[cfg(test)]
#[path = "content_control_tests.rs"]
mod tests;
