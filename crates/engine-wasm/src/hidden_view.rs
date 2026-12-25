//! Issue #857 — hidden text under the caret and the keys.
//!
//! `engine::hidden_text` says which bytes a reader does not see and the
//! layout never composes them; this module is how the editing surface lives
//! with them. A stored position may lie anywhere, in hidden text too. Two
//! rules keep that invisible to the user:
//!
//! - **the geometry holds every byte** ([`give_hidden_bytes_to_lines`]):
//!   bytes hidden at a line's edge belong to that line, so a caret there is
//!   drawn on it and a wrap point stays one;
//! - **every logical step reads the text a reader sees** ([`CaretWalk`]):
//!   characters, words, paragraphs, Backspace and Delete. The hidden text
//!   beside a visible character is crossed with it, a paragraph that takes
//!   no line is no stop, and what is deleted is what was seen.
//!
//! At the seam of a hidden run a step lands beside the character it crossed:
//! a forward step before the hidden text, a backward one after it — so a
//! selection made with the arrows holds hidden text only when visible text
//! on both sides of it is selected.
//!
//! Issue #987 — the character that holds the place of a FLOATING object (a
//! picture, a text box, a watermark) is stepped over the same way
//! ([`CaretWalk::steps`]): the object is drawn beside the text and nothing
//! shows at its place. Backspace and Delete take the letter and leave the
//! object; it goes when it is selected itself, or with its paragraph (a
//! selection of letters around it: [`floating_delete`]).

use super::*;
use engine::{HiddenText, VisibleText};

/// Bytes of the character an inline object (a picture, a note reference)
/// takes in the text.
pub(super) const OBJECT_LEN: usize = '\u{FFFC}'.len_utf8();

/// What a caret walks over: the tree its story is
/// (`Engine::with_selection_doc`) and what of it is hidden.
#[derive(Clone, Copy)]
pub(super) struct CaretWalk<'d> {
    pub(super) doc: &'d DocumentTree,
    pub(super) hidden: HiddenText<'d>,
}

impl<'d> CaretWalk<'d> {
    pub(super) fn of(doc: &'d DocumentTree) -> Self {
        CaretWalk {
            doc,
            hidden: doc.hidden_on_screen(),
        }
    }

