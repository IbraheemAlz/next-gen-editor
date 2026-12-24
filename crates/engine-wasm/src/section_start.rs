//! Where a section that starts on a page of its own opens: the number of its
//! first page, and whether an EMPTY sheet stands in front of it.

/// How the document's sheets are used.
#[derive(Clone, Copy)]
pub(crate) struct SheetSides {
    /// Issue #876 — a two-sided document: `<w:mirrorMargins/>` or
    /// `<w:evenAndOddHeaders/>`. Odd pages are front sides, so two pages of
    /// one parity never follow each other.
    pub two_sided: bool,
}

impl SheetSides {
    pub(crate) fn of(settings: &engine::DocumentSettings) -> Self {
        SheetSides {
            two_sided: settings.mirror_margins || settings.even_and_odd_headers,
        }
    }

    /// Does `section` open behind a blank sheet when the page in front of it
    /// is number `previous`? The sheet takes the number `previous + 1`.
    ///
    /// * Issue #74 — an `evenPage` / `oddPage` section whose next number has
    ///   the other parity. A restart forces the number: a sheet in front of
    ///   it cannot change it.
    /// * Issue #876 — in a two-sided document, any section whose first
    ///   number (a restart's) has the parity of the page in front: the side
    ///   between them stays empty, as in Word's print.
    pub(crate) fn blank_sheet_before(self, section: &engine::Section, previous: u32) -> bool {
        let next = previous.saturating_add(1);
        let first = section.page_num.number(next, next);
        let restarts = section.page_num.start.is_some();
        let wrong_side = match section.section_type {
            engine::SectionType::EvenPage => !restarts && first % 2 != 0,
            engine::SectionType::OddPage => !restarts && first % 2 == 0,
            _ => false,
        };
        wrong_side || (self.two_sided && first % 2 == previous % 2)
    }
}
