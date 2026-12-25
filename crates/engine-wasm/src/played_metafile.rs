//! Issue #1082 — a Windows metafile on the page. `layout::metafile` has played
//! the file into marks, in its own units; here they are laid over the frame of
//! the picture, as the one `DrawingBox` every painter reads. A line keeps a
//! width that can be seen. Words are set in the faces the editor has, and as
//! long as the file says they are.

use super::*;
use layout::metafile::{Across, Down, Metafile, What, Words, bitmap_key};
use layout::{
    DrawingBox, DrawingImage, DrawingItem, DrawingText, PathItem, Size, Transform, VectorPaint,
    VectorPath, VectorStroke,
};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};

/// The thinnest line, in points.
const HAIRLINE: f32 = 0.5;
/// Items the memo holds.
const MAX_HELD: usize = 100_000;

thread_local! {
    /// The drawings made last, by their keys: a paragraph laid out again takes
    /// the one it had.
    static MEMO: RefCell<Vec<Arc<DrawingBox>>> = const { RefCell::new(Vec::new()) };
}

/// `file`, the picture `key` of the document, `size` px large at `u` px per
/// point; `washout`: in the pale look of a watermark.
pub(crate) fn drawing(
    file: &Metafile,
    key: &str,
    size: Size,
    (u, washout): (f32, bool),
    fonts: &FontStack,
) -> Arc<DrawingBox> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (file.key, key, washout, fonts.fingerprint()).hash(&mut h);
    [size.width, size.height, u].map(f32::to_bits).hash(&mut h);
    let id = h.finish();
    let known = MEMO.with_borrow(|m| m.iter().find(|d| d.key == id).cloned());
    if let Some(known) = known {
        return known;
    }
    let made = Arc::new(DrawingBox {
        size,
        items: items(file, key, size, (u, washout), fonts),
        key: id,
        live: None,
    });
    MEMO.with_borrow_mut(|m| {
        let held: usize = m.iter().map(|d| d.items.len()).sum();
        if held + made.items.len() > MAX_HELD {
            m.clear();
        }
        m.push(made.clone());
    });
    made
}

fn items(
    file: &Metafile,
    key: &str,
    size: Size,
    (u, washout): (f32, bool),
    fonts: &FontStack,
) -> Vec<DrawingItem> {
    let fit = Transform::scale(size.width / file.size.width, size.height / file.size.height);
    /* The picture ends with its frame; a line along the edge shows whole. */
    let frame = [-u, -u, size.width + u, size.height + u];
    let mut items = vec![DrawingItem::Clip(frame)];
    let mut clip = None;
    for mark in &file.marks {
        if mark.clip != clip {
            if clip.is_some() {
                items.push(DrawingItem::Unclip);
            }
            clip = mark.clip;
            items.extend(clip.map(|rect| DrawingItem::Clip(fit.map_rect(rect))));
        }
        let paled = washout.then(|| washed_out(&mark.what));
        match paled.as_ref().unwrap_or(&mark.what) {
            What::Path(item) => items.extend(path(item, fit, u)),
            What::Words(line) => words(line, fit, u, fonts, &mut items),
            What::Bitmap(b) => {
                let rect @ [x0, y0, x1, y1] = fit.map_rect(b.rect);
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let side = |flip| if flip { -1.0 } else { 1.0 };
                items.push(DrawingItem::Image(DrawingImage {
                    media_key: bitmap_key(key, b.number),
                    rect,
                    crop: Default::default(),
                    transform: Transform::translate(-cx, -cy)
                        .then(Transform::scale(side(b.flip_h), side(b.flip_v)))
                        .then(Transform::translate(cx, cy)),
                    washout,
                }));
            }
        }
    }
    if clip.is_some() {
        items.push(DrawingItem::Unclip);
    }
    items.push(DrawingItem::Unclip);
    items
}

/// Issue #1033 — a mark in Word's washout, as a bitmap's pixels are.
fn washed_out(what: &What) -> What {
    let pale = |[r, g, b, a]: [u8; 4]| {
        let [r, g, b] = [r, g, b].map(engine::washed_out);
        [r, g, b, a]
    };
    let paint = |paint: &mut VectorPaint| match paint {
        VectorPaint::Solid(color) => *color = pale(*color),
        VectorPaint::Linear { stops, .. } | VectorPaint::Radial { stops, .. } => {
            for stop in stops {
                stop.color = pale(stop.color);
            }
        }
    };
    let mut what = what.clone();
    match &mut what {
        What::Path(item) => {
            let line = item.stroke.as_mut().map(|s| &mut s.paint);
            item.fill.as_mut().into_iter().chain(line).for_each(paint);
        }
        What::Words(words) => {
            words.color = pale(words.color);
            words.ground = words.ground.map(pale);
        }
        What::Bitmap(_) => {}
    }
    what
}

