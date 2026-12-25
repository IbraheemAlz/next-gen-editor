//! Issue #860 — what Word's own page decorations paint: a text watermark
//! and a horizontal line, each lowered to a [`DrawingBox`] of one item. The
//! box tree places them like any drawing: the watermark floats behind the
//! text of every page its header stands on, the line is as wide as its text
//! line.

use crate::put_in_place::OBJECT;
use crate::{Engine, StoryTarget, full_page_rect, to_bridge_pos, to_engine_pos};
use bridge::{Event, LogicalPos as BridgeLogicalPos};
use engine::DocumentTree;
use engine::horizontal_line::HorizontalLine;
use engine::watermark::{PictureWatermark, Watermark, WatermarkRef, as_watermark};
use layout::{
    DrawingBox, DrawingItem, ParagraphConfig, PathItem, Size, StyleSpan, Transform, VectorPath,
};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, OutlineCmd, ShapingDirection};

/// The size the letters are laid out at before they are stretched. Any
/// would do: outlines scale.
const LAYOUT_PX: f32 = 100.0;

/// The slant of an italic the family has no face for (the painters').
const FAUX_SLANT: f32 = 0.22;

/// The extra stem of a bold the family has no face for, in em.
const FAUX_BOLD_EM: f32 = 0.04;

fn px(emu: i64, scale: f32) -> f32 {
    engine::emu_to_pt(emu) * scale
}

/// The unrotated frame of `w`.
pub(crate) fn watermark_size(w: &Watermark, scale: f32) -> Size {
    Size {
        width: px(w.width_emu, scale),
        height: px(w.height_emu, scale),
    }
}

/// The letters of `w`, stretched to its frame and turned about the frame's
/// centre. Measured in Word's page rendering: the text's advance width fills
/// the frame's width and the face's ascent + descent its height, so a
/// capital stands `descent` above the frame's bottom edge.
pub(crate) fn watermark_drawing(w: &Watermark, fonts: &FontStack, scale: f32) -> DrawingBox {
    let size = watermark_size(w, scale);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    w.hash(&mut h);
    scale.to_bits().hash(&mut h);
    let mut items = Vec::new();
    if let Some((path, natural)) = letters(w, fonts, &mut h)
        && natural.width > 0.0
        && natural.height > 0.0
        && size.width > 0.0
        && size.height > 0.0
    {
        let turn = (w.rotation as f64 / 60_000.0).to_radians() as f32;
        let (cx, cy) = (size.width / 2.0, size.height / 2.0);
        let place = Transform::scale(size.width / natural.width, size.height / natural.height)
            .then(Transform::translate(-cx, -cy))
            .then(Transform::rotate(turn))
            .then(Transform::translate(cx, cy));
        items.push(DrawingItem::Path(Arc::new(
            PathItem::filled(path, w.color).with_transform(place),
        )));
    }
    DrawingBox {
        size,
        items,
        key: h.finish(),
        live: None,
    }
}

/// The outlines of the text on one line, from the top left corner of its
/// `(advance width, ascent + descent)` box. One path, so overlapping
/// letters of a see-through watermark do not darken.
fn letters(w: &Watermark, fonts: &FontStack, key: &mut impl Hasher) -> Option<(VectorPath, Size)> {
    let family = Some(w.font.trim()).filter(|f| !f.is_empty());
    let spans = [StyleSpan {
        start: 0,
        end: w.text.len() as u32,
        px_size: LAYOUT_PX,
        color: w.color,
        bold: w.bold,
        italic: w.italic,
        underline: Default::default(),
        strike: false,
        bg_color: None,
        font_family: family.map(str::to_string),
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }];
    let base_direction = match text_pipeline::first_strong_direction(&w.text) {
        Some(ShapingDirection::Rtl) => ShapingDirection::Rtl,
        _ => ShapingDirection::Ltr,
    };
    let para = layout::layout_paragraph(ParagraphConfig {
        text: &w.text,
        fonts,
        inline_objects: &[],
        spans: &spans,
        base_direction,
        max_width: 1.0e6,
        line_height: LAYOUT_PX,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: LAYOUT_PX,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    });
    let line = para.lines.first()?;
    let faces: Vec<_> = line
        .runs
        .iter()
        .filter_map(|r| fonts.face(&r.font))
        .collect();
    let (mut ascent, mut descent) = (0.0f32, 0.0f32);
    for f in &faces {
        let (a, d) = f.em_extents();
        ascent = ascent.max(a * LAYOUT_PX);
        descent = descent.max(d * LAYOUT_PX);
    }
    let mut path = VectorPath::new();
    let mut pen = 0.0f32;
    for run in &line.runs {
        run.font.hash(key);
        let face = fonts.face(&run.font);
        for g in &run.glyphs {
            let (x, y) = (pen + g.x_offset, ascent - g.y_offset);
            pen += g.x_advance;
            let Some(outline) = face
                .filter(|_| g.id != 0)
                .and_then(|f| f.glyph_outline(g.id, LAYOUT_PX).ok())
            else {
                continue;
            };
            let slant = if run.attrs.faux_italic {
                FAUX_SLANT
            } else {
                0.0
            };
            append(&mut path, &outline, x, y, slant);
            if run.attrs.faux_bold {
                append(&mut path, &outline, x + FAUX_BOLD_EM * LAYOUT_PX, y, slant);
            }
        }
    }
    let natural = Size {
        width: pen,
        height: ascent + descent,
    };
    (!path.is_empty()).then_some((path, natural))
}

