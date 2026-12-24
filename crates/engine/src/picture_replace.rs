//! Issue #1237 — another file in the place of a picture (Picture Format >
//! Change Picture).
//!
//! What stays is what somebody did with the picture: its place in the text or
//! on the page, the wrap, the link, the title, the border and the effects, its
//! width and how it was turned. What belongs to the old file goes: its
//! proportions, its crop, its description.
//!
//! The object keeps its markup, which still names the old file; the writer
//! puts the new one there (`format-docx`, `schema::picture_swap`).

use crate::image_framing::FULL_TURN;
use crate::media::mint_media_key;
use crate::picture_edit::place_anchor;
use crate::{
    BlockPath, DocumentTree, FloatOffset, ImageBlob, ImageCrop, ImageFraming, InlineKind,
    InlineObject, fit_extent_within_bound, shrink_to_fit, upright_framing,
};

/// The file that takes the place of another one.
pub struct NewPicture {
    pub blob: ImageBlob,
    /// Its own size in EMU, as it is stored ([`crate::natural_extent_emu`]).
    pub natural_emu: (i64, i64),
    /// How high the page's text area is: no picture grows past it.
    pub page_height_emu: Option<i64>,
}

/// A turn as "mirror left to right (or not), then turn clockwise"; mirrored
/// top to bottom is that and half a turn.
type Turn = (i64, bool);

fn turn_of(f: &ImageFraming) -> Turn {
    let half = if f.flip_v { FULL_TURN / 2 } else { 0 };
    (
        i64::from(f.rotation) + i64::from(half),
        f.flip_h != f.flip_v,
    )
}

/// First `first`, then `then`.
fn in_turn((turn, mirror): Turn, (then, mirrors): Turn) -> Turn {
    let turn = if mirrors { -turn } else { turn };
    (then + turn, mirror != mirrors)
}

fn undone((turn, mirror): Turn) -> Turn {
    (if mirror { turn } else { -turn }, mirror)
}

/// The framing of a file that stands upright with `new`, in the place of one
/// that stood upright with `old` and was shown with `was`: turned by hand as
/// that one was, and whole.
fn framing_like(was: &ImageFraming, old: &ImageFraming, new: &ImageFraming) -> ImageFraming {
    let whole = ImageFraming {
        crop: ImageCrop::default(),
        ..*was
    };
    if old == new {
        return whole;
    }
    let by_hand = in_turn(undone(turn_of(old)), turn_of(was));
    let (rotation, flip_h) = in_turn(turn_of(new), by_hand);
    ImageFraming {
        rotation: ImageFraming::normalize_rotation(rotation),
        flip_h,
        flip_v: false,
        ..whole
    }
}

/// How far the corner of what is seen of a frame lies from the frame's own.
fn seen_corner(framing: &ImageFraming, (w, h): (i64, i64)) -> (i64, i64) {
    let (seen_w, seen_h) = framing.bounds_emu(w, h);
    ((w - seen_w) / 2, (h - seen_h) / 2)
}

impl InlineObject {
    /// Whether another file can take its place: a picture, or the frame of one
    /// that is only linked (#225). What an embedded object shows of itself is
    /// that object's.
    pub fn can_change_picture(&self) -> bool {
        let source = self.source_xml.as_deref().unwrap_or_default();
        (self.is_picture() || self.external_picture().is_some())
            && !source.starts_with(b"<w:object")
    }

    /// Show `new`, stored under `key`, in the place of `old`.
    fn show_instead(&mut self, old: Option<&ImageBlob>, key: &str, new: &NewPicture) -> bool {
        if !self.can_change_picture() {
            return false;
        }
        let InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
            framing,
        } = &mut self.kind
        else {
            return false;
        };
        let was = (*framing, (*width_emu, *height_emu));
        /* A frame nobody turned shows any file as it is stored. */
        let stood = old
            .filter(|_| !was.0.is_upright())
            .map_or_else(ImageFraming::default, |b| upright_framing(&b.data));
        let stands = upright_framing(&new.blob.data);

