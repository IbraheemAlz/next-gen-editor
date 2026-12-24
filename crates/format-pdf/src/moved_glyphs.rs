//! Issue #797 — every glyph of a line stands ON the line, where the one before
//! it ended, so that a reader takes the line for one.
//!
//! An Arabic vowel sign takes no room: it is drawn above or below its letter,
//! and Amiri lifts whole letters to join them. Written at the place of its ink,
//! such a glyph has a baseline of its own. PDFium (Chrome, Edge) begins a new
//! line there: one tanween cut its line in three, a vocalised verse fell into
//! single letters, and nothing in it was found or copied in order. A sign to the
//! right of where its letter starts was read behind that letter's neighbour. The
//! alef of a لا in Noto Naskh takes no room on the line, and pdf.js (Firefox) read
//! a space inside it.
//!
//! So the way from the pen to the ink goes into the glyph: the embedded program
//! gets one more glyph for it, a composite of one moved component (OpenType
//! `glyf`, "Composite Glyph Table"), with the room the line gives it (hardly any,
//! or the glyph's own). The ink stays where it was, the code stands at the pen,
//! on the baseline. A CFF program has no such glyphs, and a face that is embedded
//! whole gets none: there everything is written at the place of its ink.
//!
//! In the same way a right-to-left letter that several glyphs draw gets ONE that
//! draws them all ([`joined`]): the lam of لك in Amiri, the Arabic face of a new
//! document, or a letter with a stroke that fills the line. An `/ActualText` says
//! what such glyphs mean, but Firefox does not read it, and cuts the line there:
//! the pieces were copied in the wrong order. A joiner and a no-break space, which
//! the glyph of the space draws, are such letters too.
//!
//! And a letter that has much more or less room on the line than of its own gets
//! one with that room: spaced out text, or the ز in front of a ي and the ك whose
//! arm lies over the letter before it, in Amiri. Every reader takes the gap for a
//! space ("وزير" was not found), and Firefox cuts the line where the next letter
//! begins far inside this one ("شركة").

use crate::font_program::{Outlines, be16, be32, sfnt_table, with_tables};
use crate::text_map::{Cluster, Piece, UnicodeMap, is_vowel_sign, shows};
use crate::{FAUX_ITALIC_SHEAR, FontObj};
use layout::{PositionedGlyph, VisualRun};
use rustybuzz::ttf_parser::GlyphId;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use text_pipeline::{LoadedFont, ShapingDirection};

/// A glyph the embedded program gets.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Moved {
    /// What it draws: glyphs of the face, and how far each stands from the pen
    /// in font units (to the right, up). Never empty.
    parts: Vec<(u16, [i16; 2])>,
    room: Room,
    /// The character it reads as; `None` for what its one part does.
    reads: Option<char>,
}

/// The room a glyph takes on the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Room {
    None,
    /// As much as its one part.
    Own,
    /// This much, in font units.
    Wide(u16),
}

/// The moved glyphs of one face: their ids follow the face's own.
#[derive(Debug, Default)]
pub(crate) struct MovedGlyphs {
    ids: BTreeMap<Moved, u16>,
    in_order: Vec<Moved>,
    /// From where to where the glyphs asked about reach.
    heights: HashMap<u16, [i16; 2]>,
    off: bool,
}

/// How far a glyph `right` and `up` from the pen (px) is from it in font units;
/// `None` for one too far away.
fn way(run: &VisualRun, face: &LoadedFont, [right, up]: [f32; 2]) -> Option<[i16; 2]> {
    let em = f32::from(face.units_per_em()) / run.attrs.px_size;
    let up = up * em;
    let slant = if run.attrs.faux_italic {
        FAUX_ITALIC_SHEAR
    } else {
        0.0
    };
    let right = right * em / run.attrs.fx.x_scale - slant * up;
    let units = |v: f32| {
        let v = v.round();
        (v.abs() <= f32::from(i16::MAX)).then_some(v as i16)
    };
    Some([units(right)?, units(up)?])
}

/// The room `wide` pixels are, in font units.
fn room_of(run: &VisualRun, face: &LoadedFont, wide: f32) -> Option<Room> {
    let em = f32::from(face.units_per_em()) / run.attrs.px_size;
    let units = (wide * em / run.attrs.fx.x_scale).round();
    match units {
        _ if units <= 0.0 => Some(Room::None),
        _ if units <= f32::from(i16::MAX) => Some(Room::Wide(units as u16)),
        _ => None,
    }
}

