//! Issue #81 — Table of Contents.
//!
//! A TOC is a complex field (`TOC \o "1-3" \h \z \u`) whose RESULT is a
//! run of paragraphs — one per collected heading — rather than a string.
//! The engine represents it with the multi-paragraph field overlays
//! ([`crate::FieldSpan`]): a `Head` on the first result paragraph (the
//! `begin` + instruction + `separate`) and a `Tail` on the last (the
//! `end`). Every sibling paragraph between them belongs to the result.
//!
//! This module owns the model-level half of the feature:
//!
//! 1. **Regions** — [`DocumentTree::toc_regions`] pairs each Head with its
//!    Tail in the paragraphs of one list of blocks, the body's or a table
//!    cell's (document order, no index side table, so edits inside the
//!    result never desync it). Two regions may share a paragraph: a list
//!    begins where another one ends (issue #1171). One in a text box, a
//!    header or a note is a region of that story's tree (issue #1147).
//! 2. **Collection** — [`DocumentTree::toc_headings`] walks the paragraphs
//!    of the body and of its table cells outside every TOC. What is listed
//!    is the field's switches' to say ([`TocSwitches`]): the built-in
//!    heading styles (`\o`), outline levels (`\u`), custom styles (`\t`),
//!    `TC` fields in the text (`\f` / `\l`), all of it inside a bookmark
//!    (`\b`).
//! 3. **Regeneration** — [`DocumentTree::regenerate_tocs`] replaces each
//!    region with fresh entry paragraphs in the document's `toc 1..9`
//!    styles: the text, a right-aligned dot-leader tab at the column's
//!    right edge (unless the style has one), and the page number (supplied
//!    by the caller — the engine's layout post-pass resolves the pages from
//!    a real pagination) under a nested `PAGEREF` field on a `_Toc*`
//!    bookmark stamped on the heading; with `\h` the entry is a link there.
//! 4. **Insertion** — [`DocumentTree::insert_toc_at`] drops an empty TOC
//!    stub at the caret for the caller to regenerate.
//!
//! A table of figures (`TOC \h \z \c "Figure"`, issue #866) is the same
//! field listing captions instead of headings, in table cells too.
//!
//! The page of an entry is asked for by its [`TocPlace`]: the ordinal of its
//! paragraph among those outside every TOC, and a byte of it. Regeneration
//! only rewrites regions, so a place is the same before and after — which
//! is what lets the layout post-pass compare pages across rounds.

use crate::ReviewStamp;
use crate::captions::caption_field;
use crate::tab_stops;
use crate::text_input::{LINE_BREAK, is_break};
use crate::tracked::{mark_change, stamp_inserted};
use crate::{
    Block, BlockPath, BookmarkRange, DocumentTree, Field, FieldSpan, HiddenText, Hyperlink,
    LogicalPos, MAX_TABLE_NESTING, ObjectText, ParaProperties, Paragraph, PathStep, RevisionKind,
    StoryRef, TabKind, TabLeader, TabStop, TextDirection, TocSwitches, TypedField, VMergeRole,
    VisibleText, block_path_in, mutate_cell_blocks_in_top,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// One TOC region: blocks `first..=last` of one list of blocks hold the
/// result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocRegion {
    /// The steps into that list: none for the body's own, else the ones to a
    /// table cell ([`Self::path`]).
    pub home: Vec<PathStep>,
    /// The block of the Head paragraph.
    pub first: u32,
    /// The byte of that paragraph the field begins at.
    pub begin: u32,
    /// The block of the Tail paragraph (`== first` for a one-paragraph
    /// result, or when the Tail is missing).
    pub last: u32,
    /// Index of the Head overlay in the first paragraph's `fields`.
    pub field_index: usize,
    /// Index of the Tail overlay in the last paragraph's `fields` (`0` for an
    /// open region).
    pub tail_index: usize,
    /// The TOC field code.
    pub instruction: String,
    /// `false` when no matching Tail was found (the field's `end` was
    /// deleted). An open region is never regenerated: without its end
    /// the engine cannot tell the stale result from the user's own text,
    /// and regeneration must never drop content.
    pub closed: bool,
    /// Issue #1205 — its field is locked: it is never regenerated either.
    pub locked: bool,
    /// Issue #696 — the field `end`'s byte offset in the `last`
    /// paragraph (`0` for an open region).
    pub tail_end: u32,
    /// Issue #696 — the `last` paragraph's content from [`Self::tail_end`]
    /// on is DOCUMENT content, not result: the end sits at the start of a
    /// paragraph after the result (Word's shape — the result ends with the
    /// previous entry's paragraph mark, as when the empty closing
    /// paragraph was deleted and the end landed on the next heading), or
    /// text follows the end in its paragraph. Regeneration keeps that
    /// paragraph — text, style, overlays, mark — and it is collected as a
    /// heading like any body paragraph.
    pub tail_kept: bool,
}

impl TocRegion {
    /// Whether an update builds it anew.
    pub(crate) fn is_updated(&self) -> bool {
        self.closed && !self.locked
    }

    /// [`Self::is_updated`]: of every region, or `only` of the one that starts
    /// in that paragraph.
    fn is_updated_at(&self, only: Option<&BlockPath>) -> bool {
        self.is_updated() && only.is_none_or(|first| self.path(self.first) == *first)
    }

    /// Where the block `block` of its list is.
    pub fn path(&self, block: u32) -> BlockPath {
        block_path_in(&self.home, block)
    }

    /// Whether the byte `offset` of `block` of its list is in its result. In
    /// front of the `begin` and behind the `end` it is not.
    pub fn holds(&self, block: u32, offset: u32) -> bool {
        (self.first, self.begin) < (block, offset) && (block, offset) < (self.last, self.tail_end)
    }

    /// Whether the field ends at the start of a paragraph BEHIND its result,
    /// so that the result ends with a paragraph mark, as Word writes it.
    pub(crate) fn ends_behind(&self) -> bool {
        self.tail_kept && self.tail_end == 0 && self.last > self.first
    }

    /// The paragraph with the last entry.
    pub(crate) fn result_last(&self) -> u32 {
        self.last - u32::from(self.ends_behind())
    }
}

/// Where an entry's page number is read: the byte `offset` of the
/// `paragraph`-th paragraph outside every TOC
/// ([`DocumentTree::toc_places`] says where that is now).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TocPlace {
    pub paragraph: usize,
    /// From the start of the paragraph's own text: behind the closing mark
    /// of a TOC that ends in it.
    pub offset: u32,
}

/// One heading, caption or marked entry a TOC lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocHeading {
    pub place: TocPlace,
    /// The same place in the tree it was collected from.
    pub at: LogicalPos,
    /// 1-based TOC level.
    pub level: u8,
    /// Entry text (tabs / breaks folded to spaces, objects dropped).
    pub text: String,
    /// Issue #973 — the heading's number ([`DocumentTree::heading_number`]).
    pub number: Option<String>,
    /// The `_Toc*` bookmark its paragraph has, if any.
    pub bookmark: Option<String>,
    /// It reads right to left, and so does its entry.
    pub rtl: bool,
    /// A `TC` field may say so (`\n`).
    pub without_page: bool,
    /// The number the sequence of `\s` has there.
    pub sequence: Option<String>,
}

/// One synthesized entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub level: u8,
    pub text: String,
    /// Issue #973 — the heading's number, in front of the text.
    pub number: Option<String>,
    /// It ends with a page number (not for the levels of `\n`).
    pub shows_page: bool,
    /// `None` when no layout was available to resolve one.
    pub page: Option<String>,
    /// What stands in front of the page number: the chapter's and the sign
    /// between them (`\s`, `\d`).
    pub chapter: Option<String>,
    /// The `_Toc*` bookmark its page number, and its link (`\h`), refer to.
    pub anchor: Option<String>,
    pub rtl: bool,
}

/// Word's placeholder when a TOC collects nothing.
pub const NO_ENTRIES_TEXT: &str = "No table of contents entries found.";
/// Word's placeholder when a table of figures does.
pub const NO_FIGURES_TEXT: &str = "No table of figures entries found.";

/// Issue #973 — the text behind a heading's number starts at a multiple of
/// this (440, 880, 1320 for `1`, `1.1`, `1.1.1`, as Word writes it at 11 pt).
const TOC_NUMBER_STOP_TWIPS: i32 = 440;
/// The room one character of the number is given. The text of an entry is
/// never measured here; a stop in front of the pen would send the tab on to
/// the page number's stop, dots and all.
const TOC_NUMBER_CHAR_TWIPS: i32 = 120;

/// `true` for the Head of a multi-paragraph `TOC` field. Other
/// multi-paragraph fields (a long `IF`, a citation `ADDIN`) keep their
/// Head/Tail overlays for the round-trip but are never regenerated.
fn is_toc_head(f: &Field) -> bool {
    f.span == Some(FieldSpan::Head) && f.keyword() == "TOC"
}

/// `true` when a bookmark name is a TOC heading anchor.
pub fn is_toc_bookmark(name: &str) -> bool {
    name.starts_with("_Toc")
}

/// 1-based level of a built-in heading style addressed by id or name
/// (`Heading1`, `heading 1`, `Heading 1`). Word's stock heading styles
/// carry `<w:outlineLvl>`; this fallback covers stylesheets (and
/// engine-created documents) that reference them without defining them.
pub(crate) fn heading_style_level(id_or_name: &str) -> Option<u8> {
    let s: String = id_or_name
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let n = s.strip_prefix("heading")?.parse::<u8>().ok()?;
    (1..=9).contains(&n).then_some(n)
}

/// The 1-based outline level of `p`'s own `<w:outlineLvl>`; `None` when it
/// has none or names body text (9).
fn direct_heading_level(p: &Paragraph) -> Option<u8> {
    p.direct_overrides
        .outline_level
        .filter(|l| *l < 9)
        .map(|l| l + 1)
}

/// Issue #628 — [`DocumentTree::outline_heading_level`] for a walk over
/// every paragraph of `doc` (the accessibility mirror runs one per
/// keystroke): the style half — a cascade resolution — is computed once
/// per style id.
pub struct HeadingLevels<'d> {
    doc: &'d DocumentTree,
    /// By style id; `""` stands for "no style".
    by_style: RefCell<HashMap<String, Option<u8>>>,
}

impl<'d> HeadingLevels<'d> {
    pub fn of(doc: &'d DocumentTree) -> Self {
        Self {
            doc,
            by_style: RefCell::new(HashMap::new()),
        }
    }

    /// The 1-based heading level of `p`, or `None` for body text.
    pub fn level(&self, p: &Paragraph) -> Option<u8> {
        if let Some(direct) = direct_heading_level(p) {
            return Some(direct);
        }
        let key = p.style_id.as_deref().unwrap_or_default();
        if let Some(level) = self.by_style.borrow().get(key) {
            return *level;
        }
        let level = self.doc.style_heading_level(p.style_id.as_deref());
        self.by_style.borrow_mut().insert(key.to_owned(), level);
        level
    }
}

/// Fold a heading paragraph's text into entry text (tabs, breaks and
/// form feeds become spaces, a symbol or a formula reads as its text, the
/// other objects vanish, edges trimmed) — the TOC entry text, and (issue
/// #360) the PDF outline entry title.
/// Issue #857 — the text a reader sees: a table of contents never prints
/// what its heading hides.
pub fn entry_text(p: &Paragraph, hidden: &HiddenText<'_>) -> String {
    entry_text_of(p, (hidden, &hidden.visible(p)), 0, Kept::default())
}

