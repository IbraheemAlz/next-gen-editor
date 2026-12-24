//! Issue #896 - what a picture, a shape or a chart says about itself: its
//! name, its alternative text and whether it is marked as decorative.
//!
//! The object's own markup is the only copy: the attributes of its
//! `<wp:docPr>` with the decorative mark among its extensions
//! ([MS-ODRAWXML], schema `drawing/2017/decorative`), or the `alt` of a VML
//! shape. An edit rewrites that and no other byte, in every branch of an
//! `mc:AlternateContent`, since each of them describes the same object; the
//! copy Word keeps in a picture's `<pic:cNvPr>` goes along where there is one.
//!
//! A floating object holds its `<wp:docPr>` twice, in
//! [`FloatAnchor::doc_pr_xml`](crate::FloatAnchor::doc_pr_xml) and inside
//! [`InlineObject::source_xml`]. Both are kept the same, so a save goes on
//! recognising the source bytes as the object's own. A picture made in the
//! editor has no markup; standing in the line of text its `source_xml` then
//! is the `<wp:docPr>` alone, which the writer puts into the drawing it makes
//! ([`InlineObject::doc_pr_xml`]).
//!
//! Issue #894 - the object's own link stands there too, `<a:hlinkClick r:id>`
//! in the `<wp:docPr>` with a copy in the `<pic:cNvPr>`; the VML of a fallback
//! says the address itself, in `href`. The address is a row of the part's
//! relationships, so the paragraph holds it like that of any other link
//! ([`Hyperlink::in_drawing`](crate::Hyperlink::in_drawing)): taking the link
//! away takes the elements away, and a save writes the id of the row that has
//! the address ([`with_link_row`]).

use std::borrow::Cow;
use std::ops::Range;

use crate::content_control::{Head, attr_range, decode, encode, find, tag_end};
use crate::{
    BlockPath, DocumentTree, Hyperlink, InlineKind, InlineObject, SourceAttr, TextBoxStory,
};

/// The `<wp:docPr>` of a picture that says nothing about itself.
const STOCK_DOC_PR: &str = "<wp:docPr id=\"1\" name=\"Picture\"/>";
/// The same of a text box.
const STOCK_BOX_DOC_PR: &str = "<wp:docPr id=\"1\" name=\"Text Box\"/>";

/// The namespace an `a:` element is written in where the object's own markup
/// does not tell (a Strict document spells it differently).
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_DECORATIVE: &str = "http://schemas.microsoft.com/office/drawing/2017/decorative";
/// The extension the decorative mark travels in.
const DECORATIVE_EXT: &str = "{C183D7F6-B498-43B3-948B-1728B52AA6E4}";

/// What somebody who cannot see an object is told about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AltText {
    /// The description, its line breaks as `\n`; empty when there is none.
    pub text: String,
    /// Marked as decorative: a screen reader passes it over. `None` where the
    /// markup has no room for the mark (VML).
    pub decorative: Option<bool>,
}

/// The element `<wp:docPr …>` in `xml`: the first one, for an object's own
/// stands in front of everything it draws.
fn doc_pr(xml: &[u8]) -> Option<&[u8]> {
    const OPEN: &[u8] = b"<wp:docPr";
    let mut from = 0;
    while let Some(start) = find(xml, from, OPEN) {
        from = start + OPEN.len();
        if !matches!(
            xml.get(from),
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')
        ) {
            continue;
        }
        let tag = tag_end(xml, start)?;
        if xml[..tag].ends_with(b"/>") {
            return Some(&xml[start..tag]);
        }
        const CLOSE: &[u8] = b"</wp:docPr>";
        let end = find(xml, tag, CLOSE).map_or(xml.len(), |at| at + CLOSE.len());
        return Some(&xml[start..end]);
    }
    None
}

/// The VML elements that are shapes (`<v:shapetype>` is a pattern for them).
fn is_vml_shape(local: &[u8]) -> bool {
    matches!(
        local,
        b"shape"
            | b"rect"
            | b"roundrect"
            | b"oval"
            | b"line"
            | b"polyline"
            | b"arc"
            | b"curve"
            | b"image"
            | b"group"
    )
}

