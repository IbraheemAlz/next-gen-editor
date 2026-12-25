//! Issue #862 — the content controls around blocks and table rows when an
//! edit removes some of them.
//!
//! The markup of such a control rides its first block as an
//! [`BodyFragment::Open`] and its last one as a [`BodyFragment::Close`]. A
//! block that goes hands its half to the neighbour that is first or last now
//! ([`remove_handing_over`]): without the opener the control is gone, without
//! the closer it runs to the end of its container and takes in what follows.
//!
//! And the edge of a control is a wall for text, as a cell's is. A deletion
//! that would join two paragraphs with an edge between them ([`seam`]) drops
//! the one it emptied, or leaves both.

use crate::Vector;

use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, DocumentTree, LogicalPos, Paragraph, PathStep,
    SourceMarkup, TableCell, TableRow, TextEdit, content_control::is_control,
    mutate_paragraph_in_top,
};

type Slot = Option<Box<BodyPassthrough>>;

/// What carries [`BodyPassthrough`] markup.
pub(crate) trait Enveloped {
    fn envelope(&self) -> Option<&BodyPassthrough>;
    fn slot(&mut self) -> &mut Slot;
}

impl Enveloped for Block {
    fn envelope(&self) -> Option<&BodyPassthrough> {
        self.body_xml()
    }
    fn slot(&mut self) -> &mut Slot {
        self.body_xml_mut()
    }
}

impl Enveloped for TableRow {
    fn envelope(&self) -> Option<&BodyPassthrough> {
        self.source_markup.as_deref()?.body_xml.as_deref()
    }
    fn slot(&mut self) -> &mut Slot {
        &mut self.source_markup.get_or_insert_default().body_xml
    }
}

impl Enveloped for TableCell {
    fn envelope(&self) -> Option<&BodyPassthrough> {
        self.source_markup.as_deref()?.body_xml.as_deref()
    }
    fn slot(&mut self) -> &mut Slot {
        &mut self.source_markup.get_or_insert_default().body_xml
    }
}

/// The body's blocks, a cell's, or a table's rows.
pub(crate) trait Run {
    type Item: Enveloped;
    fn take(&mut self, n: usize) -> Option<Self::Item>;
    fn at(&mut self, n: usize) -> Option<&mut Self::Item>;
}

impl<T: Enveloped> Run for Vec<T> {
    type Item = T;
    fn take(&mut self, n: usize) -> Option<T> {
        (n < self.len()).then(|| self.remove(n))
    }
    fn at(&mut self, n: usize) -> Option<&mut T> {
        self.get_mut(n)
    }
}

impl<T: Enveloped + Clone> Run for Vector<T> {
    type Item = T;
    fn take(&mut self, n: usize) -> Option<T> {
        (n < self.len()).then(|| self.remove(n))
    }
    fn at(&mut self, n: usize) -> Option<&mut T> {
        self.get_mut(n)
    }
}

fn opens(f: &BodyFragment, id: u32) -> bool {
    matches!(f, BodyFragment::Open { id: i, .. } if *i == id)
}

fn closes(f: &BodyFragment, id: u32) -> bool {
    matches!(f, BodyFragment::Close { id: i } if *i == id)
}

/// Remove the first fragment that `is` it from `lists`. `false`: there is none.
fn take_out(lists: &mut [&mut Vec<BodyFragment>], is: impl Fn(&BodyFragment) -> bool) -> bool {
    lists.iter_mut().any(|list| {
        let k = list.iter().position(&is);
        k.map(|k| list.remove(k)).is_some()
    })
}

/// The placeholder texts kept with the openers that go.
type Placeholders = Vec<(u32, String)>;

/// The halves of envelopes left over from markup that goes. One with both
/// ends in it goes with it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Halves {
    /// Of those that began in front: they end there now.
    ends: Vec<BodyFragment>,
    /// Of those that go on behind: they begin there now.
    begins: Vec<BodyFragment>,
}

impl Halves {
    fn of<'a>(fragments: impl IntoIterator<Item = &'a BodyFragment>) -> Self {
        let mut out = Self::default();
        for f in fragments {
            match f {
                BodyFragment::Verbatim { .. } => {}
                BodyFragment::Open { .. } => out.begins.push(f.clone()),
                BodyFragment::Close { id } => {
                    match out.begins.iter().rposition(|b| opens(b, *id)) {
                        Some(k) => drop(out.begins.remove(k)),
                        None => out.ends.push(f.clone()),
                    }
                }
            }
        }
        out
    }
}

