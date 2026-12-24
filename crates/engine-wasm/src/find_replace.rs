//! Issue #845 — find and replace, the engine side of the search pane.
//!
//! What a match is and what a replacement does to a paragraph is the engine
//! crate's (`engine::find`, `engine::replace`). This module answers the six
//! commands over the live document:
//!
//! - the results ([`Engine::find_results`]) are one search of the immutable
//!   tree, kept until the document, the field view or the query moves: the
//!   list, "next" and the replacements of one keystroke read the same one;
//! - the CURRENT match is not stored: it is the one the live selection
//!   covers, so a click, an edit or an Undo can never leave it stale;
//! - the highlights search only the paragraphs on the pages asked for (a
//!   match never leaves its paragraph), so they cost the same on page 1 of
//!   1 and of 500;
//! - going to a match grows the lazy layout through the ONE routine
//!   (`lazy_nav.rs`) and enters the story it is in through the entries a
//!   click uses.

use super::*;
use bridge::{FindPageHighlights, FindRow, MatchTarget, ReplaceReport};
use engine::content_control::{ControlGuard, ControlRefusal};
use engine::find::{
    FindPosition, FindResults, FindView, Finder, FoundMatch, Reader, SeenParagraph,
};
use engine::replace::{Replaced, Replacement, follow_case, within_a_paragraph};
use engine::{StoryRef, StoryRoot};
use std::borrow::Cow;
use std::rc::Rc;

/// The last search (module docs), with everything it depends on.
pub(crate) struct FindMemo {
    query: engine::find::FindQuery,
    field_codes: bool,
    env: engine::FieldEnv,
    revision: u64,
    mutation_seq: u64,
    /// Issue #910 — the screen showed hidden text: no revision says so.
    hidden_shown: bool,
    results: Rc<FindResults>,
}

/// What a search box takes from the selection, in characters.
const LONGEST_SEED: usize = 255;
/// Rows of one `FindResults`.
const MOST_ROWS: u32 = 500;
/// Pages of one `FindHighlights`.
const MOST_PAGES: u32 = 50;

fn engine_query(q: bridge::FindQuery) -> engine::find::FindQuery {
    let bridge::FindQuery {
        text,
        match_case,
        whole_words,
        match_harakat,
        same_letters,
    } = q;
    engine::find::FindQuery {
        text,
        match_case,
        whole_words,
        match_harakat,
        same_letters,
    }
}

/// Whether the caret can be put into the story `at`: every one but a text
/// box the layout gives no frame of its own to enter (`text_box_at_point`) —
/// one in a note, or in a table inside a table.
pub(crate) fn can_enter(at: &StoryRef) -> bool {
    let framed = |host: &EngineBlockPath| {
        use EnginePathStep::{Block, Cell};
        matches!(
            host.steps.as_slice(),
            [Block(_)] | [Block(_), Cell { .. }, Block(_)]
        )
    };
    at.boxes.is_empty()
        || (!matches!(at.root, StoryRoot::Note(..))
            && at.boxes.len() <= MAX_TEXT_BOX_LAYOUT_DEPTH as usize
            && at.boxes.iter().all(|(host, _)| framed(host)))
}

pub(crate) fn story_area(at: &StoryRef) -> Option<bridge::HeaderFooterArea> {
    use bridge::HeaderFooterArea as A;
    if !at.boxes.is_empty() {
        return Some(A::TextBox);
    }
    match &at.root {
        StoryRoot::Body => None,
        StoryRoot::Header(_) => Some(A::Header),
        StoryRoot::Footer(_) => Some(A::Footer),
        StoryRoot::Note(engine::NoteKind::Footnote, _) => Some(A::Footnote),
        StoryRoot::Note(engine::NoteKind::Endnote, _) => Some(A::Endnote),
    }
}

/// A story entered as a click enters it, once a page shows it.
pub(crate) enum StoryEntry {
    Body,
    Band {
        header: bool,
        rid: String,
        page: u32,
        block: u32,
        role: engine::HeaderFooterRole,
    },
    Note {
        anchor: engine::NoteAnchor,
        page: u32,
        block: u32,
    },
    TextBox(StoryTarget),
}

/// Issue #862 — the controls that can refuse an edit, of the story read last.
#[derive(Default)]
struct ControlsAround(Option<(StoryRef, Option<ControlGuard>)>);

impl ControlsAround {
    /// Why the control around match `m` does not let it be replaced: locked
    /// content, or a kind nothing is typed into.
    fn refuse(
        &mut self,
        doc: &DocumentTree,
        (story, path, m): (&StoryRef, &EngineBlockPath, FoundMatch),
        inserts: bool,
    ) -> Option<ControlRefusal> {
        if self.0.as_ref().is_none_or(|(read, _)| read != story) {
            let guard = if story.is_body() {
                doc.control_guard()
            } else {
                doc.story_tree(story).and_then(|t| t.control_guard())
            };
            self.0 = Some((story.clone(), guard));
        }
        let at = |offset| EnginePos {
            path: path.clone(),
            offset,
        };
        let guard = self.0.as_ref()?.1.as_ref()?;
        guard.refusal(&at(m.start), &at(m.end), inserts)
    }
}

