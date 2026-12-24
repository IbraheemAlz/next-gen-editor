//! Issue #191 - how a picture sits in its frame: the crop rectangle
//! (`<a:srcRect>`), the rotation and the flips (`<a:xfrm rot flipH flipV>`).
//!
//! The rules, each from the specification text (ECMA-376 / ISO 29500-1):
//!
//! - **The frame is unrotated.** [`crate::InlineKind::Image`]'s extent is the
//!   size of the picture's own frame; crop, flips and rotation never change
//!   it.
//! - **Rotation** is `ST_Angle` (20.1.10.3): 60 000ths of a degree, and
//!   "positive angles are clockwise (i.e., towards the positive y axis)". It
//!   turns the frame about its centre. The flips mirror the picture about
//!   the frame's centre BEFORE the rotation (a flipped picture turned by
//!   +30 degrees still turns clockwise).
//! - **Crop** edges are `ST_Percentage` (20.1.10.40): 1000ths of a percent
//!   of the picture's own size, measured inwards from the matching edge
//!   (20.1.8.55, `srcRect`). The window they leave is stretched over the
//!   whole frame. "A negative percentage specifies an outset": the window
//!   then reaches past the picture, and the part of the frame that covers
//!   no picture is PADDING - it stays unpainted (the page shows through),
//!   the picture fills the rest.
//! - **Layout** gives an object the box of its extent, on its side for one
//!   that lies on its side ([`ImageFraming::line_box`]), and on each edge what
//!   `<wp:effectExtent>` (20.4.2.6) says it needs beyond that, "used to
//!   calculate the appropriate wrapping for wrap types without a wrapping
//!   polygon and the appropriate line height for inline objects". A turned
//!   picture says there what its bounding box ([`ImageFraming::bounds`]) has
//!   more ([`ImageFraming::effect_extent_emu`]).
//!
//! Values are bounded like every other drawing measure: the reader, the
//! HTML paste door and [`crate::DocumentTree::repair_bounds`] all go
//! through [`ImageCrop::clamp_edge`] / [`ImageFraming::normalize_rotation`],
//! and [`ImageFraming::beyond_bound`] is the executable rule the fuzz
//! targets assert.

use serde::{Deserialize, Serialize};

/// One full turn in `ST_Angle` units (360 x 60 000).
pub const FULL_TURN: i32 = 21_600_000;
/// `ST_Angle` units per degree.
const UNITS_PER_DEGREE: f64 = 60_000.0;
/// 100 % in `ST_Percentage` units.
pub const CROP_FULL: i32 = 100_000;
/// The largest crop an edge may hold: the whole picture. Past it nothing
/// more can go.
pub const MAX_CROP: i32 = CROP_FULL;
/// The largest padding an edge may hold: 100 times the picture's own size.
/// In the largest frame Word lays out (22 in) such a picture is a quarter of
/// an inch wide - more padding than that has no use, and the bound keeps
/// every derived number small.
pub const MIN_CROP: i32 = -100 * CROP_FULL;
/// A crop that leaves less than 1/10 000 of a side shows nothing: that is one
/// pixel of a picture 10 000 pixels wide. It also keeps the scale the
/// painters derive from the window (its reciprocal) at or below 10 000 - PDF
/// holds a real number to 32 767.
const MIN_WINDOW: i64 = CROP_FULL as i64 / 10_000;

fn is_zero(v: &i32) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// `<a:srcRect l t r b>`: how much of the picture each edge cuts away, in
/// 1000ths of a percent of the picture's size on that axis. Negative = padding
/// (see the module docs).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct ImageCrop {
    #[serde(skip_serializing_if = "is_zero")]
    pub left: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub top: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub right: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub bottom: i32,
}

/// What a crop shows and where it lands: `source` is the part of the picture
/// that is visible (fractions of the picture, `[x0, y0, x1, y1]`, top-left
/// origin), `dest` the part of the frame it fills (fractions of the frame).
/// They differ from the unit square only where the crop cuts (`source`) or
/// pads (`dest`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropWindow {
    pub source: [f64; 4],
    pub dest: [f64; 4],
}

/// One axis of a [`CropWindow`]: `(source start, source end, dest start,
/// dest end)`; `None` when nothing of the picture is left.
fn axis_window(near: i32, far: i32) -> Option<(f64, f64, f64, f64)> {
    let full = i64::from(CROP_FULL);
    let (lo, hi) = (i64::from(near), full - i64::from(far));
    let span = hi - lo;
    let (s0, s1) = (lo.max(0), hi.min(full));
    if span < MIN_WINDOW || s1 <= s0 {
        return None;
    }
    let of = |v: i64, whole: i64| v as f64 / whole as f64;
    Some((
        of(s0, full),
        of(s1, full),
        of(s0 - lo, span),
        of(s1 - lo, span),
    ))
}

