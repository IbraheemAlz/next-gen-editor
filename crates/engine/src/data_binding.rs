//! Issue #1190 — content controls whose value stands in a data part.
//!
//! The title on a cover page is `dc:title` of `docProps/core.xml`, a field
//! of a form an element of `customXml/itemN.xml`: `<w:dataBinding>`
//! (ECMA-376 Part 1 §17.5.2.6; `<w15:dataBinding>` for rich text, [MS-DOCX]
//! 2.5.4) names the part by its store id and the element by an XPath. **The
//! part wins**: "the contents of that element shall be used to replace the
//! current run content", so Word shows what the part says as it opens the
//! file, whatever the control holds. An edit of the words therefore has to
//! reach the part, or the control has to lose its binding.
//!
//! This module says which controls are bound ([`DocumentTree::
//! bound_controls`]), where to ([`BoundPlace`], the paths Word writes:
//! `/ns0:root[1]/ns0:child[1]`, `/…/@attribute`), what a value is on both
//! sides ([`BoundControl::stored`], [`Shown::of`]) and whether an edit
//! reached a bound control ([`DocumentTree::reaches_bound_controls`], asked
//! for every edit: it compares pointers and looks into the changed blocks
//! only). What an edit did to the parts is [`BoundData`]: it lies in the
//! document's settings, so undo, a story's tree and a recovery carry it like
//! everything else.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::content_control::{
    ContentControl, ControlKind, Head, ListEntry, PlacedControl, StoredDate, find, parse_full_date,
};
use crate::nesting::for_each_paragraph_nested;
use crate::{
    Block, BodyFragment, BodyPassthrough, DocumentTree, InlineKind, Paragraph, PathStep,
    RevisionKind, StoryRef, TableRow, Vector,
};

/// One element on the way to a value.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundStep {
    pub namespace: String,
    pub name: String,
    /// Counted from 1 among the siblings of that name.
    pub index: u32,
}

/// Where a bound control's value stands.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundPlace {
    /// `w:storeItemID` in capitals: which part.
    pub store: String,
    /// From the root element down to the one that holds the value.
    pub steps: Vec<BoundStep>,
    /// The value is this attribute of it: namespace and name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute: Option<(String, String)>,
}

/// A value an edit gave a place.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BoundValue {
    pub place: BoundPlace,
    pub value: String,
}

/// What editing did to the data behind the controls, since the file was
/// opened.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct BoundData {
    /// The document has, or had, bound controls.
    pub any: bool,
    /// What the parts have to say now. A place that is not here says what
    /// the source package says.
    pub changed: Vec<BoundValue>,
    /// Controls that were edited and lost their binding, because the value
    /// behind it could not follow.
    pub dropped: u32,
}

impl BoundData {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The value an edit gave `place`.
    pub fn value(&self, place: &BoundPlace) -> Option<&str> {
        let mut found = self.changed.iter();
        found.find(|v| v.place == *place).map(|v| v.value.as_str())
    }

    pub fn set(&mut self, place: &BoundPlace, value: String) {
        match self.changed.iter_mut().find(|v| v.place == *place) {
            Some(v) => v.value = value,
            None => self.changed.push(BoundValue {
                place: place.clone(),
                value,
            }),
        }
    }
}

/// What a control's binding names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    Place(BoundPlace),
    /// The bytes of a binding this editor cannot follow: a rich text mapping,
    /// a path with conditions, one without a store.
    Other(Vec<u8>),
}

/// What a control says, compared to tell whether an edit changed it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControlSays {
    /// Its text without tracked deletions, one paragraph a line; empty
    /// while the placeholder shows.
    pub text: String,
    /// A check box's state.
    pub checked: bool,
    /// A date control's stored date.
    pub date: Option<(i32, u32, u32)>,
}

/// A bound control and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundControl {
    pub story: StoryRef,
    pub control: PlacedControl,
    pub binding: Binding,
    pub says: ControlSays,
}

