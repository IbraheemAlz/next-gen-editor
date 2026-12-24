//! Issue #852 — who marks right-to-left text.
//!
//! A WordprocessingML document says the direction of text on its runs
//! (`<w:rtl/>`), and Word reads nothing else: an Arabic word in an unmarked
//! run is drawn in the Latin size and face, and the punctuation around it
//! stands on the wrong side. So text is marked as it enters the model, by the
//! ONE rule of [`text_pipeline::typed_marks`]: the marks that make Word show a
//! line in the order it has on this screen.
//!
//! [`DocumentTree::with_run_marks`] is the one door. Every edit goes through
//! it on its way to the undo stack (engine-wasm `Engine::push_edit`): it
//! compares the tree with the one before the edit and reads the paragraphs
//! whose text or direction differ. No command has to know about it, and a file
//! that was only opened stays as it is.
//!
//! **What was there keeps what its author said.** A character whose mark is
//! not the rule's (a file written without marks, one that marks everything) is
//! left alone, and what comes in beside such text is marked like it: a letter
//! typed into an unmarked Arabic word must not fall out of the word. All other
//! text follows the rule, also when an edit beside it or a new direction of
//! its paragraph changes what the rule says: the space between an Arabic and
//! a Latin word belongs to the Arabic text once the Latin word is gone.
//!
//! **What an edit only moves was there too** (issue #1210): the cells behind a
//! new column, sorted rows, the text of merged cells, a copied header. A
//! paragraph the changed part of the old tree held ([`Held`]) stays as it is,
//! wherever it stands now; the rest is compared place by place. A number put
//! in the place of another takes over what its author said about that one (a
//! page number filled in anew): alone in its paragraph it has no other text to
//! go by. The text of a footnote that became an endnote was there in that
//! kind's style (issue #1340, [`Edit::held_in_style`]).
//!
//! **In review mode** a changed mark of text that was there is a tracked
//! formatting change (`<w:rPrChange>`), so rejecting everything gives back
//! every run as it was.
//!
//! The mark of a paragraph (its pilcrow) says the paragraph's direction, as
//! Word writes it.

use std::cell::{LazyCell, OnceCell};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{ShapingDirection, TypedKind, TypedMark, first_strong_direction, typed_marks};

use crate::text_language::LangSlot;
use crate::tracked_format::Look;
use crate::{
    Block, DocumentTree, GrabBag, InlineKind, Lang, NoteKind, NoteStory, Paragraph, Parts,
    ReviewStamp, RevisionKind, Shared, SpanStyle, StyleCascade, Table, TableCellLayer, TableRow,
    TableStyle, TextBoxStory, TextDirection, Vector, resolve_row_layers,
};