/// The start tag of the first VML shape in `xml`.
fn vml_shape(xml: &[u8]) -> Option<Range<usize>> {
    let mut from = 0;
    while let Some(start) = find(xml, from, b"<v:") {
        from = start + 3;
        let end = tag_end(xml, start)?;
        let name = xml[from..end]
            .split(|c| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        if is_vml_shape(name) {
            return Some(start..end);
        }
    }
    None
}

/// Whether a drawing's `val` says yes.
fn is_on(head: &Head<'_>, mark: usize) -> bool {
    matches!(head.val(mark).as_deref(), Some("1" | "true"))
}

/// The decorative mark inside element `of`.
fn decorative_mark(head: &Head<'_>, of: usize) -> Option<usize> {
    let end = head.nodes[of].end;
    (of + 1..head.nodes.len())
        .take_while(|&i| head.nodes[i].tag.start < end)
        .find(|&i| head.name(i) == b"decorative")
}

/// `name`, `alt text` (blank ones are none) as a label shows them.
fn label(name: Option<String>, text: Option<String>) -> (Option<String>, Option<String>) {
    let shown = |v: Option<String>| {
        v.map(|v| v.trim().to_string())
            .filter(|v: &String| !v.is_empty())
    };
    (shown(name), shown(text))
}

/// The typed text as a description holds it: one kind of line break, no
/// character that XML cannot carry, nothing but blanks is no text.
fn cleaned(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\u{B}' | '\u{C}' | '\u{E}' | '\u{2028}' | '\u{2029}' => out.push('\n'),
            crate::text_input::OBJECT_SENTINEL => {}
            c if crate::text_input::is_xml_char(c) => out.push(c),
            _ => {}
        }
    }
    if out.trim().is_empty() {
        out.clear();
    }
    out
}

/// `text` as an attribute value that keeps its line breaks: a bare one reads
/// back as a space.
fn value(text: &str) -> String {
    encode(text)
        .replace('\t', "&#x9;")
        .replace('\r', "&#xD;")
        .replace('\n', "&#xA;")
}

/// Where an object speaks of itself.
enum Own {
    /// Its `<wp:docPr>`.
    DocPr(usize),
    /// The place of the `<wp:docPr>` a drawing should have and lacks.
    Missing(usize),
    /// The copy in `<pic:cNvPr>`.
    Copy(usize),
    /// A VML shape.
    Vml(usize),
}

/// Every element of `head` that speaks of the object itself, not of one
/// inside its text or its group.
fn own(head: &Head<'_>) -> Vec<Own> {
    let up = |i: usize| head.nodes[i].parent;
    let named =
        |i: Option<usize>, names: &[&[u8]]| i.filter(|&i| names.iter().any(|n| *n == head.name(i)));
    /* Only a choice of branches or an embedded object's frame around it: the
    object's outermost element. */
    let outermost = |i: usize| {
        let mut at = up(i);
        while let Some(p) = at {
            let around: [&[u8]; 4] = [b"AlternateContent", b"Choice", b"Fallback", b"object"];
            if named(at, &around).is_none() {
                return false;
            }
            at = up(p);
        }
        true
    };
    /* `<wp:inline>` / `<wp:anchor>` of the object itself. */
    let placement = |i: Option<usize>| {
        named(i, &[b"inline", b"anchor"])
            .filter(|&p| named(up(p), &[b"drawing"]).is_some_and(outermost))
    };
    let mut out = Vec::new();
    /* The placement element or `<w:pict>` that has been answered for. */
    let mut done = None;
    for i in 0..head.nodes.len() {
        match head.name(i) {
            b"docPr" if up(i).is_none() => out.push(Own::DocPr(i)),
            b"docPr" => {
                if let Some(p) = placement(up(i)).filter(|&p| done != Some(p)) {
                    done = Some(p);
                    out.push(Own::DocPr(i));
                }
            }
            b"cNvGraphicFramePr" | b"graphic" => {
                if let Some(p) = placement(up(i)).filter(|&p| done != Some(p)) {
                    done = Some(p);
                    out.push(Own::Missing(head.nodes[i].tag.start));
                }
            }
            b"cNvPr" => {
                let chain: [&[u8]; 4] = [b"nvPicPr", b"pic", b"graphicData", b"graphic"];
                let mut at = Some(i);
                for name in chain {
                    at = at.and_then(up).filter(|&p| head.name(p) == name);
                }
                if at.is_some_and(|g| placement(up(g)).is_some()) {
                    out.push(Own::Copy(i));
                }
            }
            n if is_vml_shape(n) && head.prefix(i) == b"v:" => {
                if let Some(p) = named(up(i), &[b"pict", b"object"])
                    && done != Some(p)
                    && outermost(p)
                {
                    done = Some(p);
                    out.push(Own::Vml(i));
                }
            }
            _ => {}
        }
    }
    out
}

