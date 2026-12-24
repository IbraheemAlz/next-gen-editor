//! Pictures and text boxes: those in the line of the text ([MS-DOC] 2.9.192
//! `PICFAndOfficeArtData`, in the Data stream) and those beside it, a shape of
//! the drawing layer ([`crate::officeart`]) that a character of the text
//! anchors (2.8.37 `PlcfSpa`, 2.9.253 `Spa`).

use std::collections::HashMap;
use std::ops::Range;

use engine::drawing::ShapeLine;
use engine::{
    Block, FloatAlign, FloatAnchor, FloatOffset, HPosition, HRelativeFrom, ImageCrop, ImageFraming,
    MAX_DRAWING_EMU, ShapeOutline, TextBoxStory, TextBoxVAlign, VPosition, VRelativeFrom, WrapKind,
    WrapText,
};
use format_docx::shapes::line_of_sides;

use crate::borders::brc80;
use crate::budget::Budget;
use crate::drawing::{BLACK, color, is_filled, is_lined, line, seen};
use crate::error::DocError;
use crate::fib::{Fib, pair};
use crate::le::{slice, u16_at, u32_at};
use crate::officeart::{Blip, Node, Props, Record, flag, kind, points, records, shapes};
use crate::plc::Plc;
use crate::reader::Part;
use crate::report::{LegacyContent, Report};

/// The pictures and the drawing layers of a document.
#[derive(Default)]
pub(crate) struct Art<'a> {
    /// The pictures of the store: a shape names one by its place, from one.
    store: Vec<Option<Blip<'a>>>,
    main: Layer<'a>,
    headers: Layer<'a>,
    data: &'a [u8],
    word: &'a [u8],
}

/// The drawing of the main text, or that of the headers.
#[derive(Default)]
struct Layer<'a> {
    /// What stands at a character position of the document.
    anchors: HashMap<u32, Spa>,
    /// The shapes by their id, each with its place in the pile.
    shapes: HashMap<u32, (u32, Node<'a>)>,
    /// The text of a shape.
    texts: HashMap<u32, Range<u32>>,
}

/// Where a shape stands (2.9.253).
#[derive(Debug, Clone, Copy)]
struct Spa {
    shape: u32,
    /// Left, top, right, bottom in twips.
    rect: [i32; 4],
    flags: u16,
}

/// A shape beside the text.
pub(crate) struct Floating<'l, 'a> {
    pub(crate) shape: &'l Node<'a>,
    /// `None`: it stands in the line.
    pub(crate) anchor: Option<FloatAnchor>,
    /// Width and height in EMU.
    pub(crate) size: (i64, i64),
    pub(crate) picture: Option<Blip<'a>>,
    /// The characters of its text.
    pub(crate) text: Option<Range<u32>>,
}

/// What a picture character in the line of the text stands for.
#[derive(Clone)]
pub(crate) enum Inline<'a> {
    Picture {
        blip: Blip<'a>,
        size: (i64, i64),
        framing: ImageFraming,
        /// The line around it (issue #1376).
        border: Option<ShapeLine>,
        /// Only some of its sides have a border: the model has none like that.
        open_border: bool,
    },
    /// The picture a program that knows no drawing layer shows for a shape of
    /// it: the shape itself is there too.
    Twin,
    Unknown,
}

/// The property ids ([MS-ODRAW] 2.3) read here.
mod prop {
    pub(super) const ROTATION: u16 = 0x0004;
    pub(super) const INSETS: [u16; 4] = [0x0081, 0x0082, 0x0083, 0x0084];
    pub(super) const TEXT_ANCHOR: u16 = 0x0087;
    /// Bit 1: the shape is as high as its text.
    pub(super) const TEXT: u16 = 0x00BF;
    pub(super) const CROP: [u16; 4] = [0x0100, 0x0101, 0x0102, 0x0103];
    pub(super) const PICTURE: u16 = 0x0104;
    pub(super) const FILL_COLOR: u16 = 0x0181;
    pub(super) const FILL_OPACITY: u16 = 0x0182;
    /// Bit 4: there is a fill.
    pub(super) const FILL: u16 = 0x01BF;
    pub(super) const LINE_COLOR: u16 = 0x01C0;
    pub(super) const LINE_OPACITY: u16 = 0x01C1;
    pub(super) const LINE_WIDTH: u16 = 0x01CB;
    /// Bit 3: there is a line.
    pub(super) const LINE: u16 = 0x01FF;
    pub(super) const NAME: u16 = 0x0380;
    pub(super) const DESCRIPTION: u16 = 0x0381;
    pub(super) const WRAP_POLYGON: u16 = 0x0383;
    /// Left, top, right, bottom.
    pub(super) const DISTANCES: [u16; 4] = [0x0384, 0x0385, 0x0386, 0x0387];
    pub(super) const ALIGN_H: u16 = 0x038F;
    pub(super) const FROM_H: u16 = 0x0390;
    pub(super) const ALIGN_V: u16 = 0x0391;
    pub(super) const FROM_V: u16 = 0x0392;
    /// Bit 0: the shape stands in the line, or is the twin of one.
    pub(super) const PSEUDO_INLINE: u16 = 0x053F;
    /// Of a picture in the line, whose border names one of 16 colors.
    pub(super) const TOP_BORDER_COLOR: u16 = 0x039B;
}