fn end_on<T: Enveloped>(item: Option<&mut T>, ends: &[BodyFragment]) {
    if let (Some(item), false) = (item, ends.is_empty()) {
        let slot = item.slot().get_or_insert_default();
        slot.after.extend(ends.iter().cloned());
    }
}

fn begin_on<T: Enveloped>(item: Option<&mut T>, begins: &[BodyFragment], texts: &Placeholders) {
    if let (Some(item), false) = (item, begins.is_empty()) {
        let slot = item.slot().get_or_insert_default();
        slot.before.splice(0..0, begins.iter().cloned());
        keep_placeholders(slot, texts);
    }
}

fn keep_placeholders(b: &mut BodyPassthrough, texts: &Placeholders) {
    for (id, text) in texts {
        if b.before.iter().any(|f| opens(f, *id)) {
            b.set_placeholder(*id, Some(text.clone()));
        }
    }
}

/// Remove item `n`. Its neighbours take over its halves of the envelopes that
/// do not go with it.
pub(crate) fn remove_handing_over<R: Run>(run: &mut R, n: usize) -> Option<R::Item> {
    let gone = run.take(n)?;
    if let Some(b) = gone.envelope() {
        let halves = Halves::of(b.before.iter().chain(&b.after));
        end_on(n.checked_sub(1).and_then(|k| run.at(k)), &halves.ends);
        begin_on(run.at(n), &halves.begins, &b.placeholders);
    }
    Some(gone)
}

/// `heir` goes on in the place of `gone`, with all that was in it (a merged cell
/// whose first row goes, issue #1385): what stood around `gone` alone stands
/// around it now, inside of what stands around `heir` already.
pub(crate) fn hand_on<T: Enveloped>(gone: &T, heir: &mut T) {
    let Some(b) = gone.envelope() else {
        return;
    };
    let whole = |f: &&BodyFragment| match f {
        BodyFragment::Open { id, .. } => b.after.iter().any(|f| closes(f, *id)),
        BodyFragment::Close { id } => b.before.iter().any(|f| opens(f, *id)),
        BodyFragment::Verbatim { .. } => false,
    };
    let begins: Vec<BodyFragment> = b.before.iter().filter(whole).cloned().collect();
    if begins.is_empty() {
        return;
    }
    let ends: Vec<BodyFragment> = b.after.iter().filter(whole).cloned().collect();
    let slot = heir.slot().get_or_insert_default();
    slot.before.extend(begins);
    slot.after.splice(0..0, ends);
    keep_placeholders(slot, &b.placeholders);
}

/// Item `new` was put in right beside item `old`, in front of it or behind it:
/// the envelopes that begin or end with `old` on that side hold `new` too.
pub(crate) fn put_in_with<R: Run>(run: &mut R, old: usize, new: usize) {
    let front = new < old;
    let Some(b) = run.at(old).and_then(|item| item.slot().as_deref_mut()) else {
        return;
    };
    let edge = |f: &BodyFragment| !matches!(f, BodyFragment::Verbatim { .. });
    let moved: Vec<BodyFragment> = if front {
        let last = b.before.iter().rposition(edge);
        last.map(|k| b.before.drain(..=k).collect())
    } else {
        let first = b.after.iter().position(edge);
        first.map(|k| b.after.drain(k..).collect())
    }
    .unwrap_or_default();
    let texts = b.placeholders.clone();
    if front {
        for f in &moved {
            if let BodyFragment::Open { id, .. } = f {
                b.set_placeholder(*id, None);
            }
        }
        begin_on(run.at(new), &moved, &texts);
    } else {
        end_on(run.at(new), &moved);
    }
}

/// What a deletion from inside one paragraph to inside a later one takes of
/// the two.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Cut {
    /// The first one stays: text of it is left, or text comes in there.
    pub keeps_first: bool,
    /// Text of the first one goes, from its start on.
    pub from_the_start: bool,
    /// Text of the last one goes, up to its end.
    pub to_the_end: bool,
}

impl Cut {
    /// From byte `s` of a text of `first` bytes to byte `e` of one of `last`.
    pub(crate) fn new((s, first): (u32, u32), (e, last): (u32, u32)) -> Self {
        Self {
            keeps_first: s > 0,
            from_the_start: s == 0 && first > 0,
            to_the_end: e > 0 && e == last,
        }
    }
}