#[cfg(test)]
thread_local! {
    /// How many stories beside the body were compared.
    pub(crate) static STORIES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Stands for the end of a paragraph among its characters.
const END: char = '\u{2029}';

/// Two texts are compared character by character while the product of their
/// lengths stays below this; past it a paragraph that changed in several
/// places counts as new between the first and the last of them.
const MOST_COMPARED: usize = 1 << 20;

/// The language a run names whose text is in the Hebrew script, or no longer
/// is.
const HEBREW: &str = "he-IL";
const ARABIC: &str = "ar-SA";

impl DocumentTree {
    /// This tree, an edit of `before`, with the runs of the text the edit
    /// reached marked by the rule (module docs), in every story. `before` is
    /// an empty tree for a document that is all new. `review`: review mode is
    /// on.
    pub fn with_run_marks(
        mut self,
        before: &DocumentTree,
        review: Option<ReviewStamp<'_>>,
    ) -> DocumentTree {
        let edit = Edit {
            was: Styles::of(before),
            now: Styles::of(&self),
            review,
            held: &|_| false,
        };
        let blocks = edit.body(&before.blocks, &self.blocks);
        /* A part or a note with a new id is a copy of another one, or new.
        What the edit did not write is not read (issue #922). */
        type Bands = Shared<Parts<String, Vec<Block>>>;
        let bands = || before.headers.values().chain(before.footers.values());
        let bands = LazyCell::new(|| Held::of(bands().flatten()));
        let parts = |was: &Bands, now: &Bands| {
            let part = |(rid, was, now): (&String, Option<&Vec<Block>>, &Vec<Block>)| {
                let changed = match was {
                    Some(was) => edit.story(was, now),
                    None => edit.within(&|p| bands.has(p)).story(&[], now),
                };
                Some((rid.clone(), changed?))
            };
            now.written_since(was).filter_map(part).collect::<Vec<_>>()
        };
        let headers = parts(&before.headers, &self.headers);
        let footers = parts(&before.footers, &self.footers);
        type Notes = Shared<Parts<i32, NoteStory>>;
        let stories = || {
            before
                .footnote_stories
                .values()
                .chain(before.endnote_stories.values())
        };
        let stories = LazyCell::new(|| Held::of(stories().flat_map(|n| &n.body)));
        let notes = |kind: NoteKind, was: &Notes, now: &Notes| {
            let other = before.style_answering_to(kind.other().text_style());
            let moved = |p: &Paragraph| stories.has(p) || edit.held_in_style(&stories, p, other);
            let note = |(id, was, now): (&i32, Option<&NoteStory>, &NoteStory)| {
                let changed = match was {
                    Some(was) => edit.story(&was.body, &now.body),
                    None => edit.within(&moved).story(&[], &now.body),
                };
                Some((*id, changed?))
            };
            now.written_since(was).filter_map(note).collect::<Vec<_>>()
        };
        let footnotes = notes(
            NoteKind::Footnote,
            &before.footnote_stories,
            &self.footnote_stories,
        );
        let endnotes = notes(
            NoteKind::Endnote,
            &before.endnote_stories,
            &self.endnote_stories,
        );

        if let Some(blocks) = blocks {
            self.blocks = blocks;
        }
        for (rid, blocks) in headers {
            self.hf_dirty.headers.insert(rid.clone());
            self.headers.insert(rid, blocks);
        }
        for (rid, blocks) in footers {
            self.hf_dirty.footers.insert(rid.clone());
            self.footers.insert(rid, blocks);
        }
        for (kind, notes) in [
            (NoteKind::Footnote, footnotes),
            (NoteKind::Endnote, endnotes),
        ] {
            for (id, blocks) in notes {
                match kind {
                    NoteKind::Footnote => self.notes_dirty.footnotes = true,
                    NoteKind::Endnote => self.notes_dirty.endnotes = true,
                }
                if let Some(note) = self.note_stories_mut(kind).get_mut(&id) {
                    note.body = blocks;
                    note.dirty = true;
                    note.source_xml = None;
                }
            }
        }
        self
    }
}

impl Paragraph {
    /// Every run marked by the rule, for text from a source that says the
    /// direction of a paragraph and not that of its runs (DrawingML).
    pub fn with_typed_marks(self) -> Paragraph {
        let plain = DocumentTree::default();
        marked(Styles::of(&plain), &[], self)
    }

    /// `text` as if typed into an empty paragraph: right-to-left when its
    /// first letter is (issue #731), its runs marked. For text the model
    /// holds without a paragraph of its own (a comment).
    pub fn typed(text: &str) -> Paragraph {
        let rtl = first_strong_direction(text) == Some(ShapingDirection::Rtl);
        Paragraph {
            text: text.to_string(),
            props: crate::ParaProperties {
                direction: rtl.then_some(TextDirection::Rtl),
                ..Default::default()
            },
            ..Default::default()
        }
        .with_typed_marks()
    }
}

/// `now` with its runs marked, `was` what it was before the edit.
fn marked(styles: Styles<'_>, was: &[&Paragraph], now: Paragraph) -> Paragraph {
    let edit = Edit {
        was: styles,
        now: styles,
        review: None,
        held: &|_| false,
    };
    let mut plan = Plan::new();
    edit.paragraphs(was, &[(0, &now)], &mut plan);
    let mut out = Block::Paragraph(now);
    for (_, change) in &plan {
        edit.change(&mut out, change);
    }
    match out {
        Block::Paragraph(p) => p,
        Block::Table(_) => unreachable!("a paragraph stays one"),
    }
}

/// The styles of a tree as the text at one place of it reads them.
#[derive(Clone, Copy)]
struct Styles<'a> {
    cascade: StyleCascade<'a>,
    defaults: &'a SpanStyle,
    /// The document's table styles; none where no table is read.
    tables: Option<&'a HashMap<String, TableStyle>>,
}

impl<'a> Styles<'a> {
    fn of(doc: &'a DocumentTree) -> Self {
        Styles {
            cascade: doc.style_cascade(),
            defaults: &doc.style_run_defaults,
            tables: Some(&doc.table_styles),
        }
    }

    /// In a table cell whose table style gives its text `layer`.
    fn in_cell<'b>(self, layer: Option<&'b TableCellLayer>) -> Styles<'b>
    where
        'a: 'b,
    {
        Styles {
            cascade: self.cascade.in_table_cell(layer),
            ..self
        }
    }

    /// Whether `p` reads from right to left, as its file says it: one that
    /// says nothing reads from left to right in Word.
    fn is_rtl(&self, p: &Paragraph) -> bool {
        let own = p.props.direction;
        own.or_else(|| self.cascade.direction(p.style_id.as_deref())) == Some(TextDirection::Rtl)
    }

    /// The formatting the runs of `p` start from.
    fn runs(&self, p: &Paragraph) -> SpanStyle {
        self.cascade.run(self.defaults, p.style_id.as_deref())
    }

    /// There is nothing about `p` this rule could change: left-to-right text
    /// that no run marks, in a left-to-right paragraph.
    fn is_plain(&self, p: &Paragraph) -> bool {
        /* Nothing below U+0590 is right-to-left text or a mark of it. */
        !p.text.chars().any(|c| c >= '\u{590}')
            && p.spans.iter().all(|s| s.style.rtl.is_none())
            && p.mark_style.as_deref().is_none_or(|m| m.rtl.is_none())
            && !self.is_rtl(p)
            && self.runs(p).rtl.is_none()
    }
}

/// Issue #1210 — what the part of the old tree an edit reached held, to know
/// again what the edit only moved.
#[derive(Default)]
struct Held<'a> {
    blocks: Vec<&'a Block>,
    rows: Vec<&'a TableRow>,
    /// Its paragraphs, once somebody asks.
    paragraphs: OnceCell<HashMap<Known<'a>, Vec<&'a Paragraph>>>,
}

/// What two paragraphs have to share before they are compared.
type Known<'a> = (&'a str, Option<&'a str>, bool);

