//! Issue #797 — every glyph of a line stands ON the line, where the one before
//! it ended, so that a reader takes the line for one.
//!
//! An Arabic vowel sign takes no room: it is drawn above or below its letter,
//! and Amiri lifts whole letters to join them. Written at the place of its ink,
//! such a glyph has a baseline of its own. PDFium (Chrome, Edge) begins a new
//! line there: one tanween cut its line in three, a vocalised verse fell into
//! single letters, and nothing in it was found or copied in order. A sign to the
//! right of where its letter starts was read behind that letter's neighbour. The
//! alef of a لا in Noto Naskh takes no room on the line but has some in the file:
//! pdf.js (Firefox) read a space inside it.
//!
//! So the way from the pen to the ink goes into the glyph: the embedded program
//! gets one more glyph for it, a composite of one moved component (OpenType
//! `glyf`, "Composite Glyph Table"), with the room the line gives it (none, or
//! the glyph's own). The ink stays where it was, the code stands at the pen, on
//! the baseline. A CFF program has no such glyphs, and a face that is embedded
//! whole gets none: there everything is written at the place of its ink.

use crate::font_program::{Outlines, be16, be32, sfnt_table, with_tables};
use crate::text_map::UnicodeMap;
use crate::{FAUX_ITALIC_SHEAR, FontObj};
use layout::{PositionedGlyph, VisualRun};
use std::borrow::Cow;
use std::collections::BTreeMap;
use text_pipeline::LoadedFont;

/// A glyph that is drawn beside the pen: how far, in font units (to the right,
/// up), and whether it takes its own room on the line or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Moved {
    glyph: u16,
    by: [i16; 2],
    takes_room: bool,
}

/// The moved glyphs of one face: their ids follow the face's own.
#[derive(Debug, Default)]
pub(crate) struct MovedGlyphs {
    ids: BTreeMap<Moved, u16>,
    in_order: Vec<Moved>,
    off: bool,
}

/// The code to show `glyph` of `run` with at the pen, on the baseline; `None`
/// for one that stands there already, or that `face` cannot have moved.
pub(crate) fn code(
    run: &VisualRun,
    glyph: &PositionedGlyph,
    face: &LoadedFont,
    fo: &FontObj,
) -> Option<u16> {
    let takes_room = glyph.x_advance != 0.0;
    if (takes_room && glyph.y_offset == 0.0) || fo.moved.borrow().off {
        return None;
    }
    let em = f32::from(face.units_per_em()) / run.attrs.px_size;
    let up = glyph.y_offset * em;
    let slant = if run.attrs.faux_italic {
        FAUX_ITALIC_SHEAR
    } else {
        0.0
    };
    let right = glyph.x_offset * em / run.attrs.fx.x_scale - slant * up;
    let units = |v: f32| {
        let v = v.round();
        (v.abs() <= f32::from(i16::MAX)).then_some(v as i16)
    };
    let moved = Moved {
        glyph: glyph.id,
        by: [units(right)?, units(up)?],
        takes_room,
    };
    /* Nothing to draw and no width: a joiner. */
    let as_it_is = || {
        let (own, id) = (
            face.face_rustybuzz(),
            rustybuzz::ttf_parser::GlyphId(glyph.id),
        );
        own.glyph_hor_advance(id).unwrap_or(0) == 0 && own.glyph_bounding_box(id).is_none()
    };
    if moved.by == [0, 0] && (takes_room || as_it_is()) {
        return None;
    }
    let id = fo.moved.borrow_mut().id_of(moved, face)?;
    Some(fo.show_code(id))
}

impl MovedGlyphs {
    /// None yet; of a face without TrueType outlines there will be none.
    pub(crate) fn of(face: Option<&LoadedFont>) -> Self {
        let takes_them = |face: &LoadedFont| Outlines::detect(face.data()) == Outlines::TrueType;
        match face.is_some_and(takes_them) {
            true => Self::default(),
            false => Self::off(),
        }
    }

    /// No glyph of this face is moved: its program cannot take any.
    pub(crate) fn off() -> Self {
        Self {
            off: true,
            ..Self::default()
        }
    }

    /// Forget them: the pages are written once more.
    pub(crate) fn start_over(&mut self) {
        self.ids.clear();
        self.in_order.clear();
    }