fn append(path: &mut VectorPath, outline: &[OutlineCmd], x: f32, y: f32, slant: f32) {
    /* A glyph's outline counts up from the baseline. */
    let at = |[gx, gy]: [f32; 2]| (x + gx + slant * gy, y - gy);
    for c in outline {
        match *c {
            OutlineCmd::MoveTo(p) => {
                let p = at(p);
                path.move_to(p.0, p.1);
            }
            OutlineCmd::LineTo(p) => {
                let p = at(p);
                path.line_to(p.0, p.1);
            }
            OutlineCmd::QuadTo(c, p) => {
                let (c, p) = (at(c), at(p));
                path.quad_to(c.0, c.1, p.0, p.1);
            }
            OutlineCmd::CurveTo(c1, c2, p) => {
                let (c1, c2, p) = (at(c1), at(c2), at(p));
                path.cubic_to(c1.0, c1.1, c2.0, c2.1, p.0, p.1);
            }
            OutlineCmd::Close => {
                path.close();
            }
        }
    }
}

/// The bar of `l` in a text line `line` px wide.
pub(crate) fn line_drawing(l: &HorizontalLine, line: f32, scale: f32) -> DrawingBox {
    let size = Size {
        width: line.max(0.0),
        height: px(l.height_emu, scale),
    };
    let (x, width) = l.bar(size.width, scale);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    l.hash(&mut h);
    scale.to_bits().hash(&mut h);
    let [r, g, b] = l.color;
    DrawingBox {
        size,
        items: vec![DrawingItem::Rule(
            [x, 0.0, width, size.height],
            [r, g, b, 255],
        )],
        key: h.finish(),
        live: None,
    }
}

/// Word's "Semitransparent".
const SEMITRANSPARENT: u8 = 128;

impl Engine {
    /// `SelectionChanged.page_marks`: what the Page Color and Watermark
    /// menus show as chosen.
    pub(crate) fn page_marks_state(&self) -> Option<bridge::BridgePageMarks> {
        let doc = self.undo.current();
        let rgb = |[r, g, b]: [u8; 3]| bridge::Color { r, g, b, a: 255 };
        let color = doc.settings.shown_page_color().map(rgb);
        let (shown, page_numbers) = self.with_cached_sections(|sections| {
            let numbers = doc.has_page_numbers_in(sections);
            (doc.shown_watermark_in(sections), numbers)
        });
        let picture_watermark = matches!(shown, Some(WatermarkRef::Picture(_)));
        let look = |p: PictureWatermark| bridge::BridgePictureWatermark {
            scale: p.scale.map(|s| (s as f32).clamp(0.01, 10.0)),
            washout: p.washout,
        };
        let picture = picture_watermark
            .then(|| self.with_cached_sections(|sections| doc.picture_watermark_in(sections)))
            .flatten()
            .map(look);
        let watermark = match shown {
            Some(WatermarkRef::Text(w)) => {
                let [r, g, b, a] = w.color;
                Some(bridge::BridgeWatermark {
                    text: w.text.clone(),
                    font: (!w.font.is_empty()).then(|| w.font.clone()),
                    color: rgb([r, g, b]),
                    semitransparent: a < 255,
                    diagonal: w.rotation != 0,
                })
            }
            _ => None,
        };
        let any = color.is_some() || shown.is_some() || page_numbers;
        any.then_some(bridge::BridgePageMarks {
            color,
            watermark,
            picture_watermark,
            picture,
            page_numbers,
        })
    }