impl<'a> Held<'a> {
    fn of(blocks: impl IntoIterator<Item = &'a Block>) -> Self {
        Held {
            blocks: blocks.into_iter().collect(),
            ..Held::default()
        }
    }

    /// Whether a paragraph like `p` was there.
    fn has(&self, p: &Paragraph) -> bool {
        let paragraphs = self.paragraphs.get_or_init(|| {
            let mut out = HashMap::new();
            let mut open = self.blocks.clone();
            open.extend(self.rows.iter().flat_map(|row| blocks_of(row)));
            while let Some(block) = open.pop() {
                match block {
                    Block::Paragraph(p) => {
                        let like: &mut Vec<&Paragraph> = out.entry(known(p)).or_default();
                        /* A thousand empty cells are one paragraph. */
                        if !like.last().is_some_and(|q| same_paragraph(q, p)) {
                            like.push(p);
                        }
                        open.extend(text_boxes(p).flat_map(|(_, story)| &story.body));
                    }
                    Block::Table(t) => open.extend(t.rows.iter().flat_map(blocks_of)),
                }
            }
            out
        });
        let like = paragraphs.get(&known(p));
        like.is_some_and(|like| like.iter().any(|q| same_paragraph(p, q)))
    }
}

fn known(p: &Paragraph) -> Known<'_> {
    let rtl = p.props.direction == Some(TextDirection::Rtl);
    (&p.text, p.style_id.as_deref(), rtl)
}

fn blocks_of(row: &TableRow) -> impl Iterator<Item = &Block> {
    row.cells.iter().flat_map(|cell| &cell.blocks)
}

/// A character before the edit.
#[derive(Clone, Copy)]
struct Was {
    kind: TypedKind,
    /// The mark the rule gave it, the one it had, and what its own run said.
    rule: bool,
    rtl: bool,
    own: Option<bool>,
}

impl Was {
    /// Its mark is not the rule's: somebody else made it.
    fn is_said(self) -> bool {
        self.rule != self.rtl
    }
}

/// A character after it.
struct Char {
    at: u32,
    len: u32,
    rule: TypedMark,
    /// The mark it has.
    rtl: bool,
    /// `None`: it is new.
    was: Option<Was>,
    /// It stands in no run (a formula): nothing marks it.
    runless: bool,
}

impl Char {
    /// The mark it has for good: its author's, or the rule's when that says
    /// what it said before.
    fn settled(&self) -> Option<bool> {
        match self.was? {
            was if was.is_said() => Some(self.rtl),
            was => (was.rule == self.rule.rtl).then_some(was.rule),
        }
    }
}

/// What has to change in a list of blocks: which one, and what of it.
type Plan = Vec<(usize, Change)>;

enum Change {
    Paragraph {
        marks: Box<Marks>,
        /// Its text boxes, by their place among its inline objects.
        boxes: Vec<(usize, Plan)>,
    },
    /// The cells, by row and place in it.
    Table(Vec<(usize, usize, Plan)>),
}

/// What has to change in one paragraph.
#[derive(Default)]
struct Marks {
    /// Ascending, disjoint.
    stretches: Vec<Stretch>,
    /// What the paragraph's mark says from now on.
    end: Option<Option<bool>>,
    /// It was there before the edit.
    knows_end: bool,
    /// The formatting the runs start from.
    runs: SpanStyle,
}

struct Stretch {
    start: u32,
    end: u32,
    /// What the run says from now on.
    own: Option<Option<bool>>,
    /// The run has to name the Hebrew language, or another one.
    hebrew: Option<bool>,
    /// The text was there before the edit.
    known: bool,
}

struct Edit<'a> {
    was: Styles<'a>,
    now: Styles<'a>,
    review: Option<ReviewStamp<'a>>,
    /// Whether the changed part of the old tree held a paragraph like this
    /// one ([`Held::has`]).
    held: &'a dyn Fn(&Paragraph) -> bool,
}