/// One axis of [`ImageCrop::picture_rect`].
fn axis_picture(near: i32, far: i32) -> Option<(f64, f64)> {
    axis_window(near, far)?;
    let full = f64::from(CROP_FULL);
    let span = full - f64::from(near) - f64::from(far);
    Some((-f64::from(near) / span, full / span))
}

impl ImageCrop {
    /// `true` when the whole picture shows and fills its frame.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// An edge value held to `MIN_CROP..=MAX_CROP`.
    pub fn clamp_edge(v: i64) -> i32 {
        v.clamp(i64::from(MIN_CROP), i64::from(MAX_CROP)) as i32
    }

    /// The visible window and where it lands in the frame; `None` when the
    /// edges leave nothing to paint.
    pub fn window(&self) -> Option<CropWindow> {
        let (sx0, sx1, dx0, dx1) = axis_window(self.left, self.right)?;
        let (sy0, sy1, dy0, dy1) = axis_window(self.top, self.bottom)?;
        Some(CropWindow {
            source: [sx0, sy0, sx1, sy1],
            dest: [dx0, dy0, dx1, dy1],
        })
    }

    /// Where the WHOLE picture would lie, as fractions of the frame (`[x, y,
    /// width, height]`, top-left origin) - the painters that clip instead of
    /// sampling a source rectangle (PDF, HTML) place it there and clip to the
    /// frame. `None` when the edges leave nothing to paint.
    pub fn picture_rect(&self) -> Option<[f64; 4]> {
        let (x, w) = axis_picture(self.left, self.right)?;
        let (y, h) = axis_picture(self.top, self.bottom)?;
        Some([x, y, w, h])
    }
}

/// A picture's crop, rotation and flips. The default is an upright, whole
/// picture ([`Self::is_identity`]), which every consumer treats exactly as
/// before issue #191.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct ImageFraming {
    #[serde(skip_serializing_if = "ImageCrop::is_none")]
    pub crop: ImageCrop,
    /// Clockwise turn about the frame's centre in 60 000ths of a degree,
    /// normalised to `0..`[`FULL_TURN`].
    #[serde(skip_serializing_if = "is_zero")]
    pub rotation: i32,
    #[serde(skip_serializing_if = "is_false")]
    pub flip_h: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub flip_v: bool,
    /// Issue #934 - Word's "washout", the pale look of a picture watermark
    /// ([`washed_out`]). It moves no geometry.
    #[serde(skip_serializing_if = "is_false")]
    pub washout: bool,
}

/// Issue #1033 - Word's washout, measured in Word for the web: a colour keeps
/// this much of its range, ...
pub const WASHOUT_STRENGTH: f32 = 0.3;
/// ... on top of the grey that black becomes.
pub const WASHOUT_BLACK: u8 = 205;

/// One colour channel of a washed-out picture, cut at white. The alpha stays:
/// what the picture covers, the colour of the page does not show through.
pub fn washed_out(v: u8) -> u8 {
    WASHOUT_BLACK.saturating_add((f32::from(v) * WASHOUT_STRENGTH) as u8)
}

impl ImageFraming {
    /// `true` for an upright, uncropped, unmirrored picture.
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// `true` when the picture is only cropped (or not even that): its frame
    /// is upright and unmirrored.
    pub fn is_upright(&self) -> bool {
        self.rotation == 0 && !self.flip_h && !self.flip_v
    }

    /// An angle in 60 000ths of a degree as the equal one in one turn.
    pub fn normalize_rotation(v: i64) -> i32 {
        v.rem_euclid(i64::from(FULL_TURN)) as i32
    }

    /// The rotation in degrees, clockwise, `0.0..360.0`.
    pub fn degrees(&self) -> f64 {
        f64::from(self.rotation) / UNITS_PER_DEGREE
    }

    /// `(sin, cos)` of the clockwise rotation - exact at every right angle,
    /// so a quarter turn stays on the pixel grid.
    pub fn sin_cos(&self) -> (f64, f64) {
        const QUARTER: i32 = FULL_TURN / 4;
        match self.rotation {
            0 => (0.0, 1.0),
            r if r == QUARTER => (1.0, 0.0),
            r if r == 2 * QUARTER => (0.0, -1.0),
            r if r == 3 * QUARTER => (-1.0, 0.0),
            _ => self.degrees().to_radians().sin_cos(),
        }
    }

