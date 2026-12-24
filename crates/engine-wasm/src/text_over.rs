//! Issue #123 - the letters over an object that stands behind the text. A
//! press on one of them is the text's; where no letter stands the object is
//! taken. The shell is told the lines over each such object
//! (`ImageRect::text_over`), for it decides on a press at once; the way into a
//! text box asks here.

use crate::band_boxes::BandPart;
use crate::{BridgePoint, BridgeRect, LayoutBlock};
use layout::{PageBox, Transform};

/// A story's blocks and where they stand on their page.
type Text<'a> = (&'a [LayoutBlock], (f32, f32));

/// The text over what stands behind the text of `page`: of the body the notes
/// too; of the header or footer `part`, while that is edited, its own.
fn texts<'a>(page: &'a PageBox, part: Option<&BandPart>) -> Vec<Text<'a>> {
    let left = page.margins.left;
    if let Some(part) = part {
        let (band, top) = match part.header {
            true => (&page.header, page.header_band_top()),
            false => (&page.footer, page.footer_band_top()),
        };
        let band = band.iter().filter(|_| part.is_on(page));
        return band.map(|b| (&b.blocks[..], (left, top))).collect();
    }
    let notes = [&page.footnotes, &page.endnotes].into_iter().flat_map(|b| {
        let at = move |x: f32, y: f32| (left + x, b.y + y);
        let entries = b.entries.iter();
        entries.map(move |e| (&e.blocks[..], at(e.origin.x, e.origin.y)))
    });
    let body = (&page.blocks[..], (left, page.margins.top));
    std::iter::once(body).chain(notes).collect()
}

/// `[x0, y0, x1, y1]` on the page of every line with letters in `blocks`, from
/// the first one to the last and as high as the line. `on_page` puts the space
/// they stand in on the page.
fn lines(blocks: &[LayoutBlock], on_page: Transform, found: &mut dyn FnMut([f32; 4])) {
    for block in blocks {
        match block {
            LayoutBlock::Paragraph(p) => {
                for (line, from) in p.painted_lines() {
                    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
                    let width: f32 = glyphs.map(|g| g.x_advance).sum();
                    if width > 0.0 {
                        let (x, y) = (p.origin.x + from.x, p.origin.y + from.y);
                        let (x, y) = (x + line.origin.x, y + line.origin.y);
                        found(on_page.map_rect([x, y, x + width, y + line.height]));
                    }
                }
            }
            LayoutBlock::Table(t) => {
                for row in &t.rows {
                    let (x, y) = (t.origin.x + row.origin.x, t.origin.y + row.origin.y);
                    let row_on_page = Transform::translate(x, y).then(on_page);
                    for cell in &row.cells {
                        if cell.v_merge != engine::VMergeRole::Continue {
                            let on_page = cell.content_transform().then(row_on_page);
                            lines(&cell.content, on_page, found);
                        }
                    }
                }
            }
        }
    }
}

/// Whether a letter of `text` stands at `at`.
fn letter_in((blocks, (x, y)): Text<'_>, at: BridgePoint) -> bool {
    let mut there = false;
    lines(blocks, Transform::translate(x, y), &mut |[
        x0,
        y0,
        x1,
        y1,
    ]| {
        there |= (x0..=x1).contains(&at.x) && (y0..=y1).contains(&at.y);
    });
    there
}

/// Whether a letter over what is behind the text of `page` stands at `at`, a
/// point of the page; `part` is the header or footer being edited.
pub(crate) fn letter_at(page: &PageBox, part: Option<&BandPart>, at: BridgePoint) -> bool {
    texts(page, part).into_iter().any(|t| letter_in(t, at))
}

/// The same for what is behind the text of a text box, whose content begins at
/// the origin `at` is counted from.
pub(crate) fn letter_in_box(blocks: &[LayoutBlock], at: BridgePoint) -> bool {
    letter_in((blocks, (0.0, 0.0)), at)
}

/// `objects`, just listed, stand behind the text of `page`, whose absolute top
/// is `page_top`.
pub(crate) fn stamp(
    objects: &mut [bridge::ImageRect],
    page: &PageBox,
    part: Option<&BandPart>,
    page_top: f32,
) {
    if objects.is_empty() {
        return;
    }
    for (blocks, (x, y)) in texts(page, part) {
        stamp_text(objects, blocks, (x, page_top + y));
    }
}

/// `objects` stand behind the text `blocks`, which begins at `(x, y)`.
pub(crate) fn stamp_text(
    objects: &mut [bridge::ImageRect],
    blocks: &[LayoutBlock],
    (x, y): (f32, f32),
) {
    if objects.is_empty() {
        return;
    }
    lines(blocks, Transform::translate(x, y), &mut |[
        x0,
        y0,
        x1,
        y1,
    ]| {
        let line = BridgeRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        };
        for im in objects.iter_mut() {
            /* However it is turned: a drawing's turn is told last. */
            let reach = im.rect.w.hypot(im.rect.h) / 2.0;
            if meets(im.rect, (reach, reach), &line) {
                im.text_over.push(line);
            }
        }
    });
}

/// Of the lines near `im`, which knows its turn by now, those over its frame
/// stay.
pub(crate) fn settle(im: &mut bridge::ImageRect) {
    let (sin, cos) = im.rotation_deg.to_radians().sin_cos();
    let (sin, cos, frame) = (sin.abs(), cos.abs(), im.rect);
    /* Half of what the turned frame covers, about its centre. */
    let half = (
        (frame.w * cos + frame.h * sin) / 2.0,
        (frame.w * sin + frame.h * cos) / 2.0,
    );
    im.text_over.retain(|line| meets(frame, half, line));
}

/// Whether `line` lies over what reaches `(w, h)` to every side of the centre
/// of `frame`.
fn meets(frame: BridgeRect, (w, h): (f32, f32), line: &BridgeRect) -> bool {
    let (x, y) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    line.x < x + w && x - w < line.x + line.w && line.y < y + h && y - h < line.y + line.h
}