/// What a control shows for a value of its part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// Its placeholder.
    Nothing,
    Text(String),
    Check(bool),
    /// An item of its list.
    Item(ListEntry),
    Day((i32, u32, u32)),
}

impl Shown {
    /// `None` for a value the control has no way to show (one that is not on
    /// its list, a date that is none): it stays as it is.
    pub fn of(control: &ContentControl, value: &str) -> Option<Self> {
        let item = |items: &[ListEntry]| {
            let found = items.iter().find(|i| i.value == value);
            found.cloned().map(Self::Item)
        };
        match &control.kind {
            ControlKind::CheckBox { .. } => {
                let value = value.trim();
                let on = value == "1" || value.eq_ignore_ascii_case("true");
                Some(Self::Check(on))
            }
            ControlKind::PlainText { .. }
            | ControlKind::DropDownList { .. }
            | ControlKind::ComboBox { .. }
            | ControlKind::Date(_)
                if value.is_empty() =>
            {
                Some(Self::Nothing)
            }
            ControlKind::PlainText { multi_line } => {
                let line_break = if *multi_line { "\u{2028}" } else { " " };
                Some(Self::Text(value.replace('\n', line_break)))
            }
            ControlKind::DropDownList { items } => item(items),
            ControlKind::ComboBox { items } => {
                Some(item(items).unwrap_or_else(|| Self::Text(value.to_owned())))
            }
            ControlKind::Date(spec) => match spec.stored_as {
                StoredDate::Text => Some(Self::Text(value.to_owned())),
                _ => parse_full_date(value.trim()).map(Self::Day),
            },
            _ => None,
        }
    }
}

impl BoundControl {
    /// What the part has to say for what the control says; `None` when no
    /// value says it: text in more than one paragraph, words in a control
    /// that stores a day.
    pub fn stored(&self) -> Option<String> {
        let control = &self.control.control;
        if let ControlKind::CheckBox { checked, .. } = control.kind {
            return Some(checked.to_string());
        }
        if !self.control.is_inline() {
            return None;
        }
        let text = || self.says.text.replace('\u{2028}', "\n");
        let item = |items: &[ListEntry]| {
            let found = items.iter().find(|i| i.display == self.says.text);
            found.map(|i| i.value.clone())
        };
        match &control.kind {
            _ if self.says.text.is_empty() => Some(String::new()),
            ControlKind::PlainText { .. } => Some(text()),
            ControlKind::DropDownList { items } => item(items),
            ControlKind::ComboBox { items } => Some(item(items).unwrap_or_else(text)),
            ControlKind::Date(spec) => match (spec.stored_as, self.says.date) {
                (StoredDate::Text, _) => Some(text()),
                (_, None) => None,
                (StoredDate::Date, Some((y, m, d))) => Some(format!("{y:04}-{m:02}-{d:02}")),
                (StoredDate::DateTime, Some((y, m, d))) => {
                    Some(format!("{y:04}-{m:02}-{d:02}T00:00:00"))
                }
            },
            _ => None,
        }
    }

    /// Whether the control shows `value` as it is. A day counts by itself:
    /// how it is written is the file's.
    pub fn shows(&self, value: &Shown) -> bool {
        let says = &self.says;
        match value {
            Shown::Nothing => says.text.is_empty(),
            Shown::Text(text) => says.text == *text,
            Shown::Item(item) => says.text == item.display,
            Shown::Check(on) => says.checked == *on,
            Shown::Day(day) => says.date == Some(*day) && !says.text.is_empty(),
        }
    }

    /// Whether `other` has its value in the same paragraph.
    pub fn is_beside(&self, other: &Self) -> bool {
        let (a, b) = (&self.control, &other.control);
        self.story == other.story && a.start.path == b.start.path
    }
}

const ELEMENT: &[u8] = b"dataBinding";

/// Whether an opener's bytes hold a data binding of any kind. Asked of every
/// changed block: a search, no parsing.
fn mentions(open_xml: &[u8]) -> bool {
    find(open_xml, 0, ELEMENT).is_some()
}

