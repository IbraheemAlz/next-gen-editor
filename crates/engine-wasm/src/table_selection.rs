//! Issue #1249 — the selection after a command that moves, joins or takes
//! away cells of a table: what was selected before, or a caret. A letter typed
//! next replaces the selection, so one that reached into a neighbour lost its
//! text.
//!
//! The ends travel with their cells the way a comment does
//! (`DocumentTree::with_places_aboard`). [`Engine::after_reshape`] says when
//! that is not enough.

use super::*;
use engine::GridRect;

/// What a command does to the cells of its table.
#[derive(Clone, Copy)]
pub(super) enum Reshape {
    /// They keep their content; empty ones may come in between.
    Moves,
    /// These go.
    Removes(GridRect),
    /// The content of these becomes one cell's.
    Merges(GridRect),
    /// These rows, first to last, change places among each other.
    Sorts(u32, u32),
}

/// The whole table, whatever its size.
pub(super) const ALL_CELLS: GridRect = GridRect {
    top: 0,
    left: 0,
    bottom: u32::MAX,
    right: u32::MAX,
};

/// Where the ends of the selection go.
enum Ends {
    /// With their cells.
    Along,
    /// To the cells that stand where theirs stood.
    InPlace([Option<(u32, u32)>; 2]),
    /// Around the whole cell the moving end is in.
    Cell,
    /// Both to where the moving end went.
    Caret,
}

fn covers(outer: GridRect, r: GridRect) -> bool {
    outer.union(r) == outer
}

fn meet(a: GridRect, b: GridRect) -> bool {
    a.top <= b.bottom && b.top <= a.bottom && a.left <= b.right && b.left <= a.right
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
        if let Reshape::Removes(gone) = reshape {
            return match cells.iter().flatten().any(|c| covers(gone, *c)) {
                true => Ends::Caret,
                false => Ends::Along,
            };
        }
        let Some(selected) = self
            .selected_in(table)
            .filter(|_| cells[0] != cells[1] && sel.anchor != sel.caret)
        else {
            return Ends::Along;
        };
        match reshape {
            Reshape::Moves | Reshape::Removes(_) => Ends::Along,
            Reshape::Merges(one) if one == selected => Ends::Cell,
            /* A cell joined with one beside the selection. */
            Reshape::Merges(one) if meet(one, selected) && !covers(selected, one) => Ends::Caret,
            Reshape::Merges(_) => Ends::Along,
            Reshape::Sorts(from, to) if selected.top <= from && to <= selected.bottom => {
                Ends::InPlace(cells.map(|c| c.map(|c| (c.top, c.left))))
            }
            Reshape::Sorts(from, to) if to < selected.top || selected.bottom < from => Ends::Along,
            Reshape::Sorts(..) => Ends::Caret,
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
            let whole = matches!(ends, Ends::Cell);
            let [anchor, caret] = self.with_selection_doc(|d| {
                let [anchor, caret] = at;
                let ends = match ends {
                    Ends::Along => [anchor, caret],
                    Ends::Caret => [caret.clone(), caret],
                    Ends::Cell => {
                        let cell = BridgeBlockPath {
                            steps: caret.path.steps[..]
                                .get(..=table.steps.len())
                                .unwrap_or_default()
                                .to_vec(),
                        };
                        let span = cell_span(d, &cell);
                        let (start, end) = span.unwrap_or_else(|| (caret.clone(), caret));
                        [start, end]
                    }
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
            if whole {
                self.note_selection_includes_its_mark();
            }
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
