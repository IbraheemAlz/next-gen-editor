//! Issue #1340 — `Command::ConvertNotes`: which notes it is about, and where
//! the caret stands afterwards. What a conversion does is the model's
//! (`engine::note_convert`).

use super::note_nav::MARK;
use super::*;
use bridge::NotesToConvert;
use engine::{ConvertedNotes, NoteAnchor, NoteKind, StoryRef, StoryRoot};
use std::collections::HashSet;

const NAME: &str = "ConvertNotes";

impl StoryTarget {
    /// The note that is open.
    fn open_note(&self) -> Option<NoteAnchor> {
        match self {
            StoryTarget::Note { kind, id, .. } => Some(NoteAnchor::to_note(*kind, *id)),
            _ => None,
        }
    }
}

impl Engine {
    pub(crate) fn do_convert_notes(&mut self, notes: NotesToConvert) -> Event {
        /* Issue #728 — a composition commits in the note it is in. */
        self.flush_composition_for_story_switch();
        let open = self.active_story.open_note();
        let doc = self.undo.current();
        let asked: HashSet<NoteAnchor> = match notes {
            NotesToConvert::This => match open.or_else(|| Some(self.reference_at_caret()?.1)) {
                Some(note) => HashSet::from([note]),
                None => {
                    return Event::error_kind(
                        bridge::ErrorKind::NoSuchTarget,
                        format!("{NAME}: no note at the caret"),
                    );
                }
            },
            NotesToConvert::Footnotes => doc.notes_referred_to(NoteKind::Footnote),
            NotesToConvert::Endnotes => doc.notes_referred_to(NoteKind::Endnote),
            NotesToConvert::All => doc.all_note_reference_anchors(),
        };
        let date = self.tracking_changes.then(|| self.current_review_date());
        let made = doc.try_convert_notes(&asked, self.review_stamp(date.as_deref()));
        let ConvertedNotes {
            doc, now, inserted, ..
        } = match made {
            Ok(Some(made)) => made,
            Ok(None) if asked.is_empty() => return self.selection_changed(),
            Ok(None) => {
                return Event::error_kind(
                    bridge::ErrorKind::NoSuchTarget,
                    format!("{NAME}: every reference is struck already"),
                );
            }
            Err(_) => {
                let why = engine::content_control::ControlRefusal::ContentLocked;
                return self.refuse_control_edit(NAME, None, why);
            }
        };
        let said = match (now.len(), now.keys().next().map(|note| note.kind)) {
            (1, Some(NoteKind::Footnote)) => "Footnote converted to an endnote".to_string(),
            (1, _) => "Endnote converted to a footnote".to_string(),
            (n, _) => format!("{n} notes converted"),
        };
        self.announce(AnnouncementPriority::Polite, said);
        let story = self.story_history();
        let on_a_page = self.laid_out_caret().is_some();
        self.push_edit(doc);
        self.invalidate_layout_snapshot();
        self.step_over(&inserted);
        self.pending_format = None;
        let open = open.and_then(|note| now.get(&note));
        if let (Some(note), StoryTarget::Note { kind, id, .. }) = (open, &mut self.active_story) {
            *kind = note.kind;
            *id = note.id as i32;
        }
        /* A mark in front of it moves the open text box. */
        self.story_validity_guard(story.as_ref());
        self.dirty.invalidate(full_page_rect(self.scale()));
        /* Issue #1332 — notes that come to the foot of the pages push the
        caret's line behind those laid out so far. */
        let caret = self.selection.as_ref().map(|s| s.caret.clone());
        if let Some(caret) = caret.filter(|_| on_a_page)
            && let Err(e) = self.lazy_nav_reach_pos(&caret)
        {
            return *e;
        }
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        match open {
            Some(note) => self.follow_open_note(*note),
            None => self.selection_changed(),
        }
    }

    /// The marks review mode put in lie in front of what was behind them.
    fn step_over(&mut self, inserted: &[(StoryRef, engine::LogicalPos)]) {
        let shown = self.active_story.part().unwrap_or_else(StoryRef::body);
        let behind = |sel: &mut SelectionState, at: &engine::LogicalPos| {
            let path = engine_to_bridge_path(at.path.clone());
            for pos in [&mut sel.anchor, &mut sel.caret] {
                if pos.path == path && pos.offset >= at.offset {
                    pos.offset += MARK;
                }
            }
        };
        for (story, at) in inserted {
            if *story == shown {
                if let Some(sel) = &mut self.selection {
                    behind(sel, at);
                }
            } else if story.is_body()
                && let Some(sel) = &mut self.stashed_body_selection
            {
                behind(sel, at);
            }
        }
    }

    /// The open note stands on another page now: at the foot of the one with
    /// its reference, or behind the text.
    fn follow_open_note(&mut self, note: NoteAnchor) -> Event {
        if self.layout_cfg.is_none() {
            return self.selection_changed();
        }
        let laid_out = self.lazy_layout.min_target_y;
        let story = StoryRef::of(StoryRoot::Note(note.kind, note.id as i32));
        if let Ok(Some(find_replace::StoryEntry::Note {
            page: on, block, ..
        })) = self.story_entry(&story)
            && let StoryTarget::Note {
                page,
                section_block,
                ..
            } = &mut self.active_story
        {
            *page = on;
            *section_block = block;
        }
        let reply = self.selection_changed();
        let caret = self.selection.as_ref().map(|s| s.caret.clone());
        self.arrived(&caret.unwrap_or_else(|| bpos_top(0, 0)), laid_out, reply)
    }
}
