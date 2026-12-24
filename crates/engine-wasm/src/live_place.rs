//! Issue #964 — where a command that names no place acts.
//!
//! A button, a menu or a key sends no position: the shell's copy of the
//! selection is one reply behind, so a click and a button in one go put the
//! object where the caret was BEFORE the click. The engine reads its own
//! selection when the command's turn comes; an explicit position stays for an
//! API caller. Each rule is the place `SELECTION_CHANGED` describes to the
//! control that sends the command.

use super::*;

impl Engine {
    /// The live selection's ends in document order, a bare caret where the
    /// reader sees it.
    fn live_ends(&self) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let sel = self.settled_selection()?;
        Some(ordered(sel.anchor, sel.caret))
    }

    fn placed<T>(
        &mut self,
        given: Option<T>,
        live: impl FnOnce(&Self) -> Option<T>,
        run: impl FnOnce(&mut Self, T) -> Event,
    ) -> Event {
        match given.or_else(|| live(self)) {
            Some(place) => run(self, place),
            None => Event::error_kind(
                bridge::ErrorKind::NoSelection,
                "no position given and no active selection",
            ),
        }
    }

    /// What is put in goes to the caret, behind the text that is selected.
    pub(crate) fn at_caret(
        &mut self,
        at: Option<BridgeLogicalPos>,
        run: impl FnOnce(&mut Self, BridgeLogicalPos) -> Event,
    ) -> Event {
        self.placed(at, Self::behind_selection, run)
    }

    /// The place of [`Self::at_caret`].
    pub(crate) fn behind_selection(&self) -> Option<BridgeLogicalPos> {
        Some(self.live_ends()?.1)
    }

    /// A section break goes in front of the selected text (Word's
    /// `Selection.InsertBreak`; a page break replaces it).
    pub(crate) fn before_selection(
        &mut self,
        at: Option<BridgeLogicalPos>,
        run: impl FnOnce(&mut Self, BridgeLogicalPos) -> Event,
    ) -> Event {
        self.placed(at, Self::front_of_selection, run)
    }

    /// The place of [`Self::before_selection`].
    pub(crate) fn front_of_selection(&self) -> Option<BridgeLogicalPos> {
        Some(self.live_ends()?.0)
    }

    /// Formatting reaches what is selected.
    pub(crate) fn over_selection(
        &mut self,
        range: Option<BridgeLogicalRange>,
        run: impl FnOnce(&mut Self, BridgeLogicalRange) -> Event,
    ) -> Event {
        let live = |e: &Self| {
            let (start, end) = e.live_ends()?;
            Some(BridgeLogicalRange { start, end })
        };
        self.placed(range, live, run)
    }

    /// What one paragraph has (a drop cap, its list) is that of the paragraph
    /// the toolbar shows (issue #901, [`Self::shown_paragraph`]).
    pub(crate) fn at_shown_paragraph(
        &mut self,
        at: Option<BridgeLogicalPos>,
        run: impl FnOnce(&mut Self, BridgeLogicalPos) -> Event,
    ) -> Event {
        self.placed(at, Self::shown_paragraph_start, run)
    }

    /// The start of [`Self::shown_paragraph`] of the live selection.
    pub(crate) fn shown_paragraph_start(&self) -> Option<BridgeLogicalPos> {
        let path = self.shown_paragraph(&self.settled_selection()?);
        Some(BridgeLogicalPos { path, offset: 0 })
    }

    /// Page setup is that of the section the caret is in
    /// ([`Self::section_geometry_for_caret`]).
    pub(crate) fn in_section(
        &mut self,
        at: Option<BridgeLogicalPos>,
        run: impl FnOnce(&mut Self, BridgeLogicalPos) -> Event,
    ) -> Event {
        self.placed(at, |e| Some(e.settled_selection()?.caret), run)
    }
}