/// What becomes of the blocks `a` and `b` (`a < b`) of one container when
/// what lies between a place in `a` and one in `b` is deleted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Seam {
    One(Joined),
    /// The edge of a content control lies between them. Both stay, with this
    /// markup; what stood between them goes.
    Two {
        a: Slot,
        b: Slot,
    },
}

/// `a` and `b` are one paragraph now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Joined {
    pub body_xml: Slot,
    /// `b` went, an empty line behind a control: the paragraph is `a`
    /// ([`Paragraph::with_line_behind`]).
    pub last_went: bool,
    /// `a` went, out of a control it was the last paragraph of.
    pub shortens_control: bool,
    /// For the blocks around it.
    outside: Halves,
    placeholders: Placeholders,
}

impl Joined {
    /// Give the blocks around the joined paragraph, block `n` of `container`
    /// now, what does not belong to it.
    pub(crate) fn hand_over(&self, top: &mut Vector<Block>, container: &[PathStep], n: usize) {
        fn give<R: Run<Item = Block>>(j: &Joined, run: &mut R, n: usize) {
            end_on(n.checked_sub(1).and_then(|k| run.at(k)), &j.outside.ends);
            begin_on(run.at(n + 1), &j.outside.begins, &j.placeholders);
        }
        if self.outside == Halves::default() {
            return;
        }
        if container.is_empty() {
            give(self, top, n);
        } else {
            let _ = crate::mutate_cell_blocks_in_top(top, container, |cell| give(self, cell, n));
        }
    }
}

/// A block list to look at: the body's, a cell's or a copy of one.
#[derive(Clone, Copy)]
pub(crate) enum Blocks<'a> {
    Body(&'a Vector<Block>),
    Slice(&'a [Block]),
}

impl<'a> Blocks<'a> {
    pub(crate) fn get(self, k: usize) -> Option<&'a Block> {
        match self {
            Self::Body(b) => b.get(k),
            Self::Slice(b) => b.get(k),
        }
    }

    pub(crate) fn len(self) -> usize {
        match self {
            Self::Body(b) => b.len(),
            Self::Slice(b) => b.len(),
        }
    }

    fn markup(self, k: usize) -> Option<&'a BodyPassthrough> {
        self.get(k)?.envelope()
    }

    /// What opened envelope `id`, still open behind block `k`.
    fn opener_at(self, k: usize, id: u32) -> Option<&'a [u8]> {
        let markup = (0..=k).rev().filter_map(|k| self.markup(k));
        markup.flat_map(|b| &b.before).find_map(|f| match f {
            BodyFragment::Open {
                id: i, open_xml, ..
            } if *i == id => Some(open_xml.as_slice()),
            _ => None,
        })
    }

    /// Whether envelope `id`, still open behind block `k`, is a content
    /// control.
    pub(crate) fn is_control_open_at(self, k: usize, id: u32) -> bool {
        self.opener_at(k, id).is_some_and(is_control)
    }
}

/// How two blocks `a < b` lie to the content controls whose edges are between
/// them.
struct Edges {
    /// A control ends there: it holds `a`, not `b`.
    behind_a: bool,
    /// A control begins there: it holds `b`, not `a`.
    before_b: bool,
}

fn edges(blocks: Blocks<'_>, a: usize, crossing: &Halves) -> Edges {
    Edges {
        behind_a: crossing
            .ends
            .iter()
            .any(|f| matches!(f, BodyFragment::Close { id } if blocks.is_control_open_at(a, *id))),
        before_b: crossing
            .begins
            .iter()
            .any(|f| matches!(f, BodyFragment::Open { open_xml, .. } if is_control(open_xml))),
    }
}