/// [`entry_text`] of the paragraph `p` at `path` of `doc`, the tree `hidden`
/// is of: a table style may hide the text of a cell.
pub(crate) fn entry_text_at(
    doc: &DocumentTree,
    path: &BlockPath,
    p: &Paragraph,
    hidden: &HiddenText<'_>,
) -> String {
    hidden.reading_at(doc, path, |here| entry_text(p, here))
}

/// [`entry_text`] of a part of `p` as `shown` shows it under the rules of its
/// place: the visible bytes `from` up to `to`.
pub(crate) fn entry_text_between(
    p: &Paragraph,
    shown: (&HiddenText<'_>, &VisibleText<'_>),
    from: u32,
    to: u32,
) -> String {
    entry_text_within(p, shown, (from, to), Kept::default())
}

/// What stays as it is in the text of an entry instead of a space.
#[derive(Clone, Copy, Default)]
struct Kept {
    tabs: bool,
    /// Line breaks; a page or a column never breaks inside an entry.
    breaks: bool,
}

/// [`entry_text`] of `p` as `shown` shows it, from the visible byte `from`.
fn entry_text_of(
    p: &Paragraph,
    shown: (&HiddenText<'_>, &VisibleText<'_>),
    from: u32,
    kept: Kept,
) -> String {
    entry_text_within(p, shown, (from, u32::MAX), kept)
}

fn entry_text_within(
    p: &Paragraph,
    (here, shown): (&HiddenText<'_>, &VisibleText<'_>),
    (from, to): (u32, u32),
    kept: Kept,
) -> String {
    let p = shown.paragraph(p);
    let to = p.text.len().min(to as usize);
    let text = here.displayed_with_objects(&p, from as usize, to, ObjectText::Left);
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' if !kept.tabs => out.push(' '),
            LINE_BREAK if kept.breaks => out.push(ch),
            c if is_break(c) => out.push(' '),
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// What a paragraph style means to a TOC.
#[derive(Clone, Copy, Default)]
struct StyleLevels {
    /// `\t` names it.
    custom: Option<u8>,
    /// It is the built-in `heading N`.
    heading: Option<u8>,
    outline: Option<u8>,
}

/// The levels a TOC gives the paragraphs of a document. A style is resolved
/// once: a table has many paragraphs of one.
struct TocLevels<'d> {
    doc: &'d DocumentTree,
    switches: &'d TocSwitches,
    /// By style id; `""` stands for "no style".
    by_style: RefCell<HashMap<String, StyleLevels>>,
}

impl<'d> TocLevels<'d> {
    fn of(doc: &'d DocumentTree, switches: &'d TocSwitches) -> Self {
        Self {
            doc,
            switches,
            by_style: RefCell::default(),
        }
    }

    fn style(&self, id: Option<&str>) -> StyleLevels {
        let key = id.unwrap_or_default();
        if let Some(known) = self.by_style.borrow().get(key) {
            return *known;
        }
        let style = id.and_then(|id| self.doc.styles.get(id));
        let called = |name: &str| {
            [id, style.map(|s| s.name.as_str())]
                .into_iter()
                .flatten()
                .any(|n| n.eq_ignore_ascii_case(name))
        };
        let custom = &self.switches.custom_styles;
        let of = StyleLevels {
            custom: custom.iter().find(|(name, _)| called(name)).map(|c| c.1),
            /* An id nothing defines is the built-in style it is named after. */
            heading: style
                .map(|s| s.name.as_str())
                .or(id)
                .and_then(heading_style_level),
            outline: self.doc.style_heading_level(id),
        };
        self.by_style.borrow_mut().insert(key.to_owned(), of);
        of
    }

    /// The 1-based level of `p`; `None` when this TOC does not list it. A
    /// style `\t` names has the level it says. Then `\u` asks for the
    /// outline level, the paragraph's own before its style's, and `\o` for
    /// the built-in heading styles: a style only based on one of them has
    /// its outline level, but is none. The range of `\o` holds for both.
    fn level(&self, p: &Paragraph) -> Option<u8> {
        let style = self.style(p.style_id.as_deref());
        if style.custom.is_some() {
            return style.custom;
        }
        let sw = self.switches;
        let outline = direct_heading_level(p).or(style.outline);
        let outline = outline.filter(|_| sw.use_outline_levels);
        let heading = style.heading.filter(|_| sw.outline_levels.is_some());
        let (lo, hi) = sw.outline_levels.unwrap_or((1, 9));
        let mut levels = [outline, heading].into_iter().flatten();
        levels.find(|level| (lo..=hi).contains(level))
    }
}

/// Whether `range` covers something of the bytes `from..to` of the paragraph
/// at `path`, or the place itself when they are none.
fn covers(range: &BookmarkRange, path: &BlockPath, from: u32, to: u32) -> bool {
    let before = |a: (&BlockPath, u32), b: (&BlockPath, u32)| {
        a.0.cmp_doc_order(b.0).then(a.1.cmp(&b.1)).is_lt()
    };
    let start = (&range.start.path, range.start.offset);
    let end = (&range.end.path, range.end.offset);
    if from == to {
        return !before((path, to), start) && !before(end, (path, from));
    }
    before(start, (path, to)) && before((path, from), end)
}

/// Every cell of `table`, the table at `path`, with the steps into it. What
/// another cell is merged over is not shown: nothing in it is listed or
/// brought up to date.
fn shown_cells<'d>(
    table: &'d crate::Table,
    path: &BlockPath,
) -> impl Iterator<Item = (BlockPath, &'d [Block])> {
    let rows = (0u32..).zip(&table.rows);
    let cells = rows.flat_map(|(row, cells)| (0u32..).zip(&cells.cells).map(move |c| (row, c)));
    cells
        .filter(|(_, (_, cell))| cell.props.v_merge != VMergeRole::Continue)
        .map(|(row, (col, cell))| {
            let home = path.clone().push(PathStep::Cell { row, col });
            (home, cell.blocks.as_slice())
        })
}

/// The TOC regions of the blocks `home` leads into, and of the tables among
/// them, in document order.
fn regions_in(
    blocks: &mut dyn Iterator<Item = &Block>,
    home: &BlockPath,
    depth: u32,
    out: &mut Vec<TocRegion>,
) {
    /* The fields that have begun, a TOC by its place in `out`. */
    let mut open: Vec<Option<usize>> = Vec::new();
    for (b, block) in (0u32..).zip(blocks) {
        let p = match block {
            Block::Paragraph(p) => p,
            Block::Table(t) => {
                /* A table never sits inside a TOC result; stop rather than
                swallow it. */
                open.clear();
                if depth < MAX_TABLE_NESTING {
                    let at = home.clone().push(PathStep::Block(b));
                    for (cell, blocks) in shown_cells(t, &at) {
                        regions_in(&mut blocks.iter(), &cell, depth + 1, out);
                    }
                }
                continue;
            }
        };
        if p.fields.iter().all(Field::is_local) {
            continue;
        }
        let len = p.text.len() as u32;
        for (at, i) in p.field_ends() {
            let (f, at) = (&p.fields[i], at.min(len));
            if is_toc_head(f) {
                /* One that has not ended when another begins has lost
                its end. */
                open.retain(Option::is_none);
                open.push(Some(out.len()));
                out.push(TocRegion {
                    home: home.steps.clone(),
                    first: b,
                    begin: at,
                    last: b,
                    field_index: i,
                    tail_index: 0,
                    instruction: f.instruction.clone(),
                    closed: false,
                    locked: f.is_locked(),
                    tail_end: 0,
                    tail_kept: false,
                });
            } else if f.span == Some(FieldSpan::Head) {
                open.push(None);
            } else if let Some(Some(n)) = open.pop() {
                let r = &mut out[n];
                r.last = b;
                r.tail_index = i;
                r.closed = true;
                r.tail_end = at;
                r.tail_kept = at < len || at == 0 && b > r.first;
            }
        }
    }
}

/// The paragraphs of the blocks `home` leads into, and of the tables among
/// them, that are outside every one of `regions` ([`DocumentTree::toc_content`]).
fn content_in<'d>(
    blocks: &mut dyn Iterator<Item = &'d Block>,
    home: &BlockPath,
    regions: &[TocRegion],
    depth: u32,
    out: &mut Vec<Content<'d>>,
) {
    let here: Vec<&TocRegion> = regions.iter().filter(|r| r.home == home.steps).collect();
    for (b, block) in (0u32..).zip(blocks) {
        let path = home.clone().push(PathStep::Block(b));
        /* Where two meet in it, the second decides: what stands in front
        of a list in its first paragraph is not listed. */
        let region = here.iter().rfind(|r| r.first <= b && b <= r.last);
        match (block, region) {
            (Block::Paragraph(p), None) => out.push((path, 0, p)),
            (Block::Paragraph(p), Some(r)) => {
                if b == r.last && r.tail_kept && p.text.len() as u32 > r.tail_end {
                    out.push((path, r.tail_end, p));
                }
            }
            (Block::Table(t), _) if depth < MAX_TABLE_NESTING => {
                for (cell, blocks) in shown_cells(t, &path) {
                    content_in(&mut blocks.iter(), &cell, regions, depth + 1, out);
                }
            }
            (Block::Table(_), _) => {}
        }
    }
}

/// A paragraph a TOC can list: `(where it is, the byte its own text starts
/// at, it)`.
type Content<'d> = (BlockPath, u32, &'d Paragraph);

impl DocumentTree {
    /// Every TOC region of the body, table cells included, in document order.
    pub fn toc_regions(&self) -> Vec<TocRegion> {
        let mut out = Vec::new();
        regions_in(&mut self.blocks.iter(), &BlockPath::default(), 0, &mut out);
        out
    }

    /// Every story that holds a TOC, with its regions there: the order of
    /// [`Self::stories`], so from behind a text box comes before the paragraph
    /// it stands in.
    fn stories_with_tocs(&self) -> Vec<(StoryRef, Vec<TocRegion>)> {
        let mut out = Vec::new();
        for (at, blocks) in self.stories() {
            let mut regions = Vec::new();
            let mut blocks = blocks.into_iter();
            regions_in(&mut blocks, &BlockPath::default(), 0, &mut regions);
            if !regions.is_empty() {
                out.push((at, regions));
            }
        }
        out
    }

    /// The switches of every TOC that is updated, or `only` of the one of the
    /// body that starts in that paragraph.
    fn updated_tocs(&self, only: Option<&BlockPath>) -> Vec<TocSwitches> {
        let stories = match only {
            Some(_) => vec![(StoryRef::body(), self.toc_regions())],
            None => self.stories_with_tocs(),
        };
        let regions = stories.into_iter().flat_map(|(_, regions)| regions);
        let updated = regions.filter(|r| r.is_updated_at(only));
        updated.map(|r| Self::toc_switches_of(&r)).collect()
    }

    /// Whether a TOC stands anywhere, in any story.
    pub fn has_toc(&self) -> bool {
        !self.stories_with_tocs().is_empty()
    }