/// The replacements one edit makes in an object's bytes.
struct Edits<'a> {
    xml: &'a [u8],
    head: Head<'a>,
    list: Vec<(Range<usize>, String)>,
}

impl<'a> Edits<'a> {
    fn of(xml: &'a [u8]) -> Self {
        Self {
            xml,
            head: Head::of_field(xml),
            list: Vec::new(),
        }
    }

    fn set(&mut self, at: Range<usize>, with: impl Into<String>) {
        self.list.push((at, with.into()));
    }

    /// Where the start tag of element `i` ends, in front of its `>` / `/>`.
    fn tag_close(&self, i: usize) -> usize {
        let n = &self.head.nodes[i];
        n.tag.end - if n.empty { 2 } else { 1 }
    }

    /// The unprefixed attribute `name` of element `i`; `None` takes it away.
    /// A new one stands behind the attribute `after`.
    fn attr(&mut self, i: usize, name: &str, new: Option<&str>, after: &str) {
        let tag = self.head.nodes[i].tag.clone();
        match (attr_range(self.xml, &tag, name.as_bytes()), new) {
            (Some(at), Some(new)) => self.set(at, new),
            (Some(at), None) => {
                let start = (tag.start..at.start)
                    .rev()
                    .find(|&k| self.xml[k].is_ascii_whitespace())
                    .unwrap_or(at.start);
                self.set(start..at.end + 1, "");
            }
            (None, Some(new)) => {
                let at = attr_range(self.xml, &tag, after.as_bytes())
                    .map_or_else(|| self.tag_close(i), |r| r.end + 1);
                self.set(at..at, format!(" {name}=\"{new}\""));
            }
            (None, None) => {}
        }
    }

    /// `child` as the first child of element `i`.
    fn prepend(&mut self, i: usize, child: &str) {
        let n = &self.head.nodes[i];
        if n.empty {
            self.append(i, child);
        } else {
            let at = n.tag.end;
            self.set(at..at, child);
        }
    }

    /// `child` as the last child of element `i`.
    fn append(&mut self, i: usize, child: &str) {
        let n = &self.head.nodes[i];
        if n.empty {
            let name = String::from_utf8_lossy(&self.xml[n.tag.start + 1..n.name.end]);
            let all = format!(">{child}</{name}>");
            let at = self.tag_close(i)..n.tag.end;
            self.set(at, all);
        } else if let Some(at) = self.xml[n.tag.end..n.end]
            .windows(2)
            .rposition(|w| w == b"</")
        {
            let at = n.tag.end + at;
            self.set(at..at, child);
        }
    }

    /// Where byte `at` of the old markup stands in the new one; it lies in no
    /// replaced range.
    fn moved(&self, at: usize) -> usize {
        self.list
            .iter()
            .filter(|(r, _)| r.end <= at)
            .fold(at, |at, (r, new)| at + new.len() - r.len())
    }

    fn apply(mut self) -> Vec<u8> {
        crate::sort::by_key(&mut self.list, |(at, _)| (at.start, at.end));
        let mut out = Vec::with_capacity(self.xml.len() + 256);
        let mut done = 0;
        for (at, new) in &self.list {
            if at.start < done {
                continue;
            }
            out.extend_from_slice(&self.xml[done..at.start]);
            out.extend_from_slice(new.as_bytes());
            done = at.end;
        }
        out.extend_from_slice(&self.xml[done..]);
        out
    }
}

