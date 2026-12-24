//! Issue #345 — the document-protection firewall.
//!
//! When the open document enforces `<w:documentProtection>`
//! (`DocumentTree::protection_mode`), every command's
//! [`bridge::ProtectionClass`] (`crates/bridge/src/meta.rs`, the single
//! source of truth) decides, before dispatch:
//!
//! - `Exempt` — queries, view / selection moves, document replacements
//!   (load / close / recovery), undo / redo: handled normally. One
//!   selection move can be an edit: Tab in a table's last cell appends a
//!   row, and then meets `InsertRow`'s class (issue #745).
//! - a class the mode does not admit ([`bridge::ProtectionClass::
//!   admitted_by`]) — refused with `Event::Error { kind: Protected }`
//!   (plus an assertive `aria-live` announcement); nothing changes.
//! - admitted classes are refined:
//!   - `trackedChanges` forces review mode on: `ToggleTrackChanges
//!     { enabled: false }` is refused, and only what the engine records as
//!     a revision passes: text edits (typing, deletion, Enter, pastes, IME
//!     commits: issue #366), run formatting, and the commands of the class
//!     `Recorded` (issue #814);
//!   - `forms` admits a text edit only inside form-field content
//!     (`DocumentTree::form_region_for_edit`): a block- or run-level
//!     content control, a legacy text form field, an unprotected
//!     section. A text-form-field edit is PERFORMED here
//!     (`fill_form_text_field` keeps the field around what is typed —
//!     the generic path would type outside the caret-atomic field).
//!   - while a header / footer / note / text-box story is active, a class
//!     passes only by [`bridge::ProtectionClass::admitted_in_story_by`]:
//!     `trackedChanges` admits what is recorded there too (issue #368), and a
//!     comment answers to the mode as in the body (it is named by its id,
//!     issue #1166; a NEW one is refused by the story gate). Everything else
//!     non-exempt is refused: story content is never form content.
//!
//! The gate is the engine-side truth; the shell badges the mode
//! (`SelectionChanged.protection`) and toasts the refusal.

use super::*;
use bridge::{ProtectionClass, ProtectionMode};
use engine::{FormEdit, FormRegion, ReviewView};

/// What the forms check needs to know about a text command.
pub(crate) struct TextTarget {
    pub(crate) start: BridgeLogicalPos,
    pub(crate) end: BridgeLogicalPos,
    pub(crate) edit: FormEdit,
    /// The text inserted at `start` (`""` for a pure deletion).
    pub(crate) text: String,
    /// For a collapsed-caret deletion: the range BEFORE the atomic-field
    /// widening (`delete_target_raw`) — a text form field's result is
    /// edited a character at a time, never deleted whole.
    raw_delete: Option<(BridgeLogicalPos, BridgeLogicalPos)>,
}

/// Stands for the text of a rich paste, which its handler reads.
const PASTED: &str = "x";

/// What a text command amounts to before dispatch.
pub(crate) enum TextIntent {
    /// An edit of this shape.
    Edit(TextTarget),
    /// Changes nothing (no composition to commit, nothing to delete at a
    /// document edge, an unresolvable position the handler will refuse
    /// on its own): let the handler answer.
    Inert,
    /// A shape the forms check cannot vouch for (the Phase-1 append path
    /// with no selection at all).
    Unknown,
}

fn protection_label(mode: ProtectionMode) -> &'static str {
    match mode {
        ProtectionMode::ReadOnly => "read-only",
        ProtectionMode::Comments => "comments only",
        ProtectionMode::TrackedChanges => "tracked changes only",
        ProtectionMode::Forms => "filling in forms",
    }
}

impl Engine {
    /// The refusal: a typed error (and an assertive announcement for
    /// screen readers). `why` completes "This document is protected
    /// (<mode>): …".
    fn protection_refusal(&mut self, mode: ProtectionMode, cmd: &Command, why: &str) -> Event {
        let message = format!(
            "This document is protected ({}): {why}",
            protection_label(mode)
        );
        self.announce(AnnouncementPriority::Assertive, message.clone());
        self.end_refused_commit(cmd);
        Event::Error {
            message: format!("{}: {message}", cmd.kind().name()),
            kind: Some(bridge::ErrorKind::Protected),
            command: None,
        }
    }

