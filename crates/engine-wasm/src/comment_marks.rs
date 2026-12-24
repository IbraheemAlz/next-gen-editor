//! Issue #387 — what the shell draws over commented text
//! (`Event::CommentHighlights`): the rectangles its selection would have, line
//! by line.
//!
//! The worker asks after every key. A comment whose pages are the ones its
//! rectangles were read off (`PageFacts::stamp`) keeps them, and nothing is
//! posted while none has moved (issue #1163).

use super::*;
use std::ops::Range;

/// Width (layout pt, × the paint scale) of the marker a collapsed (point)
/// comment gets: wide enough to hover.
const POINT_MARK_W: f32 = 3.0;

/// What is known of the rectangles from one key to the next.
#[derive(Default)]
pub(super) struct CommentMarks {
    /// By the comment's id.
    drawn: HashMap<u32, Drawn>,
    /// What the worker posted last.
    posted: Option<Vec<bridge::CommentHighlight>>,
}

/// The rectangles of one comment and all they were made from.
struct Drawn {
    start: BridgeLogicalPos,
    end: BridgeLogicalPos,
    /// The names of the pages its lines were read on.
    pages: Vec<u64>,
    /// The first top-level block on them.
    block: u32,
    /// Their top edge.
    top: f32,
    code_view: bool,
    rects: Vec<BridgeRect>,
    /// The paragraph it begins in reads from the right (issue #465).
    rtl: bool,
}

/// The lines of some pages.
pub(super) type PageLines = Option<(Range<usize>, Vec<LineGeom>)>;

/// Whether `now` is the place `then`, `by` top-level blocks further on.
fn is_moved(then: &BridgeLogicalPos, now: &BridgeLogicalPos, by: i64) -> bool {
    let (mut a, mut b) = (then.path.steps.iter(), now.path.steps.iter());
    let top = match (a.next(), b.next()) {
        (Some(BridgePathStep::Block { idx: a }), Some(BridgePathStep::Block { idx: b })) => {
            i64::from(*a) + by == i64::from(*b)
        }
        _ => false,
    };
    top && then.offset == now.offset && a.eq(b)
}

/// The marker of a collapsed comment anchored at `pos`: `w` wide, centred on
/// the caret slot, on the line holding `pos`; `None` when no laid-out line
/// holds it (never the first line's fallback [`caret_rect_geom`] uses for the
/// caret).
fn point_mark(geom: &[LineGeom], pos: &BridgeLogicalPos, w: f32) -> Option<BridgeRect> {
    let line = geom
        .iter()
        .find(|l| l.path == pos.path && pos.offset >= l.start_byte && pos.offset <= l.end_byte)?;
    let x = slot_x_for_byte_with_affinity(line, pos.offset, CaretAffinity::LeadingX);
    Some(line.on_page(BridgeRect {
        x: x - w / 2.0,
        y: line.y_top,
        w,
        h: line.height,
    }))
}

impl Engine {
    /// The highlights of the current document's top-level comments, `None`
    /// when it has none. A collapsed comment gets one narrow marker at its
    /// anchor; an anchor past the laid-out band gets no rects until layout
    /// reaches it.
    pub(super) fn comment_highlights_event(&mut self) -> Option<Event> {
        self.in_view(Self::comment_highlights_on_page)
    }

    /// [`Self::comment_highlights_event`] for the worker: `None` when what it
    /// posted last still holds.
    pub(super) fn comment_highlights_to_post(&mut self) -> Option<Option<Event>> {
        let event = self.comment_highlights_event();
        let now = match &event {
            Some(Event::CommentHighlights { highlights }) => Some(highlights),
            _ => None,
        };
        if now.is_some() && self.comment_marks.posted.as_ref() == now {
            return None;
        }
        self.comment_marks.posted = now.cloned();
        Some(event)
    }

