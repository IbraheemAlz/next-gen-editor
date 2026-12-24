//! Drawn shapes (issue #581, [MS-ODRAW] 2.3): a shape of the drawing layer, or
//! a group of them with the text in each, as the engine's [`Drawing`]. How a
//! shape looks is said by numbers here where a `.docx` says it in words;
//! what follows from them (a gradient, a dash, an outline computed from
//! formulas) is `format_docx::shapes`'.

use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, MAX_SHAPES, Shape, ShapeFill, ShapeFrame,
    ShapeGeometry, ShapeLine, ShapeLineCap, ShapeLineJoin, ShapeText,
};
use engine::watermark::{MAX_WATERMARK_CHARS, TEXT_WATERMARK_NAME, Watermark};
use engine::{
    Block, ImageCrop, ImageFraming, InlineKind, MAX_DRAWING_EMU, Paragraph, SpanStyle, StyleRun,
    TextBoxStory,
};
use format_docx::shapes::{
    MAX_FORMULAS, PathSource, Space, capped, gradient_along, gradient_around, is_plain_box,
    preset_by_number, preset_dash,
};

use crate::art::{Floating, framing, own_box, text_box};
use crate::error::DocError;
use crate::le::u16_at;
use crate::officeart::{Node, Props, elements, points};
use crate::reader::{Part, Walk};
use crate::report::LegacyContent;

/// The property ids ([MS-ODRAW] 2.3) read here.
mod prop {
    /// How the lines of the text run.
    pub(super) const TEXT_FLOW: u16 = 0x0088;
    pub(super) const WORDS: u16 = 0x00C0;
    pub(super) const WORDS_FONT: u16 = 0x00C5;
    /// Bit 4: italic; 5: bold.
    pub(super) const WORDS_LOOK: u16 = 0x00FF;
    pub(super) const PICTURE: u16 = 0x0104;
    /// Left, top, right, bottom of the outline's own space.
    pub(super) const SPACE: [u16; 4] = [0x0140, 0x0141, 0x0142, 0x0143];
    pub(super) const PATH_KIND: u16 = 0x0144;
    pub(super) const VERTICES: u16 = 0x0145;
    pub(super) const SEGMENTS: u16 = 0x0146;
    pub(super) const ADJUST: u16 = 0x0147;
    pub(super) const FORMULAS: u16 = 0x0156;
    pub(super) const FILL_KIND: u16 = 0x0180;
    pub(super) const FILL_COLOR: u16 = 0x0181;
    pub(super) const FILL_OPACITY: u16 = 0x0182;
    pub(super) const BACK_COLOR: u16 = 0x0183;
    pub(super) const BACK_OPACITY: u16 = 0x0184;
    pub(super) const FILL_PICTURE: u16 = 0x0186;
    pub(super) const FILL_ANGLE: u16 = 0x018B;
    pub(super) const FILL_FOCUS: u16 = 0x018C;
    pub(super) const FILL_TO: [u16; 2] = [0x018D, 0x018E];
    /// Bit 4: there is a fill.
    pub(super) const FILL: u16 = 0x01BF;
    pub(super) const LINE_COLOR: u16 = 0x01C0;
    pub(super) const LINE_OPACITY: u16 = 0x01C1;
    pub(super) const LINE_WIDTH: u16 = 0x01CB;
    pub(super) const DASHING: u16 = 0x01CE;
    /// Kind, then the width and the length of each end: the start's.
    pub(super) const START: [u16; 3] = [0x01D0, 0x01D2, 0x01D3];
    pub(super) const END: [u16; 3] = [0x01D1, 0x01D4, 0x01D5];
    pub(super) const JOIN: u16 = 0x01D6;
    pub(super) const CAP: u16 = 0x01D7;
    /// Bit 3: there is a line.
    pub(super) const LINE: u16 = 0x01FF;
    pub(super) const NAME: u16 = 0x0380;
    /// Bit 1: nobody sees it.
    pub(super) const HIDDEN: u16 = 0x03BF;
}

/// The frame of a picture among the shape kinds (2.4.24 `MSOSPT`).
const PICTURE_FRAME: u16 = 75;
/// The unit most of a shape's own measures are in: so many to a side.
const SIDE: i64 = 21_600;
const FULL: i64 = 100_000;

const WHITE: [u8; 4] = [255; 4];
pub(crate) const BLACK: [u8; 4] = [0, 0, 0, 255];