    /// Issue #1419 — a list the styles make gets its format through them, for
    /// every heading at once, and no record holds what a style says: a document
    /// that takes nothing but recorded changes keeps it. A style that is only
    /// added changes no text.
    pub(crate) fn refuse_restyled(
        &mut self,
        cmd: &Command,
        before: &DocumentTree,
        after: &DocumentTree,
    ) -> Option<Event> {
        let mode = bridge_protection_mode(self.protection_mode()?);
        let says = |(id, was)| after.styles.get(id) != Some(was);
        if mode != ProtectionMode::TrackedChanges || !before.styles.iter().any(says) {
            return None;
        }
        let why = "this change cannot be recorded as a tracked change.";
        Some(self.protection_refusal(mode, cmd, why))
    }

    /// Issue #447 — why a page without a header gets no empty one from a double
    /// click on its margin. One that is there can be entered: it is read there.
    pub(crate) fn new_band_refusal(
        &mut self,
        page: u32,
        area: bridge::HeaderFooterArea,
    ) -> Option<Event> {
        let mode = bridge_protection_mode(self.protection_mode()?);
        let slot = None;
        let cmd = Command::EnterHeaderFooter { page, area, slot };
        let why = "this page has no header or footer here, and none can be added.";
        (mode != ProtectionMode::TrackedChanges).then(|| self.protection_refusal(mode, &cmd, why))
    }

    /// Issue #47 — the page of the Original view is what the document was
    /// before its changes: there is no place in it to type to. `Some`: `cmd`
    /// would, and is refused.
    fn original_view_gate(&mut self, cmd: &Command) -> Option<Event> {
        if self.review.view != ReviewView::Original {
            return None;
        }
        let class = self.in_view(|e| e.protection_class(cmd));
        if class.admitted_in_original_view() {
            return None;
        }
        self.end_refused_commit(cmd);
        Some(self.original_view_refusal(cmd.kind().name()))
    }

    /// The answer to an edit while the original is shown.
    pub(crate) fn original_view_refusal(&mut self, command: &str) -> Event {
        let message =
            "The original is shown, without its changes. Choose another markup view to edit.";
        self.announce(AnnouncementPriority::Assertive, message);
        Event::Error {
            message: format!("{command}: {message}"),
            kind: Some(bridge::ErrorKind::OriginalView),
            command: None,
        }
    }

    /// A refused IME commit must not leave its preview painted.
    fn end_refused_commit(&mut self, cmd: &Command) {
        if matches!(cmd, Command::EndComposition { .. }) && self.take_composition().is_some() {
            let _ = self.render_document(None);
        }
    }

    /// The firewall (see the module docs). `Some(event)` = handled here
    /// (refused, or a form-field edit performed); `None` = dispatch
    /// normally.
    pub(crate) fn protection_gate(&mut self, cmd: &Command) -> Option<Event> {
        if let Some(refused) = self.original_view_gate(cmd) {
            return Some(refused);
        }
        let mode = bridge_protection_mode(self.protection_mode()?);
        let class = self.in_view(|e| e.protection_class(cmd));
        if class == ProtectionClass::Exempt {
            return None;
        }
        if !class.admitted_by(mode) {
            let why = match mode {
                ProtectionMode::ReadOnly => "it can be read but not edited.",
                ProtectionMode::Comments => "only comments can be added.",
                ProtectionMode::TrackedChanges => {
                    "this change cannot be recorded as a tracked change."
                }
                ProtectionMode::Forms => "only form fields and content controls can be edited.",
            };
            return Some(self.protection_refusal(mode, cmd, why));
        }
        /* Issue #845 — "replace all" is not about the story being edited: it
        asks for every match itself, in whatever story it is. */
        let everywhere = matches!(cmd, Command::ReplaceAllMatches { .. });
        if self.story_active() && !everywhere && !class.admitted_in_story_by(mode) {
            return Some(self.protection_refusal(
                mode,
                cmd,
                "this is not available inside headers, footers, notes and text boxes.",
            ));
        }
        match (mode, class) {
            (ProtectionMode::TrackedChanges, _) => {
                /* Every admitted edit must be recorded: review mode is
                forced on (it already is from the load; re-assert). */
                self.tracking_changes = true;
                match cmd {
                    Command::ToggleTrackChanges { enabled: false } => Some(
                        self.protection_refusal(mode, cmd, "Track Changes cannot be turned off."),
                    ),
                    /* Mirrored margins are a setting of the document, which no
                    section's record holds. */
                    Command::SetPageSetup {
                        mirror_margins: Some(on),
                        ..
                    } if *on != self.undo.current().settings.mirror_margins => {
                        Some(self.protection_refusal(
                            mode,
                            cmd,
                            "mirrored margins cannot be recorded as a tracked change.",
                        ))
                    }
                    /* Issue #862 — a control's value is replaced, not marked. */
                    Command::SetControlValue { .. } => Some(self.protection_refusal(
                        mode,
                        cmd,
                        "this change cannot be recorded as a tracked change.",
                    )),
                    /* Issue #894 — so is the link of a picture. */
                    Command::SetLink { .. } | Command::RemoveLink if self.object_is_selected() => {
                        Some(self.protection_refusal(
                            mode,
                            cmd,
                            "this change cannot be recorded as a tracked change.",
                        ))
                    }
                    Command::InsertText { at: None, .. } if self.selection.is_none() => {
                        Some(self.protection_refusal(
                            mode,
                            cmd,
                            "this change cannot be recorded as a tracked change.",
                        ))
                    }
                    _ => None,
                }
            }
            (ProtectionMode::Forms, ProtectionClass::Text) => self.forms_gate(mode, cmd),
            (ProtectionMode::Comments, ProtectionClass::Comment) => None,
            _ => Some(self.protection_refusal(mode, cmd, "this change is not allowed.")),
        }
    }

