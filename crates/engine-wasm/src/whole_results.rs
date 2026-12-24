//! Issue #1351 — F9 on a date that Enter has cut into two lines.
//!
//! An update writes the whole result anew, so a date in two paragraphs is one
//! again, as in Word, with what stood behind it on its line. It is so for every
//! field the update has a value for, in the text the caret is in; a table of
//! contents is a stretch of paragraphs of its own.

use super::*;

impl Engine {
    /// Ahead of an update: the paragraph marks go that stand in a result it is
    /// about to write. Not in review mode: they would be a change nobody could
    /// reject. Answers whether there were any; the update then goes on in the
    /// same undo step.
    pub(crate) fn join_cut_results(&mut self) -> bool {
        if self.tracking_changes {
            return false;
        }
        /* Which page it is does not matter here. */
        let env = self.field_env().with_page(Some((1, "1".into())), Some(1));
        let whole = self.with_selection_doc(|d| {
            d.with_whole_results(|p, f| {
                let env = env.with_language(d.field_language(p, f));
                f.evaluate_in(&env).is_some()
            })
        });
        let Some((tree, joined)) = whole else {
            return false;
        };
        let doc = match self.active_story.part() {
            Some(at) => write_story(self.undo.current(), &at, &tree),
            None => tree,
        };
        self.push_edit(doc);
        if let Some(selection) = &mut self.selection {
            for end in [&mut selection.anchor, &mut selection.caret] {
                let mut at = to_engine_pos(end.clone());
                joined.iter().for_each(|one| one.follow(&mut at));
                *end = to_bridge_pos(at);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "whole_results_tests.rs"]
mod tests;