impl<'a> Walk<'a> {
    /// The object `found` becomes in a story of `part`, with what is painted
    /// for it unless that follows from the object: a picture; a text box, also
    /// a group with one text, which can be typed into; anything else as a
    /// drawing without a picture, as the `.docx` reader has it. `None` when
    /// there is nothing in it that can be shown.
    pub(crate) fn drawn_object(
        &mut self,
        found: &Floating<'_, 'a>,
        part: Part,
    ) -> Result<Option<(InlineKind, Option<Drawing>)>, DocError> {
        let node = found.shape;
        let size @ (width_emu, height_emu) = found.size;
        let picture = |rel_id, framing| InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key: None,
            framing,
        };
        if let Some(blip) = found.picture {
            let key = self.media_key(&blip)?;
            return Ok(key.map(|key| (picture(key, framing(node)), None)));
        }
        if let Some(art) = word_art(node, size) {
            self.budget.copied(node.props.data(prop::WORDS).len())?;
            return Ok(Some((InlineKind::Watermark(Box::new(art)), None)));
        }
        /* A text that runs up or down is painted: a text box to type into
        has level lines only. */
        let own_text = !node.is_group && text_turn(node) == 0;
        let own_text = found.text.clone().filter(|_| own_text);
        /* Each text is shown once. */
        if let Some(cps) = own_text.filter(|cps| self.boxes.insert(cps.start)) {
            let story = Box::new(text_box(node, self.box_blocks(cps)?));
            let drawing = self.drawing(node, size, part, true)?;
            let drawing = drawing.filter(|d| !is_plain_box(d, &story));
            let kind = InlineKind::TextBox {
                width_emu,
                height_emu,
                story,
            };
            return Ok(Some((kind, drawing)));
        }
        let Some(mut drawing) = self.drawing(node, size, part, false)? else {
            return Ok(None);
        };
        let mut texts = drawing.shapes.iter_mut().filter(|s| s.text.is_some());
        let only = texts.next().filter(|_| texts.next().is_none());
        if let Some(shape) = only
            && let Some(text) = shape.text.take_if(|t| t.turn == 0)
        {
            shape.own_story = true;
            let mut story = Box::new(text.story);
            if let ShapeFill::Solid(color) = shape.fill {
                story.fill = Some(color);
            }
            let kind = InlineKind::TextBox {
                width_emu,
                height_emu,
                story,
            };
            return Ok(Some((kind, Some(drawing))));
        }
        let nothing = picture(String::new(), ImageFraming::default());
        Ok(Some((nothing, Some(drawing))))
    }

    /// `node` as large as `size`, with every shape, picture and text in it.
    /// `None` when there is nothing in it that can be drawn. `own_text`: the
    /// text of the shape is the object's ([`InlineKind::TextBox`]).
    fn drawing(
        &mut self,
        node: &Node<'a>,
        (width_emu, height_emu): (i64, i64),
        part: Part,
        own_text: bool,
    ) -> Result<Option<Drawing>, DocError> {
        let frame = ShapeFrame {
            width_emu,
            height_emu,
            ..turned(node)
        };
        let mut shapes = Vec::new();
        if node.is_group {
            self.members(node, frame, part, &mut shapes)?;
        } else {
            let shape = self.drawn(node, frame, part, own_text)?;
            shapes.extend(shape);
        }
        if shapes.is_empty() {
            return Ok(None);
        }
        let mut drawing = Drawing {
            width_emu,
            height_emu,
            shapes,
            ..Drawing::default()
        };
        if node.is_group {
            drawing = drawing.into_group(framing(node));
        }
        drawing.repair_bounds();
        Ok(Some(drawing))
    }

    /// The shapes in the group `node`, which stands at `frame`.
    fn members(
        &mut self,
        node: &Node<'a>,
        frame: ShapeFrame,
        part: Part,
        out: &mut Vec<Shape>,
    ) -> Result<(), DocError> {
        let [left, top, right, bottom] = node.space.map(i64::from);
        let space = Space {
            frame,
            origin: (left, top),
            extent: (right - left, bottom - top),
        };
        self.report.add(LegacyContent::Pictures, node.left_out);
        for member in &node.members {
            let turned = turned(member);
            let [left, top, right, bottom] = own_box(member.place, turned.rotation);
            let frame = space.place(ShapeFrame {
                x_emu: left.min(right),
                y_emu: top.min(bottom),
                width_emu: (right - left).abs(),
                height_emu: (bottom - top).abs(),
                ..turned
            });
            if member.is_group {
                self.members(member, frame, part, out)?;
                continue;
            }
            let shape = match out.len() < MAX_SHAPES {
                true => self.drawn(member, frame, part, false)?,
                false => None,
            };
            match shape {
                Some(shape) => out.push(shape),
                None => self.report.add(LegacyContent::Pictures, 1),
            }
        }
        Ok(())
    }

    /// The one shape `node` at `frame`; `None` when nothing says how it looks,
    /// or that nobody is to see it.
    fn drawn(
        &mut self,
        node: &Node<'a>,
        frame: ShapeFrame,
        part: Part,
        own_story: bool,
    ) -> Result<Option<Shape>, DocError> {
        self.budget.object()?;
        let props = &node.props;
        if props.flag(prop::HIDDEN, 1) == Some(true) {
            return Ok(None);
        }
        let text = match self.src.art.text(part, node.id) {
            _ if own_story => None,
            Some(cps) if self.boxes.insert(cps.start) => Some(self.box_blocks(cps)?),
            _ => None,
        };
        let turn = text_turn(node);
        let text = text.filter(|body| has_words(body)).map(|body| {
            let mut story = text_box(node, body);
            (story.fill, story.outline) = (None, None);
            Box::new(ShapeText {
                story,
                frame: None,
                turn,
            })
        });
        if let Some(words) = words(node) {
            self.budget.copied(props.data(prop::WORDS).len())?;
            let text = text.unwrap_or_else(|| Box::new(as_text(&words, node, frame.height_emu)));
            return Ok(Some(Shape {
                frame,
                text: Some(text),
                ..Shape::default()
            }));
        }
        let fill = self.fill(node)?;
        if !matches!(fill, ShapeFill::Picture { .. }) {
            /* The frame of a picture the file does not hold. */
            if node.form == PICTURE_FRAME && text.is_none() && !own_story {
                return Ok(None);
            }
            let missing = props.get(prop::PICTURE).is_some();
            self.report.add(LegacyContent::Pictures, u32::from(missing));
        }
        let geometry = match node.form {
            PICTURE_FRAME => ShapeGeometry::default(),
            _ => {
                let taken = [prop::VERTICES, prop::SEGMENTS, prop::FORMULAS];
                self.budget
                    .copied(taken.iter().map(|&id| props.data(id).len()).sum())?;
                match geometry(node, (frame.width_emu, frame.height_emu)) {
                    Some(geometry) => geometry,
                    None if text.is_none() && !own_story => return Ok(None),
                    /* What is written in it stands in a plain box. */
                    None => {
                        self.report.add(LegacyContent::Pictures, 1);
                        ShapeGeometry::default()
                    }
                }
            }
        };
        Ok(Some(Shape {
            frame,
            geometry,
            fill,
            line: line(node),
            text,
            shadow: None,
            text_color: None,
            own_story,
        }))
    }

    /// What `node` is filled with; a member of a group that is a picture is
    /// filled with it.
    fn fill(&mut self, node: &Node<'a>) -> Result<ShapeFill, DocError> {
        let props = &node.props;
        let mut picture = |number: Option<i32>, crop| -> Result<Option<ShapeFill>, DocError> {
            let Some(blip) = self.src.art.stored(number) else {
                return Ok(None);
            };
            let key = self.media_key(&blip)?;
            Ok(key.map(|key| ShapeFill::Picture { key, crop }))
        };
        if let Some(own) = props.get(prop::PICTURE) {
            let fill = picture(Some(own), framing(node).crop)?;
            return Ok(fill.unwrap_or(ShapeFill::None));
        }
        let seen_through = props.get(prop::FILL_OPACITY) == Some(0);
        if seen_through || !props.flag(prop::FILL, 4).unwrap_or(is_filled(node.form)) {
            return Ok(ShapeFill::None);
        }
        let first = seen(props, prop::FILL_COLOR, prop::FILL_OPACITY, WHITE);
        let second = seen(props, prop::BACK_COLOR, prop::BACK_OPACITY, WHITE);
        let number = |id: u16| props.get(id).unwrap_or(0);
        let part = |id: u16| f64::from(number(id)) / 65_536.0;
        Ok(match number(prop::FILL_KIND) {
            /* A picture, once or again and again. */
            2 | 3 => picture(props.get(prop::FILL_PICTURE), ImageCrop::default())?
                .unwrap_or(ShapeFill::Solid(first)),
            /* A pattern of two colors: what it looks like from afar. */
            1 => ShapeFill::Solid(std::array::from_fn(|i| {
                ((u16::from(first[i]) + u16::from(second[i])) / 2) as u8
            })),
            4 | 7 => {
                let angle = part(prop::FILL_ANGLE).round() as i64;
                let focus = i64::from(number(prop::FILL_FOCUS));
                ShapeFill::Gradient(Box::new(gradient_along(first, second, angle, focus)))
            }
            5 | 6 | 8 => {
                let [x, y] = prop::FILL_TO.map(|id| part(id).clamp(0.0, 1.0));
                ShapeFill::Gradient(Box::new(gradient_around(first, second, x, y)))
            }
            _ => ShapeFill::Solid(first),
        })
    }
}

