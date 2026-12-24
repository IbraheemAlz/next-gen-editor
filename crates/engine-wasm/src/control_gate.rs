//! Issue #1045 — the ONE gate of a content control's lock, right behind the
//! protection gate: every command that changes something of the document meets
//! it. What a command changes is its [`bridge::Reach`]; which lock is in its way
//! is the model's answer (`DocumentTree::control_refusal` for text that goes or
//! comes in, `DocumentTree::lock_refusal` for everything else). Here stands only
//! WHERE each command acts, as its handler finds it.

use super::*;
use bridge::{ClearFormattingScope, ProtectionClass, Reach, SelectionFormat, TableAxis};
use engine::content_control::{ControlKind, ControlRefusal};
use engine::{CellSplit, GridRect, RangeTarget, StoryRef, TableLines, TableTouch, Touch};

/// A text-box anchor: the paragraph it stands in and its byte there.
type Anchor = (EngineBlockPath, u32);

/// The range a formatting command names itself.
fn own_range(cmd: &Command) -> Option<&BridgeLogicalRange> {
    use Command as C;
    match cmd {
        C::ApplyFormatting { range, .. }
        | C::ApplyCharacterStyle { range, .. }
        | C::ApplyStyle { range, .. }
        | C::SetParagraphAlign { range, .. }
        | C::SetParagraphDirection { range, .. }
        | C::SetParagraphBorders { range, .. }
        | C::SetParagraphIndent { range, .. }
        | C::SetParagraphProperties { range, .. }
        | C::SetParagraphSpacing { range, .. }
        | C::SetParagraphShading { range, .. }
        | C::SetLineSpacing { range, .. }
        | C::SetTabStops { range, .. }
        | C::SuppressLineNumbers { range, .. }
        | C::ToggleList { range, .. }
        | C::SetListFormat { range, .. }
        | C::ChangeListLevel { range, .. } => range.as_ref(),
        _ => None,
    }
}

/// What `SplitCells` asks for, and of which table.
pub(crate) fn asked_split(cmd: &Command) -> Option<(&BridgeBlockPath, CellSplit)> {
    let Command::SplitCells {
        table_path,
        from_row,
        from_col,
        to_row,
        to_col,
        columns,
        rows,
        merge_first,
    } = cmd
    else {
        return None;
    };
    let split = CellSplit {
        cells: GridRect {
            top: *from_row,
            left: *from_col,
            bottom: *to_row,
            right: *to_col,
        },
        columns: *columns,
        rows: *rows,
        merge_first: *merge_first,
    };
    Some((table_path, split))
}

fn one_cell(row: u32, col: u32) -> TableTouch {
    TableTouch::Cells(GridRect {
        top: row,
        left: col,
        bottom: row,
        right: col,
    })
}

