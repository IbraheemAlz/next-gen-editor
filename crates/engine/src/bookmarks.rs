//! Bookmarks (issue #866): which ones a document holds and what each
//! covers, adding and deleting them, and what an edit does to them.
//!
//! A bookmark is a pair of elements, `<w:bookmarkStart w:id w:name/>` and
//! `<w:bookmarkEnd w:id/>`, and the model keeps the pair where the document
//! has it: among a paragraph's source markup ([`SourceMarker`]), or between
//! two blocks ([`BodyFragment::Verbatim`]). One made here is stored the
//! same way, so a bookmark read from a file and one added in the editor
//! live, move and save by the same rules. The exception is `_Toc…`, which
//! a table of contents owns ([`Paragraph::bookmarks`], issue #81).
//!
//! What an edit does to a bookmark is Word's documented behaviour:
//!
//! - text typed at a bookmark's start, or inside it, joins it; text typed
//!   at its end stays outside ([`make_room`]);
//! - deleting part of the marked text leaves the bookmark on the rest;
//!   deleting all of it deletes the bookmark ([`drop_emptied`] inside one
//!   paragraph, [`DocumentTree::lift_bookmarks`] across several);
//! - a bookmark that only marks a place goes when the text around it does;
//! - text that is cut takes its bookmarks along to where it is pasted, a copy
//!   leaves them with the original ([`Covered`],
//!   [`DocumentTree::settle_pasted_bookmarks`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::Vector;

use crate::html::escape_attr_into;
use crate::html_object::for_each_paragraph_mut;
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, Bookmark, DocumentTree, LogicalPos,
    MAX_TABLE_NESTING, Paragraph, PathStep, RangeTarget, SourceMarker, SourceMarkup, StoryRef,
    VMergeRole, order_positions, strip_section_marker, xml_attr,
};

/// The longest name Word accepts.
pub const MAX_BOOKMARK_NAME_CHARS: usize = 40;

/// Ids the `.docx` writer derives from a `_Toc…` name start here; an id
/// minted for a bookmark stays below.
const DERIVED_IDS_FROM: u32 = 1_000_000_000;

/// A bookmark and what it covers: `start == end` marks a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkRange {
    pub name: String,
    pub start: LogicalPos,
    pub end: LogicalPos,
}

/// Why a name cannot be given to a bookmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkNameError {
    Empty,
    /// The first character is no letter.
    FirstCharacter,
    /// This one is no letter, digit or underscore.
    Character(char),
    TooLong,
}

impl std::fmt::Display for BookmarkNameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("a bookmark needs a name"),
            Self::FirstCharacter => f.write_str("a bookmark name starts with a letter"),
            Self::Character(' ') => f.write_str("a bookmark name has no spaces"),
            Self::Character(_) => {
                f.write_str("a bookmark name holds only letters, digits and underscores")
            }
            Self::TooLong => write!(
                f,
                "a bookmark name has at most {MAX_BOOKMARK_NAME_CHARS} characters"
            ),
        }
    }
}

/// Word's rule for the names a user can give: a letter first (of any
/// script), then letters, digits and underscores, 40 characters at most.
/// A hidden bookmark's name ([`crate::is_hidden_bookmark`]) is not one of them.
pub fn check_bookmark_name(name: &str) -> Result<(), BookmarkNameError> {
    let first = name.chars().next().ok_or(BookmarkNameError::Empty)?;
    if !first.is_alphabetic() {
        return Err(BookmarkNameError::FirstCharacter);
    }
    if let Some(c) = name.chars().find(|c| !(c.is_alphanumeric() || *c == '_')) {
        return Err(BookmarkNameError::Character(c));
    }
    if name.chars().count() > MAX_BOOKMARK_NAME_CHARS {
        return Err(BookmarkNameError::TooLong);
    }
    Ok(())
}

/// Names are one namespace over the whole document, whatever their case.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/* ---- the elements ---------------------------------------------------- */

/// One end of a bookmark as an element spells it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tag {
    Start { id: String, name: String },
    End { id: String },
}

impl Tag {
    fn id(&self) -> &str {
        match self {
            Self::Start { id, .. } | Self::End { id } => id,
        }
    }

    fn is_start(&self) -> bool {
        matches!(self, Self::Start { .. })
    }

    /// The element that says it.
    fn element(&self) -> Vec<u8> {
        let (id, name) = match self {
            Self::Start { id, name } => (id, Some(name)),
            Self::End { id } => (id, None),
        };
        let what = if name.is_some() { "Start" } else { "End" };
        let mut xml = format!("<w:bookmark{what} w:id=\"");
        escape_attr_into(id, &mut xml);
        if let Some(name) = name {
            xml.push_str("\" w:name=\"");
            escape_attr_into(name, &mut xml);
        }
        xml.push_str("\"/>");
        xml.into_bytes()
    }
}

const START: &[u8] = b"<w:bookmarkStart";
const END: &[u8] = b"<w:bookmarkEnd";

impl SourceMarker {
    /// `true` for one end of a bookmark (a `_Toc…` one is the table of
    /// contents' business, [`Paragraph::bookmarks`]).
    pub(crate) fn is_bookmark_end(&self) -> bool {
        self.toc_bookmark.is_none() && (self.xml.starts_with(START) || self.xml.starts_with(END))
    }
}

/// Word's mark of the last edit.
const LAST_EDIT: &str = "_GoBack";

impl SourceMarkup {
    /// Another paragraph has the attributes that name ONE from now on.
    pub(crate) fn forget_identity(&mut self) {
        self.attrs
            .retain(|a| !crate::PARAGRAPH_IDENTITY_ATTRS.contains(&a.name.as_str()));
    }

    /// Issue #1095 — the markup of a copy of the paragraph that stands
    /// beside it in the same file: without the attributes that name ONE
    /// paragraph, and without `_GoBack`.
    pub(crate) fn of_copy(&self) -> Self {
        let mut copy = self.clone();
        copy.forget_identity();
        let tags_of = |m: &SourceMarker| tags(&m.xml).into_iter().map(|(_, tag)| tag);
        let last_edit = copy.markers.iter().flat_map(tags_of).find_map(|tag| {
            matches!(&tag, Tag::Start { name, .. } if name == LAST_EDIT)
                .then(|| tag.id().to_owned())
        });
        if let Some(id) = last_edit {
            for m in &mut copy.markers {
                if let Some(xml) = without_tags(&m.xml, &|tag| tag.id() == id) {
                    m.xml = xml;
                }
            }
            copy.markers.retain(|m| !m.xml.is_empty());
        }
        copy
    }
}