/// The turn and the mirrors of `node`.
fn turned(node: &Node<'_>) -> ShapeFrame {
    let framing = framing(node);
    ShapeFrame {
        rotation: framing.rotation,
        flip_h: framing.flip_h,
        flip_v: framing.flip_v,
        ..ShapeFrame::default()
    }
}

/// The quarter turn of the lines of its text.
fn text_turn(node: &Node<'_>) -> i32 {
    match node.props.get(prop::TEXT_FLOW) {
        Some(1 | 3) => 5_400_000,
        Some(2) => 16_200_000,
        _ => 0,
    }
}

fn has_words(body: &[Block]) -> bool {
    body.iter().any(|b| match b {
        Block::Paragraph(p) => !p.text.is_empty(),
        Block::Table(_) => true,
    })
}

/// A shape of this kind that says nothing has a fill: no line has one, and no
/// arc, bracket or brace.
pub(crate) fn is_filled(form: u16) -> bool {
    !matches!(form, 19 | 20 | 32..=40 | PICTURE_FRAME | 85..=88 | 185 | 186)
}

/// Whether a shape of `form` has a line when it does not say so.
pub(crate) fn is_lined(form: u16) -> bool {
    form != PICTURE_FRAME
}

/// The color of property `id` (2.2.2 `OfficeArtCOLORREF`): red, green, blue,
/// and what kind of number it is.
pub(crate) fn color(props: &Props<'_>, id: u16, usual: [u8; 4]) -> [u8; 4] {
    let Some(value) = props.get(id) else {
        return usual;
    };
    match value.to_le_bytes() {
        [r, g, b, 0..=7] => [r, g, b, 255],
        /* A color made from one of the shape's: darker or lighter, the last
        byte of the color says how much of it stays. */
        [base, how, share, 0x10..=0xFF] if base >= 0xF0 && matches!(how & 0x0F, 1 | 2) => {
            let of = match base {
                0xF2 | 0xF6 => prop::LINE_COLOR,
                0xF5 => prop::BACK_COLOR,
                _ => prop::FILL_COLOR,
            };
            let base = match props.get(of).map(i32::to_le_bytes) {
                Some([r, g, b, 0..=7]) => [r, g, b],
                _ => [255; 3],
            };
            let towards = if how & 0x0F == 1 { 0 } else { 255 };
            let mix = |v: u8| {
                let v = towards + (i32::from(v) - towards) * i32::from(share) / 255;
                v.clamp(0, 255) as u8
            };
            [mix(base[0]), mix(base[1]), mix(base[2]), 255]
        }
        /* The system's: the ground of a window and the text on it. */
        [5, _, _, 0x10..=0xFF] => WHITE,
        [8, _, _, 0x10..=0xFF] => BLACK,
        _ => usual,
    }
}

