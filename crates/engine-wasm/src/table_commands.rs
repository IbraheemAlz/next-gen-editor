//! Issue #864 — the table tools behind "Table design" and "Table layout":
//! styles and style options, Table Properties, distribute, AutoFit, sort.
//!
//! Every handler edits the tree the selection addresses (a story's too)
//! through `Engine::apply_table_edit`: one undo step, none when nothing
//! changed. What a command needs from the LAID-OUT table (the widths
//! "Distribute Columns" makes even) is measured here and recorded in the
//! crash-recovery journal ([`Engine::table_journal_entry`]), because a
//! replay has no layout.
//!
//! With Track Changes on, what a table, its rows and its cells were is
//! recorded (issue #660, `engine::PropsChange`): every handler that sets them
//! another way goes through `Engine::apply_table_format`. The paragraph
//! alignment of the nine-button grid is recorded like any other.

use super::*;
use crate::table_selection::Reshape;
use bridge::{TableAxis, TableStyleSection as Section};
use engine::builtin_table_styles as builtin;

/// A row / column list in twips, as the engine crate takes it.
type Twips = Vec<i32>;

fn to_twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

fn to_pt(twips: i32) -> f32 {
    twips as f32 / 20.0
}

/// `left` in the file is the start side (`<w:bidiVisual/>`: the right one).
fn cell_margins(m: bridge::CellMarginSides) -> engine::CellMargins {
    engine::CellMargins {
        top_twips: m.top.map(to_twips),
        left_twips: m.start.map(to_twips),
        bottom_twips: m.bottom.map(to_twips),
        right_twips: m.end.map(to_twips),
    }
}

fn wire_margins(m: engine::CellMargins) -> bridge::CellMarginSides {
    bridge::CellMarginSides {
        top: m.top_twips.map(to_pt),
        start: m.left_twips.map(to_pt),
        bottom: m.bottom_twips.map(to_pt),
        end: m.right_twips.map(to_pt),
    }
}

fn wire_fill(fill: [u8; 4]) -> bridge::CellFill {
    if fill == engine::text_ground::NO_COLOR {
        return bridge::CellFill::None;
    }
    let color = crate::rgba_to_bridge_color(fill);
    bridge::CellFill::Color { color }
}

pub(crate) fn sort_kind(kind: bridge::TableSortKind) -> engine::SortKind {
    match kind {
        bridge::TableSortKind::Text => engine::SortKind::Text,
        bridge::TableSortKind::Number => engine::SortKind::Number,
        bridge::TableSortKind::Date => engine::SortKind::Date,
    }
}

fn cell_width(w: bridge::TableWidth) -> engine::CellWidth {
    match w {
        bridge::TableWidth::Auto => engine::CellWidth::Auto,
        bridge::TableWidth::Points { points } => engine::CellWidth::Dxa(to_twips(points)),
        bridge::TableWidth::Percent { percent } => {
            engine::CellWidth::Pct((percent * 50.0).round() as u16)
        }
    }
}

fn wire_width(w: Option<engine::CellWidth>) -> bridge::TableWidth {
    match w {
        Some(engine::CellWidth::Dxa(w)) if w > 0 => bridge::TableWidth::Points { points: to_pt(w) },
        Some(engine::CellWidth::Pct(p)) if p > 0 => bridge::TableWidth::Percent {
            percent: f32::from(p) / 50.0,
        },
        _ => bridge::TableWidth::Auto,
    }
}

fn row_height(h: bridge::TableRowHeight) -> engine::RowHeight {
    match h {
        bridge::TableRowHeight::Auto => engine::RowHeight::Auto,
        bridge::TableRowHeight::AtLeast { points } => engine::RowHeight::AtLeast {
            twips: to_twips(points),
        },
        bridge::TableRowHeight::Exactly { points } => engine::RowHeight::Exact {
            twips: to_twips(points),
        },
    }
}

fn wire_height(h: engine::RowHeight) -> bridge::TableRowHeight {
    match h {
        engine::RowHeight::Auto => bridge::TableRowHeight::Auto,
        engine::RowHeight::AtLeast { twips } => bridge::TableRowHeight::AtLeast {
            points: to_pt(twips),
        },
        engine::RowHeight::Exact { twips } => bridge::TableRowHeight::Exactly {
            points: to_pt(twips),
        },
    }
}

fn look_of(o: bridge::TableStyleOptions) -> engine::TableLook {
    engine::TableLook {
        first_row: o.header_row,
        last_row: o.total_row,
        first_column: o.first_column,
        last_column: o.last_column,
        no_h_band: !o.banded_rows,
        no_v_band: !o.banded_columns,
    }
}

fn options_of(look: engine::TableLook) -> bridge::TableStyleOptions {
    bridge::TableStyleOptions {
        header_row: look.first_row,
        total_row: look.last_row,
        first_column: look.first_column,
        last_column: look.last_column,
        banded_rows: !look.no_h_band,
        banded_columns: !look.no_v_band,
    }
}