const EMU_PER_TWIP: i64 = 635;
/// `Spa.flags`: the shape stands behind the text, when nothing wraps around
/// it.
const BELOW_TEXT: u16 = 1 << 14;
/// The size of a `Spa` and of an `FTXBXS` (2.9.106).
const CB_SPA: usize = 26;
const CB_FTXBXS: usize = 22;
/// Where the borders of a PICF stand (2.9.193): top, left, bottom, right.
const BORDERS: [usize; 4] = [46, 50, 54, 58];
/// A shape of a PICF names no other picture than the ones right behind it.
const MM_SHAPE: u16 = 0x64;
const MM_SHAPE_FILE: u16 = 0x66;

impl<'a> Art<'a> {
    pub(crate) fn read(
        word: &'a [u8],
        table: &'a [u8],
        data: &'a [u8],
        fib: &Fib,
        budget: &mut Budget,
        report: &mut Report,
    ) -> Result<Art<'a>, DocError> {
        let mut art = Art {
            data,
            word,
            ..Art::default()
        };
        let mut lost = |found: Option<()>| {
            report.add(LegacyContent::TextBoxes, u32::from(found.is_none()));
        };
        let (main, headers) = (fib.parts.main.start, fib.parts.headers.start);
        lost(art.main.places(table, fib.pair(pair::PLC_SPA_MOM), main));
        lost(
            art.headers
                .places(table, fib.pair(pair::PLC_SPA_HDR), headers),
        );
        let (boxes, header_boxes) = (&fib.parts.text_boxes, &fib.parts.header_text_boxes);
        lost(
            art.main
                .stories(table, fib.pair(pair::PLCF_TXBX_TXT), boxes),
        );
        let pair = fib.pair(pair::PLCF_HDR_TXBX_TXT);
        lost(art.headers.stories(table, pair, header_boxes));