/// [`color`] with its opacity.
pub(crate) fn seen(props: &Props<'_>, id: u16, opacity: u16, usual: [u8; 4]) -> [u8; 4] {
    let [r, g, b, a] = color(props, id, usual);
    let share = props.get(opacity).unwrap_or(65_536).clamp(0, 65_536);
    [r, g, b, (i64::from(a) * i64::from(share) / 65_536) as u8]
}

/// The line around a shape, or the one it is.
pub(crate) fn line(node: &Node<'_>) -> Option<ShapeLine> {
    let props = &node.props;
    if !props.flag(prop::LINE, 3).unwrap_or(is_lined(node.form)) {
        return None;
    }
    let cap = match props.get(prop::CAP) {
        Some(0) => ShapeLineCap::Round,
        Some(1) => ShapeLineCap::Square,
        _ => ShapeLineCap::Flat,
    };
    let dash = match props.get(prop::DASHING).unwrap_or(0) {
        1 => "sysDash",
        2 => "sysDot",
        3 => "sysDashDot",
        4 => "sysDashDotDot",
        5 => "dot",
        6 => "dash",
        7 => "lgDash",
        8 => "dashDot",
        9 => "lgDashDot",
        10 => "lgDashDotDot",
        _ => "solid",
    };
    let end = |[kind, width, length]: [u16; 3]| {
        let size = |id: u16| match props.get(id) {
            Some(0) => ArrowSize::Small,
            Some(2) => ArrowSize::Large,
            _ => ArrowSize::Medium,
        };
        Some(ArrowHead {
            kind: match props.get(kind)? {
                1 => ArrowKind::Triangle,
                2 => ArrowKind::Stealth,
                3 => ArrowKind::Diamond,
                4 => ArrowKind::Oval,
                5 => ArrowKind::Arrow,
                _ => return None,
            },
            width: size(width),
            length: size(length),
        })
    };
    let width = i64::from(props.get(prop::LINE_WIDTH).unwrap_or(9_525));
    Some(ShapeLine {
        width_emu: width.clamp(0, MAX_DRAWING_EMU),
        paint: ShapeFill::Solid(seen(props, prop::LINE_COLOR, prop::LINE_OPACITY, BLACK)),
        dash: capped(preset_dash(dash).unwrap_or_default(), cap),
        cap,
        join: match props.get(prop::JOIN) {
            Some(0) => ShapeLineJoin::Bevel,
            Some(1) => ShapeLineJoin::Miter,
            _ => ShapeLineJoin::Round,
        },
        head: end(prop::START),
        tail: end(prop::END),
        stripes: Default::default(),
    })
}

