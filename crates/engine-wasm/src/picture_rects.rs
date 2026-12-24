//! Issue #853 - the picture rectangles `Command::GetImageRects` reports for
//! the places that are walked like the caret geometry: tables at every depth
//! and the footnote / endnote being edited.
//!
//! A picture is an object the pointer can take only where this map has it, so
//! it must reach whatever the caret reaches: the table walk mirrors
//! `collect_table_line_geom_at`, the note walk `Engine::note_geometry`.

use crate::{
    BridgeBlockPath, BridgePathStep, Engine, EngineBlockPath, LayoutBlock, MAX_TABLE_LAYOUT_DEPTH,
    TableBox, collect_paragraph_image_rects, collect_text_box_image_rects, engine_to_bridge_path,
    float_host_path, float_image_rect, text_over,
};
use layout::FloatBox;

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
        let part = engine::StoryRef::of(self.picture_root());
        if part.is_body() {
            return body;
        }
        let tree = self.undo.current().story_tree(&part);
        body.saturating_add(tree.map_or(0, |tree| tree.count_framed_objects()))
    }
}

/// The floats of a page or of a text box as they are painted, the lowest
/// first: the group behind the text, then the one in front of it, each by its
/// layer.
pub(crate) fn from_below(floats: &[FloatBox]) -> Vec<&FloatBox> {
    let mut out: Vec<&FloatBox> = floats.iter().collect();
    engine::sort::by_key(&mut out, |f| (!f.behind_doc, f.z_order));
    out
}

/// Of the text boxes `of_story` the one seen at `(x, y)`, in the space the
/// floats stand in.
pub(crate) fn text_box_under(
    floats: &[FloatBox],
    (x, y): (f32, f32),
    of_story: impl Fn(&FloatBox) -> bool,
) -> Option<&FloatBox> {
    let within = |at: f32, from: f32, size: f32| at >= from && at <= from + size;
    from_below(floats).into_iter().rev().find(|f| {
        f.text_box.is_some()
            && !f.hidden
            && within(x, f.origin.x, f.size.width)
            && within(y, f.origin.y, f.size.height)
            && of_story(f)
    })
}

/// The float `f`, anchored in the paragraph `host` of the story `chain` leads
/// to; of a text box also what stands in its text, on top of it. A hidden box
/// shows nothing.
pub(crate) fn list_float(
    f: &FloatBox,
    host: EngineBlockPath,
    base: (f32, f32),
    chain: &[(EngineBlockPath, u32)],
    out: &mut Vec<bridge::ImageRect>,
) {
    let boxed = f.text_box.is_some();
    if boxed && f.hidden {
        return;
    }
    out.push(float_image_rect(
        f,
        engine_to_bridge_path(host.clone()),
        base,
    ));
    if boxed {
        let mut inside = chain.to_vec();
        inside.push((host, f.at));
        collect_text_box_image_rects(f, base, &inside, out);
    }
}

/// Every picture the body has on `page`, whose absolute top is `page_top` and
/// whose blocks are at `paths`: in its lines and cells, beside its text and in
/// its text boxes, which are objects too (issues #83 / #167). The list is in
/// paint order: of the objects under a point the last one is seen.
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
    /* Issue #69 — the paginator placed the floats (`PageBox::floats`,
    page-relative px); one whose anchor has no path in the body belongs to a
    header or footer and is an object only while that part is edited (#573). */
    let floats = from_below(&page.floats);
    let list = |behind: bool, out: &mut Vec<bridge::ImageRect>| {
        for f in floats.iter().filter(|f| f.behind_doc == behind) {
            if let Some(host) = float_host_path(paths, f) {
                list_float(f, host, (0.0, page_top), &[], out);
            }
        }
    };
    let behind = out.len();
    list(true, out);
    text_over::stamp(&mut out[behind..], page, None, page_top);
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
    list(false, out);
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
    for row in table.own_rows() {
        for (c, cell) in row.cells.iter().enumerate() {
            if cell.v_merge == engine::VMergeRole::Continue {
                continue;
            }
            /* Where the content is painted; turned text (issue #1061) is
            walked in its own space and its pictures put on the page after. */
            let inside = cell.content_transform().then(layout::Transform::translate(
                x + row.origin.x,
                y + row.origin.y,
            ));
            let (content_x, content_y) = inside.as_translation().unwrap_or((0.0, 0.0));
            let first = out.len();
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
                        let column = (content_x, content_x);
                        let path = BridgeBlockPath { steps };
                        collect_paragraph_image_rects(p, column, content_y, &path, out);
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
            /* Issue #255 — a picture the cell has no room for is not there to
            be clicked. */
            if row.clips(cell) {
                let limit = content_y + cell.content_limit();
                let here = out.split_off(first);
                out.extend(here.into_iter().filter(|im| im.rect.y < limit));
            }
            if cell.turn.is_some() {
                out[first..]
                    .iter_mut()
                    .for_each(|im| turn_picture(im, inside));
            }
        }
    }
}

/// `im`, found in the space `inside` lays on the page: the frame keeps its
/// size about its centre and is turned with the text.
fn turn_picture(im: &mut bridge::ImageRect, inside: layout::Transform) {
    let map = |x: f32, y: f32| inside.apply(layout::Point { x, y });
    let [a, b, ..] = inside.0;
    let (w, h) = (im.rect.w, im.rect.h);
    let centre = map(im.rect.x + w / 2.0, im.rect.y + h / 2.0);
    im.rect = bridge::Rect {
        x: centre.x - w / 2.0,
        y: centre.y - h / 2.0,
        w,
        h,
    };
    let frame = map(im.frame_x, im.frame_y);
    (im.frame_x, im.frame_y) = (frame.x, frame.y);
    im.rotation_deg = (im.rotation_deg + b.atan2(a).to_degrees()).rem_euclid(360.0);
    /* What floats is placed on the page, not in turned text. */
    im.can_float = false;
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
