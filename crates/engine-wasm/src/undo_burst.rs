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
//! - Issue #1230 — a letter from a dead key or an input method is typed like
//!   any other. The composition changes nothing before it is committed, so
//!   while it is under way, and when it is cancelled, it neither pushes a step
//!   nor ends a burst. Committed, its text belongs to the typing burst it was
//!   BEGUN in ([`TypingRun`]) or opens one: `café` is one step on every
//!   keyboard. A click ends a composition, and the browser says so behind the
//!   click: the text still goes to the burst it was begun in, which has ended
//!   with it ([`crate::CompositionOrigin::left`]).
//! - Issue #853 — an arrow key that nudges the selected floating picture
//!   (`SetImageFraming` with nothing but one distance) opens a burst of that
//!   picture's: a held key repeats some thirty times a second and would push
//!   everything else out of the bounded history.
//! - The next command of the same kind CONTINUES the burst when nothing
//!   else touched its step — the undo stack is still at that step and at
//!   the revision the burst left (no other edit, no undo / redo) — in the
//!   same story, at the collapsed caret the burst left. Its push amends
//!   the step ([`engine::UndoStack::coalesce_next_push`]), so the bounded
//!   depth counts bursts, not keystrokes.
//!   In review mode a press over text that is struck already only moves the
//!   caret: it pushes nothing and the burst goes on (issue #1446).
//! - Every other logged command that changes the document or moves the
//!   selection ends it: a click, an arrow key, Enter, a paste, formatting,
//!   undo / redo, an open. View commands (scroll, zoom, paint) and
//!   read-backs do not; an unlogged command (`Recover`) cannot, since replay
//!   never sees it.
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
    /// Issue #853 — consecutive nudges of one picture (a hash of its
    /// address).
    Nudge { picture: u64 },
}

impl BurstKind {
    /// Whether `sel` is still the selection the burst's step left: the caret
    /// of a typing or deleting burst, whatever is selected in the text while
    /// a picture is nudged.
    fn selection_left(self, sel: &SelectionState, left: &SelectionState) -> bool {
        left.anchor == sel.anchor
            && left.caret == sel.caret
            && (matches!(self, Self::Nudge { .. }) || sel.is_caret() && left.kind == sel.kind)
    }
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

/// Issue #1230 — the typing burst a composition was begun in: the undo step
/// that collects it, at the revision the burst had left. The step takes the
/// composed text while it still is at that revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TypingRun {
    step: u64,
    revision: u64,
}

/// Issue #1230 — `cmd` is about a composition, which is in the document only
/// once it is committed: it ends no burst by itself.
pub(crate) fn composes(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::BeginComposition { .. }
            | Command::UpdateComposition { .. }
            | Command::EndComposition { .. }
    )
}

/// Issue #774 — the burst `cmd` would open or continue given the live
/// selection; `None` for every other command.
pub(crate) fn burst_kind(cmd: &Command, selection: Option<&SelectionState>) -> Option<BurstKind> {
    let sel = selection?;
    match cmd {
        /* Without a selection `InsertText` is the Phase-1 append. */
        Command::InsertText { .. } => Some(BurstKind::Typing),
        Command::DeleteAtCaret { forward, by_word } if sel.is_caret() => Some(BurstKind::Delete {
            forward: *forward,
            by_word: *by_word,
        }),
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
        if let Some(picture) = self.nudged_picture(cmd) {
            return Some(BurstKind::Nudge { picture });
        }
        if let Command::EndComposition { commit: true } = cmd {
            let c = self.composition.as_ref()?;
            let typed = !c.text.is_empty() && !c.origin.left && self.selection.is_some();
            return typed.then_some(BurstKind::Typing);
        }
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

    /// Issue #853 — the picture `cmd` nudges: it moves it along one axis and
    /// changes nothing else about it.
    fn nudged_picture(&self, cmd: &Command) -> Option<u64> {
        let Command::SetImageFraming {
            path,
            at,
            framing,
            size: None,
            offset: Some(offset),
            story,
        } = cmd
        else {
            return None;
        };
        if offset.h_emu.is_some() == offset.v_emu.is_some() {
            return None;
        }
        let path = bridge_path_to_engine(path);
        let (hops, io) = self
            .resolve_story_image("SetImageFraming", story, &path, *at)
            .ok()?;
        let engine::InlineKind::Image { framing: now, .. } = &io?.kind else {
            return None;
        };
        if picture_commands::to_bridge_framing(now) != *framing {
            return None;
        }
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(hops, path, at), &mut hasher);
        Some(std::hash::Hasher::finish(&hasher))
    }

    /// Whether `cmd`, a command of `burst`, amends the undo step the burst
    /// before it left.
    pub(crate) fn amends_step(&self, cmd: &Command, burst: Option<BurstKind>) -> bool {
        match cmd {
            Command::EndComposition { commit } => *commit && self.commits_in_its_run(),
            _ => burst.is_some_and(|kind| self.burst_continues(kind)),
        }
    }

    /// Issue #1230 — the typing burst that goes on at the caret: what a
    /// composition that begins here is part of. Over a selection there is
    /// none: what replaces something opens a burst.
    pub(crate) fn typing_run(&self) -> Option<TypingRun> {
        let step = self.undo.current_step()?;
        let revision = self.undo.revision();
        self.burst_continues(BurstKind::Typing)
            .then_some(TypingRun { step, revision })
    }

    /// Issue #1230 — whether the live composition has a text to commit, and
    /// nothing was done since it was begun that is behind its burst.
    pub(crate) fn commits_in_its_run(&self) -> bool {
        let Some(c) = self.composition.as_ref().filter(|c| !c.text.is_empty()) else {
            return false;
        };
        c.origin.run.is_some_and(|run| {
            Some(run.step) == self.undo.current_step() && run.revision == self.undo.revision()
        })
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
            && kind.selection_left(sel, &entry.after)
    }

    /// Issue #1446 — the caret goes to `to` over text that is struck already:
    /// a move, no edit, so there is no step to undo. A key held down over it
    /// is one burst still: it goes on from there, and Redo ends there.
    pub(crate) fn caret_goes_over(&mut self, to: BridgeLogicalPos) -> Event {
        let to = self.with_selection_doc(|d| clamp_pos(d, to));
        self.caret_affinity = CaretAffinity::default();
        self.store_selection(to.clone(), to, None);
        if self.undo.is_coalescing()
            && let Some(after) = self.selection.clone()
            && let Some(step) = self.undo.current_step()
            && let Some(entry) = self.undo_carets.get_mut(&step)
        {
            entry.after = after;
        }
        self.selection_changed()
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
        if breaks && let Some(c) = self.composition.as_mut() {
            c.origin.left = true;
        }
        let step = self.undo.current_step();
        let revision = self.undo.revision();
        let live = self.selection.clone();
        let active = self.active_story.clone();
        let Some(entry) = step.and_then(|id| self.undo_carets.get_mut(&id)) else {
            return;
        };
        if let Some(kind) = burst
            && (step != step_before || continued)
            && *entry.story_after() == active
            && live.is_some_and(|sel| kind.selection_left(&sel, &entry.after))
        {
            entry.burst = Some(OpenBurst { kind, revision });
        } else if burst.is_some() || breaks {
            entry.burst = None;
        }
    }
}
