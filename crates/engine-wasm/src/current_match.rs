//! Issue #1040 — the current match of a search is a fact of its own.
//!
//! A selection never cuts a field (issue #77), so two matches in the result
//! of one field select the same text, and the selection alone does not say
//! which of them the user went to. `GoToMatch` notes it. The note holds for as
//! long as the selection it made, and goes into the event log and a snapshot
//! with it: `ReplaceMatch` is journalled as sent, and a replay has to change
//! the match the user saw changed.
//!
//! Where nobody went to a match (words selected by hand) the current one is the
//! first the selection covers. Everything that says which match is the current
//! one asks [`Engine::current_of`]: the number in the pane, the place "next"
//! and "previous" go on from, what Replace replaces, and the highlight.

use super::*;
use engine::find::{FindPosition, FindResults};

/// A match [`Engine::do_go_to_match`] went to.
#[derive(Clone, PartialEq, ::serde::Serialize, ::serde::Deserialize)]
pub(crate) struct MatchGoneTo {
    story: StoryTarget,
    path: BridgeBlockPath,
    /// Its bytes in the paragraph at `path`.
    start: u32,
    end: u32,
    /// The selection it left: the match, or that grown over the fields it
    /// reaches into.
    selected: (BridgeLogicalPos, BridgeLogicalPos),
}

impl Engine {
    /// The match gone to, while the selection is the one that made.
    pub(crate) fn match_gone_to(&self) -> Option<&MatchGoneTo> {
        let m = self.find.gone_to.as_ref()?;
        let sel = self.selection.as_ref()?;
        (sel.kind == SelectionKind::Linear
            && (&sel.anchor, &sel.caret) == (&m.selected.0, &m.selected.1)
            && m.story == self.active_story)
            .then_some(m)
    }

    /// The live selection shows the match `[start, end)` of the paragraph at
    /// `path`.
    pub(crate) fn note_match(&mut self, path: BridgeBlockPath, (start, end): (u32, u32)) {
        let selection = self.selection.as_ref();
        self.find.gone_to = selection.map(|s| MatchGoneTo {
            story: self.active_story.clone(),
            path,
            start,
            end,
            selected: (s.anchor.clone(), s.caret.clone()),
        });
    }

    /// The live selection in the document's terms, start before end; the match
    /// gone to instead, where that is a part of it.
    pub(crate) fn find_origin(&self) -> Option<(FindPosition, FindPosition)> {
        let sel = self.selection.as_ref()?;
        let story = self.live_story();
        let place = |path: &BridgeBlockPath, offset| FindPosition {
            story: story.clone(),
            path: bridge_to_engine_path(path.clone()),
            offset,
        };
        if let Some(m) = self.match_gone_to() {
            return Some((place(&m.path, m.start), place(&m.path, m.end)));
        }
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        Some((
            place(&start.path, start.offset),
            place(&end.path, end.offset),
        ))
    }

    /// The words the selection covers: a part of one paragraph.
    fn selected_part(&self) -> Option<(BridgeBlockPath, u32, u32)> {
        let sel = self.selection.as_ref()?;
        if sel.kind != SelectionKind::Linear {
            return None;
        }
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        (start.path == end.path && start.offset < end.offset).then_some((
            start.path,
            start.offset,
            end.offset,
        ))
    }

    /// Which of `matches`, those of the paragraph the selection is in, in
    /// order, is the current one: the one gone to, else the first that selects
    /// what is selected.
    fn current_of(&self, matches: impl Iterator<Item = (u32, u32)> + Clone) -> Option<(u32, u32)> {
        let (path, from, to) = self.selected_part()?;
        let mut covered = matches.filter(|(start, end)| from <= *start && *end <= to);
        let gone_to = self.match_gone_to().map(|m| (m.start, m.end));
        if let Some(m) = gone_to.filter(|m| covered.clone().any(|c| c == *m)) {
            return Some(m);
        }
        covered.find(|(start, end)| {
            let (a, b) = self.match_selection(&path, (*start, *end));
            (a.offset, b.offset) == (from, to)
        })
    }

    /// The current match among `results`.
    pub(crate) fn current_match(&self, results: &FindResults) -> Option<usize> {
        let (path, from, _) = self.selected_part()?;
        let first = FindPosition {
            story: self.live_story(),
            path: bridge_to_engine_path(path),
            offset: from,
        };
        let here = (results.first_from(&first)..results.matches.len()).map_while(|i| {
            let (story, path, m) = results.place(i)?;
            (*story == first.story && *path == first.path).then_some((m.start, m.end))
        });
        let (start, end) = self.current_of(here)?;
        results.index_of(&first.story, &first.path, start, end)
    }

    /// The current match, where the selection does not show it by itself: the
    /// page it is on (`None`: every one that shows it), its paragraph and its
    /// bytes. `finder`: the search the matches are of.
    pub(crate) fn match_to_point_out(
        &self,
        finder: &mut engine::find::Finder<'_>,
    ) -> Option<PointedOut> {
        let (path, from, to) = self.selected_part()?;
        let (story, path) = (self.live_story(), bridge_to_engine_path(path));
        let matches = finder.matches_at(&story, &path);
        let range = self.current_of(matches.into_iter())?;
        (range != (from, to)).then(|| PointedOut {
            /* A header is on many pages, the selection on the one it is
            edited on. */
            page: self.story_active().then(|| self.selection_page_hint()),
            story,
            path,
            range,
        })
    }
}

/// [`Engine::match_to_point_out`].
pub(crate) struct PointedOut {
    pub(crate) page: Option<usize>,
    pub(crate) story: engine::StoryRef,
    pub(crate) path: EngineBlockPath,
    pub(crate) range: (u32, u32),
}

#[cfg(test)]
#[path = "current_match_tests.rs"]
mod tests;