fn with_replaced(mut reply: Event, report: ReplaceReport) -> Event {
    if let Event::SelectionChanged { replaced, .. } = &mut reply {
        *replaced = Some(report);
    }
    reply
}

fn top_block(path: &EngineBlockPath) -> u32 {
    match path.steps.first() {
        Some(EnginePathStep::Block(i)) => *i,
        _ => 0,
    }
}

impl Engine {
    fn find_view(&self) -> FindView {
        FindView {
            field_codes: self.field_code_view,
            env: self.field_env(),
        }
    }

    fn find_results(&self, query: &engine::find::FindQuery) -> Rc<FindResults> {
        let view = self.find_view();
        if let Some(m) = self.find_memo.borrow().as_ref()
            && m.query == *query
            && m.field_codes == view.field_codes
            && m.env == view.env
            && m.revision == self.undo.revision()
            && m.mutation_seq == self.mutation_seq
            && m.hidden_shown == self.undo.stored().hidden_shown
        {
            return m.results.clone();
        }
        let results = Rc::new(self.undo.current().find_all(query, &view));
        *self.find_memo.borrow_mut() = (!query.text.is_empty()).then(|| FindMemo {
            query: query.clone(),
            field_codes: view.field_codes,
            env: view.env,
            revision: self.undo.revision(),
            mutation_seq: self.mutation_seq,
            hidden_shown: self.undo.stored().hidden_shown,
            results: results.clone(),
        });
        results
    }

    pub(crate) fn live_story(&self) -> StoryRef {
        self.active_story.part().unwrap_or_else(StoryRef::body)
    }

    /// The live selection in the document's terms, start before end.
    fn find_origin(&self) -> Option<(FindPosition, FindPosition)> {
        let sel = self.selection.as_ref()?;
        let story = self.live_story();
        let place = |p: BridgeLogicalPos| FindPosition {
            story: story.clone(),
            path: bridge_to_engine_path(p.path),
            offset: p.offset,
        };
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        Some((place(start), place(end)))
    }

    /// The match the selection covers: exactly, or grown over the field the
    /// match reaches into (issue #77: a selection never cuts a field). Read
    /// off the selection alone: `ReplaceMatch` is journalled as sent, and a
    /// replay knows nothing else of what the user went to.
    fn current_match(&self, results: &FindResults) -> Option<usize> {
        if self.selection.as_ref()?.kind != SelectionKind::Linear {
            return None;
        }
        let (start, end) = self.find_origin()?;
        if start.path != end.path || start.offset >= end.offset {
            return None;
        }
        let path = engine_to_bridge_path(start.path.clone());
        (results.first_from(&start)..results.matches.len())
            .map_while(|i| {
                let (story, p, m) = results.place(i)?;
                (*story == start.story && *p == start.path && m.end <= end.offset).then_some((i, m))
            })
            .find(|(_, m)| {
                let (a, b) = self.match_selection(&path, *m);
                (a.offset, b.offset) == (start.offset, end.offset)
            })
            .map(|(i, _)| i)
    }

    /// The selection of match `m` in the active story's paragraph `path`.
    fn match_selection(
        &self,
        path: &BridgeBlockPath,
        m: FoundMatch,
    ) -> (BridgeLogicalPos, BridgeLogicalPos) {
        let at = |offset| BridgeLogicalPos {
            path: path.clone(),
            offset,
        };
        self.widen_selection_over_fields(at(m.start), at(m.end), None)
    }

    /// `Command::GetFindSeed`.
    pub(crate) fn do_get_find_seed(&self) -> Event {
        let seed = || {
            let sel = self.selection.as_ref()?;
            let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
            let long = end.offset.saturating_sub(start.offset) as usize > 4 * LONGEST_SEED;
            if sel.kind != SelectionKind::Linear || start.path != end.path || long {
                return None;
            }
            let doc = self.undo.current();
            Reader::new(doc)
                .paragraph(&self.live_story(), &bridge_to_engine_path(start.path))?
                .seed(doc, start.offset, end.offset, &self.find_view())
                .filter(|t| t.chars().count() <= LONGEST_SEED)
        };
        Event::FindSeed { text: seed() }
    }

