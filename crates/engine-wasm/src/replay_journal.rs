//! Issues #708 / #712 — a crash-recovery journal that replays WITHOUT
//! layout, and an honest count of what the replay did.
//!
//! Recovery (issue #85) restores a base snapshot and replays the logged
//! tail through `apply` on an engine with no layout: the layout config is
//! stashed for the replay and the recovered worker has loaded no font yet.
//! A command whose effect is resolved against the LAID-OUT document — a
//! click's pixel point, an Up / Down walk over the line geometry, the page
//! a header band belongs to — answered `NotReady` there and left the caret
//! where it was, so the caret-relative edits after it replayed at the
//! stale caret, and the recovery reported itself clean.
//!
//! * The journal now records such a command RESOLVED
//!   ([`Engine::journal_entry`], classified once by
//!   `bridge::CommandMeta::journal`): the selection session it left
//!   ([`SelectionSession`], replayed by `Command::RestoreSelection`), or
//!   for a band entry the band it resolved (`EnterHeaderFooter.slot`; the
//!   two header switches enter the open band again, issue #750).
//! * The replay counts every tail command into exactly one bucket
//!   ([`ReplayOutcome`]): applied, refused by an argument guard (#503),
//!   dependent on the layout it does not have ([`LayoutAudit`] — a raw
//!   pointer command from an older journal, a field update or table of
//!   contents that reads page numbers: a degraded recovery the shell
//!   shows), or skipped (an error that changed nothing — the live session
//!   got the same answer).

use super::*;
use crate::review_view::view_from_wire;
use std::cell::Cell;
use std::rc::Rc;

/// Issue #708 — everything a selection move can change: the selection
/// itself, the active story (a click into a text box or a note band
/// enters it, a click outside leaves it) with the body selection stashed
/// behind it, the armed sticky style (a move drops it), the #489 mark
/// selection, the #615 placed ends of a selection snapped to whole table
/// rows, the BiDi caret affinity and the #555 line hint. Encoded in
/// the engine's own versioned envelope (`engine::snapshot`, every field
/// `#[serde(default)]`), so an entry written by an older engine still
/// reads.
#[derive(Default, ::serde::Serialize, ::serde::Deserialize)]
#[serde(default)]
pub(crate) struct SelectionSession {
    selection: Option<SelectionState>,
    stashed_body_selection: Option<SelectionState>,
    active_story: StoryTarget,
    pending_format: Option<TypingFormat>,
    mark_selection: Option<(BridgeLogicalPos, BridgeLogicalPos)>,
    /// Issue #1195 — [`MarkSelection::by_paragraphs`] of it.
    marked_paragraphs: bool,
    /// [`Engine::word_selection`]. `None` in an older journal.
    word_selection: Option<(BridgeLogicalPos, BridgeLogicalPos)>,
    /// Issue #1490 — [`Engine::pressed_box`], for the tick that follows as
    /// sent when the button comes up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pressed_box: Option<content_controls::PressedBox>,
    caret_affinity: CaretAffinity,
    caret_line_hint: LineHint,
    /// Issue #615 — [`Engine::placed_ends`] while they are live: the next
    /// extension replayed AS SENT (`ExtendSelection`, `SetSelection`'s
    /// echo rule) moves from them, exactly as the live one did. The
    /// revision and story they were placed in are not journalled: the
    /// replayed engine's undo revision counts differently, so a restore
    /// re-stamps them with its own.
    placed_ends: Option<JournalPlacedEnds>,
    /// Issue #47 — how the page showed changes: going to one shows them all.
    /// `None` in an older journal: as it is.
    markup_view: Option<bridge::MarkupView>,
    /// Issue #1040 — [`Engine::match_gone_to`], for the `ReplaceMatch` that
    /// follows as sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    match_gone_to: Option<current_match::MatchGoneTo>,
}

/// Issue #615 — the journalled part of a live [`PlacedEnds`]: the snapped
/// selection they produced and the ends as placed.
#[derive(::serde::Serialize, ::serde::Deserialize)]
pub(crate) struct JournalPlacedEnds {
    shown: (BridgeLogicalPos, BridgeLogicalPos),
    anchor: BridgeLogicalPos,
    caret: BridgeLogicalPos,
}

/// Issue #708 — layout requests that could not be served (no layout
/// config or no font: a crash-recovery replay), counted at the ONE place
/// layout reads its config (`Engine::build_pages_pass`) and split by
/// whether a display scope ([`Engine::display_scope`]: painting, the
/// reply's caret geometry, a story's display-only anchor page) was open.
/// A refusal outside every display scope means the command's EFFECT
/// needed the layout.
#[derive(Default)]
pub(crate) struct LayoutAudit {
    display_depth: Cell<u32>,
    effect_refusals: Cell<u32>,
    display_refusals: Cell<u32>,
}

