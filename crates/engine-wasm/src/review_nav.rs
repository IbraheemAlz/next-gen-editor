//! Issue #47 — going from change to change, and deciding about the one at
//! hand or about what is selected.
//!
//! What a change is, says the model ([`engine::Change`]). The one gone to is
//! selected and stays AT HAND while it is what is selected
//! ([`ChangeAtHand`]): Accept and Reject are then about it alone, not about
//! every other change in the same place, and the next step goes on from it.
//! Without one they are about the selection, or about the change the caret is
//! in. A view that hides the changes gives way to All Markup: there is
//! nothing in it to go to.

use super::find_replace::can_enter;
use super::*;
use engine::{Change, ReviewView, StoryRef};

/// The change the reviewer has gone to.
pub(crate) struct ChangeAtHand {
    /// Its records. None: it has been decided about, and the next one is
    /// looked for from where it was.
    ids: Vec<u32>,
    /// It is at hand as long as these are the document's.
    revision: u64,
    story: StoryRef,
    ends: (BridgeLogicalPos, BridgeLogicalPos),
}

impl Engine {
    fn change_at_hand(&self) -> Option<&ChangeAtHand> {
        let at = self.review.at_hand.as_ref()?;
        let sel = self.selection.as_ref()?;
        let here = at.revision == self.undo.stored_revision()
            && at.story == self.live_story()
            && at.ends == ordered(sel.anchor.clone(), sel.caret.clone());
        here.then_some(at)
    }

    fn take_in_hand(&mut self, ids: Vec<u32>) {
        self.review.at_hand = self.selection.as_ref().map(|sel| ChangeAtHand {
            ids,
            revision: self.undo.stored_revision(),
            story: self.live_story(),
            ends: ordered(sel.anchor.clone(), sel.caret.clone()),
        });
    }

    /// `changes` in the order the way `to` comes to them: every one once, the
    /// one at hand last.
    fn change_order(&self, changes: &[Change], to: bridge::ChangeTarget) -> Vec<usize> {
        let n = changes.len();
        let at_hand = self.change_at_hand();
        let current = at_hand.and_then(|at| {
            let first = at.ids.first()?;
            changes.iter().position(|c| c.ids.contains(first))
        });
        let forward = !matches!(to, bridge::ChangeTarget::Previous);
        let (ahead, behind) = match current {
            /* `ahead` starts at the first one to come to. */
            Some(i) if forward => (i + 1, i + 1),
            Some(i) => (i, i),
            None => {
                let stories = self.undo.current().story_refs();
                let rank = |s: &StoryRef| stories.iter().position(|r| r == s);
                let here = rank(&self.live_story());
                let origin = self.selection.as_ref().map(|sel| {
                    let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
                    let from_start = !forward || at_hand.is_some();
                    to_engine_pos(if from_start { start } else { end })
                });
                let reached = |c: &Change| {
                    let by_story = rank(&c.story).cmp(&here);
                    let Some(origin) = &origin else { return true };
                    by_story
                        .then_with(|| c.at.path.cmp_doc_order(&origin.path))
                        .then_with(|| c.at.offset.cmp(&origin.offset))
                        .is_ge()
                };
                let k = changes.iter().position(reached).unwrap_or(n);
                (k, k)
            }
        };
        if forward {
            (ahead..n).chain(0..behind.min(n)).collect()
        } else {
            (0..behind).rev().chain((ahead..n).rev()).collect()
        }
    }

