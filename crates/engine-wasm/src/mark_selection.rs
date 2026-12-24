//! Issue #608 — Word's smart paragraph selection: whoever selects a whole
//! paragraph selects its mark with it.
//!
//! The model has no caret position after a mark, so that a selection holds
//! the mark of its last paragraph is noted beside it
//! ([`Engine::mark_selection`], issue #489). Select All, a triple-click and a
//! cell selection hold it by what they are. Here is what depends on how far
//! the user went — a drag past the end of the text, Shift+End (measured in
//! Word for the web), Ctrl+Shift+End — and the mark that is selected alone.

use super::*;

/// The point `(x, y)` lies behind the end of its line's text, by more than
/// half of what a paragraph mark takes: it means the mark.
pub(super) fn is_on_mark(geom: &[LineGeom], x: f32, y: f32) -> bool {
    let Some(line) = nearest_line(geom, x, y) else {
        return false;
    };
    let half = line.height / 4.0;
    let stops = line.slots.iter().map(|s| s.x);
    if line.rtl {
        x <= stops.fold(line.start_x, f32::min) - half
    } else {
        x >= stops.fold(line.start_x, f32::max) + half
    }
}

impl LineGeom {
    /// Nothing of the line can be seen: an empty paragraph, a line break alone.
    fn is_blank(&self) -> bool {
        let x = self.slots.first().map_or(self.start_x, |s| s.x);
        self.slots.iter().all(|s| s.x == x)
    }

    /// Add the mark at the end of the line to the `spans` coloured on it: a space
    /// wide, a quarter of the height of the letters.
    pub(super) fn add_mark(&self, spans: &mut Vec<(f32, f32)>) {
        let letters = self.runs.iter().filter_map(|r| r.caret);
        let height = letters.map(|(above, below)| above + below).reduce(f32::max);
        let width = height.unwrap_or(self.height) / 4.0;
        let stops = self.slots.iter().map(|s| s.x);
        let (from, to) = if self.rtl {
            let end = stops.fold(self.start_x, f32::min);
            (end - width, end)
        } else {
            let end = stops.fold(self.start_x, f32::max);
            (end, end + width)
        };
        /* One piece with the text in front of it, or a seam would show. */
        match spans.iter_mut().find(|(a, b)| *a <= to && from <= *b) {
            Some((a, b)) => (*a, *b) = (a.min(from), b.max(to)),
            None => spans.push((from, to)),
        }
    }
}

impl Engine {
    /// Issue #1451 — what is coloured of the selection `[start, end]`: its text,
    /// and the mark of every paragraph that it holds from the first letter on.
    /// Else nobody saw that a blank line is selected. One that begins inside a
    /// paragraph does not show that paragraph's (both measured in Word for the web,
    /// 2026-12-25). A line that is nothing but a line break shows that one.
    pub(super) fn selected_rects(
        &self,
        geom: &[LineGeom],
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> Vec<BridgeRect> {
        let with_last = self.includes_its_mark(start, end);
        self.with_selection_doc(|doc| {
            covered_rects(geom, start, end, |line| {
                let para = doc.paragraph_at_path(&bridge_path_to_engine(&line.path));
                let is_last = para.is_some_and(|p| p.text.len() == line.end_byte as usize);
                let ends_here = line.path == end.path;
                if is_last {
                    (line.path != start.path || start.offset == 0) && (with_last || !ends_here)
                } else {
                    line.is_blank() && (!ends_here || line.end_byte < end.offset)
                }
            })
        })
    }

    /// The selection is one paragraph's mark and nothing else: Select All in
    /// an empty document, a triple-click on an empty line. A formatting
    /// command changes it at once; at a bare caret it waits for the text.
    pub(crate) fn holds_mark_alone(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> bool {
        start == end
            && self
                .live_mark_selection()
                .is_some_and(|(marked, _)| marked == start)
    }

    /// The user took the selection past the end of its last line: it holds
    /// the last paragraph's mark when it goes forward and has that paragraph
    /// from its first character on. Not from outside a table into a cell:
    /// that selection holds whole rows.
    pub(crate) fn note_mark_of_whole_paragraph(&mut self) {
        let whole = self.selection.as_ref().is_some_and(|sel| {
            let (first, last) = (&sel.anchor, &sel.caret);
            let (from, to) = (
                bridge_path_to_engine(&first.path),
                bridge_path_to_engine(&last.path),
            );
            let container = |path: &engine::BlockPath| {
                let (_, up) = path.steps.split_last()?;
                Some(up.to_vec())
            };
            first != last
                && ordered(first.clone(), last.clone()).1 == *last
                && container(&from) == container(&to)
                && self.with_selection_doc(|doc| {
                    let walk = hidden_view::CaretWalk::of(doc);
                    walk.at_end(last) && (from != to || walk.at_start(first))
                })
        });
        if whole {
            self.note_selection_includes_its_mark();
        }
    }
}
