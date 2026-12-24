//! Issue #853 - the one edit of a picture's frame: what is cropped away, how
//! far the picture is turned and whether it is mirrored, and with them the
//! frame's size and the place of a floating picture.
//!
//! They belong together: a crop makes the frame smaller by what it cuts, and
//! of a floating picture what is left must stay where it is, so one drag of a
//! crop handle changes all three. One change here is one step of the history.
//!
//! The rules of the values themselves are [`crate::image_framing`]'s and
//! `emu_bounds`'; every value is held to them here again, whoever calls.

use std::sync::Arc;

use crate::horizontal_line::{HorizontalLine, HorizontalLineWidth};
use crate::{
    BlockPath, DocumentTree, FloatAnchor, FloatOffset, HPosition, HRelativeFrom, ImageCrop,
    ImageFraming, InlineKind, InlineObject, VPosition, VRelativeFrom, WrapKind, clamp_extent_emu,
    clamp_offset_emu, walk_paragraphs,
};

/// What a picture's frame becomes; an absent part stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureFrameChange {
    /// The crop, the turn and the mirror. The washout of a watermark picture
    /// (#934) is not the user's to set here: it stays the picture's.
    pub framing: Option<ImageFraming>,
    /// Width and height of the UNROTATED frame in EMU.
    pub size_emu: Option<(i64, i64)>,
    /// Of a floating picture: the distance of the frame's left edge from what
    /// it is placed against. The axis then stands at a fixed distance, also
    /// when it was aligned before.
    pub offset_h_emu: Option<i64>,
    /// The same for the frame's top edge.
    pub offset_v_emu: Option<i64>,
}

impl InlineKind {
    /// `true` for an object with a frame of its own: what is selected with
    /// handles, resized, moved and wrapped. A formula, a form field and the
    /// mark of a note are text; a watermark is changed from its menu.
    pub fn has_frame(&self) -> bool {
        matches!(
            self,
            Self::Image { .. } | Self::HorizontalLine(_) | Self::TextBox { .. }
        )
    }
}

impl InlineObject {
    /// `true` for an object that shows a picture file: what can be cropped. A
    /// shape and a chart are drawn from their own description.
    pub fn is_picture(&self) -> bool {
        self.drawing.is_none()
            && matches!(&self.kind, InlineKind::Image { rel_id, .. } if !rel_id.is_empty())
    }

    /// What is cropped away of the object, how it is turned and mirrored; `None`
    /// for one that has no such thing to change. Issue #1099 - a shape, a line
    /// and a group are turned like a picture; a text box is not, until its text
    /// turns with it (#166), and a chart and a horizontal line never are.
    pub fn framing(&self) -> Option<ImageFraming> {
        match &self.kind {
            InlineKind::Image { framing, .. } if self.is_picture() => Some(*framing),
            InlineKind::Image { .. } => self.drawing.as_ref()?.turn(),
            _ => None,
        }
    }

    /// Crops, turns and mirrors the object like `to`, as far as it can be;
    /// answers whether that changed it. The washout of a watermark picture
    /// (#934) stays.
    fn set_framing(&mut self, to: ImageFraming) -> bool {
        let Some(was) = self.framing() else {
            return false;
        };
        let to = held(to);
        if let (InlineKind::Image { framing, .. }, true) = (&mut self.kind, self.drawing.is_none())
        {
            *framing = ImageFraming {
                washout: was.washout,
                ..to
            };
            return *framing != was;
        }
        let drawing = self.drawing.as_mut().map(Arc::make_mut);
        drawing.is_some_and(|d| d.set_turn(to))
    }
}

