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

impl Engine {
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
                    doc.paragraph_at_path(&to).is_some_and(|p| {
                        let seen = doc.hidden_text().visible_at(doc, &to, p);
                        last.offset as usize == p.text.len()
                            && (from != to || seen.at_start(first.offset))
                    })
                })
        });
        if whole {
            self.note_selection_includes_its_mark();
        }
    }
}