/// `len` bytes were typed at `off`: what stands behind them moves on. Of
/// what stands exactly there, the ends of bookmarks stay in front of the
/// new text, so it is inside a bookmark it was typed at the start of and
/// outside one it was typed at the end of. Some of them move: one behind the
/// end of a content control or a form field, which the text goes in front
/// of, one inside a link, a change or a field that starts here, and
/// `_GoBack`, Word's mark of the last edit. The first `stay` markers
/// do not move whatever they are: the text goes in behind them (issue #862,
/// `content_control::markers_before_insertion`).
pub(crate) fn make_room(markers: &mut [SourceMarker], stay: usize, off: u32, len: u32) {
    let last_edit = markers
        .iter()
        .any(|m| m.at == off && m.is_bookmark_end())
        .then(|| {
            markers.iter().find_map(|m| {
                tags(&m.xml).into_iter().find_map(|(_, tag)| match tag {
                    Tag::Start { id, name } if name == LAST_EDIT => Some(id),
                    _ => None,
                })
            })
        })
        .flatten();
    let follows_the_typing = |m: &SourceMarker| {
        let of_last_edit = |(_, tag): &(Range<usize>, Tag)| Some(tag.id()) == last_edit.as_deref();
        tags(&m.xml).iter().any(of_last_edit)
    };
    let mut behind = false;
    for (i, m) in markers.iter_mut().enumerate() {
        if m.at == off {
            if i < stay {
                continue;
            }
            behind |= m.role.must_survive() || m.opens_before > 0;
            if !behind && m.is_bookmark_end() && !follows_the_typing(m) {
                continue;
            }
        }
        if m.at >= off {
            m.at += len;
        }
    }
}

/// The `len` bytes at `off` stand for those in front of them from now on (the
/// new mark of a note, issue #1340): a bookmark that ends between the two, a
/// cross-reference's among them, reaches over both.
pub(crate) fn reach_over(markers: &mut [SourceMarker], off: u32, len: u32) {
    let ids = |m: &SourceMarker| tags(&m.xml).into_iter().map(|(_, tag)| tag.id().to_owned());
    let here = markers.iter().filter(|m| m.at == off);
    let begun: Vec<String> = here
        .filter(|m| m.xml.starts_with(START))
        .flat_map(ids)
        .collect();
    for m in markers.iter_mut().filter(|m| m.at == off) {
        let ends = m.is_bookmark_end() && m.xml.starts_with(END);
        if ends && !ids(m).any(|id| begun.contains(&id)) {
            m.at += len;
        }
    }
    crate::sort::by_key(markers, |m| m.at);
}

/// Every bookmark element in `xml` with the bytes it takes, in order.
fn tags(xml: &[u8]) -> Vec<(Range<usize>, Tag)> {
    let find = |from: usize, what: &[u8]| {
        let rest = xml.get(from..)?;
        let at = rest.windows(what.len()).position(|w| w == what)?;
        Some(from + at)
    };
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(start) = find(from, b"<w:bookmark") {
        let Some(gt) = find(start, b">") else {
            break;
        };
        from = gt + 1;
        let open = &xml[start..=gt];
        let is_start = open.starts_with(START);
        if !is_start && !open.starts_with(END) {
            continue;
        }
        /* An element some producers write open and closed holds nothing. */
        if !open.ends_with(b"/>") {
            let close: &[u8] = if is_start {
                b"</w:bookmarkStart>"
            } else {
                b"</w:bookmarkEnd>"
            };
            if xml[from..].starts_with(close) {
                from += close.len();
            }
        }
        let text = String::from_utf8_lossy(open);
        let Some(id) = xml_attr(&text, "w:id") else {
            continue;
        };
        let tag = match (is_start, xml_attr(&text, "w:name")) {
            (true, Some(name)) => Tag::Start { id, name },
            (true, None) => continue,
            (false, _) => Tag::End { id },
        };
        out.push((start..from, tag));
    }
    out
}

/// `xml` without the bookmark elements `gone` names; `None` when it has
/// none of them.
fn without_tags(xml: &[u8], gone: &dyn Fn(&Tag) -> bool) -> Option<Vec<u8>> {
    let cut: Vec<Range<usize>> = tags(xml)
        .into_iter()
        .filter(|(_, tag)| gone(tag))
        .map(|(range, _)| range)
        .collect();
    if cut.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(xml.len());
    let mut from = 0;
    for range in cut {
        out.extend_from_slice(&xml[from..range.start]);
        from = range.end;
    }
    out.extend_from_slice(&xml[from..]);
    Some(out)
}

fn start_element(id: u32, name: &str) -> Vec<u8> {
    let mut out = format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"");
    escape_attr_into(name, &mut out);
    out.push_str("\"/>");
    out.into_bytes()
}

fn end_element(id: u32) -> Vec<u8> {
    format!("<w:bookmarkEnd w:id=\"{id}\"/>").into_bytes()
}

/* ---- where they stand ------------------------------------------------ */

/// One end of a bookmark and the position it stands at. `owned` marks a
/// `_Toc…` bookmark of [`Paragraph::bookmarks`].
struct Mark {
    tag: Tag,
    at: LogicalPos,
    owned: bool,
}

/// One end of a bookmark taken out of a cell
/// ([`DocumentTree::lift_cell_bookmarks`]).
pub(crate) struct CellBookmarkEnd {
    /// As the caller numbered them.
    pub(crate) place: u32,
    pub(crate) is_start: bool,
    element: Vec<u8>,
}

/// Collects the marks of a block list in document order. An element
/// between two blocks stands at the start of the paragraph that follows it,
/// or at the end of the text before it when none does.
#[derive(Default)]
struct Walk {
    marks: Vec<Mark>,
    waiting: Vec<Tag>,
    last: Option<LogicalPos>,
    /// What an open envelope's end markup holds, by the envelope's id.
    closers: HashMap<u32, Vec<Tag>>,
}

