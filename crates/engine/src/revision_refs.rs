//! Issues #305 / #304 — addressing ONE tracked change for the
//! single-revision accept / reject, which then runs through the same
//! resolver as accept-all ([`DocumentTree::resolve_revisions`]).
//!
//! A [`RevisionRef`] names a revision by where it lives: the story (issue
//! #368 — the body, a header / footer part, a note, a text box:
//! [`StoryRef`]), the paragraph (a [`BlockPath`] rooted in that story) and
//! the slot in it — the n-th text overlay of [`Paragraph::revisions`] or
//! the n-th change on the paragraph mark ([`Paragraph::mark_revisions`] —
//! a mark can carry several, issue #303). A [`RevisionPick`] is the set one
//! resolution pass touches.
//!
//! Issue #304 — the review UI addresses a revision by a stable
//! `revision_id` ([`DocumentTree::revision_entries`]), not by its range:
//! two wrappers over the same bytes (`<w:moveTo><w:del>`, Tika-792) are
//! two rows with two ids. The id is derived from the revision's CONTENT
//! — kind, author, date, `w:id`, move name and the text it covers (a
//! mark: its paragraph's text), and outside the body the part it is in —
//! never from its position, so an edit
//! elsewhere, or resolving a neighbour, leaves it unchanged; identical
//! revisions are told apart in document order (the next free value). The
//! id is recomputed from the tree on every listing and every lookup; the
//! model only keeps the ids of decided changes that had a like
//! ([`DocumentTree::decided_revision_ids`], issue #383), so that the like
//! is not listed under them. Resolving either half of a tracked
//! move resolves the whole move — every move revision sharing its
//! [`crate::Revision::move_name`] — as Word does.

use std::collections::HashSet;

use crate::stories::{StoryRef, StoryRoot};
use crate::{
    Block, BlockPath, DocumentTree, NoteKind, Paragraph, PathStep, ResolveMap, Revision,
    RevisionKind, Table, TableCell, TableRow, TrackedProps,
};

/// Which revision of a paragraph (or, issue #365, of a table row) a
/// [`RevisionRef`] means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RevisionSlot {
    /// `Paragraph::revisions[i]`.
    Text(u32),
    /// `Paragraph::mark_revisions[i]`.
    Mark(u32),
    /// Issue #365 — `rows[row].props.revisions[index]` of the TABLE at
    /// [`RevisionRef::path`] (a tracked row insertion / deletion).
    Row { row: u32, index: u32 },
    /// Issue #382 — the paragraph's tracked property change
    /// (`<w:pPrChange>`, [`Paragraph::props_change`]).
    Props,
    /// Issue #967 — the change of the section the paragraph's mark ends
    /// (`<w:sectPrChange>`, [`Paragraph::section_change`]).
    Section,
    /// Issue #967 — the change of the body's last section, which ends with
    /// the body and in no mark: `path` is the body's last block.
    BodySection,
    /// Issue #660 — the TABLE at `path` was set another way
    /// (`<w:tblPrChange>`, [`crate::PropsChange`]).
    Table,
    /// Issue #660 — so was its row (`<w:trPrChange>`) …
    RowProps { row: u32 },
    /// … and its cell (`<w:tcPrChange>`).
    CellProps { row: u32, col: u32 },
}

/// One tracked change: the story and the paragraph it lives in (the table,
/// for a row's, a cell's and its own) and its slot there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RevisionRef {
    /// Issue #368 — the story `path` is rooted in.
    pub story: StoryRef,
    pub path: BlockPath,
    pub slot: RevisionSlot,
}

/// The tracked changes one [`DocumentTree::resolve_revisions`] pass
/// resolves.
#[derive(Debug, Clone)]
pub enum RevisionPick {
    /// Every revision of every story (accept-all / reject-all).
    All,
    /// Exactly these (the single-revision path).
    Only(HashSet<RevisionRef>),
}