    /// Issues #945 / #1276 - turned so far that Word lays the object's box on
    /// its side: from 45 to 135 and from 225 to 315 degrees. Measured in Word
    /// for the web at 44 and 46, 134 and 136, 224 and 226, 314 and 316; the
    /// four angles themselves were not.
    pub fn lies_on_its_side(&self) -> bool {
        const EIGHTH: i32 = FULL_TURN / 8;
        (EIGHTH..3 * EIGHTH).contains(&self.rotation.rem_euclid(FULL_TURN / 2))
    }

    /// The box Word gives a `width x height` object before what its
    /// `<wp:effectExtent>` adds on the four sides: its extent, on its side
    /// where the object is. The object stands centred on it.
    pub fn line_box<T>(&self, width: T, height: T) -> (T, T) {
        match self.lies_on_its_side() {
            true => (height, width),
            false => (width, height),
        }
    }

    /// The size of the rotated `width x height` frame's bounding box: what it
    /// covers. Any unit; unrotated sizes come back untouched.
    pub fn bounds(&self, width: f64, height: f64) -> (f64, f64) {
        if self.rotation == 0 {
            return (width, height);
        }
        let (sin, cos) = self.sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        (width * cos + height * sin, width * sin + height * cos)
    }

    /// [`Self::bounds`] of an EMU extent, to the nearest EMU.
    pub fn bounds_emu(&self, width_emu: i64, height_emu: i64) -> (i64, i64) {
        if self.rotation == 0 {
            return (width_emu, height_emu);
        }
        let (w, h) = self.bounds(width_emu as f64, height_emu as f64);
        (w.round() as i64, h.round() as i64)
    }

    /// `(left = right, top = bottom)` of the `<wp:effectExtent>` a rotated
    /// picture needs: how far its bounding box reaches past each edge of its
    /// [`Self::line_box`]. So a quarter turn needs none, and that is what Word
    /// writes for one (#868, read from a saved file). Never negative: an axis
    /// on which the turned frame is SMALLER than the box adds nothing.
    pub fn effect_extent_emu(&self, width_emu: i64, height_emu: i64) -> (i64, i64) {
        self.beyond(
            (width_emu, height_emu),
            self.line_box(width_emu, height_emu),
        )
    }

    /// [`Self::effect_extent_emu`] counted from the extent as it stands in the
    /// file, never on its side. This editor wrote it so until issue #1276: a
    /// picture 2 in wide and 1 in high, on its side, said half an inch above
    /// and below.
    pub fn upright_effect_extent_emu(&self, width_emu: i64, height_emu: i64) -> (i64, i64) {
        self.beyond((width_emu, height_emu), (width_emu, height_emu))
    }

    /// How far a turned frame of `size` reaches past `boxed`, about whose
    /// centre it is turned: `(left = right, top = bottom)`.
    fn beyond(&self, size: (i64, i64), boxed: (i64, i64)) -> (i64, i64) {
        let (bw, bh) = self.bounds_emu(size.0, size.1);
        let past = |bounds: i64, boxed: i64| (bounds.saturating_sub(boxed) / 2).max(0);
        (past(bw, boxed.0), past(bh, boxed.1))
    }

    /// The linear part `[a, b, c, d]` of "mirror, then turn clockwise" about
    /// the frame's centre in a y-DOWN space: a point `(x, y)` from the centre
    /// goes to `(a x + c y, b x + d y)`.
    pub fn matrix_y_down(&self) -> [f64; 4] {
        let (sin, cos) = self.sin_cos();
        let fx = if self.flip_h { -1.0 } else { 1.0 };
        let fy = if self.flip_v { -1.0 } else { 1.0 };
        [cos * fx, sin * fx, -sin * fy, cos * fy]
    }

    /// Hold every value to its bound; the number of values changed.
    pub fn repair(&mut self) -> u32 {
        let mut n = 0;
        let ImageFraming {
            crop:
                ImageCrop {
                    left,
                    top,
                    right,
                    bottom,
                },
            rotation,
            flip_h: _,
            flip_v: _,
            washout: _,
        } = self;
        for edge in [left, top, right, bottom] {
            let held = ImageCrop::clamp_edge(i64::from(*edge));
            n += u32::from(held != *edge);
            *edge = held;
        }
        let turned = Self::normalize_rotation(i64::from(*rotation));
        n += u32::from(turned != *rotation);
        *rotation = turned;
        n
    }

