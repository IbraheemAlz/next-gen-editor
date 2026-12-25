//! Issues #922 / #829 — the screen reader's mirror after an edit.
//!
//! What a block reads as depends on the block, on the rules of the document
//! ([`same_rules`]) and on the numbers of its notes. So an edit reads only the
//! blocks again that it changed, and compares only those with what the mirror
//! holds. The nodes behind them stay: where blocks came or went, one
//! [`A11yPatch::Shift`] moves the block numbers they name.
//!
//! Issue #1337 — a footnote reads behind the block that refers to it, which
//! is read again with it; headers, footers and endnotes stand behind the
//! body, each a node of its own.
//!
//! Issue #854 — and what holds a field that says something else by now is
//! read again too (`a11y_fields`).

use super::*;
use a11y_fields::{FieldTeller, ToldFields};
use changed_stories::{ChangedStories, in_a_band};
use engine::StoryRoot;
use incremental_layout::same_rules;
use shown_fields::ShownFields;
use std::collections::HashSet;
use std::ops::Range;

/// The nodes of the mirror, and what they were read from.
pub(super) struct A11yMemory {
    doc: DocumentTree,
    /// The document's direction and the layout's.
    directions: (ShapingDirection, ShapingDirection),
    markers: HashMap<engine::NoteAnchor, String>,
    /// Footnotes are numbered by the page, which only the layout knows.
    numbered_by_page: bool,
    fields: ToldFields,
    nodes: Vec<A11yNode>,
    /// The first node of every body block, and of what follows the body.
    starts: Vec<usize>,
    /// How many blocks the last delta read.
    #[cfg(test)]
    pub(super) read: usize,
}

/// What the notes and the sections of a block are to the rest of the document.
#[derive(PartialEq)]
enum Mark<'a> {
    Note(engine::NoteAnchor, bool),
    SectionEnd(&'a engine::SectionProps),
}

fn marks<'a>(
    doc: &'a DocumentTree,
    blocks: std::ops::Range<usize>,
) -> impl Iterator<Item = Mark<'a>> {
    doc.blocks
        .iter()
        .skip(blocks.start)
        .take(blocks.len())
        .flat_map(|b| {
            let end = match b {
                engine::Block::Paragraph(p) => p.section_end.as_deref(),
                engine::Block::Table(_) => None,
            };
            doc.note_references_in(b)
                .into_iter()
                .map(|r| Mark::Note(r.anchor, r.custom_mark))
                .chain(end.map(Mark::SectionEnd))
        })
}

/// Issue #1071 — the rows of table `new` that do not read as they did in
/// `old`: none came or went, and the formatting of the table has the same to
/// say about each of them.
fn rows_changed_in_place(old: &engine::Table, new: &engine::Table) -> Option<Range<usize>> {
    let (a, b) = (&old.rows, &new.rows);
    if a.len() != b.len() || old.props != new.props || old.grid != new.grid {
        return None;
    }
    let same = |(a, b): &(&Arc<_>, &Arc<_>)| Arc::ptr_eq(a, b);
    let pairs = || a.iter_shared().zip(b.iter_shared());
    let head = pairs().take_while(same).count();
    let tail = pairs().rev().take_while(same).count();
    let range = head..(a.len() - tail).max(head);
    let mut changed = a.range(range.clone()).zip(b.range(range.clone()));
    changed
        .all(|(a, b)| kept_table::same_shape(a, b))
        .then_some(range)
}

/// Where the blocks of two documents differ: `first..old_end` of the one,
/// `first..new_end` of the other.
#[derive(Clone, Copy)]
struct ChangedBlocks {
    first: usize,
    old_end: usize,
    new_end: usize,
}

impl ChangedBlocks {
    fn between(old: &DocumentTree, new: &DocumentTree) -> Self {
        let (a, b) = (old.blocks.len(), new.blocks.len());
        let (first, back) = old.blocks.common_ends(&new.blocks);
        let back = back.min(a - first).min(b - first);
        Self {
            first,
            old_end: a - back,
            new_end: b - back,
        }
    }

    /// Take in block `b` of the new document, one of those that are the same
    /// or changed.
    fn take_in(&mut self, b: usize) {
        if self.first == self.old_end && self.first == self.new_end {
            (self.first, self.old_end, self.new_end) = (b, b + 1, b + 1);
        }
        self.first = self.first.min(b);
        let more = (b + 1).saturating_sub(self.new_end);
        self.new_end += more;
        self.old_end += more;
    }
}