        let (width, height) = stood.seen_sides(was.1);
        let (own_width, own_height) = stands.seen_sides(new.natural_emu);
        let size = if width > 0 && own_width > 0 {
            let (w, own_w) = (i128::from(width), i128::from(own_width));
            let high = (w * i128::from(own_height) + own_w / 2) / own_w;
            (width, i64::try_from(high).unwrap_or(i64::MAX).max(1))
        } else {
            (own_width, own_height)
        };
        let highest = new.page_height_emu.map(|page| page.max(height));
        let size = shrink_to_fit(size.0, size.1, None, highest);
        let size = stands.seen_sides(fit_extent_within_bound(size.0, size.1));

        *framing = framing_like(&was.0, &stood, &stands);
        (*width_emu, *height_emu) = size;
        rel_id.clear();
        rel_id.push_str(key);
        *media_key = None;
        let (from, to) = (seen_corner(&was.0, was.1), seen_corner(framing, size));
        self.drawing = None;
        if let Some(anchor) = self.anchor.as_deref_mut().filter(|_| from != to) {
            let moved = |at: FloatOffset, by: i64| match at {
                FloatOffset::Emu(v) if by != 0 => Some(v.saturating_add(by)),
                _ => None,
            };
            let h = moved(anchor.position_h.offset, from.0 - to.0);
            let v = moved(anchor.position_v.offset, from.1 - to.1);
            place_anchor(anchor, h, v);
        }
        self.set_alt_text("", false);
        true
    }
}

impl DocumentTree {
    /// `new` in the place of the picture anchored at `(path, at)`; `None` when
    /// nothing stands there that shows a file.
    pub fn try_replace_picture_at(
        &self,
        path: &BlockPath,
        at: u32,
        new: NewPicture,
    ) -> Option<Self> {
        let key = mint_media_key(self.media.len(), |k| self.media.contains_key(k));
        let mut out = self.try_edit_picture_at(path, at, |io| {
            let old = io.kind.image_media_key().and_then(|k| self.media.get(k));
            io.show_instead(old, &key, &new)
        })?;
        out.media.insert(key, new.blob);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUARTER: i32 = FULL_TURN / 4;

    fn turned(quarters: i32, flip_h: bool, flip_v: bool) -> ImageFraming {
        ImageFraming {
            rotation: quarters * QUARTER,
            flip_h,
            flip_v,
            ..Default::default()
        }
    }

    fn all() -> Vec<ImageFraming> {
        let quarters = (0..4).flat_map(|q| [(q, false), (q, true)]);
        quarters
            .flat_map(|(q, h)| [turned(q, h, false), turned(q, h, true)])
            .collect()
    }

    /// `after` behind `first`, by their matrices.
    fn product(after: &ImageFraming, first: &ImageFraming) -> [f64; 4] {
        let ([a, b, c, d], [e, f, g, h]) = (after.matrix_y_down(), first.matrix_y_down());
        [a * e + c * f, b * e + d * f, a * g + c * h, b * g + d * h]
    }

    fn shows(framing: &ImageFraming, matrix: &[f64; 4]) -> bool {
        let own = framing.matrix_y_down();
        own.iter().zip(matrix).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    /// Whatever the marks of the two photos say and however the first one was
    /// turned by hand, the second one is turned so.
    #[test]
    fn a_turn_by_hand_stays_and_the_turn_of_a_photo_is_its_own() {
        for by_hand in all() {
            for old in all() {
                /* What the first one was shown with, found by its matrix. */
                let shown = product(&by_hand, &old);
                let was = all().into_iter().find(|f| shows(f, &shown));
                let was = was.expect("a turn by quarters");
                for new in all() {
                    let now = framing_like(&was, &old, &new);
                    let right = shows(&now, &product(&by_hand, &new));
                    assert!(right, "{by_hand:?} {old:?} {new:?}: {now:?}");
                }
            }
        }
    }

    #[test]
    fn a_turn_of_any_angle_keeps_its_spelling_between_files_that_stand_upright() {
        let was = ImageFraming {
            rotation: 1_800_000,
            flip_v: true,
            washout: true,
            crop: ImageCrop {
                left: 10_000,
                ..Default::default()
            },
            ..Default::default()
        };
        let upright = ImageFraming::default();
        let now = framing_like(&was, &upright, &upright);
        assert_eq!(
            now,
            ImageFraming {
                crop: ImageCrop::default(),
                ..was
            }
        );
    }
}
