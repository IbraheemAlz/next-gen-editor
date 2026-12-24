//! The lines and the fill of the cells a command names, and what the cells
//! of a selection have in common (issues #954 / #955 / #1067).
//!
//! The line between two cells belongs to both: each says how its own side
//! looks, and one of the two is drawn. A command that changes a side of a
//! cell therefore changes the facing side of the cells across it, or a line
//! switched off here would still be drawn from there.

use crate::direct_borders::{BorderEdges, direct_edge, is_drawn, removal, same_line};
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

    /// Whether a command about the sides `edges` is about this line; `None`
    /// for one across the cell, which a command names by asking for it.
    fn is_among(self, edges: BorderEdges) -> Option<bool> {
        match self {
            Self::Top => Some(edges.top),
            Self::Left => Some(edges.left),
            Self::Bottom => Some(edges.bottom),
            Self::Right => Some(edges.right),
            Self::Down | Self::Up => None,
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
                direct_edge(&want, line.of(&had), shown, inherited, None, false, theme);
        }
    }
    (next != had).then(|| (next != CellBorders::default()).then_some(next))
}

/// The own lines `cells` of `table` and the cells beside them have to have
/// for `asked` to show ([`lines_showing`]): each of `cells` gets its lines,
/// and a cell across a named side the same line on its facing side, unless
/// `asked` names that side of it too. A cell that reaches past `cells` (a
/// merged one) keeps its side, which is the line of others as well; so does one
/// that a content control holds fast (issue #1045).
pub(crate) fn line_edits(
    doc: &DocumentTree,
    table: &Table,
    cells: &[Cell],
    asked: &CellBorders,
) -> Vec<(Cell, Option<CellBorders>)> {
    let named: HashSet<Cell> = cells.iter().copied().collect();
    let fixed = table.fixed_cells();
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
                let stays = has_its_own || fixed.contains(&other);
                let mut sides = table.across(other, facing).into_iter();
                if !stays && sides.all(|c| named.contains(&c)) {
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

/// `want` as the lines `cell` has to change, of its sides `edges` alone: one
/// is asked for only where it looks different now, a diagonal only where
/// `want` names it.
pub(crate) fn changed_lines(
    doc: &DocumentTree,
    table: &Table,
    (row, i): Cell,
    (want, edges): (&CellBorders, BorderEdges),
) -> Option<CellBorders> {
    let (shown, _) = CellReader::new(table, doc).lines(table, row, i)?;
    let theme = doc.theme.as_deref();
    let mut asked = CellBorders::default();
    for line in Line::ALL {
        let stroke = line.of(want).clone();
        let seen = line.of(&shown).clone().map(|s| s.in_theme(theme));
        let named = line.is_among(edges).unwrap_or(stroke.is_some());
        if named && !same_line(&stroke, &seen) {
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
    /// The line one sees at that side: the cell's own, or, when it draws
    /// none, the one of the cell across it. Style `BorderStyle::None` = none.
    pub lines: CellBorders,
}

impl Table {
    /// Issues #1067 / #955 — the look the cells of `rect` share; `format` is
    /// what the table resolves to.
    pub fn shared_cell_look(&self, format: &TableFormat, rect: GridRect) -> SharedCellLook {
        let cells = self.owners_in_rect(rect);
        let fill_of = |&(row, i): &Cell| {
            let shown = format.cell(row, i).and_then(|c| c.shading);
            shown.unwrap_or(NO_COLOR)
        };
        let drawn = |(row, i): Cell, line: Line| {
            let stroke = line.of(&format.cell(row, i)?.borders);
            stroke.clone().filter(|_| is_drawn(stroke))
        };
        let across = |cell: Cell, line: Line| {
            let facing = line.facing().filter(|_| !format.is_spaced())?;
            let mut others = self.across(cell, line).into_iter();
            others.find_map(|other| drawn(other, facing))
        };
        let mut look = SharedCellLook {
            fill: agree(cells.iter().map(fill_of)),
            lines: CellBorders::default(),
        };
        for line in Line::ALL {
            let seen = |&cell: &Cell| {
                let stroke = drawn(cell, line).or_else(|| across(cell, line));
                stroke.unwrap_or_else(removal)
            };
            *line.of_mut(&mut look.lines) = agree(cells.iter().map(seen));
        }
        look
    }
}

fn agree<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}
