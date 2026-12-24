//! Issue #1249 — the selection after a command that moves the cells of a table
//! and changes no text of theirs (a split, a sort, rows moved): what was selected before,
//! or a caret. A letter typed next replaces the selection, so one that reached
//! into a neighbour lost its text. A command that adds or takes cells names
//! the place of the caret itself (`Engine::commit_table_edit`, #1104).
//!
//! The ends travel with their cells the way a comment does
//! (`DocumentTree::with_places_aboard`). [`Engine::after_reshape`] says when
//! that is not enough.

use super::*;

/// What a command does to the cells of its table.
#[derive(Clone, Copy)]
pub(super) enum Reshape {
    /// Empty ones come in between them.
    Splits,
    /// Those of a rectangle become one, from this row and grid column on, which
    /// is split then.
    JoinsAndSplits(u32, u32),
    /// These rows, first to last, change places among each other.
    Sorts(u32, u32),
    /// The rows that are selected go past others.
    Moves,
}

/// Where the ends of the selection go.
enum Ends {
    /// With their cells.
    Along,
    /// To the cells that stand where theirs stood.
    InPlace([Option<(u32, u32)>; 2]),
    /// Both to where the moving end went.
    Caret,
}

impl Engine {
    /// The tail of such a command for the table at `table`: one undo step,
    /// the selection as the module says, a repaint. `edit` runs on the tree
    /// the selection addresses; `None` changes nothing and pushes nothing.
    pub(super) fn reshape_table(
        &mut self,
        table: &BridgeBlockPath,
        reshape: Reshape,
        edit: impl FnOnce(&DocumentTree) -> Option<DocumentTree>,
        announcement: &str,
    ) -> Event {
        if self.story_active() && self.story_doc().is_none() {
            return self.story_vanished();
        }
        let aboard: Vec<EnginePos> = self
            .selection
            .iter()
            .flat_map(|s| [&s.anchor, &s.caret])
            .map(|p| to_engine_pos(p.clone()))
            .collect();
        let edited = self.with_selection_page(|d| {
            let mut edited = edit(&d.with_places_aboard(&aboard))?;
            let landed = edited.land_places(aboard.len(), d);
            Some((edited, landed))
        });
        match edited {
            Some((edited, landed)) => {
                self.announce(AnnouncementPriority::Polite, announcement);
                self.reshaped(table, self.after_reshape(table, reshape), edited, landed)
            }
            None => self.selection_changed(),
        }
    }

    /// What the selection is once `reshape` has happened to the table.
    fn after_reshape(&self, table: &BridgeBlockPath, reshape: Reshape) -> Ends {
        let Some(sel) = &self.selection else {
            return Ends::Along;
        };
        let cells = [&sel.anchor, &sel.caret].map(|p| self.region_in(table, &p.path));
        let (from, to) = match reshape {
            Reshape::Splits | Reshape::Moves => return Ends::Along,
            Reshape::Sorts(from, to) => (from, to),
            /* As after a merge (#1104): a caret at the start of the cell. */
            Reshape::JoinsAndSplits(row, column) => {
                return match cells {
                    [a, c] if a == c => Ends::Along,
                    [_, None] => Ends::Caret,
                    _ => Ends::InPlace([Some((row, column)); 2]),
                };
            }
        };
        match self.selected_in(table) {
            Some(rect) if cells[0] != cells[1] => {
                if rect.top <= from && to <= rect.bottom {
                    Ends::InPlace(cells.map(|c| c.map(|c| (c.top, c.left))))
                } else if to < rect.top || rect.bottom < from {
                    Ends::Along
                } else {
                    Ends::Caret
                }
            }
            _ => Ends::Along,
        }
    }

    fn reshaped(
        &mut self,
        table: &BridgeBlockPath,
        ends: Ends,
        edited: DocumentTree,
        landed: Option<Vec<EnginePos>>,
    ) -> Event {
        let was = self.selection.take();
        let edited = match self.active_story.part() {
            Some(target) => write_story(self.undo.current(), &target, &edited),
            None => edited,
        };
        self.push_edit(edited);
        if let Some(was) = was {
            let (ends, at) = match landed.map(|at| at.into_iter().map(to_bridge_pos)) {
                Some(mut at) => match (at.next(), at.next()) {
                    (Some(anchor), Some(caret)) => (ends, [anchor, caret]),
                    _ => (Ends::Caret, [was.anchor, was.caret]),
                },
                None => (Ends::Caret, [was.anchor, was.caret]),
            };
            let [anchor, caret] = self.with_selection_doc(|d| {
                let [anchor, caret] = at;
                let ends = match ends {
                    Ends::Along => [anchor, caret],
                    Ends::Caret => [caret.clone(), caret],
                    Ends::InPlace([a, c]) => {
                        let place = |at: Option<(u32, u32)>, along: BridgeLogicalPos| {
                            at.and_then(|(row, column)| cell_at_grid(d, table, row, column))
                                .unwrap_or(along)
                        };
                        [place(a, anchor), place(c, caret)]
                    }
                };
                ends.map(|p| clamp_pos(d, p))
            });
            self.store_selection(anchor, caret, None);
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }
}

/// The start of the cell that owns the grid place in the table at `table`.
fn cell_at_grid(
    doc: &DocumentTree,
    table: &BridgeBlockPath,
    row: u32,
    column: u32,
) -> Option<BridgeLogicalPos> {
    let t = doc.table_at_path(&bridge_to_engine_path(table.clone()))?;
    let (row, col) = t.owner_at_grid(row, column)?;
    let mut cell = table.clone();
    cell.steps.push(BridgePathStep::Cell {
        row,
        col: col as u32,
    });
    cell_span(doc, &cell).map(|(start, _)| start)
}