        /* OfficeArtContent (2.9.172): the store, then each drawing behind a
        byte that says which one it is. */
        let (fc, lcb) = fib.pair(pair::DGG_INFO);
        let content = slice(table, fc, lcb).unwrap_or_default();
        let Some((group, mut rest)) = Record::first(content).filter(|(r, _)| r.kind == kind::DGG)
        else {
            return Ok(art);
        };
        if let Some(store) = group.child(kind::STORE) {
            let entries = store.children();
            art.store = entries.map(|e| Blip::stored(&e, word)).collect();
        }
        while let Some((&which, after)) = rest.split_first() {
            let Some((drawing, next)) = Record::first(after) else {
                break;
            };
            let layer = match which {
                1 => &mut art.headers,
                _ => &mut art.main,
            };
            for node in shapes(&drawing, budget)? {
                let z = layer.shapes.len() as u32;
                layer.shapes.entry(node.id).or_insert((z, node));
            }
            rest = next;
        }
        Ok(art)
    }

    /// The picture at `at` in the Data stream. The whole of it is paid for:
    /// ask once.
    pub(crate) fn inline(&self, at: u32, budget: &mut Budget) -> Result<Inline<'a>, DocError> {
        let from = |b: &'a [u8]| b.get(..u32_at(b, 0)? as usize);
        let b = self.data.get(at as usize..).and_then(from);
        budget.decode(b.unwrap_or_default())?;
        Ok(b.and_then(|b| self.picf(b)).unwrap_or(Inline::Unknown))
    }

    fn picf(&self, b: &'a [u8]) -> Option<Inline<'a>> {
        let word = |at: usize| u16_at(b, at);
        let mut rest = b.get(usize::from(word(4)?)..)?;
        match word(6)? {
            MM_SHAPE => {}
            /* The name of the file it came from. */
            MM_SHAPE_FILE => rest = rest.get(1 + usize::from(*rest.first()?)..)?,
            _ => return None,
        }
        let (shape, behind) = Record::first(rest)?;
        let node = Node::read(&shape)?;
        if node.props.flag(prop::PSEUDO_INLINE, 0) == Some(true) {
            return Some(Inline::Twin);
        }
        let blip = records(behind).find_map(|r| Blip::stored(&r, self.word))?;
        let sides = BORDERS.map(|at| brc80(b.get(at..)?, false));
        let border = line(&node).or_else(|| {
            let mut sides = sides.clone();
            if let Some(top) = &mut sides[0] {
                let usual = top.color.unwrap_or(BLACK);
                top.color = Some(color(&node.props, prop::TOP_BORDER_COLOR, usual));
            }
            line_of_sides(&sides)
        });
        /* The size, and how much of it is shown, in thousandths. */
        let side = |goal: usize, scale: usize| {
            let twips = i64::from(word(goal)? as i16) * i64::from(word(scale)?) / 1000;
            Some((twips * EMU_PER_TWIP).clamp(1, MAX_DRAWING_EMU))
        };
        Some(Inline::Picture {
            blip,
            size: (side(28, 32)?, side(30, 34)?),
            framing: framing(&node),
            open_border: border.is_none() && sides.iter().any(Option::is_some),
            border,
        })
    }

    /// The shape anchored at `cp`, in a story of `part`. Many anchors can name
    /// one shape, so what each takes over of it is paid for.
    pub(crate) fn floating(
        &self,
        cp: u32,
        part: Part,
        budget: &mut Budget,
    ) -> Result<Option<Floating<'_, 'a>>, DocError> {
        let Some(layer) = self.layer(part) else {
            return Ok(None);
        };
        let found = layer.anchors.get(&cp);
        let found = found.and_then(|spa| Some((spa, layer.shapes.get(&spa.shape)?)));
        let Some((spa, (z, shape))) = found else {
            return Ok(None);
        };
        let taken = [prop::NAME, prop::DESCRIPTION, prop::WRAP_POLYGON];
        budget.copied(taken.iter().map(|&id| shape.props.data(id).len()).sum())?;
        let place = own_box(spa.rect, framing(shape).rotation);
        let in_line = shape.props.flag(prop::PSEUDO_INLINE, 0) == Some(true);
        let side = |from: i64, to: i64| ((to - from) * EMU_PER_TWIP).clamp(1, MAX_DRAWING_EMU);
        Ok(Some(Floating {
            shape,
            anchor: (!in_line).then(|| spa.anchor(place, &shape.props, *z)),
            size: (side(place[0], place[2]), side(place[1], place[3])),
            picture: match shape.is_group {
                true => None,
                false => self.stored(shape.props.get(prop::PICTURE)),
            },
            text: layer.texts.get(&spa.shape).cloned(),
        }))
    }

    /// The picture that a shape calls `number`.
    pub(crate) fn stored(&self, number: Option<i32>) -> Option<Blip<'a>> {
        let place = usize::try_from(number?).ok()?.checked_sub(1)?;
        *self.store.get(place)?
    }

    /// The characters of the text of shape `id`, in the drawing of `part`.
    pub(crate) fn text(&self, part: Part, id: u32) -> Option<Range<u32>> {
        self.layer(part)?.texts.get(&id).cloned()
    }

    /// The drawing that belongs to `part`.
    fn layer(&self, part: Part) -> Option<&Layer<'a>> {
        match part {
            Part::Main => Some(&self.main),
            Part::Header => Some(&self.headers),
            _ => None,
        }
    }

    /// How many shapes have text.
    pub(crate) fn texts(&self) -> usize {
        self.main.texts.len() + self.headers.texts.len()
    }
}

