//! Issue #328 — page-level decorations: the `<w:pgBorders>` box and the
//! `<w:lnNumType>` line numbers. Both are pure functions of a laid-out
//! page (they never feed back into the flow), so the engine runs them
//! once per page after pagination and the renderer / PDF exporter paint
//! the result ([`crate::PageDecor`]).

use crate::border_paint::{
    BorderEdge, BorderPiece, BorderSide, BorderUnits, border_pieces, border_thickness,
};
use crate::boxes::{
    LayoutBlock, LineBox, LineHyphen, MarkerBox, PageBorderBox, PageBox, Point, PositionedGlyph,
    Size, TextAttrs, VisualRun,
};
use crate::page::Margins;
use text_pipeline::{FontStack, Script, ShapingDirection, shape_text};

/// The page border box of a `size` page with `margins` (both already in
/// layout units, i.e. multiplied by `scale`), or `None` when no edge
/// paints.
///
/// Each edge's `w:space` (points) is measured per `w:offsetFrom` (issue
/// #644, read off Word's print rendering): `page` is the distance from the
/// page's edge to the border's OUTER side, `text` the one from the text
/// margin to its INNER side. The box is the rectangle of the strokes'
/// centres, so it lies half a border further in, or out.
pub fn page_border_box(
    borders: &engine::PageBorders,
    size: Size,
    margins: Margins,
    scale: f32,
) -> Option<PageBorderBox> {
    if !borders.is_visible() {
        return None;
    }
    let space = |e: &Option<engine::BorderStroke>| {
        e.as_ref().map_or(0.0, |s| {
            let half = border_thickness(s, BorderUnits::layout(scale)) as f32 / 2.0;
            f32::from(s.space_pt.unwrap_or(0).min(31)) * scale + half
        })
    };
    let (x0, y0, x1, y1) = match borders.offset_from {
        engine::PageBorderOffset::Page => (
            space(&borders.left),
            space(&borders.top),
            size.width - space(&borders.right),
            size.height - space(&borders.bottom),
        ),
        engine::PageBorderOffset::Text => (
            margins.left - space(&borders.left),
            margins.top - space(&borders.top),
            size.width - margins.right + space(&borders.right),
            size.height - margins.bottom + space(&borders.bottom),
        ),
    };
    let (x0, x1) = (x0.clamp(0.0, size.width), x1.clamp(0.0, size.width));
    let (y0, y1) = (y0.clamp(0.0, size.height), y1.clamp(0.0, size.height));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(PageBorderBox {
        origin: Point { x: x0, y: y0 },
        size: Size {
            width: x1 - x0,
            height: y1 - y0,
        },
        edges: engine::CellBorders {
            top: borders.top.clone(),
            left: borders.left.clone(),
            bottom: borders.bottom.clone(),
            right: borders.right.clone(),
            ..Default::default()
        },
        behind: borders.z_back,
    })
}

impl PageBorderBox {
    /// The pieces of its edges on a page whose top edge is at `page_top`.
    pub fn pieces(&self, page_top: f32, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let (x0, y0) = (self.origin.x, page_top + self.origin.y);
        let (x1, y1) = (x0 + self.size.width, y0 + self.size.height);
        let e = &self.edges;
        let across = [e.left.as_ref(), e.right.as_ref()];
        let down = [e.top.as_ref(), e.bottom.as_ref()];
        for (stroke, side, line, meets) in [
            (&e.top, BorderSide::Top, [x0, y0, x1, y0], across),
            (&e.left, BorderSide::Left, [x0, y0, x0, y1], down),
            (&e.right, BorderSide::Right, [x1, y0, x1, y1], down),
            (&e.bottom, BorderSide::Bottom, [x0, y1, x1, y1], across),
        ] {
            if let Some(stroke) = stroke {
                let edge = BorderEdge {
                    stroke,
                    side,
                    line,
                    meets,
                };
                border_pieces(edge, units, emit);
            }
        }
    }
}

/// Shape `text` in `style`'s Latin face (the default Latin face when the
/// family does not resolve) into one left-to-right run, a missing
/// weight / slant synthesized like a text run's. Returns the run and its
/// advance.
pub fn shape_gutter_run(
    fonts: &FontStack,
    text: &str,
    style: LineNumberStyle<'_>,
) -> Option<(VisualRun, f32)> {
    let LineNumberStyle {
        family,
        px_size,
        color,
        bold,
        italic,
    } = style;
    let (font_id, face, synthesis) = fonts
        .resolve(Script::Latin, family, bold, italic)
        .or_else(|| fonts.resolve(Script::Latin, None, bold, italic))?;
    let shaped = shape_text(face, text, ShapingDirection::Ltr, px_size);
    let glyphs: Vec<PositionedGlyph> = shaped
        .glyphs
        .iter()
        .map(|g| PositionedGlyph {
            id: g.glyph_id as u16,
            cluster: g.cluster,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset,
            y_offset: g.y_offset,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        })
        .collect();
    let width = glyphs.iter().map(|g| g.x_advance).sum::<f32>();
    Some((
        VisualRun {
            glyphs,
            font: font_id.clone(),
            direction: ShapingDirection::Ltr,
            source_range: 0..text.len() as u32,
            attrs: TextAttrs {
                px_size,
                color,
                bg_color: None,
                underline: engine::UnderlineStyle::None,
                strike: false,
                faux_bold: synthesis.faux_bold,
                faux_italic: synthesis.faux_italic,
                baseline_shift_px: 0.0,
                fx: Default::default(),
            },
            metrics_font: None,
            reads_as: None,
            math: None,
        },
        width,
    ))
}

