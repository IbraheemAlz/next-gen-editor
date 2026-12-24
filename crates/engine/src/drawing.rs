//! Issue #856 — the model of a drawing that is no picture: a shape, a line,
//! a group, a drawing canvas, SmartArt, a VML shape. (Word's horizontal line and
//! a text watermark are objects of their own: [`crate::horizontal_line`],
//! [`crate::watermark`].)
//!
//! The `.docx` reader lowers the object's source element to this
//! (`format_docx::parts::shape`) and `layout::shape` turns it into paths.
//! What it holds is DECIDED, so that layout needs nothing but numbers: a
//! theme colour is a colour, a style reference is the fill and line it
//! names, a group is gone and its children stand in the drawing's own space.
//!
//! Read-only: [`crate::InlineObject::source_xml`] stays the truth a save
//! writes. A resize changes the object's extent, never this model: layout
//! fits the shapes from [`Drawing::width_emu`] to it ([`OnResize`]).
//!
//! Integers only — EMU, 60 000ths of a degree, 1 000ths of a percent, the
//! units DrawingML itself uses — so two equal drawings hash alike.

use crate::image_framing::{FULL_TURN, ImageCrop, ImageFraming};
use crate::{MAX_DRAWING_EMU, TextBoxStory};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// Shapes one drawing may hold; the reader stops there. (A dense diagram
/// has a few hundred.)
pub const MAX_SHAPES: usize = 10_000;

/// Characters of [`Drawing::file`], as many as a file system allows.
pub const MAX_FILE_NAME: usize = 255;

/// 100 % in the unit of gradient positions.
pub const FULL_SCALE: i64 = 100_000;

/// See the module docs.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct Drawing {
    /// The size [`Self::shapes`] are placed for.
    pub width_emu: i64,
    pub height_emu: i64,
    /// In paint order: a later shape covers an earlier one.
    pub shapes: Vec<Shape>,
    pub on_resize: OnResize,
    /// Issue #1099 — how the object is turned as a whole ([`Drawing::turn`]).
    #[serde(skip_serializing_if = "Turns::is_as_drawn")]
    pub turns: Turns,
    /// What the object is, when the reader does not understand it: layout
    /// draws a labelled box instead of [`Self::shapes`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<UnsupportedDrawing>,
    /// Issue #225 — the name of the file a picture is only linked to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// What a resize of the object does to its shapes: on the page what the
/// saved file will say.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OnResize {
    /// They are stretched with it.
    #[default]
    Stretch,
    /// The first shape is a drawing canvas: it alone takes the new size and
    /// the others stay as they are, as in Word.
    Canvas,
    /// They stay as they are: SmartArt, whose shapes stand in a part of
    /// their own that a save does not scale.
    Keep,
}

/// Issue #1099 — what says how a drawing is turned and mirrored as a whole.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Turns {
    /// The one shape it is; several of them are a group that stands upright.
    #[default]
    AsDrawn,
    /// The group itself, turned like this about its centre. The frames of its
    /// shapes have it in them already.
    Group(ImageFraming),
    /// Nothing: another program's drawing, which Word only resizes.
    Not,
}

impl Turns {
    fn is_as_drawn(&self) -> bool {
        *self == Turns::AsDrawn
    }
}

/// An object the editor keeps and saves but cannot draw.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedDrawing {
    Chart,
    SmartArt,
    Ink,
    WordArt,
    EmbeddedObject,
    Other,
    /// Issue #225 — a picture whose file is not in the document (Word's
    /// "Link to File"). Nothing is ever fetched for it.
    LinkedPicture,
}

impl UnsupportedDrawing {
    /// What the placeholder says.
    pub fn label(self) -> &'static str {
        match self {
            UnsupportedDrawing::Chart => "Chart",
            UnsupportedDrawing::SmartArt => "SmartArt",
            UnsupportedDrawing::Ink => "Ink drawing",
            UnsupportedDrawing::WordArt => "WordArt",
            UnsupportedDrawing::EmbeddedObject => "Embedded object",
            UnsupportedDrawing::Other => "Drawing",
            UnsupportedDrawing::LinkedPicture => "Linked picture",
        }
    }
}