fn path(item: &PathItem, fit: Transform, u: f32) -> Option<DrawingItem> {
    let [across, _, _, down, ..] = fit.0;
    let stroke = item.stroke.as_ref().map(|s| {
        let width = (s.width * (across * down).abs().sqrt()).max(HAIRLINE * u);
        VectorStroke {
            width,
            dash: s.dash.iter().map(|len| len * width).collect(),
            ..s.clone()
        }
    });
    let mut fill = item.fill.clone();
    if let Some(VectorPaint::Linear { from, to, .. }) = &mut fill {
        (*from, *to) = (fit.apply(*from), fit.apply(*to));
    }
    let item = PathItem {
        path: item.path.transformed(fit),
        fill,
        even_odd: item.even_odd,
        stroke,
        transform: Transform::IDENTITY,
    };
    item.is_finite().then(|| DrawingItem::Path(Arc::new(item)))
}

fn words(w: &Words, fit: Transform, u: f32, fonts: &FontStack, items: &mut Vec<DrawingItem>) {
    let [across, _, _, down, ..] = fit.0;
    let (sin, cos) = w.turn.sin_cos();
    /* How much larger the picture is along the line, and square to it. */
    let along = (across * cos).hypot(down * sin);
    let up = (across * sin).hypot(down * cos);
    let family = Some(w.family.clone()).filter(|f| !f.is_empty());
    let span = StyleSpan {
        start: 0,
        end: w.text.len() as u32,
        px_size: (w.em * up).clamp(0.5, engine::MAX_FONT_SIZE_PT * u),
        color: w.color,
        bold: w.bold,
        italic: w.italic,
        underline: if w.underline {
            engine::UnderlineStyle::Single
        } else {
            engine::UnderlineStyle::None
        },
        strike: w.strike,
        bg_color: None,
        font_family: family,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    };
    let base = if w.right_to_left {
        ShapingDirection::Rtl
    } else {
        ShapingDirection::Ltr
    };
    let mut block = one_line(&w.text, span, fonts, base, None, u);
    let Some(line) = block.lines.first_mut() else {
        return;
    };
    line.origin.x = 0.0;
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    let natural: f32 = glyphs.map(|g| g.x_advance).sum();
    let (baseline, height) = (line.origin.y + line.baseline, block.size.height);
    if natural <= 0.0 {
        return;
    }
    let stretch = match w.width {
        Some(width) => width * along / natural,
        None => w.stretch * along / up,
    };
    let stretch = if stretch.is_finite() {
        stretch.clamp(0.2, 5.0)
    } else {
        1.0
    };
    let x = match w.across {
        Across::Left => 0.0,
        Across::Centre => -natural / 2.0,
        Across::Right => -natural,
    };
    let y = match w.down {
        Down::Top => 0.0,
        Down::Baseline => -baseline,
        Down::Bottom => -height,
    };
    let at = fit.apply(w.at);
    let transform = Transform::translate(x, y)
        .then(Transform::scale(stretch, 1.0))
        .then(Transform::rotate(w.turn))
        .then(Transform::translate(at.x, at.y));
    if !transform.is_finite() {
        return;
    }
    if let Some(ground) = w.ground {
        let behind = PathItem::filled(VectorPath::rect(0.0, 0.0, natural, height), ground);
        items.push(DrawingItem::Path(Arc::new(
            behind.with_transform(transform),
        )));
    }
    items.push(DrawingItem::Text(DrawingText {
        blocks: vec![LayoutBlock::Paragraph(block)],
        texts: vec![w.text.clone()],
        transform,
    }));
}

/// One line of text in a drawing that nobody typed here (a chart's label, the
/// words of a metafile), or more where it has to stay within `limit`. Its
/// lines are aligned for a paper without end: whoever places it says where
/// each begins.
pub(crate) fn one_line(
    text: &str,
    span: StyleSpan,
    fonts: &FontStack,
    base_direction: ShapingDirection,
    limit: Option<f32>,
    u: f32,
) -> ParagraphBox {
    let px = span.px_size;
    let line = ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans: std::slice::from_ref(&span),
        base_direction,
        max_width: limit.unwrap_or(1.0e6),
        line_height: 1.2 * px,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: px,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT * u,
        breaks: Default::default(),
        font_line: Some(layout::FontLinePitch {
            multiple: 1.0,
            at_least: 0.0,
            empty: (0.95 * px, 0.25 * px),
        }),
        hyphenation: None,
    };
    let mut block = lay_out_wrapped(line, &[]);
    block.source_paragraph_id = 0;
    block
}

#[cfg(test)]
#[path = "played_metafile_tests.rs"]
pub(crate) mod tests;