impl Walk {
    fn over<'a>(blocks: impl IntoIterator<Item = &'a Block>, first: u32) -> Vec<Mark> {
        let mut walk = Self::default();
        walk.blocks(blocks, first, &mut Vec::new(), 0);
        if let Some(at) = walk.last.take() {
            walk.settle(&at);
        }
        walk.marks
    }

    fn blocks<'a>(
        &mut self,
        blocks: impl IntoIterator<Item = &'a Block>,
        first: u32,
        steps: &mut Vec<PathStep>,
        depth: u32,
    ) {
        for (i, block) in blocks.into_iter().enumerate() {
            steps.push(PathStep::Block(first + i as u32));
            self.fragments(block.body_xml(), |b| &b.before);
            match block {
                Block::Paragraph(p) => self.paragraph(p, steps),
                Block::Table(t) if depth < MAX_TABLE_NESTING => {
                    for (r, row) in t.rows.iter().enumerate() {
                        let around = row.source_markup.as_deref();
                        let around = around.and_then(|m| m.body_xml.as_deref());
                        self.fragments(around, |b| &b.before);
                        for (c, cell) in row.cells.iter().enumerate() {
                            /* A cell another one is merged over shows
                            nothing, so nothing in it is a place. */
                            if cell.props.v_merge == VMergeRole::Continue {
                                continue;
                            }
                            let around = cell.source_markup.as_deref();
                            let around = around.and_then(|m| m.body_xml.as_deref());
                            self.fragments(around, |b| &b.before);
                            steps.push(PathStep::Cell {
                                row: r as u32,
                                col: c as u32,
                            });
                            self.blocks(cell.blocks.iter(), 0, steps, depth + 1);
                            steps.pop();
                            self.fragments(around, |b| &b.after);
                        }
                        self.fragments(around, |b| &b.after);
                    }
                }
                Block::Table(_) => {}
            }
            self.fragments(block.body_xml(), |b| &b.after);
            steps.pop();
        }
    }

    fn fragments(
        &mut self,
        around: Option<&BodyPassthrough>,
        side: impl Fn(&BodyPassthrough) -> &Vec<BodyFragment>,
    ) {
        let of = |xml: &[u8]| tags(xml).into_iter().map(|(_, t)| t);
        for fragment in around.map(side).into_iter().flatten() {
            match fragment {
                BodyFragment::Verbatim { xml } => self.waiting.extend(of(xml)),
                BodyFragment::Open {
                    id,
                    open_xml,
                    close_xml,
                } => {
                    self.waiting.extend(of(open_xml));
                    self.closers.insert(*id, of(close_xml).collect());
                }
                BodyFragment::Close { id } => {
                    self.waiting
                        .extend(self.closers.remove(id).into_iter().flatten());
                }
            }
        }
    }

    fn settle(&mut self, at: &LogicalPos) {
        self.marks.extend(self.waiting.drain(..).map(|tag| Mark {
            tag,
            at: at.clone(),
            owned: false,
        }));
    }

    fn paragraph(&mut self, p: &Paragraph, steps: &[PathStep]) {
        let len = p.text.len() as u32;
        let at = |offset| LogicalPos {
            path: BlockPath {
                steps: steps.to_vec(),
            },
            offset,
        };
        self.settle(&at(0));
        let markup = p.source_markup.as_deref();
        let markers = markup
            .filter(|m| m.offsets_valid(p.text.len()))
            .map_or(&[][..], |m| m.markers.as_slice());
        let mut here: Vec<(u32, Tag, bool)> = Vec::new();
        /* The model owns a `_Toc…` bookmark; its markers say where it lies
        while they are there, else it wraps the paragraph. */
        for b in &p.bookmarks {
            let end_at = |start: bool, otherwise: u32| {
                let element = if start { START } else { END };
                markers
                    .iter()
                    .find(|m| {
                        m.toc_bookmark.as_ref() == Some(&b.name) && m.xml.starts_with(element)
                    })
                    .map_or(otherwise, |m| m.at.min(len))
            };
            let id = format!("owned:{}", b.name);
            let name = b.name.clone();
            here.push((
                end_at(true, 0),
                Tag::Start {
                    id: id.clone(),
                    name,
                },
                true,
            ));
            here.push((end_at(false, len), Tag::End { id }, true));
        }
        for m in markers.iter().filter(|m| m.toc_bookmark.is_none()) {
            here.extend(tags(&m.xml).into_iter().map(|(_, t)| (m.at, t, false)));
        }
        crate::sort::by_key(&mut here, |(offset, _, _)| *offset);
        let marks = here.into_iter().map(|(offset, tag, owned)| Mark {
            tag,
            at: at(p.snap_offset(offset)),
            owned,
        });
        self.marks.extend(marks);
        self.last = Some(at(len));
    }
}

/// Pair the ends up. A start without an end is no bookmark, and of two
/// bookmarks with one name the first counts (ECMA-376 §17.13.6.2).
fn pair(marks: Vec<Mark>) -> Vec<BookmarkRange> {
    let mut found: Vec<(String, LogicalPos, Option<LogicalPos>)> = Vec::new();
    let mut open: HashMap<String, usize> = HashMap::new();
    for mark in marks {
        match mark.tag {
            Tag::Start { id, name } => {
                open.insert(id, found.len());
                found.push((name, mark.at, None));
            }
            Tag::End { id } => {
                if let Some(i) = open.remove(&id) {
                    found[i].2 = Some(mark.at);
                }
            }
        }
    }
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter_map(|(name, start, end)| {
            let end = end?;
            seen.insert(name.clone())
                .then_some(BookmarkRange { name, start, end })
        })
        .collect()
}

impl Paragraph {
    /// The name of every bookmark that starts in this paragraph, or just
    /// before it, with the offset it starts at, in order; each name once.
    pub fn bookmarks_at(&self) -> Vec<(String, u32)> {
        let mut walk = Walk::default();
        walk.fragments(self.body_xml.as_deref(), |b| &b.before);
        walk.paragraph(self, &[]);
        let mut seen = HashSet::new();
        let starts = walk.marks.into_iter().filter_map(|m| match m.tag {
            Tag::Start { name, .. } => Some((name, m.at.offset)),
            Tag::End { .. } => None,
        });
        starts
            .filter(|(name, _)| seen.insert(name.clone()))
            .collect()
    }
}

/// The bookmarks of one story, in document order, hidden ones included. One
/// in front of a table, a row or a cell starts at the first paragraph of it.
pub fn bookmarks_of<'a>(story: impl IntoIterator<Item = &'a Block>) -> Vec<BookmarkRange> {
    pair(Walk::over(story, 0))
}