impl Edit<'_> {
    /// The same edit in a part of the tree that held what `held` knows.
    fn within<'b>(&'b self, held: &'b dyn Fn(&Paragraph) -> bool) -> Edit<'b> {
        Edit { held, ..*self }
    }

    /// Whether `held` has `p` in the paragraph style `style`, one that says
    /// the same about the direction of its runs.
    fn held_in_style(&self, held: &Held, p: &Paragraph, style: Option<&str>) -> bool {
        let was = Paragraph {
            style_id: style.map(str::to_owned),
            ..p.clone()
        };
        self.was.runs(&was).rtl == self.now.runs(p).rtl && held.has(&was)
    }

    /* ---- what differs ---- */

    fn body(&self, was: &Vector<Block>, now: &Vector<Block>) -> Option<Vector<Block>> {
        /* A tree and its edit share the blocks the edit did not reach. */
        let (new, old) = now.changed_since(was);
        let head = new.start;
        let was: Vec<&Block> = was.iter_from(old.start).take(old.len()).collect();
        let middle: Vec<&Block> = now.iter_from(head).take(new.len()).collect();

        let held = Held::of(was.iter().copied());
        let plan = self.within(&|p| held.has(p)).blocks(&was, &middle);
        if plan.is_empty() {
            return None;
        }
        let mut out = now.clone();
        for (at, change) in &plan {
            if let Some(block) = out.get_mut(head + at) {
                self.change(block, change);
            }
        }
        Some(out)
    }

    /// The blocks of a story that is not the body, where they change.
    fn story(&self, was: &[Block], now: &[Block]) -> Option<Vec<Block>> {
        #[cfg(test)]
        STORIES_READ.set(STORIES_READ.get() + 1);
        let held = Held::of(was);
        let plan = match was {
            [] => self.list(was, now),
            _ => self.within(&|p| held.has(p)).list(was, now),
        };
        (!plan.is_empty()).then(|| {
            let mut out = now.to_vec();
            self.apply(&mut out, &plan);
            out
        })
    }

    fn list(&self, was: &[Block], now: &[Block]) -> Plan {
        let refs = |blocks| -> Vec<&Block> { <[Block]>::iter(blocks).collect() };
        self.blocks(&refs(was), &refs(now))
    }

    fn blocks(&self, was: &[&Block], now: &[&Block]) -> Plan {
        let (head, tail) = common(was, now, |a, b| same_block(a, b));
        let was = &was[head..was.len() - tail];
        let now = &now[head..now.len() - tail];
        let mut plan = Plan::new();
        if was.len() == now.len() {
            for (k, (a, b)) in was.iter().zip(now).enumerate() {
                match (a, b) {
                    (Block::Paragraph(p), Block::Paragraph(q)) => {
                        self.paragraphs(&[p], &[(head + k, q)], &mut plan);
                    }
                    (_, Block::Paragraph(q)) => self.paragraphs(&[], &[(head + k, q)], &mut plan),
                    (a, Block::Table(u)) => self.table(as_table(a), u, head + k, &mut plan),
                }
            }
            return plan;
        }
        /* Paragraphs were split, joined, put in or taken out: their text is
        compared as a whole. */
        let old: Vec<&Paragraph> = was.iter().filter_map(|b| b.as_paragraph()).collect();
        let new = now.iter().enumerate();
        let new = new.filter_map(|(k, b)| Some((head + k, b.as_paragraph()?)));
        self.paragraphs(&old, &new.collect::<Vec<_>>(), &mut plan);
        let old: Vec<&Table> = was.iter().filter_map(|b| as_table(b)).collect();
        let tables = now.iter().enumerate();
        let tables = tables.filter_map(|(k, b)| Some((head + k, as_table(b)?)));
        let all_there = tables.clone().count() == old.len();
        for (nth, (k, table)) in tables.enumerate() {
            let was = old.get(nth).copied().filter(|_| all_there);
            self.table(was, table, k, &mut plan);
        }
        plan
    }

    fn table(&self, was: Option<&Table>, now: &Table, at: usize, plan: &mut Plan) {
        let none = Vector::new();
        let old = was.map_or(&none, |t| &t.rows);
        let (head, tail) = common_rows(old, &now.rows);
        let changed = Held {
            rows: old.range(head..old.len() - tail).collect(),
            ..Held::default()
        };
        let in_rows = |p: &Paragraph| changed.has(p);
        let held = was.map_or(self.held, |_| &in_rows);
        /* What the table's style gives the cells of the rows that differ. It
        reads every row of the table: asked once (issue #1124). */
        let layers = |styles: Styles, table: &Table| {
            let rows = head..table.rows.len() - tail;
            Some(resolve_row_layers(table, styles.tables?, rows))
        };
        let old_layers = was.and_then(|was| layers(self.was, was));
        let layers = layers(self.now, now);
        let mut cells = Vec::new();
        for row in head..now.rows.len() - tail {
            for (col, cell) in now.rows[row].cells.iter().enumerate() {
                let old = (row < old.len() - tail).then(|| old[row].cells.get(col));
                let old = old.flatten();
                let of_old = old.and(old_layers.as_ref());
                let inside = Edit {
                    was: self.was.in_cell(of_old.and_then(|l| l.layer(row, col))),
                    now: self
                        .now
                        .in_cell(layers.as_ref().and_then(|l| l.layer(row, col))),
                    review: self.review,
                    held,
                };
                let old = old.map_or(&[][..], |cell| cell.blocks.as_slice());
                let plan = inside.list(old, &cell.blocks);
                if !plan.is_empty() {
                    cells.push((row, col, plan));
                }
            }
        }
        if !cells.is_empty() {
            plan.push((at, Change::Table(cells)));
        }
    }

    /// `now`: paragraphs and their places among their neighbours, of whose
    /// text and text boxes some were in `was`.
    fn paragraphs(&self, was: &[&Paragraph], now: &[(usize, &Paragraph)], plan: &mut Plan) {
        let plain = |p: &Paragraph| self.now.is_plain(p) && text_boxes(p).next().is_none();
        if now.iter().all(|(_, p)| plain(p)) {
            return;
        }
        /* Text in its old place is compared with itself: the paragraph has
        another direction. */
        let in_place = matches!((was, now),
            ([p], [(_, q)]) if p.text == q.text && same_marks(p, q));
        let changed = now.iter().filter(|(_, p)| in_place || !(self.held)(p));
        let now: Vec<(usize, &Paragraph)> = changed.copied().collect();
        let now = now.as_slice();
        let marks = match now.iter().all(|(_, p)| self.now.is_plain(p)) {
            true => Vec::new(),
            false => self.marks(was, now),
        };
        let mut marks = marks.into_iter();
        let old: Vec<&TextBoxStory> = was
            .iter()
            .flat_map(|p| text_boxes(p))
            .map(|b| b.1)
            .collect();
        let all_there = now.iter().flat_map(|(_, p)| text_boxes(p)).count() == old.len();
        let mut old = old.into_iter();
        for (at, p) in now {
            let marks = marks.next().unwrap_or_default();
            let mut boxes = Vec::new();
            for (k, story) in text_boxes(p) {
                let was = old.next().filter(|_| all_there);
                let plan = self.list(was.map_or(&[][..], |b| b.body.as_slice()), &story.body);
                if !plan.is_empty() {
                    boxes.push((k, plan));
                }
            }
            if !marks.stretches.is_empty() || marks.end.is_some() || !boxes.is_empty() {
                let marks = Box::new(marks);
                plan.push((*at, Change::Paragraph { marks, boxes }));
            }
        }
    }

    /* ---- the rule ---- */

    /// What has to change in each of the paragraphs `now`.
    fn marks(&self, was: &[&Paragraph], now: &[(usize, &Paragraph)]) -> Vec<Marks> {
        let old: Vec<(char, Option<Was>)> = was.iter().flat_map(|p| self.characters(p)).collect();
        let ends = old.iter().filter(|(c, _)| *c == END).filter_map(|o| o.1);
        let ends: Vec<Was> = ends.filter(|was| was.is_said()).collect();
        let number = |rule: bool| {
            let mut said = old.iter().filter_map(|o| o.1).filter(|was| was.is_said());
            let was = said.find(|was| was.kind == TypedKind::Number && was.rule == rule)?;
            Some(was.rtl)
        };
        let numbers = [number(false), number(true)];
        let chars = now.iter().flat_map(|(_, p)| p.text.chars().chain([END]));
        let mut origins = origins(&old, &chars.collect::<Vec<_>>()).into_iter();
        let marks = |(_, p): &(usize, &Paragraph)| {
            let count = p.text.chars().count();
            let origins: Vec<Option<Was>> = origins.by_ref().take(count + 1).collect();
            self.marks_of(p, &origins, &ends, numbers)
        };
        now.iter().map(marks).collect()
    }

    /// The characters of `p`, a paragraph from before the edit, and its end.
    fn characters(&self, p: &Paragraph) -> Vec<(char, Option<Was>)> {
        let rtl = self.was.is_rtl(p);
        let level = self.was.runs(p).rtl;
        let rules = typed_marks(&p.text, base(rtl));
        let mut own = own_marks(p);
        let runless = runless(p);
        let was = |kind: TypedKind, rule: bool, own: Option<bool>| Was {
            kind,
            rule,
            rtl: own.or(level).unwrap_or(false),
            own,
        };
        let text = p.text.char_indices().map(|(at, c)| {
            let own = own(at as u32);
            let known = !runless.contains(&(at as u32));
            (c, known.then(|| was(rules[at].kind, rules[at].rtl, own)))
        });
        let own = p.mark_style.as_deref().and_then(|m| m.rtl);
        let end = was(TypedKind::Neutral, rtl, own);
        text.chain([(END, Some(end))]).collect()
    }

    /// `origins`: what each character of `p` and its end were before the edit;
    /// `ends`: the paragraph marks around it that somebody else made;
    /// `numbers`: how the numbers that stood here read when their author said
    /// it, by what the rule says.
    fn marks_of(
        &self,
        p: &Paragraph,
        origins: &[Option<Was>],
        ends: &[Was],
        numbers: [Option<bool>; 2],
    ) -> Marks {
        let rtl = self.now.is_rtl(p);
        let runs = self.now.runs(p);
        let level = runs.rtl;
        let now = |own: Option<bool>| own.or(level).unwrap_or(false);
        /* What a run has to say for its text to be marked so. */
        let says = |rtl: bool| (rtl != now(None)).then_some(rtl);

        let rules = typed_marks(&p.text, base(rtl));
        let mut own = own_marks(p);
        let runless = runless(p);
        let chars = p.text.char_indices().zip(origins);
        let chars: Vec<Char> = chars
            .map(|((at, c), was)| {
                let (rule, own) = (rules[at], own(at as u32));
                Char {
                    at: at as u32,
                    len: c.len_utf8() as u32,
                    rule,
                    rtl: now(own),
                    /* Text that says something else now is not the text that
                    was there: it was pasted over itself. */
                    was: was.filter(|was| was.own == own),
                    runless: runless.contains(&(at as u32)),
                }
            })
            .collect();
        let mut stretches: Vec<Stretch> = Vec::new();
        /* Whether the last right-to-left letter is a Hebrew one. */
        let mut hebrew = None;
        for (c, rtl) in chars.iter().zip(values(&chars, numbers)) {
            if c.rule.kind == TypedKind::Letter && c.rule.rtl {
                hebrew = Some(c.rule.hebrew);
            }
            let other = rtl != c.rtl;
            let stretch = Stretch {
                start: c.at,
                end: c.at + c.len,
                own: other.then(|| says(rtl)),
                hebrew: hebrew.filter(|_| rtl && (other || c.was.is_none())),
                known: c.was.is_some(),
            };
            if c.runless || stretch.own.is_none() && stretch.hebrew.is_none() {
                continue;
            }
            match stretches.last_mut() {
                Some(last)
                    if last.end == stretch.start
                        && (last.own, last.hebrew, last.known)
                            == (stretch.own, stretch.hebrew, stretch.known) =>
                {
                    last.end = stretch.end;
                }
                _ => stretches.push(stretch),
            }
        }

        let own = p.mark_style.as_deref().and_then(|m| m.rtl);
        let end = origins.last().copied().flatten();
        let end = end.filter(|was| was.own == own);
        let said = |end: &&Was| end.rule == rtl;
        let wanted = match end {
            Some(was) if was.is_said() => now(own),
            Some(_) => rtl,
            None => ends.iter().find(said).map_or(rtl, |was| was.rtl),
        };
        Marks {
            stretches,
            end: (wanted != now(own)).then(|| says(wanted)),
            knows_end: end.is_some(),
            runs,
        }
    }

    /* ---- writing it down ---- */

    fn apply(&self, blocks: &mut [Block], plan: &Plan) {
        for (at, change) in plan {
            if let Some(block) = blocks.get_mut(*at) {
                self.change(block, change);
            }
        }
    }

    fn change(&self, block: &mut Block, change: &Change) {
        match (block, change) {
            (Block::Paragraph(p), Change::Paragraph { marks, boxes }) => {
                self.mark(p, marks);
                for (k, plan) in boxes {
                    let object = p.inline_objects.get_mut(*k);
                    if let Some(InlineKind::TextBox { story, .. }) = object.map(|o| &mut o.kind) {
                        self.apply(&mut story.body, plan);
                        story.dirty = true;
                    }
                }
            }
            (Block::Table(table), Change::Table(cells)) => {
                for (row, col, plan) in cells {
                    let row = table.rows.get_mut(*row);
                    if let Some(cell) = row.and_then(|row| row.cells.get_mut(*col)) {
                        self.apply(&mut cell.blocks, plan);
                    }
                }
                table.dirty = true;
                table.source_xml = None;
            }
            _ => {}
        }
    }

    fn mark(&self, p: &mut Paragraph, marks: &Marks) {
        let look =
            |p: &Paragraph| Look::new(self.now.cascade, self.now.defaults, p.style_id.as_deref());
        if let (Some(first), Some(last)) = (marks.stretches.first(), marks.stretches.last()) {
            let (lo, hi) = (first.start, last.end);
            if let Some(review) = self.review {
                let changed = marks.stretches.iter();
                for s in changed.filter(|s| s.known && s.own.is_some()) {
                    for (lo, hi) in outside_insertions(p, s.start, s.end) {
                        p.record_format_change(lo, hi, review.author, review.date);
                    }
                }
            }
            let edges = marks.stretches.iter().flat_map(|s| [s.start, s.end]);
            let edges: Vec<u32> = edges.collect();
            let restyled = p.restyle_pieces(lo, hi, &edges, |at, mut style| {
                let k = marks.stretches.partition_point(|s| s.end <= at);
                let Some(s) = marks.stretches.get(k).filter(|s| s.start <= at) else {
                    return style;
                };
                if let Some(own) = s.own {
                    style.rtl = own;
                }
                if let Some(hebrew) = s.hebrew {
                    let shown = self.now.cascade.text_style(&marks.runs, Some(&style));
                    if shown.lang.as_deref().is_some_and(Lang::is_hebrew) != hebrew {
                        let tag = if hebrew { HEBREW } else { ARABIC };
                        style.name_language(LangSlot::ComplexScript, tag);
                    }
                }
                style
            });
            if restyled.spans != p.spans {
                *p = restyled;
            }
            p.drop_restored_format_changes(lo, hi, &look(p));
        }
        if let Some(own) = marks.end {
            /* A mark put in under review too: taken back, it hands its first
            look to the mark behind it (`take_back_mark`). */
            if let Some(review) = self.review
                && marks.knows_end
            {
                p.record_mark_format_change(review.author, review.date);
            }
            let mut mark = p.mark_look();
            mark.rtl = own;
            p.set_mark_look(mark);
            p.dirty = true;
            p.source_xml = None;
            p.drop_restored_mark_change(&look(p));
        }
    }
}