/// The code to show `glyph` of `run` with at the pen, on the baseline; `None`
/// for one that stands there already, or that `face` cannot have moved.
pub(crate) fn code(
    run: &VisualRun,
    glyph: &PositionedGlyph,
    face: &LoadedFont,
    fo: &FontObj,
) -> Option<u16> {
    let (file, id) = (face.face_rustybuzz(), GlyphId(glyph.id));
    let own = file.glyph_hor_advance(id).unwrap_or(0);
    /* Kerning as Latin text has it is nothing to a reader. */
    let em = face.units_per_em();
    let usual = own.saturating_sub(em / 6)..=own.saturating_add(em / 20);
    let room = match room_of(run, face, glyph.x_advance)? {
        Room::Wide(wide) if usual.contains(&wide) => Room::Own,
        room => room,
    };
    let mut all = fo.moved.borrow_mut();
    if all.off {
        return None;
    }
    let hangs =
        run.direction == ShapingDirection::Rtl && all.hangs(glyph.id, face, run.attrs.px_size);
    if room == Room::Own && glyph.y_offset == 0.0 && !hangs {
        return None;
    }
    let by = way(run, face, [glyph.x_offset, glyph.y_offset])?;
    /* Nothing to draw: a joiner has no width, and a space may be as wide as it
    likes. */
    let empty = || file.glyph_bounding_box(id).is_none();
    let as_it_is = match room {
        Room::None => by == [0, 0] && own == 0 && empty(),
        Room::Own => by == [0, 0] && !hangs,
        Room::Wide(_) => empty(),
    };
    if as_it_is {
        return None;
    }
    let moved = Moved {
        parts: vec![(glyph.id, by)],
        room,
        reads: None,
    };
    let id = all.id_of(moved, face)?;
    Some(fo.show_code(id))
}

