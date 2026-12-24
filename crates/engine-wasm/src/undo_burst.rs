//! Issue #774 — a typing (or deleting) burst is ONE undo step.
//!
//! Word for the web (oracle epic #733, scenario H1) takes back a
//! continuous burst of typing — `one two three` — with one Ctrl+Z and
//! brings it back with one Ctrl+Y, the caret at its end; Google Docs
//! groups too. The oracle showed no split inside a continuous burst (no
//! word boundary, no pause), so none is made here: a burst ends only when
//! another command runs.
//!
//! The rule is a pure function of the LOGGED command sequence (never of
//! the clock), so a crash recovery that replays the event log through
//! `apply` rebuilds exactly the steps the live session had:
//! - `InsertText` with a live selection opens a TYPING burst (typing over
//!   a selection too: the step's "before" is that selection). Text the
//!   keyboard sends as `InsertText` — a tab, a Shift+Enter line break —
//!   is typing. `DeleteAtCaret` at a collapsed caret opens a DELETE burst,
//!   one kind per direction and unit (Backspace, Delete, Ctrl+Backspace,
//!   Ctrl+Delete); a selection delete is a step of its own.
//! - The next command of the same kind CONTINUES the burst when nothing
//!   else touched its step — the undo stack is still at that step and at
//!   the revision the burst left (no other edit, no undo / redo) — in the
//!   same story, at the collapsed caret the burst left. Its push amends
//!   the step ([`engine::UndoStack::coalesce_next_push`]), so the bounded
//!   depth counts bursts, not keystrokes.
//! - Every other logged command that changes the document or moves the
//!   selection ends it: a click, an arrow key, Enter, a paste, formatting,
//!   an IME composition (whose commit is a step of its own), undo / redo,
//!   an open. View commands (scroll, zoom, paint) and read-backs do not;
//!   an unlogged command (`Recover`) cannot, since replay never sees it.
//!
//! The burst rides its step's [`UndoCarets`] entry (`Engine::undo_carets`):
//! `before` is the selection the first keystroke started from (what Undo
//! restores), `after` follows every continuation (what Redo restores). A
//! snapshot persists the undo window's entries — the open burst included —
//! so a recovered session continues the burst exactly as the live one
//! would have.

use super::*;

/// Issue #774 — which burst a command opens or continues.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ::serde::Serialize, ::serde::Deserialize)]
pub(crate) enum BurstKind {
    /// Consecutive `InsertText` at the advancing caret.
    Typing,
    /// Consecutive collapsed `DeleteAtCaret` presses of one direction and
    /// unit.
    Delete { forward: bool, by_word: bool },
}

/// Issue #774 — the burst an undo step still collects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ::serde::Serialize, ::serde::Deserialize)]
pub(crate) struct OpenBurst {
    pub(crate) kind: BurstKind,
    /// The undo stack's revision the burst's last command left. Any other
    /// change of the current document (an edit amending the step, undo,
    /// redo) moves it, so a stale burst can never be continued. Not
    /// persisted: a restored stack restarts its revision counter, and the
    /// restore re-binds the current step's burst to it.
    #[serde(skip)]
    pub(crate) revision: u64,
}

/// Issue #774 — the burst `cmd` would open or continue given the live
/// selection; `None` for every other command.
pub(crate) fn burst_kind(cmd: &Command, selection: Option<&SelectionState>) -> Option<BurstKind> {
    let sel = selection?;
    match cmd {
        /* Without a selection `InsertText` is the Phase-1 append. */
        Command::InsertText { .. } => Some(BurstKind::Typing),
        Command::DeleteAtCaret { forward, by_word } if sel.anchor == sel.caret => {
            Some(BurstKind::Delete {
                forward: *forward,
                by_word: *by_word,
            })
        }
        _ => None,
    }
}

impl Engine {
    /// Issue #774 — [`burst_kind`] against the live document. Issue #752 —
    /// a Backspace the collapsed-delete planner turns into
    /// `CollapsedDelete::Outdent` (it takes a list item's number or a
    /// paragraph's indent back, deleting nothing) is a formatting step of
    /// its own: it neither opens nor continues a delete burst, so each
    /// press undoes alone and the join that follows starts a burst of its
    /// own; so is a key that puts a drop cap's letter back (issue #865).
    /// Decided from the document, so a replay groups the same way.
    pub(crate) fn burst_for(&self, cmd: &Command) -> Option<BurstKind> {
        let kind = burst_kind(cmd, self.selection.as_ref())?;
        if let BurstKind::Delete { forward, .. } = kind
            && let Some(sel) = self.selection.as_ref()
            && self.with_selection_doc(|d| {
                let caret = to_engine_pos(sel.caret.clone());
                d.drop_cap_joined_at(&caret, forward).is_some()
                    || !forward && caret.offset == 0 && d.backspace_outdents_at(&caret.path)
            })
        {
            return None;
        }
        Some(kind)
    }

    /// Issue #774 — whether a `kind` command now continues the burst the
    /// current undo step collects (see the module docs).
    pub(crate) fn burst_continues(&self, kind: BurstKind) -> bool {
        let Some(entry) = self
            .undo
            .current_step()
            .and_then(|id| self.undo_carets.get(&id))
        else {
            return false;
        };
        let Some(open) = entry.burst else {
            return false;
        };
        let Some(sel) = self.selection.as_ref() else {
            return false;
        };
        open.kind == kind
            && open.revision == self.undo.revision()
            && *entry.story_after() == self.active_story
            && sel.anchor == sel.caret
            && entry.after.anchor == sel.caret
            && entry.after.caret == sel.caret
    }

    /// Issue #774 — after a command (`apply`, once its undo carets are
    /// recorded): a `burst` command that pushed a step, or amended the
    /// burst it `continued`, leaves that step collecting a burst; any
    /// other outcome of a burst command, and every logged command that
    /// `breaks` (changes the document or moves the selection), ends the
    /// current step's burst.
    ///
    /// Judged by what the command did to the undo stack, never by its
    /// reply: a replayed command (`Command::Recover`, layout stashed)
    /// commits its edit and then answers `NotReady` because nothing may
    /// lay out yet, and it must group exactly as the live one did.
    pub(crate) fn settle_burst(
        &mut self,
        burst: Option<BurstKind>,
        continued: bool,
        step_before: Option<u64>,
        breaks: bool,
    ) {
        let step = self.undo.current_step();
        let revision = self.undo.revision();
        let collapsed = self
            .selection
            .as_ref()
            .filter(|s| s.anchor == s.caret)
            .map(|s| s.caret.clone());
        let active = self.active_story.clone();
        let Some(entry) = step.and_then(|id| self.undo_carets.get_mut(&id)) else {
            return;
        };
        if let Some(kind) = burst
            && (step != step_before || continued)
            && *entry.story_after() == active
            && collapsed
                .as_ref()
                .is_some_and(|c| entry.after.anchor == *c && entry.after.caret == *c)
        {
            entry.burst = Some(OpenBurst { kind, revision });
        } else if burst.is_some() || breaks {
            entry.burst = None;
        }
    }
}