/// The words of old WordArt, which are the shape.
fn words(node: &Node<'_>) -> Option<String> {
    if !matches!(node.form, 24..=31 | 136..=175) {
        return None;
    }
    let words = node.props.text(prop::WORDS)?;
    let clean = |c: char| match c {
        '\r' | '\n' | '\u{B}' => ' ',
        c => c,
    };
    let words = words.chars().map(clean);
    /* The last one stands for an object in the model. */
    let is_text = |c: &char| !c.is_control() && *c != '\u{FFFC}';
    Some(words.filter(is_text).collect())
}

/// `node` as WordArt, as large as `size`: letters that fill the shape. Word
/// knows its own watermark by the name.
fn word_art(node: &Node<'_>, (width_emu, height_emu): (i64, i64)) -> Option<Watermark> {
    let props = &node.props;
    let text = words(node)?;
    let name = props.text(prop::NAME).unwrap_or_default();
    Some(Watermark {
        text: text.chars().take(MAX_WATERMARK_CHARS).collect(),
        font: props.text(prop::WORDS_FONT).unwrap_or_default(),
        bold: props.flag(prop::WORDS_LOOK, 5) == Some(true),
        italic: props.flag(prop::WORDS_LOOK, 4) == Some(true),
        color: seen(props, prop::FILL_COLOR, prop::FILL_OPACITY, WHITE),
        width_emu,
        height_emu,
        rotation: framing(node).rotation,
        word_art: !name.contains(TEXT_WATERMARK_NAME),
    })
}

/// WordArt in a group as plain text in its place: its words, font and color, nearly
/// as high as the shape. The model has no letters that fill a shape there
/// (issue #944).
fn as_text(words: &str, node: &Node<'_>, height_emu: i64) -> ShapeText {
    let props = &node.props;
    let points = height_emu as f32 / 12_700.0 * 0.7;
    let points = points.clamp(engine::MIN_FONT_SIZE_PT, 96.0).round();
    let style = SpanStyle {
        font_size: Some(points),
        font_size_cs: Some(points),
        color: Some(seen(props, prop::FILL_COLOR, prop::FILL_OPACITY, BLACK)),
        bold: props.flag(prop::WORDS_LOOK, 5),
        italic: props.flag(prop::WORDS_LOOK, 4),
        ..SpanStyle::default()
    };
    let paragraph = Paragraph {
        text: words.to_owned(),
        spans: vec![StyleRun {
            start: 0,
            end: words.len() as u32,
            style,
        }],
        ..Paragraph::default()
    };
    ShapeText {
        story: TextBoxStory {
            body: vec![Block::Paragraph(paragraph)],
            inset_left_emu: 0,
            inset_top_emu: 0,
            inset_right_emu: 0,
            inset_bottom_emu: 0,
            dirty: true,
            ..TextBoxStory::default()
        },
        frame: None,
        turn: 0,
    }
}