    /// `Command::Find`.
    pub(crate) fn do_find(&self, query: bridge::FindQuery, first_row: u32, rows: u32) -> Event {
        let results = self.find_results(&engine_query(query));
        let count = results.matches.len() as u32;
        let first_row = first_row.min(count);
        let last_row = first_row.saturating_add(rows.min(MOST_ROWS)).min(count);
        let doc = self.undo.current();
        let reader = Reader::new(doc);
        let styles = doc.style_cascade();
        let base = self.layout_base_direction();
        let mut at_hand: Option<(u32, SeenParagraph<'_>)> = None;
        let mut out = Vec::with_capacity((last_row - first_row) as usize);
        for i in first_row..last_row {
            let Some((story, path, m)) = results.place(i as usize) else {
                break;
            };
            if at_hand.as_ref().is_none_or(|(k, _)| *k != m.paragraph) {
                at_hand = reader.paragraph(story, path).map(|p| (m.paragraph, p));
            }
            let Some((_, p)) = &at_hand else {
                break;
            };
            let context = p.context(m.start, m.end);
            out.push(FindRow {
                before: context.before,
                found: context.found,
                after: context.after,
                direction: match paragraph_base_direction(p.paragraph, &styles, base) {
                    ShapingDirection::Rtl => Direction::Rtl,
                    ShapingDirection::Ltr => Direction::Ltr,
                },
                area: story_area(story),
                reachable: can_enter(story),
            });
        }
        Event::FindResults {
            count,
            current: self.current_match(&results).map(|i| i as u32),
            first_row,
            rows: out,
            document_revision: self.mutation_seq,
        }
    }

    /* ---- going to a match ---- */

    /// The matches `to` can mean, the wanted one first.
    fn match_order(
        &self,
        results: &FindResults,
        to: MatchTarget,
    ) -> Box<dyn Iterator<Item = usize>> {
        let n = results.matches.len();
        let from = |pos: Option<FindPosition>| pos.map_or(0, |p| results.first_from(&p));
        let origin = self.find_origin();
        match to {
            MatchTarget::FromSelection => {
                let i = from(origin.map(|(start, _)| start));
                Box::new((i..n).chain(0..i))
            }
            MatchTarget::Next => {
                let i = from(origin.map(|(_, end)| end));
                Box::new((i..n).chain(0..i))
            }
            MatchTarget::Previous => {
                let i = from(origin.map(|(start, _)| start));
                Box::new((0..i).rev().chain((i..n).rev()))
            }
            MatchTarget::Index { index } => {
                let i = index as usize;
                Box::new(i.min(n)..(i + 1).min(n))
            }
        }
    }

    /// `Command::GoToMatch`.
    pub(crate) fn do_go_to_match(&mut self, query: bridge::FindQuery, to: MatchTarget) -> Event {
        let query = engine_query(query);
        let mut results = self.find_results(&query);
        if matches!(to, MatchTarget::Index { .. })
            && self
                .match_order(&results, to)
                .next()
                .and_then(|i| results.place(i))
                .is_some_and(|(story, ..)| !can_enter(story))
        {
            return Event::error_kind(
                bridge::ErrorKind::UnsupportedHere,
                "GoToMatch: the caret cannot be put into this text box yet",
            );
        }
        let start_target = self.lazy_layout.min_target_y;
        /* Stories no page turned out to show. */
        let mut unseen: Vec<StoryRef> = Vec::new();
        let mut flushed = false;
        let mut switched = false;
        loop {
            let next = self.match_order(&results, to).find_map(|i| {
                let (story, path, m) = results.place(i)?;
                (can_enter(story) && !unseen.contains(story))
                    .then(|| (story.clone(), path.clone(), m))
            });
            let Some((story, path, m)) = next else {
                break;
            };
            let entry = if self.live_story() == story {
                None
            } else {
                match self.story_entry(&story) {
                    Ok(Some(entry)) => Some(entry),
                    Ok(None) => {
                        unseen.push(story);
                        continue;
                    }
                    Err(e) => return *e,
                }
            };
            if story.is_body()
                && let Err(e) =
                    self.lazy_nav_reach_shown(|s| lazy_nav::last_page_of_block(s, top_block(&path)))
            {
                return *e;
            }
            if entry.is_some() && self.composition.is_some() && !flushed {
                /* Issue #728 — the composition commits in the story it is
                in; the text it adds can move the match. */
                self.flush_composition_for_story_switch();
                flushed = true;
                results = self.find_results(&query);
                continue;
            }
            if let Some(entry) = entry {
                self.enter_story(entry);
                switched = true;
            }
            let (anchor, caret) = self.match_selection(&engine_to_bridge_path(path), m);
            self.pending_format = None;
            self.caret_affinity = CaretAffinity::default();
            self.store_selection(anchor, caret, None);
            break;
        }
        if (switched || self.lazy_layout.min_target_y != start_target)
            && let Err(e) = self.maybe_repaint_result()
        {
            return *e;
        }
        self.selection_changed()
    }

    /// How to enter `story`, the layout grown until a page shows it; `None`
    /// when none does (an even page's header in a one-page document).
    pub(crate) fn story_entry(
        &mut self,
        story: &StoryRef,
    ) -> Result<Option<StoryEntry>, Box<Event>> {
        if let Some((host, at)) = story.boxes.first() {
            let boxed = |page, section_block, band| {
                StoryEntry::TextBox(StoryTarget::TextBox {
                    host: host.clone(),
                    at: *at,
                    page,
                    section_block,
                    inner: story.boxes.get(1).cloned(),
                    band,
                })
            };
            if story.root != StoryRoot::Body {
                let part = StoryRef::of(story.root.clone());
                let Some(StoryEntry::Band {
                    header,
                    rid,
                    page,
                    block,
                    role,
                }) = self.story_entry(&part)?
                else {
                    return Ok(None);
                };
                let band = band_boxes::BandPart { header, rid, role };
                return Ok(Some(boxed(page, block, Some(band))));
            }
            let page = self.lazy_nav_reach_shown(|s| {
                s.pages.iter().zip(&s.page_paths).position(|(page, paths)| {
                    page.floats.iter().any(|f| {
                        f.text_box.is_some()
                            && f.at == *at
                            && float_host_path(paths, f).as_ref() == Some(host)
                    })
                })
            })?;
            return Ok(page.map(|page| boxed(page as u32, top_block(host), None)));
        }
        let (header, rid) = match &story.root {
            StoryRoot::Body => return Ok(Some(StoryEntry::Body)),
            StoryRoot::Header(rid) => (true, rid),
            StoryRoot::Footer(rid) => (false, rid),
            StoryRoot::Note(kind, id) => {
                let anchor = engine::NoteAnchor {
                    kind: *kind,
                    id: u32::try_from(*id).unwrap_or_default(),
                };
                let page = self.lazy_nav_reach_shown(|s| {
                    s.pages.iter().rposition(|p| {
                        p.footnotes
                            .entries
                            .iter()
                            .chain(&p.endnotes.entries)
                            .any(|e| e.kind == anchor.kind && e.id == anchor.id)
                    })
                })?;
                return Ok(page.map(|page| StoryEntry::Note {
                    anchor,
                    page: page as u32,
                    block: self.note_reference_block(anchor),
                }));
            }
        };
        /* The part is shown on many pages: the one the caret is on, else the
        next below it, else the last above. */
        let here = self.selection_page_hint();
        let page = self.lazy_nav_reach_shown(|s| {
            let shows = |k: &usize| {
                let page = &s.pages[*k];
                let band = if header { &page.header } else { &page.footer };
                band.as_ref().and_then(|b| b.source_rid.as_deref()) == Some(rid)
            };
            let n = s.pages.len();
            let here = here.min(n);
            (here..n)
                .find(shows)
                .or_else(|| (0..here).rev().find(shows))
        })?;
        let page = page.or_else(|| self.page_of_empty_band(header, rid));
        Ok(page.map(|page| {
            let page = page as u32;
            StoryEntry::Band {
                header,
                rid: rid.clone(),
                page,
                block: self.page_section_block(page),
                role: self.page_hf_role(page),
            }
        }))
    }

    /// The first page whose header (or footer) is the part `rid`, for a part
    /// with nothing in it: it paints no band to find it by. A bookmark can be
    /// there (issue #866), a match never is.
    fn page_of_empty_band(&self, header: bool, rid: &str) -> Option<usize> {
        let pages = {
            let snap = self.layout_snapshot.borrow();
            snap.as_ref().map_or(0, |s| s.pages.len())
        };
        (0..pages).find(|page| {
            let page = *page as u32;
            let section = self.section_index_of_block(self.page_section_block(page));
            self.resolved_hf_rid(section, header, self.page_hf_role(page))
                .is_some_and(|(shown, _)| shown == rid)
        })
    }

    /// The page the user is working on: the active story's, else the first
    /// one showing the caret's block.
    fn selection_page_hint(&self) -> usize {
        match &self.active_story {
            StoryTarget::Header { page, .. }
            | StoryTarget::Footer { page, .. }
            | StoryTarget::Note { page, .. }
            | StoryTarget::TextBox { page, .. } => *page as usize,
            StoryTarget::Body => {
                let snap = self.layout_snapshot.borrow();
                let block = self
                    .selection
                    .as_ref()
                    .map(|s| top_block(&bridge_to_engine_path(s.caret.path.clone())));
                snap.as_ref()
                    .zip(block)
                    .and_then(|(s, block)| {
                        s.page_paths
                            .iter()
                            .position(|paths| paths.iter().any(|p| top_block(p) == block))
                    })
                    .unwrap_or(0)
            }
        }
    }

    pub(crate) fn enter_story(&mut self, entry: StoryEntry) {
        match entry {
            StoryEntry::Body => {
                self.exit_story_to_body();
                self.announce(AnnouncementPriority::Polite, "Returned to document body");
            }
            StoryEntry::Band {
                header,
                rid,
                page,
                block,
                role,
            } => self.enter_band_story(header, rid, page, block, role),
            StoryEntry::Note {
                anchor,
                page,
                block,
            } => self.enter_note_story(anchor, page, block),
            StoryEntry::TextBox(story) => self.enter_box(story),
        }
    }

    /* ---- replacing ---- */

    /// Whether `forms` protection lets the user type over match `m`: only
    /// the body holds form content.
    fn is_form_content(
        &self,
        story: &StoryRef,
        path: &EngineBlockPath,
        m: FoundMatch,
        inserts: bool,
    ) -> bool {
        let at = |offset| EnginePos {
            path: path.clone(),
            offset,
        };
        story.is_body()
            && self
                .undo
                .current()
                .form_region_for_edit(&at(m.start), &at(m.end), engine::FormEdit::Text { inserts })
                .is_some()
    }

    /// The protection gate's question for `ReplaceMatch` in a protected
    /// form: `true` too when there is nothing to replace.
    pub(crate) fn current_match_is_form_content(
        &self,
        query: &bridge::FindQuery,
        replacement: &str,
    ) -> bool {
        let results = self.find_results(&engine_query(query.clone()));
        self.current_match(&results)
            .and_then(|i| results.place(i))
            .is_none_or(|(story, path, m)| {
                self.is_form_content(story, path, m, !replacement.is_empty())
            })
    }

    /// `Command::ReplaceMatch`.
    pub(crate) fn do_replace_match(
        &mut self,
        query: bridge::FindQuery,
        replacement: String,
    ) -> Event {
        let query = engine_query(query);
        let results = self.find_results(&query);
        let mut refused = None;
        let current = self.current_match(&results).and_then(|i| {
            let (story, path, m) = results.place(i)?;
            let doc = self.undo.current();
            let found = Reader::new(doc)
                .paragraph(story, path)?
                .text(m.start, m.end);
            let text = replacement_for(&query, &found, &within_a_paragraph(&replacement));
            let same = text == found;
            if !same {
                let place = (story, path, m);
                refused = ControlsAround::default().refuse(doc, place, !text.is_empty());
            }
            let caret = BridgeLogicalPos {
                path: engine_to_bridge_path(path.clone()),
                offset: if same {
                    m.end
                } else {
                    m.start + text.len() as u32
                },
            };
            let edit = Replacement {
                index: i,
                text,
                direction: None,
            };
            Some(((!same).then_some(edit), caret))
        });
        if let Some(why) = refused {
            return self.refuse_control_edit("ReplaceMatch", None, why);
        }
        let Some((edit, caret)) = current else {
            return with_replaced(self.selection_changed(), ReplaceReport::default());
        };
        let report = ReplaceReport {
            replaced: 1,
            skipped: 0,
        };
        let Some(edit) = edit else {
            /* The same text again is no edit: nothing to save, nothing to
            undo. The caret goes on, for the next match. */
            self.put_selection(caret.clone(), caret);
            return with_replaced(self.selection_changed(), report);
        };
        let replaced = self.replaced_document(&results, vec![edit]);
        self.commit_replaced(&results, replaced, Some(caret), report)
    }

    /// `Command::ReplaceAllMatches`.
    pub(crate) fn do_replace_all_matches(
        &mut self,
        query: bridge::FindQuery,
        replacement: String,
    ) -> Event {
        let query = engine_query(query);
        let results = self.find_results(&query);
        let forms = self.protection_mode() == Some(engine::ProtectionEdit::Forms);
        let text = within_a_paragraph(&replacement);
        let mut report = ReplaceReport::default();
        let mut edits: Vec<Replacement> = Vec::new();
        let mut controls = ControlsAround::default();
        let doc = self.undo.current();
        let reader = Reader::new(doc);
        let mut at_hand: Option<(u32, SeenParagraph<'_>)> = None;
        for i in 0..results.matches.len() {
            let Some((story, path, m)) = results.place(i) else {
                break;
            };
            if forms && !self.is_form_content(story, path, m, !text.is_empty()) {
                report.skipped += 1;
                continue;
            }
            if controls
                .refuse(doc, (story, path, m), !text.is_empty())
                .is_some()
            {
                report.skipped += 1;
                continue;
            }
            report.replaced += 1;
            if at_hand.as_ref().is_none_or(|(k, _)| *k != m.paragraph) {
                at_hand = reader.paragraph(story, path).map(|p| (m.paragraph, p));
            }
            let Some((_, p)) = &at_hand else {
                continue;
            };
            let found = p.text(m.start, m.end);
            let text = replacement_for(&query, &found, &text);
            if text != found {
                edits.push(Replacement {
                    index: i,
                    text,
                    direction: None,
                });
            }
        }
        if edits.is_empty() {
            return with_replaced(self.selection_changed(), report);
        }
        let replaced = self.replaced_document(&results, edits);
        self.commit_replaced(&results, replaced, None, report)
    }

    /// The document with `edits` made: recorded while review mode is on.
    /// Issue #731 — a paragraph left with nothing but the new text takes its
    /// direction from it, as when the text is typed there.
    fn replaced_document(&self, results: &FindResults, mut edits: Vec<Replacement>) -> Replaced {
        let doc = self.undo.current();
        if self.tracking_changes {
            let date = self.current_review_date();
            return doc.replace_matches(results, &edits, self.review_stamp(Some(&date)));
        }
        let brings_rtl =
            |e: &Replacement| first_strong_direction(&e.text) == Some(ShapingDirection::Rtl);
        if edits.iter().any(brings_rtl) {
            let paragraph = |e: &Replacement| results.matches.get(e.index).map(|m| m.paragraph);
            for group in edits.chunk_by_mut(|a, b| paragraph(a) == paragraph(b)) {
                group[0].direction = direction_by(doc, results, group);
            }
        }
        doc.replace_matches(results, &edits, None)
    }

    /// Select `[anchor, caret]`; the same place twice puts the caret there.
    fn put_selection(&mut self, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
        let clamp = |at| self.with_selection_doc(|d| clamp_pos(d, at));
        let (anchor, caret) = (clamp(anchor), clamp(caret));
        self.caret_affinity = CaretAffinity::default();
        self.pending_format = None;
        self.selection = Some(SelectionState {
            anchor,
            caret,
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
    }

    /// Store a replacement as ONE undo step. `caret`: where the caret goes;
    /// `None` leaves it at the start of the selection, wherever that text
    /// went.
    fn commit_replaced(
        &mut self,
        results: &FindResults,
        replaced: Replaced,
        caret: Option<BridgeLogicalPos>,
        report: ReplaceReport,
    ) -> Event {
        let moved = |story: &StoryRef, path: &EngineBlockPath, at: u32| {
            let k = results.paragraphs.iter().position(|p| {
                p.path == *path && results.stories.get(p.story as usize) == Some(story)
            });
            k.map_or(at, |k| replaced.moved(k as u32, at))
        };
        let moved_pos = |story: &StoryRef, pos: &BridgeLogicalPos| BridgeLogicalPos {
            path: pos.path.clone(),
            offset: moved(story, &bridge_to_engine_path(pos.path.clone()), pos.offset),
        };
        let story = self.live_story();
        let caret = caret.or_else(|| {
            let sel = self.selection.as_ref()?;
            let (start, _) = ordered(sel.anchor.clone(), sel.caret.clone());
            Some(moved_pos(&story, &start))
        });
        if let Some(stash) = self.stashed_body_selection.as_mut() {
            let body = StoryRef::body();
            stash.anchor = moved_pos(&body, &stash.anchor);
            stash.caret = moved_pos(&body, &stash.caret);
        }
        /* A text box is addressed by its anchor's place in the text. */
        let root = StoryRef::of(self.picture_root());
        if let StoryTarget::TextBox {
            host, at, inner, ..
        } = &mut self.active_story
        {
            if let Some((inner_host, inner_at)) = inner {
                let outer = StoryRef {
                    root: root.root.clone(),
                    boxes: vec![(host.clone(), *at)],
                };
                *inner_at = moved(&outer, inner_host, *inner_at);
            }
            *at = moved(&root, host, *at);
        }
        /* Issue #862 — a control the replacement emptied shows its prompt
        again, selected. */
        let (doc, prompt) = match &caret {
            Some(at) => self.settle_live_story(replaced.doc, at),
            None => (replaced.doc, None),
        };
        self.push_edit(doc);
        if let Some((anchor, caret)) = prompt.or_else(|| caret.map(|c| (c.clone(), c))) {
            self.put_selection(anchor, caret);
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.refresh_text_box_page();
        with_replaced(self.selection_changed(), report)
    }

    /* ---- highlights ---- */

    /// `Command::GetFindHighlights`.
    pub(crate) fn do_get_find_highlights(
        &self,
        query: bridge::FindQuery,
        first_page: u32,
        last_page: u32,
    ) -> Event {
        let last_page = last_page.min(first_page.saturating_add(MOST_PAGES - 1));
        let doc = self.undo.current();
        let view = self.find_view();
        let mut pages = Vec::new();
        if let Some(mut finder) = Finder::new(doc, &engine_query(query), &view) {
            let target_y = Some(self.lazy_layout.min_target_y * self.scale());
            if let Err(e) = self.ensure_layout_snapshot(self.scale(), false, target_y) {
                return *e;
            }
            let snap = self.layout_snapshot.borrow();
            let laid = snap
                .iter()
                .flat_map(|s| s.pages.iter().zip(&s.page_paths).enumerate())
                .skip(first_page as usize)
                .take_while(|(k, _)| *k <= last_page as usize);
            for (k, (page, paths)) in laid {
                let mut rects = Vec::new();
                for part in page_parts(page, paths, doc, &self.fonts) {
                    part.highlights(doc, self.field_code_view, &mut finder, &mut rects);
                }
                if !rects.is_empty() {
                    pages.push(FindPageHighlights {
                        page: k as u32,
                        rects,
                    });
                }
            }
        }
        Event::FindHighlights {
            first_page,
            last_page,
            pages,
            document_revision: self.mutation_seq,
        }
    }
}

fn replacement_for(query: &engine::find::FindQuery, found: &str, text: &str) -> String {
    if query.match_case {
        text.to_string()
    } else {
        follow_case(found, text)
    }
}

/// The direction the paragraph the replacements `edits` are in takes from
/// them: the typing rule's ([`typed_text_direction`]), when they leave no
/// other text in it.
fn direction_by(
    doc: &DocumentTree,
    results: &FindResults,
    edits: &[Replacement],
) -> Option<engine::TextDirection> {
    let (story, path, _) = results.place(edits.first()?.index)?;
    let p = doc.paragraph_in(story, path)?;
    let mut rest = 0;
    let mut typed = String::new();
    for edit in edits {
        let m = results.matches.get(edit.index)?;
        if !holds_no_text(p.text.get(rest..m.start as usize)?) {
            return None;
        }
        rest = m.end as usize;
        typed.push_str(&edit.text);
    }
    let was_empty = holds_no_text(p.text.get(rest..)?);
    typed_text_direction(was_empty, p.props.direction, &typed)
}

/* ================================================================
What a page shows
================================================================ */

/// The part of a story one page shows.
struct PagePart {
    story: StoryRef,
    /// In page coordinates.
    lines: Vec<LineGeom>,
    /// Only for a band: its fields may be painted with other text than the
    /// model holds.
    fields: Vec<(EngineBlockPath, Vec<core::ops::Range<u32>>)>,
    /// A text box paints nothing below its frame.
    bottom: f32,
}

/// The offset in the painted text of offset `at` in the stored one, or
/// (`back`) the other way round: `stored` / `painted` are the paragraph's
/// fields in each, one for one.
fn through_fields(
    stored: &[core::ops::Range<u32>],
    painted: &[core::ops::Range<u32>],
    at: u32,
    back: bool,
) -> u32 {
    if stored.len() != painted.len() {
        return at;
    }
    let (from, to) = if back {
        (painted, stored)
    } else {
        (stored, painted)
    };
    let len = |r: &core::ops::Range<u32>| i64::from(r.end) - i64::from(r.start);
    let shift: i64 = from
        .iter()
        .zip(to)
        .filter(|(f, _)| f.end <= at)
        .map(|(f, t)| len(t) - len(f))
        .sum();
    u32::try_from(i64::from(at) + shift).unwrap_or(at)
}

fn stored_fields(p: &engine::Paragraph) -> Vec<core::ops::Range<u32>> {
    p.fields
        .iter()
        .filter(|f| f.is_local())
        .map(|f| f.start..f.end)
        .collect()
}

/// The lines of the story blocks laid out at `(x, y)`; `index` names each.
fn block_lines(
    blocks: &[LayoutBlock],
    index: impl Fn(usize) -> Option<u32>,
    (x, y): (f32, f32),
    faces: &FaceMap,
) -> Vec<LineGeom> {
    let mut out = Vec::new();
    for (j, block) in blocks.iter().enumerate() {
        let Some(idx) = index(j) else {
            continue;
        };
        match block {
            LayoutBlock::Paragraph(p) => collect_paragraph_line_geom(
                p,
                &LineFrame {
                    x,
                    y,
                    left: x,
                    width: 0.0,
                    claim: NO_CLAIM,
                    cells: &[],
                    blanks: &[],
                },
                &BridgeBlockPath {
                    steps: vec![BridgePathStep::Block { idx }],
                },
                faces,
                &mut out,
            ),
            LayoutBlock::Table(t) => {
                collect_table_line_geom(
                    t,
                    idx,
                    (x + t.origin.x, y + t.origin.y),
                    TableLines {
                        copies: true,
                        ..TableLines::of(faces)
                    },
                    &mut out,
                );
            }
        }
    }
    out
}

/// The fields of every paragraph box in `block`, by the path of the
/// paragraph it renders.
fn painted_fields(
    block: &LayoutBlock,
    path: EngineBlockPath,
    out: &mut Vec<(EngineBlockPath, Vec<core::ops::Range<u32>>)>,
) {
    match block {
        LayoutBlock::Paragraph(p) if !p.fields.is_empty() => out.push((
            path,
            p.fields.iter().map(|f| f.byte_range.clone()).collect(),
        )),
        LayoutBlock::Paragraph(_) => {}
        LayoutBlock::Table(t) => {
            for tr in &t.rows {
                for (i, cell) in tr.cells.iter().enumerate() {
                    let (row, col) = tr.source_cell(i);
                    for (b, inner) in (cell.content_offset..).zip(&cell.content) {
                        let inner_path = path
                            .clone()
                            .push(EnginePathStep::Cell { row, col })
                            .push(EnginePathStep::Block(b));
                        painted_fields(inner, inner_path, out);
                    }
                }
            }
        }
    }
}

/// Everything `page` shows, story by story.
fn page_parts(
    page: &PageBox,
    paths: &[EngineBlockPath],
    doc: &DocumentTree,
    faces: &FaceMap,
) -> Vec<PagePart> {
    let left = page.margins.left;
    let mut parts = vec![PagePart {
        story: StoryRef::body(),
        lines: block_lines(
            &page.blocks,
            |j| paths.get(j)?.last_block_index(),
            (left, page.margins.top),
            faces,
        ),
        fields: Vec::new(),
        bottom: f32::INFINITY,
    }];
    let bands = [
        (true, &page.header, page.header_band_top()),
        (false, &page.footer, page.footer_band_top()),
    ];
    for (header, band, top) in bands {
        let Some((band, rid)) = band.as_ref().and_then(|b| Some((b, b.source_rid.clone()?))) else {
            continue;
        };
        let mut fields = Vec::new();
        for (j, block) in band.blocks.iter().enumerate() {
            painted_fields(block, EngineBlockPath::top(j as u32), &mut fields);
        }
        parts.push(PagePart {
            story: StoryRef::of(if header {
                StoryRoot::Header(rid)
            } else {
                StoryRoot::Footer(rid)
            }),
            lines: block_lines(&band.blocks, |j| Some(j as u32), (left, top), faces),
            fields,
            bottom: f32::INFINITY,
        });
    }
    for band in [&page.footnotes, &page.endnotes] {
        for entry in &band.entries {
            let Ok(id) = i32::try_from(entry.id) else {
                continue;
            };
            /* Past the note's own blocks: the continuation notice. */
            let own = doc
                .note_stories(entry.kind)
                .get(&id)
                .map_or(0, |s| s.body.len() as u32);
            parts.push(PagePart {
                story: StoryRef::of(StoryRoot::Note(entry.kind, id)),
                lines: block_lines(
                    &entry.blocks,
                    |j| Some(entry.first_block_index + j as u32).filter(|i| *i < own),
                    (left + entry.origin.x, band.y + entry.origin.y),
                    faces,
                ),
                fields: Vec::new(),
                bottom: f32::INFINITY,
            });
        }
    }
    for f in &page.floats {
        let host = match f.anchor {
            layout::FloatAnchorRef::Body { .. } => float_host_path(paths, f).map(|h| (0, h)),
            layout::FloatAnchorRef::Header { .. } => Some((1, band_host_path(f))),
            layout::FloatAnchorRef::Footer { .. } => Some((2, band_host_path(f))),
        };
        let Some((which, host)) = host else {
            continue;
        };
        let root = |p: &PagePart| match &p.story.root {
            StoryRoot::Body => 0,
            StoryRoot::Header(_) => 1,
            StoryRoot::Footer(_) => 2,
            StoryRoot::Note(..) => 3,
        };
        let Some(part) = parts
            .iter()
            .find(|p| p.story.boxes.is_empty() && root(p) == which)
        else {
            continue;
        };
        let at = part.stored_offset(doc, &host, f.at);
        let mut story = part.story.clone();
        story.boxes.push((host, at));
        text_box_parts(f, story, (0.0, 0.0), faces, &mut parts);
    }
    parts
}

/// The story of the text box `f`, placed relative to `origin`, and of the
/// boxes inside it.
fn text_box_parts(
    f: &layout::FloatBox,
    story: StoryRef,
    origin: (f32, f32),
    faces: &FaceMap,
    parts: &mut Vec<PagePart>,
) {
    let (Some(frame), Some((at, size)), false) =
        (f.text_box.as_deref(), f.text_box_content_rect(), f.hidden)
    else {
        return;
    };
    let origin = (origin.0 + at.x, origin.1 + at.y);
    parts.push(PagePart {
        story: story.clone(),
        lines: block_lines(&frame.blocks, |j| Some(j as u32), origin, faces),
        fields: Vec::new(),
        bottom: origin.1 + size.height,
    });
    let paths: Vec<EngineBlockPath> = (0..frame.blocks.len() as u32)
        .map(EngineBlockPath::top)
        .collect();
    for inner in &frame.floats {
        if let Some(host) = float_host_path(&paths, inner) {
            let mut story = story.clone();
            story.boxes.push((host, inner.at));
            text_box_parts(inner, story, origin, faces, parts);
        }
    }
}

impl PagePart {
    fn painted(&self, path: &EngineBlockPath) -> Option<&[core::ops::Range<u32>]> {
        self.fields
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, f)| f.as_slice())
    }

    /// The stored offset of the object painted at `at` of paragraph `path`.
    fn stored_offset(&self, doc: &DocumentTree, path: &EngineBlockPath, at: u32) -> u32 {
        let stored = || Some(stored_fields(doc.paragraph_in(&self.story, path)?));
        match (self.painted(path), stored()) {
            (Some(painted), Some(stored)) => through_fields(&stored, painted, at, true),
            _ => at,
        }
    }

    /// Append the rectangles of every match among these lines.
    fn highlights(
        mut self,
        doc: &DocumentTree,
        code_view: bool,
        finder: &mut Finder<'_>,
        out: &mut Vec<BridgeRect>,
    ) {
        let tree = if self.story.is_body() {
            Cow::Borrowed(doc)
        } else {
            match doc.story_tree(&self.story) {
                Some(tree) => Cow::Owned(tree),
                None => return,
            }
        };
        let mut lines = std::mem::take(&mut self.lines);
        grapheme_slots::snap_slots_to_graphemes(&mut lines, &tree, code_view);
        if code_view {
            lines = geometry_to_source_offsets_in(lines, &tree);
        }
        for lines in lines.chunk_by(|a, b| a.path == b.path) {
            let path = bridge_to_engine_path(lines[0].path.clone());
            let Some(p) = tree.paragraph_at_path(&path) else {
                continue;
            };
            let painted = self.painted(&path).filter(|_| !code_view);
            let stored = painted.map(|_| stored_fields(p)).unwrap_or_default();
            for (start, end) in finder.matches_at(&self.story, &path) {
                let at = |offset| BridgeLogicalPos {
                    path: lines[0].path.clone(),
                    offset: painted.map_or(offset, |f| through_fields(&stored, f, offset, false)),
                };
                let rects = selection_rects_geom(lines, &at(start), &at(end));
                out.extend(rects.into_iter().filter_map(|mut r| {
                    r.h = r.h.min(self.bottom - r.y);
                    (r.h > 0.0 && r.w > 0.0).then_some(r)
                }));
            }
        }
    }
}

#[cfg(test)]
#[path = "find_replace_tests.rs"]
mod tests;