fn base(rtl: bool) -> ShapingDirection {
    match rtl {
        true => ShapingDirection::Rtl,
        false => ShapingDirection::Ltr,
    }
}

fn as_table(block: &Block) -> Option<&Table> {
    match block {
        Block::Table(table) => Some(table),
        Block::Paragraph(_) => None,
    }
}

/// How many items two lists have in common at their beginning, and behind
/// that at their end.
fn common<T, U>(a: &[T], b: &[U], same: impl Fn(&T, &U) -> bool) -> (usize, usize) {
    let same = |(a, b): &(&T, &U)| same(a, b);
    let head = a.iter().zip(b).take_while(same).count();
    let ends = a[head..].iter().rev().zip(b[head..].iter().rev());
    (head, ends.take_while(same).count())
}

/// [`common`] of two tables' rows. A row an edit did not reach is the very
/// same one (issue #1071).
fn common_rows(a: &Vector<TableRow>, b: &Vector<TableRow>) -> (usize, usize) {
    let same = |(a, b): &(&Arc<TableRow>, &Arc<TableRow>)| Arc::ptr_eq(a, b) || same_row(a, b);
    let head = a.iter_shared().zip(b.iter_shared()).take_while(same);
    let head = head.count();
    let ends = a.iter_shared().rev().zip(b.iter_shared().rev());
    let most = a.len().min(b.len()) - head;
    (head, ends.take(most).take_while(same).count())
}

