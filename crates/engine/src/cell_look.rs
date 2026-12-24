//! The lines and the fill of the cells a command names, and what the cells
//! of a selection have in common (issues #954 / #955 / #1067).
//!
//! The line between two cells belongs to both: each says how its own side
//! looks, and one of the two is drawn. A command that changes a side of a
//! cell therefore changes the facing side of the cells across it, or a line
//! switched off here would still be drawn from there.

use crate::direct_borders::{direct_edge, is_drawn, removal};
use crate::table_style::CellReader;
use crate::text_ground::NO_COLOR;
use crate::{
    BorderStroke, CellBorders, DocumentTheme, DocumentTree, GridRect, Table, TableFormat, shading,
};
use std::collections::{BTreeMap, HashSet};

/// `(row, index in the row)` of a cell that holds its content.
type Cell = (usize, usize);

/// One line of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Top,
    Left,
    Bottom,
    Right,
    /// From the top left corner to the bottom right one.
    Down,
    Up,
}

impl Line {
    const ALL: [Self; 6] = [
        Self::Top,
        Self::Left,
        Self::Bottom,
        Self::Right,
        Self::Down,
        Self::Up,
    ];

    fn of(self, b: &CellBorders) -> &Option<BorderStroke> {
        match self {
            Self::Top => &b.top,
            Self::Left => &b.left,
            Self::Bottom => &b.bottom,
            Self::Right => &b.right,
            Self::Down => &b.tl2br,
            Self::Up => &b.tr2bl,
        }
    }

    fn of_mut(self, b: &mut CellBorders) -> &mut Option<BorderStroke> {
        match self {
            Self::Top => &mut b.top,
            Self::Left => &mut b.left,
            Self::Bottom => &mut b.bottom,
            Self::Right => &mut b.right,
            Self::Down => &mut b.tl2br,
            Self::Up => &mut b.tr2bl,
        }
    }

    /// The same line as a cell on its other side has it.
    fn facing(self) -> Option<Self> {
        match self {
            Self::Top => Some(Self::Bottom),
            Self::Left => Some(Self::Right),
            Self::Bottom => Some(Self::Top),
            Self::Right => Some(Self::Left),
            Self::Down | Self::Up => None,
        }
    }
}

impl Table {
    /// The cells that share `line` with `cell`, in reading order. A grid
    /// column that a row skips holds none.
    fn across(&self, (row, cell): Cell, line: Line) -> Vec<Cell> {
        let Some(at) = self.cell_region(row as u32, cell as u32) else {
            return Vec::new();
        };
        let row_of = |r: Option<u32>| {
            r.map(|r| (at.left..=at.right).map(|c| (r, c)).collect())
                .unwrap_or_default()
        };
        let col_of = |c: Option<u32>| {
            c.map(|c| (at.top..=at.bottom).map(|r| (r, c)).collect())
                .unwrap_or_default()
        };
        let places: Vec<(u32, u32)> = match line {
            Line::Top => row_of(at.top.checked_sub(1)),
            Line::Bottom => row_of(at.bottom.checked_add(1)),
            Line::Left => col_of(at.left.checked_sub(1)),
            Line::Right => col_of(at.right.checked_add(1)),
            Line::Down | Line::Up => Vec::new(),
        };
        let mut out: Vec<Cell> = Vec::new();
        for (r, c) in places {
            if let Some((r, i)) = self.owner_at_grid(r, c)
                && out.last() != Some(&(r as usize, i))
            {
                out.push((r as usize, i));
            }
        }
        out
    }
}

/// `own` with every line of `asked` that is `Some` looking as it says (one of
/// style `BorderStyle::None` = no line); `None` when that says nothing new.
fn lines_showing(
    asked: &CellBorders,
    own: Option<&CellBorders>,
    (shown, inherited): &(CellBorders, CellBorders),
    theme: Option<&DocumentTheme>,
) -> Option<Option<CellBorders>> {
    let had = own.cloned().unwrap_or_default();
    let mut next = had.clone();
    for line in Line::ALL {
        if let Some(stroke) = line.of(asked) {
            let want = Some(stroke.clone());
            let (shown, inherited) = (line.of(shown), line.of(inherited));
            *line.of_mut(&mut next) =
                direct_edge(&want, line.of(&had), shown, inherited, None, theme);
        }
    }
    (next != had).then(|| (next != CellBorders::default()).then_some(next))
}