/// The two refusal counters at one moment ([`LayoutAudit::counts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AuditCounts {
    pub(crate) effect: u32,
    pub(crate) display: u32,
}

impl LayoutAudit {
    /// A layout request could not be served.
    pub(crate) fn note_refusal(&self) {
        let counter = if self.display_depth.get() > 0 {
            &self.display_refusals
        } else {
            &self.effect_refusals
        };
        counter.set(counter.get().saturating_add(1));
    }

    pub(crate) fn counts(&self) -> AuditCounts {
        AuditCounts {
            effect: self.effect_refusals.get(),
            display: self.display_refusals.get(),
        }
    }
}

/// RAII marker of a display scope; layout refusals inside it are display
/// refusals. Holds its own `Rc` so the engine stays mutably borrowable
/// while it is open (painting is `&mut self`).
pub(crate) struct DisplayScope(Rc<LayoutAudit>);

impl Drop for DisplayScope {
    fn drop(&mut self) {
        let depth = &self.0.display_depth;
        depth.set(depth.get().saturating_sub(1));
    }
}

/// Issues #708 / #712 — what one replayed tail command did; every command
/// lands in exactly one bucket of `Event::Recovered`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReplayOutcome {
    /// It took effect (`applied_commands`).
    Applied,
    /// An argument guard refused it (`refused_commands`, issue #503).
    Refused,
    /// It may change the document or the selection and its effect needed
    /// the layout the replay does not have (`layout_dependent_commands`):
    /// its replayed result may differ from the live one. An Undo or a Redo to
    /// a document the base does not hold counts there too
    /// (`steps_outside.rs`, issues #1427 / #1428).
    LayoutDependent,
    /// It answered an error and changed nothing (`skipped_commands`): the
    /// live session got the same refusal, or a view-only command found no
    /// layout. Nothing is lost.
    Skipped,
}

/// Issue #712 — classify one replayed command (pure, unit-tested).
///
/// * `effect` / `display`: the layout refusals its effect / its display
///   (paint, reply geometry) ran into;
/// * `changed`: whether the document, the selection, the active story or
///   the document name moved.
///
/// A reply-stage `NotReady` — the command took effect, then its reply
/// could not describe the new caret without layout — is an applied
/// command, not a refusal.
pub(crate) fn classify_replay(
    meta: &bridge::CommandMeta,
    reply: &Event,
    effect: u32,
    display: u32,
    changed: bool,
) -> ReplayOutcome {
    if effect > 0 && (meta.mutates_doc || meta.moves_selection) {
        return ReplayOutcome::LayoutDependent;
    }
    let Event::Error { kind, .. } = reply else {
        return ReplayOutcome::Applied;
    };
    if changed || (display > 0 && *kind == Some(bridge::ErrorKind::NotReady)) {
        return ReplayOutcome::Applied;
    }
    match kind {
        Some(bridge::ErrorKind::OutOfRange | bridge::ErrorKind::InvalidArgument) => {
            ReplayOutcome::Refused
        }
        _ => ReplayOutcome::Skipped,
    }
}

/// What `changed` compares across one replayed command: the document
/// revision (`mutation_seq` moves with every document change, a load
/// included), the selection, the active story and the document name.
#[derive(PartialEq)]
pub(crate) struct ReplayStateKey {
    mutation_seq: u64,
    selection: Option<SelectionState>,
    active_story: StoryTarget,
    document_name: Option<String>,
}

/// Issue #708 / #745 — the inputs of a `Resolved` kind that read NO
/// layout and are journalled as sent: a cell step
/// (`MoveCaret { NextCell | PrevCell }`, what Tab means in a table) walks
/// the table's cells in the document tree (`cell_tab_step`), and NextCell
/// in the table's last cell APPENDS a row: a document edit that a
/// selection session cannot carry. As sent, the replay steps (and
/// appends) exactly as the live session did.
fn replays_as_sent(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::MoveCaret {
            direction: MoveDirection::NextCell | MoveDirection::PrevCell,
            ..
        }
    )
}

impl Engine {
    /// Whether `reply` says that its command did nothing. A replay has no
    /// pages: there one that was carried out answers `NotReady` as well.
    pub(crate) fn is_refusal(&self, reply: &Event) -> bool {
        let Event::Error { kind, .. } = reply else {
            return false;
        };
        !(self.replaying && *kind == Some(bridge::ErrorKind::NotReady))
    }

