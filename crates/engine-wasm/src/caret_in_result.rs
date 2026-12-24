//! Issue #1132 — a caret at an end of a field's result that belongs to it.
//!
//! A deletion inside a result (the first number of a date) leaves the caret at
//! a byte that is beside the field as well. What is typed there next is the
//! correction and goes into the result, a Backspace or Delete takes the next
//! letter of it. The caret leaves the field with the next command that moves
//! it; behind the result also with the first space that begins a new word: an
//! update throws a result away, and must not take the user's next sentence.

use ::serde::{Deserialize, Serialize};
use engine::{ResultEdge, Struck};

use super::*;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CaretInResult {
    at: BridgeLogicalPos,
    story: StoryTarget,
    edge: ResultEdge,
    /// At the end: so many spaces more are part of the correction.
    spaces: u32,
    /// The document it was found in ([`engine::UndoStack::revision`]).
    #[serde(skip)]
    revision: u64,
}

/// [`Engine::caret_in_result`], and what the running command says about it.
#[derive(Default)]
pub(crate) struct InResult {
    caret: Option<CaretInResult>,
    /// Text was typed on at the end of a result, and all of it went into it:
    /// the spaces left.
    typed: std::cell::Cell<Option<u32>>,
}

/// The document of the selection and the selection, before a deletion.
pub(crate) type BeforeErasing = (DocumentTree, SelectionState);

impl InResult {
    pub(crate) fn restored(caret: Option<CaretInResult>, revision: u64) -> Self {
        let caret = caret.map(|c| CaretInResult { revision, ..c });
        Self {
            caret,
            ..Self::default()
        }
    }
}

impl Engine {
    /// The end of a result the caret is in, while it stands there.
    pub(crate) fn caret_in_result(&self) -> Option<&CaretInResult> {
        let c = self.in_result.caret.as_ref()?;
        let sel = self.selection.as_ref()?;
        (c.revision == self.undo.revision()
            && c.story == self.active_story
            && sel.anchor == c.at
            && sel.caret == c.at)
            .then_some(c)
    }

    /// Whether the caret is in a result, and a step of a deletion goes on in it.
    pub(crate) fn erases_in_result(&self, forward: bool) -> bool {
        let edge = self.caret_in_result().map(|c| c.edge);
        edge == Some(match forward {
            true => ResultEdge::Start,
            false => ResultEdge::End,
        })
    }

    /// `doc` with `text`, put in at `at` in the place of `[start, end)` of
    /// `was`, in the result it corrects, if it does.
    pub(crate) fn typed_into_result(
        &self,
        doc: DocumentTree,
        was: &DocumentTree,
        (start, end): (&EnginePos, &EnginePos),
        at: &EnginePos,
        text: &str,
    ) -> DocumentTree {
        let place = if start == end {
            let here = self.caret_in_result();
            let here = here.filter(|c| to_engine_pos(c.at.clone()) == *start);
            here.map(|c| (c.edge, c.spaces))
        } else if start.path == end.path && *at == *start {
            let struck = match self.tracking_changes {
                true => Struck::Behind,
                false => Struck::Gone,
            };
            let para = was.paragraph_at_path(&start.path);
            para.and_then(|p| p.result_edge(start.offset, end.offset, struck))
        } else {
            None
        };
        let Some((edge, spaces)) = place else {
            return doc;
        };
        let all = text.len() as u32;
        let (len, left) = match edge {
            ResultEdge::Start => (all, 0),
            ResultEdge::End => engine::correcting_part(text, spaces),
        };
        let goes_on = edge == ResultEdge::End && len == all;
        self.in_result.typed.set(goes_on.then_some(left));
        doc.with_text_in_result(at, len, edge, !self.tracking_changes)
    }

    /// What a deletion compares with ([`Self::settle_caret_in_result`]).
    pub(crate) fn before_erasing(&self, cmd: bridge::CommandKind) -> Option<BeforeErasing> {
        if cmd != bridge::CommandKind::DeleteAtCaret {
            return None;
        }
        let selection = self.selection.clone()?;
        if selection.anchor.path != selection.caret.path {
            return None;
        }
        let path = bridge_to_engine_path(selection.caret.path.clone());
        self.with_selection_doc(|d| {
            let has_field = |p: &engine::Paragraph| p.fields.iter().any(engine::Field::is_local);
            let near = d.paragraph_at_path(&path).is_some_and(has_field);
            near.then(|| (d.clone(), selection))
        })
    }

    /// After a command: whether the caret stands in a result now. `moves`: it
    /// is one that moves the caret, `revision`: of the document before it.
    pub(crate) fn settle_caret_in_result(
        &mut self,
        moves: bool,
        erased: Option<BeforeErasing>,
        before: Option<CaretInResult>,
        revision: u64,
    ) {
        let typed = self.in_result.typed.take();
        if self.undo.revision() == revision {
            /* A composition is typed where it began. */
            if moves && erased.is_none() && self.composition.is_none() {
                self.in_result.caret = None;
            }
            return;
        }
        let sel = self.selection.as_ref().filter(|s| s.anchor == s.caret);
        let Some(at) = sel.map(|s| s.caret.clone()) else {
            self.in_result.caret = None;
            return;
        };
        let place = match (typed, erased) {
            (Some(spaces), _) => Some((ResultEdge::End, spaces)),
            (None, Some((doc, sel))) => self.erased_in_result(&doc, &sel, &at).map(|found| {
                let more = before.filter(|c| c.edge == found.0).map_or(0, |c| c.spaces);
                (found.0, found.1.saturating_add(more))
            }),
            (None, None) => None,
        };
        self.in_result.caret = place.map(|(edge, spaces)| CaretInResult {
            at,
            story: self.active_story.clone(),
            edge,
            spaces,
            revision: self.undo.revision(),
        });
    }

    /// The end of a result a deletion in `doc`, with the selection `sel`, left
    /// the caret `at`.
    fn erased_in_result(
        &self,
        doc: &DocumentTree,
        sel: &SelectionState,
        at: &BridgeLogicalPos,
    ) -> Option<(ResultEdge, u32)> {
        let path = bridge_to_engine_path(at.path.clone());
        let was = doc.paragraph_at_path(&path)?;
        let (lo, hi) = ordered(sel.anchor.clone(), sel.caret.clone());
        if lo.path != at.path {
            return None;
        }
        let now = self.with_selection_doc(|d| {
            let p = d.paragraph_at_path(&path)?;
            Some((p.text.len() as u32, p.clone()))
        });
        let (len, now) = now?;
        let gone = (was.text.len() as u32).checked_sub(len)?;
        let found = if gone > 0 {
            was.result_edge(at.offset, at.offset + gone, Struck::Gone)?
        } else {
            /* Tracked: the text is there, and the caret went over it. */
            let (from, to) = (lo.offset.min(at.offset), hi.offset.max(at.offset));
            let struck = match at.offset == from {
                true => Struck::Behind,
                false => Struck::InFront,
            };
            was.result_edge(from, to, struck)?
        };
        let edge_is_here = |f: &engine::Field| {
            f.is_local()
                && match found.0 {
                    ResultEdge::Start => f.start == at.offset,
                    ResultEdge::End => f.end == at.offset,
                }
        };
        now.fields.iter().any(edge_is_here).then_some(found)
    }
}

#[cfg(test)]
#[path = "caret_in_result_tests.rs"]
mod tests;