impl DocumentTree {
    /// The bookmarks of the body ([`bookmarks_of`]).
    pub fn bookmarks(&self) -> Vec<BookmarkRange> {
        bookmarks_of(self.blocks.iter())
    }

    /// The bookmarks of the whole document, story by story
    /// ([`Self::story_refs`]).
    pub fn all_bookmarks(&self) -> Vec<(StoryRef, BookmarkRange)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (story, blocks) in self.stories() {
            for b in bookmarks_of(blocks) {
                if seen.insert(b.name.clone()) {
                    out.push((story.clone(), b));
                }
            }
        }
        out
    }

    /// The bookmark called `name`, and the story it is in. A name counts in
    /// any case, as in Word; of two that differ in nothing else, the one
    /// spelled this way.
    pub fn bookmark(&self, name: &str) -> Option<(StoryRef, BookmarkRange)> {
        let mut all = self.all_bookmarks();
        let exact = all.iter().position(|(_, b)| b.name == name);
        let found = exact.or_else(|| all.iter().position(|(_, b)| same_name(&b.name, name)))?;
        Some(all.swap_remove(found))
    }

    /// Mark `[start, end]` of `story` as the bookmark `name`. A bookmark of
    /// that name moves here. `None` when it is exactly here already, or an
    /// end addresses no paragraph.
    pub fn with_bookmark(
        &self,
        story: &StoryRef,
        name: &str,
        start: &LogicalPos,
        end: &LogicalPos,
    ) -> Option<Self> {
        let existing = self.bookmark(name);
        let base = match &existing {
            Some(_) => self.without_bookmark(name)?,
            None => self.clone(),
        };
        let id = base.fresh_bookmark_id();
        let mut tree = if story.is_body() {
            base.clone()
        } else {
            base.story_tree(story)?
        };
        let snap = |at: &LogicalPos| {
            let offset = tree.paragraph_at_path(&at.path)?.snap_offset(at.offset);
            Some(LogicalPos::new(at.path.clone(), offset))
        };
        let (start, end) = order_positions(snap(start)?, snap(end)?);
        if existing.is_some_and(|(at, b)| {
            at == *story && b.name == name && b.start == start && b.end == end
        }) {
            return None;
        }
        for (at, xml) in [(start, start_element(id, name)), (end, end_element(id))] {
            crate::mutate_paragraph_in_top(&mut tree.blocks, &at.path, |p| {
                p.push_marker(at.offset, xml);
            })?;
        }
        if story.is_body() {
            return Some(tree);
        }
        base.with_story_blocks(story, tree.blocks.into_iter().collect())
    }

    /// The document without the bookmark `name`, wherever it is; the text
    /// it marked stays. `None` when there is no such bookmark.
    pub fn without_bookmark(&self, name: &str) -> Option<Self> {
        let mut out: Option<Self> = None;
        for (story, blocks) in self.stories() {
            let ids: HashSet<String> = Walk::over(blocks.iter().copied(), 0)
                .into_iter()
                .filter_map(|m| match m.tag {
                    Tag::Start { id, name: n } if same_name(&n, name) => Some(id),
                    _ => None,
                })
                .collect();
            if ids.is_empty() {
                continue;
            }
            let gone = |tag: &Tag| ids.contains(tag.id());
            let owned = |n: &str| same_name(n, name);
            let next = out.get_or_insert_with(|| self.clone());
            if story.is_body() {
                strip(&mut next.blocks, 0.., &gone, &owned);
            } else {
                let blocks = blocks
                    .into_iter()
                    .map(|b| block_without(b, &gone, &owned).unwrap_or_else(|| b.clone()))
                    .collect();
                *next = next.with_story_blocks(&story, blocks)?;
            }
        }
        out
    }

    /// An id no bookmark of the document has.
    fn fresh_bookmark_id(&self) -> u32 {
        let used: HashSet<u32> = self
            .stories()
            .into_iter()
            .flat_map(|(_, blocks)| Walk::over(blocks, 0))
            .filter_map(|m| m.tag.id().parse().ok())
            .collect();
        let highest = used.iter().filter(|id| **id < DERIVED_IDS_FROM).max();
        let mut id = highest.map_or(0, |id| id + 1);
        while used.contains(&id) {
            id = id.wrapping_add(1);
        }
        id
    }

    /// A name no bookmark of the document has: `prefix` and a number, the
    /// shape of Word's own (`_Ref123456789`).
    pub(crate) fn fresh_bookmark_name(&self, prefix: &str) -> String {
        let taken: HashSet<String> = self
            .all_bookmarks()
            .into_iter()
            .map(|(_, b)| b.name.to_lowercase())
            .collect();
        (100_000_001u64..)
            .map(|n| format!("{prefix}{n}"))
            .find(|name| !taken.contains(&name.to_lowercase()))
            .unwrap_or_else(|| prefix.to_owned())
    }

    /// Before `[start, end]` is deleted across paragraphs: the tree with
    /// every bookmark the range covers whole taken out, and the ends of the
    /// others that lie in the range, for the caller to put back where the
    /// range closes ([`Self::set_down_bookmarks`]). `None` when the range
    /// holds nothing of that kind.
    ///
    /// `start_stays` says the paragraph the range starts in survives with
    /// what stands before the range, so an end exactly there needs no care.
    pub(crate) fn lift_bookmarks(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        start_stays: bool,
    ) -> Option<(Self, Vec<Vec<u8>>)> {
        let top = |at: &LogicalPos| match at.path.steps.first() {
            Some(PathStep::Block(i)) => Some(*i),
            _ => None,
        };
        let (from, to) = (top(start)?, top(end)?);
        let count = (to.saturating_sub(from) as usize).saturating_add(1);
        let covered = self.blocks.iter().skip(from as usize).take(count);
        let marks = Walk::over(covered, from);
        let before = |a: &LogicalPos, b: &LogicalPos| {
            a != b && order_positions(a.clone(), b.clone()).0 == *a
        };
        let inside: Vec<&Mark> = marks
            .iter()
            .filter(|m| !m.owned && !before(&m.at, start) && !before(end, &m.at))
            .collect();
        /* One that wraps a heading for a table of contents goes with all of
        the heading's text, or the paragraph behind it would have it. */
        let owned = |m: &&Mark| m.owned && !before(&m.at, start) && !before(end, &m.at);
        let ends = marks.iter().filter(owned).filter_map(|m| match &m.tag {
            Tag::End { id } => Some((id.as_str(), &m.at)),
            Tag::Start { .. } => None,
        });
        let ends: HashMap<&str, &LogicalPos> = ends.collect();
        let starts = marks.iter().filter(owned).filter_map(|m| match &m.tag {
            Tag::Start { id, name } => Some((ends.get(id.as_str())?, &m.at, name.as_str())),
            Tag::End { .. } => None,
        });
        let wrapped = starts.filter(|(end, start, _)| *end != start);
        let wrapped: HashSet<&str> = wrapped.map(|(.., name)| name).collect();
        let mut whole: HashSet<&str> = HashSet::new();
        for m in &inside {
            let Tag::Start { id, .. } = &m.tag else {
                continue;
            };
            let closing = inside
                .iter()
                .find(|c| matches!(&c.tag, Tag::End { id: other } if other == id));
            let Some(closing) = closing else { continue };
            let place = m.at == closing.at;
            if !place || (before(start, &m.at) && before(&m.at, end)) {
                whole.insert(id);
            }
        }
        let kept: Vec<&Mark> = inside
            .iter()
            .copied()
            .filter(|m| {
                let stays = start_stays && m.at == *start;
                !stays && !whole.contains(m.tag.id())
            })
            .collect();
        let elements = kept.iter().map(|m| m.tag.element()).collect();
        let out = self.without_ends(from..=to, &whole, &kept, &wrapped)?;
        Some((out, elements))
    }

    /// The tree without the bookmarks `whole`, without the ends `kept` and
    /// without the `_Toc…` ones called `wrapped`, all of them in `blocks` of
    /// the body; `None` when there is none.
    fn without_ends(
        &self,
        blocks: std::ops::RangeInclusive<u32>,
        whole: &HashSet<&str>,
        kept: &[&Mark],
        wrapped: &HashSet<&str>,
    ) -> Option<Self> {
        if whole.is_empty() && kept.is_empty() && wrapped.is_empty() {
            return None;
        }
        let ends = kept.iter().map(|m| (m.tag.is_start(), m.tag.id()));
        let ends: HashSet<(bool, &str)> = ends.collect();
        let gone =
            |tag: &Tag| whole.contains(tag.id()) || ends.contains(&(tag.is_start(), tag.id()));
        let blocks = *blocks.start() as usize..=*blocks.end() as usize;
        let mut out = self.clone();
        strip(&mut out.blocks, blocks, &gone, &|name| {
            wrapped.contains(name)
        });
        Some(out)
    }

    /// Before cells of the table at `table` lose what they hold: the tree
    /// without the ends of bookmarks in them, and those of the bookmarks that
    /// mark something else too, for [`Self::set_down_cell_bookmarks`].
    /// `places` says of each cell, row by row, where an end in it goes: `None`
    /// for a cell that keeps its text. A bookmark with both ends in one place
    /// marks nothing else.
    pub(crate) fn lift_cell_bookmarks(
        &self,
        table: &BlockPath,
        places: &[Vec<Option<u32>>],
    ) -> Option<(Self, Vec<CellBookmarkEnd>)> {
        let Some(PathStep::Block(top)) = table.steps.first() else {
            return None;
        };
        let marks = Walk::over(self.blocks.get(*top as usize), *top);
        let place = |m: &Mark| {
            let steps = m.at.path.steps.strip_prefix(&table.steps[..])?;
            let Some(PathStep::Cell { row, col }) = steps.first() else {
                return None;
            };
            *places.get(*row as usize)?.get(*col as usize)?
        };
        let inside = marks.iter().filter(|m| !m.owned);
        let inside: Vec<(&Mark, u32)> = inside.filter_map(|m| Some((m, place(m)?))).collect();
        let starts = inside.iter().filter(|(m, _)| m.tag.is_start());
        let starts: HashMap<&str, u32> = starts.map(|(m, at)| (m.tag.id(), *at)).collect();
        let whole = inside
            .iter()
            .filter(|(m, at)| !m.tag.is_start() && starts.get(m.tag.id()) == Some(at));
        let whole: HashSet<&str> = whole.map(|(m, _)| m.tag.id()).collect();
        let kept = inside.iter().filter(|(m, _)| !whole.contains(m.tag.id()));
        let (kept, places): (Vec<&Mark>, Vec<u32>) = kept.copied().unzip();
        let out = self.without_ends(*top..=*top, &whole, &kept, &HashSet::new())?;
        let ends = kept.iter().zip(places).map(|(m, place)| CellBookmarkEnd {
            place,
            is_start: m.tag.is_start(),
            element: m.tag.element(),
        });
        Some((out, ends.collect()))
    }

    /// Put the `ends` [`Self::lift_cell_bookmarks`] took out where `to` says
    /// their place is now.
    pub(crate) fn set_down_cell_bookmarks(
        self,
        ends: Vec<CellBookmarkEnd>,
        to: impl Fn(&Self, &CellBookmarkEnd) -> Option<LogicalPos>,
    ) -> Self {
        ends.into_iter()
            .fold(self, |doc, end| match to(&doc, &end) {
                Some(at) => doc.set_down_bookmarks(&at, vec![end.element]),
                None => doc,
            })
    }

    /// Put the ends [`Self::lift_bookmarks`] took out back at `at`.
    pub(crate) fn set_down_bookmarks(mut self, at: &LogicalPos, elements: Vec<Vec<u8>>) -> Self {
        if !elements.is_empty() {
            let _ = crate::mutate_paragraph_in_top(&mut self.blocks, &at.path, |p| {
                for xml in elements {
                    p.push_marker(at.offset, xml);
                }
            });
        }
        self
    }
}