    /// Open a display scope (see [`LayoutAudit`]); closed when the
    /// returned guard drops.
    pub(crate) fn display_scope(&self) -> DisplayScope {
        let depth = &self.layout_audit.display_depth;
        depth.set(depth.get().saturating_add(1));
        DisplayScope(self.layout_audit.clone())
    }

    pub(crate) fn replay_state_key(&self) -> ReplayStateKey {
        ReplayStateKey {
            mutation_seq: self.mutation_seq,
            selection: self.selection.clone(),
            active_story: self.active_story.clone(),
            document_name: self.document_name.clone(),
        }
    }

    /// The live selection session (see [`SelectionSession`]).
    fn selection_session(&self) -> SelectionSession {
        SelectionSession {
            selection: self.selection.clone(),
            stashed_body_selection: self.stashed_body_selection.clone(),
            active_story: self.active_story.clone(),
            pending_format: self.pending_format.clone(),
            mark_selection: self.mark_selection.as_ref().map(|m| m.ends.clone()),
            marked_paragraphs: self
                .mark_selection
                .as_ref()
                .is_some_and(|m| m.by_paragraphs),
            word_selection: self.word_selection.clone(),
            pressed_box: self.pressed_box.clone(),
            caret_affinity: self.caret_affinity,
            caret_line_hint: self.caret_line_hint,
            placed_ends: self.live_placed_ends().map(|p| JournalPlacedEnds {
                shown: p.shown.clone(),
                anchor: p.anchor.clone(),
                caret: p.caret.clone(),
            }),
            markup_view: Some(self.markup_view()),
            match_gone_to: self.match_gone_to().cloned(),
        }
    }

    /// Issue #708 — the command the event log records for `cmd`, which
    /// the engine has JUST applied (`ok`: it did not answer an error).
    /// The ONE place a command's journal form is decided, from
    /// `bridge::CommandMeta::journal`:
    ///
    /// * `AsSent` — `cmd` itself, and so is a `Resolved` kind's input that
    ///   reads no layout ([`replays_as_sent`]: a cell step, which may
    ///   append a row);
    /// * `Named` — `cmd` with the font it picks by name (issue #430);
    /// * `Step` — `cmd` when there was a step to take, the end of the
    ///   composition it only took back (issue #1230), else the selection
    ///   (issue #1428);
    /// * `Resolved` — what the command resolved against the layout: a
    ///   band entry that succeeded is journalled with the band it entered
    ///   (`EnterHeaderFooter.slot`: the replay must materialize a blank
    ///   chain's part exactly as the live entry did, which a selection
    ///   alone cannot); a drop cap (issue #865) with the size its letter
    ///   came to (the replay has no fonts to measure); a picture taken out of
    ///   the line of text (issue #137) with its place; page numbers (issue
    ///   #1050) with the kind of page they went to; the two commands that
    ///   bring a password (issue #447) with what became of it;
    ///   every other one — and a refused one, whose state
    ///   is unchanged — as the selection session it left
    ///   (`Command::RestoreSelection`).
    pub(crate) fn journal_entry_for(&self, cmd: &Command, ok: bool) -> Command {
        match cmd.meta().journal {
            bridge::JournalForm::AsSent => return cmd.clone(),
            bridge::JournalForm::Named => return self.with_named_font(cmd.clone()),
            bridge::JournalForm::Resolved if replays_as_sent(cmd) => return cmd.clone(),
            bridge::JournalForm::Step if self.commit_carets.given_up => {
                return Command::EndComposition { commit: false };
            }
            bridge::JournalForm::Step if self.undo.stepped() => return cmd.clone(),
            bridge::JournalForm::Resolved | bridge::JournalForm::Step => {}
        }
        if ok
            && let Command::EnterHeaderFooter { page, area, .. } = cmd
            && let Some(slot) = self.entered_band_slot(*page, *area)
        {
            return Command::EnterHeaderFooter {
                page: *page,
                area: *area,
                slot: Some(slot),
            };
        }
        /* Issue #750 — the band an open header went to; `None` in the text,
        where the switch reads no layout. */
        if ok && let Command::SetTitlePage { enabled, .. } = *cmd {
            let slot = self.open_band_slot();
            return Command::SetTitlePage { enabled, slot };
        }
        if ok && let Command::SetEvenOddHeaders { enabled, .. } = *cmd {
            let slot = self.open_band_slot();
            return Command::SetEvenOddHeaders { enabled, slot };
        }
        if ok && let Some(measured) = self.measured_drop_cap(cmd) {
            return measured;
        }
        if ok
            && let Command::InsertPageNumbers {
                area,
                place,
                with_count,
                ..
            } = *cmd
        {
            return Command::InsertPageNumbers {
                area,
                place,
                with_count,
                role: Some(hf_role_to_bridge(self.numbered_role)),
            };
        }
        /* Issue #447 — without the password. */
        if ok && let Some(entry) = self.protection_journal_entry(cmd) {
            return entry;
        }
        /* Issue #47 — the change that was at hand. */
        if ok && let Some(decided) = self.decided_changes(cmd) {
            return decided;
        }
        /* Issue #137 — where a picture stood that now floats. */
        if let Some(entry) = self.wrap_journal_entry(cmd) {
            return entry;
        }
        /* Issue #864 — Distribute / AutoFit work from the laid-out sizes. */
        if let Some(entry) = self.table_journal_entry(cmd) {
            return entry;
        }
        /* Issue #1175 — and so does a line that was dragged. */
        if let Some(entry) = self.dragged_line_entry(cmd) {
            return entry;
        }
        /* Issue #1239 — text that was dragged says where it went. */
        if ok && let Some(entry) = self.drop_journal_entry(cmd) {
            return entry;
        }
        match engine::snapshot::encode(&self.selection_session()) {
            Ok(state) => Command::RestoreSelection { state },
            /* Unreachable for plain data; never lose the command. */
            Err(_) => cmd.clone(),
        }
    }