/// The elements of `head` that are its data bindings.
fn bindings(head: &Head<'_>) -> Vec<usize> {
    head.props().filter(|&i| head.name(i) == ELEMENT).collect()
}

/// The binding that is in force on the control `open_xml` opens. A rich text
/// control and a document part ignore a `<w:dataBinding>`; a repeating
/// section's and a group's own binding is about the controls inside.
fn binding_of(open_xml: &[u8], kind: &ControlKind) -> Option<Binding> {
    let head = Head::parse(open_xml)?;
    let found = bindings(&head);
    let at = |i: usize| -> Binding {
        let attr = |name: &[u8]| head.attr(i, name).unwrap_or_default();
        let (store, map) = (attr(b"storeItemID"), attr(b"prefixMappings"));
        match place(&store, &map, &attr(b"xpath")) {
            Some(place) if *kind != ControlKind::Picture => Binding::Place(place),
            _ => Binding::Other(open_xml[head.nodes[i].tag.clone()].to_vec()),
        }
    };
    match kind {
        ControlKind::RepeatingSection | ControlKind::RepeatingSectionItem | ControlKind::Group => {
            None
        }
        ControlKind::RichText | ControlKind::Other => {
            let i = found.into_iter().find(|&i| head.prefix(i) != b"w:")?;
            let tag = head.nodes[i].tag.clone();
            Some(Binding::Other(open_xml[tag].to_vec()))
        }
        _ => found.first().map(|&i| at(i)),
    }
}

/// The opener without its data bindings: the control keeps its words and is
/// filled in from nowhere.
pub fn without_binding(open_xml: &[u8]) -> Option<Vec<u8>> {
    let mut xml = open_xml.to_vec();
    loop {
        let head = Head::parse(&xml)?;
        let Some(&i) = bindings(&head).first() else {
            return Some(xml);
        };
        let whole: Range<usize> = head.nodes[i].tag.start..head.nodes[i].end;
        xml = head.splice(whole, b"");
    }
}

/// `xmlns:ns0='…' xmlns:ns1="…"` as `(prefix, namespace)`.
fn prefix_mappings(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("xmlns:") {
        rest = &rest[at + "xmlns:".len()..];
        let Some((prefix, tail)) = rest.split_once('=') else {
            break;
        };
        let tail = tail.trim_start();
        let Some(quote) = tail.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let Some((namespace, tail)) = tail[1..].split_once(quote) else {
            break;
        };
        out.push((prefix.trim(), namespace));
        rest = tail;
    }
    out
}

/// The place a binding names; `None` for a path that is not a plain way down
/// from the root, or without a store id.
fn place(store: &str, mappings: &str, xpath: &str) -> Option<BoundPlace> {
    let map = prefix_mappings(mappings);
    let named = |name: &str| -> Option<(String, String)> {
        let (namespace, local) = match name.split_once(':') {
            Some((prefix, local)) => {
                let (_, uri) = map.iter().find(|(p, _)| *p == prefix)?;
                (*uri, local)
            }
            None => ("", name),
        };
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
        (!local.is_empty() && local.chars().all(plain))
            .then(|| (namespace.to_owned(), local.to_owned()))
    };
    let store = store.trim().to_uppercase();
    let mut parts: Vec<&str> = xpath.trim().strip_prefix('/')?.split('/').collect();
    let attribute = match parts.last()?.strip_prefix('@') {
        Some(name) => {
            parts.pop();
            Some(named(name)?)
        }
        None => None,
    };
    let steps = parts.into_iter().map(|step| {
        let (name, index) = match step.strip_suffix(']') {
            Some(open) => {
                let (name, index) = open.split_once('[')?;
                (name, index.trim().parse().ok().filter(|&n| n > 0)?)
            }
            None => (step, 1),
        };
        let (namespace, name) = named(name.trim())?;
        Some(BoundStep {
            namespace,
            name,
            index,
        })
    });
    let steps = steps.collect::<Option<Vec<_>>>()?;
    (!store.is_empty() && !steps.is_empty()).then_some(BoundPlace {
        store,
        steps,
        attribute,
    })
}