/// How one adjust value of a shape kind becomes the one of its twin in a
/// `.docx`. Both say where a point of the outline stands; the first counts
/// `SIDE` to a side, the other `FULL` to a side or to the shorter one.
#[derive(Clone, Copy)]
enum Adjust {
    /// The share of a side.
    Share,
    /// The share of the width, or of the height, in shorter sides.
    Across,
    Down,
    /// The same from the far side.
    AcrossBack,
    DownBack,
    /// From the middle of the side.
    Beside,
    /// How far the points of a star go in.
    Inward,
    /// What is left between two edges as far in.
    Between,
    /// The mouth of the smiling face.
    Smile,
}

/// Which adjust value makes the next one of the twin, what it is unless the
/// file says it, how it is counted.
type Rule = (u16, i64, Adjust);

/// The kinds of shape whose adjust values are taken over: the number of each,
/// how many after it are like it, and a rule for each value of the twin.
#[rustfmt::skip]
const ADJUSTED: &[(u16, u16, &[Rule])] = &[
    (2, 1, &[(0, 3_600, Adjust::Share)]),
    (5, 1, &[(0, 10_800, Adjust::Share)]),
    (7, 1, &[(0, 5_400, Adjust::Across)]),
    (9, 1, &[(0, 5_400, Adjust::Across)]),
    (10, 1, &[(0, 6_326, Adjust::Share)]),
    (11, 1, &[(0, 5_400, Adjust::Share)]),
    (13, 1, &[(1, 5_400, Adjust::Between), (0, 16_200, Adjust::AcrossBack)]),
    (15, 1, &[(0, 16_200, Adjust::AcrossBack)]),
    (16, 1, &[(0, 5_400, Adjust::Share)]),
    (21, 1, &[(0, 3_600, Adjust::Share)]),
    (22, 1, &[(0, 5_400, Adjust::Down)]),
    (23, 1, &[(0, 5_400, Adjust::Share)]),
    (34, 1, &[(0, 10_800, Adjust::Share)]),
    (38, 1, &[(0, 10_800, Adjust::Share)]),
    (55, 1, &[(0, 16_200, Adjust::AcrossBack)]),
    (57, 1, &[(0, 4_050, Adjust::Share)]),
    (58, 3, &[(0, 2_700, Adjust::Inward)]),
    (61, 3, &[(0, 1_350, Adjust::Beside), (1, 25_920, Adjust::Beside)]),
    (64, 1, &[(0, 2_809, Adjust::Share), (1, 10_800, Adjust::Beside)]),
    (65, 1, &[(0, 18_900, Adjust::DownBack)]),
    (66, 1, &[(1, 5_400, Adjust::Between), (0, 5_400, Adjust::Across)]),
    (67, 1, &[(1, 5_400, Adjust::Between), (0, 16_200, Adjust::DownBack)]),
    (68, 1, &[(1, 5_400, Adjust::Between), (0, 5_400, Adjust::Down)]),
    (69, 1, &[(1, 5_400, Adjust::Between), (0, 4_320, Adjust::Across)]),
    (70, 1, &[(0, 5_400, Adjust::Between), (1, 4_320, Adjust::Down)]),
    (84, 1, &[(0, 2_700, Adjust::Share)]),
    (85, 2, &[(0, 1_800, Adjust::Down)]),
    (87, 2, &[(0, 1_800, Adjust::Down), (1, 10_800, Adjust::Share)]),
    (92, 1, &[(0, 2_700, Adjust::Inward)]),
    (96, 1, &[(0, 17_520, Adjust::Smile)]),
    (97, 2, &[(0, 2_700, Adjust::Share)]),
    (183, 1, &[(0, 5_400, Adjust::Share)]),
    (184, 1, &[(0, 10_800, Adjust::Across)]),
    (185, 1, &[(0, 3_600, Adjust::Share)]),
    (186, 1, &[(0, 1_800, Adjust::Share)]),
    (187, 1, &[(0, 8_100, Adjust::Inward)]),
    (188, 1, &[(0, 1_404, Adjust::Share), (1, 10_800, Adjust::Beside)]),
];