/// The pass over ONE tree asks about revisions of that tree: the pick has
/// been re-rooted in it ([`RevisionPick::within`]), so its refs name the
/// body.
impl RevisionPick {
    fn has(set: &HashSet<RevisionRef>, path: &BlockPath, slot: RevisionSlot) -> bool {
        set.contains(&RevisionRef {
            story: StoryRef::body(),
            path: path.clone(),
            slot,
        })
    }

    /// Issue #368 — this pick as the tree of the story at `at` sees it
    /// ([`DocumentTree::story_tree`]): the refs into that story, its paths
    /// unchanged, everything else left out.
    pub(crate) fn within(&self, at: &StoryRef) -> Self {
        match self {
            Self::All => Self::All,
            Self::Only(set) => Self::Only(
                set.iter()
                    .filter(|r| r.story == *at)
                    .map(|r| RevisionRef {
                        story: StoryRef::body(),
                        ..r.clone()
                    })
                    .collect(),
            ),
        }
    }

    /// Text revision `i` of the paragraph at `path`.
    pub(crate) fn text(&self, path: &BlockPath, i: usize) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => Self::has(set, path, RevisionSlot::Text(i as u32)),
        }
    }

    /// Paragraph-mark revision `i` of the paragraph at `path`.
    pub(crate) fn mark(&self, path: &BlockPath, i: usize) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => Self::has(set, path, RevisionSlot::Mark(i as u32)),
        }
    }

    /// Issue #382 — the property change of the paragraph at `path`.
    pub(crate) fn props(&self, path: &BlockPath) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => Self::has(set, path, RevisionSlot::Props),
        }
    }

    /// Issue #967 — the change of the section that ends with the paragraph
    /// at `path`.
    pub(crate) fn section(&self, path: &BlockPath) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => Self::has(set, path, RevisionSlot::Section),
        }
    }

    /// Issue #967 — the change of the body's last section.
    pub(crate) fn body_section(&self) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => set.iter().any(|r| r.slot == RevisionSlot::BodySection),
        }
    }

    /// Issue #660 — the change `slot` of the table at `table`.
    pub(crate) fn of_table(&self, table: &BlockPath, slot: RevisionSlot) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => Self::has(set, table, slot),
        }
    }

    /// Issue #365 — revision `i` of row `row` of the table at `table`.
    pub(crate) fn row(&self, table: &BlockPath, row: usize, i: usize) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => {
                let (row, index) = (row as u32, i as u32);
                Self::has(set, table, RevisionSlot::Row { row, index })
            }
        }
    }
}

/// Issue #304 — one tracked change as the review UI lists it.
#[derive(Debug, Clone)]
pub struct RevisionEntry<'a> {
    /// The stable `revision_id` (module docs).
    pub id: u32,
    pub at: RevisionRef,
    pub revision: &'a Revision,
    /// The paragraph the revision lives in; `None` for a revision of a
    /// table, a row (issue #365 — [`RevisionSlot::Row`]) or a cell, and for
    /// the last section of a body that ends with a table.
    pub paragraph: Option<&'a Paragraph>,
}

impl DocumentTree {
    /// Issue #304 — every tracked change the resolver reaches: story by
    /// story (issue #368 — the body, then its text boxes, the headers, the
    /// footers and the notes, [`Self::stories`]), table cells at every
    /// nesting depth included (issue #440), in document order — per
    /// paragraph its text revisions, then its mark's changes in order (one
    /// entry each, issue #303), then its property change and the one of the
    /// section it ends (issue #967: the last section's behind the whole
    /// body); issues #365 / #660 — a table's own change ahead of its rows,
    /// a row's ahead of its cells, a cell's ahead of its contents —
    /// each with its stable `revision_id`. Ids are unique within the
    /// document, and the body's come first: a change in another story never
    /// moves them.
    pub fn revision_entries(&self) -> Vec<RevisionEntry<'_>> {
        let entries = self.keyed_revision_entries();
        entries.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Issue #383 — the ids nobody may be given once `pick` is decided: the
    /// ones of its changes that have a like which stays.
    pub(crate) fn ids_out_of_use(&self, pick: &RevisionPick) -> Vec<u32> {
        let RevisionPick::Only(decided) = pick else {
            return Vec::new();
        };
        let entries = self.keyed_revision_entries();
        let (gone, stay): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .partition(|(_, e)| decided.contains(&e.at));
        let stay: HashSet<u32> = stay.into_iter().map(|(key, _)| key).collect();
        if stay.is_empty() {
            return Vec::new();
        }
        let mut out = self.decided_revision_ids.clone();
        out.extend(
            gone.iter()
                .filter(|(key, _)| stay.contains(key))
                .map(|(_, e)| e.id),
        );
        out
    }

