//! Cross-references (issue #866): what the caret can refer to, inserting a
//! reference, and bringing all of them up to date. What a reference is and
//! shows is `engine::references`.

use super::*;
use bridge::{ErrorKind, ReferenceContent as Content, ReferenceKind as Kind};
use engine::{ReferenceEnv, ReferenceKind, ReviewStamp};

fn content_from_wire(content: Content) -> engine::ReferenceContent {
    use engine::ReferenceContent as To;
    match content {
        Content::Text => To::Text,
        Content::Number => To::Number,
        Content::NumberAlone => To::NumberAlone,
        Content::FullNumber => To::FullNumber,
        Content::Page => To::Page,
        Content::Position => To::Position,
        Content::LabelAndNumber => To::LabelAndNumber,
        Content::CaptionText => To::CaptionText,
        Content::NoteNumber => To::NoteNumber,
        Content::NoteMark => To::NoteMark,
    }
}

impl Engine {
    /// `Command::GetReferenceTargets`.
    pub(crate) fn do_get_reference_targets(&self) -> Event {
        let doc = self.undo.current();
        let targets = doc.reference_targets(&self.painted_note_markers(doc));
        Event::ReferenceTargets {
            targets: targets
                .into_iter()
                .map(|t| {
                    let (kind, label) = match t.kind {
                        ReferenceKind::NumberedItem => (Kind::NumberedItem, None),
                        ReferenceKind::Heading => (Kind::Heading, None),
                        ReferenceKind::Footnote => (Kind::Footnote, None),
                        ReferenceKind::Endnote => (Kind::Endnote, None),
                        ReferenceKind::Caption(label) => (Kind::Caption, Some(label)),
                    };
                    bridge::ReferenceTarget {
                        kind,
                        label,
                        at: to_bridge_pos(t.at),
                        text: t.text,
                        level: t.level,
                    }
                })
                .collect(),
        }
    }

    /// `Command::InsertReference`: over the live selection, as typing is.
    pub(crate) fn do_insert_reference(
        &mut self,
        bookmark: Option<String>,
        at: Option<BridgeLogicalPos>,
        content: Content,
        link: bool,
    ) -> Event {
        let refuse = |kind, why: &str| Event::error_kind(kind, format!("InsertReference: {why}"));
        let Some(sel) = self.selection.clone() else {
            return refuse(ErrorKind::NoSelection, "no caret");
        };
        let wire = content;
        let content = content_from_wire(content);
        let doc = self.undo.current();
        /* The target is marked first: the mark moves with what a replaced
        selection takes away. */
        let marked = match (bookmark, at) {
            (Some(name), _) => doc.bookmark(&name).map(|(_, b)| (doc.clone(), b.name)),
            (None, Some(at)) => doc.with_reference_mark(&to_engine_pos(at), content),
            (None, None) => None,
        };
        let Some((doc, name)) = marked else {
            return refuse(
                ErrorKind::OutOfRange,
                "the document has nothing there to refer to",
            );
        };
        let env = ReferenceEnv {
            notes: self.painted_note_markers(&doc),
            pages: match wire {
                Content::Page => self.page_labels(&doc).unwrap_or_default(),
                _ => Default::default(),
            },
        };

        let story = self.active_story.part().unwrap_or_default();
        let tree = match story.is_body() {
            true => Some(doc.clone()),
            false => doc.story_tree(&story),
        };
        let Some(tree) = tree else {
            return self.story_vanished();
        };
        let (start, end) = match sel.kind {
            SelectionKind::Linear => ordered(sel.anchor, sel.caret),
            _ => (sel.caret.clone(), sel.caret),
        };
        let (tree, at) = match self.replace_base("InsertReference", &tree, &start, end) {
            Ok(base) => base,
            Err(e) => return *e,
        };
        let doc = match story.is_body() {
            true => Some(tree),
            false => doc.with_story_blocks(&story, tree.blocks.iter().cloned().collect()),
        };
        let date = self.current_review_date();
        let review = self.tracking_changes.then_some(ReviewStamp {
            author: &self.review_author,
            date: &date,
        });
        let done = doc.and_then(|doc| {
            let place = (&story, &to_engine_pos(at));
            doc.with_reference_field(place, &name, (content, link), &env, review)
        });
        let Some((doc, caret)) = done else {
            return refuse(ErrorKind::NotInParagraph, "the caret is not in text");
        };
        self.invalidate_layout_snapshot();
        let caret = to_bridge_pos(caret);
        /* Issue #862 — as after typing in a content control. */
        let (doc, _) = self.settle_live_story(doc, &caret);
        self.push_edit(doc);
        let caret = self.with_selection_doc(|d| clamp_pos(d, caret));
        self.caret_affinity = CaretAffinity::default();
        self.selection = Some(SelectionState {
            anchor: caret.clone(),
            caret,
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        self.announce(AnnouncementPriority::Polite, "Cross-reference inserted");
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// The fields that depend on each other, in the order they do: the
    /// numbers of the captions, the references that repeat them, the tables
    /// that list both, and last the pages, which all of these can move.
    pub(crate) fn updated_references_and_tocs(&self) -> (DocumentTree, bool) {
        let current = self.undo.current();
        let mut next = current.renumber_sequences();
        let mut env = ReferenceEnv::default();
        let doc = next.as_ref().unwrap_or(current);
        if doc.has_references(|_| true) {
            env.notes = self.painted_note_markers(doc);
            next = doc.updated_references(&env).or(next);
        }
        let (doc, toc) = self.regenerate_tocs_converged(next.as_ref().unwrap_or(current), None);
        let changed = toc || next.is_some();
        if doc.has_references(|keyword| keyword == "PAGEREF")
            && let Some(pages) = self.page_labels(&doc)
        {
            env.pages = pages;
            if let Some(paged) = doc.updated_references(&env) {
                return (paged, true);
            }
        }
        (doc, changed)
    }
}

#[cfg(test)]
#[path = "references_tests.rs"]
mod tests;