fn css(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// The value all of `values` share.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// The gallery tile of table style `id`: the engine's own resolver over a
/// small table with the options `look`.
fn tile(
    doc: &DocumentTree,
    id: String,
    name: String,
    section: Section,
    look: engine::TableLook,
) -> bridge::TableStyleTile {
    let n = bridge::TABLE_STYLE_TILE_SIZE;
    let styled = doc.with_table_style(&id);
    let named = styled.as_ref().and_then(|d| d.table_style_for(&id));
    let table = engine::Table {
        grid: vec![1000; n],
        props: engine::TableProperties {
            table_style_id: Some(named.unwrap_or(&id).to_owned()),
            look: Some(look),
            ..Default::default()
        },
        rows: vec![
            engine::TableRow {
                cells: vec![engine::TableCell::default(); n],
                ..Default::default()
            };
            n
        ]
        .into(),
        ..Default::default()
    };
    let format = styled.as_ref().unwrap_or(doc).table_format(&table);
    let edge = |stroke: &Option<engine::BorderStroke>| {
        stroke
            .as_ref()
            .filter(|s| s.style != engine::BorderStyle::None)
            .map(|s| css(s.color.unwrap_or([0, 0, 0, 255])))
    };
    let mut cells = Vec::with_capacity(n * n);
    for r in 0..n {
        for c in 0..n {
            let run = format.layer(r, c).map(|l| &l.run);
            let mut out = bridge::TableStyleTileCell {
                text: run
                    .and_then(|r| r.resolve_color(doc.theme.as_deref()))
                    .map(css),
                bold: run.and_then(|r| r.bold).unwrap_or(false),
                ..Default::default()
            };
            if let Some(cell) = format.cell(r, c) {
                out.fill = cell.shading.map(css);
                out.top = edge(&cell.borders.top);
                out.start = edge(&cell.borders.left);
                out.bottom = edge(&cell.borders.bottom);
                out.end = edge(&cell.borders.right);
            }
            cells.push(out);
        }
    }
    bridge::TableStyleTile {
        id,
        name,
        section,
        cells,
    }
}

/// `align` on every paragraph of the cells of `rect`; `None` when they all
/// have it.
fn align_cells(
    doc: &DocumentTree,
    table: &EngineBlockPath,
    rect: engine::GridRect,
    align: bridge::Alignment,
    review: Option<engine::ReviewStamp<'_>>,
) -> Option<DocumentTree> {
    let mut out: Option<DocumentTree> = None;
    for (row, cell) in doc.table_at_path(table)?.owners_in_rect(rect) {
        let base = out.as_ref().unwrap_or(doc);
        let mut path = table.clone();
        path.steps.push(engine::PathStep::Cell {
            row: row as u32,
            col: cell as u32,
        });
        let Some((first, last)) = base.cell_paragraph_bounds(&path) else {
            continue;
        };
        let end = base.paragraph_at_path(&last).map_or(0, |p| p.text.len());
        let start = EnginePos {
            path: first,
            offset: 0,
        };
        let end = EnginePos {
            path: last,
            offset: end as u32,
        };
        let next =
            base.paragraph_command(start, end, review, |d, s, e| align_range(d, s, e, align));
        out = next.or(out);
    }
    out
}

/// Issue #1104 — the view stays when columns go (measured in Word for the web
/// and Google Docs): the caret is in the table's first row then, which may be
/// pages away. The next key brings it into view.
pub(crate) fn deletes_columns(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::DeleteColumn { .. }
            | Command::DeleteTableSelection {
                axis: TableAxis::Columns
            }
    )
}