/// The table a command is about and what it changes of it.
fn table_touches(cmd: &Command) -> Option<(&BridgeBlockPath, Vec<TableTouch>)> {
    use Command as C;
    use TableTouch as T;
    let (path, touch) = match cmd {
        C::DeleteTable { path } => (path, T::Gone),
        C::InsertRow {
            table_path,
            row,
            side,
        } => {
            let behind = u32::from(matches!(side, bridge::InsertSide::After));
            (table_path, T::RowInserted(row.saturating_add(behind)))
        }
        C::DeleteRow { table_path, row } => (table_path, T::RowsGone(*row, *row)),
        C::InsertColumn {
            table_path, col, ..
        } => (table_path, T::ColumnInserted(*col)),
        C::DeleteColumn { table_path, col } => (table_path, T::ColumnsGone(*col, *col)),
        /* Issue #1355 — split cells go, come in and move as merged ones do. */
        C::MergeCells {
            table_path,
            from_row,
            from_col,
            to_row,
            to_col,
        }
        | C::SplitCells {
            table_path,
            from_row,
            from_col,
            to_row,
            to_col,
            ..
        } => (
            table_path,
            T::CellsMerged(GridRect {
                top: *from_row,
                left: *from_col,
                bottom: *to_row,
                right: *to_col,
            }),
        ),
        C::SplitCell {
            table_path,
            row,
            col,
        }
        | C::SetCellShading {
            table_path,
            row,
            col,
            ..
        }
        | C::SetCellBorders {
            table_path,
            row,
            col,
            ..
        } => (table_path, one_cell(*row, *col)),
        C::ApplyTableStyle { table_path, .. } => (table_path, T::Properties),
        C::DistributeTable {
            table_path,
            axis,
            from,
            to,
            ..
        } => match axis {
            TableAxis::Rows => (table_path, T::Rows(*from, *to)),
            TableAxis::Columns => (table_path, T::Widths),
        },
        C::AutoFitTable { table_path, .. } => (table_path, T::Widths),
        C::MoveTableLine {
            table_path, line, ..
        } => match line {
            bridge::TableLine::BehindColumn { .. } => (table_path, T::Widths),
            bridge::TableLine::UnderRow { row } => (table_path, T::Rows(*row, *row)),
        },
        C::SortTable {
            table_path,
            from,
            to,
            ..
        } => (table_path, T::RowsMoved(*from, *to)),
        C::SetTableProperties { table_path, patch } => {
            let mut touches = vec![T::Properties];
            if patch.width.is_some() || patch.columns.is_some() {
                touches.push(T::Widths);
            }
            if let Some(r) = &patch.rows {
                touches.push(T::Rows(r.from, r.to));
            }
            if let Some(c) = &patch.cells {
                touches.push(T::Cells(GridRect {
                    top: c.from_row,
                    left: c.from_col,
                    bottom: c.to_row,
                    right: c.to_col,
                }));
            }
            return Some((table_path, touches));
        }
        _ => return None,
    };
    Some((path, vec![touch]))
}

/// The U+FFFC of the object at `at`.
fn object_at(path: &EngineBlockPath, at: u32) -> [RangeTarget; 1] {
    [RangeTarget {
        path: path.clone(),
        lo: at,
        hi: at.saturating_add(OBJECT_LEN as u32),
        mark: false,
    }]
}

impl Engine {
    /// The row Tab puts at the end of a table when it leaves the last cell.
    fn appended_row(&self, cmd: &Command) -> Option<(BridgeBlockPath, u32)> {
        let next = matches!(
            cmd,
            Command::MoveCaret {
                direction: MoveDirection::NextCell,
                ..
            }
        );
        let sel = self.selection.as_ref().filter(|_| next)?;
        match self.with_selection_doc(|d| cell_tab_step(d, &sel.anchor, &sel.caret, true)) {
            CellTabStep::AppendRowAndMoveTo {
                table_path, at_row, ..
            } => Some((table_path, at_row as u32)),
            _ => None,
        }
    }

    /// Issues #847 / #848 — a paragraph tool that touches characters only is
    /// run formatting, like Bold.
    fn characters_only(&self, cmd: &Command) -> bool {
        use SelectionFormat as F;
        match cmd {
            Command::ClearFormatting { scope } => *scope == ClearFormattingScope::Character,
            Command::PasteFormatting => !self.paints_paragraphs(),
            Command::FormatSelection { op } => matches!(
                op,
                F::FontLarger | F::FontSmaller | F::FontPointUp | F::FontPointDown
            ),
            _ => false,
        }
    }

    /// What `cmd` needs the protection to allow: its class in
    /// `bridge::meta`, except for the one selection move that may be an
    /// edit. Issue #745 — `MoveCaret { NextCell }` (what Tab becomes in a
    /// cell) appends a row when it leaves a table's last cell, and is then
    /// held to `InsertRow`'s class; every other cell step stays exempt.
    pub(crate) fn protection_class(&self, cmd: &Command) -> ProtectionClass {
        if self.appended_row(cmd).is_some() {
            bridge::CommandKind::InsertRow.meta().protection
        } else if self.characters_only(cmd) {
            ProtectionClass::Formatting
        } else {
            cmd.meta().protection
        }
    }