    /// The entries, each with the key its id was made of: changes that are
    /// alike share one.
    fn keyed_revision_entries(&self) -> Vec<(u32, RevisionEntry<'_>)> {
        let mut used: HashSet<u32> = self.decided_revision_ids.iter().copied().collect();
        let mut out = Vec::new();
        for (story, blocks) in self.stories() {
            let place = story_key(&story);
            let last = (blocks.len() as u32).checked_sub(1);
            let mut push = |path: &BlockPath, slot, key: u32, revision, paragraph| {
                let mut id = key;
                while !used.insert(id) {
                    id = id.wrapping_add(1);
                }
                let at = RevisionRef {
                    story: story.clone(),
                    path: path.clone(),
                    slot,
                };
                let entry = RevisionEntry {
                    id,
                    at,
                    revision,
                    paragraph,
                };
                out.push((key, entry));
            };
            for item in items_deep(blocks) {
                match item {
                    Item::Paragraph(path, p) => {
                        for (slot, r) in paragraph_slots(p) {
                            let key = content_key(&place, covered(p, slot, r), slot, r);
                            push(&path, slot, key, r, Some(p));
                        }
                    }
                    Item::Table(table, t) => {
                        if let Some(c) = t.props.change() {
                            /* Its first row tells it from another table. */
                            let cells = t.rows.get(0).map(|row| &row.cells[..]);
                            let key = cells_key(&place, 4, cells.unwrap_or(&[]), &c.revision);
                            push(&table, RevisionSlot::Table, key, &c.revision, None);
                        }
                    }
                    Item::Row(table, row, tr) => {
                        for (i, r) in tr.props.revisions.iter().enumerate() {
                            let slot = RevisionSlot::Row {
                                row,
                                index: i as u32,
                            };
                            push(&table, slot, cells_key(&place, 2, &tr.cells, r), r, None);
                        }
                        if let Some(c) = tr.props.change() {
                            let key = cells_key(&place, 5, &tr.cells, &c.revision);
                            push(
                                &table,
                                RevisionSlot::RowProps { row },
                                key,
                                &c.revision,
                                None,
                            );
                        }
                    }
                    Item::Cell(table, (row, col), cell) => {
                        if let Some(c) = cell.props.change() {
                            let key = cells_key(&place, 6, [cell], &c.revision);
                            let slot = RevisionSlot::CellProps { row, col };
                            push(&table, slot, key, &c.revision, None);
                        }
                    }
                }
            }
            if story.is_body()
                && let (Some(change), Some(last)) = (&self.body_section.change, last)
            {
                let slot = RevisionSlot::BodySection;
                let key = content_key(&place, "", slot, &change.revision);
                let ends_in = self.blocks.last().and_then(Block::as_paragraph);
                push(&BlockPath::top(last), slot, key, &change.revision, ends_in);
            }
        }
        out
    }

    /// Issue #304 — the revision listed under `revision_id`, if it still
    /// exists.
    pub fn revision_by_id(&self, revision_id: u32) -> Option<RevisionRef> {
        self.revision_entries()
            .into_iter()
            .find(|e| e.id == revision_id)
            .map(|e| e.at)
    }