/// Take the elements `gone` names, and the owned bookmarks `owned` names,
/// out of the blocks `range` of `blocks`; only the blocks that change are
/// written.
fn strip(
    blocks: &mut Vector<Block>,
    range: impl std::ops::RangeBounds<usize>,
    gone: &dyn Fn(&Tag) -> bool,
    owned: &dyn Fn(&str) -> bool,
) {
    let changed: Vec<(usize, Block)> = blocks
        .iter()
        .enumerate()
        .filter(|(i, _)| range.contains(i))
        .filter_map(|(i, b)| Some((i, block_without(b, gone, owned)?)))
        .collect();
    for (i, b) in changed {
        blocks.set(i, b);
    }
}

/// `block` without those bookmark ends; `None` when it has none of them.
fn block_without(
    block: &Block,
    gone: &dyn Fn(&Tag) -> bool,
    owned: &dyn Fn(&str) -> bool,
) -> Option<Block> {
    let around = passthrough_without(block.body_xml(), gone);
    let mut out = match block {
        Block::Paragraph(p) => paragraph_without(p, gone, owned).map(Block::Paragraph),
        Block::Table(t) => {
            let mut table: Option<crate::Table> = None;
            for (r, row) in t.rows.iter().enumerate() {
                let markup = row.source_markup.as_deref();
                let markup = markup.and_then(|m| m.body_xml.as_deref());
                if let Some(next) = passthrough_without(markup, gone) {
                    let row = &mut table.get_or_insert_with(|| t.clone()).rows[r];
                    if let Some(m) = &mut row.source_markup {
                        m.body_xml = next;
                    }
                }
                for (c, cell) in row.cells.iter().enumerate() {
                    let markup = cell.source_markup.as_deref();
                    let markup = markup.and_then(|m| m.body_xml.as_deref());
                    if let Some(next) = passthrough_without(markup, gone) {
                        let row = &mut table.get_or_insert_with(|| t.clone()).rows[r];
                        if let Some(m) = &mut row.cells[c].source_markup {
                            m.body_xml = next;
                        }
                    }
                    for (i, b) in cell.blocks.iter().enumerate() {
                        if let Some(next) = block_without(b, gone, owned) {
                            let row = &mut table.get_or_insert_with(|| t.clone()).rows[r];
                            row.cells[c].blocks[i] = next;
                        }
                    }
                }
            }
            table.map(|mut t| {
                t.dirty = true;
                t.source_xml = None;
                Block::Table(t)
            })
        }
    };
    if let Some(next) = around {
        *out.get_or_insert_with(|| block.clone()).body_xml_mut() = next;
    }
    out
}