/// The description and the mark one edit writes.
struct Describe<'a> {
    text: &'a str,
    decorative: bool,
    /// The namespace of `a:` in this object.
    ns_a: &'a str,
}

impl Describe<'_> {
    /// `xml` (an object's markup, or a `<wp:docPr>` alone) saying this.
    fn write(&self, xml: &[u8]) -> Vec<u8> {
        self.edits(xml).apply()
    }

    /// The text box `story` saying this: its container's bytes, and where the
    /// text stands in them.
    fn write_box(&self, story: &mut TextBoxStory) {
        let Some(xml) = story.source_xml.take() else {
            return;
        };
        let edits = self.edits(xml.as_bytes());
        for (start, end) in &mut story.story_ranges {
            *start = edits.moved(*start as usize) as u32;
            *end = edits.moved(*end as usize) as u32;
        }
        story.source_xml = String::from_utf8(edits.apply()).ok();
    }

    fn edits<'x>(&self, xml: &'x [u8]) -> Edits<'x> {
        let mut edits = Edits::of(xml);
        let text = value(self.text);
        let text = (!text.is_empty()).then_some(text.as_str());
        for own in own(&edits.head) {
            match own {
                Own::DocPr(i) => {
                    edits.attr(i, "descr", text, "name");
                    self.mark(&mut edits, i, true);
                }
                /* It says no more than it said, only not something else. */
                Own::Copy(i) => {
                    let tag = edits.head.nodes[i].tag.clone();
                    if attr_range(xml, &tag, b"descr").is_some() {
                        edits.attr(i, "descr", text, "name");
                    }
                    self.mark(&mut edits, i, false);
                }
                Own::Missing(at) => {
                    let made = self.write(STOCK_DOC_PR.as_bytes());
                    edits.set(at..at, String::from_utf8_lossy(&made));
                }
                Own::Vml(i) => edits.attr(i, "alt", text, "id"),
            }
        }
        edits
    }

    /// The decorative mark of element `i`, made where there is none only when
    /// `may_add` and there is something to mark.
    fn mark(&self, edits: &mut Edits<'_>, i: usize, may_add: bool) {
        if let Some(mark) = decorative_mark(&edits.head, i) {
            edits.attr(
                mark,
                "val",
                Some(if self.decorative { "1" } else { "0" }),
                "",
            );
            return;
        }
        if !self.decorative || !may_add {
            return;
        }
        let ext = |p: &str| {
            format!(
                "<{p}ext uri=\"{DECORATIVE_EXT}\"><adec:decorative \
                 xmlns:adec=\"{NS_DECORATIVE}\" val=\"1\"/></{p}ext>"
            )
        };
        match edits.head.child(i, b"extLst") {
            Some(list) => {
                let prefix = String::from_utf8_lossy(edits.head.prefix(list)).into_owned();
                edits.append(list, &ext(&prefix));
            }
            None => {
                let list = format!(
                    "<a:extLst xmlns:a=\"{}\">{}</a:extLst>",
                    self.ns_a,
                    ext("a:")
                );
                edits.append(i, &list);
            }
        }
    }
}

/// What becomes of an object's own link.
#[derive(Clone, Copy)]
enum OwnLink<'a> {
    Gone,
    /// It is the link to `address`, which the relationship `row` holds.
    To {
        row: &'a str,
        address: &'a str,
    },
}