    /// The `(section, role)` of the band being edited when it is the
    /// `area` band anchored on `page` (what a successful
    /// `EnterHeaderFooter { page, area }` leaves).
    fn entered_band_slot(
        &self,
        page: u32,
        area: bridge::HeaderFooterArea,
    ) -> Option<bridge::HeaderFooterSlot> {
        let entered = match &self.active_story {
            StoryTarget::Header { page: p, .. } => {
                *p == page && area == bridge::HeaderFooterArea::Header
            }
            StoryTarget::Footer { page: p, .. } => {
                *p == page && area == bridge::HeaderFooterArea::Footer
            }
            _ => false,
        };
        entered.then(|| self.open_band_slot())?
    }

    /// The `(section, role)` of the band being edited.
    fn open_band_slot(&self) -> Option<bridge::HeaderFooterSlot> {
        let (StoryTarget::Header {
            section_block,
            role,
            ..
        }
        | StoryTarget::Footer {
            section_block,
            role,
            ..
        }) = &self.active_story
        else {
            return None;
        };
        Some(bridge::HeaderFooterSlot {
            section_block: *section_block,
            role: hf_role_to_bridge(*role),
        })
    }

    /// Issue #708 — `Command::RestoreSelection`: put back a journalled
    /// selection session. The bytes are untrusted (they went through
    /// IndexedDB): an unreadable envelope is refused with nothing changed,
    /// a readable one is validated exactly like a restored snapshot's
    /// selection ([`Engine::revalidate_selection_session`]: a story that no
    /// longer resolves exits to the body, every position is clamped) and
    /// its sticky style held to Word's size bounds (#503). A session in
    /// another story than the live one is a story SWITCH: an open IME
    /// composition is committed into its own story first, as every live
    /// switch does (issue #728, `flush_composition_for_story_switch`).
    pub(crate) fn do_restore_selection(&mut self, state: &[u8]) -> Event {
        let mut session = match engine::snapshot::decode::<SelectionSession>(state) {
            Ok(decoded) => decoded.payload,
            Err(e) => {
                return Event::error_kind(
                    bridge::ErrorKind::InvalidArgument,
                    format!("RestoreSelection: unreadable selection session ({e})"),
                );
            }
        };
        if let Some(pending) = session.pending_format.as_mut() {
            engine::repair_span_style_sizes(&mut pending.patch);
        }
        /* Issue #728 — the live command switched the edited story while a
        composition was open (a click into a text box / note band or back
        out of it): it committed the composition into ITS OWN story first,
        as one undo step, and left the `composition_flushed` tombstone for
        the trailing `EndComposition`. The journal replays the same switch
        through the same rule, after the envelope was found readable (a
        refused restore changes nothing, #341). */
        if self.composition.is_some() && session.active_story.part() != self.active_story.part() {
            self.flush_composition_for_story_switch();
        }
        if let Some(view) = session.markup_view.map(view_from_wire)
            && view != self.review.view
        {
            self.switch_view(view);
        }
        self.selection = session.selection;
        self.stashed_body_selection = session.stashed_body_selection;
        self.active_story = session.active_story;
        self.pending_format = session.pending_format;
        self.mark_selection = session.mark_selection.map(|ends| MarkSelection {
            ends,
            by_paragraphs: session.marked_paragraphs,
        });
        self.word_selection = session.word_selection;
        self.pressed_box = session.pressed_box;
        self.caret_affinity = session.caret_affinity;
        self.caret_line_hint = session.caret_line_hint;
        self.revalidate_selection_session();
        /* Issue #615 — re-stamped in this engine's revision and story,
        clamped like every journalled position, and kept only while the
        validated selection is still the snapped form they produced. */
        self.placed_ends = session.placed_ends.map(|p| {
            let (anchor, caret) =
                self.with_selection_doc(|d| (clamp_pos(d, p.anchor), clamp_pos(d, p.caret)));
            PlacedEnds {
                shown: p.shown,
                revision: self.undo.revision(),
                story: self.active_story.clone(),
                anchor,
                caret,
            }
        });
        if self.live_placed_ends().is_none() {
            self.placed_ends = None;
        }
        self.find.gone_to = session.match_gone_to;
        self.selection_changed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(kind: bridge::ErrorKind) -> Event {
        Event::error_kind(kind, "x")
    }

    /// Issue #712 — every outcome of the classification, on the metadata of
    /// real commands.
    #[test]
    fn replay_outcomes_are_classified_once() {
        use ReplayOutcome as O;
        let edit = bridge::CommandKind::InsertText.meta();
        let select = bridge::CommandKind::PlaceCaretAtPoint.meta();
        let view = bridge::CommandKind::ExpandLayout.meta();
        let ok = Event::Pong;
        let not_ready = error(bridge::ErrorKind::NotReady);
        /* Took effect. */
        assert_eq!(classify_replay(edit, &ok, 0, 0, true), O::Applied);
        assert_eq!(classify_replay(view, &ok, 0, 0, false), O::Applied);
        /* Took effect, then the reply found no layout to draw it with. */
        assert_eq!(classify_replay(edit, &not_ready, 0, 1, true), O::Applied);
        assert_eq!(classify_replay(select, &not_ready, 0, 1, false), O::Applied);
        /* A post-commit reply error of another kind. */
        assert_eq!(
            classify_replay(edit, &error(bridge::ErrorKind::NoSelection), 0, 0, true),
            O::Applied
        );
        /* The effect itself needed the layout: a raw click, a TOC. */
        assert_eq!(
            classify_replay(select, &not_ready, 1, 0, false),
            O::LayoutDependent
        );
        assert_eq!(classify_replay(edit, &ok, 1, 1, true), O::LayoutDependent);
        /* A view command's layout need loses nothing. */
        assert_eq!(classify_replay(view, &not_ready, 1, 0, false), O::Skipped);
        /* Guard refusals (#503). */
        for kind in [
            bridge::ErrorKind::OutOfRange,
            bridge::ErrorKind::InvalidArgument,
        ] {
            assert_eq!(classify_replay(edit, &error(kind), 0, 0, false), O::Refused);
        }
        /* A deterministic refusal the live session got too. */
        assert_eq!(
            classify_replay(edit, &error(bridge::ErrorKind::Protected), 0, 0, false),
            O::Skipped
        );
        /* `NotReady` with no display refusal and no change is not applied. */
        assert_eq!(classify_replay(edit, &not_ready, 0, 0, false), O::Skipped);
    }

    #[test]
    fn display_scopes_nest_and_split_the_refusals() {
        let e = assemble_engine(None, None);
        e.layout_audit.note_refusal();
        {
            let _outer = e.display_scope();
            e.layout_audit.note_refusal();
            {
                let _inner = e.display_scope();
                e.layout_audit.note_refusal();
            }
            e.layout_audit.note_refusal();
        }
        e.layout_audit.note_refusal();
        assert_eq!(
            e.layout_audit.counts(),
            AuditCounts {
                effect: 2,
                display: 3
            }
        );
    }

    /// An unreadable session is refused and changes nothing.
    #[test]
    fn an_unreadable_session_is_refused() {
        let mut e = tests_support_engine();
        let before = e.replay_state_key();
        let evt = e.do_restore_selection(b"not an envelope");
        assert!(
            matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::InvalidArgument),
                    ..
                }
            ),
            "{evt:?}"
        );
        assert!(before == e.replay_state_key());
    }

    fn tests_support_engine() -> Engine {
        crate::tests::test_engine_with_doc(DocumentTree::from_text("alpha beta"))
    }
}
