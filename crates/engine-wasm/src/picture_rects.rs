//! Issue #853 - the picture rectangles `Command::GetImageRects` reports for
//! the places that are walked like the caret geometry: tables at every depth
//! and the footnote / endnote being edited.
//!
//! A picture is an object the pointer can take only where this map has it, so
//! it must reach whatever the caret reaches: the table walk mirrors
//! `collect_table_line_geom_at`, the note walk `Engine::note_geometry`.

use crate::{
    BridgeBlockPath, BridgePathStep, Engine, EngineBlockPath, LayoutBlock, MAX_TABLE_LAYOUT_DEPTH,
    StoryTarget, TableBox, collect_paragraph_image_rects, collect_text_box_image_rects,
    engine_to_bridge_path, float_host_path, float_image_rect,
};

#[cfg(test)]
thread_local! {
    /// The pages whose lines were read for pictures.
    pub(crate) static PAGES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Engine {
    /// `Event::Painted::image_count`: the pictures `GetImageRects` can list
    /// now, laid out or not. Those of the body and its text boxes, and those
    /// of the header, footer or note being edited: a logo that is the only
    /// picture of its document is listed while its header is open.
    pub(crate) fn picture_count(&self) -> u32 {
        let body = self.shown_image_count();
        match &self.active_story {
            StoryTarget::Body | StoryTarget::TextBox { .. } => body,
            StoryTarget::Header { .. } | StoryTarget::Footer { .. } | StoryTarget::Note { .. } => {
                body.saturating_add(self.with_selection_doc(|d| d.count_inline_images()))
            }
        }
    }
}

/// Every picture the body has on `page`, whose absolute top is `page_top` and
/// whose blocks are at `paths`: in its lines and cells, beside its text and in
/// its text boxes.
pub(crate) fn collect_body(
    page: &layout::PageBox,
    paths: &[EngineBlockPath],
    page_top: f32,
    out: &mut Vec<bridge::ImageRect>,
) {
    #[cfg(test)]
    PAGES_READ.set(PAGES_READ.get() + 1);
    let content_x = page.margins.left;
    let content_y = page_top + page.margins.top;
    for (i, (block, path)) in page.blocks.iter().zip(paths).enumerate() {
        match block {
            LayoutBlock::Paragraph(p) => {
                let column_x = content_x + page.column_band_of(i).x;
                let path = engine_to_bridge_path(path.clone());
                collect_paragraph_image_rects(p, (content_x, column_x), content_y, &path, out);
            }
            LayoutBlock::Table(t) => collect_table(
                t,
                &[BridgePathStep::Block {
                    idx: path.last_block_index().unwrap_or(0),
                }],
                (content_x + t.origin.x, content_y + t.origin.y),
                0,
                out,
            ),
        }
    }
    /* Issue #69 — the paginator placed the floats (`PageBox::floats`,
    page-relative px); one whose anchor has no path in the body belongs to a
    header or footer and is an object only while that part is edited (#573).
    Issue #83 — a text box is a story, not a picture: a click enters it. */
    for f in page.floats.iter().filter(|f| f.text_box.is_none()) {
        if let Some(host) = float_host_path(paths, f) {
            let path = engine_to_bridge_path(host);
            out.push(float_image_rect(f, path, (0.0, page_top)));
        }
    }
    /* Issue #206 — pictures inside a text box, and inside a box nested in one:
    the frames were laid out with the page. */
    for f in &page.floats {
        if f.text_box.is_some()
            && !f.hidden
            && let Some(host) = float_host_path(paths, f)
        {
            collect_text_box_image_rects(f, (0.0, page_top), &[(host, f.at)], out);
        }
    }
}

/// Every picture in the cells of `table`, nested tables included. `path` is
/// the table's own address, `(x, y)` its absolute origin in device px. The
/// cells of the last level that is laid out as a grid are not mapped, as for
/// the caret: what stands there may be the flattened paragraphs of a deeper
/// table (#318), which have no address of their own.
pub(crate) fn collect_table(
    table: &TableBox,
    path: &[BridgePathStep],
    (x, y): (f32, f32),
    level: u32,
    out: &mut Vec<bridge::ImageRect>,
) {
    if level.saturating_add(1) >= MAX_TABLE_LAYOUT_DEPTH {
        return;
    }
    for row in &table.rows {
        for (c, cell) in row.cells.iter().enumerate() {
            if cell.v_merge == engine::VMergeRole::Continue {
                continue;
            }
            /* Issue #377 - the padded content origin, where it is painted. */
            let content_x = x + row.origin.x + cell.origin.x + cell.padding_left;
            let content_y = y + row.origin.y + cell.origin.y + cell.padding_top;
            /* Issue #91 - a fragment of a split table re-bases its rows and a
            cut cell its content: the model's own numbers. */
            let (source_row, col) = row.source_cell(c);
            for (i, content) in cell.content.iter().enumerate() {
                let mut steps = Vec::with_capacity(path.len() + 2);
                steps.extend_from_slice(path);
                steps.push(BridgePathStep::Cell {
                    row: source_row,
                    col,
                });
                steps.push(BridgePathStep::Block {
                    idx: cell.content_offset + i as u32,
                });
                match content {
                    LayoutBlock::Paragraph(p) => {
                        let start = out.len();
                        let column = (content_x, content_x);
                        let path = BridgeBlockPath { steps };
                        collect_paragraph_image_rects(p, column, content_y, &path, out);
                        /* Issue #1100 - what floats in a table inside a table
                        is not laid out. */
                        for im in &mut out[start..] {
                            im.can_float = level == 0;
                        }
                    }
                    LayoutBlock::Table(inner) => collect_table(
                        inner,
                        &steps,
                        (content_x + inner.origin.x, content_y + inner.origin.y),
                        level + 1,
                        out,
                    ),
                }
            }
        }
    }
}

/// The note being edited, as the layout and the wire name it.
#[derive(Clone, Copy)]
pub(crate) struct EditedNote<'a> {
    pub kind: engine::NoteKind,
    pub id: i32,
    /// How many blocks the note's story has: a slice of a cut note counts on
    /// from its first one, what lies past the end is no block of it.
    pub blocks: u32,
    pub area: bridge::HeaderFooterArea,
    pub rid: &'a str,
}