/// Give an object with handles this size; answers whether that changed it.
/// Never past Word's 22 in (#459), whoever calls.
pub(crate) fn resize(io: &mut InlineObject, width_emu: i64, height_emu: i64) -> bool {
    let extent = (clamp_extent_emu(width_emu), clamp_extent_emu(height_emu));
    let fits = io.fits_its_text();
    match &mut io.kind {
        /* Issue #163 - of a box that fits its text only the width is the
        user's; the height is the text's from now on, so pulling at the bottom
        of a box that was too high brings it back to its text. */
        InlineKind::TextBox {
            width_emu, story, ..
        } if fits => {
            let changed = *width_emu != extent.0 || !story.dirty;
            *width_emu = extent.0;
            story.dirty = true;
            changed
        }
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        }
        | InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        } => {
            let changed = (*width_emu, *height_emu) != extent;
            (*width_emu, *height_emu) = extent;
            changed
        }
        /* Issue #860 - the handles of a horizontal line set its own size. */
        InlineKind::HorizontalLine(l) => {
            let sized = HorizontalLine {
                width: HorizontalLineWidth::Emu(extent.0),
                height_emu: extent.1,
                ..l.clone()
            };
            let changed = *l != sized;
            *l = sized;
            changed
        }
        _ => false,
    }
}

/// Put a floating object at fixed distances on the axes that name one. A
/// `simplePos` object stands on the page's corner: both axes go on from
/// there, so the one that is not named does not move.
pub(crate) fn place_anchor(anchor: &mut FloatAnchor, h_emu: Option<i64>, v_emu: Option<i64>) {
    if h_emu.is_none() && v_emu.is_none() {
        return;
    }
    if anchor.simple_pos {
        anchor.position_h.relative_from = HRelativeFrom::Page;
        anchor.position_v.relative_from = VRelativeFrom::Page;
        anchor.position_h.offset = FloatOffset::Emu(clamp_offset_emu(anchor.simple_pos_x_emu));
        anchor.position_v.offset = FloatOffset::Emu(clamp_offset_emu(anchor.simple_pos_y_emu));
        anchor.simple_pos = false;
    }
    if let Some(h) = h_emu {
        anchor.position_h.offset = FloatOffset::Emu(clamp_offset_emu(h));
    }
    if let Some(v) = v_emu {
        anchor.position_v.offset = FloatOffset::Emu(clamp_offset_emu(v));
    }
}

/// How a picture goes with the text: Word's Wrap Text menu (issue #137).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureWrap {
    /// In the line of text, like a letter.
    InLine,
    /// On the page, the text beside it, above and below it, or (with
    /// `WrapKind::None`) behind or in front of it.
    Floating { wrap: WrapKind, behind_doc: bool },
}

/// How far apart Word keeps text from the sides of a picture it takes out of
/// the line: 1/8 in. Above and below it leaves none.
const SIDE_DISTANCE_EMU: i64 = 114_300;
/// The layers of floating objects lie this far apart in Word's files.
const LAYER_STEP: u32 = 1_024;

/// Take the picture out of the line of text: it floats `place` (from its
/// column's left edge, from its paragraph's top), anchored where it stood, on
/// `layer`. What it says about itself goes along.
fn lift(io: &mut InlineObject, (h, v): (i64, i64), layer: u32) {
    let doc_pr_xml = io.doc_pr_for_anchor();
    /* Without a drawing around it that is all the markup there was. */
    if io.source_xml.as_deref().is_some_and(is_doc_pr) {
        io.source_xml = None;
    }
    io.anchor = Some(Box::new(FloatAnchor {
        position_h: HPosition {
            relative_from: HRelativeFrom::Column,
            offset: FloatOffset::Emu(clamp_offset_emu(h)),
        },
        position_v: VPosition {
            relative_from: VRelativeFrom::Paragraph,
            offset: FloatOffset::Emu(clamp_offset_emu(v)),
        },
        relative_height: layer,
        dist_left_emu: SIDE_DISTANCE_EMU,
        dist_right_emu: SIDE_DISTANCE_EMU,
        doc_pr_xml,
        ..FloatAnchor::default()
    }));
}