    /// The text a reader sees of the paragraph at `path`.
    pub(super) fn text(&self, path: &EngineBlockPath) -> Option<VisibleText<'d>> {
        let p = self.doc.paragraph_at_path(path)?;
        Some(self.hidden.visible_at(self.doc, path, p))
    }

    /// The text a step of the caret goes over (issue #987): what a reader
    /// sees of the paragraph at `path`, without the characters that hold the
    /// places of its floating objects.
    pub(super) fn steps(&self, path: &EngineBlockPath) -> Option<VisibleText<'d>> {
        let p = self.doc.paragraph_at_path(path)?;
        let seen = self.hidden.visible_at(self.doc, path, p);
        let mut gaps: Vec<(u32, u32)> = floating_places(p).collect();
        if gaps.is_empty() {
            return Some(seen);
        }
        gaps.extend(seen.hidden());
        gaps.sort_unstable();
        let mut joined: Vec<(u32, u32)> = Vec::with_capacity(gaps.len());
        for (lo, hi) in gaps {
            match joined.last_mut() {
                Some(last) if last.1 >= lo => last.1 = last.1.max(hi),
                _ => joined.push((lo, hi)),
            }
        }
        Some(VisibleText::new(&p.text, joined))
    }

    /// `pos`, in front of the floating objects whose places end there: the
    /// caret is drawn at one place on both sides of them, and this is the
    /// one it rests at, whichever key brought it.
    pub(super) fn before_floats(&self, mut pos: BridgeLogicalPos) -> BridgeLogicalPos {
        let path = bridge_to_engine_path(pos.path.clone());
        if let Some(p) = self.doc.paragraph_at_path(&path) {
            let places: Vec<(u32, u32)> = floating_places(p).collect();
            while let Some((lo, _)) = places.iter().find(|(_, hi)| *hi == pos.offset) {
                pos.offset = *lo;
            }
        }
        pos
    }

    /// Whether nothing a reader sees lies between two places of a paragraph:
    /// they are the two sides of hidden text or of a floating object.
    pub(super) fn nothing_between(&self, a: &BridgeLogicalPos, b: &BridgeLogicalPos) -> bool {
        let seen = || self.steps(&bridge_to_engine_path(a.path.clone()));
        a != b
            && a.path == b.path
            && seen().is_some_and(|t| t.to_visible(a.offset) == t.to_visible(b.offset))
    }

    /// Whether `pos` is the start of its paragraph for a reader.
    pub(super) fn at_start(&self, pos: &BridgeLogicalPos) -> bool {
        self.steps(&bridge_to_engine_path(pos.path.clone()))
            .map_or(pos.offset == 0, |t| t.at_start(pos.offset))
    }

    /// Whether `pos` is the end of its paragraph for a reader.
    pub(super) fn at_end(&self, pos: &BridgeLogicalPos) -> bool {
        self.steps(&bridge_to_engine_path(pos.path.clone()))
            .is_some_and(|t| t.at_end(pos.offset))
    }

    /// Whether the paragraph at `path` takes a line, so a caret can rest in
    /// it.
    pub(super) fn takes_a_line(&self, path: &EngineBlockPath) -> bool {
        self.doc
            .paragraph_at_path(path)
            .is_some_and(|p| self.hidden.takes_a_line(self.doc, path, p))
    }

    /// The first (`end == false`) or last visible place of the paragraph at
    /// `path`.
    pub(super) fn edge_of(&self, path: &EngineBlockPath, end: bool) -> BridgeLogicalPos {
        let offset = self.text(path).map_or(0, |t| {
            if end {
                t.to_stored(t.text.len() as u32, SeamSide::Before)
            } else {
                t.to_stored(0, SeamSide::After)
            }
        });
        BridgeLogicalPos {
            path: engine_to_bridge_path(path.clone()),
            offset,
        }
    }

    /// Where a caret stored at `pos` rests: there, unless its paragraph
    /// takes no line — then at the start of the next one that does, else at
    /// the end of the previous one.
    pub(super) fn settle(&self, pos: &BridgeLogicalPos) -> BridgeLogicalPos {
        let path = bridge_to_engine_path(pos.path.clone());
        if self.doc.paragraph_at_path(&path).is_none() || self.takes_a_line(&path) {
            return pos.clone();
        }
        doc_paragraph_neighbor(self.doc, &path, true)
            .map(|(next, _)| self.edge_of(&next, false))
            .or_else(|| {
                doc_paragraph_neighbor(self.doc, &path, false)
                    .map(|(prev, _)| self.edge_of(&prev, true))
            })
            .unwrap_or_else(|| pos.clone())
    }

    /// The end of the hidden text the caret `pos` stands at that its line
    /// (`geom`, `hint`) has a caret stop for: the one before it, where the
    /// character stands whose formatting typing there takes, else — at the
    /// start of a line — the one after it. Between words read in opposite
    /// directions the two ends are two places: the caret stays at its own.
    pub(super) fn drawn(
        &self,
        geom: &[LineGeom],
        pos: &BridgeLogicalPos,
        affinity: CaretAffinity,
        hint: LineHint,
    ) -> BridgeLogicalPos {
        let path = bridge_to_engine_path(pos.path.clone());
        let seen = self.text(&path).filter(|t| !t.is_whole());
        let (Some(seen), Some(line)) = (seen, caret_line(geom, pos, hint)) else {
            return pos.clone();
        };
        let stop = |o: u32| {
            let stands = line.slots.iter().any(|s| s.byte == o);
            stands.then(|| slot_x_for_byte_with_affinity(line, o, affinity))
        };
        let own = stop(pos.offset);
        let is_there = |x: f32| own.is_none_or(|own| visual_walk::is_one_place(x, own));
        let at = seen.to_visible(pos.offset);
        let offset = [SeamSide::Before, SeamSide::After]
            .map(|side| seen.to_stored(at, side))
            .into_iter()
            .find(|o| stop(*o).is_some_and(is_there))
            .unwrap_or(pos.offset);
        BridgeLogicalPos {
            path: pos.path.clone(),
            offset,
        }
    }

    /// The ends of a selection the user drew, moved off the hidden text at
    /// either end of it: hidden text is selected only between visible text
    /// that is. `anchor` / `caret` keep their order. The same for a floating
    /// object at either end of a selection inside ONE paragraph (issue #987):
    /// one that takes a paragraph's mark with it takes its objects too.
    pub(super) fn trimmed(
        &self,
        anchor: BridgeLogicalPos,
        caret: BridgeLogicalPos,
    ) -> (BridgeLogicalPos, BridgeLogicalPos) {
        if anchor == caret {
            return (anchor, caret);
        }
        let one_paragraph = anchor.path == caret.path;
        let on = |pos: BridgeLogicalPos, side: SeamSide| {
            let path = bridge_to_engine_path(pos.path.clone());
            let text = match one_paragraph {
                true => self.steps(&path),
                false => self.text(&path),
            };
            let offset = text
                .filter(|t| !t.is_whole())
                .map_or(pos.offset, |t| t.to_stored(t.to_visible(pos.offset), side));
            BridgeLogicalPos {
                path: pos.path,
                offset,
            }
        };
        let forward = ordered(anchor.clone(), caret.clone()).0 == anchor;
        let (start, end) = ordered(anchor.clone(), caret.clone());
        let (lo, hi) = (on(start, SeamSide::After), on(end, SeamSide::Before));
        if ordered(lo.clone(), hi.clone()).0 != lo {
            /* Nothing between the ends shows. */
            return (caret.clone(), caret);
        }
        if forward { (lo, hi) } else { (hi, lo) }
    }

    /// Every paragraph from `from` to `to` (document order, both included).
    fn paragraphs_between(
        &self,
        from: &EngineBlockPath,
        to: &EngineBlockPath,
    ) -> Vec<EngineBlockPath> {
        let paths = doc_paragraph_paths(self.doc);
        let at = |p: &EngineBlockPath| paths.iter().position(|q| q == p);
        match (at(from), at(to)) {
            (Some(a), Some(b)) if a <= b => paths[a..=b].to_vec(),
            _ => Vec::new(),
        }
    }

    /// The stored ranges a step from `start` to `end` removes, in document
    /// order: the visible text between them and the paragraph marks. The
    /// hidden text and the floating objects on the way stay, in the joined
    /// paragraph. A word may stand in several paragraphs: in review mode what
    /// is one line on the page is as many as it had struck marks.
    pub(super) fn pieces(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> Vec<(BridgeLogicalPos, BridgeLogicalPos)> {
        let at = |path: &EngineBlockPath, offset: u32| BridgeLogicalPos {
            path: engine_to_bridge_path(path.clone()),
            offset,
        };
        let from = bridge_to_engine_path(start.path.clone());
        let text = |path: &EngineBlockPath, lo: u32, hi: u32| {
            let seen = self.steps(path);
            let hidden = seen.as_ref().map_or(&[][..], |t| t.hidden());
            engine::visible_pieces(hidden, lo, hi)
                .into_iter()
                .map(|(lo, hi)| (at(path, lo), at(path, hi)))
                .collect::<Vec<_>>()
        };
        if start.path == end.path {
            return match self.steps(&from).is_none_or(|t| t.is_whole()) {
                true => vec![(start.clone(), end.clone())],
                false => text(&from, start.offset, end.offset),
            };
        }
        let paths = self.paragraphs_between(&from, &bridge_to_engine_path(end.path.clone()));
        let mut out = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let len = self
                .doc
                .paragraph_at_path(path)
                .map_or(0, |p| p.text.len() as u32);
            let lo = if i == 0 { start.offset } else { 0 };
            match paths.get(i + 1) {
                Some(next) => {
                    out.extend(text(path, lo, len));
                    out.push((at(path, len), at(next, 0)));
                }
                None => out.extend(text(path, lo, end.offset)),
            }
        }
        out
    }
}