impl OwnLink<'_> {
    /// `xml` (an object's markup, or a `<wp:docPr>` alone) with this link in
    /// every place where the object speaks of itself.
    fn write(self, xml: &[u8]) -> Vec<u8> {
        let mut edits = Edits::of(xml);
        for own in own(&edits.head) {
            match own {
                Own::DocPr(i) => self.element(&mut edits, i, true),
                Own::Copy(i) => self.element(&mut edits, i, false),
                /* An address, not the name of a row. */
                Own::Vml(i) => {
                    let tag = edits.head.nodes[i].tag.clone();
                    if attr_range(xml, &tag, b"href").is_some() {
                        let new = match self {
                            Self::Gone => None,
                            Self::To { address, .. } => Some(value(address)),
                        };
                        edits.attr(i, "href", new.as_deref(), "");
                    }
                }
                Own::Missing(_) => {}
            }
        }
        edits.apply()
    }

    /// The `<a:hlinkClick>` of element `i`, made where there is none only when
    /// `may_add`.
    fn element(self, edits: &mut Edits<'_>, i: usize, may_add: bool) {
        let old: Vec<usize> = edits
            .head
            .children(i)
            .filter(|&c| edits.head.name(c) == b"hlinkClick")
            .collect();
        let Self::To { row, .. } = self else {
            for c in old {
                let node = &edits.head.nodes[c];
                let all = node.tag.start..node.end;
                edits.set(all, "");
            }
            return;
        };
        let row = value(row);
        if let Some(&c) = old.first() {
            let tag = edits.head.nodes[c].tag.clone();
            match attr_range(edits.xml, &tag, b"id") {
                Some(at) => edits.set(at, row),
                None => {
                    let at = edits.tag_close(c);
                    edits.set(at..at, format!(" r:id=\"{row}\""));
                }
            }
        } else if may_add {
            let ns = ns_a(edits.xml);
            let ns = ns.as_deref().unwrap_or(NS_A);
            /* CT_NonVisualDrawingProps: the link in front of all else. */
            edits.prepend(
                i,
                &format!("<a:hlinkClick xmlns:a=\"{ns}\" r:id=\"{row}\"/>"),
            );
        }
    }
}

/// `xml` - an object's markup, or a `<wp:docPr>` alone - with the object's own
/// link in the relationship `row`, which leads to `address`. `None`: it names
/// that row already, or it has no place for a link.
pub fn with_link_row(xml: &str, row: &str, address: &str) -> Option<String> {
    let head = Head::of_field(xml.as_bytes());
    let named = own(&head).into_iter().any(|own| {
        let Own::DocPr(i) = own else { return false };
        let link = head.child(i, b"hlinkClick");
        link.and_then(|c| head.attr(c, b"id")).as_deref() == Some(row)
    });
    if named {
        return None;
    }
    let new = OwnLink::To { row, address }.write(xml.as_bytes());
    (new != xml.as_bytes()).then(|| String::from_utf8_lossy(&new).into_owned())
}

/// The namespace the bytes bind to `a:`.
fn ns_a(xml: &[u8]) -> Option<String> {
    let start = find(xml, 0, b"xmlns:a=")? + 8;
    let quote = *xml.get(start)?;
    let end = find(xml, start + 1, &[quote])?;
    Some(decode(&xml[start + 1..end]))
}

impl InlineObject {
    /// Issue #165 - the accessible `(name, description)` of a text box: its
    /// `<wp:docPr name descr>`, or the `alt` of its VML shape as the
    /// description. Blank values are `None`; `None` for anything but a text
    /// box.
    pub fn text_box_label(&self) -> Option<(Option<String>, Option<String>)> {
        matches!(self.kind, InlineKind::TextBox { .. }).then(|| self.label_in(self.markup()))
    }

    /// Issue #215 - the accessible `(name, description)` of a picture, a
    /// shape or a chart, as [`Self::text_box_label`] has it; `None` for
    /// anything else.
    pub fn image_label(&self) -> Option<(Option<String>, Option<String>)> {
        matches!(self.kind, InlineKind::Image { .. }).then(|| self.label_in(self.markup()))
    }

    /// The object's own markup; a text box keeps it beside its text, one made
    /// in the editor has a `<wp:docPr>` at most, like a picture.
    pub(crate) fn markup(&self) -> Option<&[u8]> {
        let boxed = match &self.kind {
            InlineKind::TextBox { story, .. } => story.source_xml.as_deref(),
            _ => None,
        };
        boxed.map(str::as_bytes).or(self.source_xml.as_deref())
    }