    fn id_of(&mut self, moved: Moved, face: &LoadedFont) -> Option<u16> {
        if self.off {
            return None;
        }
        if let Some(&id) = self.ids.get(&moved) {
            return Some(id);
        }
        let own = usize::from(face.face_rustybuzz().number_of_glyphs());
        /* The last id is not one of a glyph's. */
        let id = u16::try_from(own + self.in_order.len()).ok()?;
        if id == u16::MAX {
            return None;
        }
        self.ids.insert(moved, id);
        self.in_order.push(moved);
        Some(id)
    }

    /// What names the subset beside the ids in it: two documents may move their
    /// glyphs differently.
    pub(crate) fn subset_name<'a>(&self, id: &'a str) -> Cow<'a, str> {
        if self.in_order.is_empty() {
            return Cow::Borrowed(id);
        }
        Cow::Owned(format!("{id}{:?}", self.in_order))
    }

    /// `map` with the moved glyphs: each reads like the one it is made of.
    pub(crate) fn decodes<'a>(&self, map: Option<&'a UnicodeMap>) -> Option<Cow<'a, UnicodeMap>> {
        let map = map?;
        if self.in_order.is_empty() {
            return Some(Cow::Borrowed(map));
        }
        let mut all = map.clone();
        for (moved, &id) in &self.ids {
            if let Some(text) = map.get(&moved.glyph) {
                all.insert(id, text.clone());
            }
        }
        Some(Cow::Owned(all))
    }

    /// The advances of the face, `own` (1000 units to the em), with those of the
    /// moved glyphs.
    pub(crate) fn widths(&self, mut own: Vec<f32>, units_per_em: u16) -> Vec<f32> {
        let least = f32::from(least_room(units_per_em)) * 1000.0 / f32::from(units_per_em);
        for moved in &self.in_order {
            let glyph = usize::from(moved.glyph);
            let wide = own.get(glyph).copied().unwrap_or(0.0);
            own.push(if moved.takes_room { wide } else { least });
        }
        own
    }

    /// The font file `data` with the moved glyphs behind its own; as it is when
    /// there are none, `None` when it cannot take them.
    pub(crate) fn added_to<'a>(&self, data: Cow<'a, [u8]>) -> Option<Cow<'a, [u8]>> {
        if self.in_order.is_empty() {
            return Some(data);
        }
        with_composites(&data, &self.in_order).map(Cow::Owned)
    }
}

/// The advance, in font units, of a moved glyph that takes no room on the line:
/// a thousandth of an em. pdf.js (Firefox) forgets where a glyph without any
/// stood, and read a second space inside a لا that follows one.
fn least_room(units_per_em: u16) -> u16 {
    (units_per_em / 1000).max(1)
}

/// PDFium ends a line between two glyphs higher than 4.5 pt when no part of the
/// one is as high as any part of the other: a sign over a letter in a heading.
/// So a glyph from `bottom` to `top` that is drawn above the letters gets a point
/// down among them, one below them a point up among them, so far that the two
/// meet. This is how high the point is (font units); `None` where it needs none.
fn reach([bottom, top]: [i16; 2], units_per_em: u16) -> Option<i16> {
    let twentieth = i16::try_from(units_per_em / 20).ok()?;
    let [low, high] = [twentieth, twentieth * 3];
    match (bottom >= low, top <= high) {
        (true, _) => Some(low),
        (_, true) => Some(high),
        _ => None,
    }
}

/// `ARG_1_AND_2_ARE_WORDS | ARGS_ARE_XY_VALUES`.
const MOVED_COMPONENT: i16 = 0x0003;
const MORE_COMPONENTS: i16 = 0x0020;

/// A glyph of one contour with one point, at the origin: it draws nothing.
const POINT: [u8; 17] = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x37, 0, 0];