    /// `forms` protection for a `Text`-class command.
    fn forms_gate(&mut self, mode: ProtectionMode, cmd: &Command) -> Option<Event> {
        let refuse_why = "only form fields and content controls can be edited.";
        /* Issue #845 — a replacement goes INTO the place of the text it
        replaces, so it stays inside the field or control around that. */
        match cmd {
            Command::ReplaceAllMatches { .. } => return None,
            Command::ReplaceMatch { query, replacement } => {
                return (!self.current_match_is_form_content(query, replacement))
                    .then(|| self.protection_refusal(mode, cmd, refuse_why));
            }
            /* Issue #994 — so does a letter that changes case. */
            Command::ChangeCase { .. } => {
                let doc = self.undo.current();
                let edit = FormEdit::Text { inserts: true };
                let inside = |t: &engine::RangeTarget| {
                    let at = |offset| EnginePos {
                        path: t.path.clone(),
                        offset,
                    };
                    doc.form_region_for_edit(&at(t.lo), &at(t.hi), edit)
                        .is_some()
                };
                let allowed = self
                    .case_targets(doc)
                    .is_none_or(|targets| targets.iter().all(inside));
                return (!allowed).then(|| self.protection_refusal(mode, cmd, refuse_why));
            }
            _ => {}
        }
        let target = match self.text_intent(cmd) {
            TextIntent::Inert => return None,
            TextIntent::Unknown => return Some(self.protection_refusal(mode, cmd, refuse_why)),
            TextIntent::Edit(t) => t,
        };
        /* Issue #448 — Space on a selected old check box ticks it: the
        control gate, right behind this one. */
        if target.text == " " && self.space_ticks(&target.start, &target.end) {
            return None;
        }
        let doc = self.undo.current().clone();
        /* A collapsed Backspace / Delete inside a text form field edits
        one character of its result (the generic path widens to the
        whole atomic field). */
        if let Some((rs, re)) = &target.raw_delete
            && let Some(FormRegion::TextField { field }) = doc.form_region_for_edit(
                &to_engine_pos(rs.clone()),
                &to_engine_pos(re.clone()),
                FormEdit::Text { inserts: false },
            )
        {
            return Some(
                self.perform_form_edit(cmd, |e| e.fill_text_field(&doc, rs, re, field, "")),
            );
        }
        let region = doc.form_region_for_edit(
            &to_engine_pos(target.start.clone()),
            &to_engine_pos(target.end.clone()),
            target.edit,
        );
        match region {
            None => Some(self.protection_refusal(mode, cmd, refuse_why)),
            Some(FormRegion::UnprotectedSection | FormRegion::BlockSdt) => None,
            Some(FormRegion::TextField { .. }) if matches!(cmd, Command::PasteHtml { .. }) => {
                Some(self.protection_refusal(mode, cmd, refuse_why))
            }
            Some(FormRegion::TextField { field }) => Some(self.perform_form_edit(cmd, |e| {
                e.fill_text_field(&doc, &target.start, &target.end, field, &target.text)
            })),
            /* Issue #862 — the control gate, right behind this one, knows
            placeholders, check boxes and what a control does not take. */
            Some(FormRegion::RunSdt { .. }) => None,
        }
    }