/// Cluster `c` of a right-to-left `run`, whose glyphs do not spell it, as codes
/// that do, from left to right: its vowel signs, then one code that draws all the
/// rest and reads as the letter. `None` where that cannot be: it is more than one
/// letter, or `face` cannot have such a glyph.
pub(crate) fn joined(
    run: &VisualRun,
    c: &Cluster<'_>,
    face: &LoadedFont,
    fo: &FontObj,
    decodes: Option<&UnicodeMap>,
) -> Option<Vec<Piece>> {
    if run.direction != ShapingDirection::Rtl || fo.moved.borrow().off {
        return None;
    }
    let mut letters: Vec<char> = c.text.as_deref()?.chars().collect();
    let (mut pieces, mut parts) = (Vec::new(), Vec::new());
    let (mut pen, mut stands_for) = (0.0, None);
    for glyph in &run.glyphs[c.glyphs.clone()] {
        let at = pen + glyph.x_offset;
        pen += glyph.x_advance;
        if !shows(glyph) {
            continue;
        }
        let sign = decodes
            .and_then(|map| map.get(&glyph.id))
            .filter(|read| glyph.x_advance == 0.0 && read.iter().all(|&c| is_vowel_sign(c)));
        let Some(sign) = sign else {
            parts.push((glyph.id, way(run, face, [at, glyph.y_offset])?));
            stands_for.get_or_insert(glyph);
            continue;
        };
        for read in sign {
            let place = letters.iter().position(|c| c == read)?;
            letters.remove(place);
        }
        pieces.push(Piece::of(PositionedGlyph {
            x_offset: at,
            ..glyph.clone()
        }));
    }
    let &[letter] = letters.as_slice() else {
        return None;
    };
    let glyph = stands_for?;
    let room = match room_of(run, face, pen)? {
        /* A space may be as wide as the line needs it. */
        Room::Wide(_) if parts == [(glyph.id, [0, 0])] => Room::Own,
        room => room,
    };
    let moved = Moved {
        parts,
        room,
        reads: Some(letter),
    };
    let id = fo.moved.borrow_mut().id_of(moved, face)?;
    pieces.push(Piece {
        code: Some(fo.show_code(id)),
        ..Piece::of(PositionedGlyph {
            x_advance: pen,
            x_offset: 0.0,
            y_offset: 0.0,
            ..glyph.clone()
        })
    });
    Some(pieces)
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

    /// The glyphs of the face that the moved ones draw.
    pub(crate) fn parts(&self) -> impl Iterator<Item = u16> {
        let parts = self.in_order.iter().flat_map(|moved| &moved.parts);
        parts.map(|&(glyph, _)| glyph)
    }

    /// Whether PDFium takes `glyph` for a line of its own ([`reach`]) where it
    /// stands: Amiri draws the first letter of محمد high above the line.
    fn hangs(&mut self, glyph: u16, face: &LoadedFont, px_size: f32) -> bool {
        let edges = self.heights.entry(glyph).or_insert_with(|| {
            let ink = face.face_rustybuzz().glyph_bounding_box(GlyphId(glyph));
            ink.map_or([0, 0], |ink| [ink.y_min, ink.y_max])
        });
        let em = face.units_per_em();
        let tall = (f32::from(edges[1]) - f32::from(edges[0])) * px_size / f32::from(em);
        tall > 4.5 && reach(*edges, em).is_some()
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
        self.ids.insert(moved.clone(), id);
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

    /// `map` with the moved glyphs: each reads like the one it is made of, or as
    /// it says.
    pub(crate) fn decodes<'a>(&self, map: Option<&'a UnicodeMap>) -> Option<Cow<'a, UnicodeMap>> {
        let map = map?;
        if self.in_order.is_empty() {
            return Some(Cow::Borrowed(map));
        }
        let mut all = map.clone();
        for (moved, &id) in &self.ids {
            let own = || map.get(&moved.parts[0].0).cloned();
            if let Some(text) = moved.reads.map(|c| vec![c]).or_else(own) {
                all.insert(id, text);
            }
        }
        Some(Cow::Owned(all))
    }

    /// The advances of the face, `own` (1000 units to the em), with those of the
    /// moved glyphs.
    pub(crate) fn widths(&self, mut own: Vec<f32>, units_per_em: u16) -> Vec<f32> {
        let em1000 = |units: u16| f32::from(units) * 1000.0 / f32::from(units_per_em);
        for moved in &self.in_order {
            let part = usize::from(moved.parts[0].0);
            own.push(match moved.room {
                Room::None => em1000(least_room(units_per_em)),
                Room::Own => own.get(part).copied().unwrap_or(0.0),
                Room::Wide(units) => em1000(units),
            });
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
/// one is as high as any part of the other: a sign over a letter in a heading, or
/// a letter that the face itself draws high.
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
    let mut most_parts = 1;
    for moved in list {
        glyphs.resize(glyphs.len().next_multiple_of(4), 0);
        *starts.last_mut()? = u32::try_from(glyphs.len()).ok()?;
        let mut parts: Vec<[i16; 3]> = Vec::with_capacity(moved.parts.len() + 1);
        let mut edges: Option<[i16; 4]> = None;
        for &(glyph, [right, up]) in &moved.parts {
            let source = outline(glyph)?;
            if source.is_empty() {
                continue;
            }
            let edge = |at: usize, by: i16| (be16(source, at)? as i16).checked_add(by);
            let [x0, y0] = [edge(2, right)?, edge(4, up)?];
            let [x1, y1] = [edge(6, right)?, edge(8, up)?];
            let [a, b, c, d] = edges.unwrap_or([x0, y0, x1, y1]);
            edges = Some([x0.min(a), y0.min(b), x1.max(c), y1.max(d)]);
            parts.push([glyph as i16, right, up]);
        }
        let mut bearing = 0;
        if let Some([x0, y0, x1, y1]) = edges {
            bearing = x0 as u16;
            let reach = reach([y0, y1], units_per_em);
            let to = |edge: i16| reach.unwrap_or(edge);
            parts.extend(reach.map(|y| [point as i16, x0, y]));
            most_parts = most_parts.max(u16::try_from(parts.len()).ok()?);
            let mut words = vec![-1, x0, y0.min(to(y0)), x1, y1.max(to(y1))];
            for (left, part) in (0..parts.len()).rev().zip(&parts) {
                let more = if left > 0 { MORE_COMPONENTS } else { 0 };
                words.push(MOVED_COMPONENT | more);
                words.extend(part);
            }
            glyphs.extend(words.into_iter().flat_map(i16::to_be_bytes));
        }
        starts.push(u32::try_from(glyphs.len()).ok()?);
        let advance = match moved.room {
            Room::None => least_room(units_per_em),
            Room::Own => metric(moved.parts[0].0)?[0],
            Room::Wide(units) => units,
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
    /* What a rasterizer makes room for: the parts, the point, and one more level
    of components. */
    let most = |a: usize, b: usize| {
        let one = be16(&maxp, a)?.max(be16(&maxp, b)?);
        Some(one.saturating_mul(most_parts).saturating_add(1))
    };
    let (points, contours) = (most(6, 14)?, most(8, 16)?);
    let elements = be16(&maxp, 28)?.max(most_parts).max(2);
    let depth = be16(&maxp, 30)?.saturating_add(1);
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