impl Adjust {
    fn of(self, v: i64, (w, h): (i64, i64)) -> i64 {
        let shorter = w.min(h).max(1);
        let share = |v: i64| v * FULL / SIDE;
        let sides = |v: i64, side: i64| {
            let v = i128::from(v) * i128::from(FULL) * i128::from(side);
            (v / i128::from(SIDE) / i128::from(shorter)) as i64
        };
        match self {
            Adjust::Share => share(v),
            Adjust::Across => sides(v, w),
            Adjust::Down => sides(v, h),
            Adjust::AcrossBack => sides(SIDE - v, w),
            Adjust::DownBack => sides(SIDE - v, h),
            Adjust::Beside => share(v - SIDE / 2),
            Adjust::Inward => share(SIDE / 2 - v),
            Adjust::Between => share(SIDE - 2 * v),
            Adjust::Smile => share(v - 16_515),
        }
    }
}

/// The outline of `node`, whose box is `size` large: that of its kind, or the
/// one it brings along. `None` for a kind without one that brings none.
fn geometry(node: &Node<'_>, size: (i64, i64)) -> Option<ShapeGeometry> {
    let props = &node.props;
    let adjust = |i: u16| props.get(prop::ADJUST + i).map(i64::from);
    let own = |path: &str| {
        let whole = (SIDE as f64, SIDE as f64);
        let outline = PathSource {
            path,
            size: whole,
            ..PathSource::default()
        };
        Some(ShapeGeometry::Custom(outline.outline()))
    };
    match node.form {
        /* The wide side is at the top here. */
        8 => {
            let x = adjust(0).unwrap_or(5_400).clamp(0, SIDE / 2);
            return own(&format!("m0,0l{x},{SIDE},{},{SIDE},{SIDE},0xe", SIDE - x));
        }
        /* A quarter of an ellipse that is twice as large as the box, around
        its corner: `.docx` fits all of the ellipse into the box. */
        19 => {
            if let Some(path) = brought(props) {
                return Some(ShapeGeometry::Custom(path));
            }
            let on = |i: u16, usual: f64| {
                let turn = props
                    .get(prop::ADJUST + i)
                    .map_or(usual, |v| f64::from(v) / 65_536.0);
                let (sin, cos) = turn.to_radians().sin_cos();
                let side = SIDE as f64;
                format!("{},{}", (side * cos).round(), (side + side * sin).round())
            };
            let arc = format!("-21600,0,21600,43200,{},{}", on(0, -90.0), on(1, 0.0));
            return own(&format!("wr{arc}nfewr{arc}l0,{SIDE}nsxe"));
        }
        _ => {}
    }
    let Some(name) = preset_by_number(usize::from(node.form)) else {
        return brought(props).map(ShapeGeometry::Custom);
    };
    /* A line that leads away from a callout is given from its far end, that of
    a `.docx` from its near one. */
    if let 41..=52 = node.form {
        let usual: &[i64] = match (node.form - 41) % 3 {
            0 => &[-8_280, 24_300, -1_800, 4_050],
            1 => &[-10_080, 24_300, -3_600, 4_050, -1_800, 4_050],
            _ => &[-1_800, 24_400, -3_600, 21_600, -3_600, 4_050, -1_800, 4_050],
        };
        let said = (0..)
            .zip(usual)
            .map(|(i, usual)| adjust(i).unwrap_or(*usual));
        let mut said: Vec<i64> = said.collect();
        said.reverse();
        let named = said.iter().enumerate();
        let adjust = named.map(|(i, v)| (format!("adj{}", i + 1), v * FULL / SIDE));
        return Some(ShapeGeometry::Preset {
            name: name.into(),
            adjust: adjust.collect(),
        });
    }
    let rules = ADJUSTED
        .iter()
        .find(|(from, n, _)| (*from..from + n).contains(&node.form));
    let rules = rules.map_or(&[][..], |(_, _, rules)| rules);
    let one = rules.len() == 1 && !name.ends_with("Connector3");
    let value = |(i, &(from, usual, rule)): (usize, &Rule)| {
        let name = if one {
            "adj".into()
        } else {
            format!("adj{}", i + 1)
        };
        (name, rule.of(adjust(from).unwrap_or(usual), size))
    };
    Some(ShapeGeometry::Preset {
        name: name.into(),
        adjust: rules.iter().enumerate().map(value).collect(),
    })
}