    /// The paragraphs OUTSIDE every TOC result, table cells included, in
    /// document order: what a [`TocPlace`] counts. Issue #696 — a region's
    /// kept Tail paragraph ([`TocRegion::tail_kept`]) counts when text
    /// follows the end: before a regeneration the paragraph may still hold
    /// the old result's tail ("entry⟨end⟩Heading"), after it the heading is a
    /// paragraph of its own; both are ONE place.
    fn toc_content(&self) -> Vec<Content<'_>> {
        let mut out = Vec::with_capacity(self.blocks.len());
        let (home, regions) = (BlockPath::default(), self.toc_regions());
        content_in(&mut self.blocks.iter(), &home, &regions, 0, &mut out);
        out
    }

    /// Whether `p` reads right to left: its own direction, else its style's.
    fn reads_rtl(&self, p: &Paragraph) -> bool {
        let direction = p
            .props
            .direction
            .or_else(|| self.style_cascade().direction(p.style_id.as_deref()));
        direction == Some(TextDirection::Rtl)
    }

    /// The 1-based outline level the paragraph style `style_id` gives: the
    /// style cascade's `<w:outlineLvl>`, else the built-in `heading N`
    /// name, by id or by `<w:name>` (Word writes the English built-in name
    /// whatever its UI language, so a localized heading — id `berschrift1`,
    /// `Titre1`, `1` — is found by name). `None` for body text.
    pub fn style_heading_level(&self, style_id: Option<&str>) -> Option<u8> {
        self.resolve_style_cascade(style_id)
            .outline_level
            .filter(|l| *l < 9)
            .map(|l| l + 1)
            .or_else(|| style_id.and_then(heading_style_level))
            .or_else(|| heading_style_level(&self.styles.get(style_id?)?.name))
    }

    /// Issue #360 — the 1-based outline level of `p` as a document
    /// heading, for the PDF outline and tagging (`H1`–`H6`), the HTML
    /// export and the accessibility mirror: the direct `<w:outlineLvl>`,
    /// else [`Self::style_heading_level`] — every source a
    /// `TOC \o "1-9" \u` collects. `None` for body text (outline level 9 /
    /// unset). A walk over the whole document takes [`HeadingLevels`].
    pub fn outline_heading_level(&self, p: &Paragraph) -> Option<u8> {
        direct_heading_level(p).or_else(|| self.style_heading_level(p.style_id.as_deref()))
    }

    /// Issue #973 — the number the heading `p` shows (`2.1`), for whatever
    /// lists headings by their text: the table of contents, the PDF
    /// outline. A bullet is no number, and one that is hidden (#916) is not
    /// shown there either.
    pub fn heading_number(&self, p: &Paragraph, hidden: &HiddenText<'_>) -> Option<String> {
        let level = self.numbering.level_of(p)?;
        if level.num_fmt == crate::numbering::NumFmt::Bullet {
            return None;
        }
        let number = hidden.marker(p).filter(|m| !m.is_empty())?;
        Some(number.to_string())
    }

    /// What a TOC with `switches` lists, in document order, each paragraph's
    /// heading in front of the entries marked in it. Paragraphs inside any
    /// TOC region never contribute; empty headings are skipped (Word
    /// parity).
    pub fn toc_headings(&self, switches: &TocSwitches) -> Vec<TocHeading> {
        let scope = match &switches.bookmark {
            None => None,
            Some(name) => match self.bookmark(name) {
                Some((story, range)) if story.is_body() => Some(range),
                /* Nothing is marked, nothing is listed. */
                _ => return Vec::new(),
            },
        };
        let in_scope = |path: &BlockPath, from: u32, to: u32| {
            scope
                .as_ref()
                .is_none_or(|range| covers(range, path, from, to))
        };
        let kept = Kept {
            tabs: switches.keep_tabs,
            breaks: switches.keep_breaks,
        };
        let hidden = self.hidden_text();
        let levels = TocLevels::of(self, switches);
        let numbers = match &switches.sequence {
            Some(name) => self.sequence_numbers(name),
            None => Vec::new(),
        };
        /* The last one in front of the byte `to`. */
        let number_at = |path: &BlockPath, to: u32| {
            let before = |(at, _): &(LogicalPos, String)| {
                let order = at.path.cmp_doc_order(path);
                order.then(at.offset.cmp(&to)).is_lt()
            };
            let passed = numbers.partition_point(before).checked_sub(1)?;
            Some(numbers[passed].1.clone())
        };
        let mut out = Vec::new();
        for (paragraph, (path, start, p)) in self.toc_content().into_iter().enumerate() {
            let entry = |at: u32, level: u8, text: String| TocHeading {
                place: TocPlace {
                    paragraph,
                    offset: at - start,
                },
                at: LogicalPos::new(path.clone(), at),
                level,
                text,
                number: None,
                bookmark: p
                    .bookmarks
                    .iter()
                    .find(|b| is_toc_bookmark(&b.name))
                    .map(|b| b.name.clone()),
                rtl: self.reads_rtl(p),
                without_page: false,
                sequence: number_at(&path, at),
            };
            let listed = match &switches.captions {
                Some(c) => caption_field(p, &c.label)
                    .filter(|f| f.end > start)
                    .map(|number| (1, if c.with_number { start } else { number.end })),
                None => levels.level(p).map(|level| (level, start)),
            };
            if let Some((level, from)) = listed
                && in_scope(&path, start, p.text.len() as u32)
            {
                let text = hidden.reading_at(self, &path, |here| {
                    let shown = here.visible(p).without_deleted(p);
                    let from = shown.to_visible(p.snap_offset(from));
                    entry_text_of(p, (here, &shown), from, kept)
                });
                if !text.is_empty() {
                    out.push(TocHeading {
                        number: self.heading_number(p, &hidden),
                        /* A heading counts its own chapter. */
                        sequence: number_at(&path, u32::MAX),
                        ..entry(start, level, text)
                    });
                }
            }
            let Some(marked) = &switches.marked else {
                continue;
            };
            for tc in p.tc_fields() {
                let (lo, hi) = marked.levels;
                if tc.at >= start
                    && tc.list.eq_ignore_ascii_case(&marked.list)
                    && (lo..=hi).contains(&tc.level)
                    && in_scope(&path, tc.at, tc.at)
                {
                    out.push(TocHeading {
                        without_page: tc.without_page,
                        ..entry(tc.at, tc.level, tc.text)
                    });
                }
            }
        }
        out
    }

    /// Every place a TOC that can be regenerated reads a page number from,
    /// with the position it has in this tree.
    pub fn toc_places(&self, only: Option<&BlockPath>) -> BTreeMap<TocPlace, LogicalPos> {
        self.updated_tocs(only)
            .iter()
            .flat_map(|sw| self.toc_headings(sw))
            .map(|h| (h.place, h.at))
            .collect()
    }

    /// Regenerate every TOC region. `page_of` supplies the displayed page
    /// number of a place (the engine's layout post-pass, over
    /// [`Self::toc_places`]). Returns the new tree and whether anything changed —
    /// a TOC whose regenerated result equals its current one is left
    /// byte-stable (no dirtying). Issue #1147 — a TOC lists the document
    /// wherever it stands: in a cell, a text box, a header, a note.
    ///
    /// Issue #696 — only the RESULT is replaced, never what shares its
    /// boundary paragraphs: text before the field's `begin` keeps its
    /// formatting and overlays (the paragraph is split there, not copied
    /// as a string), content after the `end` stays its own paragraph with
    /// its own style, properties and mark ([`TocRegion::tail_kept`]), and
    /// bookmarks that lived inside the old result move to the start of the
    /// new one (a REF / PAGEREF / link elsewhere may target them).
    pub fn regenerate_tocs(
        &self,
        page_of: &dyn Fn(TocPlace) -> Option<String>,
    ) -> (DocumentTree, bool) {
        self.regenerate_tocs_at(None, page_of)
    }

    /// [`Self::regenerate_tocs`], or of the regions only the one of the body that
    /// starts in the paragraph `only` (issue #1218: a new list leaves the others
    /// as they are).
    pub fn regenerate_tocs_at(
        &self,
        only: Option<&BlockPath>,
        page_of: &dyn Fn(TocPlace) -> Option<String>,
    ) -> (DocumentTree, bool) {
        self.with_updated_tocs(only, &|doc, tree, n| {
            let r = tree.toc_regions().into_iter().nth(n);
            let r = r.filter(|r| r.is_updated_at(only))?;
            let sw = Self::toc_switches_of(&r);
            tree.with_toc_rebuilt(n, &sw, &doc.toc_entries(&sw, page_of))
        })
    }

    /// The document with every TOC as `update` makes it, and whether anything
    /// changed. `update` gets the document so far, the tree of the story the TOC
    /// stands in, on a page as wide as the story, and the number of its region
    /// there; `None` leaves the TOC as it is.
    pub(crate) fn with_updated_tocs(
        &self,
        only: Option<&BlockPath>,
        update: &dyn Fn(&Self, &Self, usize) -> Option<Self>,
    ) -> (DocumentTree, bool) {
        let mut stories = self.stories_with_tocs();
        if only.is_some() {
            stories.retain(|(at, _)| at.is_body());
        }
        if stories.is_empty() {
            return (self.clone(), false);
        }
        let (mut doc, mut changed) = self.with_toc_bookmarks(only);
        /* Last first, so what is in front keeps its place. Each is taken from
        the tree as it is by then: the one behind it may begin in its last
        paragraph. */
        for (at, regions) in stories.into_iter().rev() {
            for n in (0..regions.len()).rev() {
                let next = match at.is_body() {
                    true => update(&doc, &doc, n),
                    false => doc
                        .story_tree_on_page(&at)
                        .and_then(|tree| update(&doc, &tree, n))
                        .and_then(|tree| doc.with_story_edit(&at, &tree)),
                };
                if let Some(next) = next {
                    doc = next;
                    changed = true;
                }
            }
        }
        (doc, changed)
    }

    /// The TOC `n` of this tree with a result that shows `entries`; `None` when
    /// it does already.
    pub(crate) fn with_toc_rebuilt(
        &self,
        n: usize,
        sw: &TocSwitches,
        entries: &[TocEntry],
    ) -> Option<Self> {
        let region = |doc: &DocumentTree| doc.toc_regions().into_iter().nth(n);
        let mut doc = self.clone();
        let mut r = region(&doc)?;
        /* Text after the `end` in its paragraph becomes a paragraph of
        its own first (the result then ends with a paragraph mark, as
        Word writes it), so the replacement below never glues it to an
        entry. The content ordinal does not move. */
        let shares = doc.toc_shares_its_last_mark(&r);
        let split = r.tail_kept && !r.ends_behind();
        if split {
            doc = doc.split_off_toc_tail(&r);
            r = region(&doc).unwrap_or(r);
        }
        let result_last = r.result_last();
        let (styled, styles) = doc.with_toc_styles(sw, entries);
        let mut fresh = styled.toc_result_paragraphs(&r, sw, entries, shares, &styles);
        let old = doc.toc_paragraphs(&r, result_last);
        let as_it_was = styled.styles.len() == doc.styles.len();
        if !split && as_it_was && same_result(&old, &fresh) {
            return None;
        }
        /* A table inserted in review mode stays recorded. */
        if let Some((author, date)) = inserted_by(&old) {
            for p in fresh.iter_mut() {
                record_inserted(p, &author, &date, true);
            }
        }
        let removed = result_last - r.first + 1;
        let inserted = fresh.len() as u32;
        let mut doc = styled;
        doc.put_paragraphs(&r.home, r.first, removed, fresh)?;
        /* Issue #152 — the result grew / shrank: blocks after it
        moved, anchors inside it land on the fresh result (an anchor
        in the kept prefix keeps its offset: the prefix leads the
        first fresh paragraph). */
        doc.remap_block_splice(&r.home, r.first, removed, inserted);
        Some(doc)
    }

    /// `new` in the place of the `removed` blocks from `at` on in the list of
    /// blocks `home` leads into; `None` when there is no such list.
    pub(crate) fn put_paragraphs(
        &mut self,
        home: &[PathStep],
        at: u32,
        removed: u32,
        new: Vec<Paragraph>,
    ) -> Option<()> {
        let new = new.into_iter().map(Block::Paragraph);
        let (at, removed) = (at as usize, removed as usize);
        if home.is_empty() {
            let mut blocks = self.blocks.clone();
            for _ in 0..removed {
                blocks.remove(at);
            }
            for (k, block) in new.enumerate() {
                blocks.insert(at + k, block);
            }
            self.blocks = blocks;
            return Some(());
        }
        mutate_cell_blocks_in_top(&mut self.blocks, home, |blocks| {
            let at = at.min(blocks.len());
            let end = (at + removed).min(blocks.len());
            blocks.splice(at..end, new);
        })
    }

    /// Every heading listed by the TOCs that are updated (`only`: the one of the
    /// body that starts in that paragraph) has its bookmark; whether one was
    /// missing.
    fn with_toc_bookmarks(&self, only: Option<&BlockPath>) -> (DocumentTree, bool) {
        /* An entry's page number and its link refer to a `_Toc*` bookmark:
        stamp one on every collected heading that lacks it. Deterministic
        names so a second regeneration is a no-op. Issue #697 — only for the
        TOCs that are updated (an open region is never rebuilt, so stamping
        its headings would only dirty them), and a name is new only when no
        paragraph ANYWHERE holds it (cells, headers, footers, notes, text
        boxes — a duplicate name in the saved file otherwise). */
        let mut doc = self.clone();
        let mut changed = false;
        let mut taken = self.bookmark_names();
        let mut next_id: u64 = 1;
        for sw in self.updated_tocs(only) {
            for h in doc.toc_headings(&sw) {
                let marked = |p: &Paragraph| p.bookmarks.iter().any(|b| is_toc_bookmark(&b.name));
                if doc.paragraph_at_path(&h.at.path).is_none_or(marked) {
                    continue;
                }
                let name = loop {
                    let cand = format!("_Toc{}", 100_000_000 + next_id);
                    next_id += 1;
                    if !taken.contains(&cand) {
                        break cand;
                    }
                };
                taken.insert(name.clone());
                let stamped = doc.with_paragraph(&h.at.path, |p| {
                    p.bookmarks.push(crate::Bookmark { name, id: None });
                });
                if let Some(stamped) = stamped {
                    doc = stamped;
                    changed = true;
                }
            }
        }
        (doc, changed)
    }

    /// What a TOC with `sw` lists now.
    pub(crate) fn toc_entries(
        &self,
        sw: &TocSwitches,
        page_of: &dyn Fn(TocPlace) -> Option<String>,
    ) -> Vec<TocEntry> {
        self.toc_headings(sw)
            .into_iter()
            .map(|h| {
                let shows_page = !h.without_page && sw.shows_page_number(h.level);
                let sign = sw.sequence_separator.as_deref().unwrap_or("-");
                TocEntry {
                    level: h.level,
                    shows_page,
                    page: shows_page.then(|| page_of(h.place)).flatten(),
                    chapter: h.sequence.map(|number| format!("{number}{sign}")),
                    anchor: h.bookmark,
                    text: h.text,
                    number: h.number,
                    rtl: h.rtl,
                }
            })
            .collect()
    }

    /// This tree with the styles of `entries`, Word's own where the document
    /// defines none (issue #146), and the id of each level's.
    pub(crate) fn with_toc_styles(
        &self,
        sw: &TocSwitches,
        entries: &[TocEntry],
    ) -> (DocumentTree, BTreeMap<u8, String>) {
        let mut styled = self.clone();
        let mut styles: BTreeMap<u8, String> = BTreeMap::new();
        for e in entries {
            if styles.contains_key(&e.level) {
                continue;
            }
            let (next, id) = styled.with_style_for(&match &sw.captions {
                Some(_) => "TableofFigures".to_owned(),
                None => format!("TOC{}", e.level),
            });
            styled = next;
            styles.insert(e.level, id);
        }
        (styled, styles)
    }

    /// The paragraphs of `r` up to its block `last`.
    pub(crate) fn toc_paragraphs(&self, r: &TocRegion, last: u32) -> Vec<&Paragraph> {
        (r.first..=last)
            .filter_map(|b| self.paragraph_at_path(&r.path(b)))
            .collect()
    }

    /// Whether the TOC `n` of this tree shows `entries` already.
    pub(crate) fn toc_shows(
        &self,
        n: usize,
        sw: &TocSwitches,
        entries: &[TocEntry],
        styles: &BTreeMap<u8, String>,
    ) -> bool {
        let region = |doc: &DocumentTree| {
            let found = doc.toc_regions().into_iter().nth(n);
            found.filter(TocRegion::is_updated)
        };
        let Some(r) = region(self) else {
            return false;
        };
        let doc = match r.tail_kept && !r.ends_behind() {
            true => self.split_off_toc_tail(&r),
            false => self.clone(),
        };
        region(&doc).is_some_and(|r| {
            let fresh = doc.toc_result_paragraphs(&r, sw, entries, true, styles);
            same_result(&doc.toc_paragraphs(&r, r.result_last()), &fresh)
        })
    }

    /// Whether the paragraph with the last entry of `r` is the document's too:
    /// the field ends inside it, or a section does with it. Such a paragraph
    /// stays when the entries change.
    pub(crate) fn toc_shares_its_last_mark(&self, r: &TocRegion) -> bool {
        let last = self.paragraph_at_path(&r.path(r.result_last()));
        !r.ends_behind() || last.is_some_and(|p| p.section_end.is_some())
    }

    /// Issue #696 — split region `r`'s Tail paragraph at the field `end`: the
    /// left half keeps the result's tail (and the Head when the region is one
    /// paragraph), the right half — the paragraph's original mark, style and
    /// properties, every overlay from the end on — becomes a paragraph of its
    /// own that starts with the Tail and has the paragraph's bookmarks (the
    /// heading's `_Toc*` target lives there).
    fn split_off_toc_tail(&self, r: &TocRegion) -> DocumentTree {
        let mut doc = self.clone();
        let at = r.path(r.last);
        let Some(p) = self.paragraph_at_path(&at) else {
            return doc;
        };
        let (mut left, mut right) = p.split_beside_end(r.tail_end, r.tail_index);
        right.bookmarks = std::mem::take(&mut left.bookmarks);
        if (doc.put_paragraphs(&r.home, r.last, 1, vec![left, right])).is_some() {
            doc.remap_paragraph_split(&at, r.tail_end);
        }
        doc
    }

    /// Every bookmark name a paragraph anywhere holds — the body at every
    /// table depth, headers, footers, notes and text-box stories.
    fn bookmark_names(&self) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        collect_bookmark_names(self.blocks.iter(), &mut out, 0);
        for blocks in self.headers.values().chain(self.footers.values()) {
            collect_bookmark_names(blocks.iter(), &mut out, 0);
        }
        for n in self
            .footnote_stories
            .values()
            .chain(self.endnote_stories.values())
        {
            collect_bookmark_names(n.body.iter(), &mut out, 0);
        }
        out
    }

    /// Build the paragraphs that replace blocks `r.first..=result_last` of
    /// region `r`: one per entry (Word's placeholder when there is none),
    /// with the field's ends re-attached. Issue #696 — the pieces outside
    /// the result travel with their overlays through `split_at` / `concat`:
    /// the first paragraph's text before the `begin` leads the first entry
    /// (the entry's paragraph properties win — its mark is the result's),
    /// and the old result's last mark (a section break, a trailing block
    /// envelope; for a result ending inside its paragraph, the paragraph
    /// mark after the `end`) ends the last entry. Bookmarks the old result
    /// held move to its start. `shares`: [`Self::toc_shares_its_last_mark`].
    fn toc_result_paragraphs(
        &self,
        r: &TocRegion,
        sw: &TocSwitches,
        entries: &[TocEntry],
        shares: bool,
        styles: &BTreeMap<u8, String>,
    ) -> Vec<Paragraph> {
        let para = |b: u32| match self.paragraph_at_path(&r.path(b)) {
            Some(p) => p.clone(),
            None => self.new_paragraph(),
        };
        /* The old result, and the source form of the region's own ends. */
        let mut old: Vec<Paragraph> = (r.first..=r.result_last()).map(para).collect();
        let last = old.len() - 1;
        let (was_first, was_last) = (old[0].clone(), old[last].clone());
        let source = |p: &Paragraph, i: usize| p.fields.get(i).and_then(|f| f.source.clone());
        let begin = source(&old[0], r.field_index);
        let end = (!r.tail_kept).then(|| source(&old[last], r.tail_index));
        /* Cut the outside pieces off both ends: what stands in front of the
        `begin`, and what follows the `end`. */
        let (prefix, _) = old[0].split_beside_end(r.begin, r.field_index);
        let (inner, mark) = match end {
            Some(_) => old[last].split_beside_end(r.tail_end, r.tail_index + 1),
            None => old[last].split_beside_end(old[last].text.len() as u32, usize::MAX),
        };
        old[last] = inner;
        old[0] = old[0].split_at(r.begin).1;
        let (moved_bookmarks, moved_markers) = result_bookmarks(&old);

        let mut paras = self.toc_entry_paragraphs(r, sw, entries, styles);
        /* The first paragraph: the kept prefix, then the first entry. */
        let prefix_len = prefix.text.len() as u32;
        /* A kept piece joins a fresh entry, which keeps its look. */
        let mut p0 = prefix.concat(&paras[0]).with_look_of(&paras[0]);
        p0.fields.push(Field {
            start: prefix_len,
            end: p0.text.len() as u32,
            instruction: r.instruction.clone(),
            span: Some(FieldSpan::Head),
            source: begin,
        });
        for b in moved_bookmarks {
            if !p0.bookmarks.iter().any(|x| x.name == b.name) {
                p0.bookmarks.push(b);
            }
        }
        if !moved_markers.is_empty() {
            let len = p0.text.len() as u32;
            let markup = p0.source_markup.get_or_insert_with(|| {
                Box::new(crate::SourceMarkup {
                    text_len: len,
                    ..Default::default()
                })
            });
            let at = markup
                .markers
                .iter()
                .position(|m| m.at > prefix_len)
                .unwrap_or(markup.markers.len());
            for (k, mut m) in moved_markers.into_iter().enumerate() {
                m.at = prefix_len;
                markup.markers.insert(at + k, m);
            }
        }
        paras[0] = p0;
        /* The last paragraph: the last entry (and the Tail when the result
        does not end with a mark), then the old result's last mark. */
        let n = paras.len();
        if let Some(source) = end {
            let end = paras[n - 1].text.len() as u32;
            paras[n - 1].fields.push(Field {
                start: 0,
                end,
                instruction: String::new(),
                span: Some(FieldSpan::Tail),
                source,
            });
        }
        paras[n - 1] = paras[n - 1].concat(&mark).with_look_of(&paras[n - 1]);
        /* Issue #1095 — a paragraph with text of the document in it is still
        the one it was: its mark, and what the file calls it. */
        if prefix_len > 0 {
            paras[0].keep_attachments_of(&was_first);
        }
        if shares && (n > 1 || prefix_len == 0) {
            let last = &mut paras[n - 1];
            last.keep_attachments_of(&was_last);
            let named = old.len() == 1 && prefix_len > 0;
            last.keep_source_of(&was_last, !named);
        }
        for p in paras.iter_mut() {
            crate::fields::sort_fields(&mut p.fields);
        }
        paras
    }

    /// What the field of region `r` shows, one paragraph per entry; Word's
    /// placeholder when there is none.
    pub(crate) fn toc_entry_paragraphs(
        &self,
        r: &TocRegion,
        sw: &TocSwitches,
        entries: &[TocEntry],
        styles: &BTreeMap<u8, String>,
    ) -> Vec<Paragraph> {
        /* As in Word the edge of the column, also in a narrower cell. */
        let block = match r.home.first() {
            Some(PathStep::Block(table)) => *table,
            _ => r.first,
        };
        let tab_pos = self.section_for_block(block).column_width_pt();
        if entries.is_empty() {
            let mut p = self.new_paragraph();
            p.text = match sw.captions {
                Some(_) => NO_FIGURES_TEXT.to_string(),
                None => NO_ENTRIES_TEXT.to_string(),
            };
            p.dirty = true;
            return vec![p];
        }
        entries
            .iter()
            .map(|e| {
                let style = styles.get(&e.level).map_or("", String::as_str);
                self.toc_entry_paragraph(e, sw, tab_pos, style)
            })
            .collect()
    }

    /// One entry paragraph in the style `style_id`: how it looks is the
    /// style's to say. As Word, it carries the tab stops the style does not
    /// have (issue #1073): one for the page number at the column's edge, one
    /// behind a heading's number.
    fn toc_entry_paragraph(
        &self,
        e: &TocEntry,
        sw: &TocSwitches,
        tab_pos_pt: f32,
        style_id: &str,
    ) -> Paragraph {
        let style = self.resolve_style_cascade(Some(style_id));
        let gives = |f: &dyn Fn(&TabStop) -> bool| tab_stops::shown(&style.tab_stops).any(f);
        let mut direct = ParaProperties::default();
        if e.rtl && self.style_cascade().direction(Some(style_id)) != Some(TextDirection::Rtl) {
            direct.direction = Some(TextDirection::Rtl);
        }
        let mut text = String::new();
        if let Some(number) = &e.number {
            let indent = style.indent.start_twips;
            let end = indent.max(0) + number.chars().count() as i32 * TOC_NUMBER_CHAR_TWIPS;
            if !gives(&|s| s.kind == TabKind::Left && s.position_pt * 20.0 > end as f32) {
                let stop = (end / TOC_NUMBER_STOP_TWIPS + 1) * TOC_NUMBER_STOP_TWIPS;
                direct.tab_stops.push(TabStop {
                    position_pt: stop as f32 / 20.0,
                    kind: TabKind::Left,
                    leader: TabLeader::None,
                });
            }
            text.push_str(number);
            text.push('\t');
        }
        text.push_str(&e.text);
        let mut page_range: Option<(u32, u32)> = None;
        if e.shows_page {
            match &sw.separator {
                Some(separator) => text.push_str(separator),
                None => {
                    if !gives(&|s| s.kind == TabKind::Right) {
                        direct.tab_stops.push(TabStop {
                            position_pt: tab_pos_pt,
                            kind: TabKind::Right,
                            leader: TabLeader::Dot,
                        });
                    }
                    text.push('\t');
                }
            }
            if let Some(pg) = &e.page {
                text.push_str(e.chapter.as_deref().unwrap_or_default());
                let s = text.len() as u32;
                text.push_str(pg);
                page_range = Some((s, text.len() as u32));
            }
        }
        let mut hyperlinks = Vec::new();
        let mut fields = Vec::new();
        if let Some(anchor) = &e.anchor {
            if sw.hyperlinks {
                hyperlinks.push(Hyperlink {
                    start: 0,
                    end: text.len() as u32,
                    target: format!("#{anchor}"),
                    ..Default::default()
                });
            }
            if let Some((s, t)) = page_range {
                fields.push(Field {
                    start: s,
                    end: t,
                    instruction: format!("PAGEREF {anchor} \\h"),
                    span: None,
                    source: None,
                });
            }
        }
        Paragraph {
            text,
            props: style.merged_with(direct.clone()),
            style_id: Some(style_id.to_owned()),
            direct_overrides: direct,
            hyperlinks,
            fields,
            dirty: true,
            ..Default::default()
        }
    }

    /// Issue #81 — insert an empty TOC stub (Head + Tail on one empty
    /// paragraph carrying `switches`' instruction) at `at`: before the
    /// caret's paragraph when the caret is at its start, after it at its
    /// end or when it is empty, else (or where it ends a section) the
    /// paragraph is split and the stub goes between. In the body or, issue
    /// #1147, in the table cell `at` is in. Returns the tree and where the
    /// stub is; the caller regenerates (with page numbers) afterwards.
    pub fn insert_toc_at(
        &self,
        at: &LogicalPos,
        switches: &TocSwitches,
    ) -> Option<(Self, BlockPath)> {
        let (&PathStep::Block(idx), home) = at.path.steps.split_last()? else {
            return None;
        };
        let p = self.paragraph_at_path(&at.path)?;
        let len = p.text.len() as u32;
        let off = p.snap_offset(at.offset);
        /* Never nest a TOC inside another TOC's result. The caret at the start
        of its first entry is on that line for who looks at it. */
        let inside = |r: &TocRegion| {
            let starts = (r.first, r.begin) == (idx, off) && (r.last, r.tail_end) != (idx, off);
            r.holds(idx, off) || starts || !r.closed && r.first == idx
        };
        let regions = self.toc_regions();
        if regions.iter().any(|r| r.home == home && inside(r)) {
            return None;
        }
        /* The end of a field at the caret stays above, a beginning below. */
        let slot = p.slot_for_text(off);
        let here = |(i, f): (usize, &Field)| (f.place() == Some(off)).then_some(i < slot);
        let ends: Vec<bool> = p.fields.iter().enumerate().filter_map(here).collect();
        let (above, below) = (ends.contains(&true), ends.contains(&false));
        /* Issue #1381 - the list is of the section one stands in, as a table
        is (#754): the break at the end of its last paragraph stays behind. */
        let ends_section = p.section_end.is_some();
        let (mut doc, insert_at) = if off == 0 && !above && (len > 0 || below || ends_section) {
            (self.clone(), idx)
        } else if off >= len && !below && !ends_section {
            (self.clone(), idx + 1)
        } else {
            let mut parted = self.split_paragraph(LogicalPos::new(at.path.clone(), off));
            if off == 0 {
                /* Nothing but the end of the other one: no second heading. */
                let plain = self.new_paragraph();
                let left = parted.with_paragraph(&at.path, |left| {
                    *left = left.clone().with_look_of(&plain);
                });
                parted = left.unwrap_or(parted);
            }
            (parted, idx + 1)
        };
        let stub = Paragraph {
            fields: vec![
                Field {
                    start: 0,
                    end: 0,
                    instruction: switches.to_instruction(),
                    span: Some(FieldSpan::Head),
                    source: None,
                },
                Field {
                    start: 0,
                    end: 0,
                    instruction: String::new(),
                    span: Some(FieldSpan::Tail),
                    source: None,
                },
            ],
            dirty: true,
            ..Default::default()
        };
        doc.put_paragraphs(home, insert_at, 0, vec![stub])?;
        /* Issue #152 — the stub is a new block (the split above already
        remapped through `split_paragraph`). */
        doc.remap_block_splice(home, insert_at, 0, 1);
        Some((doc, block_path_in(home, insert_at)))
    }

    /// The TOC that starts in the paragraph `first` of this tree.
    pub fn toc_at(&self, first: &BlockPath) -> Option<TocRegion> {
        let mut regions = self.toc_regions().into_iter();
        regions.find(|r| r.path(r.first) == *first)
    }

    /// Issue #866 — the TOC that starts in the paragraph `first`, just inserted,
    /// as recorded by `review`; `split` when the insertion parted a paragraph.
    pub fn toc_recorded(&self, first: &BlockPath, split: bool, review: ReviewStamp<'_>) -> Self {
        let Some(r) = self.toc_at(first) else {
            return self.clone();
        };
        /* Rejecting takes a mark away with each paragraph: its own, or the
        one in front of it when nothing it could join follows. One that ends a
        section was there before and stays (issue #1216). */
        let before = r.first.checked_sub(1).map(|b| r.path(b));
        let ends_section = |p: &Paragraph| p.section_end.is_some();
        let joins = before
            .as_ref()
            .and_then(|path| self.paragraph_at_path(path))
            .is_some_and(ends_section)
            || self.paragraph_at_path(&r.path(r.last + 1)).is_some();
        let mut doc = self.clone();
        for b in r.first..=r.last {
            let mark = joins || b < r.last;
            doc = doc
                .with_paragraph(&r.path(b), |p| {
                    record_inserted(p, review.author, review.date, mark);
                })
                .unwrap_or(doc);
        }
        let end = r.path(r.last);
        let Some(before) = before else {
            return doc;
        };
        if joins && split {
            let new = mark_change(RevisionKind::Insert, review.author, review.date);
            return doc
                .with_paragraph(&before, |p| p.mark_revisions = vec![new.clone()])
                .unwrap_or(doc);
        }
        if !joins && let Some(mut last) = doc.paragraph_at_path(&end).cloned() {
            doc = doc
                .with_paragraph(&before, |p| last.take_over_mark(p, review))
                .unwrap_or(doc);
            doc = doc.with_paragraph(&end, |p| *p = last).unwrap_or(doc);
        }
        doc
    }

    /// The TOC field of region `r` typed (convenience for callers that
    /// hold a region).
    pub fn toc_switches_of(r: &TocRegion) -> TocSwitches {
        match (Field {
            start: 0,
            end: 0,
            instruction: r.instruction.clone(),
            span: None,
            source: None,
        })
        .typed()
        {
            TypedField::Toc { switches } => switches,
            _ => TocSwitches::from_instruction(&crate::FieldInstruction::parse(&r.instruction)),
        }
    }
}