/// The body blocks the changed footnotes read behind, each the first that
/// refers to one. `None` when that is not all there is to read: a note of a
/// header reads with the header, and a part with notes moves their numbers.
fn blocks_with_footnotes(
    changed: &ChangedStories,
    old: &DocumentTree,
    new: &DocumentTree,
) -> Option<Vec<usize>> {
    for (header, rid) in &changed.parts {
        let has_notes = |doc: &DocumentTree| {
            let parts = if *header { &doc.headers } else { &doc.footers };
            let mut blocks = parts.get(rid).into_iter().flatten();
            blocks.any(|b| !doc.note_references_in(b).is_empty())
        };
        if has_notes(old) || has_notes(new) {
            return None;
        }
    }
    let mut footnotes: Vec<engine::NoteAnchor> = changed.notes.clone();
    footnotes.retain(|n| n.kind == engine::NoteKind::Footnote);
    if footnotes.is_empty() {
        return Some(Vec::new());
    }
    let references = new.note_references_under(new.hidden_on_screen());
    let mut blocks = Vec::with_capacity(footnotes.len());
    for note in footnotes {
        let mut of_note = references.iter().filter(|r| r.anchor == note);
        match of_note.clone().find(|r| !in_a_band(r)) {
            Some(r) => blocks.push(r.top_block as usize),
            None if of_note.next().is_some() => return None,
            None => {}
        }
    }
    Some(blocks)
}

/// Whether text of the last section stands behind the last section break.
fn ends_open(doc: &DocumentTree) -> bool {
    !matches!(
        doc.blocks.last(),
        Some(engine::Block::Paragraph(p)) if p.section_end.is_some()
    )
}

/// The footnotes whose text stands among `nodes`.
fn footnotes_among(nodes: &[A11yNode], out: &mut HashSet<engine::NoteAnchor>) {
    for node in nodes {
        match node {
            A11yNode::Note(n) => {
                if n.note_kind == bridge::A11yNoteKind::Footnote {
                    out.insert(engine::NoteAnchor {
                        kind: engine::NoteKind::Footnote,
                        id: n.note_id,
                    });
                }
            }
            A11yNode::TextBox(b) => footnotes_among(&b.nodes, out),
            A11yNode::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    footnotes_among(&cell.nodes, out);
                }
            }
            A11yNode::Paragraph(_) | A11yNode::Story(_) | A11yNode::Comment(_) => {}
        }
    }
}

fn roots_of(notes: impl IntoIterator<Item = engine::NoteAnchor>) -> HashSet<StoryRoot> {
    let root = |n: engine::NoteAnchor| StoryRoot::Note(n.kind, n.id as i32);
    notes.into_iter().map(root).collect()
}

/// The address of a text box, its body block moved by `by`; `false` when the
/// address does not begin with one (a box in a note or a header).
fn shift_address(id: &mut String, by: i64) -> bool {
    let digits = id.bytes().take_while(u8::is_ascii_digit).count();
    let Ok(block) = id[..digits].parse::<i64>() else {
        return false;
    };
    id.replace_range(..digits, &(block + by).to_string());
    true
}

/// Move the block numbers `node` names by `by`; whether it names any.
fn shift_node(node: &mut A11yNode, by: i64) -> bool {
    fn shift_boxes(nodes: &mut [A11yNode], by: i64) -> bool {
        let mut any = false;
        for node in nodes {
            any |= match node {
                A11yNode::Paragraph(p) => {
                    let mut named = false;
                    for object in p.runs.iter_mut().filter_map(|r| r.object.as_mut()) {
                        named |= object.kind == bridge::A11yObjectKind::TextBox
                            && shift_address(&mut object.id, by);
                    }
                    named
                }
                A11yNode::TextBox(b) => {
                    let named = shift_address(&mut b.id, by);
                    shift_boxes(&mut b.nodes, by) || named
                }
                /* The number of a table in a text box is one of the box. */
                A11yNode::Table(t) => {
                    let mut named = false;
                    for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        named |= shift_boxes(&mut cell.nodes, by);
                    }
                    named
                }
                /* Their boxes are addressed by the note, by the part. */
                A11yNode::Note(_) | A11yNode::Story(_) | A11yNode::Comment(_) => false,
            };
        }
        any
    }
    let named = shift_boxes(std::slice::from_mut(node), by);
    if let A11yNode::Table(t) = node {
        t.block_index = (i64::from(t.block_index) + by) as u32;
        return true;
    }
    named
}