/// How the numbers look: the face family (`None` = the default Latin
/// face), the size, colour and weight / slant — the `LineNumber`
/// character style folded over the document's run defaults.
#[derive(Debug, Clone, Copy)]
pub struct LineNumberStyle<'a> {
    pub family: Option<&'a str>,
    pub px_size: f32,
    pub color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
}

/// Number the lines of `page`'s top-level paragraphs into
/// `page.decor.line_numbers`. `counted[j]` says whether block `j` takes
/// part (a table, a paragraph with `w:suppressLineNumbers` or a frame
/// does not — its lines are neither counted nor shown). `counter` is
/// the number the next counted line gets; every line advances it, only
/// multiples of `count_by` are shown. A number stands `distance` (layout
/// units) before the line's text column, on the line's baseline: its right
/// edge left of the column, or, in a right-to-left section (`rtl`, issue
/// #487), its left edge right of it.
#[allow(clippy::too_many_arguments)]
pub fn number_page_lines(
    page: &mut PageBox,
    counted: &[bool],
    numbering: &engine::LineNumbering,
    counter: &mut u32,
    distance: f32,
    rtl: bool,
    fonts: &FontStack,
    style: LineNumberStyle<'_>,
) {
    let count_by = numbering.count_by.max(1);
    let (left, top) = (page.margins.left, page.margins.top);
    let mut out = Vec::new();
    for (j, block) in page.blocks.iter().enumerate() {
        let LayoutBlock::Paragraph(para) = block else {
            continue;
        };
        if !counted.get(j).copied().unwrap_or(false) {
            continue;
        }
        let column_right = left + page.column_band_of(j).right();
        for line in &para.lines {
            let n = *counter;
            *counter = counter.saturating_add(1);
            if n % count_by != 0 {
                continue;
            }
            let text = n.to_string();
            let Some((run, width)) = shape_gutter_run(fonts, &text, style) else {
                continue;
            };
            let x = if rtl {
                (column_right + distance).min(page.size.width - width)
            } else {
                left + para.origin.x - distance - width
            };
            out.push(MarkerBox {
                line: LineBox {
                    origin: Point {
                        x: x.max(0.0),
                        y: top + para.origin.y + line.origin.y,
                    },
                    baseline: line.baseline,
                    height: line.height,
                    width,
                    runs: vec![run].into(),
                    alignment: text_pipeline::Alignment::Start,
                    source_start: 0,
                    segments: Vec::new(),
                    segment: 0,
                    hyphen: LineHyphen::None,
                },
                text,
            });
        }
    }
    page.decor.line_numbers.extend(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(space: u16) -> Option<engine::BorderStroke> {
        Some(engine::BorderStroke {
            style: engine::BorderStyle::Single,
            size_eighth_pt: 12,
            color: None,
            space_pt: Some(space),
            shadow: false,
            frame: false,
        })
    }

    fn borders(offset: engine::PageBorderOffset) -> engine::PageBorders {
        engine::PageBorders {
            top: stroke(24),
            left: stroke(24),
            bottom: stroke(24),
            right: stroke(24),
            offset_from: offset,
            ..Default::default()
        }
    }

    const PAGE: Size = Size {
        width: 600.0,
        height: 800.0,
    };
    const MARGINS: Margins = Margins {
        top: 72.0,
        right: 72.0,
        bottom: 72.0,
        left: 72.0,
    };

    #[test]
    fn page_offset_measures_inward_from_the_page_edge() {
        let b = page_border_box(&borders(engine::PageBorderOffset::Page), PAGE, MARGINS, 1.0)
            .expect("visible");
        /* The outer side of the 1.5 pt line is 24 pt in: its centre 24.75. */
        assert_eq!(b.origin, Point { x: 24.75, y: 24.75 });
        assert_eq!(
            b.size,
            Size {
                width: 550.5,
                height: 750.5
            }
        );
        let mut rects = Vec::new();
        b.pieces(0.0, BorderUnits::PDF, &mut |p| rects.push(p.rect()));
        assert_eq!(rects[0], (24.0, 24.0, 576.0, 25.5), "top");
        assert_eq!(rects[1], (24.0, 24.0, 25.5, 776.0), "left");
    }

    #[test]
    fn text_offset_measures_outward_from_the_margins() {
        let b = page_border_box(&borders(engine::PageBorderOffset::Text), PAGE, MARGINS, 2.0)
            .expect("visible");
        /* The inner side is 24 pt × scale 2 outward of the 72-unit margin,
        the centre of the 3-unit line 1.5 further. */
        assert_eq!(b.origin, Point { x: 22.5, y: 22.5 });
        assert_eq!(b.size.width, 555.0);
    }

    #[test]
    fn invisible_borders_paint_nothing() {
        let mut b = borders(engine::PageBorderOffset::Page);
        for e in [&mut b.top, &mut b.left, &mut b.bottom, &mut b.right] {
            *e = None;
        }
        assert!(page_border_box(&b, PAGE, MARGINS, 1.0).is_none());
    }
}