fn paragraph_without(
    p: &Paragraph,
    gone: &dyn Fn(&Tag) -> bool,
    owned: &dyn Fn(&str) -> bool,
) -> Option<Paragraph> {
    let drops_owned = p.bookmarks.iter().any(|b| owned(&b.name));
    let mut markers: Option<Vec<SourceMarker>> = None;
    if let Some(m) = p.source_markup.as_deref() {
        let mut kept = Vec::with_capacity(m.markers.len());
        let mut changed = false;
        for marker in &m.markers {
            if marker.toc_bookmark.as_deref().is_some_and(owned) {
                changed = true;
                continue;
            }
            let rest = marker
                .toc_bookmark
                .is_none()
                .then(|| without_tags(&marker.xml, gone))
                .flatten();
            match rest {
                None => kept.push(marker.clone()),
                Some(xml) => {
                    changed = true;
                    if !xml.is_empty() {
                        kept.push(SourceMarker {
                            xml,
                            ..marker.clone()
                        });
                    }
                }
            }
        }
        markers = changed.then_some(kept);
    }
    if !drops_owned && markers.is_none() {
        return None;
    }
    let mut out = p.clone();
    out.bookmarks.retain(|b| !owned(&b.name));
    if let (Some(m), Some(markers)) = (&mut out.source_markup, markers) {
        m.markers = markers;
    }
    out.dirty = true;
    out.source_xml = None;
    Some(out)
}

/// The markup around a block without those elements: `None` when it has
/// none of them, `Some(None)` when nothing is left.
#[allow(clippy::option_option)]
fn passthrough_without(
    around: Option<&BodyPassthrough>,
    gone: &dyn Fn(&Tag) -> bool,
) -> Option<Option<Box<BodyPassthrough>>> {
    let around = around?;
    let mut changed = false;
    let mut side = |fragments: &[BodyFragment]| {
        let mut kept = Vec::with_capacity(fragments.len());
        for f in fragments {
            let mut f = f.clone();
            let parts: &mut [&mut Vec<u8>] = match &mut f {
                BodyFragment::Verbatim { xml } => &mut [xml],
                BodyFragment::Open {
                    open_xml,
                    close_xml,
                    ..
                } => &mut [open_xml, close_xml],
                BodyFragment::Close { .. } => &mut [],
            };
            for xml in parts {
                if let Some(rest) = without_tags(xml, gone) {
                    changed = true;
                    **xml = rest;
                }
            }
            if !matches!(&f, BodyFragment::Verbatim { xml } if xml.is_empty()) {
                kept.push(f);
            }
        }
        kept
    };
    let next = BodyPassthrough {
        before: side(&around.before),
        after: side(&around.after),
        placeholders: around.placeholders.clone(),
    };
    changed.then(|| (!next.is_empty()).then(|| Box::new(next)))
}

impl Paragraph {
    /// Put `xml` among the paragraph's markup at byte `at`, after whatever
    /// already stands there.
    fn push_marker(&mut self, at: u32, xml: Vec<u8>) {
        self.add_marker(SourceMarker::verbatim(at, xml));
    }

    /// The same for a `marker` of any role.
    pub(crate) fn add_marker(&mut self, mut marker: SourceMarker) {
        let at = self.snap_offset(marker.at);
        marker.at = at;
        let markers = self.markers_mut();
        let i = markers.iter().rposition(|m| m.at <= at);
        let i = i.map_or(0, |i| i + 1);
        markers.insert(i, marker);
    }

    /// Its markup, at places of the text it has now.
    fn markers_mut(&mut self) -> &mut Vec<SourceMarker> {
        let len = self.text.len() as u32;
        let markup = self.source_markup.get_or_insert_with(|| {
            Box::new(SourceMarkup {
                text_len: len,
                ..Default::default()
            })
        });
        if !markup.offsets_valid(len as usize) {
            /* Offsets that went stale say nothing any more; what the writer
            would still keep of them stays at a place in the text. */
            markup.runs.clear();
            markup.markers.retain(|m| m.role.must_survive());
            for m in &mut markup.markers {
                m.at = m.at.min(len);
            }
            markup.text_len = len;
        }
        &mut markup.markers
    }
}

/* ---- on the clipboard ------------------------------------------------- */

/// Issue #1035 — one end of a bookmark in copied text
/// ([`crate::html_bookmark`]), with the number the bookmark has there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BookmarkEnd {
    Start(u32, String),
    End(u32),
    /// A `_Toc…` one, which wraps its paragraph.
    Whole(String),
}