    /// Edits that meet a content control, before dispatch. `Some` = handled
    /// here (refused, or done the control's way).
    pub(crate) fn control_gate(&mut self, cmd: &Command) -> Option<Event> {
        let row = self.appended_row(cmd);
        let reach = if row.is_some() {
            Reach::Table
        } else if self.characters_only(cmd) || self.styles_characters(cmd) {
            Reach::Characters
        } else {
            cmd.meta().reach
        };
        let locked_box = || {
            let story = self.active_story.part();
            story.is_some_and(|s| self.box_is_locked(s))
        };
        let why = match reach {
            /* What a search found says itself where it may be replaced. */
            Reach::Outside | Reach::Matches => return None,
            Reach::Object => self.object_refusal(cmd),
            _ if locked_box() => Some(ControlRefusal::ContentLocked),
            Reach::Text => return self.control_text_gate(cmd),
            Reach::Link => return self.control_link_gate(cmd),
            /* The one that names a place between two blocks. */
            Reach::Insertion if let Command::InsertTable { at, .. } = cmd => {
                let at = bridge_to_engine_path(at.clone());
                let locked = self.with_selection_doc(|d| d.gap_is_locked(&at));
                locked.then_some(ControlRefusal::ContentLocked)
            }
            Reach::Insertion => self.insertion_range(cmd).and_then(|(start, end)| {
                self.with_selection_doc(|d| {
                    let at = |p| to_engine_pos(clamp_pos(d, p));
                    d.control_refusal(&at(start), &at(end), true)
                })
            }),
            Reach::Characters => self.format_refusal(cmd, false),
            Reach::Paragraphs => self.format_refusal(cmd, true),
            Reach::Table => match row {
                Some((table, at)) => {
                    let table = bridge_to_engine_path(table);
                    let touch = Touch::Table(&table, TableTouch::RowInserted(at));
                    self.with_selection_doc(|d| d.lock_refusal(touch))
                }
                None => self.table_refusal(cmd),
            },
        }?;
        Some(self.refuse_control_edit(cmd.kind().name(), Some(cmd), why))
    }

    /// Whether the text box at the end of `story` stands in locked content: what
    /// is in the box is part of that. A group around it leaves it free.
    fn box_is_locked(&self, story: StoryRef) -> bool {
        let holds = |d: &DocumentTree, (path, at): &Anchor| {
            let end = |offset| EnginePos {
                path: path.clone(),
                offset,
            };
            d.content_controls_at(&end(*at), &end(at.saturating_add(OBJECT_LEN as u32)))
                .iter()
                .any(|c| c.control.content_locked && c.control.kind != ControlKind::Group)
        };
        let doc = self.undo.current();
        (0..story.boxes.len()).any(|i| {
            let host = StoryRef {
                root: story.root.clone(),
                boxes: story.boxes[..i].to_vec(),
            };
            let anchor = &story.boxes[i];
            if host.is_body() {
                holds(doc, anchor)
            } else {
                doc.story_tree(&host).is_some_and(|d| holds(&d, anchor))
            }
        })
    }