/// One outline with its paint, and the text inside it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct Shape {
    pub frame: ShapeFrame,
    pub geometry: ShapeGeometry,
    pub fill: ShapeFill,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<ShapeLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Box<ShapeShadow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Box<ShapeText>>,
    /// What text in the shape is drawn in where neither its run nor a style
    /// names a colour (`<a:fontRef>` of the shape's style: white on a blue
    /// box).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_color: Option<[u8; 4]>,
    /// The object is a text box and this shape holds its story
    /// (`InlineKind::TextBox`), the one that can be typed into; it is set
    /// over the drawing and never stands in [`Self::text`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own_story: bool,
}

impl Shape {
    /// The shape stands in the whole of `drawing` and nowhere else.
    fn fills(&self, drawing: &Drawing) -> bool {
        let f = &self.frame;
        (f.x_emu, f.y_emu, f.width_emu, f.height_emu)
            == (0, 0, drawing.width_emu, drawing.height_emu)
    }

    /// Issue #1019 — the one colour text in the shape stands on. A gradient
    /// and a picture are none (not measured in Word).
    pub fn ground(&self) -> Option<[u8; 4]> {
        match self.fill {
            ShapeFill::Solid(color) => Some(color),
            _ => None,
        }
    }
}

/// Issue #942 — the shadow a shape or a picture throws on what lies behind it
/// (`<a:outerShdw>`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShapeShadow {
    /// Its transparency included.
    pub color: [u8; 4],
    /// How soft its edge is.
    pub blur_emu: i64,
    pub distance_emu: i64,
    /// Where it lies: clockwise from the right, in 60 000ths of a degree.
    pub direction: i64,
    /// Its width and height ([`FULL_SCALE`]: the shape's; below zero:
    /// mirrored) and how far it leans, in 60 000ths of a degree.
    pub scale: [i64; 2],
    pub skew: [i64; 2],
    /// The point of the shape's box that stays where it is, in shares of
    /// [`FULL_SCALE`] from its top-left corner.
    pub align: [i64; 2],
    /// Its direction turns with the shape.
    pub turns: bool,
}