/// The bytes that hold the places of `p`'s floating objects.
pub(super) fn floating_places(p: &engine::Paragraph) -> impl Iterator<Item = (u32, u32)> + '_ {
    p.inline_objects
        .iter()
        .filter(|o| o.is_floating())
        .map(|o| (o.at, o.at + OBJECT_LEN as u32))
}

/// Text the user has just put at `at` (`len` bytes) shows, also where the
/// text beside it is hidden: it takes the formatting of the visible text
/// there. Formatting armed for typing is laid over it afterwards, so
/// "Hidden" chosen in the Font dialog still hides what is typed next.
pub(super) fn shown_insertion(
    doc: DocumentTree,
    at: &BridgeLogicalPos,
    len: usize,
) -> DocumentTree {
    doc.with_shown_text(&to_engine_pos(at.clone()), len)
}

/// What a formatted paste put in from `start` to `caret` keeps its own
/// formatting: text its source hid (issue #981) stays hidden. What only a
/// style it landed under hides shows.
pub(super) fn shown_paste(doc: DocumentTree, start: &EnginePos, caret: &EnginePos) -> DocumentTree {
    let pasted = doc.range_targets(start, caret);
    let walk = CaretWalk::of(&doc);
    let hides = pasted.iter().any(|t| {
        let text = walk.text(&t.path);
        text.is_some_and(|text| {
            let mut hidden = text.hidden().iter();
            hidden.any(|&(lo, hi)| lo < t.hi && hi > t.lo)
        })
    });
    if !hides {
        return doc;
    }
    let show = SpanStyle {
        vanish: Some(false),
        ..Default::default()
    };
    let hidden_there = |style: &SpanStyle| style.vanish == Some(true);
    let mut targets = Vec::new();
    for t in pasted {
        let Some(p) = doc.paragraph_at_path(&t.path) else {
            continue;
        };
        let own: Vec<(u32, u32)> = p
            .spans
            .iter()
            .filter(|s| hidden_there(&s.style))
            .map(|s| (s.start, s.end))
            .collect();
        let pieces = engine::visible_pieces(&own, t.lo, t.hi);
        targets.extend(pieces.into_iter().map(|(lo, hi)| engine::RangeTarget {
            path: t.path.clone(),
            lo,
            hi,
            mark: false,
        }));
        if t.mark && !p.mark_style.as_deref().is_some_and(hidden_there) {
            targets.push(engine::RangeTarget {
                lo: t.hi,
                mark: true,
                ..t
            });
        }
    }
    doc.apply_style_targets(&targets, show)
}

