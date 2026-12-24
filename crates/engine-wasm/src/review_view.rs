//! Issues #47 / #67 — the page through a review view.
//!
//! The document has ONE form, the stored one. Every position the engine
//! keeps (the selection, the open story, a composition, the undo carets, the
//! journal, a snapshot) and every position on the wire is a place in it,
//! whatever the page shows. A view ([`ReviewView`]) shows another document:
//! the one Accept All or Reject All would leave ([`ReviewLens`]).
//!
//! [`Engine::in_view`] is the ONE way to that document. It puts it in front
//! of the stored one ([`engine::UndoStack::show`]), takes the session across,
//! runs, and takes back what changed; nothing that runs inside (layout,
//! paint, carets, hit tests, find, the clipboard, the accessibility mirror,
//! the word count) knows of views. Who goes in:
//!
//! - a command with [`bridge::CommandMeta::reads_page`], whole
//!   (`apply_command`), its arguments and its reply taken across by
//!   [`super::review_wire`];
//! - an edit for what it paints, measures and answers
//!   (`render_document`, `selection_changed`), and for what it has to decide
//!   by what the user sees ([`Engine::planned_delete`], a toggle's state).
//!   What it changes, it changes in the stored document.
//!
//! In All Markup, and in a document without changes, nobody goes anywhere.

use std::cell::RefCell;

use super::*;
use engine::{BlockTally, ChangeTally, Reach, ReviewLens, ReviewView, StoryRef};

/// How the page shows tracked changes.
pub(crate) struct ReviewPage {
    pub(crate) view: ReviewView,
    /// Counts the switches ([`Engine::page_revision`]).
    switches: u64,
    /// The last lens, and what it was made of.
    lens: Option<(LensKey, Option<Arc<ReviewLens>>)>,
    /// `Some` while the shown document stands in front of the stored one.
    viewing: Option<Box<Viewing>>,
    /// Asked after every key ([`Engine::has_changes`],
    /// [`Engine::shown_image_count`]).
    changes: RefCell<ChangeTally>,
    pictures: RefCell<BlockTally>,
    pub(crate) taken: crate::taken_away::LastTaken,
    /// Where the reviewer is among the changes (`review_nav.rs`), and what the
    /// last decision was about.
    pub(crate) at_hand: Option<crate::review_nav::ChangeAtHand>,
    pub(crate) decided: Option<Vec<u32>>,
    /// What time the running command records at.
    pub(crate) clock: crate::command_clock::CommandClock,
}

impl Default for ReviewPage {
    fn default() -> Self {
        ReviewPage {
            view: ReviewView::default(),
            switches: 0,
            lens: None,
            viewing: None,
            changes: RefCell::default(),
            pictures: RefCell::new(BlockTally::of_pictures()),
            taken: RefCell::default(),
            at_hand: None,
            decided: None,
            clock: Default::default(),
        }
    }
}

/// A state of the stored document: the undo step, and the revision in it.
pub(crate) type StateKey = (Option<u64>, u64);
/// And the view its changes are shown in: Simple Markup and No Markup show the
/// same text, but only one of them knows which of its lines changed (issue
/// #1126).
type LensKey = (StateKey, ReviewView);

/// What the engine keeps that names places in the document.
#[derive(Clone)]
pub(crate) struct Session {
    pub(crate) selection: Option<SelectionState>,
    stash: Option<SelectionState>,
    pub(crate) story: StoryTarget,
    mark: Option<MarkSelection>,
    placed: Option<PlacedEnds>,
    pub(crate) composition: Option<CompositionState>,
    pub(crate) tracking: bool,
}

/// The note that the selection between `ends` holds its last mark, where it
/// was `live` on the other side ([`MarkSelection::by_paragraphs`]).
fn mark_between(
    ends: Option<(&BridgeLogicalPos, &BridgeLogicalPos)>,
    live: Option<bool>,
) -> Option<MarkSelection> {
    let ((anchor, caret), by_paragraphs) = ends.zip(live)?;
    Some(MarkSelection {
        ends: ordered(anchor.clone(), caret.clone()),
        by_paragraphs,
    })
}

/// One stay in the view.
struct Viewing {
    lens: Arc<ReviewLens>,
    /// The session as it is kept, and as it went in.
    stored: Session,
    shown: Session,
    /// An end of the stored selection stands in something the page does not
    /// show.
    displaced: bool,
}

/// One story, from the page to the stored document.
pub(crate) struct Way<'a> {
    lens: &'a ReviewLens,
    /// The stored story.
    story: StoryRef,
}