/// The outline a shape brings along: its points (2.3.6.6 `pVertices`), what
/// leads from each to the next (2.2.32 `MSOPATHINFO`), and the formulas
/// (2.2.58 `SG`) some of its points name.
fn brought(props: &Props<'_>) -> Option<String> {
    let vertices = points(props.data(prop::VERTICES));
    if vertices.is_empty() {
        return None;
    }
    /* A number from 0x80000000 on is a formula's. */
    let coordinate = |v: i32| match (v as u32).wrapping_sub(0x8000_0000) {
        i @ 0..=0x1FF => format!("@{i}"),
        _ => v.to_string(),
    };
    let mut path = String::new();
    let mut rest = vertices.iter();
    let mut say = |letters: &str, n: usize| {
        path.push_str(letters);
        for (i, (x, y)) in rest.by_ref().take(n).enumerate() {
            path.push_str(if i > 0 { "," } else { "" });
            path.push_str(&format!("{},{}", coordinate(*x), coordinate(*y)));
        }
    };
    let segments: Vec<u16> = elements(props.data(prop::SEGMENTS))
        .map_while(|b| u16_at(b, 0))
        .collect();
    if segments.is_empty() {
        let kind = props.get(prop::PATH_KIND).unwrap_or(1);
        say("m", 1);
        say(
            if matches!(kind, 2 | 3) { "c" } else { "l" },
            vertices.len(),
        );
        say(if matches!(kind, 1 | 3) { "xe" } else { "e" }, 0);
    }
    for segment in segments {
        let count = usize::from(segment & 0x1FFF);
        match segment >> 13 {
            0 if count > 0 => say("l", count),
            1 if count > 0 => say("c", 3 * count),
            2 => say("m", count.max(1)),
            3 => say("x", 0),
            4 => say("e", 0),
            5 => {
                const ESCAPES: [&str; 12] = [
                    "", "ae", "al", "at", "ar", "wa", "wr", "qx", "qy", "qb", "nf", "ns",
                ];
                let letters = ESCAPES.get(usize::from(segment >> 8 & 0x1F));
                let count = usize::from(segment & 0xFF);
                say(letters.copied().unwrap_or_default(), count);
            }
            _ => {}
        }
    }
    let side = |i: usize| {
        f64::from(
            props
                .get(prop::SPACE[i])
                .unwrap_or(if i < 2 { 0 } else { SIDE as i32 }),
        )
    };
    let (left, top) = (side(0), side(1));
    let size = (side(2) - left, side(3) - top);
    /* Without any room all its points are one. */
    if size == (0.0, 0.0) {
        return None;
    }
    let formula = |b: &[u8]| {
        const NAMES: [&str; 17] = [
            "sum", "prod", "mid", "abs", "min", "max", "if", "mod", "atan2", "sin", "cos",
            "cosatan2", "sinatan2", "sqrt", "sumangle", "ellipse", "tan",
        ];
        let word = |i: usize| u16_at(b, 2 * i).unwrap_or(0);
        let name = NAMES.get(usize::from(word(0) & 0x1FFF)).unwrap_or(&"val");
        let operand = |i: usize| {
            let v = word(i);
            match v {
                _ if word(0) >> (12 + i) & 1 == 0 => v.to_string(),
                0x0400..=0x05FF => format!("@{}", v - 0x0400),
                0x0147..=0x0150 => format!("#{}", v - 0x0147),
                0x0140..=0x0143 => side(usize::from(v - 0x0140)).to_string(),
                _ => "0".into(),
            }
        };
        format!("{name} {} {} {}", operand(1), operand(2), operand(3))
    };
    let adjust = |i: u16| f64::from(props.get(prop::ADJUST + i).unwrap_or(0));
    Some(
        PathSource {
            path: &path,
            formulas: elements(props.data(prop::FORMULAS))
                .take(MAX_FORMULAS)
                .map(formula)
                .collect(),
            adjust: (0..10).map(adjust).collect(),
            origin: (left, top),
            size,
            ..PathSource::default()
        }
        .outline(),
    )
}