fn envelope_mentions(bx: Option<&BodyPassthrough>) -> bool {
    bx.is_some_and(|bx| {
        let mut before = bx.before.iter();
        before.any(|f| matches!(f, BodyFragment::Open { open_xml, .. } if mentions(open_xml)))
    })
}

/// What stands around a row: a control may hold several.
fn around_row(row: &TableRow) -> Option<&BodyPassthrough> {
    row.source_markup.as_deref()?.body_xml.as_deref()
}

/// Whether one of the envelopes `around`, in document order, opens a bound
/// control that is still open behind the last of them.
fn still_open<'a>(around: impl Iterator<Item = &'a BodyPassthrough>) -> bool {
    let mut open: Vec<u32> = Vec::new();
    for bx in around {
        for f in &bx.before {
            if let BodyFragment::Open { id, open_xml, .. } = f
                && mentions(open_xml)
            {
                open.push(*id);
            }
        }
        for f in &bx.after {
            if let BodyFragment::Close { id } = f {
                open.retain(|o| o != id);
            }
        }
    }
    !open.is_empty()
}

/// Whether a bound control opens in `blocks`: around one of them, in a row, a
/// cell, a line, or in a text box.
fn holds_binding<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> bool {
    opens_binding(blocks.into_iter().collect())
}

/// [`holds_binding`] of rows of a table.
fn rows_hold_binding<'a>(rows: impl IntoIterator<Item = &'a TableRow>) -> bool {
    let mut work = Vec::new();
    let mut rows = rows.into_iter();
    rows.any(|row| row_opens_binding(row, &mut work)) || opens_binding(work)
}

/// Whether a bound control opens around `row` or one of its cells. What the
/// cells hold is left to `work`.
fn row_opens_binding<'a>(row: &'a TableRow, work: &mut Vec<&'a Block>) -> bool {
    let mut cells = row.cells.iter();
    envelope_mentions(around_row(row))
        || cells.any(|cell| {
            work.extend(&cell.blocks);
            let around = cell.source_markup.as_deref();
            envelope_mentions(around.and_then(|m| m.body_xml.as_deref()))
        })
}