impl Engine {
    /// `Command::ApplyTableStyle`.
    pub(crate) fn do_apply_table_style(
        &mut self,
        path: bridge::BlockPath,
        style_id: Option<String>,
    ) -> Event {
        if let Err(e) = self.validate_table_cmd("ApplyTableStyle", &path, None, None, |_| Ok(())) {
            return *e;
        }
        if let Some(id) = &style_id
            && builtin::builtin_table_style_name(id).is_none()
            && !self.undo.current().table_styles.contains_key(id)
        {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "ApplyTableStyle: the document has no such table style",
            );
        }
        let epath = bridge_to_engine_path(path);
        let done = match &style_id {
            Some(id) => format!("Table style {}", self.table_style_name(id)),
            None => "Table style cleared".to_owned(),
        };
        self.apply_table_format(
            &epath,
            |d| d.try_apply_table_style(&epath, style_id.as_deref()),
            &done,
        )
    }

    /// The name the gallery shows for a table style.
    fn table_style_name(&self, id: &str) -> String {
        self.undo
            .current()
            .table_styles
            .get(id)
            .map(|s| s.name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| builtin::builtin_table_style_name(id))
            .unwrap_or_else(|| id.to_owned())
    }

    /// `Command::GetTableStyleGallery`: the document's own table styles by
    /// name, then Word's built-in ones in `accent`, drawn with the style
    /// options of the table the selection is in.
    pub(crate) fn do_get_table_style_gallery(&self, accent: Option<u8>) -> Event {
        let doc = self.undo.current();
        let (look, current) = self
            .selected_cells()
            .and_then(|(path, _)| {
                self.with_selection_doc(|d| {
                    d.table_at_path(&bridge_to_engine_path(path))
                        .map(|t| (t.props.effective_look(), t.props.table_style_id.clone()))
                })
            })
            .unwrap_or((engine::TableLook::INSERTED, None));
        let current = current.and_then(|id| doc.builtin_table_style_of(&id));
        let current = current.as_deref();
        let accent = accent
            .or_else(|| current.and_then(builtin::builtin_table_accent))
            .unwrap_or(1)
            .min(6);
        /* The document's own version of a built-in is that built-in's
        tile, whatever id it has. */
        let is_builtin = |id: &str| {
            let builtin = doc.builtin_table_style_of(id);
            builtin.is_some_and(|b| doc.table_style_for(&b) == Some(id))
        };
        let mut own: Vec<(String, String)> = doc
            .table_styles
            .values()
            .filter(|s| !s.is_default && !is_builtin(&s.id))
            .map(|s| (self.table_style_name(&s.id), s.id.clone()))
            .collect();
        engine::sort::natural(&mut own);
        let tiles = own
            .into_iter()
            .map(|(name, id)| (id, name, Section::Document))
            .chain(
                builtin::builtin_table_gallery(accent)
                    .into_iter()
                    .map(|(id, name, s)| {
                        let section = match s {
                            builtin::TableStyleSection::Plain => Section::Plain,
                            builtin::TableStyleSection::Grid => Section::Grid,
                            builtin::TableStyleSection::List => Section::List,
                        };
                        let own = doc.table_style_for(&id).map(str::to_owned);
                        (own.unwrap_or(id), name, section)
                    }),
            )
            .map(|(id, name, section)| tile(doc, id, name, section, look))
            .collect();
        Event::TableStyleGallery {
            accent,
            style_in_accent: current.and_then(|id| builtin::builtin_table_in_accent(id, accent)),
            swatches: builtin::builtin_table_swatches(doc.theme.as_deref())
                .into_iter()
                .map(css)
                .collect(),
            tiles,
        }
    }

    /// The innermost table the selection is in and the grid rectangle of it
    /// that is selected: the cell rectangle, the cells a text selection
    /// runs through, or the caret's cell.
    pub(crate) fn selected_cells(&self) -> Option<(bridge::BlockPath, engine::GridRect)> {
        let sel = self.selection.as_ref()?;
        if let SelectionKind::TableCells {
            table_path,
            from_row,
            from_col,
            to_row,
            to_col,
        } = &sel.kind
        {
            return Some((
                table_path.clone(),
                engine::GridRect {
                    top: *from_row.min(to_row),
                    left: *from_col.min(to_col),
                    bottom: *from_row.max(to_row),
                    right: *from_col.max(to_col),
                },
            ));
        }
        let (table, _) = self.cell_region_at(&sel.caret.path)?;
        let rect = self.selected_in(&table)?;
        Some((table, rect))
    }

    /// The grid rectangle of the table at `table` the selection runs through;
    /// `None` when neither end is in it.
    pub(crate) fn selected_in(&self, table: &BridgeBlockPath) -> Option<engine::GridRect> {
        let sel = self.selection.as_ref()?;
        let [anchor, caret] = [&sel.anchor, &sel.caret].map(|p| self.region_in(table, &p.path));
        let at = match (anchor, caret) {
            (Some(anchor), Some(caret)) => return Some(anchor.union(caret)),
            (None, None) => return None,
            (Some(at), None) | (None, Some(at)) => at,
        };
        /* Issue #615 — a selection that comes in from outside holds whole
        rows, from the table's edge on that side. */
        let (rows, columns) = self.with_selection_doc(|d| {
            let t = d.table_at_path(&bridge_to_engine_path(table.clone()))?;
            Some((t.rows.len() as u32, t.grid_width() as u32))
        })?;
        let anchor_first = ordered(sel.anchor.clone(), sel.caret.clone()).0 == sel.anchor;
        let below = anchor_first == anchor.is_none();
        Some(engine::GridRect {
            top: if below { 0 } else { at.top },
            left: 0,
            bottom: if below { at.bottom } else { rows.max(1) - 1 },
            right: columns.max(1) - 1,
        })
    }

    /// Whether nothing but text of one cell is selected, or nothing at all.
    pub(crate) fn selection_in_one_cell(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| {
            s.kind == SelectionKind::Linear
                && innermost_cell_path(&s.caret.path)
                    .is_some_and(|cell| s.anchor.path.steps.starts_with(&cell.steps))
        })
    }

    /// [`Self::selected_cells`] when both ends of the selection are in that
    /// table.
    pub(crate) fn selected_cells_of_one_table(
        &self,
    ) -> Option<(bridge::BlockPath, engine::GridRect)> {
        let (table, rect) = self.selected_cells()?;
        let anchor = &self.selection.as_ref()?.anchor.path;
        self.region_in(&table, anchor)
            .is_some()
            .then_some((table, rect))
    }

    /// The cell of the table at `table` the caret is in; `None` outside it.
    pub(crate) fn caret_region_in(&self, table: &bridge::BlockPath) -> Option<engine::GridRect> {
        self.region_in(table, &self.selection.as_ref()?.caret.path)
    }

    /// The cell of the table at `table` that holds `path`, at whatever depth
    /// below it; `None` for a path outside the table.
    pub(crate) fn region_in(
        &self,
        table: &bridge::BlockPath,
        path: &BridgeBlockPath,
    ) -> Option<engine::GridRect> {
        let rest = path.steps.strip_prefix(table.steps.as_slice())?;
        let &BridgePathStep::Cell { row, col } = rest.first()? else {
            return None;
        };
        self.with_selection_doc(|d| {
            d.table_at_path(&bridge_to_engine_path(table.clone()))?
                .cell_region(row, col)
        })
    }

    fn cell_region_at(
        &self,
        path: &BridgeBlockPath,
    ) -> Option<(bridge::BlockPath, engine::GridRect)> {
        let cell = innermost_cell_path(path)?;
        let (&BridgePathStep::Cell { row, col }, table) = cell.steps.split_last()? else {
            return None;
        };
        let table = BridgeBlockPath {
            steps: table.to_vec(),
        };
        let region = self.with_selection_doc(|d| {
            d.table_at_path(&bridge_to_engine_path(table.clone()))?
                .cell_region(row, col)
        })?;
        Some((table, region))
    }

    /// The row heights and column widths the table at `path` is laid out
    /// with, in twips; `None` without a layout (a crash-recovery replay). A
    /// row is as high as its `<w:trHeight>` would say (issue #875): an
    /// exact one with its top border, any other without it, the last one
    /// without the line that closes the table.
    pub(crate) fn measure_table(
        &self,
        doc: &DocumentTree,
        path: &EngineBlockPath,
    ) -> Option<(Twips, Twips)> {
        self.measure(doc, path, doc.table_at_path(path)?)
    }

    /// [`Self::measure_table`] for `table` standing at `path`. A row nothing
    /// of which shows (issue #915) is 0 high.
    fn measure(
        &self,
        doc: &DocumentTree,
        path: &EngineBlockPath,
        table: &engine::Table,
    ) -> Option<(Twips, Twips)> {
        let (lines, columns) = self.measure_lines(doc, path, table)?;
        let mut rows = vec![0; table.rows.len()];
        for (row, height) in lines {
            if let Some(of_row) = rows.get_mut(row as usize) {
                *of_row = height;
            }
        }
        Some((rows, columns))
    }

    /// The same, each height with its row: one of which nothing shows (issue
    /// #915) has none.
    pub(crate) fn measure_lines(
        &self,
        doc: &DocumentTree,
        path: &EngineBlockPath,
        table: &engine::Table,
    ) -> Option<(Vec<(u32, i32)>, Twips)> {
        let cfg = self.layout_cfg.as_ref()?;
        if !self.has_faces() {
            return None;
        }
        let scale = self.scale();
        let room = twips_to_layout_px(doc.text_area_at(path).width_twips()?, scale);
        let depth = (path.steps.len() / 2) as u32;
        let fonts = self.font_stack(&cfg.font_id);
        let mut cache = self.layout_cache.borrow_mut();
        let sctx = StyleContext::of(doc);
        let mut tl = TableLayout::new(&fonts, cfg, scale, sctx, &mut cache);
        let laid = layout_table_box_at(&mut tl, table, room, depth);
        /* The rows of `laid` are those that show. */
        let shown = sctx.hidden.shown_table(table);
        let shown = shown.as_ref().map_or(table, |(shown, _)| shown);
        let styled = tl.styled(shown, depth);
        let twips = |px: f32| (px / scale * 20.0).round() as i32;
        let height = |(ri, r): (usize, &TableRowBox)| {
            let beside = styled.rooms.beside_height(ri, r.exact_height);
            (r.source_row, twips(r.size.height - r.closing() - beside))
        };
        Some((
            laid.rows.iter().enumerate().map(height).collect(),
            laid.columns.iter().map(|&w| twips(w)).collect(),
        ))
    }

    /// The one height rows `from ..= to` can share: their average, or what
    /// the fullest of them needs when that is more.
    fn even_row_height(
        &self,
        doc: &DocumentTree,
        path: &EngineBlockPath,
        (from, to): (usize, usize),
    ) -> Option<Twips> {
        let table = doc.table_at_path(path)?;
        let laid = self.measure(doc, path, table)?.0;
        let mut bare = table.clone();
        for row in &mut bare.rows {
            row.props.height = Some(engine::RowHeight::Auto);
        }
        let needed = self.measure(doc, path, &bare)?.0;
        let rows = laid.get(from..=to)?.iter().filter(|&&h| h > 0);
        let sum: i64 = rows.clone().map(|&h| i64::from(h)).sum();
        let average = sum.checked_div(rows.count() as i64)?;
        let fullest = needed.get(from..=to)?.iter().copied().max()?;
        Some(vec![(average as i32).max(fullest); laid.len()])
    }

    /// `Command::GetTableProperties`: the table the selection is in, as the
    /// Table Properties dialog and the table menus show it.
    pub(crate) fn do_get_table_properties(&self) -> Event {
        Event::TableProperties {
            table: self.table_report(),
        }
    }

    fn table_report(&self) -> Option<bridge::TablePropertiesReport> {
        let (table_path, rect) = self.selected_cells()?;
        let path = bridge_to_engine_path(table_path.clone());
        let doc = self.with_selection_page(DocumentTree::clone);
        let t = doc.table_at_path(&path)?;
        let format = doc.table_format(t);
        let props = t.shared_props(&format, rect);
        let look = t.shared_cell_look(&format, rect);
        let measured = self.measure_table(&doc, &path);
        let shown = |sizes: Option<&Twips>, from: u32, to: u32| {
            let sizes = sizes?.get(from as usize..=to as usize)?;
            shared(sizes.iter().copied().filter(|&s| s > 0)).map(to_pt)
        };
        let (rows, columns) = match &measured {
            Some((rows, columns)) => (Some(rows), Some(columns)),
            None => (None, None),
        };
        let horizontal = shared(
            doc.cell_rect_targets(&path, (rect.top, rect.bottom), (rect.left, rect.right))
                .iter()
                .filter_map(|target| doc.paragraph_at_path(&target.path))
                .map(|p| p.props.alignment.unwrap_or(engine::Alignment::Start)),
        );
        Some(bridge::TablePropertiesReport {
            row_count: t.rows.len() as u32,
            column_count: t.grid_width() as u32,
            from_row: rect.top,
            from_col: rect.left,
            to_row: rect.bottom,
            to_col: rect.right,
            alignment: match format.props.alignment {
                Some(engine::Alignment::Center) => bridge::TableAlignment::Center,
                Some(engine::Alignment::End) => bridge::TableAlignment::End,
                _ => bridge::TableAlignment::Start,
            },
            indent_pt: to_pt(format.props.indent_twips.unwrap_or(0)),
            width: wire_width(t.props.width),
            style_id: t.props.table_style_id.clone(),
            style_options: options_of(t.props.effective_look()),
            autofit: !format.is_fixed(),
            bidi_visual: doc.table_is_bidi_visual(t),
            sortable: !t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .any(|c| c.props.v_merge != engine::VMergeRole::None),
            width_shown_pt: columns.map(|c| to_pt(c.iter().sum())),
            draws_heading_row: doc.draws_heading_row(t),
            default_margins: wire_margins(format.props.cell_margins.resolved().into()),
            header: props.header,
            header_rows: format.header_rows() as u32,
            allow_break: props.cant_split.map(|c| !c),
            row_height: props.height.map(wire_height),
            row_height_shown_pt: shown(rows, rect.top, rect.bottom),
            column_width: props.column_width.map(|w| wire_width(Some(w))),
            column_width_shown_pt: shown(columns, rect.left, rect.right),
            vertical: props.v_align.map(|v| match v {
                engine::VerticalAlign::Top => bridge::CellVerticalAlignment::Top,
                engine::VerticalAlign::Center => bridge::CellVerticalAlignment::Center,
                engine::VerticalAlign::Bottom => bridge::CellVerticalAlignment::Bottom,
            }),
            horizontal: horizontal.map(|a| match a {
                engine::Alignment::Start => BridgeAlignment::Start,
                engine::Alignment::Center => BridgeAlignment::Center,
                engine::Alignment::End => BridgeAlignment::End,
                engine::Alignment::Justify => BridgeAlignment::Justify,
            }),
            fill: look.fill.map(wire_fill),
            borders: border_wire::shared_lines_to_bridge(&look.lines),
            margins: wire_margins(props.margins),
            own_margins: props.own_margins,
            text_direction: props.text_turn.map(|turn| match turn {
                None => bridge::CellTextDirection::Horizontal,
                Some(engine::TextTurn::Down) => bridge::CellTextDirection::Down,
                Some(engine::TextTurn::Up) => bridge::CellTextDirection::Up,
            }),
            table_path,
        })
    }

    /// `Command::SetTableProperties`: everything one OK of the dialog (or
    /// one menu entry) changes, as one undo step.
    pub(crate) fn do_set_table_properties(
        &mut self,
        path: bridge::BlockPath,
        patch: bridge::TablePropertiesPatch,
    ) -> Event {
        /* Exhaustive: a new wire field is applied here or does not build. */
        let bridge::TablePropertiesPatch {
            bidi_visual,
            alignment,
            style_options,
            indent_pt,
            width,
            rows,
            columns,
            cells,
            cell_margins: default_margins,
        } = patch;
        /* Issue #116 — the same validated boundary as every table
        command (typed error for a path that is no table). */
        if let Err(e) = self.validate_table_cmd("SetTableProperties", &path, None, None, |_| Ok(()))
        {
            return *e;
        }
        let done = match (&bidi_visual, &alignment, &style_options, &rows, &cells) {
            (Some(true), ..) => "Table set to right-to-left",
            (Some(false), ..) => "Table set to left-to-right",
            (None, None, Some(_), None, None) => "Table style options changed",
            (None, None, None, Some(r), None) if r.header == Some(true) => "Header rows set",
            (None, None, None, Some(r), None) if r.header == Some(false) => "Header rows removed",
            (None, None, None, None, Some(c))
                if c.fill.is_none() && c.borders.is_none() && c.margins.is_none() =>
            {
                if c.text_direction.is_some() {
                    "Text direction changed"
                } else {
                    "Cells aligned"
                }
            }
            _ => "Table properties changed",
        };
        let rect = cells.as_ref().map(|c| engine::GridRect {
            top: c.from_row.min(c.to_row),
            left: c.from_col.min(c.to_col),
            bottom: c.from_row.max(c.to_row),
            right: c.from_col.max(c.to_col),
        });
        let horizontal = cells.as_ref().and_then(|c| c.horizontal);
        let edit = engine::TablePropsEdit {
            bidi_visual,
            alignment: alignment.map(|a| match a {
                bridge::TableAlignment::Start => engine::Alignment::Start,
                bridge::TableAlignment::Center => engine::Alignment::Center,
                bridge::TableAlignment::End => engine::Alignment::End,
            }),
            indent_twips: indent_pt.map(to_twips),
            width: width.map(cell_width),
            look: style_options.map(look_of),
            rows: rows.map(|r| engine::RowPropsEdit {
                rows: (r.from, r.to),
                header: r.header,
                cant_split: r.allow_break.map(|b| !b),
                height: r.height.map(row_height),
            }),
            columns: columns.and_then(|c| {
                Some(engine::ColumnPropsEdit {
                    cols: (c.from, c.to),
                    width: cell_width(c.width?),
                })
            }),
            cells: cells.zip(rect).map(|(c, rect)| engine::CellPropsEdit {
                rect,
                v_align: c.vertical.map(|v| match v {
                    bridge::CellVerticalAlignment::Top => engine::VerticalAlign::Top,
                    bridge::CellVerticalAlignment::Center => engine::VerticalAlign::Center,
                    bridge::CellVerticalAlignment::Bottom => engine::VerticalAlign::Bottom,
                }),
                text_direction: c.text_direction.map(|d| match d {
                    bridge::CellTextDirection::Horizontal => engine::CellTextDirection::LrTb,
                    bridge::CellTextDirection::Down => engine::CellTextDirection::TbRl,
                    bridge::CellTextDirection::Up => engine::CellTextDirection::BtLr,
                }),
                fill: c.fill.map(|f| match f {
                    bridge::CellFill::None => None,
                    bridge::CellFill::Color { color } => Some([color.r, color.g, color.b, color.a]),
                }),
                borders: c.borders.map(border_wire::lines_to_engine),
                margins: c.margins.map(|m| match m {
                    bridge::CellMarginsPatch::Table => None,
                    bridge::CellMarginsPatch::Own { margins } => Some(cell_margins(margins)),
                }),
            }),
            cell_margins: default_margins.map(cell_margins),
        };
        let epath = bridge_to_engine_path(path);
        let date = self.tracking_changes.then(|| self.current_review_date());
        let author = self.review_author.clone();
        self.apply_table_format(
            &epath,
            |d| {
                let edited = d.try_edit_table_props(&epath, &edit);
                let (Some(align), Some(rect)) = (horizontal, rect) else {
                    return edited;
                };
                let review = date.as_deref().map(|date| engine::ReviewStamp {
                    author: &author,
                    date,
                });
                let base = edited.as_ref().unwrap_or(d);
                align_cells(base, &epath, rect, align, review).or(edited)
            },
            done,
        )
    }

    /// `Command::DistributeTable`.
    pub(crate) fn do_distribute_table(
        &mut self,
        path: bridge::BlockPath,
        axis: TableAxis,
        (from, to): (u32, u32),
        measured: Twips,
    ) -> Event {
        let last = from.max(to);
        let (row, col) = match axis {
            TableAxis::Rows => (Some(last), None),
            TableAxis::Columns => (None, Some(last)),
        };
        if let Err(e) = self.validate_table_cmd("DistributeTable", &path, row, col, |_| Ok(())) {
            return *e;
        }
        let epath = bridge_to_engine_path(path);
        let measured = match axis {
            _ if !measured.is_empty() => measured,
            TableAxis::Columns => self.shown_columns(&epath),
            TableAxis::Rows => self
                .even_row_height(
                    &self.with_selection_page(DocumentTree::clone),
                    &epath,
                    (from.min(to) as usize, last as usize),
                )
                .unwrap_or_default(),
        };
        self.apply_table_format(
            &epath,
            |d| match axis {
                TableAxis::Rows => d.try_distribute_rows(&epath, (from, to), &measured),
                TableAxis::Columns => d.try_distribute_columns(&epath, (from, to), &measured),
            },
            match axis {
                TableAxis::Rows => "Rows distributed evenly",
                TableAxis::Columns => "Columns distributed evenly",
            },
        )
    }

    /// `Command::AutoFitTable`.
    pub(crate) fn do_autofit_table(
        &mut self,
        path: bridge::BlockPath,
        mode: bridge::TableAutoFit,
        measured: Twips,
    ) -> Event {
        if let Err(e) = self.validate_table_cmd("AutoFitTable", &path, None, None, |_| Ok(())) {
            return *e;
        }
        let epath = bridge_to_engine_path(path);
        let measured = if !measured.is_empty() {
            measured
        } else if mode == bridge::TableAutoFit::Contents
            && let Some(fitted) = self.with_selection_page(|d| {
                d.try_autofit_table(&epath, engine::AutoFit::Contents, &[])
            })
        {
            self.measure_table(&fitted, &epath)
                .map(|(_, columns)| columns)
                .unwrap_or_default()
        } else {
            self.shown_columns(&epath)
        };
        let (mode, done) = match mode {
            bridge::TableAutoFit::Contents => {
                (engine::AutoFit::Contents, "Table fitted to its contents")
            }
            bridge::TableAutoFit::Window => {
                (engine::AutoFit::Window, "Table fitted to the page width")
            }
            bridge::TableAutoFit::Fixed => (engine::AutoFit::Fixed, "Column widths fixed"),
        };
        self.apply_table_format(
            &epath,
            |d| d.try_autofit_table(&epath, mode, &measured),
            done,
        )
    }

    /// The laid-out column widths; none without a layout.
    fn shown_columns(&self, path: &EngineBlockPath) -> Twips {
        self.with_selection_page(|d| self.measure_table(d, path))
            .map(|(_, columns)| columns)
            .unwrap_or_default()
    }

    /// Issue #708 — the journalled form of a command that measured the
    /// table: the sizes it left. Applied to the table as it was, they give
    /// the table as it is now (sizes made even are even whatever they were
    /// read from). `None` for every other command.
    pub(crate) fn table_journal_entry(&self, cmd: &Command) -> Option<Command> {
        let sizes = |path: &bridge::BlockPath, axis: TableAxis| {
            self.with_selection_doc(|d| {
                let t = d.table_at_path(&bridge_to_engine_path(path.clone()))?;
                Some(match axis {
                    TableAxis::Columns => t.grid.clone(),
                    TableAxis::Rows => t
                        .rows
                        .iter()
                        .map(|r| match r.props.height {
                            Some(
                                engine::RowHeight::AtLeast { twips }
                                | engine::RowHeight::Exact { twips },
                            ) => twips,
                            _ => 0,
                        })
                        .collect(),
                })
            })
            .unwrap_or_default()
        };
        match cmd {
            Command::DistributeTable {
                table_path,
                axis,
                from,
                to,
                ..
            } => Some(Command::DistributeTable {
                table_path: table_path.clone(),
                axis: *axis,
                from: *from,
                to: *to,
                measured: sizes(table_path, *axis),
            }),
            Command::AutoFitTable {
                table_path, mode, ..
            } => Some(Command::AutoFitTable {
                table_path: table_path.clone(),
                mode: *mode,
                measured: sizes(table_path, TableAxis::Columns),
            }),
            _ => None,
        }
    }

    /// The rows or columns the selection touches, with their table and the
    /// column the selection begins in. A caret in a merged cell stands for
    /// the first row (column) it spans, as `DeleteRow` has it; several cells
    /// for all of theirs.
    pub(crate) fn selected_lines(
        &self,
        axis: TableAxis,
    ) -> Option<(bridge::BlockPath, engine::TableLines, u32)> {
        let (path, rect) = self.selected_cells()?;
        let in_one_cell = self.selection_in_one_cell();
        let last = |from: u32, to: u32| if in_one_cell { from } else { to };
        let lines = match axis {
            TableAxis::Rows => engine::TableLines::Rows(rect.top, last(rect.top, rect.bottom)),
            TableAxis::Columns => {
                engine::TableLines::Columns(rect.left, last(rect.left, rect.right))
            }
        };
        Some((path, lines, rect.left))
    }

    /// `Command::DeleteTableSelection` (issue #1064).
    pub(crate) fn do_delete_table_selection(&mut self, axis: TableAxis) -> Event {
        let Some((table, lines, col)) = self.selected_lines(axis) else {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "DeleteTableSelection: the selection is in no table",
            );
        };
        self.delete_table_lines("DeleteTableSelection", table, lines, col)
    }

    /// `Command::DeleteTable`, and with `line` `DeleteRow` / `DeleteColumn`:
    /// the caller names what goes. Issue #1104 — the caret goes where the
    /// selection's own commands put it, never to the end of the document.
    pub(crate) fn do_delete_from_table(
        &mut self,
        command: &str,
        table: bridge::BlockPath,
        line: Option<engine::TableLines>,
    ) -> Event {
        let (row, col) = match line {
            Some(engine::TableLines::Rows(row, _)) => (Some(row), None),
            Some(engine::TableLines::Columns(col, _)) => (None, Some(col)),
            None => (None, None),
        };
        if let Err(e) = self.validate_table_cmd(command, &table, row, col, |_| Ok(())) {
            return *e;
        }
        let col = self.caret_region_in(&table).map_or(0, |r| r.left);
        let lines = line.unwrap_or_else(|| {
            let epath = bridge_to_engine_path(table.clone());
            let rows = self.with_selection_doc(|d| d.table_at_path(&epath).map(|t| t.rows.len()));
            engine::TableLines::Rows(0, rows.unwrap_or(1).max(1) as u32 - 1)
        });
        self.delete_table_lines(command, table, lines, col)
    }

    /// `lines` of `table` go in one step, recorded in review mode; the caret,
    /// which came from column `col`, goes to what took their place
    /// ([`DocumentTree::delete_table_lines`]).
    fn delete_table_lines(
        &mut self,
        command: &str,
        table: bridge::BlockPath,
        lines: engine::TableLines,
        col: u32,
    ) -> Event {
        if matches!(lines, engine::TableLines::Columns(..))
            && let Some(refused) = self.refuse_untracked(&format!("{command}: deleted columns"))
        {
            return refused;
        }
        let epath = bridge_to_engine_path(table.clone());
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let Some((doc, place, whole)) = self.with_selection_page(|d| {
            let t = d.table_at_path(&epath)?;
            let whole = match lines {
                engine::TableLines::Rows(a, b) => a == 0 && b as usize + 1 >= t.rows.len(),
                engine::TableLines::Columns(a, b) => a == 0 && b as usize + 1 >= t.grid_width(),
            };
            let (doc, caret) = d.delete_table_lines(&epath, lines, col, review)?;
            /* Issue #1446 — rows that are struck already stay as they are. */
            let doc = (!doc.blocks.ptr_eq(&d.blocks)).then_some(doc);
            Some((doc, caret, whole))
        }) else {
            return self.selection_changed();
        };
        let Some(doc) = doc else {
            let caret = self.selection.as_ref().map(|s| &s.caret);
            return match caret.is_some_and(|c| c.path.steps.starts_with(&table.steps)) {
                true => self.caret_goes_over(to_bridge_pos(place)),
                false => self.selection_changed(),
            };
        };
        let (n, one, many) = match lines {
            engine::TableLines::Rows(a, b) => (b - a + 1, "Row deleted", "rows deleted"),
            engine::TableLines::Columns(a, b) => (b - a + 1, "Column deleted", "columns deleted"),
        };
        self.announce(
            AnnouncementPriority::Polite,
            match n {
                _ if whole => "Table deleted".to_owned(),
                1 => one.to_owned(),
                n => format!("{n} {many}"),
            },
        );
        self.commit_table_edit(&table, doc, place)
    }

    /// The tail of an edit of `table` that says where the caret goes: to
    /// `place` when it stood in the table. Anywhere else it stays in its own
    /// text, which moved up when the table went from in front of it.
    pub(crate) fn commit_table_edit(
        &mut self,
        table: &bridge::BlockPath,
        doc: DocumentTree,
        place: engine::LogicalPos,
    ) -> Event {
        let outside = self
            .selection
            .as_ref()
            .map(|s| s.caret.clone())
            .filter(|c| !c.path.steps.starts_with(&table.steps));
        let caret = match outside {
            None => to_bridge_pos(place),
            Some(mut caret) => {
                let epath = bridge_to_engine_path(table.clone());
                let blocks = |d: &DocumentTree| engine::parent_container_len(d, &epath);
                let went = self
                    .with_selection_doc(blocks)
                    .unwrap_or(0)
                    .saturating_sub(blocks(&doc).unwrap_or(0));
                if let Some((BridgePathStep::Block { idx: gone }, container)) =
                    table.steps.split_last()
                    && caret.path.steps.starts_with(container)
                    && let Some(BridgePathStep::Block { idx }) =
                        caret.path.steps.get_mut(container.len())
                    && *idx > *gone
                {
                    *idx -= went as u32;
                }
                caret
            }
        };
        if self.story_active() {
            return self.commit_story_edit(&doc, caret);
        }
        self.push_table_edit(doc, Some(caret))
    }

    /// `Command::SortTable`.
    pub(crate) fn do_sort_table(
        &mut self,
        path: bridge::BlockPath,
        (from, to): (u32, u32),
        keys: Vec<bridge::TableSortKey>,
        header: bool,
    ) -> Event {
        if let Err(e) =
            self.validate_table_cmd("SortTable", &path, Some(from.max(to)), None, |_| Ok(()))
        {
            return *e;
        }
        let epath = bridge_to_engine_path(path.clone());
        let keys: Vec<engine::SortKey> = keys
            .into_iter()
            .map(|k| engine::SortKey {
                column: k.column,
                kind: sort_kind(k.kind),
                descending: k.descending,
            })
            .collect();
        let date = self.tracking_changes.then(|| self.current_review_date());
        if let Some(review) = self.review_stamp(date.as_deref()) {
            /* The rows are struck where they stood and put in anew where they
            go: no place of the text travels. */
            let sorted = self.with_selection_doc(|d| {
                d.tracked_sort_rows(&epath, (from, to), &keys, header, review)
            });
            return match sorted {
                Ok(sorted) => self.apply_table_edit(move |_| sorted, "Table sorted", true),
                Err(why) => sort_refused(why),
            };
        }
        let mut refusal = None;
        let evt = self.reshape_table(
            &path,
            Reshape::Sorts(from.min(to), from.max(to)),
            |d| {
                let sorted = d.try_sort_rows(&epath, (from, to), &keys, header);
                sorted.unwrap_or_else(|why| {
                    refusal = Some(why);
                    None
                })
            },
            "Table sorted",
        );
        match refusal {
            None => evt,
            Some(why) => sort_refused(why),
        }
    }
}

fn sort_refused(why: engine::SortRefusal) -> Event {
    let (kind, text) = match why {
        engine::SortRefusal::VerticalMerge => (
            bridge::ErrorKind::UnsupportedHere,
            "SortTable: a table with cells merged across rows cannot be sorted",
        ),
        engine::SortRefusal::BadKeys => (
            bridge::ErrorKind::InvalidArgument,
            "SortTable: one to three columns of the table are needed to sort by",
        ),
        engine::SortRefusal::Untrackable => (
            bridge::ErrorKind::CannotTrackChange,
            "SortTable: a row with a comment, a bookmark, a note or a content control would \
             have to change its place, which cannot be tracked; turn off Track Changes to sort",
        ),
        engine::SortRefusal::NoTable => (
            bridge::ErrorKind::NoSuchTarget,
            "SortTable: no table at that position",
        ),
    };
    Event::error_kind(kind, text)
}