    /// The legacy `(top-level block, start, end)` address of the
    /// single-revision commands: the first text revision of top-level BODY
    /// paragraph `block` covering exactly `[start, end)`; a
    /// paragraph-mark revision answers to the empty range at the
    /// paragraph end (issue #262 — `revisions_snapshot` lists it so; text
    /// revisions are never empty) — the FIRST of a mark's changes (issue
    /// #303). Two wrappers over one range, and a mark's later changes, are
    /// ambiguous here — address them by id ([`Self::revision_by_id`]).
    pub fn revision_at_range(&self, block: u32, start: u32, end: u32) -> Option<RevisionRef> {
        let p = self
            .blocks
            .get(block as usize)
            .and_then(Block::as_paragraph)?;
        let path = BlockPath::top(block);
        if let Some(i) = p
            .revisions
            .iter()
            .position(|r| r.start == start && r.end == end)
        {
            return Some(RevisionRef {
                story: StoryRef::body(),
                path,
                slot: RevisionSlot::Text(i as u32),
            });
        }
        (start == end && !p.mark_revisions.is_empty() && start as usize == p.text.len()).then_some(
            RevisionRef {
                story: StoryRef::body(),
                path,
                slot: RevisionSlot::Mark(0),
            },
        )
    }

    /// Accept (`accept == true`) or reject the one revision `at` names,
    /// through [`Self::resolve_revisions`] — together with, for a tracked
    /// move, every other move revision of the same move, whatever story it
    /// is in (issue #304: accepting the destination drops the source,
    /// rejecting either restores the source). `None` when `at` names no
    /// revision (the tree is unchanged — no undo step for the caller).
    pub fn resolve_revision(&self, at: &RevisionRef, accept: bool) -> Option<Self> {
        Some(self.resolve_revision_mapped(at, accept)?.0)
    }

    /// Issue #47 — [`Self::resolve_revision`], and where every position of
    /// this document went.
    pub fn resolve_revision_mapped(
        &self,
        at: &RevisionRef,
        accept: bool,
    ) -> Option<(Self, ResolveMap)> {
        let entries = self.revision_entries();
        entries.iter().find(|e| e.at == *at)?;
        let pick = crate::change_steps::pick_of(&entries, HashSet::from([at.clone()]))?;
        Some(self.resolve_revisions_mapped(accept, &pick))
    }

    /// Accept a tracked-change revision identified by (top-level
    /// `block`, byte `start`, byte `end`) — [`Self::revision_at_range`].
    /// Semantics (issue #247): an accepted insertion / move destination
    /// keeps its text, an accepted deletion / move source loses it; a
    /// paragraph-mark revision resolves like accept-all's. No such
    /// revision → the tree comes back unchanged.
    pub fn accept_revision_at(&self, block: u32, start: u32, end: u32) -> Self {
        self.resolve_revision_at(block, start, end, true)
    }

    /// Reject a tracked-change revision identified by (top-level
    /// `block`, byte `start`, byte `end`): a rejected insertion / move
    /// destination loses its text, a rejected deletion / move source
    /// keeps it, a rejected formatting change restores the recorded
    /// style.
    pub fn reject_revision_at(&self, block: u32, start: u32, end: u32) -> Self {
        self.resolve_revision_at(block, start, end, false)
    }

    fn resolve_revision_at(&self, block: u32, start: u32, end: u32, accept: bool) -> Self {
        self.revision_at_range(block, start, end)
            .and_then(|at| self.resolve_revision(&at, accept))
            .unwrap_or_else(|| self.clone())
    }
}

/// The tracked changes of one paragraph with their slots, in listing
/// order: its text overlays, its mark's changes, then (issue #382) its
/// property change and (issue #967) the change of the section it ends.
fn paragraph_slots(p: &Paragraph) -> impl Iterator<Item = (RevisionSlot, &Revision)> {
    let numbered = |slot: fn(u32) -> RevisionSlot| {
        move |(i, r): (usize, _)| -> (RevisionSlot, &Revision) { (slot(i as u32), r) }
    };
    p.revisions
        .iter()
        .enumerate()
        .map(numbered(RevisionSlot::Text))
        .chain(
            p.mark_revisions
                .iter()
                .enumerate()
                .map(numbered(RevisionSlot::Mark)),
        )
        .chain(p.props_change().map(|c| (RevisionSlot::Props, &c.revision)))
        .chain(
            p.section_change()
                .map(|c| (RevisionSlot::Section, &c.revision)),
        )
}

