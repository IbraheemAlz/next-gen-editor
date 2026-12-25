//! Issues #129 / #236 / #237 / #319 — the numbers of the notes as the pages
//! show them.
//!
//! In nearly every document the text says them. Where footnotes count anew on
//! each page, or a header or a footer refers to a note, only the finished pages
//! do, and the numbers are an input of the layout themselves: a wider one can
//! move its line to the next page. So such a document is laid out with a guess
//! and, until its pages call for the numbers they show, once more with those
//! ([`layout::converge_stamped`], bounded). The guess is what the last layout
//! showed: typing costs one layout.

use super::*;
use layout::DegradeReason::NoteRestartCap;

#[cfg(test)]
thread_local! {
    /// The layouts this thread made for documents numbered by their pages.
    pub(super) static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often it read the notes of a whole document ([`read_notes`]).
    pub(super) static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the text of `doc` says of its notes. This reads every paragraph and
/// cell: one layout does it once, for all its passes
/// ([`incremental_layout::Reuse::notes`]).
pub(super) fn read_notes(doc: &DocumentTree) -> engine::NotesRead {
    #[cfg(test)]
    WALKS.with(|n| n.set(n.get() + 1));
    doc.read_notes(doc.hidden_on_screen())
}

/// The numbers one layout is made with.
#[derive(Clone, PartialEq, Default)]
pub(super) struct NoteNumbers {
    /// The notes in the order they count, where it is not the document's.
    pub order: Vec<engine::NoteAnchor>,
    pub markers: HashMap<engine::NoteAnchor, String>,
}

/// What the last pages showed ([`LayoutCache::note_numbers`]).
pub(super) struct ShownNumbers {
    order: Vec<engine::NoteAnchor>,
    each_page: HashMap<engine::NoteAnchor, String>,
}

/// A document whose pages say how its notes are numbered.
pub(super) struct NumberedByPage<'d> {
    doc: &'d DocumentTree,
    /// The footnotes that count anew on each page: from where, and how.
    each_page: HashMap<engine::NoteAnchor, Arc<engine::ResolvedNoteProps>>,
    /// A header or a footer refers to a note.
    bands: bool,
}

impl NoteNumbers {
    /// Those of notes that count as they stand in the text.
    pub fn in_order_of_the_text(markers: HashMap<engine::NoteAnchor, String>) -> Self {
        Self {
            order: Vec::new(),
            markers,
        }
    }

    /// The numbers the text alone says.
    pub fn of_text(doc: &DocumentTree) -> Self {
        Self::in_order_of_the_text(read_notes(doc).markers)
    }
}

impl<'d> NumberedByPage<'d> {
    /// `None` where the text says the numbers.
    pub fn of(doc: &'d DocumentTree) -> Option<Self> {
        let each_page = doc.each_page_note_numbering_under(doc.hidden_on_screen());
        let bands = doc.bands_refer_to_notes();
        (bands || !each_page.is_empty()).then_some(Self {
            doc,
            each_page,
            bands,
        })
    }

    /// The notes counted in the order they are `shown`, those on no page yet
    /// behind them.
    fn counted(&self, shown: &[engine::NoteAnchor]) -> NoteNumbers {
        let hidden = self.doc.hidden_on_screen();
        let notes = self.doc.notes_in_order(hidden, shown);
        let order = notes.iter().filter(|_| self.bands).map(|r| r.anchor);
        NoteNumbers {
            order: order.collect(),
            markers: self.doc.number_notes(&notes),
        }
    }

    fn order_on(&self, pages: &[PageBox]) -> Vec<engine::NoteAnchor> {
        if self.bands {
            layout::page_note_order(pages)
        } else {
            Vec::new()
        }
    }

    /// The numbers `pages` call for.
    fn called_for_by(&self, pages: &[PageBox]) -> NoteNumbers {
        let mut numbers = self.counted(&self.order_on(pages));
        let first = |note| self.each_page.get(&note).map(|rule| rule.num_start);
        for (note, n) in layout::page_note_ordinals(pages, first) {
            if let Some(rule) = self.each_page.get(&note) {
                let marker = rule.mark(n, self.doc.text_language());
                numbers.markers.insert(note, marker);
            }
        }
        numbers
    }

    fn guess(&self, last: Option<&ShownNumbers>) -> NoteNumbers {
        let Some(last) = last else {
            return self.counted(&[]);
        };
        let mut numbers = self.counted(&last.order);
        for (note, marker) in &last.each_page {
            if self.each_page.contains_key(note) {
                numbers.markers.insert(*note, marker.clone());
            }
        }
        numbers
    }

    fn shown_on(&self, pages: &[PageBox], numbers: &NoteNumbers) -> ShownNumbers {
        let restarted = layout::page_note_ordinals(pages, |note| {
            self.each_page.contains_key(&note).then_some(1)
        });
        let marker = |(note, _)| Some((note, numbers.markers.get(&note)?.clone()));
        ShownNumbers {
            order: self.order_on(pages),
            each_page: restarted.into_iter().filter_map(marker).collect(),
        }
    }
}

impl Engine {
    /// `lay_out` with the numbers its own pages call for, which are then on the
    /// pages' [`LazyLayoutInfo::note_numbers`]. Past the bound of the loop the
    /// last layout stays, with the numbers it was made with, and says so.
    pub(super) fn lay_out_numbered(
        &self,
        numbering: &NumberedByPage<'_>,
        mut lay_out: impl FnMut(&NoteNumbers) -> Result<incremental_layout::Built, Box<Event>>,
    ) -> Result<incremental_layout::Built, Box<Event>> {
        let guess = numbering.guess(self.layout_cache.borrow().note_numbers.as_ref());
        let mut last = None;
        let mut failure = None;
        let conv = layout::converge_stamped(guess, 1, NoteRestartCap, |numbers| {
            #[cfg(test)]
            LAYOUTS.with(|n| n.set(n.get() + 1));
            match lay_out(numbers) {
                Ok(built) => {
                    let called_for = numbering.called_for_by(&built.0);
                    last = Some(built);
                    called_for
                }
                Err(e) => {
                    /* The numbers again: the fixed point ends the loop. */
                    failure = Some(e);
                    numbers.clone()
                }
            }
        });
        if let Some(e) = failure {
            return Err(e);
        }
        let mut built = last.expect("converge_stamped lays out at least once");
        self.layout_cache.borrow_mut().note_numbers = conv
            .degraded
            .is_none()
            .then(|| numbering.shown_on(&built.0, &conv.refs));
        built
            .3
            .degradations
            .extend(conv.degraded.map(bridge_degradation));
        built.3.note_numbers = Some(Rc::new(conv.refs));
        Ok(built)
    }

    /// Issues #129 / #319 — the numbers the notes are PAINTED with. Without a
    /// layout of the document as it is, and for a note on a page that is not
    /// laid out yet, the ones the text says.
    pub(super) fn painted_note_numbers(&self, doc: &DocumentTree) -> Rc<NoteNumbers> {
        let snapshot = self.layout_snapshot.borrow();
        let now = |s: &&LayoutSnapshot| s.doc_revision == self.undo.revision() && !s.code_view;
        let painted = snapshot.as_ref().filter(now);
        let painted = painted.and_then(|s| s.info.note_numbers.clone());
        painted.unwrap_or_else(|| Rc::new(NoteNumbers::of_text(doc)))
    }

    pub(super) fn painted_note_markers(
        &self,
        doc: &DocumentTree,
    ) -> HashMap<engine::NoteAnchor, String> {
        self.painted_note_numbers(doc).markers.clone()
    }
}