    /// The first value outside its bound, described; `None` when all hold.
    pub fn beyond_bound(&self) -> Option<String> {
        let c = &self.crop;
        [
            ("left", c.left),
            ("top", c.top),
            ("right", c.right),
            ("bottom", c.bottom),
        ]
        .into_iter()
        .find(|(_, v)| !(MIN_CROP..=MAX_CROP).contains(v))
        .map(|(edge, v)| format!("crop {edge} {v} is outside {MIN_CROP}..={MAX_CROP}"))
        .or_else(|| {
            (!(0..FULL_TURN).contains(&self.rotation))
                .then(|| format!("rotation {} is outside 0..{FULL_TURN}", self.rotation))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured in Word for the web on 24 December 2026.
    #[test]
    fn the_washout_makes_the_colours_of_word() {
        for (color, seen) in [
            ([0x00; 3], [0xCD; 3]),
            ([0x80; 3], [0xF3; 3]),
            ([0xC0, 0x00, 0x00], [0xFF, 0xCD, 0xCD]),
            ([0x1F, 0x77, 0xB4], [0xD6, 0xF0, 0xFF]),
            ([0x00, 0xB0, 0x50], [0xCD, 0xFF, 0xE5]),
            ([0xFF; 3], [0xFF; 3]),
        ] {
            assert_eq!(color.map(washed_out), seen, "{color:X?}");
        }
    }

    fn crop(left: i32, top: i32, right: i32, bottom: i32) -> ImageCrop {
        ImageCrop {
            left,
            top,
            right,
            bottom,
        }
    }

    fn turned(degrees: i32) -> ImageFraming {
        ImageFraming {
            rotation: degrees * 60_000,
            ..Default::default()
        }
    }

    #[test]
    fn a_crop_window_stretches_over_the_frame() {
        let w = crop(25_000, 10_000, 25_000, 30_000).window().expect("some");
        assert_eq!(w.source, [0.25, 0.1, 0.75, 0.7]);
        assert_eq!(w.dest, [0.0, 0.0, 1.0, 1.0]);
        let [x, y, pw, ph] = crop(25_000, 10_000, 25_000, 30_000)
            .picture_rect()
            .expect("some");
        assert_eq!((x, pw), (-0.5, 2.0));
        assert!((y + 0.1 / 0.6).abs() < 1e-12 && (ph - 1.0 / 0.6).abs() < 1e-12);
        let whole = ImageCrop::default().window().expect("some");
        assert_eq!(
            (whole.source, whole.dest),
            ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0])
        );
    }

    /// A negative edge pads: the picture is whole and the frame's outer part
    /// stays free.
    #[test]
    fn a_negative_edge_pads_the_frame() {
        let w = crop(-25_000, 0, -25_000, 0).window().expect("some");
        assert_eq!(w.source, [0.0, 0.0, 1.0, 1.0]);
        assert!((w.dest[0] - 1.0 / 6.0).abs() < 1e-12);
        assert!((w.dest[2] - 5.0 / 6.0).abs() < 1e-12);
        assert_eq!((w.dest[1], w.dest[3]), (0.0, 1.0));
        /* One side padded, the other cropped. */
        let w = crop(-100_000, 0, 50_000, 0).window().expect("some");
        assert_eq!((w.source[0], w.source[2]), (0.0, 0.5));
        assert!((w.dest[0] - 1.0 / 1.5).abs() < 1e-12);
        assert_eq!(w.dest[2], 1.0);
    }

    #[test]
    fn a_crop_that_leaves_nothing_has_no_window() {
        for c in [
            crop(50_000, 0, 50_000, 0),
            crop(100_000, 0, 0, 0),
            crop(80_000, 0, 80_000, 0),
            /* A window wholly outside the picture. */
            crop(100_000, 0, -100_000, 0),
            crop(0, -100_000, 0, 100_000),
            /* A sliver under 1/10 000. */
            crop(50_000, 0, 49_995, 0),
        ] {
            assert_eq!(c.window(), None, "{c:?}");
            assert_eq!(c.picture_rect(), None, "{c:?}");
        }
        assert!(crop(50_000, 0, 49_990, 0).window().is_some());
    }

    #[test]
    fn rotation_is_clockwise_and_exact_at_right_angles() {
        /* y down: the frame's right edge (1, 0) goes DOWN on +90. */
        assert_eq!(turned(90).matrix_y_down(), [0.0, 1.0, -1.0, 0.0]);
        assert_eq!(turned(180).matrix_y_down(), [-1.0, 0.0, 0.0, -1.0]);
        assert_eq!(turned(270).matrix_y_down(), [0.0, -1.0, 1.0, 0.0]);
        /* Mirror first, then turn: the right edge is the left one, which
        +90 sends UP. */
        let f = ImageFraming {
            flip_h: true,
            ..turned(90)
        };
        assert_eq!(f.matrix_y_down(), [0.0, -1.0, -1.0, 0.0]);
    }

    #[test]
    fn bounds_are_the_rotated_frame() {
        assert_eq!(turned(0).bounds(200.0, 100.0), (200.0, 100.0));
        assert_eq!(turned(90).bounds(200.0, 100.0), (100.0, 200.0));
        assert_eq!(turned(180).bounds(200.0, 100.0), (200.0, 100.0));
        let (w, h) = turned(30).bounds(200.0, 100.0);
        assert!((w - (200.0 * 0.866_025_4 + 50.0)).abs() < 1e-3, "{w}");
        assert!((h - (100.0 + 100.0 * 0.866_025_4)).abs() < 1e-3, "{h}");
    }

    /// Issues #945 / #1276 - the angles Word was measured at, and what it
    /// writes for a picture it turned itself (#868): 40 x 20 pt by 30 degrees,
    /// 100 x 50 pt by 90.
    #[test]
    fn an_object_on_its_side_has_its_box_on_its_side() {
        for upright in [0, 30, 44, 136, 180, 224, 316] {
            assert_eq!(turned(upright).line_box(80, 20), (80, 20), "{upright}");
        }
        for lying in [46, 60, 90, 134, 226, 270, 314] {
            assert_eq!(turned(lying).line_box(80, 20), (20, 80), "{lying}");
        }
        assert_eq!(
            turned(30).effect_extent_emu(508_000, 254_000),
            (29_470, 109_985)
        );
        assert_eq!(turned(90).effect_extent_emu(1_270_000, 635_000), (0, 0));
        assert_eq!(turned(0).effect_extent_emu(1_828_800, 914_400), (0, 0));
        /* The box and what is beyond it hold the turned frame. */
        for angle in (0..360).step_by(5) {
            let f = turned(angle);
            let (w, h) = f.line_box(1_828_800, 914_400);
            let (across, down) = f.effect_extent_emu(1_828_800, 914_400);
            let (bw, bh) = f.bounds_emu(1_828_800, 914_400);
            assert!(w + 2 * across >= bw - 1, "{angle}: {w} {across} {bw}");
            assert!(h + 2 * down >= bh - 1, "{angle}: {h} {down} {bh}");
        }
        assert_eq!(
            turned(90).upright_effect_extent_emu(1_828_800, 914_400),
            (0, 457_200),
            "as this editor counted it before"
        );
        assert_eq!(
            turned(30).upright_effect_extent_emu(508_000, 254_000),
            turned(30).effect_extent_emu(508_000, 254_000),
            "one that does not lie on its side is counted one way"
        );
    }

    #[test]
    fn values_are_held_to_their_bounds() {
        assert_eq!(ImageFraming::normalize_rotation(-5_400_000), 16_200_000);
        assert_eq!(ImageFraming::normalize_rotation(21_600_000), 0);
        assert_eq!(ImageFraming::normalize_rotation(i64::MIN), {
            i64::MIN.rem_euclid(21_600_000) as i32
        });
        let mut f = ImageFraming {
            crop: crop(i32::MAX, i32::MIN, 5, -7),
            rotation: -1,
            flip_h: true,
            flip_v: false,
            washout: false,
        };
        assert!(f.beyond_bound().is_some());
        assert_eq!(f.repair(), 3);
        assert_eq!(f.crop, crop(MAX_CROP, MIN_CROP, 5, -7));
        assert_eq!(f.rotation, FULL_TURN - 1);
        assert_eq!(f.beyond_bound(), None);
        assert_eq!(f.repair(), 0);
    }

    /// Additive on the wire: an upright picture serializes to nothing, and a
    /// value written before #191 reads as one.
    #[test]
    fn the_default_costs_no_snapshot_bytes() {
        let bytes = rmp_serde::to_vec_named(&ImageFraming::default()).expect("encode");
        assert_eq!(bytes, [0x80], "an empty map");
        let back: ImageFraming = rmp_serde::from_slice(&bytes).expect("decode");
        assert!(back.is_identity());
        let f = ImageFraming {
            crop: crop(1, 0, -3, 0),
            rotation: 5_400_000,
            flip_h: false,
            flip_v: true,
            washout: true,
        };
        let bytes = rmp_serde::to_vec_named(&f).expect("encode");
        assert_eq!(
            rmp_serde::from_slice::<ImageFraming>(&bytes).expect("decode"),
            f
        );
    }
}