impl<'a> Way<'a> {
    pub(crate) fn new(lens: &'a ReviewLens, story: &StoryTarget) -> Self {
        Way {
            lens,
            story: story.part().unwrap_or_default(),
        }
    }

    /// The way of the story `shown` of the page.
    pub(crate) fn of_shown(lens: &'a ReviewLens, shown: &StoryRef) -> Self {
        Way {
            lens,
            story: lens.story_stored(shown),
        }
    }

    pub(crate) fn story(&self) -> &StoryRef {
        &self.story
    }

    pub(crate) fn pos(&self, pos: &BridgeLogicalPos, reach: Reach) -> BridgeLogicalPos {
        to_bridge_pos(
            self.lens
                .stored_pos(&self.story, &to_engine_pos(pos.clone()), reach),
        )
    }

    /// A paragraph, or the block a table is.
    pub(crate) fn path(&self, path: &BridgeBlockPath) -> BridgeBlockPath {
        let at = BridgeLogicalPos {
            path: path.clone(),
            offset: 0,
        };
        self.pos(&at, Reach::Caret).path
    }

    /// The ends of a range, or a caret as one.
    pub(crate) fn range(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> (BridgeLogicalPos, BridgeLogicalPos) {
        if start == end {
            let at = self.pos(start, Reach::Caret);
            return (at.clone(), at);
        }
        (self.pos(start, Reach::Start), self.pos(end, Reach::End))
    }

    /// A list level command the page decided on.
    pub(crate) fn level_command(&self, cmd: Command) -> Command {
        match cmd {
            Command::ShiftListIndent { at, delta } => Command::ShiftListIndent {
                at: at.map(|at| self.pos(&at, Reach::Caret)),
                delta,
            },
            Command::ChangeListLevel { range, delta } => Command::ChangeListLevel {
                range: range.map(|range| {
                    let (start, end) = self.range(&range.start, &range.end);
                    BridgeLogicalRange { start, end }
                }),
                delta,
            },
            other => other,
        }
    }

    /// The rows `first..=last` of the table at `table`.
    pub(crate) fn rows(&self, table: &mut BridgeBlockPath, first: &mut u32, last: &mut u32) {
        let path = bridge_to_engine_path(table.clone());
        let (path, rows) = self.lens.stored_rows(&self.story, &path, (*first, *last));
        *table = engine_to_bridge_path(path);
        (*first, *last) = rows;
    }
}

/// `story` as the target of the story `part`, `block` taking a block of the
/// body across.
fn moved_story(story: &StoryTarget, part: StoryRef, block: impl Fn(u32) -> u32) -> StoryTarget {
    let mut out = story.clone();
    match &mut out {
        StoryTarget::Body => {}
        StoryTarget::Header { section_block, .. }
        | StoryTarget::Footer { section_block, .. }
        | StoryTarget::Note { section_block, .. } => *section_block = block(*section_block),
        StoryTarget::TextBox {
            host,
            at,
            section_block,
            inner,
            band,
            ..
        } => {
            let mut hops = part.boxes.into_iter();
            if let Some(outer) = hops.next() {
                *section_block = match band {
                    Some(_) => block(*section_block),
                    None => lazy_nav::top_block_of(&outer.0).unwrap_or(0),
                };
                (*host, *at) = outer;
            }
            *inner = hops.next();
        }
    }
    out
}

/// The page `story` is anchored to.
fn page_of(story: &mut StoryTarget) -> Option<&mut u32> {
    match story {
        StoryTarget::Body => None,
        StoryTarget::Header { page, .. }
        | StoryTarget::Footer { page, .. }
        | StoryTarget::TextBox { page, .. }
        | StoryTarget::Note { page, .. } => Some(page),
    }
}

/// Where the block `block` of the stored body shows.
pub(crate) fn shown_block(lens: &ReviewLens, block: u32) -> u32 {
    let at = EnginePos {
        path: EngineBlockPath::top(block),
        offset: 0,
    };
    let to = lens.shown_pos(&StoryRef::default(), &at).pos;
    lazy_nav::top_block_of(&to.path).unwrap_or(0)
}

/// The block of the stored body whose mark ends the shown block `block`.
fn stored_block(lens: &ReviewLens, block: u32) -> u32 {
    let len = lens
        .shown()
        .blocks
        .get(block as usize)
        .and_then(engine::Block::as_paragraph)
        .map_or(0, |p| p.text.len() as u32);
    let at = EnginePos {
        path: EngineBlockPath::top(block),
        offset: len,
    };
    let from = lens.stored_pos(&StoryRef::default(), &at, Reach::Start);
    lazy_nav::top_block_of(&from.path).unwrap_or(block)
}

/// Where `pos` of the stored story `story` shows, and whether it does itself.
pub(crate) fn shown_place(
    lens: &ReviewLens,
    story: &StoryRef,
    pos: &BridgeLogicalPos,
) -> (BridgeLogicalPos, bool) {
    let to = lens.shown_pos(story, &to_engine_pos(pos.clone()));
    (to_bridge_pos(to.pos), to.exact)
}

impl Engine {
    /// Run `f` on the page. What it changed of the session is taken back,
    /// the rest of it stays as it was.
    pub(crate) fn in_view<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if !self.enter_view() {
            return f(self);
        }
        let out = f(self);
        self.leave_view(None);
        out
    }