    fn stock_doc_pr(&self) -> &'static str {
        match self.kind {
            InlineKind::TextBox { .. } => STOCK_BOX_DOC_PR,
            _ => STOCK_DOC_PR,
        }
    }

    fn label_in(&self, source: Option<&[u8]>) -> (Option<String>, Option<String>) {
        match self.own_doc_pr(source) {
            Some(xml) => {
                let head = Head::of_field(xml);
                label(head.attr(0, b"name"), head.attr(0, b"descr"))
            }
            None => label(None, source.and_then(vml_alt)),
        }
    }

    /// Issue #1305 - its number among the drawings (`<wp:docPr id>`).
    pub(crate) fn drawing_id(&self) -> Option<u32> {
        let head = Head::of_field(self.own_doc_pr(self.markup())?);
        head.attr(0, b"id")?.trim().parse().ok()
    }

    /// The anchor's `<wp:docPr>`, else the one in `source`.
    fn own_doc_pr<'a>(&'a self, source: Option<&'a [u8]>) -> Option<&'a [u8]> {
        self.anchor
            .as_deref()
            .and_then(|a| a.doc_pr_xml.as_deref())
            .and_then(|x| doc_pr(x.as_bytes()))
            .or_else(|| source.and_then(doc_pr))
    }

    /// The alternative text of a picture, a shape, a chart or a text box;
    /// `None` for anything else.
    pub fn alt_text(&self) -> Option<AltText> {
        if !matches!(
            self.kind,
            InlineKind::Image { .. } | InlineKind::TextBox { .. }
        ) {
            return None;
        }
        let source = self.markup();
        let (text, decorative) = match self.own_doc_pr(source) {
            Some(xml) => {
                let head = Head::of_field(xml);
                let on = decorative_mark(&head, 0).is_some_and(|m| is_on(&head, m));
                (head.attr(0, b"descr"), Some(on))
            }
            None => (
                source.and_then(vml_alt),
                /* A drawing without the element can be given one. */
                source
                    .is_none_or(|x| find(x, 0, b"<w:drawing").is_some())
                    .then_some(false),
            ),
        };
        Some(AltText {
            text: cleaned(&text.unwrap_or_default()),
            decorative,
        })
    }

    /// Issue #894 - the link of a picture, a shape or a chart itself, as its
    /// `<wp:docPr>` has it: over the object, with what Word shows there
    /// (`tooltip`). Its target is the id of the relationship that holds the
    /// address, for the reader to look up. `None` when it has none or is
    /// anything else.
    pub fn own_link(&self) -> Option<Hyperlink> {
        if !matches!(self.kind, InlineKind::Image { .. }) {
            return None;
        }
        let xml = self.own_doc_pr(self.source_xml.as_deref())?;
        let head = Head::of_field(xml);
        let link = head.child(0, b"hlinkClick")?;
        let row = head.attr(link, b"id").filter(|id| !id.is_empty())?;
        let spelled = |name: &str, local: &[u8]| {
            let at = attr_range(xml, &head.nodes[link].tag, local)?;
            Some(SourceAttr {
                name: name.into(),
                value: String::from_utf8_lossy(&xml[at]).into_owned(),
                ..Default::default()
            })
        };
        Some(Hyperlink {
            start: self.at,
            end: self.at + crate::text_input::OBJECT_SENTINEL.len_utf8() as u32,
            target: row,
            attrs: [spelled("r:id", b"id"), spelled("tooltip", b"tooltip")]
                .into_iter()
                .flatten()
                .collect(),
            in_drawing: true,
        })
    }

    /// The object leads nowhere of itself any more; every other byte stays.
    pub(crate) fn drop_own_link(&mut self) {
        if !matches!(self.kind, InlineKind::Image { .. }) {
            return;
        }
        if let Some(xml) = &mut self.source_xml {
            *xml = OwnLink::Gone.write(xml);
        }
        if let Some(xml) = self.anchor.as_mut().and_then(|a| a.doc_pr_xml.as_mut()) {
            let gone = OwnLink::Gone.write(xml.as_bytes());
            *xml = String::from_utf8_lossy(&gone).into_owned();
        }
    }

    /// Whether the object is marked as decorative.
    pub fn is_decorative(&self) -> bool {
        self.alt_text().is_some_and(|a| a.decorative == Some(true))
    }

    /// Give a picture, a shape, a chart or a text box this description and
    /// mark; answers whether that changed it. The mark is left out where the
    /// markup has no room for it ([`AltText::decorative`]).
    pub fn set_alt_text(&mut self, text: &str, decorative: bool) -> bool {
        let Some(now) = self.alt_text() else {
            return false;
        };
        let next = AltText {
            text: cleaned(text),
            decorative: now.decorative.map(|_| decorative),
        };
        if now == next {
            return false;
        }
        let was = self.clone();
        self.write_alt_text(&next);
        if self.alt_text().as_ref() == Some(&next) {
            return true;
        }
        /* Markup with no place for it. */
        *self = was;
        false
    }

    fn write_alt_text(&mut self, next: &AltText) {
        let ns = self.markup().and_then(ns_a);
        let says = Describe {
            text: &next.text,
            decorative: next.decorative == Some(true),
            ns_a: ns.as_deref().unwrap_or(NS_A),
        };
        match &mut self.kind {
            InlineKind::TextBox { story, .. } if story.source_xml.is_some() => {
                says.write_box(story);
            }
            _ => {
                if let Some(xml) = &mut self.source_xml {
                    *xml = says.write(xml);
                }
            }
        }
        let stock = self.stock_doc_pr().as_bytes();
        let marked_up = self.markup().is_some();
        let source = self.markup().and_then(doc_pr).map(<[u8]>::to_vec);
        let Some(anchor) = self.anchor.as_deref_mut() else {
            if !marked_up {
                self.source_xml = Some(says.write(stock));
            }
            return;
        };
        let copy = match &anchor.doc_pr_xml {
            Some(xml) => Some(says.write(xml.as_bytes())),
            None if marked_up => source,
            None => Some(says.write(stock)),
        };
        anchor.doc_pr_xml = copy.map(|x| String::from_utf8_lossy(&x).into_owned());
    }

    /// The copy of its `<wp:docPr>` a floating object holds beside its markup
    /// ([`FloatAnchor::doc_pr_xml`](crate::FloatAnchor::doc_pr_xml)); `None`
    /// when it says nothing about itself.
    pub(crate) fn doc_pr_for_anchor(&self) -> Option<String> {
        let own = self.own_doc_pr(self.markup()).is_some();
        let says = own || self.alt_text().is_some_and(|a| !a.text.is_empty());
        says.then(|| self.doc_pr_xml().into_owned())
    }

    /// The `<wp:docPr>` of the drawing a writer makes for this object: its
    /// own one, else one that says what a VML shape said.
    pub fn doc_pr_xml(&self) -> Cow<'_, str> {
        if let Some(own) = self.own_doc_pr(self.markup()) {
            return String::from_utf8_lossy(own);
        }
        let stock = self.stock_doc_pr();
        let text = self.alt_text().map(|a| a.text).unwrap_or_default();
        if text.is_empty() {
            return Cow::Borrowed(stock);
        }
        let says = Describe {
            text: &text,
            decorative: false,
            ns_a: NS_A,
        };
        Cow::Owned(String::from_utf8_lossy(&says.write(stock.as_bytes())).into_owned())
    }
}

/// What the first VML shape of `xml` says of itself.
fn vml_alt(xml: &[u8]) -> Option<String> {
    let tag = vml_shape(xml)?;
    attr_range(xml, &tag, b"alt").map(|at| decode(&xml[at]))
}

impl DocumentTree {
    /// Issue #896 - describe the object anchored at `(path, at)`. `None` when
    /// it says that already, or nothing that can be described stands there:
    /// the paragraph keeps its source bytes and the caller pushes no undo step.
    pub fn try_set_alt_text_at(
        &self,
        path: &BlockPath,
        at: u32,
        text: &str,
        decorative: bool,
    ) -> Option<Self> {
        self.try_edit_picture_at(path, at, |io| io.set_alt_text(text, decorative))
    }
}

#[cfg(test)]
#[path = "object_props_tests.rs"]
mod tests;
