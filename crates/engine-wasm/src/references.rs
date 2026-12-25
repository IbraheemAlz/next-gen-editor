//! Cross-references (issue #866): what the caret can refer to, inserting a
//! reference, and bringing all of them up to date. What a reference is and
//! shows is `engine::references`.

use super::*;
use bridge::{ErrorKind, ReferenceContent as Content, ReferenceKind as Kind};
use engine::{PageLabels, ReferenceEnv, ReferenceKind, ReviewStamp, TocPlace};
use std::collections::BTreeMap;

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
        let mut place = match self.cleared_place("InsertReference", &tree, (&start, end), "0") {
            Ok(place) => place,
            Err(e) => return *e,
        };
        if let (Content::NoteMark, Some(look)) = (wire, &mut place.look) {
            for look in [&mut look.in_link, &mut look.outside] {
                look.vert_align = Some(engine::VertAlign::Superscript);
            }
        }
        /* The document with the tree of the story in it that is edited. */
        let whole = |doc: &DocumentTree, tree: DocumentTree| match story.is_body() {
            true => tree,
            false => write_story(doc, &story, &tree),
        };
        let doc = whole(&doc, place.base.clone());
        let date = self.current_review_date();
        let review = self.tracking_changes.then_some(ReviewStamp {
            author: &self.review_author,
            date: &date,
        });
        let at = to_engine_pos(place.at.clone());
        let done = doc.with_reference_field((&story, &at), &name, (content, link), &env, review);
        let edited = done.and_then(|(doc, caret)| {
            let put = match story.is_body() {
                true => doc.clone(),
                false => doc.story_tree(&story)?,
            };
            Some((doc, put, caret))
        });
        let Some((doc, put, caret)) = edited else {
            return refuse(ErrorKind::NotInParagraph, "the caret is not in text");
        };
        let len = caret.offset.saturating_sub(place.at.offset) as usize;
        let armed = self.pending_format.clone();
        let put = self.settled_in_place(put, &tree, place, len, armed);
        let doc = whole(&doc, put);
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
    ///
    /// Issue #1095 — recorded in review mode, with the page numbers the
    /// document has without it: what is deleted takes room on this page only
    /// until somebody decides.
    pub(crate) fn updated_references_and_tocs(&self) -> (DocumentTree, bool) {
        let (doc, changed, pages) = self.references_and_tocs(None);
        if !self.tracking_changes {
            return (doc, changed);
        }
        let date = self.current_review_date();
        let review = ReviewStamp {
            author: &self.review_author,
            date: &date,
        };
        let (doc, changed, _) = self.references_and_tocs(Some((review, &doc, pages)));
        (doc, changed)
    }

    /// `recorded`: by whom, and the document updated without review mode with
    /// the pages it has.
    fn references_and_tocs(
        &self,
        recorded: Option<(ReviewStamp<'_>, &DocumentTree, Pages)>,
    ) -> (DocumentTree, bool, Pages) {
        let review = recorded.as_ref().map(|(review, ..)| *review);
        let current = self.undo.current();
        let mut next = current.renumber_sequences(review);
        let mut env = ReferenceEnv::default();
        let doc = next.as_ref().unwrap_or(current);
        if doc.has_references(|_| true) {
            env.notes = self.painted_note_markers(doc);
            next = doc.updated_references(&env, review).or(next);
        }
        let doc = next.as_ref().unwrap_or(current);
        let headings = match &recorded {
            Some((_, plain, pages)) => pages.headings.as_ref().map(|p| toc_pages(plain, doc, p)),
            None => self.heading_pages(doc, None),
        };
        let page_of = |at: TocPlace| headings.as_ref()?.get(&at).cloned();
        let (doc, toc) = match review {
            Some(review) => doc.with_tocs_recorded(&page_of, review),
            None => doc.regenerate_tocs(&page_of),
        };
        let mut done = (doc, toc || next.is_some());
        let mut labels = None;
        if done.0.has_references(|keyword| keyword == "PAGEREF") {
            labels = match recorded {
                Some((_, plain, pages)) => {
                    let of = |pages| bookmark_pages(plain, &done.0, &pages);
                    pages.labels.map(of)
                }
                None => self.page_labels(&done.0),
            };
            if let Some(pages) = &labels {
                env.pages = pages.clone();
                if let Some(paged) = done.0.updated_references(&env, review) {
                    done = (paged, true);
                }
            }
        }
        let pages = Pages { headings, labels };
        (done.0, done.1, pages)
    }
}

/// The page of everything a table of contents lists.
pub(crate) type TocPages = BTreeMap<TocPlace, String>;

/// The pages the fields of a document name.
struct Pages {
    headings: Option<TocPages>,
    labels: Option<PageLabels>,
}

/* The document with an update recorded has the pages of the one without: the
same entries and the same bookmarks, each behind what is deleted there. */

/// `pages` of what the tables of contents of `plain` list, for `recorded`.
fn toc_pages(plain: &DocumentTree, recorded: &DocumentTree, pages: &TocPages) -> TocPages {
    let was = plain.toc_places(None).into_keys();
    was.zip(recorded.toc_places(None).into_keys())
        .filter_map(|(was, is)| Some((is, pages.get(&was)?.clone())))
        .collect()
}

/// `pages` of the bookmarks of `plain`, for `recorded`.
fn bookmark_pages(plain: &DocumentTree, recorded: &DocumentTree, pages: &PageLabels) -> PageLabels {
    let was: HashMap<String, EnginePos> = plain
        .bookmarks()
        .into_iter()
        .map(|mark| (mark.name, mark.start))
        .collect();
    let mut marks: Vec<(EnginePos, &str)> = recorded
        .bookmarks()
        .into_iter()
        .filter_map(|mark| Some((mark.start, pages.at(was.get(&mark.name)?)?)))
        .collect();
    engine::sort::by_key(&mut marks, |(at, _)| at.offset);
    let mut out = PageLabels::default();
    for (at, page) in &marks {
        out.add(&at.path, at.offset, page);
    }
    out
}

#[cfg(test)]
#[path = "references_tests.rs"]
mod tests;