/// The node of a header or footer part.
fn a11y_story(
    header: bool,
    rid: &str,
    blocks: &[engine::Block],
    dirs: A11yDirs<'_>,
    scope: A11yScope<'_>,
) -> A11yNode {
    let id_prefix = format!("{rid}:");
    let place = engine::StoryRef::of(part_root(header, rid));
    let scope = A11yScope {
        id_prefix: &id_prefix,
        place: &place,
        ..scope
    };
    A11yNode::Story(bridge::A11yStory {
        header,
        rid: rid.to_string(),
        nodes: build_a11y_nodes_of(blocks, dirs, scope),
    })
}

fn part_root(header: bool, rid: &str) -> StoryRoot {
    match header {
        true => StoryRoot::Header(rid.to_owned()),
        false => StoryRoot::Footer(rid.to_owned()),
    }
}

impl A11yMemory {
    /// Issue #829 — `by` blocks came (or went) in front of the nodes `from..`
    /// of the body.
    fn shift(&mut self, from: usize, by: i64) -> Option<A11yPatch> {
        let body = self.starts.last().copied().unwrap_or(0);
        if by == 0 {
            return None;
        }
        let mut named = (from..body).filter(|&i| shift_node(&mut self.nodes[i], by));
        let first = named.next()?;
        let last = named.last().unwrap_or(first);
        Some(A11yPatch::Shift {
            index: first as u32,
            count: (last + 1 - first) as u32,
            by: by as i32,
        })
    }
}

impl Engine {
    fn a11y_directions(&self) -> (ShapingDirection, ShapingDirection) {
        (self.document_direction(), self.layout_base_direction())
    }