fn with_composites(data: &[u8], list: &[Moved]) -> Option<Vec<u8>> {
    let table = |tag: &[u8; 4]| sfnt_table(data, *tag);
    let (glyf, loca, hmtx) = (table(b"glyf")?, table(b"loca")?, table(b"hmtx")?);
    let (mut head, mut hhea) = (table(b"head")?.to_vec(), table(b"hhea")?.to_vec());
    let mut maxp = table(b"maxp")?.to_vec();
    let own = be16(&maxp, 4)?;
    let point = own.checked_add(u16::try_from(list.len()).ok()?)?;
    let count = point.checked_add(1)?;
    let units_per_em = be16(&head, 18)?;

    let long = be16(&head, 50)? != 0;
    let places: Vec<u32> = (0..=usize::from(own))
        .map(|g| match long {
            true => be32(loca, g * 4),
            false => be16(loca, g * 2).map(|half| u32::from(half) * 2),
        })
        .collect::<Option<_>>()?;
    let outline = |g: u16| {
        let g = usize::from(g);
        glyf.get(*places.get(g)? as usize..*places.get(g + 1)? as usize)
    };
    /* The last glyphs of a face may share one advance. */
    let wide = be16(&hhea, 34)?;
    let metric = |g: u16| -> Option<[u16; 2]> {
        let last = wide.checked_sub(1)?;
        let (g, shared) = (usize::from(g), usize::from(wide));
        let bearing = if g < shared {
            g * 4 + 2
        } else {
            shared * 4 + (g - shared) * 2
        };
        let advance = be16(hmtx, g.min(usize::from(last)) * 4)?;
        Some([advance, be16(hmtx, bearing)?])
    };

    let mut glyphs = glyf.get(..*places.last()? as usize)?.to_vec();
    let mut starts = places.clone();
    let mut metrics: Vec<[u16; 2]> = (0..own).map(metric).collect::<Option<_>>()?;
    for moved in list {
        glyphs.resize(glyphs.len().next_multiple_of(4), 0);
        *starts.last_mut()? = u32::try_from(glyphs.len()).ok()?;
        let source = outline(moved.glyph)?;
        let [right, up] = moved.by;
        let mut bearing = 0;
        if !source.is_empty() {
            let edge = |at: usize, by: i16| (be16(source, at)? as i16).checked_add(by);
            let [x0, y0] = [edge(2, right)?, edge(4, up)?];
            let [x1, y1] = [edge(6, right)?, edge(8, up)?];
            bearing = x0 as u16;
            let reach = reach([y0, y1], units_per_em);
            let to = |edge: i16| reach.unwrap_or(edge);
            let mut words = vec![-1, x0, y0.min(to(y0)), x1, y1.max(to(y1))];
            words.extend([MOVED_COMPONENT, moved.glyph as i16, right, up]);
            if let Some(y) = reach {
                words[5] |= MORE_COMPONENTS;
                words.extend([MOVED_COMPONENT, point as i16, x0, y]);
            }
            glyphs.extend(words.into_iter().flat_map(i16::to_be_bytes));
        }
        starts.push(u32::try_from(glyphs.len()).ok()?);
        let advance = if moved.takes_room {
            metric(moved.glyph)?[0]
        } else {
            least_room(units_per_em)
        };
        metrics.push([advance, bearing]);
    }
    glyphs.resize(glyphs.len().next_multiple_of(4), 0);
    *starts.last_mut()? = u32::try_from(glyphs.len()).ok()?;
    glyphs.extend(POINT);
    starts.push(u32::try_from(glyphs.len()).ok()?);
    metrics.push([0, 0]);

    let put = |table: &mut Vec<u8>, at: usize, value: u16| {
        let place = table.get_mut(at..at + 2)?;
        place.copy_from_slice(&value.to_be_bytes());
        Some(())
    };
    put(&mut head, 50, 1)?;
    put(&mut hhea, 34, count)?;
    /* What a rasterizer makes room for: the point, and one more level of
    components. */
    let most = |a: usize, b: usize| Some(be16(&maxp, a)?.max(be16(&maxp, b)?).saturating_add(1));
    let (points, contours) = (most(6, 14)?, most(8, 16)?);
    let (elements, depth) = (be16(&maxp, 28)?.max(2), be16(&maxp, 30)?.saturating_add(1));
    for (at, value) in [
        (4, count),
        (14, points),
        (16, contours),
        (28, elements),
        (30, depth),
    ] {
        put(&mut maxp, at, value)?;
    }
    let loca: Vec<u8> = starts.into_iter().flat_map(u32::to_be_bytes).collect();
    let hmtx: Vec<u8> = metrics
        .into_iter()
        .flatten()
        .flat_map(u16::to_be_bytes)
        .collect();
    /* The names of the glyphs: a table with names has to name them all. */
    let mut post = table(b"post")?.get(..32)?.to_vec();
    post[..4].copy_from_slice(&[0, 3, 0, 0]);
    with_tables(
        data,
        &[
            (*b"glyf", glyphs),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"post", post),
        ],
    )
}