/// Every picture of the note `note` on `page`, whose absolute top is
/// `page_top`. A note cut by a page end shows on several pages, each picture
/// on the page it stands on.
pub(crate) fn collect_note(
    page: &layout::PageBox,
    page_top: f32,
    note: EditedNote<'_>,
    out: &mut Vec<bridge::ImageRect>,
) {
    let start = out.len();
    for band in [&page.footnotes, &page.endnotes] {
        for entry in &band.entries {
            if entry.kind != note.kind || i32::try_from(entry.id) != Ok(note.id) {
                continue;
            }
            let x = page.margins.left + entry.origin.x;
            let y = page_top + band.y + entry.origin.y;
            for (j, block) in entry.blocks.iter().enumerate() {
                let idx = entry.first_block_index + j as u32;
                if idx >= note.blocks {
                    break;
                }
                match block {
                    LayoutBlock::Paragraph(p) => {
                        let path = BridgeBlockPath::top(idx);
                        collect_paragraph_image_rects(p, (x, x), y, &path, out);
                    }
                    LayoutBlock::Table(t) => collect_table(
                        t,
                        &[BridgePathStep::Block { idx }],
                        (x + t.origin.x, y + t.origin.y),
                        0,
                        out,
                    ),
                }
            }
        }
    }
    for im in &mut out[start..] {
        /* Issue #137 - in a note everything stands in the line of text, as in
        Word: a note has no page of its own to float on. */
        im.can_float = false;
        im.story_area = Some(note.area);
        im.story_rid = note.rid.to_string();
    }
}