    /// `Command::GoToChange`.
    pub(crate) fn do_go_to_change(&mut self, to: bridge::ChangeTarget) -> Event {
        let laid_out = self.lazy_layout.min_target_y;
        let mut unseen: Vec<StoryRef> = Vec::new();
        let mut flushed = false;
        let (change, entry) = loop {
            let doc = self.undo.current();
            let changes = match to {
                bridge::ChangeTarget::Change { id } => doc.change_by_id(id).into_iter().collect(),
                _ => doc.changes(),
            };
            if changes.is_empty() {
                self.announce(AnnouncementPriority::Polite, "No tracked changes");
                return self.selection_changed();
            }
            let order = self.change_order(&changes, to);
            let next = order
                .iter()
                .filter_map(|i| changes.get(*i))
                .find(|c| can_enter(&c.story) && !unseen.contains(&c.story));
            let Some(change) = next.cloned() else {
                return Event::error_kind(
                    bridge::ErrorKind::UnsupportedHere,
                    "GoToChange: no page shows the change, or the caret cannot be put there yet",
                );
            };
            if self.live_story() == change.story {
                break (change, None);
            }
            match self.story_entry(&change.story) {
                Err(e) => return *e,
                Ok(None) => unseen.push(change.story),
                /* Issue #728 — the composition commits in the story it is in;
                the text it adds can move the change. */
                Ok(Some(_)) if self.composition.is_some() && !flushed => {
                    self.flush_composition_for_story_switch();
                    flushed = true;
                }
                Ok(Some(entry)) => break (change, Some(entry)),
            }
        };
        let mut repaint = entry.is_some();
        if self.review.view != ReviewView::AllMarkup {
            self.switch_view(ReviewView::AllMarkup);
            repaint = true;
        }
        if let Some(entry) = entry {
            self.enter_story(entry);
        }
        /* The caret is the end that is revealed: where the change begins. */
        let (start, end) = (to_bridge_pos(change.start), to_bridge_pos(change.end));
        self.pending_format = None;
        self.caret_affinity = CaretAffinity::default();
        self.store_selection(end, start.clone(), None);
        if change.to_mark {
            self.note_selection_includes_its_mark();
        }
        self.take_in_hand(change.ids);
        if let Err(e) = self.lazy_nav_reach_pos(&start) {
            return *e;
        }
        if (repaint || self.lazy_layout.min_target_y != laid_out)
            && let Err(e) = self.maybe_repaint_result()
        {
            return *e;
        }
        self.selection_changed()
    }

    /// `Command::ResolveSelectedChanges`. One undo step; none when no change
    /// is meant.
    pub(crate) fn do_resolve_selected_changes(
        &mut self,
        accept: bool,
        changes: Option<Vec<u32>>,
    ) -> Event {
        let named = changes.is_some();
        let at_hand = self.change_at_hand().map(|at| at.ids.clone());
        let ids = changes.or(at_hand.filter(|ids| !ids.is_empty()));
        let resolved = {
            let doc = self.undo.current();
            let story = self.live_story();
            let ends = self
                .selection
                .as_ref()
                .map(|s| ordered(s.anchor.clone(), s.caret.clone()));
            match (&ids, ends) {
                (Some(ids), _) => doc.resolve_changes(ids, accept),
                (None, None) => None,
                (None, Some((start, end))) if start == end => doc
                    .change_at(&story, &to_engine_pos(start))
                    .and_then(|c| doc.resolve_changes(&c.ids, accept)),
                (None, Some((start, end))) => {
                    let targets =
                        self.with_selection_doc(|d| self.format_targets_in(d, &start, &end));
                    doc.resolve_changes_in(&story, &targets, accept)
                }
            }
        };
        self.review.decided = ids;
        /* A card of a pane that lags behind the document (issue #960). */
        if named && resolved.is_none() {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "ResolveSelectedChanges: there is no such tracked change".to_owned(),
            );
        }
        let Some(resolved) = resolved else {
            self.announce(AnnouncementPriority::Polite, "No tracked change here");
            return self.selection_changed();
        };
        let said = match accept {
            true => "Change accepted",
            false => "Change rejected",
        };
        let resolved = (
            resolved.0.with_run_marks(self.undo.current(), None),
            resolved.1,
        );
        let reply = self.commit_resolved_revisions(resolved, said);
        self.take_in_hand(Vec::new());
        reply
    }

    /// The journal form of the `ResolveSelectedChanges` just applied: with the
    /// change that was at hand, which a replay does not know of.
    pub(crate) fn decided_changes(&self, cmd: &Command) -> Option<Command> {
        let Command::ResolveSelectedChanges { accept, .. } = cmd else {
            return None;
        };
        Some(Command::ResolveSelectedChanges {
            accept: *accept,
            changes: self.review.decided.clone(),
        })
    }
}

#[cfg(test)]
#[path = "review_nav_tests.rs"]
mod tests;
