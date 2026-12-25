//! Issue #833 — `Command::PasteHtml` over the cells of a table: the copied
//! cells take the places of the ones they land on
//! (`engine::DocumentTree::paste_cells`).

use super::*;
use engine::content_control::ControlRefusal;
use engine::html::{HtmlAdoption, PastedNote};
use engine::{Block, GridRect, Table};

/// What the parsed fragment needs of `doc`: its pictures and charts (their
/// keys were minted against `doc`), its list definitions and the character
/// styles its text is in (issues #579 / #968 / #714 / #801), the headers and
/// footers of its sections (issue #1207). Answers the
/// notes its references name (issue #1086): their stories follow once the
/// references stand in the text (`DocumentTree::with_pasted_notes`).
#[must_use]
pub(crate) fn adopt_fragment(doc: &mut DocumentTree, adopted: HtmlAdoption) -> Vec<PastedNote> {
    doc.media.extend(adopted.media);
    if !adopted.charts.is_empty() {
        let mut charts = doc.charts.as_deref().cloned().unwrap_or_default();
        charts.extend(adopted.charts);
        doc.charts = Some(std::sync::Arc::new(charts));
    }
    if let Some(numbering) = adopted.numbering {
        doc.numbering = numbering;
    }
    if let Some(styled) = &adopted.styled {
        doc.adopt_styles_of(styled);
    }
    if !adopted.bands.is_empty() {
        *doc = doc.with_pasted_bands(adopted.bands);
    }
    adopted.notes
}

/// Issue #731 — text that says no direction gets the one typing it would.
fn with_typed_directions(cells: &Table) -> Table {
    let mut cells = cells.clone();
    let blocks = cells.rows.iter_mut().flat_map(|r| &mut r.cells);
    for block in blocks.flat_map(|c| &mut c.blocks) {
        if let Block::Paragraph(p) = block
            && let Some(d) = typed_text_direction(true, p.props.direction, &p.text)
        {
            p.props.direction = Some(d);
            p.direct_overrides.direction = Some(d);
        }
    }
    cells
}

impl Engine {
    /// Paste `blocks` over the cells of the table the selection is in, from
    /// its first cell on. `None`, and `adopted` left alone, where an
    /// ordinary paste is due: the fragment is no set of cells, the selection
    /// is not inside one table, or that table would grow past its limits.
    pub(crate) fn paste_over_cells(
        &mut self,
        blocks: &[Block],
        adopted: &mut HtmlAdoption,
    ) -> Option<Event> {
        let cells = engine::copied_cells(blocks)?;
        let (path, rect) = self.selected_cells_of_one_table()?;
        let table = bridge_to_engine_path(path);
        let at = (rect.top, rect.left);
        let mut doc = self.selection_doc();
        let (_, columns) = doc.table_at_path(&table)?.growth_for_cells(at, cells)?;
        let over = GridRect {
            top: rect.top,
            left: rect.left,
            bottom: rect.top + cells.rows.len() as u32 - 1,
            right: rect.left + cells.grid_width() as u32 - 1,
        };
        if let Some(why) = locked_in_cells(&doc, &table, over) {
            return Some(self.refuse_control_edit("PasteHtml", None, why));
        }
        if columns > 0
            && let Some(refused) = self.refuse_untracked("PasteHtml: added columns")
        {
            return Some(refused);
        }
        let commented = adopted.commented;
        let notes = adopt_fragment(&mut doc, std::mem::take(adopted));
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let pasted = doc.paste_cells(&table, at, &with_typed_directions(cells), review);
        let Some((doc, caret)) = pasted else {
            return Some(self.selection_changed());
        };
        let doc = match commented {
            true => doc.with_pasted_comments(),
            false => doc,
        };
        let doc = doc.with_pasted_notes(&notes, review);
        let doc = doc.without_idle_styles(self.undo.current());
        let caret = to_bridge_pos(caret);
        Some(match self.story_active() {
            true => self.commit_story_edit(&doc, caret),
            false => self.commit_edit(doc, caret),
        })
    }
}

/// Why the cells of `rect` of the table at `table` cannot be emptied: a
/// content control in one of them is locked.
pub(crate) fn locked_in_cells(
    doc: &DocumentTree,
    table: &EngineBlockPath,
    rect: GridRect,
) -> Option<ControlRefusal> {
    let guard = doc.control_guard()?;
    let t = doc.table_at_path(table)?;
    for (row, cell) in t.owners_in_rect(rect) {
        let (row, col) = (row as u32, cell as u32);
        let cell = table.clone().push(engine::PathStep::Cell { row, col });
        let Some((first, last)) = doc.cell_paragraph_bounds(&cell) else {
            continue;
        };
        let len = doc.paragraph_at_path(&last).map_or(0, |p| p.text.len());
        let (start, end) = (EnginePos::new(first, 0), EnginePos::new(last, len as u32));
        if let Some(why) = guard.refusal(&start, &end, false) {
            return Some(why);
        }
    }
    None
}