impl Layer<'_> {
    /// Read where the shapes stand in a part that starts at `start`. `None`
    /// for a damaged list.
    fn places(&mut self, table: &[u8], pair: (u32, u32), start: u32) -> Option<()> {
        let plc = Plc::read(table, pair, CB_SPA).ok()?;
        for i in 0..plc.len() {
            let b = plc.data(i)?;
            let side = |i: usize| u32_at(b, 4 + 4 * i).map(|v| v as i32);
            let spa = Spa {
                shape: u32_at(b, 0)?,
                rect: [side(0)?, side(1)?, side(2)?, side(3)?],
                flags: u16_at(b, 20)?,
            };
            self.anchors.insert(start.saturating_add(plc.cp(i)?), spa);
        }
        Some(())
    }

    /// Read which characters of `part` are whose text.
    fn stories(&mut self, table: &[u8], pair: (u32, u32), part: &Range<u32>) -> Option<()> {
        let plc = Plc::read(table, pair, CB_FTXBXS).ok()?;
        /* The last one is a spare for the mark that closes the part. */
        for i in 0..plc.len().saturating_sub(1) {
            let b = plc.data(i)?;
            let spare = u16_at(b, 8)? & 1 == 1;
            let Some(cps) = plc.range(i).filter(|_| !spare) else {
                continue;
            };
            let at = |cp: u32| part.start.saturating_add(cp).min(part.end);
            let text = at(cps.start)..at(cps.end);
            self.texts.entry(u32_at(b, 14)?).or_insert(text);
        }
        Some(())
    }
}

/// The own box of a shape whose place is `rect`. The one in the file is that
/// of the shape lying down when the shape is turned (nearer to) a quarter or
/// three.
pub(crate) fn own_box(rect: [i32; 4], rotation: i32) -> [i64; 4] {
    let [left, top, right, bottom] = rect.map(i64::from);
    if !matches!(rotation / 60_000, 45..135 | 225..315) {
        return [left, top, right, bottom];
    }
    let (width, height) = (right - left, bottom - top);
    let (left, top) = (left + (width - height) / 2, top + (height - width) / 2);
    [left, top, left + height, top + width]
}

impl Spa {
    fn anchor(&self, place: [i64; 4], props: &Props<'_>, z: u32) -> FloatAnchor {
        let bits = |at: u16, n: u16| self.flags >> at & ((1 << n) - 1);
        /* What the shape says itself wins over the anchor. */
        let from = |id: u16, anchor: u16| {
            let own = props.get(id).filter(|v| (0..=3).contains(v));
            own.unwrap_or(i32::from(anchor))
        };
        let edge = |twips: i64| {
            let emu = twips * EMU_PER_TWIP;
            FloatOffset::Emu(emu.clamp(-MAX_DRAWING_EMU, MAX_DRAWING_EMU))
        };
        let offset = |id: u16, first: FloatAlign, last: FloatAlign, at: i64| {
            FloatOffset::Align(match props.get(id) {
                Some(1) => first,
                Some(2) => FloatAlign::Center,
                Some(3) => last,
                Some(4) => FloatAlign::Inside,
                Some(5) => FloatAlign::Outside,
                _ => return edge(at),
            })
        };
        let distance = |i: usize, usual: i64| {
            let own = props.get(prop::DISTANCES[i]).map(i64::from);
            own.unwrap_or(usual).clamp(0, MAX_DRAWING_EMU)
        };
        let wrap = match bits(5, 4) {
            1 => WrapKind::TopAndBottom,
            3 => WrapKind::None,
            4 => WrapKind::Tight,
            5 => WrapKind::Through,
            _ => WrapKind::Square,
        };
        let polygon = points(props.data(prop::WRAP_POLYGON));
        let has_polygon = matches!(wrap, WrapKind::Tight | WrapKind::Through) && polygon.len() >= 3;
        FloatAnchor {
            position_h: HPosition {
                relative_from: match from(prop::FROM_H, bits(1, 2)) {
                    0 => HRelativeFrom::Margin,
                    1 => HRelativeFrom::Page,
                    2 => HRelativeFrom::Column,
                    _ => HRelativeFrom::Character,
                },
                offset: offset(prop::ALIGN_H, FloatAlign::Left, FloatAlign::Right, place[0]),
            },
            position_v: VPosition {
                relative_from: match from(prop::FROM_V, bits(3, 2)) {
                    0 => VRelativeFrom::Margin,
                    1 => VRelativeFrom::Page,
                    2 => VRelativeFrom::Paragraph,
                    _ => VRelativeFrom::Line,
                },
                offset: offset(prop::ALIGN_V, FloatAlign::Top, FloatAlign::Bottom, place[1]),
            },
            relative_height: FloatAnchor::default().relative_height + 1024 * z,
            behind_doc: wrap == WrapKind::None && self.flags & BELOW_TEXT != 0,
            dist_left_emu: distance(0, 114_300),
            dist_top_emu: distance(1, 0),
            dist_right_emu: distance(2, 114_300),
            dist_bottom_emu: distance(3, 0),
            wrap,
            wrap_text: match bits(9, 4) {
                1 => WrapText::Left,
                2 => WrapText::Right,
                3 => WrapText::Largest,
                _ => WrapText::BothSides,
            },
            wrap_polygon: has_polygon.then(|| {
                let coordinate = |v: i32| i64::from(v).clamp(-MAX_DRAWING_EMU, MAX_DRAWING_EMU);
                let wide = polygon.iter().map(|&(x, y)| (coordinate(x), coordinate(y)));
                wide.collect()
            }),
            doc_pr_xml: described(props, z),
            ..FloatAnchor::default()
        }
    }
}