    /// The lock in the way of formatting, where the handler of `cmd` formats.
    fn format_refusal(&self, cmd: &Command, paragraphs: bool) -> Option<ControlRefusal> {
        let doc = self.selection_doc();
        let (start, end) = match own_range(cmd) {
            Some(r) => ordered(
                clamp_pos(&doc, r.start.clone()),
                clamp_pos(&doc, r.end.clone()),
            ),
            None => self.live_span()?,
        };
        let named = |at: &Option<BridgeLogicalPos>| {
            at.clone()
                .or_else(|| self.shown_paragraph_start())
                .map(|at| clamp_pos(&doc, at))
        };
        /* Named or not, the command is about one paragraph: of that, what the
        selection reaches. */
        let of_paragraph = |at: &Option<BridgeLogicalPos>, place: &BridgeLogicalPos| {
            let (from, to) = match at {
                Some(_) => (place, place),
                None => (&start, &end),
            };
            let mut targets = self.format_targets_in(&doc, from, to);
            let path = bridge_to_engine_path(place.path.clone());
            targets.retain(|t| t.path == path);
            targets
        };
        let targets = match cmd {
            Command::ChangeCase { .. } => self.case_targets(&doc)?,
            Command::PasteFormatting => self.painted_targets(&doc, self.copied_format.as_ref()?)?,
            Command::ClearFormatting {
                scope: scope @ ClearFormattingScope::All,
            } => self.cleared_targets(&doc, *scope)?,
            Command::ShiftListIndent { at, .. } | Command::SetListNumbering { at, .. } => {
                of_paragraph(at, &named(at)?)
            }
            Command::SetDropCap { at, .. } => {
                let place = named(at)?;
                let site = doc.drop_cap_site(&bridge_to_engine_path(place.path.clone()))?;
                let part = |block: u32, hi: u32| RangeTarget {
                    path: EngineBlockPath::top(block),
                    lo: 0,
                    hi,
                    mark: false,
                };
                let mut parts = of_paragraph(at, &place);
                parts.push(part(site.block, site.letter));
                /* The letter has a paragraph of its own, in front of the text. */
                parts.extend(site.current.is_some().then(|| part(site.block + 1, 0)));
                engine::sort::by(&mut parts, |a, b| a.path.cmp_doc_order(&b.path));
                parts
            }
            Command::NewStyle { .. } | Command::UpdateStyle { .. } => {
                self.styled_targets(&doc, cmd)?
            }
            /* Nothing is selected: the look of what is typed next. */
            _ if !paragraphs && start == end => {
                let at = to_engine_pos(start);
                return doc
                    .control_refusal(&at, &at, true)
                    .filter(|why| *why == ControlRefusal::ContentLocked);
            }
            _ => self.format_targets_in(&doc, &start, &end),
        };
        doc.lock_refusal(if paragraphs {
            Touch::Paragraphs(doc.paragraph_targets(&targets))
        } else {
            Touch::Characters(&targets)
        })
    }

    /// The lock in the way of a table command.
    fn table_refusal(&self, cmd: &Command) -> Option<ControlRefusal> {
        let selected = match cmd {
            Command::DeleteTableSelection { axis } => {
                let (table, lines, _) = self.selected_lines(*axis)?;
                let gone = match lines {
                    TableLines::Rows(a, b) => TableTouch::RowsGone(a, b),
                    TableLines::Columns(a, b) => TableTouch::ColumnsGone(a, b),
                };
                Some((table, gone))
            }
            /* Issue #920 — the rows go, what is in their cells stays: that
            asks the handler. */
            Command::ConvertTableToText { .. } => {
                let (table, rect) = self.selected_cells()?;
                let (top, bottom) = match self.selection_in_one_cell() {
                    true => (0, engine::MAX_TABLE_ROWS),
                    false => (rect.top, rect.bottom),
                };
                Some((table, TableTouch::Rows(top, bottom)))
            }
            Command::SplitTable => {
                let (table, rect) = self.selected_cells()?;
                Some((table, TableTouch::RowInserted(rect.top)))
            }
            _ => None,
        };
        if let Some((table, touch)) = selected {
            let table = bridge_to_engine_path(table);
            return self.with_selection_doc(|d| d.lock_refusal(Touch::Table(&table, touch)));
        }
        let (path, mut touches) = table_touches(cmd)?;
        let table = bridge_to_engine_path(path.clone());
        self.with_selection_doc(|d| {
            /* Issue #1355 — which cells beside the split ones get a column or a
            row more is the model's answer. */
            if let Some((_, split)) = asked_split(cmd)
                && let Some(t) = d.table_at_path(&table)
            {
                touches.extend(t.touched_by_split(&split));
            }
            /* The other half of the nine alignment buttons aligns the text. */
            let aligned = match cmd {
                Command::SetTableProperties { patch, .. } => patch.cells.as_ref(),
                _ => None,
            }
            .filter(|c| c.horizontal.is_some())
            .map(|c| {
                let (rows, cols) = ((c.from_row, c.to_row), (c.from_col, c.to_col));
                d.cell_rect_targets(&table, rows, cols)
            })
            .unwrap_or_default();
            touches
                .into_iter()
                .find_map(|touch| d.lock_refusal(Touch::Table(&table, touch)))
                .or_else(|| d.lock_refusal(Touch::Paragraphs(&aligned)))
        })
    }