    fn comment_highlights_on_page(&mut self) -> Option<Event> {
        let mut known = std::mem::take(&mut self.comment_marks.drawn);
        let doc = self.undo.current();
        if doc.comment_ranges.is_empty() {
            return None;
        }
        self.ensure_layout_snapshot(self.scale(), false, self.band_target())
            .ok()?;
        let order = {
            let snap = self.layout_snapshot.borrow();
            snap.as_ref()?
                .order(render::scene::PAGE_GAP_PT * self.scale())
        };
        let mut drawn = HashMap::with_capacity(known.len());
        /* The comments of a page come one after another. */
        let mut near = None;
        let highlights = doc
            .comment_ranges
            .iter()
            .filter_map(|r| {
                let def = doc.comment_defs.get(&r.id);
                if def.is_some_and(|d| d.parent_id.is_some()) {
                    return None;
                }
                let place = |p: &engine::LogicalPos| BridgeLogicalPos {
                    path: engine_to_bridge_path(p.path.clone()),
                    offset: p.offset,
                };
                let (start, end) = ordered(place(&r.start), place(&r.end));
                let marks = self.marks_of(start, end, known.remove(&r.id), &order, &mut near);
                let rects = marks.as_ref().map_or_else(Vec::new, |m| m.rects.clone());
                let rtl = marks.as_ref().is_some_and(|m| m.rtl);
                drawn.extend(marks.map(|m| (r.id, m)));
                Some(bridge::CommentHighlight {
                    id: r.id,
                    author: def.map(|d| d.author.clone()).unwrap_or_default(),
                    resolved: def.is_some_and(|d| d.resolved),
                    rects,
                    rtl,
                })
            })
            .collect();
        self.comment_marks.drawn = drawn;
        Some(Event::CommentHighlights { highlights })
    }

    /// The rectangles of a comment from `start` to `end`: the ones it had when
    /// they still stand, else read off its lines. `None` when it is on no
    /// laid-out page.
    fn marks_of(
        &self,
        start: BridgeLogicalPos,
        end: BridgeLogicalPos,
        known: Option<Drawn>,
        order: &page_facts::PageOrder,
        near: &mut PageLines,
    ) -> Option<Drawn> {
        let code_view = self.field_code_view;
        let (pages, names, block, top) = {
            let snap = self.layout_snapshot.borrow();
            let snap = snap.as_ref()?;
            let pages = snap.whole(snap.pages_between(order, &start.path, &end.path)?);
            let names = snap.facts[pages.clone()].iter().map(|f| f.stamp);
            let block = snap.first_block_on(pages.clone())?;
            let top = order.top_of(pages.start);
            if let Some(known) = known {
                let by = i64::from(block) - i64::from(known.block);
                let stands = names.clone().eq(known.pages.iter().copied())
                    && (known.top, known.code_view) == (top, code_view)
                    && is_moved(&known.start, &start, by)
                    && is_moved(&known.end, &end, by);
                if stands {
                    return Some(Drawn {
                        start,
                        end,
                        block,
                        ..known
                    });
                }
            }
            (pages, names.collect(), block, top)
        };
        let lines = self.lines_on(pages, near)?;
        let rects = if start == end {
            let mark = point_mark(lines, &start, POINT_MARK_W * self.scale());
            mark.into_iter().collect()
        } else {
            selection_rects_geom(lines, &start, &end)
        };
        let rtl = lines.iter().any(|l| l.rtl && l.path == start.path);
        Some(Drawn {
            start,
            end,
            pages: names,
            block,
            top,
            code_view,
            rects,
            rtl,
        })
    }

    /// The lines of `pages`, as a selection in the body reads them; `near`
    /// keeps them for the next comment.
    pub(super) fn lines_on<'a>(
        &self,
        pages: Range<usize>,
        near: &'a mut PageLines,
    ) -> Option<&'a [LineGeom]> {
        let within = |(have, _): &(Range<usize>, Vec<LineGeom>)| {
            have.start <= pages.start && pages.end <= have.end
        };
        if !near.as_ref().is_some_and(within) {
            let doc = self.undo.current();
            let mut lines = self.body_lines(|_| Some(pages.clone())).ok()?;
            hidden_view::give_hidden_bytes_to_lines(&mut lines, doc, self.field_code_view);
            if self.field_code_view {
                lines = geometry_to_source_offsets_in(lines, doc);
            }
            *near = Some((pages, lines));
        }
        near.as_ref().map(|(_, lines)| lines.as_slice())
    }
}