/// Enter split the paragraph at `left` of `before`: the mark it made shows,
/// whatever text it took its formatting from. The new paragraph keeps the
/// mark the old one had, so only there can a hidden mark come from the
/// document.
pub(super) fn shown_split(
    doc: DocumentTree,
    before: &DocumentTree,
    left: &BridgeBlockPath,
) -> DocumentTree {
    let left = bridge_to_engine_path(left.clone());
    let layer = before.table_layer_at(&left);
    let hidden = before.hidden_on_screen();
    let had_hidden_mark = before
        .paragraph_at_path(&left)
        .is_some_and(|p| hidden.in_table_cell(layer.as_ref()).mark(p));
    let doc = doc.with_shown_mark(&left);
    if had_hidden_mark {
        doc
    } else {
        doc.with_shown_mark(&engine::bump_last_block_index(&left))
    }
}

/// Bytes hidden at a line's edge belong to no run of it: give them to the
/// line that starts after them, else to the one that ends before them. The
/// lines of a paragraph then hold every byte of it, as they do where nothing
/// is hidden, and share their wrap points. `code_view`: the lines are in the
/// offsets of the field-code derivation.
pub(super) fn give_hidden_bytes_to_lines(
    geom: &mut [LineGeom],
    doc: &DocumentTree,
    code_view: bool,
) {
    let walk = CaretWalk::of(doc);
    let hidden_at = |path: &BridgeBlockPath| -> Vec<(u32, u32)> {
        let path = bridge_to_engine_path(path.clone());
        let Some(p) = doc.paragraph_at_path(&path) else {
            return Vec::new();
        };
        if code_view && !p.fields.is_empty() {
            let shown = p.with_field_codes();
            return walk.hidden.visible_at(doc, &path, &shown).hidden().to_vec();
        }
        walk.hidden.visible_at(doc, &path, p).hidden().to_vec()
    };
    let mut from = 0;
    while from < geom.len() {
        let mut to = from + 1;
        while to < geom.len() && geom[to].path == geom[from].path {
            to += 1;
        }
        for (lo, hi) in hidden_at(&geom[from].path) {
            let lines = &mut geom[from..to];
            if let Some(line) = lines.iter_mut().find(|l| l.start_byte == hi) {
                line.start_byte = lo;
            } else if let Some(line) = lines.iter_mut().find(|l| l.end_byte == lo) {
                line.end_byte = hi;
            }
        }
        from = to;
    }
}