    /// Perform a form-content edit the generic handler cannot, for `cmd`.
    /// Issue #727 — when `cmd` is an IME commit, the edit IS the commit:
    /// the composition ends exactly as the handler ends it
    /// ([`Engine::take_composition`], so the edit's repaint draws no
    /// preview over the committed text) and commits through
    /// [`Engine::commit_composition_with`] (issue #663: over the selection
    /// it started with; a selection moved while composing stays where it
    /// went).
    pub(crate) fn perform_form_edit(
        &mut self,
        cmd: &Command,
        edit: impl FnOnce(&mut Self) -> Event,
    ) -> Event {
        if matches!(cmd, Command::EndComposition { .. })
            && let Some(c) = self.take_composition()
        {
            return self.commit_composition_with(c, edit);
        }
        edit(self)
    }

    /// `doc` (the body) with `text` typed over `[start, end)`, and where the
    /// text starts, while the document is protected for filling in forms and
    /// that is in a text form field: the edit [`Self::fill_text_field`]
    /// commits. `None` anywhere else.
    pub(crate) fn typed_into_form_field(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        text: &str,
    ) -> Option<(DocumentTree, BridgeLogicalPos)> {
        if self.protection_mode() != Some(engine::ProtectionEdit::Forms) {
            return None;
        }
        let edit = FormEdit::Text {
            inserts: !text.is_empty(),
        };
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        let FormRegion::TextField { field } = doc.form_region_for_edit(&s, &e, edit)? else {
            return None;
        };
        let (out, behind) = doc.fill_form_text_field(&s.path, field, s.offset, e.offset, text)?;
        let start = BridgeLogicalPos {
            path: start.path.clone(),
            offset: behind.saturating_sub(text.len() as u32),
        };
        Some((out, start))
    }