fn same_row(a: &TableRow, b: &TableRow) -> bool {
    let cells = a.cells.iter().zip(&b.cells);
    a.cells.len() == b.cells.len()
        && cells
            .into_iter()
            .all(|(a, b)| same_blocks(&a.blocks, &b.blocks))
}

fn same_blocks(a: &[Block], b: &[Block]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_block(a, b))
}

/// Nothing this rule reads differs.
fn same_block(a: &Block, b: &Block) -> bool {
    match (a, b) {
        (Block::Paragraph(a), Block::Paragraph(b)) => same_paragraph(a, b),
        (Block::Table(a), Block::Table(b)) => {
            let rows = a.rows.iter_shared().zip(b.rows.iter_shared());
            a.rows.len() == b.rows.len()
                && rows
                    .into_iter()
                    .all(|(a, b)| Arc::ptr_eq(a, b) || same_row(a, b))
        }
        _ => false,
    }
}

fn same_paragraph(a: &Paragraph, b: &Paragraph) -> bool {
    let mark = |p: &Paragraph| p.mark_style.as_deref().and_then(|m| m.rtl);
    a.text == b.text
        && a.props.direction == b.props.direction
        && a.style_id == b.style_id
        && mark(a) == mark(b)
        && same_marks(a, b)
        && {
            let boxes = |p| text_boxes(p).map(|(_, story)| &story.body);
            boxes(a).count() == boxes(b).count()
                && boxes(a).zip(boxes(b)).all(|(a, b)| same_blocks(a, b))
        }
}