/// Where a shape stands: a box, mirrored and then turned about its centre.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct ShapeFrame {
    /// Top-left corner of the box before it is mirrored or turned, in the
    /// drawing's space.
    pub x_emu: i64,
    pub y_emu: i64,
    pub width_emu: i64,
    pub height_emu: i64,
    /// Clockwise, 60 000ths of a degree, `0..`[`FULL_TURN`].
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl ShapeFrame {
    /// The turn and the mirroring in the terms of a picture's frame (#191),
    /// which owns the matrix.
    pub fn framing(&self) -> ImageFraming {
        ImageFraming {
            crop: ImageCrop::default(),
            rotation: self.rotation,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            washout: false,
        }
    }

    /// The box once the space of `size` it stands in was mirrored and then
    /// turned about its own centre like `by` (issue #1099: a group). A mirror
    /// turns the sense of a rotation round.
    pub fn carried(&self, by: &ImageFraming, size: (i64, i64)) -> ShapeFrame {
        let ((x, y), sense) = (self.centre_in(size), sense(by));
        let (x, y) = (
            if by.flip_h { -x } else { x },
            if by.flip_v { -y } else { y },
        );
        let (sin, cos) = by.sin_cos();
        let turn = i64::from(by.rotation) + sense * i64::from(self.rotation);
        self.put((x * cos - y * sin, x * sin + y * cos), size, turn, by)
    }

    /// The way back from [`Self::carried`].
    pub fn uncarried(&self, by: &ImageFraming, size: (i64, i64)) -> ShapeFrame {
        let ((x, y), sense) = (self.centre_in(size), sense(by));
        let (sin, cos) = by.sin_cos();
        let (x, y) = (x * cos + y * sin, y * cos - x * sin);
        let at = (
            if by.flip_h { -x } else { x },
            if by.flip_v { -y } else { y },
        );
        let turn = sense * (i64::from(self.rotation) - i64::from(by.rotation));
        self.put(at, size, turn, by)
    }

    /// Where the box's centre is, from that of a space of `size`.
    fn centre_in(&self, (width, height): (i64, i64)) -> (f64, f64) {
        (
            self.x_emu as f64 + (self.width_emu - width) as f64 / 2.0,
            self.y_emu as f64 + (self.height_emu - height) as f64 / 2.0,
        )
    }

    /// The box with its centre at `at` from that of a space of `size`, turned
    /// by `turn` and mirrored once more like `by`.
    fn put(
        &self,
        at: (f64, f64),
        (width, height): (i64, i64),
        turn: i64,
        by: &ImageFraming,
    ) -> ShapeFrame {
        ShapeFrame {
            x_emu: (at.0 - (self.width_emu - width) as f64 / 2.0).round() as i64,
            y_emu: (at.1 - (self.height_emu - height) as f64 / 2.0).round() as i64,
            rotation: ImageFraming::normalize_rotation(turn),
            flip_h: self.flip_h != by.flip_h,
            flip_v: self.flip_v != by.flip_v,
            ..*self
        }
    }

    /// `true` when the box is closer to lying on its side (45°..135° and
    /// 225°..315°): stretching what holds it along x then stretches the
    /// shape's own HEIGHT, as in Office.
    pub fn is_sideways(&self) -> bool {
        let half = self.rotation.rem_euclid(FULL_TURN / 2);
        (FULL_TURN / 8..FULL_TURN * 3 / 8).contains(&half)
    }

    /// The box after the space around it was stretched by `x` and `y` about
    /// the point 0, 0: the centre moves with the space, the box keeps its
    /// turn, so on its side it grows the other way round.
    pub fn stretched(&self, x: f64, y: f64) -> ShapeFrame {
        let (own_x, own_y) = if self.is_sideways() { (y, x) } else { (x, y) };
        let (w, h) = (self.width_emu as f64, self.height_emu as f64);
        let (cx, cy) = (self.x_emu as f64 + w / 2.0, self.y_emu as f64 + h / 2.0);
        let (w, h) = (w * own_x, h * own_y);
        ShapeFrame {
            x_emu: (cx * x - w / 2.0).round() as i64,
            y_emu: (cy * y - h / 2.0).round() as i64,
            width_emu: w.round() as i64,
            height_emu: h.round() as i64,
            ..*self
        }
    }
}

/// Which way round a turn goes under the mirrors of `by`.
fn sense(by: &ImageFraming) -> i64 {
    if by.flip_h == by.flip_v { 1 } else { -1 }
}

/// The outline of a shape.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShapeGeometry {
    /// `<a:prstGeom prst>` with the adjust values it names (`adj1` → 50 000).
    Preset {
        name: String,
        adjust: Vec<(String, i64)>,
    },
    /// `<a:custGeom>` or a VML `path`, in the line notation of
    /// `layout::shape_geometry` (the preset table is written in it too).
    Custom(String),
}

impl Default for ShapeGeometry {
    fn default() -> Self {
        ShapeGeometry::preset("rect")
    }
}

impl ShapeGeometry {
    pub fn preset(name: &str) -> Self {
        ShapeGeometry::Preset {
            name: name.to_string(),
            adjust: Vec::new(),
        }
    }

    /// `true` for the plain rectangle, which text boxes paint without paths.
    pub fn is_rect(&self) -> bool {
        matches!(self, ShapeGeometry::Preset { name, .. } if name == "rect")
    }
}

/// What a shape is filled with, or a line drawn with.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum ShapeFill {
    #[default]
    None,
    /// sRGB and alpha.
    Solid([u8; 4]),
    Gradient(Box<ShapeGradient>),
    /// `<a:blipFill>` or a `<pic:pic>` of a group: the picture stretched
    /// over the shape's box.
    Picture {
        /// Its key into [`crate::DocumentTree::media`].
        key: String,
        crop: ImageCrop,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShapeGradient {
    /// Position ([`FULL_SCALE`] = the end) and colour, ascending.
    pub stops: Vec<(i64, [u8; 4])>,
    pub run: GradientRun,
}

/// The way a gradient runs over the shape's box.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GradientRun {
    /// `<a:lin>`: clockwise from "left to right", 60 000ths of a degree;
    /// `scaled` turns the angle with the box's proportions.
    Linear { angle: i64, scaled: bool },
    /// `<a:path>`: outwards from a point of the box, given as shares of its
    /// width and height ([`FULL_SCALE`] = all of it).
    Radial { x: i64, y: i64 },
}

