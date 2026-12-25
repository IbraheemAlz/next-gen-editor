//! Issue #133 — from a reference to its note and back: Ctrl+F8 and Escape as in
//! Word for the web, a double-click on either mark, the Close button.

use super::*;
use engine::{StoryRef, StoryRoot};

/// What a mark takes of its paragraph's text.
pub(crate) const MARK: u32 = '\u{FFFC}'.len_utf8() as u32;

/// The most characters of a note its tip shows.
const TIP_CHARS: usize = 600;

/// The note whose reference stands at `offset` of `p`.
pub(crate) fn reference_at(p: &engine::Paragraph, offset: u32) -> Option<engine::NoteAnchor> {
    let object = p.inline_objects.iter().find(|o| o.at == offset)?;
    object.kind.note_reference()
}

impl Engine {
    /// `Command::GoToNote`: into the note whose reference is selected or beside
    /// the caret (the one in front of it first), and from a note back behind
    /// its reference. Anywhere else nothing moves.
    pub(crate) fn do_go_to_note(&mut self) -> Event {
        /* Issue #728 — a composition commits in the story it is in. */
        self.flush_composition_for_story_switch();
        match self.active_story {
            StoryTarget::Note { kind, id, .. } => self.leave_note(engine::NoteAnchor {
                kind,
                id: id as u32,
            }),
            StoryTarget::Body => match self.reference_at_caret() {
                Some((mark, anchor)) => self.open_note(mark, anchor),
                None => self.selection_changed(),
            },
            _ => self.selection_changed(),
        }
    }

    /// What a pointer resting on the reference to `anchor` is shown.
    /// Nothing when the file has no such note.
    pub(crate) fn note_tip(&mut self, anchor: engine::NoteAnchor) -> String {
        if self.undo.current().note_story(anchor).is_none() {
            return String::new();
        }
        let note = StoryTarget::Note {
            kind: anchor.kind,
            id: anchor.id as i32,
            page: 0,
            section_block: 0,
        };
        let active = std::mem::replace(&mut self.active_story, note);
        let doc = self.selection_doc();
        let shown = self.as_shown(&doc, self.active_story.part().as_ref(), None);
        let text = shown.unwrap_or(doc).to_plain_text();
        self.active_story = active;
        let text = text.trim();
        match text.char_indices().nth(TIP_CHARS) {
            Some((end, _)) => format!("{}…", text[..end].trim_end()),
            None => text.to_owned(),
        }
    }

    /// The mark under a double-click is followed; `None` when it is a word.
    /// The other end is seldom where the pointer is, so the view goes along.
    pub(crate) fn follow_note_mark(&mut self, geom: &[LineGeom], at: BridgePoint) -> Option<Event> {
        let mut evt = self.followed_mark(geom, at)?;
        if let Event::SelectionChanged { reveal_caret, .. } = &mut evt {
            *reveal_caret = true;
        }
        Some(evt)
    }

    fn followed_mark(&mut self, geom: &[LineGeom], at: BridgePoint) -> Option<Event> {
        let (path, WordTarget::Char(offset)) = word_target_geom(geom, at.x, at.y) else {
            return None;
        };
        let engine_path = bridge_to_engine_path(path.clone());
        match self.active_story {
            StoryTarget::Body => {
                let p = self.undo.current().paragraph_at_path(&engine_path)?;
                let anchor = reference_at(p, offset)?;
                Some(self.open_note(BridgeLogicalPos { path, offset }, anchor))
            }
            StoryTarget::Note { .. } => {
                let own = self.with_selection_doc(|d| {
                    let p = d.paragraph_at_path(&engine_path)?;
                    let mut objects = p.inline_objects.iter();
                    let object = objects.find(|o| o.at == offset)?;
                    Some(matches!(
                        object.kind,
                        engine::InlineKind::NoteSelfRef { .. }
                    ))
                });
                (own == Some(true)).then(|| self.do_go_to_note())
            }
            _ => None,
        }
    }

    pub(crate) fn reference_at_caret(&self) -> Option<(BridgeLogicalPos, engine::NoteAnchor)> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let path = bridge_to_engine_path(start.path.clone());
        let before = start.offset.checked_sub(MARK).filter(|_| start == end);
        self.with_selection_doc(|doc| {
            let p = doc.paragraph_at_path(&path)?;
            before.into_iter().chain([start.offset]).find_map(|offset| {
                let path = start.path.clone();
                Some((BridgeLogicalPos { path, offset }, reference_at(p, offset)?))
            })
        })
    }

    /// Where the body's text goes on behind the first reference to `anchor`.
    fn behind_reference(&self, anchor: engine::NoteAnchor) -> Option<BridgeLogicalPos> {
        let mut found = None;
        engine::for_each_paragraph_nested(self.undo.current().blocks.iter(), &mut |path, p| {
            if found.is_none() {
                let mut objects = p.inline_objects.iter();
                let mark = objects.find(|o| o.kind.note_reference() == Some(anchor));
                found = mark.map(|o| BridgeLogicalPos {
                    path: engine_to_bridge_path(path),
                    offset: o.at + MARK,
                });
            }
        });
        found
    }

    fn caret_to(&mut self, at: &BridgeLogicalPos) -> Event {
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        self.do_set_selection(range, at.clone())
    }

    fn open_note(&mut self, mark: BridgeLogicalPos, anchor: engine::NoteAnchor) -> Event {
        let laid_out = self.lazy_layout.min_target_y;
        let note = StoryRef::of(StoryRoot::Note(anchor.kind, anchor.id as i32));
        /* An endnote may stand on a page that is not laid out yet. */
        match self.story_entry(&note) {
            Err(e) => return *e,
            Ok(None) => return self.selection_changed(),
            Ok(Some(entry)) => {
                self.caret_to(&BridgeLogicalPos {
                    offset: mark.offset + MARK,
                    ..mark
                });
                self.enter_story(entry);
            }
        }
        let reply = self.selection_changed();
        let caret = self.selection.as_ref().map(|s| s.caret.clone());
        self.arrived(&caret.unwrap_or_else(|| bpos_top(0, 0)), laid_out, reply)
    }

    /// Back to the text: behind the reference, or where the body's caret was
    /// when no reference is left.
    fn leave_note(&mut self, anchor: engine::NoteAnchor) -> Event {
        let laid_out = self.lazy_layout.min_target_y;
        self.exit_story_to_body();
        self.announce(AnnouncementPriority::Polite, "Returned to document body");
        match self.behind_reference(anchor) {
            None => self.selection_changed(),
            Some(at) => {
                let reply = self.caret_to(&at);
                self.arrived(&at, laid_out, reply)
            }
        }
    }
}