    /// `Command::SetPageColor` (issue #860; a colour of the theme: #938).
    pub(crate) fn do_set_page_color(
        &mut self,
        color: Option<bridge::Color>,
        theme: Option<bridge::ThemeColor>,
    ) -> Event {
        let (color, reference) = match theme.map(|t| self.theme_color(t)) {
            Some((rgb, reference)) => (Some(rgb), reference),
            None => (color.map(|c| [c.r, c.g, c.b]), None),
        };
        match self.undo.current().try_set_page_color(color, reference) {
            Some(doc) => self.push_page_marks(doc),
            None => self.selection_changed(),
        }
    }

    /// `Command::SetWatermark` (issue #860).
    pub(crate) fn do_set_watermark(&mut self, spec: Option<bridge::BridgeWatermark>) -> Event {
        let mark = spec.map(|s| {
            let text: String = s
                .text
                .trim()
                .chars()
                .take(engine::watermark::MAX_WATERMARK_CHARS)
                .collect();
            let c = s.color;
            let a = if s.semitransparent {
                SEMITRANSPARENT
            } else {
                255
            };
            Watermark {
                text,
                font: s.font.unwrap_or_default().trim().to_string(),
                color: [c.r, c.g, c.b, a],
                rotation: if s.diagonal {
                    engine::watermark::WATERMARK_DIAGONAL
                } else {
                    0
                },
                ..Watermark::default()
            }
        });
        if mark.as_ref().is_some_and(|m| m.text.is_empty()) {
            return Event::error_kind(
                bridge::ErrorKind::InvalidArgument,
                "SetWatermark: the watermark has no text",
            );
        }
        let doc = self.undo.current();
        let mark = mark.map(|m| doc.as_the_watermark_there(m));
        let changed = doc.try_set_watermark(mark.as_ref());
        self.push_watermark(changed)
    }

    /// `Command::SetPictureWatermark` (issue #934; without a picture, the one
    /// that is there: issue #1347).
    pub(crate) fn do_set_picture_watermark(
        &mut self,
        image: Option<crate::BridgeImageBlob>,
        scale: Option<f32>,
        washout: bool,
    ) -> Event {
        const NAME: &str = "SetPictureWatermark";
        const SCALES: std::ops::RangeInclusive<f32> = 0.01..=10.0;
        if let Some(scale) = scale.filter(|s| !SCALES.contains(s)) {
            return Event::error_kind(
                bridge::ErrorKind::OutOfRange,
                format!("{NAME}: scale is {scale}, it goes from 0.01 to 10"),
            );
        }
        let doc = self.undo.current();
        let (picture, size) = match image {
            Some(image) => {
                let one = std::slice::from_ref(&image);
                if let Some(refused) = crate::picture_insert::refused(NAME, doc, one) {
                    return refused;
                }
                let pixels = (image.width, image.height);
                let size = crate::picture_insert::natural_size(&image.bytes, pixels);
                let picture = engine::ImageBlob {
                    content_type: image.mime,
                    data: image.bytes.into(),
                };
                (picture, size)
            }
            None => match doc.picture_watermark_in(&doc.effective_sections()) {
                Some(there) => (there.picture, there.size),
                None => {
                    return Event::error_kind(
                        bridge::ErrorKind::InvalidArgument,
                        format!("{NAME}: there is no picture to change"),
                    );
                }
            },
        };
        let changed = doc.try_set_picture_watermark(&PictureWatermark {
            picture,
            size,
            scale: scale.map(f64::from),
            washout,
        });
        self.push_watermark(changed)
    }