/// The name and the alternative text of a shape, as a `.docx` has them.
fn described(props: &Props<'_>, z: u32) -> Option<String> {
    let (name, description) = (props.text(prop::NAME), props.text(prop::DESCRIPTION));
    if name.is_none() && description.is_none() {
        return None;
    }
    let mut xml = format!("<wp:docPr id=\"{}\" name=\"", z.saturating_add(1));
    let mut text = |s: &str| {
        let clean = |c: char| match engine::text_input::is_xml_char(c) {
            true => c,
            false => ' ',
        };
        let s: String = s.chars().map(clean).collect();
        engine::html::escape_attr_into(&s, &mut xml);
    };
    text(&name.unwrap_or_default());
    if let Some(description) = description {
        xml.push_str("\" descr=\"");
        let s: String = description.chars().filter(|c| !c.is_control()).collect();
        engine::html::escape_attr_into(&s, &mut xml);
    }
    xml.push_str("\"/>");
    Some(xml)
}

/// How the picture of a shape is cut, turned and mirrored.
pub(crate) fn framing(shape: &Node<'_>) -> ImageFraming {
    /* Fixed-point numbers with 16 bits behind the point: a share of the
    picture's side, and degrees. */
    let scaled = |id: u16, one: i64| {
        let v = i64::from(shape.props.get(id).unwrap_or(0));
        v * one / 65_536
    };
    let [top, bottom, left, right] =
        prop::CROP.map(|id| ImageCrop::clamp_edge(scaled(id, 100_000)));
    ImageFraming {
        crop: ImageCrop {
            left,
            top,
            right,
            bottom,
        },
        rotation: ImageFraming::normalize_rotation(scaled(prop::ROTATION, 60_000)),
        flip_h: shape.has(flag::FLIP_H),
        flip_v: shape.has(flag::FLIP_V),
        washout: false,
    }
}

/// `shape` as a text box around `body`.
pub(crate) fn text_box(shape: &Node<'_>, body: Vec<Block>) -> TextBoxStory {
    let props = &shape.props;
    let inset = |i: usize, usual: i64| {
        let own = props.get(prop::INSETS[i]).map(i64::from);
        own.unwrap_or(usual).clamp(0, MAX_DRAWING_EMU)
    };
    let opaque = props.get(prop::FILL_OPACITY) != Some(0);
    let filled = opaque && props.flag(prop::FILL, 4).unwrap_or(is_filled(shape.form));
    let lined = props.flag(prop::LINE, 3).unwrap_or(is_lined(shape.form));
    TextBoxStory {
        body,
        inset_left_emu: inset(0, 91_440),
        inset_top_emu: inset(1, 45_720),
        inset_right_emu: inset(2, 91_440),
        inset_bottom_emu: inset(3, 45_720),
        v_align: match props.get(prop::TEXT_ANCHOR) {
            Some(1 | 4) => TextBoxVAlign::Center,
            Some(2 | 5) => TextBoxVAlign::Bottom,
            _ => TextBoxVAlign::Top,
        },
        fill: filled.then(|| seen(props, prop::FILL_COLOR, prop::FILL_OPACITY, [255; 4])),
        outline: lined.then(|| ShapeOutline {
            color: seen(props, prop::LINE_COLOR, prop::LINE_OPACITY, [0, 0, 0, 255]),
            width_emu: i64::from(props.get(prop::LINE_WIDTH).unwrap_or(9525))
                .clamp(0, MAX_DRAWING_EMU),
        }),
        auto_fit: props.flag(prop::TEXT, 1) == Some(true),
        dirty: true,
        ..TextBoxStory::default()
    }
}