    /// [`Self::in_view`] for what answers: the places in the event are taken
    /// back too.
    pub(crate) fn in_view_event(&mut self, f: impl FnOnce(&mut Self) -> Event) -> Event {
        if !self.enter_view() {
            return f(self);
        }
        let mut evt = f(self);
        self.leave_view(Some(&mut evt));
        evt
    }

    /// Run `f` on the stored document from inside a view: the one way a
    /// command that reads the page edits something after all (a composition
    /// a story switch commits, a header that is made when it is entered).
    /// Outside a view this is `f`.
    pub(crate) fn on_stored<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let viewing = self.review.viewing.is_some();
        if viewing {
            self.leave_view(None);
        }
        let out = f(self);
        if viewing {
            self.enter_view();
        }
        out
    }

    /// The document of the view over the stored one as it is now; `None`
    /// when the page shows the stored one itself.
    pub(crate) fn lens(&self) -> Option<Arc<ReviewLens>> {
        if let Some(viewing) = &self.review.viewing {
            return Some(viewing.lens.clone());
        }
        let key = self.lens_key()?;
        match &self.review.lens {
            Some((k, lens)) if *k == key => lens.clone(),
            before => {
                let lens = ReviewLens::new(self.undo.stored(), self.review.view)?;
                let before = before.as_ref().and_then(|(_, lens)| lens.as_ref());
                Some(Arc::new(match before {
                    Some(before) => lens.sharing(before),
                    None => lens,
                }))
            }
        }
    }

    pub(crate) fn state_key(&self) -> StateKey {
        (self.undo.current_step(), self.undo.stored_revision())
    }

    fn lens_key(&self) -> Option<LensKey> {
        let view = self.review.view;
        view.resolution()?;
        Some((self.state_key(), view))
    }

    /// How many pictures the body shows, and its text boxes
    /// ([`Self::picture_count`]).
    pub(crate) fn shown_image_count(&self) -> u32 {
        let lens = self.lens();
        let blocks = match &lens {
            Some(lens) => &lens.shown().blocks,
            None => &self.undo.current().blocks,
        };
        self.review.pictures.borrow_mut().sum(blocks)
    }

    /// Whether the document holds a tracked change.
    pub(crate) fn has_changes(&self) -> bool {
        let mut changes = self.review.changes.borrow_mut();
        changes.holds(self.undo.stored())
    }

    /// The lens, and the stored story that was open when the page was put up.
    pub(crate) fn way_in(&self) -> Option<(Arc<ReviewLens>, StoryRef)> {
        let viewing = self.review.viewing.as_ref()?;
        let story = viewing.stored.story.part().unwrap_or_default();
        Some((viewing.lens.clone(), story))
    }

    /// Whether the page shows another document than the stored one right now.
    pub(crate) fn viewing(&self) -> bool {
        self.review.viewing.is_some()
    }

    /// Moves whenever the page shows another text.
    pub(crate) fn page_revision(&self) -> u64 {
        self.mutation_seq + self.review.switches
    }

    /// `false`: there is nowhere to go, or we are there. Every `true` is
    /// followed by [`Self::leave_view`].
    pub(crate) fn enter_view(&mut self) -> bool {
        if self.review.viewing.is_some() {
            return false;
        }
        let lens = self.lens();
        self.review.lens = self.lens_key().map(|key| (key, lens.clone()));
        let Some(lens) = lens else { return false };
        /* A story no page shows cannot be worked in. */
        if let Some(part) = self.active_story.part()
            && !lens.has_page(&part)
        {
            self.exit_story_to_body();
        }
        let stored = self.session();
        let mark_live = self.live_mark().map(|m| m.by_paragraphs);
        let placed_live = self.live_placed_ends().is_some();
        /* What is laid out is kept under it, the bars of the view with it. */
        let tag = self.review.view as u8;
        self.undo.show(lens.shown().clone(), tag);

        let story = stored.story.part().unwrap_or_default();
        self.active_story = self.story_in(&lens, &stored.story);
        let (selection, displaced) = match &stored.selection {
            Some(sel) => {
                let (sel, displaced) = self.selection_in(&lens, &story, sel);
                (Some(sel), displaced)
            }
            None => (None, false),
        };
        self.selection = selection;
        let body = StoryRef::default();
        self.stashed_body_selection = stored
            .stash
            .as_ref()
            .map(|sel| self.selection_in(&lens, &body, sel).0);
        let ends = self.selection.as_ref().map(|s| (&s.anchor, &s.caret));
        self.mark_selection = mark_between(ends, mark_live);
        self.placed_ends = match (ends, &stored.placed) {
            (Some((anchor, caret)), Some(placed)) if placed_live => Some(PlacedEnds {
                shown: (anchor.clone(), caret.clone()),
                revision: self.undo.revision(),
                story: self.active_story.clone(),
                anchor: shown_place(&lens, &story, &placed.anchor).0,
                caret: shown_place(&lens, &story, &placed.caret).0,
            }),
            _ => None,
        };
        self.composition = stored
            .composition
            .as_ref()
            .and_then(|c| self.composition_in(&lens, c));
        /* Nothing done to the shown document is recorded in it. */
        self.tracking_changes = false;

        let shown = self.session();
        self.review.viewing = Some(Box::new(Viewing {
            lens,
            stored,
            shown,
            displaced,
        }));
        true
    }

    /// The end of [`Self::enter_view`]: the stored document is the document
    /// again. The session gets back what it kept, verbatim, and what the page
    /// changed of it as places of the stored document; `evt` likewise.
    pub(crate) fn leave_view(&mut self, evt: Option<&mut Event>) {
        self.end_view(evt, false);
    }

    /// `apply`'s last look at the page: a caret never rests where no line is
    /// (issue #857), nor beside something the page does not show, where what
    /// is typed would come out somewhere else.
    pub(crate) fn settle_selection(&mut self) {
        let viewing = self.enter_view();
        self.selection = self.settled_selection();
        if viewing {
            self.end_view(None, true);
        }
    }

    fn end_view(&mut self, evt: Option<&mut Event>, settle: bool) {
        let Some(viewing) = self.review.viewing.take() else {
            return;
        };
        let Viewing {
            lens,
            stored,
            shown,
            displaced,
        } = *viewing;
        let mark_live = self.live_mark().map(|m| m.by_paragraphs);
        let placed_live = self.live_placed_ends().is_some();
        let now = self.session();
        self.undo.hide();

        self.active_story = self.story_out(&lens, &stored.story, &shown.story, &now.story);
        let story = self.active_story.part().unwrap_or_default();
        let body = StoryRef::default();
        /* What the kept selection becomes once the page had its say. */
        let empty = |s: &SelectionState| s.anchor == s.caret;
        let settled = match (&stored.selection, &shown.selection) {
            (Some(kept), Some(went)) if displaced || (empty(went) && !empty(kept)) => Some(
                self.selection_out(&lens, &stored.story.part().unwrap_or_default(), went, false),
            ),
            (kept, _) => kept.clone(),
        };
        let same_place = |a: &Option<SelectionState>, b: &Option<SelectionState>| match (a, b) {
            (Some(a), Some(b)) => a.anchor == b.anchor && a.caret == b.caret,
            _ => false,
        };
        let unchanged = now.selection == shown.selection && now.story.part() == shown.story.part();
        let answered = if unchanged {
            settled.clone()
        } else if now.story == StoryTarget::Body && same_place(&now.selection, &shown.stash) {
            stored.stash.clone()
        } else {
            now.selection
                .as_ref()
                .map(|sel| self.selection_out(&lens, &story, sel, mark_live.is_some()))
        };
        self.selection = if unchanged && !settle {
            stored.selection.clone()
        } else {
            answered.clone()
        };
        self.stashed_body_selection = if now.stash == shown.stash {
            stored.stash
        } else if shown.story == StoryTarget::Body && same_place(&now.stash, &shown.selection) {
            stored.selection
        } else {
            now.stash
                .as_ref()
                .map(|sel| self.selection_out(&lens, &body, sel, false))
        };
        let ends = self.selection.as_ref().map(|s| (&s.anchor, &s.caret));
        self.mark_selection = if unchanged && now.mark == shown.mark {
            stored.mark
        } else {
            mark_between(ends, mark_live)
        };
        self.placed_ends = match (ends, &now.placed) {
            _ if unchanged && now.placed == shown.placed => stored.placed,
            (Some((anchor, caret)), Some(placed)) if placed_live => {
                let way = Way {
                    lens: &lens,
                    story: story.clone(),
                };
                Some(PlacedEnds {
                    shown: (anchor.clone(), caret.clone()),
                    revision: self.undo.revision(),
                    story: self.active_story.clone(),
                    anchor: way.pos(&placed.anchor, Reach::Caret),
                    caret: way.pos(&placed.caret, Reach::Caret),
                })
            }
            _ => None,
        };
        self.composition = stored.composition;
        self.tracking_changes = stored.tracking;
        if let Some(evt) = evt {
            self.event_out(&lens, &now, answered.as_ref(), evt);
        }
    }

    fn session(&self) -> Session {
        Session {
            selection: self.selection.clone(),
            stash: self.stashed_body_selection.clone(),
            story: self.active_story.clone(),
            mark: self.mark_selection.clone(),
            placed: self.placed_ends.clone(),
            composition: self.composition.clone(),
            tracking: self.tracking_changes,
        }
    }

    /// The flavour of the selection `anchor` / `caret` of the story `at` of
    /// the document in front, which was one of `was` on the other side: a
    /// picture that is there too stays selected as one (issue #1024).
    fn selection_kind_in(
        &self,
        at: &StoryRef,
        was: &SelectionKind,
        anchor: &BridgeLogicalPos,
        caret: &BridgeLogicalPos,
    ) -> SelectionKind {
        if anchor == caret {
            return SelectionKind::Linear;
        }
        if matches!(
            was,
            SelectionKind::Object { .. } | SelectionKind::Equation { .. }
        ) {
            return was.clone();
        }
        let doc = self.undo.current();
        if at.is_body() {
            return derive_selection_kind(doc, anchor, caret);
        }
        doc.story_tree(at).map_or(SelectionKind::Linear, |tree| {
            derive_selection_kind(&tree, anchor, caret)
        })
    }

    /// The selection `sel` of the stored story `at` on the page, and whether
    /// an end of it stood in something the page does not show.
    fn selection_in(
        &self,
        lens: &ReviewLens,
        at: &StoryRef,
        sel: &SelectionState,
    ) -> (SelectionState, bool) {
        let (mut anchor, a) = shown_place(lens, at, &sel.anchor);
        let (caret, c) = shown_place(lens, at, &sel.caret);
        let displaced = !(a && c);
        /* A rectangle that lost a corner is none. */
        if displaced && !matches!(sel.kind, SelectionKind::Linear) {
            anchor = caret.clone();
        }
        let shown = lens.story_shown(at).unwrap_or_default();
        let kind = self.selection_kind_in(&shown, &sel.kind, &anchor, &caret);
        let ideal_x = sel.ideal_x;
        let out = SelectionState {
            anchor,
            caret,
            ideal_x,
            kind,
        };
        (out, displaced)
    }

    /// The selection `sel` of the page in the stored story `at`. `to_mark`:
    /// it includes the mark it ends at.
    fn selection_out(
        &self,
        lens: &ReviewLens,
        at: &StoryRef,
        sel: &SelectionState,
        to_mark: bool,
    ) -> SelectionState {
        let way = Way {
            lens,
            story: at.clone(),
        };
        let (anchor, caret) = if matches!(sel.kind, SelectionKind::TableCells { .. }) {
            (
                way.pos(&sel.anchor, Reach::Caret),
                way.pos(&sel.caret, Reach::Caret),
            )
        } else {
            let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
            let backward = start != sel.anchor;
            let (from, mut to) = way.range(&start, &end);
            if to_mark && start != end {
                /* Up to the mark that shows: of a paragraph made of several,
                the last one's. */
                to = way.pos(&end, Reach::Start);
            }
            if backward { (to, from) } else { (from, to) }
        };
        SelectionState {
            kind: self.selection_kind_in(at, &sel.kind, &anchor, &caret),
            anchor,
            caret,
            ideal_x: sel.ideal_x,
        }
    }

    fn story_in(&self, lens: &ReviewLens, story: &StoryTarget) -> StoryTarget {
        match story.part().and_then(|part| lens.story_shown(&part)) {
            Some(part) => moved_story(story, part, |b| shown_block(lens, b)),
            None => story.clone(),
        }
    }

    /// The story `now` of the page. The one that went in comes back as it was
    /// kept, on the page the view found it on.
    fn story_out(
        &self,
        lens: &ReviewLens,
        stored: &StoryTarget,
        shown: &StoryTarget,
        now: &StoryTarget,
    ) -> StoryTarget {
        let mut now = now.clone();
        let mut back = shown.clone();
        if let (Some(page), Some(went)) = (page_of(&mut now).copied(), page_of(&mut back)) {
            *went = page;
        }
        if now == back {
            let mut kept = stored.clone();
            if let (Some(kept), Some(page)) = (page_of(&mut kept), page_of(&mut now)) {
                *kept = *page;
            }
            return kept;
        }
        match now.part() {
            Some(part) => moved_story(&now, lens.story_stored(&part), |b| stored_block(lens, b)),
            None => now,
        }
    }

    /// The live composition on the page. What it replaces is gone there, as
    /// it will be once it is committed.
    fn composition_in(&self, lens: &ReviewLens, c: &CompositionState) -> Option<CompositionState> {
        let story = c.origin.story.part().unwrap_or_default();
        lens.story_shown(&story)?;
        let (at, _) = shown_place(lens, &story, &c.at);
        let end = c.replaces.as_ref();
        let replaces = end.map(|end| ordered(at.clone(), shown_place(lens, &story, end).0).1);
        let selection = c.origin.selection.as_ref();
        Some(CompositionState {
            at,
            text: c.text.clone(),
            replaces,
            origin: CompositionOrigin {
                selection: selection.map(|sel| self.selection_in(lens, &story, sel).0),
                story: self.story_in(lens, &c.origin.story),
                pending: c.origin.pending.clone(),
            },
        })
    }

    /// What an edit has to decide by what the user sees: `decide` on the
    /// page, `out` takes the places in the answer to the stored document,
    /// where the edit is made.
    pub(crate) fn decide_on_page<T>(
        &mut self,
        decide: impl FnOnce(&Self) -> T,
        out: impl FnOnce(&Self, &Way, T) -> T,
    ) -> T {
        if !self.enter_view() {
            return decide(self);
        }
        let answer = decide(self);
        let lens = self.lens();
        self.leave_view(None);
        match lens {
            Some(lens) => out(self, &Way::new(&lens, &self.active_story), answer),
            None => answer,
        }
    }

    /// What a collapsed Backspace / Delete at the caret does
    /// ([`Self::collapsed_delete_plan`]): the character that goes is the one
    /// the user sees in front of (behind) the caret, however much deleted
    /// text stands between.
    pub(crate) fn planned_delete(&mut self, forward: bool, by_word: bool) -> CollapsedDelete {
        use CollapsedDelete as D;
        let plan = |e: &Self| {
            let Some(caret) = e.selection.as_ref().map(|s| s.caret.clone()) else {
                return D::Nothing;
            };
            let how = (e.field_code_view, e.struck_goes());
            let plan = e.with_selection_doc(|d| {
                Self::collapsed_delete_plan(d, caret.clone(), forward, by_word, how)
            });
            /* Issue #1132 — a caret in the result takes a letter of it. */
            match plan {
                D::SelectField(lo, hi) => match e.delete_target(caret, forward, by_word) {
                    Some(FieldDeleteStep::Delete(lo, hi)) => D::Range(lo, hi),
                    _ => D::SelectField(lo, hi),
                },
                plan => plan,
            }
        };
        self.decide_on_page(plan, |e, way, planned| {
            let range = |lo: BridgeLogicalPos, hi: BridgeLogicalPos| way.range(&lo, &hi);
            let paragraph = |path: EngineBlockPath| {
                bridge_to_engine_path(way.path(&engine_to_bridge_path(path)))
            };
            match planned {
                D::Nothing => D::Nothing,
                D::Range(lo, hi) => {
                    let (lo, hi) = range(lo, hi);
                    D::Range(lo, hi)
                }
                D::SelectField(lo, hi) => {
                    let (lo, hi) = range(lo, hi);
                    D::SelectField(lo, hi)
                }
                D::RemoveAboveTable(path) => D::RemoveAboveTable(paragraph(path)),
                D::EnterNextTable(to) => D::EnterNextTable(way.pos(&to, Reach::Caret)),
                D::Outdent(path) => D::Outdent(paragraph(path)),
                /* The letter's site is read where the letter is taken from. */
                D::PutLetterBack(_) => e
                    .selection
                    .as_ref()
                    .map(|s| to_engine_pos(s.caret.clone()))
                    .and_then(|at| e.with_selection_doc(|d| d.drop_cap_joined_at(&at, forward)))
                    .map_or(D::Nothing, |site| D::PutLetterBack(Box::new(site))),
            }
        })
    }

    /// The step of a collapsed Backspace / Delete, before and after it is
    /// widened over a field ([`Self::delete_target`]): what the protection
    /// gate judges must be what [`Self::planned_delete`] then does.
    #[allow(clippy::type_complexity)]
    pub(crate) fn planned_step(
        &mut self,
        forward: bool,
        by_word: bool,
    ) -> (
        Option<(BridgeLogicalPos, BridgeLogicalPos)>,
        Option<FieldDeleteStep>,
    ) {
        use FieldDeleteStep as S;
        self.decide_on_page(
            |e| match e.selection.as_ref().map(|s| s.caret.clone()) {
                Some(caret) => (
                    e.delete_target_raw(caret.clone(), forward, by_word),
                    e.delete_target(caret, forward, by_word),
                ),
                None => (None, None),
            },
            |_, way, (raw, step)| {
                let range = |(lo, hi): (BridgeLogicalPos, BridgeLogicalPos)| way.range(&lo, &hi);
                let step = step.map(|step| match step {
                    S::Delete(lo, hi) => {
                        let (lo, hi) = range((lo, hi));
                        S::Delete(lo, hi)
                    }
                    S::Select(lo, hi) => {
                        let (lo, hi) = range((lo, hi));
                        S::Select(lo, hi)
                    }
                });
                (raw.map(range), step)
            },
        )
    }

    /// The stored place of a row that goes behind row `at - 1`, the last one
    /// the page shows of the table at `table`. In the view.
    pub(crate) fn stored_row_behind(
        &self,
        table: &BridgeBlockPath,
        at: usize,
    ) -> (BridgeBlockPath, usize) {
        let Some(lens) = self.lens().filter(|_| self.viewing()) else {
            return (table.clone(), at);
        };
        let shown = self.active_story.part().unwrap_or_default();
        let mut table = table.clone();
        let mut first = u32::try_from(at.saturating_sub(1)).unwrap_or(u32::MAX);
        let mut last = first;
        Way::of_shown(&lens, &shown).rows(&mut table, &mut first, &mut last);
        (table, last as usize + 1)
    }

    /// The stored section the shown block `block` (the last one of its shown
    /// section) ends, by its first block. In the view.
    pub(crate) fn stored_section_block(&self, block: u32) -> u32 {
        match self.lens().filter(|_| self.viewing()) {
            Some(lens) => stored_block(&lens, block),
            None => block,
        }
    }

    /// A paragraph-level command over `start..=end` of the story being edited
    /// (with `mark`: the mark behind it too) reaches whole paragraphs, and so
    /// whole paragraphs of the PAGE, and those it holds there (issue #901): one
    /// that is made of several (their marks are deleted) takes it in all of
    /// them, or it would come out differently than it looks now. `None`: the
    /// page shows the stored document.
    pub(crate) fn whole_on_page(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        mark: bool,
    ) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let lens = self.lens().filter(|_| !self.viewing())?;
        let way = Way::new(&lens, &self.active_story);
        let story = lens.story_shown(way.story()).unwrap_or_default();
        let page = match story.is_body() {
            true => DocumentTree::clone(lens.shown()),
            false => lens.shown().story_tree(&story)?,
        };
        let shown = |pos| shown_place(&lens, way.story(), pos).0;
        let mut first = shown(start);
        let mut last = held_end(&page, &first, shown(end), mark);
        let len = page.paragraph_at_path(&bridge_to_engine_path(last.path.clone()));
        last.offset = len.map_or(0, |p| p.text.len() as u32);
        first.offset = 0;
        Some((way.pos(&first, Reach::End), way.pos(&last, Reach::Start)))
    }

    /// How text put in at `at` of the stored `doc` looks where the page shows
    /// nothing of what is struck there: it goes on the text beside it on the
    /// page. `None`: as it looks in the stored document.
    pub(crate) fn typing_look_on_page(
        &self,
        doc: &DocumentTree,
        at: &EnginePos,
    ) -> Option<engine::SpanStyle> {
        let accepted = self.review.view.resolution() == Some(true);
        accepted.then(|| doc.typing_style_when_accepted(at))?
    }

    /// The page shows changes the way `view` does from here on.
    pub(crate) fn switch_view(&mut self, view: ReviewView) {
        self.review.view = view;
        self.review.switches += 1;
        /* Text that no page showed until now may want a face. */
        self.expect_far_glyphs();
    }

    /// Issue #910 — the same document, and other text of it on the page.
    pub(crate) fn page_shows_other_text(&mut self) {
        self.review.lens = None;
        self.review.switches += 1;
        self.expect_far_glyphs();
    }

    /// Another document, or a restored one: `view`, and nothing at hand.
    pub(crate) fn reset_view(&mut self, view: ReviewView) {
        self.review = ReviewPage {
            view,
            switches: self.review.switches + 1,
            ..ReviewPage::default()
        };
    }

    /// `Command::SetMarkupView`.
    pub(crate) fn do_set_markup_view(&mut self, view: bridge::MarkupView) -> Event {
        let view = view_from_wire(view);
        if self.review.view == view {
            return self.selection_changed();
        }
        self.switch_view(view);
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.announce(
            AnnouncementPriority::Polite,
            match view {
                ReviewView::AllMarkup => "All markup shown",
                ReviewView::SimpleMarkup => "Simple markup shown",
                ReviewView::NoMarkup => "No markup shown",
                ReviewView::Original => "Original shown",
            },
        );
        self.selection_changed()
    }

    /// The story being edited, on a page that shows it. Where that is, a view
    /// may have changed, and an edit that opened the story only knew the
    /// stored document's pages. Nothing to do outside a view.
    pub(crate) fn settle_story_page(&mut self) {
        if !self.viewing() {
            return;
        }
        let _display = self.display_scope();
        let target_y = Some(self.lazy_layout.min_target_y * self.scale());
        if self
            .ensure_layout_snapshot(self.scale(), false, target_y)
            .is_err()
        {
            return;
        }
        let found = {
            let snap = self.layout_snapshot.borrow();
            let Some(snap) = snap.as_ref() else { return };
            let band = self.active_story.band();
            let shows = |n: &usize| {
                let (page, paths) = (&snap.pages[*n], &snap.page_paths[*n]);
                let note = |b: &layout::NoteBand, of: engine::NoteKind, no: i32| {
                    let mut entries = b.entries.iter();
                    entries.any(|e| e.kind == of && i32::try_from(e.id) == Ok(no))
                };
                if let Some(band) = &band {
                    return band.part.is_on(page);
                }
                match &self.active_story {
                    StoryTarget::Body | StoryTarget::Header { .. } | StoryTarget::Footer { .. } => {
                        true
                    }
                    StoryTarget::Note { kind, id, .. } => {
                        note(&page.footnotes, *kind, *id) || note(&page.endnotes, *kind, *id)
                    }
                    StoryTarget::TextBox { host, at, .. } => page.floats.iter().any(|f| {
                        f.text_box.is_some()
                            && f.at == *at
                            && float_host_path(paths, f).as_ref() == Some(host)
                    }),
                }
            };
            let mut at = self.active_story.clone();
            let from = page_of(&mut at).map_or(0, |p| *p as usize);
            let pages = 0..snap.pages.len().min(snap.page_paths.len());
            pages.filter(shows).min_by_key(|n| n.abs_diff(from))
        };
        if let (Some(found), Some(page)) = (found, page_of(&mut self.active_story)) {
            *page = found as u32;
        }
    }
}

pub(crate) fn view_from_wire(view: bridge::MarkupView) -> ReviewView {
    use bridge::MarkupView as W;
    match view {
        W::AllMarkup => ReviewView::AllMarkup,
        W::SimpleMarkup => ReviewView::SimpleMarkup,
        W::NoMarkup => ReviewView::NoMarkup,
        W::Original => ReviewView::Original,
    }
}

pub(crate) fn view_to_wire(view: ReviewView) -> bridge::MarkupView {
    use bridge::MarkupView as W;
    match view {
        ReviewView::AllMarkup => W::AllMarkup,
        ReviewView::SimpleMarkup => W::SimpleMarkup,
        ReviewView::NoMarkup => W::NoMarkup,
        ReviewView::Original => W::Original,
    }
}

#[cfg(test)]
#[path = "review_view_tests.rs"]
mod tests;