/// The own lines `cells` of `table` and the cells beside them have to have
/// for `asked` to show ([`lines_showing`]): each of `cells` gets its lines,
/// and a cell across a named side the same line on its facing side, unless
/// `asked` names that side of it too. A cell that reaches past `cells` (a
/// merged one) keeps its side, which is the line of others as well.
pub(crate) fn line_edits(
    doc: &DocumentTree,
    table: &Table,
    cells: &[Cell],
    asked: &CellBorders,
) -> Vec<(Cell, Option<CellBorders>)> {
    let named: HashSet<Cell> = cells.iter().copied().collect();
    let reader = CellReader::new(table, doc);
    let mut wanted: BTreeMap<Cell, CellBorders> =
        cells.iter().map(|&cell| (cell, asked.clone())).collect();
    for &cell in cells.iter().filter(|_| !reader.is_spaced()) {
        for line in Line::ALL {
            let (Some(stroke), Some(facing)) = (line.of(asked), line.facing()) else {
                continue;
            };
            for other in table.across(cell, line) {
                let has_its_own = named.contains(&other) && facing.of(asked).is_some();
                let mut sides = table.across(other, facing).into_iter();
                if !has_its_own && sides.all(|c| named.contains(&c)) {
                    *facing.of_mut(wanted.entry(other).or_default()) = Some(stroke.clone());
                }
            }
        }
    }
    let edit = |(&(row, i), asked): (&Cell, &CellBorders)| {
        let own = table.rows.get(row)?.cells.get(i)?.props.borders.as_ref();
        let lines = reader.lines(table, row, i)?;
        let next = lines_showing(asked, own, &lines, doc.theme.as_deref())?;
        Some(((row, i), next))
    };
    wanted.iter().filter_map(edit).collect()
}

/// `want` as the lines `cell` has to change: a side is asked for only where
/// it looks different now, a diagonal only where `want` names one.
pub(crate) fn changed_lines(
    doc: &DocumentTree,
    table: &Table,
    (row, i): Cell,
    want: &CellBorders,
) -> Option<CellBorders> {
    let (shown, _) = CellReader::new(table, doc).lines(table, row, i)?;
    let mut asked = CellBorders::default();
    for line in Line::ALL {
        let stroke = line.of(want).clone();
        let named = line.facing().is_some() || stroke.is_some();
        if named && !crate::direct_borders::same_look(&stroke, line.of(&shown)) {
            *line.of_mut(&mut asked) = Some(stroke.unwrap_or_else(removal));
        }
    }
    Some(asked)
}

/// The own fills with which `cells` show `color` ([`NO_COLOR`]: none).
pub(crate) fn fill_edits(
    doc: &DocumentTree,
    table: &Table,
    cells: &[Cell],
    color: [u8; 4],
) -> Vec<(Cell, Option<[u8; 4]>)> {
    let reader = CellReader::new(table, doc);
    let edit = |&(row, i): &Cell| {
        let own = &table.rows.get(row)?.cells.get(i)?.props;
        let inherited = reader.style_shade(table, row, i);
        let want = shading::direct_fill(Some(color), inherited);
        let shown = |shade: Option<shading::Shade>| shading::Shade::painted(shade.or(inherited));
        let same = shown(own.own_shade(doc.theme.as_deref())) == shown(want.map(Into::into));
        (!same).then_some(((row, i), want))
    };
    cells.iter().filter_map(edit).collect()
}

impl Table {
    /// Give the cells these own lines; `false` when there are none.
    pub(crate) fn set_lines(&mut self, edits: Vec<(Cell, Option<CellBorders>)>) -> bool {
        let any = !edits.is_empty();
        for ((row, i), lines) in edits {
            self.rows[row].cells[i].props.borders = lines;
        }
        any
    }

    /// Give the cells these own fills; `false` when there are none.
    pub(crate) fn set_fills(&mut self, edits: Vec<(Cell, Option<[u8; 4]>)>) -> bool {
        let any = !edits.is_empty();
        for ((row, i), fill) in edits {
            self.rows[row].cells[i].props.set_shading(fill);
        }
        any
    }
}

/// What the cells of a selection show; `None` where they differ.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedCellLook {
    /// [`NO_COLOR`]: none of them has a fill.
    pub fill: Option<[u8; 4]>,
    /// The line one SEES at that side, whichever of the two cells it comes
    /// from; one of style `BorderStyle::None` = no line.
    pub lines: CellBorders,
}

impl Table {
    /// Issues #1067 / #955 — the look the cells of `rect` share; `format` is
    /// what the table resolves to.
    pub fn shared_cell_look(&self, format: &TableFormat, rect: GridRect) -> SharedCellLook {
        let cells = self.owners_in_rect(rect);
        let of = |(row, i): Cell| format.cell(row, i);
        let line_at = |cell: Cell, line: Line| {
            let own = of(cell).and_then(|c| line.of(&c.borders).as_ref());
            let drawn = own
                .into_iter()
                .cloned()
                .find(|s| is_drawn(&Some(s.clone())));
            drawn
                .or_else(|| {
                    let facing = line.facing().filter(|_| !format.is_spaced())?;
                    self.across(cell, line)
                        .into_iter()
                        .filter_map(|c| line_of(of(c)?, facing))
                        .next()
                })
                .unwrap_or_else(removal)
        };
        fn line_of(c: &crate::CellFormat, line: Line) -> Option<BorderStroke> {
            line.of(&c.borders)
                .clone()
                .filter(|s| is_drawn(&Some(s.clone())))
        }
        let mut look = SharedCellLook {
            fill: agree(
                cells
                    .iter()
                    .map(|&c| of(c).and_then(|c| c.shading).unwrap_or(NO_COLOR)),
            ),
            lines: CellBorders::default(),
        };
        for line in Line::ALL {
            *line.of_mut(&mut look.lines) = agree(cells.iter().map(|&c| line_at(c, line)));
        }
        look
    }
}

fn agree<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}