/// The runs of two paragraphs with the same text say the same.
fn same_marks(a: &Paragraph, b: &Paragraph) -> bool {
    let said = |p: &Paragraph| {
        let mut out: Vec<(u32, u32, bool)> = Vec::new();
        for s in &p.spans {
            match (s.style.rtl, out.last_mut()) {
                (Some(rtl), Some(last)) if last.1 == s.start && last.2 == rtl => last.1 = s.end,
                (Some(rtl), _) => out.push((s.start, s.end, rtl)),
                (None, _) => {}
            }
        }
        out
    };
    said(a) == said(b)
}

/// The text boxes anchored in `p`, by their place among its inline objects.
fn text_boxes(p: &Paragraph) -> impl Iterator<Item = (usize, &TextBoxStory)> {
    p.inline_objects
        .iter()
        .enumerate()
        .filter_map(|(k, object)| {
            let InlineKind::TextBox { story, .. } = &object.kind else {
                return None;
            };
            Some((k, story.as_ref()))
        })
}

/// Where the objects of `p` stand that are in no run: `<m:oMath>` is a child
/// of the paragraph.
fn runless(p: &Paragraph) -> Vec<u32> {
    let objects = p.inline_objects.iter();
    let objects = objects.filter(|o| matches!(o.kind, InlineKind::Math { .. }));
    objects.map(|o| o.at).collect()
}

/// What the run at a byte of `p` says itself; asked in ascending order.
fn own_marks(p: &Paragraph) -> impl FnMut(u32) -> Option<bool> + '_ {
    let mut spans = p.spans.iter().peekable();
    move |at| {
        while spans.next_if(|s| s.end <= at).is_some() {}
        spans.peek().filter(|s| s.start <= at)?.style.rtl
    }
}

fn is_insertion(kind: RevisionKind) -> bool {
    matches!(kind, RevisionKind::Insert | RevisionKind::MoveTo)
}

/// The parts of `[lo, hi)` no pending insertion covers: rejecting one takes
/// its text away, whatever it looks like.
fn outside_insertions(p: &Paragraph, lo: u32, hi: u32) -> Vec<(u32, u32)> {
    let mut inserted: Vec<(u32, u32)> = p
        .revisions
        .iter()
        .filter(|r| is_insertion(r.kind) && r.start < hi && lo < r.end)
        .map(|r| (r.start, r.end))
        .collect();
    inserted.sort_unstable();
    let mut out = Vec::new();
    let mut from = lo;
    for (start, end) in inserted {
        if from < start {
            out.push((from, start));
        }
        from = from.max(end);
    }
    if from < hi {
        out.push((from, hi));
    }
    out
}