    /// Fill in the text form field `field` of the paragraph `start` sits in
    /// (`[start, end)` → `text`) and commit it as one undo step.
    fn fill_text_field(
        &mut self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        field: usize,
        text: &str,
    ) -> Event {
        let path = bridge_to_engine_path(start.path.clone());
        match doc.fill_form_text_field(&path, field, start.offset, end.offset, text) {
            /* Issue #448 — `<w:maxLength>`. */
            Some((new_doc, _)) if !text.is_empty() && new_doc.form_text_overflows(&path, field) => {
                Event::error_kind(
                    bridge::ErrorKind::FormFieldFull,
                    "form field edit: the field takes no more characters",
                )
            }
            Some((new_doc, caret)) => {
                let caret = BridgeLogicalPos {
                    path: start.path.clone(),
                    offset: caret,
                };
                self.commit_edit(new_doc, caret)
            }
            None => Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "form field edit: the field no longer exists",
            ),
        }
    }

    /// The edit a text-class command will make, resolved the way its
    /// handler resolves it.
    pub(crate) fn text_intent(&mut self, cmd: &Command) -> TextIntent {
        /* Issue #47 — a step beside the caret is the page's: what is judged
        here is what the handler then does. */
        let step = match cmd {
            Command::DeleteAtCaret { forward, by_word } => self.planned_step(*forward, *by_word),
            _ => (None, None),
        };
        let selection_or = |at: BridgeLogicalPos| -> (BridgeLogicalPos, BridgeLogicalPos) {
            match &self.selection {
                Some(s) => ordered(s.anchor.clone(), s.caret.clone()),
                None => {
                    let at = self.with_selection_doc(|d| clamp_pos(d, at));
                    (at.clone(), at)
                }
            }
        };
        let typing = |at: BridgeLogicalPos, text: &str| {
            let (start, end) = selection_or(at);
            /* A double-clicked word keeps the space behind it (#598): the
            edit may stop inside a control the selection leaves. */
            let end = self.with_selection_doc(|d| self.typing_replace_end(d, &start, end, text));
            TextIntent::Edit(TextTarget {
                start,
                end,
                edit: FormEdit::Text {
                    inserts: !text.is_empty(),
                },
                text: text.to_string(),
                raw_delete: None,
            })
        };
        match cmd {
            Command::InsertText { at, text } => {
                match self.resolve_interactive_insert_at(at.clone()) {
                    Some(p) => typing(p, text),
                    None => TextIntent::Unknown,
                }
            }
            /* Issue #663 — the commit replaces the selection the
            composition started with, wherever the live one went since. */
            Command::EndComposition { commit } => match &self.composition {
                Some(c) if *commit && !c.text.is_empty() => {
                    match self.composition_commit_selection(c) {
                        Some(origin) => {
                            let (start, end) = ordered(origin.anchor, origin.caret);
                            TextIntent::Edit(TextTarget {
                                start,
                                end,
                                edit: FormEdit::Text { inserts: true },
                                text: c.text.clone(),
                                raw_delete: None,
                            })
                        }
                        None => TextIntent::Inert,
                    }
                }
                _ => TextIntent::Inert,
            },
            /* Issue #789 — a paste that brings nothing edits nothing
            (`do_paste_plain`), so it must not empty a selected field text. */
            Command::PastePlain { text } if text.is_empty() => TextIntent::Inert,
            Command::PastePlain { text } => {
                let caret = self
                    .selection
                    .as_ref()
                    .map_or_else(|| bpos_top(0, 0), |s| s.caret.clone());
                if text.contains(['\n', '\r']) && self.joins_pasted_lines().is_none() {
                    let (start, end) = selection_or(caret);
                    TextIntent::Edit(TextTarget {
                        start,
                        end,
                        edit: FormEdit::Break,
                        text: String::new(),
                        raw_delete: None,
                    })
                } else {
                    typing(caret, text)
                }
            }
            /* Rich paste may insert paragraphs and tables: only a
            block-level content control can take it, or one that has none
            and gets its text (issue #1120). */
            Command::PasteHtml { .. } => {
                let caret = self
                    .selection
                    .as_ref()
                    .map_or_else(|| bpos_top(0, 0), |s| s.caret.clone());
                if self.joins_pasted_lines().is_some() {
                    return typing(caret, PASTED);
                }
                let (start, end) = selection_or(caret);
                TextIntent::Edit(TextTarget {
                    start,
                    end,
                    edit: FormEdit::Break,
                    text: String::new(),
                    raw_delete: None,
                })
            }
            Command::DeleteRange { range } => {
                match self.resolve_edit_range("DeleteRange", range.clone()) {
                    Ok((start, end)) => TextIntent::Edit(TextTarget {
                        start,
                        end,
                        edit: FormEdit::Text { inserts: false },
                        text: String::new(),
                        raw_delete: None,
                    }),
                    Err(_) => TextIntent::Inert,
                }
            }
            Command::ReplaceRange { range, text } => {
                match self.resolve_edit_range("ReplaceRange", range.clone()) {
                    Ok((start, end)) => TextIntent::Edit(TextTarget {
                        start,
                        end,
                        edit: FormEdit::Text {
                            inserts: !text.is_empty(),
                        },
                        text: text.clone(),
                        raw_delete: None,
                    }),
                    Err(_) => TextIntent::Inert,
                }
            }
            Command::SplitParagraph { at } => {
                let (start, end) = match (&self.selection, at) {
                    (Some(s), _) => ordered(s.anchor.clone(), s.caret.clone()),
                    (None, Some(p)) => match self.resolve_edit_pos("SplitParagraph", p.clone()) {
                        Ok(p) => (p.clone(), p),
                        Err(_) => return TextIntent::Inert,
                    },
                    (None, None) => return TextIntent::Inert,
                };
                TextIntent::Edit(TextTarget {
                    start,
                    end,
                    edit: FormEdit::Break,
                    text: String::new(),
                    raw_delete: None,
                })
            }
            Command::DeleteAtCaret { .. } => {
                let Some(sel) = &self.selection else {
                    return TextIntent::Inert;
                };
                let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
                if start != end {
                    return TextIntent::Edit(TextTarget {
                        start,
                        end,
                        edit: FormEdit::Text { inserts: false },
                        text: String::new(),
                        raw_delete: None,
                    });
                }
                let (raw, step) = step;
                match step {
                    Some(FieldDeleteStep::Delete(start, end)) => TextIntent::Edit(TextTarget {
                        start,
                        end,
                        edit: FormEdit::Text { inserts: false },
                        text: String::new(),
                        raw_delete: raw,
                    }),
                    /* Issue #570 — next to a field the first press only
                    selects it; gate it as the raw step, so a text form
                    field's result (its caret sits at the result's end
                    after filling it in) still loses one character. */
                    Some(FieldDeleteStep::Select(..)) => match raw.clone() {
                        Some((start, end)) => TextIntent::Edit(TextTarget {
                            start,
                            end,
                            edit: FormEdit::Text { inserts: false },
                            text: String::new(),
                            raw_delete: raw,
                        }),
                        None => TextIntent::Inert,
                    },
                    None => TextIntent::Inert,
                }
            }
            /* Issue #862 — a control is form content; the handler refuses a
            locked one and a place without a control. */
            Command::SetControlValue { .. } => TextIntent::Inert,
            _ => TextIntent::Unknown,
        }
    }
}