/// The bookmarks a range covers whole: the elements at their ends. One that
/// only marks a place has to have text of the range on both sides, as in a
/// deletion ([`DocumentTree::lift_bookmarks`]).
#[derive(Default)]
pub(crate) struct Covered {
    names: Vec<String>,
    ends: Vec<(LogicalPos, BookmarkEnd)>,
}

impl Covered {
    /// By `targets`, in the order of the document.
    pub(crate) fn by(doc: &DocumentTree, targets: &[RangeTarget]) -> Self {
        let mut out = Self::default();
        let (Some(first), Some(last)) = (targets.first(), targets.last()) else {
            return out;
        };
        let (from, to) = (first.path.top_block_index(), last.path.top_block_index());
        /* The end of a bookmark over whole paragraphs stands in front of the
        next one. */
        let count = to.saturating_sub(from) as usize + 2;
        let mut marks = Walk::over(doc.blocks.iter().skip(from as usize).take(count), from);
        marks.retain(|m| !m.owned);
        if marks.is_empty() {
            return out;
        }
        let behind = (last.mark && last.path.steps.len() == 1).then(|| BlockPath::top(to + 1));
        /* What is copied up to the start of a paragraph has nothing of that:
        what ends there ends with the text in front of it. Only then (issue
        #1402): in a line that is copied itself a bookmark may begin there. */
        let (upto, stops_at) = match targets {
            [.., before, last] if last.hi == 0 => (before, Some(&last.path)),
            _ => (last, None),
        };
        let place = |at: &LogicalPos| {
            let i = targets.partition_point(|t| t.path.cmp_doc_order(&at.path).is_lt());
            let t = targets.get(i).filter(|t| t.path == at.path)?;
            (t.lo..=t.hi).contains(&at.offset).then(|| at.clone())
        };
        let end_of = |at: &LogicalPos| {
            let in_front = stops_at == Some(&at.path) || behind.as_ref() == Some(&at.path);
            match at.offset == 0 && in_front {
                true => Some(LogicalPos::new(upto.path.clone(), upto.hi)),
                false => place(at),
            }
        };
        let edges = [(first, first.lo), (last, last.hi)];
        let edges = edges.map(|(t, offset)| LogicalPos::new(t.path.clone(), offset));
        for (id, b) in (1..).zip(pair(marks)) {
            let edge = b.start == b.end && edges.contains(&b.start);
            /* Word's mark of the last edit. */
            if edge || b.name == "_GoBack" {
                continue;
            }
            if let (Some(start), Some(end)) = (place(&b.start), end_of(&b.end)) {
                out.names.push(b.name.clone());
                out.ends.push((start, BookmarkEnd::Start(id, b.name)));
                out.ends.push((end, BookmarkEnd::End(id)));
            }
        }
        crate::sort::by(&mut out.ends, |(a, _), (b, _)| {
            a.path.cmp_doc_order(&b.path)
        });
        out
    }

    /// Those that stand in the paragraph at `path`.
    fn of(&self, path: &BlockPath) -> &[(LogicalPos, BookmarkEnd)] {
        let in_front = |(at, _): &(LogicalPos, BookmarkEnd)| at.path.cmp_doc_order(path).is_lt();
        let from = &self.ends[self.ends.partition_point(in_front)..];
        &from[..from.iter().take_while(|(at, _)| at.path == *path).count()]
    }

    pub(crate) fn any_in(&self, path: &BlockPath) -> bool {
        !self.of(path).is_empty()
    }

    /// Put those of the paragraph of `target` into `clip`, what is copied of
    /// it; `shown` says where a byte of it stands without its hidden text.
    pub(crate) fn put_into(
        &self,
        clip: &mut Paragraph,
        target: &RangeTarget,
        shown: &dyn Fn(u32) -> u32,
    ) {
        let from = shown(target.lo);
        let ends = self.of(&target.path).iter();
        let ends = ends.map(|(at, end)| (shown(at.offset).saturating_sub(from), end.clone()));
        clip.put_bookmark_ends(ends.collect());
    }
}

impl Paragraph {
    /// The ends of bookmarks among its markup, in order.
    pub(crate) fn bookmark_ends(&self) -> Vec<(u32, BookmarkEnd)> {
        let markup = self.source_markup.as_deref();
        let markup = markup.filter(|m| m.offsets_valid(self.text.len()));
        let markers = markup.into_iter().flat_map(|m| &m.markers);
        let ends = markers.filter(|m| m.is_bookmark_end()).flat_map(|m| {
            let end = |tag| match tag {
                Tag::Start { id, name } => Some(BookmarkEnd::Start(id.parse().ok()?, name)),
                Tag::End { id } => Some(BookmarkEnd::End(id.parse().ok()?)),
            };
            let of = tags(&m.xml).into_iter();
            of.filter_map(move |(_, tag)| Some((m.at, end(tag)?)))
        });
        ends.collect()
    }

    /// [`Self::bookmark_ends`], and none of them is left in it.
    fn take_out_bookmark_ends(&mut self) -> Vec<(u32, BookmarkEnd)> {
        let ends = self.bookmark_ends();
        if let Some(markup) = self
            .source_markup
            .as_deref_mut()
            .filter(|_| !ends.is_empty())
        {
            markup.markers.retain(|m| !m.is_bookmark_end());
            if markup.markers.is_empty() {
                self.source_markup = None;
            }
        }
        ends
    }