/// One stop of [`items_deep`].
enum Item<'a> {
    Paragraph(BlockPath, &'a Paragraph),
    /// Issue #660 — the table at `.0`, when it was set another way.
    Table(BlockPath, &'a Table),
    /// Issue #365 — row `.1` of the table at `.0` (issue #440: at any
    /// nesting depth).
    Row(BlockPath, u32, &'a TableRow),
    /// Issue #660 — the cell `.1` (row, cell) of the table at `.0`, when it
    /// was set another way.
    Cell(BlockPath, (u32, u32), &'a TableCell),
}

/// Every paragraph the resolver walks — `blocks`, one story's, and, issue
/// #440, the cells of tables at every nesting depth down to
/// [`crate::MAX_TABLE_NESTING`] (`nesting::for_each_paragraph_nested`'s
/// reach) — and, issue #365, every row of a table, ahead of its cells'
/// contents — with its path, in document order.
fn items_deep(blocks: Vec<&Block>) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let mut steps = Vec::new();
    items_in(blocks.into_iter(), &mut steps, 0, &mut out);
    out
}

/// Every paragraph of row `row` of the table at `table` of `story` that shows,
/// nested tables included, with its path.
pub(crate) fn row_paragraphs<'a>(
    story: &'a DocumentTree,
    table: &BlockPath,
    row: u32,
) -> Vec<(BlockPath, &'a Paragraph)> {
    let rows = story.table_at_path(table).map(|t| &t.rows);
    let cells = rows.and_then(|r| r.get(row as usize)).map(|r| &r.cells);
    let mut out = Vec::new();
    for (col, cell) in cells.into_iter().flatten().enumerate() {
        if cell.props.v_merge == crate::VMergeRole::Continue {
            continue;
        }
        let mut steps = table.steps.clone();
        let col = col as u32;
        steps.push(PathStep::Cell { row, col });
        items_in(cell.blocks.iter(), &mut steps, 1, &mut out);
    }
    let paragraphs = out.into_iter().filter_map(|item| match item {
        Item::Paragraph(path, p) => Some((path, p)),
        Item::Table(..) | Item::Row(..) | Item::Cell(..) => None,
    });
    paragraphs.collect()
}

fn items_in<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    steps: &mut Vec<PathStep>,
    depth: u32,
    out: &mut Vec<Item<'a>>,
) {
    for (bi, block) in blocks.enumerate() {
        steps.push(PathStep::Block(bi as u32));
        match block {
            Block::Paragraph(p) => out.push(Item::Paragraph(
                BlockPath {
                    steps: steps.clone(),
                },
                p,
            )),
            Block::Table(t) if depth < crate::MAX_TABLE_NESTING => {
                let table = BlockPath {
                    steps: steps.clone(),
                };
                if t.props.change.is_some() {
                    out.push(Item::Table(table.clone(), t));
                }
                for (ri, row) in t.rows.iter().enumerate() {
                    out.push(Item::Row(table.clone(), ri as u32, row));
                    for (ci, cell) in row.cells.iter().enumerate() {
                        let at = (ri as u32, ci as u32);
                        if cell.props.change.is_some() {
                            out.push(Item::Cell(table.clone(), at, cell));
                        }
                        steps.push(PathStep::Cell {
                            row: at.0,
                            col: at.1,
                        });
                        items_in(cell.blocks.iter(), steps, depth + 1, out);
                        steps.pop();
                    }
                }
            }
            Block::Table(_) => {}
        }
        steps.pop();
    }
}

/// Issue #368 — what the story at `at` adds to a revision's id: its part
/// (and that it is a text box of it; WHICH box is a position, so it stays
/// out). Empty for the body.
fn story_key(at: &StoryRef) -> String {
    let part = match &at.root {
        StoryRoot::Body => String::new(),
        StoryRoot::Header(rid) => format!("header {rid}"),
        StoryRoot::Footer(rid) => format!("footer {rid}"),
        StoryRoot::Note(NoteKind::Footnote, id) => format!("footnote {id}"),
        StoryRoot::Note(NoteKind::Endnote, id) => format!("endnote {id}"),
    };
    if at.boxes.is_empty() {
        part
    } else {
        format!("{part} box {}", at.boxes.len())
    }
}