impl Engine {
    /// Issue #910 — hidden text shows on this screen or it does not
    /// ([`crate::format_marks::FormatMarks::shows_hidden_text`]). Every step of
    /// the document hears it, and where the document hides something, nothing
    /// made of its pages stands any more.
    pub(super) fn show_hidden_as_told(&mut self) {
        let on = self.format_marks.shows_hidden_text();
        if self.undo.stored().hidden_shown == on {
            return;
        }
        /* What a review view shows (issue #47) is made of the stored one. */
        self.on_stored(|e| {
            e.undo.show_hidden_text(on);
            if e.undo.stored().hides_text() {
                e.retire_layout_snapshot();
                e.page_shows_other_text();
            }
        });
    }

    /// The live selection with its caret where one can rest: a collapsed
    /// caret never stays in a paragraph that takes no line
    /// ([`CaretWalk::settle`]). A range keeps its ends — a selection the
    /// user has just hidden is still selected.
    pub(super) fn settled_selection(&self) -> Option<SelectionState> {
        let sel = self.selection.clone()?;
        if sel.anchor != sel.caret {
            return Some(sel);
        }
        let caret = self.settled_pos(&sel.caret);
        if caret == sel.caret {
            return Some(sel);
        }
        Some(SelectionState {
            anchor: caret.clone(),
            caret,
            ideal_x: None,
            kind: SelectionKind::Linear,
        })
    }

    /// [`CaretWalk::settle`] in the document the selection addresses.
    pub(super) fn settled_pos(&self, pos: &BridgeLogicalPos) -> BridgeLogicalPos {
        self.with_selection_doc(|d| CaretWalk::of(d).settle(pos))
    }

    /// One Backspace (`backward`) / Delete over `start..end` of `doc`, the
    /// body or the active story: what a reader sees of it goes (in review
    /// mode: is marked deleted). Also where the caret goes.
    pub(super) fn delete_seen(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        backward: bool,
    ) -> Result<(DocumentTree, BridgeLogicalPos), Box<Event>> {
        let pieces = CaretWalk::of(doc).pieces(start, end);
        /* The caret goes before what was removed, or (Delete in review
        mode) past what was marked. */
        let lands = match self.tracking_changes && !backward {
            true => pieces.len().saturating_sub(1),
            false => 0,
        };
        let (mut out, mut caret) = (doc.clone(), start.clone());
        for (i, (lo, hi)) in pieces.into_iter().enumerate().rev() {
            let was = hi.clone();
            let (next, at) = self.delete_or_mark(&out, lo, hi, backward, RowDelete::Remove)?;
            if i == lands {
                caret = at;
            } else if i < lands {
                caret = moved_along(caret, &was, &at);
            }
            out = next;
        }
        Ok((out, caret))
    }
}

/// `pos`, which stands at `was` or behind it, once a deletion in front of it
/// has brought `was` to `now`: my own new text goes at once in review mode
/// too, and takes a paragraph's end along with its mark.
fn moved_along(
    mut pos: BridgeLogicalPos,
    was: &BridgeLogicalPos,
    now: &BridgeLogicalPos,
) -> BridgeLogicalPos {
    if pos.path == was.path {
        let behind = pos.offset.saturating_sub(was.offset);
        return BridgeLogicalPos {
            path: now.path.clone(),
            offset: now.offset + behind,
        };
    }
    let (Some((from, around)), Some(to)) = (was.path.steps.split_last(), now.path.steps.last())
    else {
        return pos;
    };
    if let (BridgePathStep::Block { idx: from }, BridgePathStep::Block { idx: to }) = (from, to)
        && pos.path.steps.starts_with(around)
        && let Some(BridgePathStep::Block { idx }) = pos.path.steps.get_mut(around.len())
        && *idx > *from
    {
        *idx -= from.saturating_sub(*to);
    }
    pos
}