    /// Put `ends`, all it gets of bookmarks, among its markup. On the
    /// clipboard they have a place in the text and nothing more. Where that is
    /// the edge of a content control, what is longer goes around what is
    /// shorter, and a bookmark around a control of the same text: it does not
    /// go when the control is emptied.
    pub(crate) fn put_bookmark_ends(&mut self, ends: Vec<(u32, BookmarkEnd)>) {
        let mut marks: Vec<(u32, BookmarkEnd)> = Vec::new();
        let mut from: HashMap<u32, u32> = HashMap::new();
        let mut to: HashMap<u32, u32> = HashMap::new();
        for (at, end) in ends {
            let at = self.snap_offset(at);
            match &end {
                BookmarkEnd::Start(id, _) => from.insert(*id, at),
                BookmarkEnd::End(id) => to.insert(*id, at),
                BookmarkEnd::Whole(name) => {
                    if self.bookmarks.iter().all(|b| b.name != *name) {
                        let name = name.clone();
                        self.bookmarks.push(Bookmark { name, id: None });
                    }
                    continue;
                }
            };
            marks.push((at, end));
        }
        if marks.is_empty() {
            return;
        }
        crate::sort::by_key(&mut marks, |(at, _)| *at);
        let markers = self.markers_mut();
        /* Of each end of a control: whether it begins there, and where its
        other end stands. */
        let mut edges: Vec<Option<(bool, u32)>> = vec![None; markers.len()];
        for (o, c) in crate::content_control::pairs(markers) {
            edges[o] = Some((true, markers[c].at));
            edges[c] = Some((false, markers[o].at));
        }
        let place = |at: u32, end: &BookmarkEnd| {
            let here = markers.partition_point(|m| m.at < at);
            let here = here..markers.partition_point(|m| m.at <= at);
            /* One that ends in another paragraph is longer than all here. */
            let inner = |edge: Option<(bool, u32)>| match (end, edge) {
                (BookmarkEnd::Start(id, _), Some((true, until))) => {
                    to.get(id).is_none_or(|to| until <= *to || *to == at)
                }
                (BookmarkEnd::End(_), Some((true, until))) => until > at,
                (BookmarkEnd::End(id), Some((false, since))) => {
                    let from = from.get(id);
                    from.is_some_and(|from| since < *from && *from < at)
                }
                _ => false,
            };
            let first = here.clone().find(|i| inner(edges[*i]));
            first.unwrap_or(here.end)
        };
        let mut placed: Vec<(usize, SourceMarker)> = Vec::new();
        for (at, end) in &marks {
            let xml = match end {
                BookmarkEnd::Start(id, name) => start_element(*id, name),
                BookmarkEnd::End(id) => end_element(*id),
                BookmarkEnd::Whole(_) => continue,
            };
            placed.push((place(*at, end), SourceMarker::verbatim(*at, xml)));
        }
        crate::sort::by_key(&mut placed, |(i, _)| *i);
        for (i, marker) in placed.into_iter().rev() {
            markers.insert(i, marker);
        }
    }

    /// As new content ([`strip_section_marker`]), its bookmarks with it.
    pub(crate) fn pasted(self) -> Self {
        let ends = self.bookmark_ends();
        let mut out = strip_section_marker(self);
        out.put_bookmark_ends(ends);
        out
    }
}

impl DocumentTree {
    /// The names a paste over `targets` sets free.
    pub fn bookmarks_covered_by(&self, targets: &[RangeTarget]) -> Vec<String> {
        Covered::by(self, targets).names
    }

    /// Issue #1035 — before `parts` are pasted into this document: their
    /// bookmarks get ids of their own here, and those go whose name a bookmark
    /// of the document has that is not among `replaced`. So a copy leaves its
    /// bookmark with the original, and what was cut brings it along.
    pub fn settle_pasted_bookmarks(&self, parts: &mut [&mut Vec<Block>], replaced: &[String]) {
        let mut any = false;
        for part in parts.iter_mut() {
            for_each_paragraph_mut(part, &mut |p| {
                any |= !p.bookmarks.is_empty() || !p.bookmark_ends().is_empty();
            });
        }
        if !any {
            return;
        }
        let there = self.all_bookmarks().into_iter().map(|(_, b)| b.name);
        let mut taken: HashSet<String> = there
            .filter(|name| !replaced.contains(name))
            .map(|name| name.to_lowercase())
            .collect();
        let mut next = self.fresh_bookmark_id();
        for part in parts.iter_mut() {
            /* The id of each end in order, `None` for one that goes. */
            let mut ids: Vec<Option<u32>> = Vec::new();
            let mut open: HashMap<u32, (usize, String)> = HashMap::new();
            for_each_paragraph_mut(part, &mut |p| {
                for (_, end) in p.bookmark_ends() {
                    match end {
                        BookmarkEnd::Start(id, name) => {
                            open.insert(id, (ids.len(), name));
                        }
                        BookmarkEnd::End(id) => {
                            if let Some((start, name)) = open.remove(&id)
                                && taken.insert(name.to_lowercase())
                            {
                                ids[start] = Some(next);
                                ids.push(Some(next));
                                next += 1;
                                continue;
                            }
                        }
                        BookmarkEnd::Whole(_) => {}
                    }
                    ids.push(None);
                }
            });
            let mut ids = ids.into_iter();
            for_each_paragraph_mut(part, &mut |p| {
                let ends = p.take_out_bookmark_ends().into_iter();
                let ends = ends.filter_map(|(at, end)| {
                    let id = ids.next().flatten()?;
                    let end = match end {
                        BookmarkEnd::Start(_, name) => BookmarkEnd::Start(id, name),
                        _ => BookmarkEnd::End(id),
                    };
                    Some((at, end))
                });
                p.put_bookmark_ends(ends.collect());
                p.bookmarks.retain(|b| taken.insert(b.name.to_lowercase()));
            });
        }
    }
}

/// Bytes `[s, e)` of a paragraph are about to go: drop every bookmark both
/// of whose ends the deletion takes, a place marked strictly inside it too.
/// One end alone stays (the caller moves it to `s`): the bookmark goes on
/// in the text that is left.
pub(crate) fn drop_emptied(markers: &mut Vec<SourceMarker>, s: u32, e: u32) {
    let mut inside: Vec<(u32, Tag)> = markers
        .iter()
        .filter(|m| m.is_bookmark_end() && s <= m.at && m.at <= e)
        .flat_map(|m| tags(&m.xml).into_iter().map(|(_, t)| (m.at, t)))
        .collect();
    let mut started: HashMap<String, u32> = HashMap::new();
    let mut emptied: HashSet<String> = HashSet::new();
    crate::sort::by_key(&mut inside, |(at, _)| *at);
    for (at, tag) in inside {
        match tag {
            Tag::Start { id, .. } => {
                started.insert(id, at);
            }
            Tag::End { id } => {
                if let Some(from) = started.remove(&id)
                    && (from < at || (s < at && at < e))
                {
                    emptied.insert(id);
                }
            }
        }
    }
    if !emptied.is_empty() {
        let gone = |m: &SourceMarker| {
            m.is_bookmark_end() && tags(&m.xml).iter().any(|(_, t)| emptied.contains(t.id()))
        };
        markers.retain(|m| !gone(m));
    }
}

#[cfg(test)]
#[path = "bookmarks_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bookmark_edge_tests.rs"]
mod edge_tests;