/// See [`Seam`]. `None`: no envelope begins or ends between the two, they
/// simply join.
pub(crate) fn seam(blocks: Blocks<'_>, a: usize, b: usize, cut: Cut) -> Option<Seam> {
    /* `b` can come off the wire: nothing loops up to it before this. */
    let (block_a, block_b) = (blocks.get(a)?, blocks.get(b)?);
    if a >= b || !(a..=b).any(|k| blocks.markup(k).is_some()) {
        return None;
    }
    let markup = |k: usize| blocks.markup(k).cloned().unwrap_or_default();
    let (mut first, mut last) = (markup(a), markup(b));
    let mut between: Vec<BodyFragment> = (a + 1..b)
        .filter_map(|k| blocks.markup(k))
        .flat_map(|m| m.before.iter().chain(&m.after).cloned())
        .collect();
    /* A control with all its text in the range goes, as one inside a paragraph
    does; one with nothing else in it stays, empty. */
    let ends = (first.before.len(), last.after.len());
    if cut.from_the_start {
        let rest = &mut [&mut first.after, &mut between];
        first.before.retain(|f| match f {
            BodyFragment::Open { id, .. } => !take_out(rest, |f| closes(f, *id)),
            _ => true,
        });
    }
    if cut.to_the_end {
        let rest = &mut [&mut between, &mut last.before];
        last.after.retain(|f| match f {
            BodyFragment::Close { id } => !take_out(rest, |f| opens(f, *id)),
            _ => true,
        });
    }
    let goes_whole = ends != (first.before.len(), last.after.len());
    let crossing = Halves::of(first.after.iter().chain(&between).chain(&last.before));
    if crossing == Halves::default() && !goes_whole {
        return None;
    }
    let placeholders: Placeholders = (a..=b)
        .filter_map(|k| blocks.markup(k))
        .flat_map(|m| m.placeholders.iter().cloned())
        .collect();
    let slot = |before: Vec<BodyFragment>, after: Vec<BodyFragment>| -> Slot {
        let mut m = BodyPassthrough {
            before,
            after,
            placeholders: Vec::new(),
        };
        keep_placeholders(&mut m, &placeholders);
        (!m.is_empty()).then(|| Box::new(m))
    };
    let one = |before, after, outside| Joined {
        body_xml: slot(before, after),
        last_went: false,
        shortens_control: false,
        outside,
        placeholders: placeholders.clone(),
    };
    let at = edges(blocks, a, &crossing);
    if !at.behind_a && !at.before_b {
        /* Custom XML, which nobody sees, grows around the paragraph. */
        return Some(Seam::One(one(
            [first.before, crossing.begins].concat(),
            [crossing.ends, last.after].concat(),
            Halves::default(),
        )));
    }
    let a_was_empty = block_a.as_paragraph().is_some_and(|p| p.text.is_empty());
    let last_goes = match block_b {
        Block::Paragraph(p) => {
            let empty_line = p.text.is_empty() && p.section_end.is_none();
            empty_line && !at.before_b && (cut.keeps_first || a_was_empty)
        }
        Block::Table(_) => true,
    };
    if last_goes {
        let rest = Halves::of(between.iter().chain(&last.before).chain(&last.after));
        return Some(Seam::One(Joined {
            last_went: true,
            ..one(
                first.before,
                [first.after, rest.ends].concat(),
                Halves {
                    ends: Vec::new(),
                    begins: rest.begins,
                },
            )
        }));
    }
    if !cut.keeps_first {
        /* The first paragraph goes; a bookmark in front of it stays. */
        let gone = Halves::of(first.before.iter().chain(&first.after).chain(&between));
        let kept = first.before.iter().filter(|f| match f {
            BodyFragment::Verbatim { xml } => !xml.iter().all(u8::is_ascii_whitespace),
            _ => false,
        });
        let before = kept.chain(&gone.begins).chain(&last.before).cloned();
        return Some(Seam::One(Joined {
            shortens_control: at.behind_a,
            ..one(
                before.collect(),
                last.after,
                Halves {
                    ends: gone.ends,
                    begins: Vec::new(),
                },
            )
        }));
    }
    let middle = Halves::of(&between);
    Some(Seam::Two {
        a: slot(first.before, [first.after, middle.ends].concat()),
        b: slot([middle.begins, last.before].concat(), last.after),
    })
}

impl Paragraph {
    /// This paragraph once the empty `line` behind it is gone: its own
    /// formatting and mark, and at its end what was positioned in the line (a
    /// bookmark, the end of a comment or of a field).
    pub(crate) fn with_line_behind(&self, line: &Paragraph) -> Paragraph {
        let mut p = self.clone();
        p.bookmarks.extend(line.bookmarks.iter().cloned());
        let len = p.text.len() as u32;
        let ends = line.fields.iter().cloned();
        p.fields
            .extend(ends.filter_map(|f| Some(f.place()? + len).map(|at| f.moved_to(at))));
        p.source_markup = SourceMarkup::concat(&self.source_markup, len, &line.source_markup, 0);
        p.source_xml = None;
        p.dirty = true;
        p
    }
}