/// `<a:ln>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct ShapeLine {
    pub width_emu: i64,
    pub paint: ShapeFill,
    /// Lengths alternately drawn and left out, 1 000ths of the line's width;
    /// empty = an unbroken line.
    pub dash: Vec<i64>,
    pub cap: ShapeLineCap,
    pub join: ShapeLineJoin,
    /// `<a:headEnd>`: what stands at the START of the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<ArrowHead>,
    /// `<a:tailEnd>`: what stands at its end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tail: Option<ArrowHead>,
    #[serde(skip_serializing_if = "LineStripes::is_one")]
    pub stripes: LineStripes,
}

/// Issue #1338 — `<a:ln cmpd>`: how many lines share the width of one, from
/// the outside in.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineStripes {
    #[default]
    One,
    Double,
    ThickThin,
    ThinThick,
    Triple,
}

impl LineStripes {
    pub fn is_one(&self) -> bool {
        *self == LineStripes::One
    }

    /// `ST_CompoundLine`.
    pub fn from_token(token: &str) -> Self {
        match token {
            "dbl" => LineStripes::Double,
            "thickThin" => LineStripes::ThickThin,
            "thinThick" => LineStripes::ThinThick,
            "tri" => LineStripes::Triple,
            _ => LineStripes::One,
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            LineStripes::One => "sng",
            LineStripes::Double => "dbl",
            LineStripes::ThickThin => "thickThin",
            LineStripes::ThinThick => "thinThick",
            LineStripes::Triple => "tri",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShapeLineCap {
    #[default]
    Flat,
    Round,
    Square,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShapeLineJoin {
    #[default]
    Round,
    Bevel,
    Miter,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArrowHead {
    pub kind: ArrowKind,
    pub width: ArrowSize,
    pub length: ArrowSize,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrowKind {
    Triangle,
    Stealth,
    Diamond,
    Oval,
    /// Two strokes, not filled.
    Arrow,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArrowSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// The text of a shape that is painted as a part of its drawing: a member of
/// a group, a box of SmartArt. (A shape of its own with text is an
/// [`crate::InlineKind::TextBox`], which can be edited.)
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ShapeText {
    /// The text with its insets and place; its `fill` and `outline` are
    /// unused.
    pub story: TextBoxStory,
    /// The box the text stands in, when it is not the shape's own text
    /// rectangle (SmartArt's `<dsp:txXfrm>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<ShapeFrame>,
    /// How the lines run inside that box: 0, or a quarter turn either way
    /// (`<a:bodyPr vert="vert">` / `"vert270"`), 60 000ths of a degree.
    pub turn: i32,
}

impl std::hash::Hash for ShapeText {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let ShapeText { story, frame, turn } = self;
        story.content_hash().hash(state);
        frame.hash(state);
        turn.hash(state);
    }
}

impl Drawing {
    /// A drawing the reader does not understand, `width` x `height` EMU.
    pub fn unsupported(what: UnsupportedDrawing, width_emu: i64, height_emu: i64) -> Self {
        Drawing {
            width_emu,
            height_emu,
            unsupported: Some(what),
            ..Drawing::default()
        }
    }

    /// The one shape the drawing consists of, when it is no group.
    pub fn lone_shape(&self) -> Option<&Shape> {
        match (self.turns, self.shapes.as_slice()) {
            (Turns::Group(_), _) => None,
            (_, [only]) => only.fills(self).then_some(only),
            _ => None,
        }
    }

    /// The drawing as a group that says `turn` of itself; the frames of its
    /// shapes have that turn in them.
    pub fn into_group(mut self, turn: ImageFraming) -> Self {
        self.turns = Turns::AsDrawn;
        if !turn.is_upright() || self.lone_shape().is_some() {
            self.turns = Turns::Group(turn_alone(turn));
        }
        self
    }

    /// Issue #1099 — how the object is turned and mirrored as a whole, in the
    /// terms of a picture's frame; `None` when it cannot be: a drawing canvas,
    /// SmartArt, what is not understood.
    pub fn turn(&self) -> Option<ImageFraming> {
        if self.on_resize != OnResize::Stretch || self.shapes.is_empty() {
            return None;
        }
        match self.turns {
            Turns::Not => None,
            Turns::Group(turn) => Some(turn),
            Turns::AsDrawn => {
                let only = self.lone_shape().map(|s| s.frame.framing());
                Some(only.unwrap_or_default())
            }
        }
    }

    /// Turns and mirrors the object like `to` (a crop means nothing here);
    /// answers whether that changed it.
    pub fn set_turn(&mut self, to: ImageFraming) -> bool {
        let to = turn_alone(to);
        let Some(was) = self.turn().filter(|was| *was != to) else {
            return false;
        };
        if self.lone_shape().is_some() {
            for s in &mut self.shapes {
                let f = &mut s.frame;
                (f.rotation, f.flip_h, f.flip_v) = (to.rotation, to.flip_h, to.flip_v);
            }
            return true;
        }
        let size = (self.width_emu, self.height_emu);
        let moved = |f: ShapeFrame| f.uncarried(&was, size).carried(&to, size);
        for s in &mut self.shapes {
            s.frame = moved(s.frame);
            if let Some(t) = s.text.as_mut() {
                t.frame = t.frame.map(moved);
            }
        }
        *self = std::mem::take(self).into_group(to);
        true
    }

    /// What the frame says that stands for an object the page does not draw.
    pub fn label(&self) -> Option<String> {
        let what = self.unsupported?.label();
        Some(match &self.file {
            Some(file) => format!("{what}: {file}"),
            None => what.into(),
        })
    }

    /// Every media key the drawing paints from.
    pub fn media_keys(&self) -> impl Iterator<Item = &str> {
        self.shapes.iter().flat_map(Shape::media_keys)
    }

    /// The stories of the shapes that carry text.
    pub fn stories(&self) -> impl Iterator<Item = &TextBoxStory> {
        self.shapes
            .iter()
            .filter_map(|s| s.text.as_deref())
            .map(|t| &t.story)
    }

    pub fn stories_mut(&mut self) -> impl Iterator<Item = &mut TextBoxStory> {
        self.shapes
            .iter_mut()
            .filter_map(|s| s.text.as_deref_mut())
            .map(|t| &mut t.story)
    }

    /// What is wrong with the first measure outside the bounds the reader
    /// keeps to (22 in for every length and offset, #459), or `None`.
    pub fn first_beyond_bound(&self) -> Option<String> {
        let mut probe = self.clone();
        (probe.repair_bounds() > 0).then(|| "drawing measure outside the bound".to_string())
    }

    /// Bring every measure into the reader's bounds (a restored snapshot is
    /// a door of its own, #503) and say how many were outside. Exhaustive:
    /// a new field does not compile until it is classified here.
    pub fn repair_bounds(&mut self) -> u32 {
        let Drawing {
            width_emu,
            height_emu,
            shapes,
            on_resize: _,
            turns,
            unsupported: _,
            file,
        } = self;
        let mut n =
            into_bound(width_emu, 0, MAX_DRAWING_EMU) + into_bound(height_emu, 0, MAX_DRAWING_EMU);
        if let Turns::Group(turn) = turns {
            let kept = turn_alone(*turn);
            n += u32::from(kept != *turn);
            *turn = kept;
        }
        if let Some(name) = file
            && let Some((end, _)) = name.char_indices().nth(MAX_FILE_NAME)
        {
            name.truncate(end);
            n += 1;
        }
        if shapes.len() > MAX_SHAPES {
            shapes.truncate(MAX_SHAPES);
            n += 1;
        }
        n + shapes.iter_mut().map(Shape::repair_bounds).sum::<u32>()
    }
}

impl Shape {
    /// [`Drawing::repair_bounds`] for one shape, also the look of a picture
    /// ([`crate::InlineObject::look`]).
    pub fn repair_bounds(&mut self) -> u32 {
        let Shape {
            frame,
            geometry: _,
            fill,
            line,
            shadow,
            text,
            text_color: _,
            own_story: _,
        } = self;
        let mut n = repair_frame(frame) + repair_fill(fill);
        if let Some(shadow) = shadow {
            n += repair_shadow(shadow);
        }
        if let Some(ShapeLine {
            width_emu,
            paint,
            dash,
            cap: _,
            join: _,
            head: _,
            tail: _,
            stripes: _,
        }) = line
        {
            n += into_bound(width_emu, 0, MAX_DRAWING_EMU) + repair_fill(paint);
            for d in dash {
                n += into_bound(d, 0, MAX_DASH);
            }
        }
        if let Some(t) = text {
            /* Its story's measures are the block walk's (`bounds_repair`). */
            let ShapeText {
                story: _,
                frame,
                turn,
            } = t.as_mut();
            n += frame.as_mut().map_or(0, repair_frame);
            n += repair_turn(turn);
        }
        n
    }

    /// The media keys it paints from.
    pub fn media_keys(&self) -> impl Iterator<Item = &str> {
        let line = self.line.as_ref().map(|l| &l.paint);
        [Some(&self.fill), line]
            .into_iter()
            .flatten()
            .filter_map(|f| match f {
                ShapeFill::Picture { key, .. } => Some(key.as_str()),
                _ => None,
            })
    }
}

/// The longest dash or gap, in line widths x 1 000.
const MAX_DASH: i64 = 1_000_000;

/// Ten times as large and nearly flat: what a shadow leans and grows to at most.
const MAX_SHADOW_SCALE: i64 = 10 * FULL_SCALE;
const MAX_SHADOW_SKEW: i64 = 85 * 60_000;

fn repair_shadow(s: &mut ShapeShadow) -> u32 {
    let ShapeShadow {
        color: _,
        blur_emu,
        distance_emu,
        direction,
        scale,
        skew,
        align,
        turns: _,
    } = s;
    let mut n = into_bound(blur_emu, 0, MAX_DRAWING_EMU)
        + into_bound(distance_emu, 0, MAX_DRAWING_EMU)
        + into_bound(direction, -i64::from(FULL_TURN), i64::from(FULL_TURN));
    for v in scale {
        n += into_bound(v, -MAX_SHADOW_SCALE, MAX_SHADOW_SCALE);
    }
    for v in skew {
        n += into_bound(v, -MAX_SHADOW_SKEW, MAX_SHADOW_SKEW);
    }
    for v in align {
        n += into_bound(v, 0, FULL_SCALE);
    }
    n
}

fn repair_frame(f: &mut ShapeFrame) -> u32 {
    let ShapeFrame {
        x_emu,
        y_emu,
        width_emu,
        height_emu,
        rotation,
        flip_h: _,
        flip_v: _,
    } = f;
    into_bound(x_emu, -MAX_DRAWING_EMU, MAX_DRAWING_EMU)
        + into_bound(y_emu, -MAX_DRAWING_EMU, MAX_DRAWING_EMU)
        + into_bound(width_emu, 0, MAX_DRAWING_EMU)
        + into_bound(height_emu, 0, MAX_DRAWING_EMU)
        + repair_turn(rotation)
}

/// The turn, within one full turn, and the mirrors of `framing`.
fn turn_alone(framing: ImageFraming) -> ImageFraming {
    ImageFraming {
        rotation: ImageFraming::normalize_rotation(i64::from(framing.rotation)),
        flip_h: framing.flip_h,
        flip_v: framing.flip_v,
        ..ImageFraming::default()
    }
}

fn repair_turn(turn: &mut i32) -> u32 {
    let kept = ImageFraming::normalize_rotation(i64::from(*turn));
    let changed = kept != *turn;
    *turn = kept;
    u32::from(changed)
}

fn repair_fill(fill: &mut ShapeFill) -> u32 {
    match fill {
        ShapeFill::None | ShapeFill::Solid(_) | ShapeFill::Gradient(_) => 0,
        ShapeFill::Picture { key: _, crop } => {
            let mut framing = ImageFraming {
                crop: *crop,
                ..Default::default()
            };
            let n = framing.repair();
            *crop = framing.crop;
            n
        }
    }
}

fn into_bound(v: &mut i64, lo: i64, hi: i64) -> u32 {
    let kept = (*v).clamp(lo, hi);
    let changed = kept != *v;
    *v = kept;
    u32::from(changed)
}

/// `Option<Arc<Drawing>>` in the snapshot encoding: the drawing itself.
pub mod arc_option {
    use super::*;

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<Arc<T>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_deref().serialize(serializer)
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Arc<T>>, D::Error> {
        Ok(Option::<T>::deserialize(deserializer)?.map(Arc::new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_lies_on_its_side_between_45_and_135_degrees() {
        let at = |degrees: i32| {
            ShapeFrame {
                rotation: degrees * 60_000,
                ..Default::default()
            }
            .is_sideways()
        };
        for degrees in [45, 90, 134, 225, 270, 314] {
            assert!(at(degrees), "{degrees}");
        }
        for degrees in [0, 44, 135, 180, 224, 315, 359] {
            assert!(!at(degrees), "{degrees}");
        }
    }

    /// Stretching the space along x widens an upright box and lengthens one
    /// that lies on its side.
    #[test]
    fn a_stretched_space_grows_a_box_along_the_side_that_faces_it() {
        let frame = |degrees: i32| ShapeFrame {
            x_emu: 100,
            y_emu: 100,
            width_emu: 200,
            height_emu: 100,
            rotation: degrees * 60_000,
            ..Default::default()
        };
        let box_of = |f: ShapeFrame| (f.x_emu, f.y_emu, f.width_emu, f.height_emu);
        assert_eq!(box_of(frame(10).stretched(2.0, 1.0)), (200, 100, 400, 100));
        /* Its centre goes from 200 to 400; it is 100 wide on the page. */
        assert_eq!(box_of(frame(90).stretched(2.0, 1.0)), (300, 50, 200, 200));
    }

    fn like(degrees: i32, flip_h: bool, flip_v: bool) -> ImageFraming {
        ImageFraming {
            rotation: degrees * 60_000,
            flip_h,
            flip_v,
            ..ImageFraming::default()
        }
    }

    /// Issue #1099 - a member at the right end of a group: turned with it by a
    /// quarter it stands at the bottom, mirrored it is at the left end and its
    /// own turn goes the other way round; and every way back is exact.
    #[test]
    fn a_group_carries_its_members() {
        let member = ShapeFrame {
            x_emu: 800,
            y_emu: 200,
            width_emu: 200,
            height_emu: 100,
            rotation: 10 * 60_000,
            ..Default::default()
        };
        let size = (1_000, 500);
        /* Its centre is 400 right of the group's. */
        let quarter = member.carried(&like(90, false, false), size);
        assert_eq!((quarter.x_emu, quarter.y_emu), (400, 600));
        assert_eq!(quarter.rotation, 100 * 60_000);
        let mirrored = member.carried(&like(0, true, false), size);
        assert_eq!((mirrored.x_emu, mirrored.y_emu), (0, 200));
        assert_eq!((mirrored.rotation, mirrored.flip_h), (350 * 60_000, true));
        for (degrees, h, v) in [(90, false, false), (33, true, false), (200, true, true)] {
            let by = like(degrees, h, v);
            assert_eq!(member.carried(&by, size).uncarried(&by, size), member);
        }
    }

    /// Who says how a drawing is turned: its one shape, else the group; a
    /// canvas, SmartArt and what is not understood cannot be turned.
    #[test]
    fn a_drawing_knows_what_is_turned() {
        let shape = |x_emu| Shape {
            frame: ShapeFrame {
                x_emu,
                width_emu: 100,
                height_emu: 50,
                ..Default::default()
            },
            ..Default::default()
        };
        let of = |shapes: Vec<Shape>, width_emu| Drawing {
            width_emu,
            height_emu: 50,
            shapes,
            ..Default::default()
        };
        let to = like(90, true, false);
        let mut one = of(vec![shape(0)], 100);
        assert!(one.set_turn(to) && !one.set_turn(to));
        assert_eq!((one.turn(), one.turns), (Some(to), Turns::AsDrawn));
        assert_eq!(one.shapes[0].frame.framing(), to);

        let two = of(vec![shape(0), shape(300)], 400);
        let mut turned = two.clone();
        assert_eq!(turned.turn(), Some(ImageFraming::default()));
        assert!(turned.set_turn(to) && !turned.set_turn(to));
        assert_eq!((turned.turn(), turned.turns), (Some(to), Turns::Group(to)));
        assert!(turned.set_turn(ImageFraming::default()));
        assert_eq!(turned, two);

        /* A group of one is no shape: its own turn is not its member's. */
        let mut group = of(vec![one.shapes[0].clone()], 100).into_group(like(0, false, false));
        assert_eq!(group.turn(), Some(ImageFraming::default()));
        assert!(group.set_turn(like(10, false, false)));
        assert_eq!(group.shapes[0].frame.rotation, 100 * 60_000);

        for still in [
            Drawing {
                on_resize: OnResize::Canvas,
                ..two.clone()
            },
            Drawing {
                on_resize: OnResize::Keep,
                ..two.clone()
            },
            Drawing {
                turns: Turns::Not,
                ..two.clone()
            },
            Drawing::unsupported(UnsupportedDrawing::Chart, 5, 5),
        ] {
            let mut d = still.clone();
            assert!(d.turn().is_none() && !d.set_turn(to));
            assert_eq!(d, still);
        }
    }

    #[test]
    fn a_hostile_drawing_is_brought_into_the_bounds() {
        let shape = Shape {
            frame: ShapeFrame {
                x_emu: i64::MIN,
                width_emu: -5,
                rotation: FULL_TURN,
                ..Default::default()
            },
            line: Some(ShapeLine {
                width_emu: i64::MAX,
                dash: vec![1_000, -1],
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut d = Drawing {
            width_emu: i64::MAX,
            height_emu: 5,
            shapes: vec![shape; MAX_SHAPES + 1],
            turns: Turns::Group(like(400, false, false)),
            ..Default::default()
        };
        assert!(d.first_beyond_bound().is_some());
        assert_eq!(d.repair_bounds(), 3 + 5 * MAX_SHAPES as u32);
        assert_eq!(d.turns, Turns::Group(like(40, false, false)));
        assert_eq!(d.first_beyond_bound(), None);
        assert_eq!(d.repair_bounds(), 0);
        assert_eq!(d.shapes[0].frame.x_emu, -MAX_DRAWING_EMU);
        assert_eq!(d.width_emu, MAX_DRAWING_EMU);
    }

    #[test]
    fn a_drawing_survives_the_snapshot_encoding() {
        let d = Drawing {
            width_emu: 100,
            height_emu: 50,
            shapes: vec![Shape {
                geometry: ShapeGeometry::Custom("p\nM 0 0\nL 1 1\n".into()),
                fill: ShapeFill::Gradient(Box::new(ShapeGradient {
                    stops: vec![(0, [1, 2, 3, 4]), (FULL_SCALE, [5, 6, 7, 8])],
                    run: GradientRun::Linear {
                        angle: 5_400_000,
                        scaled: false,
                    },
                })),
                line: Some(ShapeLine {
                    width_emu: 12_700,
                    paint: ShapeFill::Solid([0, 0, 0, 255]),
                    tail: Some(ArrowHead {
                        kind: ArrowKind::Triangle,
                        width: ArrowSize::Medium,
                        length: ArrowSize::Large,
                    }),
                    ..Default::default()
                }),
                text: Some(Box::default()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = rmp_serde::to_vec_named(&d).expect("encode");
        assert_eq!(rmp_serde::from_slice::<Drawing>(&bytes).expect("decode"), d);
        assert_eq!(d.stories().count(), 1);
    }
}