/// `p`'s whole text, and its mark with `mark`, as inserted by `author`.
fn record_inserted(p: &mut Paragraph, author: &str, date: &str, mark: bool) {
    if let Block::Paragraph(stamped) = stamp_inserted(&Block::Paragraph(p.clone()), author, date) {
        *p = stamped;
    }
    if mark {
        p.mark_revisions = vec![mark_change(RevisionKind::Insert, author, date)];
    }
}

/// Who inserted a whole TOC result in review mode, and when.
pub(crate) fn inserted_by(result: &[&Paragraph]) -> Option<(String, String)> {
    let mut by = None;
    for p in result {
        let whole = p.revisions.iter().find(|r| {
            r.kind == RevisionKind::Insert && r.start == 0 && r.end == p.text.len() as u32
        })?;
        by.get_or_insert_with(|| (whole.author.clone(), whole.date.clone()));
    }
    by
}

/// Issue #696 — the bookmarks a replaced TOC result held: the modeled
/// (`_Toc*`) ones, and every verbatim `<w:bookmarkStart>` /
/// `<w:bookmarkEnd>` source marker (user bookmarks, `_Ref*` targets).
/// Moved to the start of the new result; the other markers (proofing,
/// permission ranges) go with the text they marked.
fn result_bookmarks(old: &[Paragraph]) -> (Vec<crate::Bookmark>, Vec<crate::SourceMarker>) {
    let mut names = Vec::new();
    let mut markers = Vec::new();
    for p in old {
        names.extend(p.bookmarks.iter().cloned());
        let Some(m) = p.source_markup.as_deref() else {
            continue;
        };
        for k in &m.markers {
            let xml = k.xml.trim_ascii_start();
            let bookmark =
                xml.starts_with(b"<w:bookmarkStart") || xml.starts_with(b"<w:bookmarkEnd");
            if bookmark
                && k.role == crate::MarkerRole::Verbatim
                && k.comment.is_none()
                && k.toc_bookmark.is_none()
            {
                markers.push(crate::SourceMarker {
                    closes_after: 0,
                    opens_before: 0,
                    ..k.clone()
                });
            }
        }
    }
    (names, markers)
}