    /// Whether a control holds the innermost table around `at` with all its
    /// rows: the shell's table tools rest then.
    pub(crate) fn table_is_locked(&self, at: &BridgeLogicalPos) -> bool {
        let path = bridge_to_engine_path(at.path.clone());
        let cell = |s: &EnginePathStep| matches!(s, EnginePathStep::Cell { .. });
        path.steps.iter().rposition(cell).is_some_and(|i| {
            let table = EngineBlockPath {
                steps: path.steps[..i].to_vec(),
            };
            let touch = Touch::Table(&table, TableTouch::Properties);
            self.with_selection_doc(|d| d.lock_refusal(touch)).is_some()
        })
    }

    /// The lock in the way of a change of a picture or shape: its own place, and
    /// that of every text box down to it.
    fn object_refusal(&self, cmd: &Command) -> Option<ControlRefusal> {
        let (Command::ResizeImage {
            path, at, story, ..
        }
        | Command::MoveImage {
            path, at, story, ..
        }
        | Command::SetImageWrap {
            path, at, story, ..
        }
        | Command::SetImageFraming {
            path, at, story, ..
        }
        | Command::SetImageAltText {
            path, at, story, ..
        }
        | Command::ReplacePicture {
            path, at, story, ..
        }
        | Command::SetShapeLook {
            path, at, story, ..
        }
        | Command::SetChart {
            path, at, story, ..
        }) = cmd
        else {
            return None;
        };
        let target = object_at(&bridge_path_to_engine(path), *at);
        let touch = Touch::Characters(&target);
        let story = StoryRef {
            root: self.picture_root(),
            boxes: story
                .iter()
                .map(|h| (bridge_path_to_engine(&h.path), h.at))
                .collect(),
        };
        let doc = self.undo.current();
        let own = if story.is_body() {
            doc.lock_refusal(touch)
        } else {
            doc.story_tree(&story)?.lock_refusal(touch)
        };
        own.or_else(|| {
            self.box_is_locked(story)
                .then_some(ControlRefusal::ContentLocked)
        })
    }

    /// Whether a key that deletes nothing would change the locked paragraph the
    /// caret `at` is in: Backspace takes it out of its list or its indent, puts
    /// the letter of a drop cap back; Delete takes the empty line above a table.
    pub(crate) fn key_changes_locked_paragraph(
        &mut self,
        doc: &DocumentTree,
        at: &EnginePos,
        forward: bool,
        by_word: bool,
    ) -> bool {
        let caret = [RangeTarget {
            path: at.path.clone(),
            lo: at.offset,
            hi: at.offset,
            mark: false,
        }];
        doc.lock_refusal(Touch::Paragraphs(&caret)).is_some()
            && matches!(
                self.planned_delete(forward, by_word),
                CollapsedDelete::Outdent(_)
                    | CollapsedDelete::PutLetterBack(_)
                    | CollapsedDelete::RemoveAboveTable(_)
            )
    }
}