impl DocumentTree {
    /// The paragraph at `path` was split at its end and something put in
    /// between the halves, the second of them, empty, at `behind`: what ends
    /// behind the text ends there again, in front of what is new, as without
    /// review mode, where nothing is split (issues #1297, #1373).
    pub(crate) fn keep_ends_with_text(&mut self, path: &BlockPath, behind: &BlockPath) {
        let ends_there = |p: &Paragraph| p.body_xml.as_ref().is_some_and(|b| !b.after.is_empty());
        if !self.paragraph_at_path(behind).is_some_and(ends_there) {
            return;
        }
        let mut ends = Vec::new();
        let _ = mutate_paragraph_in_top(&mut self.blocks, behind, |p| {
            if let Some(markup) = p.body_xml.as_deref_mut() {
                ends.append(&mut markup.after);
            }
            if p.body_xml.as_deref().is_some_and(BodyPassthrough::is_empty) {
                p.body_xml = None;
            }
        });
        let _ = mutate_paragraph_in_top(&mut self.blocks, path, |p| {
            p.body_xml.get_or_insert_default().after.append(&mut ends);
        });
    }

    /// The block list `path`'s last step indexes into, and that index.
    pub(crate) fn blocks_around<'a>(&'a self, path: &BlockPath) -> Option<(Blocks<'a>, usize)> {
        let (PathStep::Block(k), container) = path.steps.split_last()? else {
            return None;
        };
        let blocks = match container.split_last() {
            None => Blocks::Body(&self.blocks),
            Some((PathStep::Cell { row, col }, table)) => {
                let table = self.table_at_path(&BlockPath {
                    steps: table.to_vec(),
                })?;
                let cell = table.rows.get(*row as usize)?.cells.get(*col as usize)?;
                Blocks::Slice(&cell.blocks)
            }
            Some((PathStep::Block(_), _)) => return None,
        };
        Some((blocks, *k as usize))
    }

    /// [`seam`] of the paragraphs `a` and `b` for a key step over the mark
    /// between them.
    fn step_seam(&self, a: &BlockPath, b: &BlockPath) -> Option<Seam> {
        let ((blocks, i), (_, j)) = (self.blocks_around(a)?, self.blocks_around(b)?);
        if a.parent() != b.parent() {
            return None;
        }
        let cut = Cut {
            keeps_first: !blocks.get(i)?.as_paragraph()?.text.is_empty(),
            ..Cut::default()
        };
        seam(blocks, i, j, cut)
    }

    /// Whether a key step from the end of the paragraph at `a` over its mark
    /// to the start of the one at `b`, further on in the same container, does
    /// nothing: the edge of a content control lies between them, and neither
    /// is an empty line outside it that could go.
    pub fn step_stops_at_control(&self, a: &BlockPath, b: &BlockPath) -> bool {
        match self.step_seam(a, b) {
            None => false,
            Some(Seam::Two { .. }) => true,
            Some(Seam::One(j)) => j.shortens_control,
        }
    }

    /// Whether deleting `[start, end)` takes the paragraph at `start`, empty
    /// and the last one of a control, out of it.
    pub(crate) fn takes_empty_end(&self, start: &LogicalPos, end: &LogicalPos) -> bool {
        let (a, b) = (&start.path, &end.path);
        let empty = self.paragraph_at_path(a).is_some_and(|p| p.text.is_empty());
        let k = a.steps.len().saturating_sub(1);
        /* A table behind it takes the line with it. */
        let into_table = b.steps.len() > a.steps.len() && b.steps[..k] == a.steps[..k];
        empty
            && (into_table
                || matches!(self.step_seam(a, b), Some(Seam::One(j)) if j.shortens_control))
    }

    /// [`Self::delete_range`] for text that comes in at `start`. Where the
    /// edge of a control that stays lies between the two ends the first
    /// paragraph stays, though the range covers it: the text belongs on its
    /// side. `None` where that makes no difference.
    pub fn delete_range_for_text(&self, start: &LogicalPos, end: &LogicalPos) -> Option<Self> {
        let (start, end) = crate::order_positions(start.clone(), end.clone());
        let ((blocks, i), (_, j)) = (
            self.blocks_around(&start.path)?,
            self.blocks_around(&end.path)?,
        );
        if start.path.parent() != end.path.parent() {
            return None;
        }
        let snap = |k: usize, offset: u32| {
            let p = blocks.get(k)?.as_paragraph()?;
            Some((p.snap_offset(offset), p.text.len() as u32))
        };
        let (from, to) = (snap(i, start.offset)?, snap(j, end.offset)?);
        let cut = Cut {
            keeps_first: true,
            ..Cut::new(from, to)
        };
        match seam(blocks, i, j, cut)? {
            Seam::Two { a, b } => {
                let bytes = (from.0, to.0);
                Some(self.delete_beside_edge(&start.path, j as u32, bytes, (a, b)))
            }
            Seam::One(_) => None,
        }
    }

    /// Delete from byte `s` of the paragraph at `start` to byte `e` of block
    /// `ep` of its container, the edge of a control between them: each keeps
    /// the text that is left, and takes the markup `a` / `b`; what stands
    /// between them goes.
    pub(crate) fn delete_beside_edge(
        &self,
        start: &BlockPath,
        ep: u32,
        (s, e): (u32, u32),
        (a, b): (Slot, Slot),
    ) -> Self {
        let Some((PathStep::Block(sp), container)) = start.steps.split_last() else {
            return self.clone();
        };
        let at = |k: u32| {
            let mut steps = container.to_vec();
            steps.push(PathStep::Block(k));
            BlockPath { steps }
        };
        let len = self
            .paragraph_at_path(start)
            .map_or(0, |p| p.text.len() as u32);
        let between = sp + 1..ep;
        if s >= len && e == 0 && between.is_empty() {
            return self.clone();
        }
        let gone = between.clone().filter_map(|k| self.block_at(&at(k)));
        let (headers, footers) = crate::dropped_section_refs(gone);
        let mut out = self.clone();
        for (path, from, to, slot) in [(at(*sp), s, len, a), (at(ep), 0, e, b)] {
            let _ = crate::mutate_block_in_top(&mut out.blocks, &path, |block| {
                *block.body_xml_mut() = slot;
                let p = block.as_paragraph_mut()?;
                if from < to {
                    *p = p.delete_text(from, to);
                }
                Some(())
            });
            let edit = TextEdit {
                at: from,
                removed: to.saturating_sub(from),
                inserted: 0,
            };
            out.remap_text_edit_record(&path, edit);
        }
        for k in between.clone().rev() {
            let _ = crate::delete_block_at_path(&mut out.blocks, &at(k));
        }
        out.remap_block_splice(container, between.start, between.len() as u32, 0);
        if container.is_empty() {
            out.backfill_dropped_refs(between.start, &headers, &footers);
        }
        out.with_list_markers_refreshed()
    }
}