/// Every bookmark name in `blocks` (paragraphs, table cells at every
/// depth, text-box stories), bounded like the other nested walks.
fn collect_bookmark_names<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    out: &mut std::collections::HashSet<String>,
    depth: u32,
) {
    if depth > crate::MAX_TABLE_NESTING {
        return;
    }
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                out.extend(p.bookmarks.iter().map(|b| b.name.clone()));
                for o in &p.inline_objects {
                    for story in o.stories() {
                        collect_bookmark_names(story.body.iter(), out, depth + 1);
                    }
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        collect_bookmark_names(cell.blocks.iter(), out, depth + 1);
                    }
                }
            }
        }
    }
}

/// Structural equality of an existing TOC result with a regenerated one:
/// the same paragraphs with the same text, style, field codes and link
/// targets, their page numbers at the same edge. Equal results are left
/// untouched (byte-stable save).
fn same_result(old: &[&Paragraph], fresh: &[Paragraph]) -> bool {
    if old.len() != fresh.len() {
        return false;
    }
    /* Canonical field order: the reader pushes a Head when its END is
    found (after the paragraph's local fields), regeneration sorts by
    offset — compare order-insensitively. */
    fn canon(p: &Paragraph) -> Vec<(Option<FieldSpan>, String, u32, u32)> {
        let mut v: Vec<_> = p
            .fields
            .iter()
            .map(|f| {
                let (s, e) = match f.span {
                    None => (f.start, f.end),
                    Some(FieldSpan::Head) => (f.start, 0),
                    Some(FieldSpan::Tail) => (0, f.end),
                };
                (f.span, f.instruction.trim().to_string(), s, e)
            })
            .collect();
        crate::sort::by(&mut v, |a, b| (a.2, a.3, &a.1).cmp(&(b.2, b.3, &b.1)));
        v
    }
    /* Issue #1111 — where an entry has the stop for its number itself, it is
    the edge of the column the table stood in. Word puts it half a point in
    front of that edge (9350 twips of 9360), so a point is no difference. */
    let same_edge = |a: &Paragraph, b: &Paragraph| {
        let stop = |p: &Paragraph| {
            let mut own = p.direct_overrides.tab_stops.iter().rev();
            own.find(|t| t.kind == TabKind::Right)
                .map(|t| t.position_pt)
        };
        match (stop(a), stop(b)) {
            (Some(was), Some(is)) => (was - is).abs() < 1.0,
            _ => true,
        }
    };
    old.iter().zip(fresh).all(|(a, b)| {
        let rtl = |p: &Paragraph| p.props.direction == Some(TextDirection::Rtl);
        a.text == b.text
            && a.style_id == b.style_id
            && same_edge(a, b)
            && (rtl(a) || !rtl(b))
            && canon(a) == canon(b)
            && a.hyperlinks
                .iter()
                .map(|h| &h.target)
                .eq(b.hyperlinks.iter().map(|h| &h.target))
    })
}