fn opens_binding(mut work: Vec<&Block>) -> bool {
    while let Some(block) = work.pop() {
        if envelope_mentions(block.body_xml()) {
            return true;
        }
        match block {
            Block::Paragraph(p) => {
                let markers = p.source_markup.iter().flat_map(|m| &m.markers);
                if markers.into_iter().any(|mk| mentions(&mk.xml)) {
                    return true;
                }
                for io in &p.inline_objects {
                    if let InlineKind::TextBox { story, .. } = &io.kind {
                        work.extend(&story.body);
                    }
                }
            }
            Block::Table(t) => {
                if t.rows.iter().any(|row| row_opens_binding(row, &mut work)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Whether a bound control stands in what an edit made of the body `was`, or
/// around it, which is asked where the document has `any`. Of a table the rows
/// that changed are read: a key in a long one costs its own row (issue #1071).
fn edit_reaches_binding(was: &Vector<Block>, now: &Vector<Block>, any: bool) -> bool {
    let (new, old) = now.changed_since(was);
    let in_front = now.iter().take(new.start).filter_map(Block::body_xml);
    if any && still_open(in_front) {
        return true;
    }
    let of_one = (new.len(), old.len()) == (1, 1);
    let (Some(a @ Block::Table(is)), Some(b @ Block::Table(had)), true) =
        (now.get(new.start), was.get(old.start), of_one)
    else {
        return holds_binding(now.range(new).chain(was.range(old)));
    };
    let (new, old) = is.rows.changed_since(&had.rows);
    let in_front = is.rows.iter().take(new.start).filter_map(around_row);
    [a, b].iter().any(|t| envelope_mentions(t.body_xml()))
        || any && still_open(in_front)
        || rows_hold_binding(is.rows.range(new).chain(had.rows.range(old)))
}

/// `[lo, hi)` of `p` without its tracked deletions, an object as nothing.
fn live_text(p: &Paragraph, lo: u32, hi: u32, out: &mut String) {
    let gone = |at: u32| {
        let mut revisions = p.revisions.iter();
        revisions.any(|r| {
            matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom)
                && r.start <= at
                && at < r.end
        })
    };
    let (lo, hi) = (p.snap_offset(lo), p.snap_offset(hi));
    let Some(text) = p.text.get(lo as usize..hi as usize) else {
        return;
    };
    let live = |&(at, c): &(usize, char)| c != '\u{FFFC}' && !gone(lo + at as u32);
    out.extend(text.char_indices().filter(live).map(|(_, c)| c));
}

/// What `c`, a control of the story `blocks`, says.
fn says(blocks: &[&Block], c: &PlacedControl) -> ControlSays {
    let (checked, date) = match c.control.kind {
        ControlKind::CheckBox { checked, .. } => (checked, None),
        ControlKind::Date(ref d) => (false, d.full_date),
        _ => (false, None),
    };
    let mut text = String::new();
    let first = c.start.path.steps.first();
    let last = c.end.path.steps.first();
    if let (false, Some(&PathStep::Block(first)), Some(&PathStep::Block(last))) =
        (c.control.placeholder, first, last)
    {
        let within = blocks.get(first as usize..=last as usize);
        let mut lines = 0;
        for_each_paragraph_nested(
            within.unwrap_or_default().iter().copied(),
            &mut |mut path, p| {
                if let Some(PathStep::Block(n)) = path.steps.first_mut() {
                    *n += first;
                }
                let before = path.cmp_doc_order(&c.start.path).is_lt();
                if before || path.cmp_doc_order(&c.end.path).is_gt() {
                    return;
                }
                let end = p.text.len() as u32;
                let lo = if path == c.start.path {
                    c.start.offset
                } else {
                    0
                };
                let hi = if path == c.end.path {
                    c.end.offset
                } else {
                    end
                };
                if lines > 0 {
                    text.push('\n');
                }
                lines += 1;
                live_text(p, lo, hi, &mut text);
            },
        );
    }
    ControlSays {
        text,
        checked,
        date,
    }
}

/// Give `new`, the blocks `old` with other words in some controls, the source
/// bytes of `old` back.
fn give_back(new: &mut [Block], old: &[Block]) {
    for (new, old) in new.iter_mut().zip(old) {
        give_block_back(new, old);
    }
}

fn give_block_back(new: &mut Block, old: &Block) {
    match (new, old) {
        (Block::Paragraph(new), Block::Paragraph(old)) => {
            new.dirty = old.dirty;
            new.source_xml.clone_from(&old.source_xml);
            for (io, was) in new.inline_objects.iter_mut().zip(&old.inline_objects) {
                if let InlineKind::TextBox { story, .. } = &mut io.kind
                    && let InlineKind::TextBox { story: was, .. } = &was.kind
                {
                    story.dirty = was.dirty;
                    give_back(&mut story.body, &was.body);
                }
            }
        }
        (Block::Table(new), Block::Table(old)) => {
            new.dirty = old.dirty;
            new.source_xml.clone_from(&old.source_xml);
            for (row, was) in new.rows.iter_mut().zip(&old.rows) {
                for (cell, was) in row.cells.iter_mut().zip(&was.cells) {
                    give_back(&mut cell.blocks, &was.blocks);
                }
            }
        }
        _ => {}
    }
}

impl DocumentTree {
    /// This document, `read` with the values of its data parts in the
    /// controls, as clean as that: nobody edited it, so a save writes the
    /// bytes it was read from. A control may say something else there; the
    /// part wins in every program, as it did here.
    pub fn with_source_of(mut self, read: &DocumentTree) -> Self {
        for i in 0..self.blocks.len().min(read.blocks.len()) {
            let (new, old) = (self.blocks.shared(i), read.blocks.shared(i));
            if new
                .zip(old)
                .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
            {
                continue;
            }
            if let (Some(new), Some(old)) = (self.blocks.get_mut(i), read.blocks.get(i)) {
                give_block_back(new, old);
            }
        }
        for (new, old) in [
            (&mut self.headers, &read.headers),
            (&mut self.footers, &read.footers),
        ] {
            if !new.same(old) {
                for (rid, blocks) in new.iter_mut() {
                    give_back(blocks, old.get(rid).map_or(&[], Vec::as_slice));
                }
            }
        }
        for (new, old) in [
            (&mut self.footnote_stories, &read.footnote_stories),
            (&mut self.endnote_stories, &read.endnote_stories),
        ] {
            if !new.same(old) {
                for (id, note) in new.iter_mut() {
                    if let Some(old) = old.get(id) {
                        note.dirty = old.dirty;
                        note.source_xml.clone_from(&old.source_xml);
                        give_back(&mut note.body, &old.body);
                    }
                }
            }
        }
        self.hf_dirty = read.hf_dirty.clone();
        self.notes_dirty = read.notes_dirty.clone();
        self
    }

    /// Remember that the document has bound controls, if it has: asked once,
    /// for a file that was opened or a session that was restored.
    pub fn note_bound_controls(&mut self) {
        let parts = self.headers.values().chain(self.footers.values());
        let notes = self.footnote_stories.values();
        let notes = notes.chain(self.endnote_stories.values());
        if !self.settings.bound.any
            && (holds_binding(&self.blocks)
                || holds_binding(parts.flatten())
                || holds_binding(notes.flat_map(|n| &n.body)))
        {
            self.settings.bound.any = true;
        }
    }

    /// Every bound control of the document, story by story
    /// ([`Self::story_refs`]).
    pub fn bound_controls(&self) -> Vec<BoundControl> {
        let mut out = Vec::new();
        for (story, blocks) in self.stories() {
            if !holds_binding(blocks.iter().copied()) {
                continue;
            }
            let found = crate::content_control::controls_where(&blocks, &mentions);
            for (control, xml) in found {
                if let Some(binding) = binding_of(xml, &control.control.kind) {
                    out.push(BoundControl {
                        story: story.clone(),
                        says: says(&blocks, &control),
                        control,
                        binding,
                    });
                }
            }
        }
        out
    }

    /// Whether the edit that made this tree of `before` may have changed a
    /// bound control: one of the blocks it changed holds one, or stands in
    /// one.
    pub fn reaches_bound_controls(&self, before: &DocumentTree) -> bool {
        let (was, now) = (&before.blocks, &self.blocks);
        if !was.ptr_eq(now) && edit_reaches_binding(was, now, self.settings.bound.any) {
            return true;
        }
        /* A header, a footer or a note has no pointers to compare. */
        let parts = [
            (&before.headers, &self.headers),
            (&before.footers, &self.footers),
        ];
        let notes = [
            (&before.footnote_stories, &self.footnote_stories),
            (&before.endnote_stories, &self.endnote_stories),
        ];
        parts.into_iter().any(|(was, now)| {
            let mut both = [was, now].into_iter();
            !was.same(now) && both.any(|p| holds_binding(p.values().flatten()))
        }) || notes.into_iter().any(|(was, now)| {
            let mut both = [was, now].into_iter();
            !was.same(now) && both.any(|n| holds_binding(n.values().flat_map(|n| &n.body)))
        })
    }

    /// This document with the control `c` filled in from nowhere any more.
    pub fn without_data_binding(&self, c: &BoundControl) -> Option<Self> {
        let tree = self.story_tree(&c.story)?;
        let edited = tree.with_control_bytes(&c.control, without_binding)?;
        self.with_story_edit(&c.story, &edited)
    }
}

#[cfg(test)]
#[path = "data_binding_tests.rs"]
mod tests;