    /// Run `read` with what every node of the mirror is read with: what its
    /// `fields` say, the note `markers` and the footnotes `told` already.
    fn read_a11y<R>(
        &self,
        fields: &FieldTeller<'_>,
        markers: &HashMap<engine::NoteAnchor, String>,
        told: HashSet<engine::NoteAnchor>,
        read: impl FnOnce(A11yDirs<'_>, A11yScope<'_>, &A11yNotes<'_>) -> R,
    ) -> R {
        let doc = self.undo.current();
        /* Issues #552 / #731 — the DOCUMENT's default direction, and what
        each paragraph resolves its own from. */
        let headings = engine::toc::HeadingLevels::of(doc);
        let threads = a11y_review::Threads::of(doc);
        let (document, base) = self.a11y_directions();
        let dirs = A11yDirs {
            headings: &headings,
            threads: &threads,
            document: match document {
                ShapingDirection::Rtl => Direction::Rtl,
                ShapingDirection::Ltr => Direction::Ltr,
            },
            styles: doc.style_cascade(),
            base,
            charts: doc.charts.as_deref(),
            fields,
        };
        /* Issue #203 — the body walk carries the note context: reference
        marks read as their document-order markers, and each footnote's
        region follows the paragraph of its first reference. */
        let notes = A11yNotes {
            doc,
            markers,
            emitted: RefCell::new(told),
        };
        let scope = A11yScope {
            notes: Some(&notes),
            /* Issue #356 — runs read the formatting the renderer paints. */
            sctx: Some(StyleContext::of(doc)),
            ..A11yScope::BODY
        };
        read(dirs, scope, &notes)
    }

    #[cfg(test)]
    pub(super) fn build_a11y_nodes(&self) -> Vec<A11yNode> {
        self.read_a11y_in_full().nodes
    }

    /// The mirror's node list for the document as it is: the body's blocks,
    /// the referenced header and footer parts, the endnotes
    /// (PHASE_4_HEADLESS_UI.md §10).
    fn read_a11y_in_full(&self) -> A11yMemory {
        let doc = self.undo.current();
        let numbers = if doc.footnote_stories.is_empty() && doc.endnote_stories.is_empty() {
            Rc::default()
        } else {
            self.painted_note_numbers(doc)
        };
        let mut starts = Vec::with_capacity(doc.blocks.len() + 1);
        let shown = self.shown_fields(None);
        let fields = FieldTeller::new(&shown);
        let told = HashSet::new();
        let nodes = self.read_a11y(&fields, &numbers.markers, told, |dirs, scope, notes| {
            let mut nodes = Vec::new();
            for (i, b) in doc.blocks.iter().enumerate() {
                starts.push(nodes.len());
                push_a11y_block(&mut nodes, i, b, dirs, scope);
            }
            starts.push(nodes.len());
            /* Issue #73 — mirror every REFERENCED header/footer part so
            screen readers can reach band text (deduped by rid, stable
            body → headers → footers order; the delta differ handles the
            rest). Issue #278 — their references are numbered with the
            document's notes: marks read as their markers, and a footnote
            not already mirrored after a body reference gets its region
            after the band paragraph. */
            doc.for_each_referenced_story(&mut |is_header, rid, blocks| {
                nodes.push(a11y_story(is_header, rid, blocks, dirs, scope));
            });
            /* Issue #203 — endnotes: one region each, in the order they
            count, as the contiguous tail of the tree (the mirror wraps it in
            a `role="doc-endnotes"` section). */
            if !doc.endnote_stories.is_empty() {
                let order = doc.notes_in_order(doc.hidden_on_screen(), &numbers.order);
                let endnote =
                    |r: &&engine::NoteReference| r.anchor.kind == engine::NoteKind::Endnote;
                for r in order.iter().filter(endnote) {
                    let marker = notes.markers.get(&r.anchor).cloned().unwrap_or_default();
                    nodes.extend(build_a11y_note(doc, r.anchor, &marker, dirs));
                }
            }
            nodes
        });
        A11yMemory {
            doc: doc.clone(),
            directions: self.a11y_directions(),
            numbered_by_page: NumberedByPage::of(doc).is_some(),
            markers: numbers.markers.clone(),
            fields: ToldFields::new(fields.into_told(), &shown),
            nodes,
            starts,
            #[cfg(test)]
            read: doc.blocks.len(),
        }
    }

    /// Build an incremental accessibility delta (Backlog #10). The first call
    /// on an engine instance emits a single `Replace` — there is no prior tree
    /// to diff, and a post-recovery engine must hand the UI a clean rebuild.
    /// Every later call goes on from what the mirror holds, so a keystroke that
    /// touches one paragraph emits exactly one `Update`.
    pub(super) fn build_a11y_delta(&mut self) -> Vec<A11yPatch> {
        /* Issue #47 — of the page: what a review view leaves out of it is not
        read either. */
        self.in_view(|e| {
            let (memory, patches) = match e.a11y_cache.take() {
                Some(last) => e.a11y_since(last),
                None => {
                    let now = e.read_a11y_in_full();
                    let nodes = now.nodes.clone();
                    let tree = A11yTree { nodes };
                    (now, vec![A11yPatch::Replace { tree }])
                }
            };
            e.a11y_cache = Some(memory);
            patches
        })
    }

    /// Issue #237 — whether the pages number the notes another way than the
    /// mirror says: laying out more of a document can, and that is no edit.
    /// Issue #854 — or say something else in a field. While field codes are
    /// shown the pages are not those of the document.
    pub(super) fn mirror_says_something_else(&mut self) -> bool {
        if self.a11y_cache.is_none() {
            return false;
        }
        self.in_view(|e| {
            let Some(mirror) = &e.a11y_cache else {
                return false;
            };
            let now = || e.painted_note_numbers(e.undo.current());
            let by_page = mirror.numbered_by_page && !e.field_code_view;
            if by_page && mirror.markers != now().markers {
                return true;
            }
            let numbers = mirror.fields.blocks_with_numbers();
            mirror.fields.any_changed(&e.shown_fields(Some(numbers)))
        })
    }

    /// Issue #1071 — the delta when all that changed are some rows of one
    /// table, `None` for anything else. `fields`: what those in it said.
    fn a11y_rows_since(
        &self,
        last: &mut A11yMemory,
        (was, now): (Range<usize>, Range<usize>),
        (fields, shown): (ToldFields, &ShownFields<'_>),
    ) -> Option<Vec<A11yPatch>> {
        let doc = self.undo.current();
        if (was.len(), now.len()) != (1, 1) {
            return None;
        }
        let old = last.doc.blocks.get(was.start)?.as_table()?;
        let new = doc.blocks.get(now.start)?.as_table()?;
        let rows = rows_changed_in_place(old, new)?;
        /* Issue #915 — a row that takes no room has none in the mirror. */
        let whole = |d: &DocumentTree, t| d.hidden_on_screen().collapsed_rows(t).is_empty();
        if !whole(&last.doc, old) || !whole(doc, new) {
            return None;
        }
        let beside = fields.beside_rows(&rows);
        if beside.any_changed(shown) {
            return None;
        }
        let index = last.starts[was.start];
        let A11yNode::Table(node) = last.nodes.get_mut(index)? else {
            return None;
        };
        /* The numbers of the notes are those of the whole block, which are
        what they were; here only the rows are asked what they told. */
        let mut told: HashSet<engine::NoteAnchor> = new
            .rows
            .range(rows.clone())
            .flat_map(|r| &r.cells)
            .flat_map(|c| &c.blocks)
            .flat_map(|b| doc.note_references_in(b))
            .map(|r| r.anchor)
            .collect();
        if !told.is_empty() {
            let mut here = HashSet::new();
            for cell in node.rows[rows.clone()].iter().flat_map(|r| &r.cells) {
                footnotes_among(&cell.nodes, &mut here);
            }
            told.retain(|a| !here.contains(a));
        }
        let path = now.start.to_string();
        let teller = FieldTeller::new(shown);
        let read = self.read_a11y(&teller, &last.markers, told, |dirs, scope, _| {
            a11y_rows(new, rows.clone(), dirs, scope, &path)
        });
        let mut again = HashSet::new();
        for cell in [&node.rows[rows.clone()], &read]
            .into_iter()
            .flatten()
            .flat_map(|r| &r.cells)
        {
            footnotes_among(&cell.nodes, &mut again);
        }
        last.fields.put_back(beside);
        last.fields.add(teller.into_told(), &roots_of(again), shown);
        let then = &node.rows[rows.clone()];
        let patches = match then == read {
            true => Vec::new(),
            false => {
                let changed = a11y_delta::changed_rows(index as u32, rows.start, then, &read);
                changed.unwrap_or_else(|| {
                    vec![A11yPatch::Rows {
                        index: index as u32,
                        from: rows.start as u32,
                        removed: rows.len() as u32,
                        rows: read.clone(),
                    }]
                })
            }
        };
        node.rows.splice(rows, read);
        last.doc = doc.clone();
        #[cfg(test)]
        {
            last.read = 1;
        }
        Some(patches)
    }

    fn a11y_since(&self, mut last: A11yMemory) -> (A11yMemory, Vec<A11yPatch>) {
        let doc = self.undo.current();
        let mut change = ChangedBlocks::between(&last.doc, doc);

        /* The first node behind the change, in the mirror's list. */
        let behind = last.starts[change.old_end];
        let by = doc.blocks.len() as i64 - last.doc.blocks.len() as i64;
        let shift = last.shift(behind, by);

        /* What stands in a changed block is asked again with it. */
        let changed = change.first..change.old_end;
        let in_changed = last.fields.take_blocks(&changed, by);
        let mut numbers = last.fields.blocks_with_numbers();
        numbers.extend(change.first as u32..change.new_end as u32);
        let shown = self.shown_fields(Some(numbers));
        let (say_else, with_fields) = last.fields.to_read(&shown);

        let stories = ChangedStories::between(&last.doc, doc).and_then(|mut changed| {
            changed.join(with_fields);
            let blocks = blocks_with_footnotes(&changed, &last.doc, doc)?;
            Some((changed, blocks))
        });
        /* The same notes in the same sections: the numbers of the notes, the
        parts of the bands and the endnotes are what they were. */
        let ChangedBlocks {
            first,
            old_end,
            new_end,
        } = change;
        let goes_on = !last.numbered_by_page
            && last.directions == self.a11y_directions()
            && same_rules(&last.doc, doc)
            && last.doc.body_section == doc.body_section
            && ends_open(&last.doc) == ends_open(doc)
            && a11y_review::threads_go_on((&last.doc, &(first..old_end)), (doc, &(first..new_end)))
            && marks(&last.doc, first..old_end).eq(marks(doc, first..new_end));
        let Some((stories, with_notes)) = stories.filter(|_| goes_on) else {
            let now = self.read_a11y_in_full();
            let changed = a11y_delta::diff_a11y(&last.nodes, &now.nodes);
            return (now, shift.into_iter().chain(changed).collect());
        };
        let blocks = (first..old_end, first..new_end);
        if stories.is_empty()
            && say_else.is_empty()
            && let Some(rows) = self.a11y_rows_since(&mut last, blocks, (in_changed, &shown))
        {
            return (last, shift.into_iter().chain(rows).collect());
        }
        for block in with_notes.into_iter().chain(say_else) {
            change.take_in(block);
        }
        let ChangedBlocks {
            first,
            old_end,
            new_end,
        } = change;
        let (from, behind) = (last.starts[first], last.starts[old_end]);
        /* A footnote reads after its first reference. One the changed blocks
        refer to and did not hold was told in front of them. */
        let mut told: HashSet<engine::NoteAnchor> = marks(doc, first..new_end)
            .filter_map(|m| match m {
                Mark::Note(anchor, _) => Some(anchor),
                Mark::SectionEnd(_) => None,
            })
            .collect();
        if !told.is_empty() {
            let mut here = HashSet::new();
            footnotes_among(&last.nodes[from..behind], &mut here);
            told.retain(|a| !here.contains(a));
        }
        let mut starts = Vec::with_capacity(new_end - first);
        let fields = FieldTeller::new(&shown);
        let nodes = self.read_a11y(&fields, &last.markers, told, |dirs, scope, _| {
            let mut nodes = Vec::new();
            let blocks = doc.blocks.iter().enumerate();
            for (i, b) in blocks.skip(first).take(new_end - first) {
                starts.push(from + nodes.len());
                push_a11y_block(&mut nodes, i, b, dirs, scope);
            }
            nodes
        });
        let mut again = HashSet::new();
        footnotes_among(&last.nodes[from..behind], &mut again);
        footnotes_among(&nodes, &mut again);
        last.fields.take_blocks(&(first..new_end), 0);
        last.fields
            .add(fields.into_told(), &roots_of(again), &shown);
        let changed = a11y_delta::diff_a11y_behind(from, &last.nodes[from..behind], &nodes);
        let mut patches: Vec<A11yPatch> = shift.into_iter().chain(changed).collect();

        let grown = nodes.len() as i64 - (behind - from) as i64;
        for start in &mut last.starts[old_end..] {
            *start = (*start as i64 + grown) as usize;
        }
        last.starts.splice(first..old_end, starts);
        last.nodes.splice(from..behind, nodes);
        last.doc = doc.clone();
        #[cfg(test)]
        {
            last.read = new_end - first;
        }
        if !stories.is_empty() {
            self.read_behind_the_body(&mut last, &stories, &shown, &mut patches);
        }
        (last, patches)
    }

    /// Read the headers, footers and endnotes among `changed` again: a node
    /// each behind the body.
    fn read_behind_the_body(
        &self,
        last: &mut A11yMemory,
        changed: &ChangedStories,
        shown: &ShownFields<'_>,
        patches: &mut Vec<A11yPatch>,
    ) {
        let doc = self.undo.current();
        let body = last.starts.last().copied().unwrap_or(0);
        for index in body..last.nodes.len() {
            let fields = FieldTeller::new(shown);
            let mut again = HashSet::new();
            let now = match &last.nodes[index] {
                A11yNode::Story(s) => {
                    let part = (s.header, s.rid.clone());
                    let parts = if s.header { &doc.headers } else { &doc.footers };
                    let blocks = parts.get(&s.rid).filter(|_| changed.parts.contains(&part));
                    again.insert(part_root(part.0, &part.1));
                    blocks.map(|blocks| {
                        let told = HashSet::new();
                        self.read_a11y(&fields, &last.markers, told, |dirs, scope, _| {
                            a11y_story(part.0, &part.1, blocks, dirs, scope)
                        })
                    })
                }
                A11yNode::Note(n) => {
                    let anchor = engine::NoteAnchor {
                        kind: engine::NoteKind::Endnote,
                        id: n.note_id,
                    };
                    if changed.notes.contains(&anchor) {
                        let marker = last.markers.get(&anchor).cloned().unwrap_or_default();
                        again = roots_of([anchor]);
                        let told = HashSet::new();
                        self.read_a11y(&fields, &last.markers, told, |dirs, _, _| {
                            build_a11y_note(doc, anchor, &marker, dirs)
                        })
                    } else {
                        None
                    }
                }
                A11yNode::Paragraph(_)
                | A11yNode::Table(_)
                | A11yNode::TextBox(_)
                | A11yNode::Comment(_) => None,
            };
            let Some(now) = now else { continue };
            last.fields.add(fields.into_told(), &again, shown);
            let was = std::mem::replace(&mut last.nodes[index], now);
            let now = std::slice::from_ref(&last.nodes[index]);
            patches.extend(a11y_delta::diff_a11y_behind(index, &[was], now));
            #[cfg(test)]
            {
                last.read += 1;
            }
        }
    }
}