/// For every character of `now` the one of `was` it is; `None`: a new one.
fn origins(was: &[(char, Option<Was>)], now: &[char]) -> Vec<Option<Was>> {
    let (head, tail) = common(was, now, |(a, _), b| a == b);
    let mut out = vec![None; now.len()];
    for k in 0..head {
        out[k] = was[k].1;
    }
    for k in 1..=tail {
        out[now.len() - k] = was[was.len() - k].1;
    }
    let was = &was[head..was.len() - tail];
    let now = &now[head..now.len() - tail];
    if was.len().saturating_mul(now.len()) > MOST_COMPARED {
        return out;
    }
    /* The longest common subsequence: `len[i][j]` of `was[i..]`, `now[j..]`. */
    let width = now.len() + 1;
    let mut len = vec![0u32; (was.len() + 1) * width];
    for i in (0..was.len()).rev() {
        for j in (0..now.len()).rev() {
            len[i * width + j] = match was[i].0 == now[j] {
                true => len[(i + 1) * width + j + 1] + 1,
                false => len[(i + 1) * width + j].max(len[i * width + j + 1]),
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < was.len() && j < now.len() {
        if was[i].0 == now[j] {
            out[head + j] = was[i].1;
            (i, j) = (i + 1, j + 1);
        } else if len[(i + 1) * width + j] >= len[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The mark of every character: the one it has for good, else the rule's. But
/// where somebody marked the text around it in another way, a character goes
/// with the nearest one of its kind that the rule marks alike, the one in
/// front of it first; a number without any with the `numbers` that stood there.
fn values(text: &[Char], numbers: [Option<bool>; 2]) -> Vec<bool> {
    let settled = text.iter().map(|c| c.settled().unwrap_or(c.rule.rtl));
    let mut out: Vec<bool> = settled.collect();
    if numbers == [None; 2] && text.iter().zip(&out).all(|(c, rtl)| c.rule.rtl == *rtl) {
        return out;
    }
    /* The nearest settled character per kind and per mark of the rule. */
    type Nearest = [[Option<bool>; 2]; 3];
    let see = |nearest: &mut Nearest, c: &Char| {
        if let Some(rtl) = c.settled() {
            nearest[c.rule.kind as usize][usize::from(c.rule.rtl)] = Some(rtl);
        }
    };
    let mut behind = Nearest::default();
    let mut after = vec![Nearest::default(); text.len()];
    for (c, after) in text.iter().zip(&mut after).rev() {
        *after = behind;
        see(&mut behind, c);
    }
    let mut before = Nearest::default();
    for ((c, after), out) in text.iter().zip(&after).zip(&mut out) {
        if c.settled().is_none() {
            use TypedKind::{Letter, Neutral, Number};
            let kinds: &[TypedKind] = match c.rule.kind {
                Letter => &[Letter],
                Number => &[Number, Letter],
                Neutral => &[Letter, Neutral, Number],
            };
            let side = usize::from(c.rule.rtl);
            let nearest = |kind: &TypedKind| {
                let kind = *kind as usize;
                before[kind][side].or(after[kind][side])
            };
            let stood = || numbers[side].filter(|_| c.rule.kind == Number);
            *out = kinds
                .iter()
                .find_map(nearest)
                .or_else(stood)
                .unwrap_or(*out);
        }
        see(&mut before, c);
    }
    out
}

impl SpanStyle {
    /// Issue #852 — the run names `tag` as the language of its text of `slot`:
    /// in [`Self::lang`] and in the `<w:lang>` a save writes.
    pub(crate) fn name_language(&mut self, slot: LangSlot, tag: &str) {
        self.lang = Lang::merged_with(self.lang.take(), Some(Box::new(Lang::named(slot, tag))));
        let bag = self.grab_bag.get_or_insert_default();
        let named = bag.fragments.iter_mut().find_map(|f| {
            let renamed = with_language(f, slot, tag)?;
            *f = renamed;
            Some(())
        });
        if named.is_none() {
            /* The definition of a style leaves its bytes in `styles.xml`. The
            element that takes their place there says the other languages too
            (issue #1375). */
            let mut lang = String::from("<w:lang");
            for slot in LangSlot::ALL {
                if let Some(tag) = self.lang.as_deref().and_then(|l| l.of(slot)) {
                    lang.push(' ');
                    lang.push_str(attribute_of(slot));
                    lang.push('"');
                    crate::html::escape_attr_into(tag, &mut lang);
                    lang.push('"');
                }
            }
            lang.push_str("/>");
            GrabBag::push_into(&mut self.grab_bag, lang.into_bytes());
        }
    }
}

fn attribute_of(slot: LangSlot) -> &'static str {
    match slot {
        LangSlot::Latin => "w:val=",
        LangSlot::EastAsian => "w:eastAsia=",
        LangSlot::ComplexScript => "w:bidi=",
    }
}

/// The `<w:lang>` element `fragment` with the attribute of `slot` saying
/// `tag`; `None` for another element.
fn with_language(fragment: &[u8], slot: LangSlot, tag: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(fragment).ok()?;
    let rest = text.strip_prefix("<w:lang")?;
    if !rest.starts_with(|c: char| c.is_whitespace() || matches!(c, '/' | '>')) {
        return None;
    }
    /* The end of the start tag: the first `>` outside a value. */
    let mut quote = None;
    let end = text.char_indices().find(|&(_, c)| {
        match quote {
            Some(q) if c == q => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => return c == '>',
            _ => {}
        }
        false
    })?;
    let start_tag = &text[..end.0];
    let name = attribute_of(slot);
    let named = start_tag.match_indices(name).find(|(at, _)| {
        let before = start_tag[..*at].chars().next_back();
        before.is_some_and(char::is_whitespace)
    });
    let out = match named {
        Some((at, _)) => {
            let value = at + name.len();
            let quote = start_tag[value..].chars().next()?;
            let len = start_tag[value + 1..].find(quote)?;
            let after = value + 1 + len;
            format!("{}{tag}{}", &text[..=value], &text[after..])
        }
        None => {
            let at = start_tag.strip_suffix('/').unwrap_or(start_tag).len();
            let gap = match start_tag[..at].ends_with(char::is_whitespace) {
                true => "",
                false => " ",
            };
            format!("{}{gap}{name}\"{tag}\"{}", &text[..at], &text[at..])
        }
    };
    Some(out.into_bytes())
}

#[cfg(test)]
#[path = "run_direction_tests.rs"]
mod tests;
