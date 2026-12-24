//! Issue #319 — in which order the notes of a document count. A note counts
//! once, where a reader meets it first; whatever else refers to it shows the
//! same number.
//!
//! A page is read from its header through its text to its footer. Which pages
//! show a header or a footer only the layout knows, so a document that refers
//! to notes from there is numbered off its finished pages
//! ([`DocumentTree::notes_in_order`]). Without pages these notes count in
//! front of the text of their section. Not measured in Word, which offers no
//! note there.

use crate::hidden_text::HiddenText;
use crate::{
    DocumentTree, NoteAnchor, NoteContainer, NoteKind, NoteNumRestart, NoteReference,
    walk_block_note_refs,
};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

/// What a layout asks of the notes, out of one walk
/// ([`DocumentTree::read_notes`]).
#[derive(Debug, Clone, Default)]
pub struct NotesRead {
    /// [`DocumentTree::note_references_under`]
    pub references: Vec<NoteReference>,
    /// [`DocumentTree::note_markers_under`]
    pub markers: HashMap<NoteAnchor, String>,
    /// [`DocumentTree::notes_asked_for_again`]
    pub asked_again: HashSet<NoteAnchor>,
}

/// The first of `references` to each note: those of `shown` in its order,
/// behind them the others as they stand.
fn firsts_of(references: &[NoteReference], shown: &[NoteAnchor]) -> Vec<NoteReference> {
    let mut firsts: HashMap<NoteAnchor, NoteReference> = HashMap::new();
    let mut order: Vec<NoteAnchor> = shown.to_vec();
    for r in references {
        if let Entry::Vacant(first) = firsts.entry(r.anchor) {
            first.insert(*r);
            order.push(r.anchor);
        }
    }
    let first = |note| firsts.remove(&note);
    order.into_iter().filter_map(first).collect()
}

fn asked_again(references: &[NoteReference]) -> HashSet<NoteAnchor> {
    let mut seen = HashSet::new();
    let mut again = HashSet::new();
    for r in references {
        let in_band = matches!(r.container, NoteContainer::Header | NoteContainer::Footer);
        if !seen.insert(r.anchor) || in_band {
            again.insert(r.anchor);
        }
    }
    again
}

impl DocumentTree {
    /// The references to the notes, their marks, and the notes asked for more
    /// than once. Each of them goes through every paragraph and cell when it is
    /// asked for alone; a layout, which every key makes, asks for all.
    pub fn read_notes(&self, hidden: HiddenText<'_>) -> NotesRead {
        let references = self.note_references_under(hidden);
        NotesRead {
            markers: self.number_notes(&firsts_of(&references, &[])),
            asked_again: asked_again(&references),
            references,
        }
    }

    /// Every note a reader sees, by its first reference: the ones of `shown`
    /// in its order, behind them the others in that of the document.
    pub fn notes_in_order(
        &self,
        hidden: HiddenText<'_>,
        shown: &[NoteAnchor],
    ) -> Vec<NoteReference> {
        firsts_of(&self.note_references_under(hidden), shown)
    }

    /// The marks of `notes`, which count in this order: each kind on its own
    /// from `numStart`, anew where a section further on begins under
    /// `eachSect`, formatted as `numFmt` says. A note with a mark of its
    /// author's has an empty one and does not count.
    pub fn number_notes(&self, notes: &[NoteReference]) -> HashMap<NoteAnchor, String> {
        let sections = self.effective_sections();
        let language = self.text_language();
        let mut out = HashMap::with_capacity(notes.len());
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let mut next: Option<u32> = None;
            let mut reached: Option<usize> = None;
            for r in notes.iter().filter(|r| r.anchor.kind == kind) {
                let at = sections
                    .iter()
                    .position(|s| (s.start_block..s.end_block).contains(&r.top_block))
                    .unwrap_or(sections.len().saturating_sub(1));
                let props = self.resolved_note_props(kind, sections.get(at));
                /* The footer of a page two sections share belongs to the first
                one and is read behind the text of the second. */
                let further = reached.is_none_or(|last| at > last);
                if further {
                    reached = Some(at);
                    if props.num_restart == NoteNumRestart::EachSect {
                        next = None;
                    }
                }
                if r.custom_mark {
                    out.insert(r.anchor, String::new());
                    next = next.or(Some(props.num_start));
                    continue;
                }
                let n = next.unwrap_or(props.num_start);
                out.insert(r.anchor, props.mark(n, language));
                next = Some(n.saturating_add(1));
            }
        }
        out
    }

    /// Whether a header or a footer refers to a note, so that only the pages
    /// say in which order the notes are read.
    pub fn bands_refer_to_notes(&self) -> bool {
        if self.footnote_stories.is_empty() && self.endnote_stories.is_empty() {
            return false;
        }
        let mut found = Vec::new();
        let bands = self.headers.values().chain(self.footers.values());
        bands.flatten().any(|block| {
            walk_block_note_refs(block, 0, NoteContainer::Header, None, &mut found);
            !found.is_empty()
        })
    }

    /// The notes several places ask for: referred to more than once, or from
    /// a header or a footer, which stand on many pages. They stand on the page
    /// that asks first, and on no other.
    pub fn notes_asked_for_again(&self, hidden: HiddenText<'_>) -> HashSet<NoteAnchor> {
        asked_again(&self.note_references_under(hidden))
    }
}
