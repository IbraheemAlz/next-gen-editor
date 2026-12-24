//! Issue #1062 — what ONE row says over its table: `<w:tblPrEx>` (ECMA-376
//! §17.4.61), which Word writes where two tables were joined, and the
//! `<w:jc>` of its `<w:trPr>` (§17.4.28). It stands over the table's own
//! properties and under those of the style's regions and of the cells. A table
//! has ONE grid: the `<w:tblW>`, `<w:tblLayout>` and `<w:tblLook>` of a row
//! are kept and not shown.

use serde::{Deserialize, Serialize};

use crate::{
    Alignment, CellBorders, CellMargins, DocumentTheme, GrabBag, RowProperties, Shade,
    ShadingPattern, StyledTableProps, TableRow,
};

/// A row's `<w:tblPrEx>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct RowExceptions {
    /// The children of the element as the file spells them. The writer gives
    /// back these; what follows is what they say.
    pub children: GrabBag,
    pub borders: Option<CellBorders>,
    pub shading: Option<[u8; 4]>,
    pub shading_pattern: Option<Box<ShadingPattern>>,
    pub props: StyledTableProps,
}

/// Where a row stands that is not placed with its table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowPlace {
    pub alignment: Alignment,
    /// From the leading edge; nothing for a row in the middle or at the far
    /// edge.
    pub indent_twips: i32,
}

impl RowPlace {
    fn of(props: StyledTableProps) -> Self {
        match props.alignment {
            Some(alignment @ (Alignment::Center | Alignment::End)) => Self {
                alignment,
                indent_twips: 0,
            },
            _ => Self {
                alignment: Alignment::Start,
                indent_twips: props.indent_twips.unwrap_or(0),
            },
        }
    }
}

fn is_element(fragment: &[u8], name: &[u8]) -> bool {
    fragment
        .strip_prefix(b"<")
        .and_then(|f| f.strip_prefix(name))
        .is_some_and(|rest| {
            matches!(
                rest.first(),
                Some(b'/' | b'>' | b' ' | b'\t' | b'\r' | b'\n')
            )
        })
}

impl RowExceptions {
    fn forget(&mut self, name: &[u8]) {
        self.children.fragments.retain(|f| !is_element(f, name));
    }

    /// What its `<w:shd>` says, "no fill" included.
    pub(crate) fn shade(&self, theme: Option<&DocumentTheme>) -> Option<Shade> {
        Shade::of(self.shading, self.shading_pattern.as_deref(), theme)
    }
}

impl GrabBag {
    fn says(&self, name: &[u8]) -> bool {
        self.fragments.iter().any(|f| is_element(f, name))
    }
}

impl RowProperties {
    /// The table's own properties as the row has them.
    pub(crate) fn over_table(&self, table: StyledTableProps) -> StyledTableProps {
        let own = self.exceptions.as_deref().map(|x| x.props);
        let own = own.unwrap_or_default();
        StyledTableProps {
            alignment: self.alignment.or(own.alignment),
            cell_spacing: self.cell_spacing.or(own.cell_spacing),
            ..own
        }
        .over(table)
    }

    /// The row's place, when it is not that of its table.
    pub(crate) fn own_place(&self, table: StyledTableProps) -> Option<RowPlace> {
        let place = RowPlace::of(self.over_table(table));
        (place != RowPlace::of(table)).then_some(place)
    }

    /// Take the `<w:jc>` of `row`, a neighbour.
    pub(crate) fn align_like(&mut self, row: &RowProperties) {
        self.alignment = row.alignment;
        for jc in GrabBag::fragments_of(&row.grab_bag) {
            if is_element(jc, b"w:jc") {
                GrabBag::push_into(&mut self.grab_bag, jc.clone());
            }
        }
    }

    /// Whether [`Self::stand_with_table`] has something to take away.
    pub(crate) fn says_place(&self) -> bool {
        let own = self.exceptions.as_deref();
        self.alignment.is_some()
            || own.is_some_and(|x| {
                x.props.alignment.is_some()
                    || x.props.indent_twips.is_some()
                    || x.children.says(b"w:jc")
                    || x.children.says(b"w:tblInd")
            })
            || self.grab_bag.as_deref().is_some_and(|b| b.says(b"w:jc"))
    }

    /// Whether [`Self::take_table_margins`] has something to take away.
    pub(crate) fn says_margins(&self) -> bool {
        self.exceptions.as_deref().is_some_and(|x| {
            x.props.cell_margins != CellMargins::default() || x.children.says(b"w:tblCellMar")
        })
    }

    /// The table is placed anew, and all of its rows with it; `true` when the
    /// row had a place of its own.
    pub(crate) fn stand_with_table(&mut self) -> bool {
        let mut changed = self.alignment.take().is_some();
        if let Some(bag) = self.grab_bag.as_deref_mut() {
            bag.fragments.retain(|f| !is_element(f, b"w:jc"));
            if bag.is_empty() {
                self.grab_bag = None;
            }
        }
        if let Some(own) = self.exceptions.as_deref_mut() {
            changed |= own.props.alignment.take().is_some();
            changed |= own.props.indent_twips.take().is_some();
            own.forget(b"w:jc");
            own.forget(b"w:tblInd");
        }
        changed
    }

    /// The table's cells get new margins, those of this row with them.
    pub(crate) fn take_table_margins(&mut self) -> bool {
        let Some(own) = self.exceptions.as_deref_mut() else {
            return false;
        };
        own.forget(b"w:tblCellMar");
        std::mem::take(&mut own.props.cell_margins) != CellMargins::default()
    }
}

impl TableRow {
    /// The row's `<w:tblBorders>`.
    pub(crate) fn own_table_borders(&self) -> Option<&CellBorders> {
        self.props.exceptions.as_deref()?.borders.as_ref()
    }
}

#[cfg(test)]
#[path = "row_exceptions_tests.rs"]
mod tests;