/// Put the markup `around` around `items`: what it begins, on the first one,
/// what it ends, on the last.
pub(crate) fn wrap<T: Enveloped>(items: &mut [T], around: Option<&BodyPassthrough>) {
    let Some(around) = around else { return };
    begin_on(items.first_mut(), &around.before, &around.placeholders);
    end_on(items.last_mut(), &around.after);
}

/// Every envelope that begins on one of `items` ends on one of them: they go
/// where its lost end would take in what follows.
pub(crate) fn close_all<T: Enveloped>(items: &mut [T]) {
    let around = items.iter().filter_map(T::envelope);
    let open = Halves::of(around.flat_map(|b| b.before.iter().chain(&b.after))).begins;
    let ends = open.iter().rev().filter_map(|f| match f {
        BodyFragment::Open { id, .. } => Some(BodyFragment::Close { id: *id }),
        _ => None,
    });
    let ends: Vec<BodyFragment> = ends.collect();
    end_on(items.last_mut(), &ends);
}

/// Whether the edge of a content control lies between block `k` of `blocks`
/// and the one behind it.
pub(crate) fn control_edge_behind(blocks: &[Block], k: usize) -> bool {
    let blocks = Blocks::Slice(blocks);
    let after = blocks.markup(k).into_iter().flat_map(|b| &b.after);
    let before = blocks.markup(k + 1).into_iter().flat_map(|b| &b.before);
    let at = edges(blocks, k, &Halves::of(after.chain(before)));
    at.behind_a || at.before_b
}

/// [`remove_handing_over`] for the block at `path`, at any depth.
pub(crate) fn remove_block(top: &mut Vector<Block>, path: &BlockPath) -> Option<Block> {
    let (PathStep::Block(n), container) = path.steps.split_last()? else {
        return None;
    };
    let n = *n as usize;
    if container.is_empty() {
        return remove_handing_over(top, n);
    }
    crate::mutate_cell_blocks_in_top(top, container, |cell| remove_handing_over(cell, n))?
}

/// `block`, in the envelopes `old` was in.
pub(crate) fn in_place_of(old: &Block, mut block: Block) -> Block {
    *block.body_xml_mut() = old.body_xml().map(|b| Box::new(b.clone()));
    block
}