/// Put a floating object into the line of text, where its anchor stands.
fn set_in_line(io: &mut InlineObject) -> bool {
    let Some(anchor) = io.anchor.take() else {
        return false;
    };
    if io.markup().is_none() {
        io.source_xml = anchor.doc_pr_xml.map(String::into_bytes);
    }
    true
}

/// A `<wp:docPr>` alone: all an object made in the editor has to say.
fn is_doc_pr(xml: &[u8]) -> bool {
    xml.starts_with(b"<wp:docPr")
}

/// `framing` with every value inside its bound.
fn held(framing: ImageFraming) -> ImageFraming {
    let c = framing.crop;
    ImageFraming {
        crop: ImageCrop {
            left: ImageCrop::clamp_edge(i64::from(c.left)),
            top: ImageCrop::clamp_edge(i64::from(c.top)),
            right: ImageCrop::clamp_edge(i64::from(c.right)),
            bottom: ImageCrop::clamp_edge(i64::from(c.bottom)),
        },
        rotation: ImageFraming::normalize_rotation(i64::from(framing.rotation)),
        ..framing
    }
}

impl DocumentTree {
    /// Issues #137 / #167 - let the text go with the picture, drawing or text
    /// box anchored at `(path, at)` as `wrap` says (a horizontal line is a line
    /// of the text itself). One that leaves the line of text gets the place
    /// `place_emu`: where it stood, measured from its column's left edge and
    /// its paragraph's top; for every other one that number means nothing.
    /// Of one that floats already only the wrap changes. `None` when it goes
    /// with the text that way already, or no picture stands there.
    pub fn try_set_picture_wrap_at(
        &self,
        path: &BlockPath,
        at: u32,
        wrap: PictureWrap,
        place_emu: (i64, i64),
    ) -> Option<Self> {
        self.try_edit_picture_at(path, at, |io| {
            if matches!(io.kind, InlineKind::HorizontalLine(_)) {
                return false;
            }
            let PictureWrap::Floating { wrap, behind_doc } = wrap else {
                return set_in_line(io);
            };
            let lifted = io.anchor.is_none();
            if lifted {
                lift(io, place_emu, self.layer_in_front());
            }
            lifted
                | crate::edit_anchor(io, |anchor| {
                    if anchor.wrap != wrap {
                        anchor.wrap = wrap;
                        anchor.wrap_xml = None;
                    }
                    anchor.behind_doc = wrap == WrapKind::None && behind_doc;
                })
        })
    }

    /// The layer in front of every floating object of this story.
    pub(crate) fn layer_in_front(&self) -> u32 {
        let mut top = None;
        walk_paragraphs(&self.blocks, &mut |p| {
            let layers = p.inline_objects.iter().filter_map(|io| io.anchor.as_ref());
            top = top.max(layers.map(|a| a.relative_height).max());
        });
        top.map_or(FloatAnchor::default().relative_height, |top: u32| {
            top.saturating_add(LAYER_STEP).min(i32::MAX as u32)
        })
    }

    /// Issue #853 - change the frame of the picture anchored at `(path, at)`:
    /// its crop, turn and mirror, its size and (floating) its place, in one
    /// step. `None` when nothing of it changes, or when no picture stands
    /// there: the paragraph keeps its source bytes and the caller pushes no
    /// undo step.
    pub fn try_set_picture_frame_at(
        &self,
        path: &BlockPath,
        at: u32,
        change: PictureFrameChange,
    ) -> Option<Self> {
        self.try_edit_picture_at(path, at, |io| {
            let mut changed = false;
            if let Some(next) = change.framing {
                changed |= io.set_framing(next);
            }
            if let Some((w, h)) = change.size_emu {
                changed |= resize(io, w, h);
            }
            changed
                | crate::edit_anchor(io, |anchor| {
                    place_anchor(anchor, change.offset_h_emu, change.offset_v_emu);
                })
        })
    }
}