    /// One undo step for a document with another watermark, none without one.
    fn push_watermark(&mut self, changed: Option<DocumentTree>) -> Event {
        let Some(doc) = changed else {
            return self.selection_changed();
        };
        /* The shape is an object of the header's text: the caret of a header
        being edited moves with the letters it stands between. Worked out
        from the text alone, because a crash recovery repeats the command
        without a layout. */
        let header = matches!(self.active_story, StoryTarget::Header { .. });
        let before = header.then(|| self.story_doc()).flatten();
        let boxed = self.band_box_history();
        self.push_edit(doc);
        if boxed.is_some() {
            self.settle_band_box(boxed.as_ref());
            return self.page_marks_changed();
        }
        if let (Some(before), Some(after)) = (before, self.story_doc())
            && let Some(sel) = self.selection.as_mut()
        {
            sel.anchor = beside_the_same_letters(&before, &after, &sel.anchor);
            sel.caret = beside_the_same_letters(&before, &after, &sel.caret);
            sel.ideal_x = None;
        }
        self.page_marks_changed()
    }

    fn push_page_marks(&mut self, doc: DocumentTree) -> Event {
        self.push_edit(doc);
        self.page_marks_changed()
    }

    pub(crate) fn page_marks_changed(&mut self) -> Event {
        self.invalidate_layout_snapshot();
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// `Command::InsertHorizontalLine` (issue #860): Word's line at the
    /// caret, in place of the selection.
    pub(crate) fn do_insert_horizontal_line(&mut self) -> Event {
        let Some(sel) = self.selection.clone() else {
            return Event::error_kind(
                bridge::ErrorKind::NoSelection,
                "InsertHorizontalLine: no caret (set a selection first)",
            );
        };
        let doc = self.with_selection_doc(Clone::clone);
        let (start, end) = crate::ordered(sel.anchor, sel.caret);
        let taken = self.cleared_place("InsertHorizontalLine", &doc, (&start, end), OBJECT);
        let place = match taken {
            Ok(place) => place,
            Err(e) => return *e,
        };
        let review = self
            .tracking_changes
            .then(|| (self.review_author.clone(), self.current_review_date()));
        let review = review.as_ref().map(|(a, d)| (a.as_str(), d.as_str()));
        let line = HorizontalLine::default();
        let at = to_engine_pos(place.at.clone());
        let Some((tree, caret)) = place.base.insert_horizontal_line_at(&at, line, review) else {
            return Event::error_kind(
                bridge::ErrorKind::InvalidArgument,
                "InsertHorizontalLine: the caret is in no paragraph",
            );
        };
        let armed = self.pending_format.clone();
        let tree = self.settled_in_place(tree, &doc, place, OBJECT.len(), armed);
        let caret = to_bridge_pos(caret);
        if self.story_active() {
            return self.commit_story_edit(&tree, caret);
        }
        self.commit_edit(tree, caret)
    }
}

/// `true` when what `im` frames in `story` is letters set as a drawing (a
/// watermark or a WordArt of the header).
pub(crate) fn is_text_mark(story: &DocumentTree, im: &bridge::ImageRect) -> bool {
    let para = story.paragraph_at_path(&crate::bridge_path_to_engine(&im.path));
    para.is_some_and(|p| {
        let mut objects = p.inline_objects.iter();
        objects.any(|o| o.at == im.at && matches!(o.kind, engine::InlineKind::Watermark(_)))
    })
}

/// Where the position `pos` of a header is in `after`, the same header with
/// another watermark (or none). A new one stands in front of the first
/// paragraph's text.
fn beside_the_same_letters(
    before: &DocumentTree,
    after: &DocumentTree,
    pos: &BridgeLogicalPos,
) -> BridgeLogicalPos {
    const SENTINEL: u32 = '\u{FFFC}'.len_utf8() as u32;
    let at = to_engine_pos(pos.clone());
    let marks = |doc: &DocumentTree, end: u32| -> u32 {
        let objects = doc.paragraph_at_path(&at.path).map(|p| &p.inline_objects);
        let marks = objects.into_iter().flatten();
        let marks = marks.filter(|o| o.at < end && as_watermark(o).is_some());
        marks.count() as u32 * SENTINEL
    };
    let letters = pos.offset.saturating_sub(marks(before, pos.offset));
    let offset = match letters {
        0 => 0,
        n => n + marks(after, u32::MAX),
    };
    let snapped = after
        .paragraph_at_path(&at.path)
        .map_or(0, |p| p.snap_offset(offset));
    BridgeLogicalPos {
        path: pos.path.clone(),
        offset: snapped,
    }
}