/// Issue #365 — the content half of the id of a revision of a table, a row
/// or a cell: what the revision is (kind, `slot_code`, author, date, `w:id`)
/// and the text of `cells` (their direct paragraphs', cell by cell) — never
/// where they sit (`place`: [`story_key`]).
fn cells_key<'a>(
    place: &str,
    slot_code: u8,
    cells: impl IntoIterator<Item = &'a TableCell>,
    r: &Revision,
) -> u32 {
    let mut h = Fnv1a::new_in(place);
    h.write(&[kind_code(r.kind), slot_code]);
    h.write_str(&r.author);
    h.write_str(&r.date);
    match r.id {
        Some(id) => {
            h.write(b"#");
            h.write(&id.to_le_bytes());
        }
        None => h.write(b"-"),
    }
    for cell in cells {
        for p in cell.blocks.iter().filter_map(Block::as_paragraph) {
            h.write_str(&p.text);
        }
        h.write(&[0xFE]);
    }
    h.0
}

fn kind_code(kind: RevisionKind) -> u8 {
    match kind {
        RevisionKind::Insert => 1,
        RevisionKind::Delete => 2,
        RevisionKind::FormatChange => 3,
        RevisionKind::MoveFrom => 4,
        RevisionKind::MoveTo => 5,
    }
}

/// The text of `p` the change `r` in its slot `slot` is about.
fn covered<'a>(p: &'a Paragraph, slot: RevisionSlot, r: &Revision) -> &'a str {
    match slot {
        RevisionSlot::Text(_) => {
            let len = p.text.len() as u32;
            let s = p.snap_offset(r.start.min(len));
            let e = p.snap_offset(r.end.min(len)).max(s);
            p.text.get(s as usize..e as usize).unwrap_or("")
        }
        RevisionSlot::Mark(_) | RevisionSlot::Props => p.text.as_str(),
        /* A section is about a page, not about its last words; a table's
        changes are no paragraph's ([`cells_key`]). */
        RevisionSlot::Section
        | RevisionSlot::BodySection
        | RevisionSlot::Row { .. }
        | RevisionSlot::Table
        | RevisionSlot::RowProps { .. }
        | RevisionSlot::CellProps { .. } => "",
    }
}

/// The content half of a revision's id: FNV-1a over what the revision
/// IS — never where it sits (`place`: [`story_key`]).
fn content_key(place: &str, covered: &str, slot: RevisionSlot, r: &Revision) -> u32 {
    let mut h = Fnv1a::new_in(place);
    let kind = kind_code(r.kind);
    let slot_code = match slot {
        RevisionSlot::Mark(_) => 1,
        RevisionSlot::Props => 2,
        RevisionSlot::Section | RevisionSlot::BodySection => 3,
        RevisionSlot::Text(_)
        | RevisionSlot::Row { .. }
        | RevisionSlot::Table
        | RevisionSlot::RowProps { .. }
        | RevisionSlot::CellProps { .. } => 0,
    };
    h.write(&[kind, slot_code]);
    h.write_str(&r.author);
    h.write_str(&r.date);
    match r.id {
        Some(id) => {
            h.write(b"#");
            h.write(&id.to_le_bytes());
        }
        None => h.write(b"-"),
    }
    h.write_str(r.move_name.as_deref().unwrap_or(""));
    h.write_str(covered);
    h.0
}

/// 32-bit FNV-1a.
struct Fnv1a(u32);

impl Fnv1a {
    /// A hash that starts from `place` ([`story_key`]).
    fn new_in(place: &str) -> Self {
        let mut h = Self(0x811c_9dc5);
        h.write(place.as_bytes());
        h
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u32::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0193);
        }
    }

    /// `s` + a terminator, so adjacent fields cannot run together.
    fn write_str(&mut self, s: &str) {
        self.write(s.as_bytes());
        self.write(&[0xFF]);
    }
}

#[cfg(test)]
#[path = "revision_ref_tests.rs"]
mod tests;