#[cfg(test)]
#[path = "figures_tests.rs"]
mod figures_tests;

#[cfg(test)]
#[path = "toc_word_tests.rs"]
mod word_tests;

#[cfg(test)]
#[path = "toc_shared_tests.rs"]
mod shared_tests;

#[cfg(test)]
#[path = "toc_home_tests.rs"]
mod home_tests;

#[cfg(test)]
#[path = "toc_sequence_tests.rs"]
mod sequence_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ParagraphStyle;

    fn heading(text: &str, level: u8) -> Paragraph {
        Paragraph {
            text: text.into(),
            style_id: Some(format!("Heading{level}")),
            ..Default::default()
        }
    }

    fn body(text: &str) -> Paragraph {
        Paragraph {
            text: text.into(),
            ..Default::default()
        }
    }

    /// Five headings over three levels, a TOC stub at the top.
    pub(crate) fn five_heading_doc() -> DocumentTree {
        let mut doc = DocumentTree::from_text("");
        let paras = vec![
            heading("Introduction", 1),
            body("Intro body."),
            heading("Background", 2),
            body("Background body."),
            heading("Details", 3),
            body("Details body."),
            heading("Method", 1),
            heading("Results", 2),
            body("Results body."),
        ];
        doc.blocks = paras.into_iter().map(Block::Paragraph).collect();
        let (doc, _) = doc
            .insert_toc_at(
                &LogicalPos::new(BlockPath::top(0), 0),
                &TocSwitches::default(),
            )
            .expect("stub");
        doc
    }

    #[test]
    fn switches_parse_and_render() {
        let ins = crate::FieldInstruction::parse(
            "TOC \\o \"2-4\" \\h \\z \\u \\n \"3-3\" \\t \"Title,1,Sub,2\"",
        );
        let sw = TocSwitches::from_instruction(&ins);
        assert_eq!(sw.outline_levels, Some((2, 4)));
        assert!(sw.hyperlinks && sw.hide_in_web && sw.use_outline_levels);
        assert_eq!(sw.no_page_numbers, Some((3, 3)));
        assert_eq!(
            sw.custom_styles,
            vec![("Title".to_string(), 1), ("Sub".to_string(), 2)]
        );
        assert!(!sw.shows_page_number(3));
        assert!(sw.shows_page_number(2));
        let again =
            TocSwitches::from_instruction(&crate::FieldInstruction::parse(&sw.to_instruction()));
        assert_eq!(again, sw);
        assert_eq!(
            TocSwitches::default().to_instruction(),
            "TOC \\o \"1-3\" \\h \\z \\u"
        );
        /* A bare `\n` hides every level. */
        let sw = TocSwitches::from_instruction(&crate::FieldInstruction::parse("TOC \\o \\n"));
        assert_eq!(sw.outline_levels, Some((1, 9)));
        assert!(!sw.shows_page_number(1));
    }

    #[test]
    fn regenerate_emits_one_entry_per_heading_with_leader_tab_and_pages() {
        let doc = five_heading_doc();
        assert!(doc.has_toc());
        let regions = doc.toc_regions();
        assert_eq!(regions.len(), 1);
        assert_eq!((regions[0].first, regions[0].last), (0, 0));
        let (out, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(changed);
        let regions = out.toc_regions();
        assert_eq!(regions.len(), 1);
        assert_eq!((regions[0].first, regions[0].last), (0, 4));
        let texts: Vec<String> = (0..5)
            .map(|i| {
                out.paragraph_at_path(&BlockPath::top(i))
                    .unwrap()
                    .text
                    .clone()
            })
            .collect();
        /* Content ordinals: headings sit at ordinals 0,2,4,6,7. */
        assert_eq!(
            texts,
            vec![
                "Introduction\t1",
                "Background\t3",
                "Details\t5",
                "Method\t7",
                "Results\t8"
            ]
        );
        let styles: Vec<_> = (0..5)
            .map(|i| {
                out.paragraph_at_path(&BlockPath::top(i))
                    .unwrap()
                    .style_id
                    .clone()
                    .unwrap()
            })
            .collect();
        assert_eq!(styles, vec!["TOC1", "TOC2", "TOC3", "TOC1", "TOC2"]);
        let p1 = out.paragraph_at_path(&BlockPath::top(1)).unwrap();
        let stop = p1.props.tab_stops[0];
        assert_eq!(stop.kind, TabKind::Right);
        assert_eq!(stop.leader, TabLeader::Dot);
        assert!((stop.position_pt - out.section_for_block(0).column_width_pt()).abs() < 0.01);
        assert_eq!(p1.props.indent.start_twips, 240);
        /* `\h` — a link to a stamped heading bookmark + PAGEREF. */
        let target = p1.hyperlinks[0].target.clone();
        assert!(target.starts_with("#_Toc"));
        assert_eq!(
            p1.fields[0].instruction,
            format!("PAGEREF {} \\h", &target[1..])
        );
        let bg = out.paragraph_at_path(&BlockPath::top(7)).unwrap();
        assert_eq!(bg.text, "Background");
        assert_eq!(bg.bookmarks.len(), 1);
        assert_eq!(bg.bookmarks[0].name, target[1..]);
        /* Head on the first entry, Tail on the last. */
        let p0 = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert!(
            p0.fields.iter().any(|f| f.span == Some(FieldSpan::Head)
                && f.instruction == "TOC \\o \"1-3\" \\h \\z \\u")
        );
        let p4 = out.paragraph_at_path(&BlockPath::top(4)).unwrap();
        assert!(p4.fields.iter().any(|f| f.span == Some(FieldSpan::Tail)));
        /* Idempotent: a second regeneration with the same pages is a no-op. */
        let (again, changed) = out.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(!changed);
        assert_eq!(again.blocks.len(), out.blocks.len());
        /* A page shift is picked up. */
        let (shifted, changed) = out.regenerate_tocs(&|at| Some((at.paragraph + 10).to_string()));
        assert!(changed);
        assert_eq!(
            shifted.paragraph_at_path(&BlockPath::top(4)).unwrap().text,
            "Results\t17"
        );
    }

    #[test]
    fn editing_a_heading_then_regenerating_updates_the_entry() {
        let (out, _) = five_heading_doc().regenerate_tocs(&|_| Some("1".into()));
        /* "Method" heading is block 11 (5 entries + 6th content block). */
        let p = out.paragraph_at_path(&BlockPath::top(11)).unwrap();
        assert_eq!(p.text, "Method");
        let edited = out.insert_text(LogicalPos::new(BlockPath::top(11), 6), "ology");
        let (re, changed) = edited.regenerate_tocs(&|_| Some("1".into()));
        assert!(changed);
        assert_eq!(
            re.paragraph_at_path(&BlockPath::top(3)).unwrap().text,
            "Methodology\t1"
        );
        assert_eq!(re.toc_regions()[0].last, 4);
    }

    /// Issue #973 — a numbered heading keeps its number in the table: number,
    /// tab, text, tab, page, all of it the link. A bullet is left out.
    #[test]
    fn an_entry_starts_with_the_number_of_its_heading() {
        use crate::numbering::{ListSynthesisKind, NumFmt};
        let mut doc = five_heading_doc();
        let num_id = doc
            .numbering_mut()
            .start_new_list(ListSynthesisKind::Number);
        let abs = doc.numbering.num_instances[&num_id].abstract_num_id;
        let levels = |doc: &mut DocumentTree, f: &dyn Fn(&mut crate::numbering::LvlDef)| {
            for l in doc.numbering_mut().levels_mut() {
                f(l);
            }
        };
        levels(&mut doc, &|l| {
            l.num_fmt = NumFmt::Decimal;
            l.lvl_text = (1..=l.ilvl + 1)
                .map(|n| format!("%{n}"))
                .collect::<Vec<_>>()
                .join(".");
        });
        assert_eq!(
            doc.numbering.abstract_nums[&abs].levels[1].lvl_text,
            "%1.%2"
        );
        doc.blocks = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => {
                    let mut p = p.clone();
                    p.list_item = p
                        .style_id
                        .as_deref()
                        .and_then(|id| id.strip_prefix("Heading"))
                        .map(|n| crate::ListItem {
                            num_id,
                            ilvl: n.parse::<u8>().unwrap() - 1,
                        });
                    Block::Paragraph(p)
                }
                other => other.clone(),
            })
            .collect();
        let doc = doc.with_list_markers_refreshed();
        let (out, changed) = doc.regenerate_tocs(&|_| Some("7".into()));
        assert!(changed);
        let entry =
            |d: &DocumentTree, i: u32| d.paragraph_at_path(&BlockPath::top(i)).unwrap().clone();
        assert_eq!(entry(&out, 0).text, "1\tIntroduction\t7");
        let second = entry(&out, 1);
        assert_eq!(second.text, "1.1\tBackground\t7");
        let stops: Vec<_> = second
            .direct_overrides
            .tab_stops
            .iter()
            .map(|t| (t.position_pt, t.kind))
            .collect();
        assert_eq!(stops[0], (44.0, TabKind::Left));
        assert_eq!(stops[1].1, TabKind::Right);
        assert!(second.list_item.is_none(), "the entry is no item itself");
        if let Some(link) = second.hyperlinks.first() {
            assert_eq!((link.start, link.end as usize), (0, second.text.len()));
        }
        let (_, again) = out.regenerate_tocs(&|_| Some("7".into()));
        assert!(!again, "an unchanged table is left alone");
        /* A bullet is no number. */
        let mut bullets = doc.clone();
        levels(&mut bullets, &|l| l.num_fmt = NumFmt::Bullet);
        let (out, _) = bullets.regenerate_tocs(&|_| Some("7".into()));
        assert_eq!(entry(&out, 0).text, "Introduction\t7");
    }

    /// Issue #360 — the PDF outline level: `Heading N` by id or name, the
    /// direct `<w:outlineLvl>`, nothing for body text.
    #[test]
    fn outline_heading_level_reads_styles_and_direct_levels() {
        let d = DocumentTree::from_text("");
        assert_eq!(d.outline_heading_level(&heading("A", 2)), Some(2));
        let mut by_name = heading("B", 1);
        by_name.style_id = Some("heading 4".into());
        assert_eq!(d.outline_heading_level(&by_name), Some(4));
        let mut direct = body("C");
        direct.direct_overrides.outline_level = Some(2);
        assert_eq!(d.outline_heading_level(&direct), Some(3));
        assert_eq!(d.outline_heading_level(&body("D")), None);
        let mut normal = body("E");
        normal.style_id = Some("Normal".into());
        assert_eq!(d.outline_heading_level(&normal), None);
    }

    /// Issue #628 — a localized heading: Word writes the id in the UI
    /// language and the built-in name in English, with or without an
    /// outline level; a style based on a heading inherits its level, and
    /// one that says "body text" (9) is none. The memoized walk
    /// ([`HeadingLevels`]) answers the same as the per-paragraph call.
    #[test]
    fn a_localized_heading_is_found_by_its_built_in_name() {
        let mut d = DocumentTree::from_text("");
        let mut style = |id: &str, name: &str, based_on: Option<&str>, lvl: Option<u8>| {
            d.styles.insert(
                id.into(),
                ParagraphStyle {
                    id: id.into(),
                    name: name.into(),
                    based_on: based_on.map(Into::into),
                    para: ParaProperties {
                        outline_level: lvl,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        };
        style("berschrift2", "heading 2", None, None);
        style("1", "heading 1", None, Some(0));
        style("Kapitel", "Kapitel", Some("1"), None);
        style("Hinweis", "Hinweis", Some("1"), Some(9));
        let styled = |id: Option<&str>, direct: Option<u8>| {
            let mut p = body("x");
            p.style_id = id.map(Into::into);
            p.direct_overrides.outline_level = direct;
            p
        };
        let levels = HeadingLevels::of(&d);
        for (id, direct, want) in [
            (Some("berschrift2"), None, Some(2)),
            (Some("1"), None, Some(1)),
            (Some("Kapitel"), None, Some(1)),
            (Some("Hinweis"), None, None),
            (Some("Kapitel"), Some(4), Some(5)),
            (None, None, None),
            (None, Some(2), Some(3)),
            (Some("Undefined"), None, None),
        ] {
            let p = styled(id, direct);
            assert_eq!(d.outline_heading_level(&p), want, "{id:?} {direct:?}");
            assert_eq!(levels.level(&p), want, "memo: {id:?} {direct:?}");
            assert_eq!(levels.level(&p), want, "memo hit: {id:?} {direct:?}");
        }
    }

    #[test]
    fn outline_levels_filter_and_style_cascade() {
        let mut doc = five_heading_doc();
        /* A custom style whose cascade carries outline level 0 (level 1). */
        doc.styles.insert(
            "MyHead".into(),
            ParagraphStyle {
                id: "MyHead".into(),
                name: "My Head".into(),
                para: ParaProperties {
                    outline_level: Some(0),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        doc.blocks.push_back(Block::Paragraph(Paragraph {
            text: "Styled".into(),
            style_id: Some("MyHead".into()),
            ..Default::default()
        }));
        let sw = TocSwitches {
            outline_levels: Some((1, 2)),
            ..Default::default()
        };
        let got: Vec<(String, u8)> = doc
            .toc_headings(&sw)
            .into_iter()
            .map(|h| (h.text, h.level))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Introduction".to_string(), 1),
                ("Background".to_string(), 2),
                ("Method".to_string(), 1),
                ("Results".to_string(), 2),
                ("Styled".to_string(), 1),
            ]
        );
        /* `\u` picks up a body paragraph's DIRECT outline level. */
        let mut p = body("Direct");
        p.direct_overrides.outline_level = Some(1);
        doc.blocks.push_back(Block::Paragraph(p));
        assert!(
            doc.toc_headings(&sw)
                .iter()
                .any(|h| h.text == "Direct" && h.level == 2)
        );
        let no_u = TocSwitches {
            use_outline_levels: false,
            ..sw.clone()
        };
        assert!(!doc.toc_headings(&no_u).iter().any(|h| h.text == "Direct"));
        /* `\t` custom styles. */
        let t_only = TocSwitches {
            outline_levels: None,
            use_outline_levels: false,
            custom_styles: vec![("My Head".into(), 3)],
            ..Default::default()
        };
        let got = doc.toc_headings(&t_only);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].text.as_str(), got[0].level), ("Styled", 3));
    }

    #[test]
    fn regions_survive_structural_edits_and_orphans_degrade_safely() {
        let (out, _) = five_heading_doc().regenerate_tocs(&|_| Some("1".into()));
        /* Enter in the middle of the TOC keeps the region intact. */
        let split = out.split_paragraph(LogicalPos::new(BlockPath::top(2), 3));
        let r = &split.toc_regions()[0];
        assert_eq!((r.first, r.last, r.closed), (0, 5, true));
        /* Enter inside the FIRST entry: the Head stays on the left half. */
        let split = out.split_paragraph(LogicalPos::new(BlockPath::top(0), 4));
        let r = &split.toc_regions()[0];
        assert_eq!((r.first, r.last, r.closed), (0, 5, true));
        /* Regeneration collapses the stray paragraph back into 5 entries. */
        let (re, _) = split.regenerate_tocs(&|_| Some("1".into()));
        assert_eq!(re.toc_regions()[0].last, 4);
        assert_eq!(re.blocks.len(), out.blocks.len());
        /* Deleting the Tail orphans the Head: the region is open and
        regeneration leaves it alone — it can no longer tell the stale
        result from user text, and must never drop content. */
        let mut orphan = out.clone();
        let mut last = orphan
            .paragraph_at_path(&BlockPath::top(4))
            .unwrap()
            .clone();
        last.fields.retain(|f| f.span != Some(FieldSpan::Tail));
        orphan.blocks.set(4, Block::Paragraph(last));
        let r = &orphan.toc_regions()[0];
        assert_eq!((r.first, r.last, r.closed), (0, 0, false));
        let (re, changed) = orphan.regenerate_tocs(&|_| Some("9".into()));
        assert!(!changed);
        assert_eq!(re.blocks.len(), out.blocks.len());
        /* Selecting from mid-first-entry into the body and deleting
        merges an orphan Head into body text — which survives F9. */
        let merged = out.delete_range(
            LogicalPos::new(BlockPath::top(0), 4),
            LogicalPos::new(BlockPath::top(5), 2),
        );
        let (re, _) = merged.regenerate_tocs(&|_| Some("9".into()));
        assert_eq!(
            re.paragraph_at_path(&BlockPath::top(0)).unwrap().text,
            "Introduction"[..4].to_string() + &"Introduction"[2..]
        );
    }

    #[test]
    fn prefix_and_suffix_around_the_field_survive_regeneration() {
        let mut doc = DocumentTree::from_text("");
        doc.blocks = vec![
            Block::Paragraph(Paragraph {
                text: "Lead: old".into(),
                fields: vec![Field {
                    start: 6,
                    end: 9,
                    instruction: "TOC \\o \"1-1\"".into(),
                    span: Some(FieldSpan::Head),
                    source: None,
                }],
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "old2 trailing".into(),
                fields: vec![Field {
                    start: 0,
                    end: 4,
                    instruction: String::new(),
                    span: Some(FieldSpan::Tail),
                    source: None,
                }],
                ..Default::default()
            }),
            Block::Paragraph(heading("Only", 1)),
        ]
        .into_iter()
        .collect();
        let (out, changed) = doc.regenerate_tocs(&|_| Some("2".into()));
        assert!(changed);
        let p = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.text, "Lead: Only\t2");
        let head = p
            .fields
            .iter()
            .find(|f| f.span == Some(FieldSpan::Head))
            .unwrap();
        assert_eq!(head.start, 6);
        /* Issue #696 — the text after the `end` keeps its paragraph (the
        result ends with the entry's mark); it is no longer glued after
        the entry's page number. */
        let rest = out.paragraph_at_path(&BlockPath::top(1)).unwrap();
        assert_eq!(rest.text, " trailing");
        let tail = rest
            .fields
            .iter()
            .find(|f| f.span == Some(FieldSpan::Tail))
            .unwrap();
        assert_eq!((tail.start, tail.end), (0, 0));
        assert_eq!(out.blocks.len(), 3);
        let r = &out.toc_regions()[0];
        assert_eq!((r.first, r.last, r.tail_kept), (0, 1, true));
        let (_, again) = out.regenerate_tocs(&|_| Some("2".into()));
        assert!(!again);
    }

    /// Issue #696 — Word's shape once the TOC's empty closing paragraph
    /// was deleted: the field END sits at the start of the first heading.
    /// F9 regenerates the result only: the heading stays its own
    /// paragraph (text, style, link, bookmark) and is collected; the text
    /// before the TOC keeps its formatting; bookmarks inside the old
    /// result (a modeled `_Toc*` one and a verbatim `_Ref*` marker pair)
    /// survive at the start of the result.
    #[test]
    fn regeneration_keeps_the_boundary_paragraphs_content_issue_696() {
        let bold = crate::SpanStyle {
            bold: Some(true),
            ..Default::default()
        };
        let lead = Paragraph {
            text: "Lead: Old one\t1".into(),
            style_id: Some("TOC1".into()),
            spans: vec![crate::StyleRun {
                start: 0,
                end: 4,
                style: bold.clone(),
            }],
            fields: vec![Field {
                start: 6,
                end: 15,
                instruction: "TOC \\o \"1-3\" \\h \\z \\u".into(),
                span: Some(FieldSpan::Head),
                source: None,
            }],
            ..Default::default()
        };
        let middle_text = "Old two\t2";
        let middle = Paragraph {
            text: middle_text.into(),
            style_id: Some("TOC1".into()),
            bookmarks: vec![crate::Bookmark {
                name: "_Toc999".into(),
                id: Some(9),
            }],
            source_markup: Some(Box::new(crate::SourceMarkup {
                text_len: middle_text.len() as u32,
                markers: vec![
                    crate::SourceMarker::verbatim(
                        0,
                        b"<w:bookmarkStart w:id=\"5\" w:name=\"_Ref5\"/>".to_vec(),
                    ),
                    crate::SourceMarker::verbatim(
                        middle_text.len() as u32,
                        b"<w:bookmarkEnd w:id=\"5\"/>".to_vec(),
                    ),
                    crate::SourceMarker::verbatim(3, b"<w:proofErr w:type=\"x\"/>".to_vec()),
                ],
                ..Default::default()
            })),
            ..Default::default()
        };
        let mut alpha = heading("Alpha", 1);
        alpha.fields.push(Field {
            start: 0,
            end: 0,
            instruction: String::new(),
            span: Some(FieldSpan::Tail),
            source: None,
        });
        alpha.spans = vec![crate::StyleRun {
            start: 0,
            end: 5,
            style: bold.clone(),
        }];
        alpha.bookmarks = vec![crate::Bookmark {
            name: "_Toc111".into(),
            id: Some(1),
        }];
        let mut doc = DocumentTree::from_text("");
        doc.blocks = vec![lead, middle, alpha, heading("Beta", 2)]
            .into_iter()
            .map(Block::Paragraph)
            .collect();

        let (out, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(changed);
        let texts: Vec<String> = (0..out.blocks.len() as u32)
            .map(|i| {
                out.paragraph_at_path(&BlockPath::top(i))
                    .unwrap()
                    .text
                    .clone()
            })
            .collect();
        /* Both headings are collected (the boundary one included), the
        boundary heading stays a paragraph of its own. */
        assert_eq!(texts, vec!["Lead: Alpha\t1", "Beta\t2", "Alpha", "Beta"]);
        let p0 = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p0.style_id.as_deref(), Some("TOC1"));
        assert!(
            p0.spans
                .iter()
                .any(|r| r.start == 0 && r.end == 4 && r.style.bold == Some(true)),
            "the prefix keeps its formatting: {:?}",
            p0.spans
        );
        /* Bookmarks that lived inside the replaced result move to its start. */
        assert!(p0.bookmarks.iter().any(|b| b.name == "_Toc999"));
        let markers: Vec<(u32, String)> = p0
            .source_markup
            .as_ref()
            .map(|m| {
                m.markers
                    .iter()
                    .map(|k| (k.at, String::from_utf8_lossy(&k.xml).into_owned()))
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            markers
                .iter()
                .any(|(at, x)| *at == 6 && x.contains("bookmarkStart") && x.contains("_Ref5")),
            "{markers:?}"
        );
        assert!(
            markers
                .iter()
                .any(|(at, x)| *at == 6 && x.contains("bookmarkEnd")),
            "{markers:?}"
        );
        assert!(!markers.iter().any(|(_, x)| x.contains("proofErr")));
        let kept = out.paragraph_at_path(&BlockPath::top(2)).unwrap();
        assert_eq!(kept.style_id.as_deref(), Some("Heading1"));
        assert_eq!(kept.spans.len(), 1);
        assert_eq!(kept.spans[0].style.bold, Some(true));
        assert_eq!(kept.bookmarks.len(), 1);
        assert_eq!(kept.bookmarks[0].name, "_Toc111");
        assert!(
            kept.fields
                .iter()
                .any(|f| f.span == Some(FieldSpan::Tail) && f.end == 0)
        );
        let r = &out.toc_regions()[0];
        assert_eq!((r.first, r.last, r.closed), (0, 2, true));
        /* Idempotent. */
        let (_, again) = out.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(!again, "a regenerated TOC is current");
    }

    /// Issue #696 — the field end in the MIDDLE of the last paragraph
    /// ("entry⟨end⟩Heading"): the text after the end becomes its own
    /// paragraph with the old paragraph's properties, never glued after
    /// the last entry's page number.
    #[test]
    fn regeneration_splits_off_text_after_a_mid_paragraph_field_end_issue_696() {
        let mut doc = DocumentTree::from_text("");
        let first = Paragraph {
            text: "Old\t1Gamma".into(),
            style_id: Some("Heading1".into()),
            fields: vec![
                Field {
                    start: 0,
                    end: 10,
                    instruction: "TOC \\o \"1-3\"".into(),
                    span: Some(FieldSpan::Head),
                    source: None,
                },
                Field {
                    start: 0,
                    end: 5,
                    instruction: String::new(),
                    span: Some(FieldSpan::Tail),
                    source: None,
                },
            ],
            ..Default::default()
        };
        doc.blocks = vec![first, heading("Delta", 2)]
            .into_iter()
            .map(Block::Paragraph)
            .collect();
        let (out, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(changed);
        let texts: Vec<String> = (0..out.blocks.len() as u32)
            .map(|i| {
                out.paragraph_at_path(&BlockPath::top(i))
                    .unwrap()
                    .text
                    .clone()
            })
            .collect();
        assert_eq!(texts, vec!["Gamma\t1", "Delta\t2", "Gamma", "Delta"]);
        let gamma = out.paragraph_at_path(&BlockPath::top(2)).unwrap();
        assert_eq!(gamma.style_id.as_deref(), Some("Heading1"));
        let (_, again) = out.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(!again);
    }

    /// Issue #696 — a one-paragraph region with a local field in front of
    /// the TOC and its overlays in an arbitrary order: the split keeps the
    /// Head addressed (whatever index the overlays re-sort it to) and the
    /// prefix keeps its own field.
    #[test]
    fn one_paragraph_region_with_a_prefix_field_regenerates_around_it_issue_696() {
        let field = |start, end, instruction: &str, span| Field {
            start,
            end,
            instruction: instruction.into(),
            span,
            source: None,
        };
        let mut doc = DocumentTree::from_text("");
        let p = Paragraph {
            text: "p 1 Old\t1Gamma".into(),
            style_id: Some("Heading1".into()),
            fields: vec![
                field(0, 9, "", Some(FieldSpan::Tail)),
                field(2, 3, "PAGE", None),
                field(4, 14, "TOC \\o \"1-3\"", Some(FieldSpan::Head)),
            ],
            ..Default::default()
        };
        doc.blocks = vec![p, heading("Delta", 2)]
            .into_iter()
            .map(Block::Paragraph)
            .collect();
        let (out, changed) = doc.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(changed);
        let texts: Vec<String> = (0..out.blocks.len() as u32)
            .map(|i| {
                out.paragraph_at_path(&BlockPath::top(i))
                    .unwrap()
                    .text
                    .clone()
            })
            .collect();
        assert_eq!(texts, vec!["p 1 Gamma\t1", "Delta\t2", "Gamma", "Delta"]);
        let p0 = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        let page = p0.fields.iter().find(|f| f.keyword() == "PAGE").unwrap();
        assert_eq!((page.start, page.end), (2, 3));
        let head = p0
            .fields
            .iter()
            .find(|f| f.span == Some(FieldSpan::Head))
            .unwrap();
        assert_eq!(head.start, 4);
        assert!(
            !p0.fields.iter().any(|f| f.span == Some(FieldSpan::Tail)),
            "the Tail moved to the kept paragraph"
        );
        let r = &out.toc_regions()[0];
        assert_eq!((r.first, r.last, r.tail_kept), (0, 2, true));
        let (_, again) = out.regenerate_tocs(&|at| Some((at.paragraph + 1).to_string()));
        assert!(!again);
    }

    #[test]
    fn empty_toc_says_no_entries_and_insert_splits_mid_paragraph() {
        let doc = DocumentTree::from_text("abcdef");
        let (d, at) = doc
            .insert_toc_at(
                &LogicalPos::new(BlockPath::top(0), 3),
                &TocSwitches::default(),
            )
            .unwrap();
        assert_eq!(at, BlockPath::top(1));
        assert_eq!(d.blocks.len(), 3);
        let (out, _) = d.regenerate_tocs(&|_| None);
        assert_eq!(
            out.paragraph_at_path(&BlockPath::top(1)).unwrap().text,
            NO_ENTRIES_TEXT
        );
        assert_eq!(
            out.paragraph_at_path(&BlockPath::top(0)).unwrap().text,
            "abc"
        );
        assert_eq!(
            out.paragraph_at_path(&BlockPath::top(2)).unwrap().text,
            "def"
        );
        /* A caret inside an existing TOC is refused. */
        assert!(
            out.insert_toc_at(
                &LogicalPos::new(BlockPath::top(1), 0),
                &TocSwitches::default()
            )
            .is_none()
        );
    }

    /// Issue #152 — inserting (and regenerating, growing and shrinking)
    /// a TOC above a commented paragraph keeps the comment on it.
    #[test]
    fn toc_insertion_and_regeneration_keep_comments_on_their_paragraph() {
        let mut doc = DocumentTree::from_text("");
        doc.blocks = vec![
            heading("Alpha", 1),
            body("commented body"),
            heading("Beta", 1),
        ]
        .into_iter()
        .map(Block::Paragraph)
        .collect();
        let (doc, _) = doc.insert_comment(
            LogicalPos::new(BlockPath::top(1), 0),
            LogicalPos::new(BlockPath::top(1), 9),
            "c".into(),
            "A".into(),
            "d".into(),
        );
        let covered = |d: &DocumentTree| {
            let r = &d.comment_ranges[0];
            d.text_range(r.start.clone(), r.end.clone())
        };
        assert_eq!(covered(&doc), "commented");
        let (stub, at) = doc
            .insert_toc_at(
                &LogicalPos::new(BlockPath::top(0), 0),
                &TocSwitches::default(),
            )
            .unwrap();
        assert_eq!(at, BlockPath::top(0));
        assert_eq!(covered(&stub), "commented");
        /* Stub (1 block) → heading + two entries: the result grows. */
        let (grown, changed) = stub.regenerate_tocs(&|_| Some("1".into()));
        assert!(changed);
        assert!(grown.blocks.len() > stub.blocks.len());
        assert_eq!(covered(&grown), "commented");
        /* Drop a heading and regenerate: the result shrinks. */
        let last = grown.blocks.len() - 1;
        let mut fewer = grown.clone();
        fewer.blocks.remove(last);
        let (shrunk, changed) = fewer.regenerate_tocs(&|_| Some("1".into()));
        assert!(changed);
        assert!(shrunk.blocks.len() < fewer.blocks.len());
        assert_eq!(covered(&shrunk), "commented");
        /* Mid-paragraph insertion splits the caret paragraph first. */
        let (split, at) = doc
            .insert_toc_at(
                &LogicalPos::new(BlockPath::top(0), 2),
                &TocSwitches::default(),
            )
            .unwrap();
        assert_eq!(at, BlockPath::top(1));
        assert_eq!(covered(&split), "commented");
    }

    #[test]
    fn toc_head_is_addressable_but_not_atomic() {
        let (out, _) = five_heading_doc().regenerate_tocs(&|_| Some("1".into()));
        let p = out.paragraph_at_path(&BlockPath::top(0)).unwrap();
        /* The caret may sit anywhere in the entry text … */
        assert!(p.field_strictly_containing(3).is_none());
        assert_eq!(p.snap_offset_out_of_fields(3, true), 3);
        /* … but addresses the TOC for Update TOC / edit switches. */
        let idx = p.field_index_at(3).unwrap();
        assert_eq!(p.fields[idx].keyword(), "TOC");
        assert!(matches!(p.fields[idx].typed(), TypedField::Toc { .. }));
        /* Code view shows the instruction over the first entry. */
        let cv = p.with_field_codes();
        assert!(cv.text.starts_with("{ TOC \\o \"1-3\" \\h \\z \\u }"));
        /* The F9 string restamp never touches span overlays. */
        let r = out.restamp_fields(&mut |site| (site.field.keyword() == "TOC").then(|| "X".into()));
        assert_eq!(
            r.paragraph_at_path(&BlockPath::top(0)).unwrap().text,
            p.text
        );
    }
}
