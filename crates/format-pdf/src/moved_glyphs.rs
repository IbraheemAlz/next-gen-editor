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
//! begins far inside this one ("شركة"). In condensed text every letter gets one:
//! where it reaches into the space behind it Firefox finds too thin a gap, cuts
//! the line there too, and gives the words of a right-to-left one in the wrong
//! order (issue #1504).
//!
//! The last kind is a glyph of another face, drawn once more: a line has one font
//! ([`crate::line_font`]).

use crate::font_program::{Outlines, be16, be32, sfnt_table, with_tables};
use crate::letter_slots::{FaceSlots, share};
use crate::text_map::{Cluster, Piece, UnicodeMap, is_vowel_sign, shows};
use crate::{FAUX_ITALIC_SHEAR, FontObj};
use layout::{PositionedGlyph, VisualRun};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use text_pipeline::{LoadedFont, ShapingDirection};

/// A glyph the embedded program gets.
#[derive(Debug)]
enum Added {
    Moved(Moved),
    Taken(Taken),
}

/// Glyphs of the face, moved.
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

/// A glyph of another face, in the units of this one.
#[derive(Debug)]
struct Taken {
    /// Its entry in `glyf`; empty for one without ink.
    outline: Vec<u8>,
    points: u16,
    contours: u16,
    /// Where its ink begins, and its room on the line.
    left: i16,
    advance: u16,
    reads: Option<Vec<char>>,
}

/// The face a run is drawn with, where its line has the font of another.
pub(crate) struct Lender<'a> {
    pub(crate) font: &'a str,
    pub(crate) face: &'a LoadedFont,
    pub(crate) fo: &'a FontObj,
    pub(crate) decodes: Option<&'a UnicodeMap>,
    pub(crate) slots: Option<&'a FaceSlots>,
}

/// The glyphs one face gets: their ids follow the face's own.
#[derive(Debug, Default)]
pub(crate) struct MovedGlyphs {
    ids: BTreeMap<Moved, u16>,
    /// By font and glyph id there; `None` for one that cannot be taken.
    taken: HashMap<String, BTreeMap<u16, Option<u16>>>,
    /// Each with its id.
    in_order: Vec<(u16, Added)>,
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

/// The glyph of `face` to show for `glyph` of `run` at the pen, or `short` of it to
/// the right, on the baseline; `None` for one that stands there already, or that
/// `face` cannot have moved.
pub(crate) fn at_the_pen(
    run: &VisualRun,
    glyph: &PositionedGlyph,
    short: f32,
    face: &LoadedFont,
    fo: &FontObj,
) -> Option<u16> {
    let (file, id) = (face.face_rustybuzz(), GlyphId(glyph.id));
    let own = file.glyph_hor_advance(id).unwrap_or(0);
    /* Kerning as Latin text has it is nothing to a reader; beside a letter as
    narrow as a stacked hah of Amiri half a point is a space (issue #1504). */
    let em = face.units_per_em();
    let more = match own {
        0 => em / 20,
        _ => (em / 20).min(own / 3),
    };
    let usual = match run.attrs.fx.spacing_px < 0.0 {
        true => own..=own,
        false => own.saturating_sub(em / 6)..=own.saturating_add(more),
    };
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
    /* The letters of condensed text stand left of the pen, and so do kerned ones
    in spaced text; the alef of a لا, which takes no room, does not. */
    let ahead = run.direction == ShapingDirection::Rtl
        && run.attrs.fx.spacing_px != 0.0
        && glyph.x_offset < 0.0;
    if room == Room::Own && glyph.y_offset == 0.0 && !hangs && !ahead && short == 0.0 {
        return None;
    }
    let right = glyph.x_offset - glyph.x_advance.min(0.0) - short;
    let by = way(run, face, [right, glyph.y_offset])?;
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
    all.id_of(moved, face)
}

/// The `strokes` in front of a letter of a right-to-left `run`, in the order of
/// the text, as one glyph that reads as `letter`: they begin `room` to the right
/// of where it starts, and it reaches over them.
pub(crate) fn strokes(
    run: &VisualRun,
    strokes: &[&PositionedGlyph],
    room: f32,
    letter: char,
    from: &Lender<'_>,
) -> Option<Piece> {
    let mut pen = room;
    let mut parts = Vec::with_capacity(strokes.len());
    for stroke in strokes.iter().rev() {
        let at = [pen + stroke.x_offset, stroke.y_offset];
        parts.push((stroke.id, way(run, from.face, at)?));
        pen += stroke.x_advance;
    }
    let moved = Moved {
        parts,
        room: room_of(run, from.face, pen)?,
        reads: Some(letter),
    };
    let id = from.fo.moved.borrow_mut().id_of(moved, from.face)?;
    let glyph = PositionedGlyph {
        x_advance: pen,
        x_offset: 0.0,
        y_offset: 0.0,
        ..(*strokes.first()?).clone()
    };
    Some(Piece {
        id: Some(id),
        ..Piece::of(glyph)
    })
}

/// Cluster `c` of a right-to-left `run`, whose glyphs do not spell it, as glyphs
/// that do, from left to right: its vowel signs, then one that draws all the
/// rest and reads as the letter. Of several letters each behind the first that
/// has a glyph of its own keeps it: the alef of a لا with a stroke in front.
/// `None` where that cannot be: more than one letter is left, or `face` cannot
/// have such a glyph.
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
            let reads = decodes.and_then(|map| map.get(&glyph.id));
            let mut last = (0..letters.len())
                .rev()
                .filter(|&i| !is_vowel_sign(letters[i]));
            let last = last.next().filter(|_| last.next().is_some());
            let own = last.filter(|&i| reads.is_some_and(|read| read == &[letters[i]]));
            if let Some(own) = own.filter(|_| parts.is_empty() && !glyph.synthetic) {
                letters.remove(own);
                pieces.push(Piece {
                    id: at_the_pen(run, glyph, 0.0, face, fo),
                    ..Piece::of(glyph.clone())
                });
                pen = 0.0;
                continue;
            }
            parts.push((glyph.id, way(run, face, [at, glyph.y_offset])?));
            stands_for.get_or_insert(glyph);
            continue;
        };
        for read in sign {
            let place = letters.iter().position(|c| c == read)?;
            letters.remove(place);
        }
        /* The room it takes, if any, is in `pen`. */
        pieces.push(Piece::of(PositionedGlyph {
            x_offset: at,
            x_advance: 0.0,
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
        id: Some(id),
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
        self.taken.clear();
        self.in_order.clear();
    }

    /// The glyphs of the face that the moved ones draw. One taken of another face
    /// has its outline with it.
    pub(crate) fn parts(&self) -> impl Iterator<Item = u16> {
        let moved = self.in_order.iter().filter_map(|(_, added)| match added {
            Added::Moved(moved) => Some(&moved.parts),
            Added::Taken(_) => None,
        });
        moved.flatten().map(|&(glyph, _)| glyph)
    }

    /// Whether the program can take glyphs, and give its own to another.
    pub(crate) fn can_change(&self) -> bool {
        !self.off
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
        let id = self.next_id(face)?;
        self.ids.insert(moved.clone(), id);
        self.in_order.push((id, Added::Moved(moved)));
        Some(id)
    }

    fn next_id(&self, face: &LoadedFont) -> Option<u16> {
        let own = usize::from(face.face_rustybuzz().number_of_glyphs());
        /* The last id is not one of a glyph's. */
        let id = u16::try_from(own + self.in_order.len()).ok()?;
        (id != u16::MAX).then_some(id)
    }

    /// The glyph of `face`, whose glyphs these are, that draws, takes the room of
    /// and reads as glyph `id` of the face `from`; `None` where it cannot have one.
    pub(crate) fn take(&mut self, face: &LoadedFont, from: &Lender<'_>, id: u16) -> Option<u16> {
        if self.off {
            return None;
        }
        if let Some(known) = self.taken.get(from.font).and_then(|ids| ids.get(&id)) {
            return *known;
        }
        let glyph = Taken::of(from, id, face.units_per_em());
        let own = self.next_id(face).filter(|_| glyph.is_some());
        self.in_order.extend(own.zip(glyph.map(Added::Taken)));
        let ids = self.taken.entry(from.font.to_string()).or_default();
        ids.insert(id, own);
        own
    }

    /// What glyph `id` of `face`, moved or not, is made of.
    fn made_of(&self, id: u16, face: &LoadedFont) -> Option<Moved> {
        let own = face.face_rustybuzz().number_of_glyphs();
        let Some(at) = id.checked_sub(own) else {
            return Some(Moved {
                parts: vec![(id, [0, 0])],
                room: Room::Own,
                reads: None,
            });
        };
        match self.in_order.get(usize::from(at))? {
            (_, Added::Moved(moved)) => Some(moved.clone()),
            (_, Added::Taken(_)) => None,
        }
    }

    /// The room glyph `id` of `face`, one of these or its own, has in the file, in
    /// ems.
    pub(crate) fn room(&self, id: u16, face: &LoadedFont, slots: Option<&FaceSlots>) -> f32 {
        let em = face.units_per_em();
        let own = |id| {
            let units = share(slots, id);
            units.or_else(|| face.face_rustybuzz().glyph_hor_advance(GlyphId(id)))
        };
        let units = self.made_of(id, face).map(|made| match made.room {
            Room::None => least_room(em),
            Room::Own => own(made.parts[0].0).unwrap_or(0),
            Room::Wide(units) => units,
        });
        f32::from(units.unwrap_or(0)) / f32::from(em)
    }

    /// What names the subset beside the ids in it: two documents may move their
    /// glyphs differently.
    pub(crate) fn subset_name<'a>(&self, id: &'a str) -> Cow<'a, str> {
        if self.in_order.is_empty() {
            return Cow::Borrowed(id);
        }
        Cow::Owned(format!("{id}{:?}", self.in_order))
    }

    /// `map` with these glyphs: a moved one reads like the one it is made of, or as
    /// it says.
    pub(crate) fn decodes<'a>(&self, map: Option<&'a UnicodeMap>) -> Option<Cow<'a, UnicodeMap>> {
        let map = map?;
        if self.in_order.is_empty() {
            return Some(Cow::Borrowed(map));
        }
        let mut all = map.clone();
        for (id, added) in &self.in_order {
            let text = match added {
                Added::Moved(moved) => moved.text(Some(map)),
                Added::Taken(taken) => taken.reads.clone(),
            };
            all.extend(text.map(|text| (*id, text)));
        }
        Some(Cow::Owned(all))
    }

    /// The advances of the face, `own` (1000 units to the em), with those of
    /// these glyphs.
    pub(crate) fn widths(&self, mut own: Vec<f32>, units_per_em: u16) -> Vec<f32> {
        let em1000 = |units: u16| f32::from(units) * 1000.0 / f32::from(units_per_em);
        for (_, added) in &self.in_order {
            let moved = match added {
                Added::Moved(moved) => moved,
                Added::Taken(taken) => {
                    own.push(em1000(taken.advance));
                    continue;
                }
            };
            let part = usize::from(moved.parts[0].0);
            own.push(match moved.room {
                Room::None => em1000(least_room(units_per_em)),
                Room::Own => own.get(part).copied().unwrap_or(0.0),
                Room::Wide(units) => em1000(units),
            });
        }
        own
    }

    /// The font file `data` with these glyphs behind its own; as it is when
    /// there are none, `None` when it cannot take them.
    pub(crate) fn added_to<'a>(&self, data: Cow<'a, [u8]>) -> Option<Cow<'a, [u8]>> {
        if self.in_order.is_empty() {
            return Some(data);
        }
        with_glyphs(&data, &self.in_order).map(Cow::Owned)
    }
}

impl Moved {
    /// What it reads as, `map` being what the glyphs of its face do.
    fn text(&self, map: Option<&UnicodeMap>) -> Option<Vec<char>> {
        let part = || map?.get(&self.parts[0].0).cloned();
        self.reads.map(|c| vec![c]).or_else(part)
    }
}

impl Taken {
    /// Glyph `id` of `from`, moved there or not, in a face of `units_per_em`.
    fn of(from: &Lender<'_>, id: u16, units_per_em: u16) -> Option<Self> {
        let glyphs = from.fo.moved.borrow();
        let moved = glyphs.made_of(id, from.face).filter(|_| !glyphs.off)?;
        let file = from.face.face_rustybuzz();
        let scale = f32::from(units_per_em) / f32::from(from.face.units_per_em());
        let mut drawn = Drawing {
            scale,
            fits: true,
            ..Drawing::default()
        };
        for &(part, by) in &moved.parts {
            drawn.by = by.map(f32::from);
            /* `None` for a glyph without ink. */
            let _ = file.outline_glyph(GlyphId(part), &mut drawn);
        }
        let scaled = |units: u16| (f32::from(units) * scale).round() as u16;
        let part = moved.parts[0].0;
        let own = || {
            crate::letter_slots::share(from.slots, part)
                .or_else(|| file.glyph_hor_advance(GlyphId(part)))
        };
        let advance = match moved.room {
            Room::None => least_room(units_per_em),
            Room::Own => scaled(own()?),
            Room::Wide(units) => scaled(units),
        };
        /* A sign over a letter reaches down here too. */
        let as_it_is = moved.parts == [(id, [0, 0])];
        drawn.done(units_per_em, !as_it_is).map(|taken| Self {
            advance,
            reads: moved.text(from.decodes),
            ..taken
        })
    }
}

/// Glyphs of a face drawn as one glyph of points (OpenType `glyf`, "Simple Glyph
/// Description"), `scale` times as large.
#[derive(Default)]
struct Drawing {
    scale: f32,
    /// How far the glyph being drawn stands from the pen, in its own units.
    by: [f32; 2],
    /// Whether each is on the curve, and its place.
    points: Vec<(bool, [i16; 2])>,
    /// The points up to the end of each contour.
    ends: Vec<usize>,
    /// No point is too far away, and every curve is one of a `glyf` table.
    fits: bool,
}

impl Drawing {
    fn add(&mut self, on: bool, x: f32, y: f32) {
        let place = [x + self.by[0], y + self.by[1]].map(|v| (v * self.scale).round());
        /* The way from one point to the next is an `i16` too. */
        self.fits &= place.iter().all(|v| v.abs() < 16_000.0);
        self.points.push((on, place.map(|v| v as i16)));
    }

    /// `None` for a glyph that `glyf` cannot hold.
    fn done(mut self, units_per_em: u16, reaches: bool) -> Option<Taken> {
        let mut taken = Taken {
            outline: Vec::new(),
            points: 0,
            contours: 0,
            left: 0,
            advance: 0,
            reads: None,
        };
        let Some(&(_, first)) = self.points.first() else {
            return self.fits.then_some(taken);
        };
        let edges = |points: &[(bool, [i16; 2])]| {
            let grown = |[a, b, c, d]: [i16; 4], &(_, [x, y]): &(bool, [i16; 2])| {
                [a.min(x), b.min(y), c.max(x), d.max(y)]
            };
            let start = [first[0], first[1], first[0], first[1]];
            points.iter().fold(start, grown)
        };
        let [left, bottom, _, top] = edges(&self.points);
        if let Some(high) = reach([bottom, top], units_per_em).filter(|_| reaches) {
            self.points.push((true, [left, high]));
            self.ends.push(self.points.len());
        }
        taken.left = left;
        taken.points = u16::try_from(self.points.len()).ok()?;
        taken.contours = u16::try_from(self.ends.len()).ok().filter(|_| self.fits)?;
        let mut words = vec![i16::try_from(taken.contours).ok()?];
        words.extend(edges(&self.points));
        words.extend(self.ends.iter().map(|&end| (end - 1) as i16));
        /* No instructions. */
        words.push(0);
        let bytes = |words: Vec<i16>| words.into_iter().flat_map(i16::to_be_bytes);
        taken.outline.extend(bytes(words));
        taken
            .outline
            .extend(self.points.iter().map(|p| u8::from(p.0)));
        for axis in [0, 1] {
            let mut last = 0;
            let way = |&(_, place): &(bool, [i16; 2])| {
                place[axis] - std::mem::replace(&mut last, place[axis])
            };
            taken
                .outline
                .extend(bytes(self.points.iter().map(way).collect()));
        }
        Some(taken)
    }
}

impl OutlineBuilder for Drawing {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(true, x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(true, x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add(false, x1, y1);
        self.add(true, x, y);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.fits = false;
    }
    fn close(&mut self) {
        let start = self.ends.last().copied().unwrap_or(0);
        /* The last point is the first one again. */
        if self.points.len() > start + 1 && self.points.get(start) == self.points.last() {
            self.points.pop();
        }
        if self.points.len() > start {
            self.ends.push(self.points.len());
        }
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

fn with_glyphs(data: &[u8], list: &[(u16, Added)]) -> Option<Vec<u8>> {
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
    let [mut most_points, mut most_contours] = [be16(&maxp, 6)?, be16(&maxp, 8)?];
    for (_, added) in list {
        glyphs.resize(glyphs.len().next_multiple_of(4), 0);
        *starts.last_mut()? = u32::try_from(glyphs.len()).ok()?;
        let moved = match added {
            Added::Moved(moved) => moved,
            Added::Taken(taken) => {
                most_points = most_points.max(taken.points);
                most_contours = most_contours.max(taken.contours);
                glyphs.extend(&taken.outline);
                starts.push(u32::try_from(glyphs.len()).ok()?);
                metrics.push([taken.advance, taken.left as u16]);
                continue;
            }
        };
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
    let most = |one: u16, at: usize| {
        let one = one.max(be16(&maxp, at)?);
        Some(one.saturating_mul(most_parts).saturating_add(1))
    };
    let (points, contours) = (most(most_points, 10)?, most(most_contours, 12)?);
    let elements = be16(&maxp, 28)?.max(most_parts).max(2);
    let depth = be16(&maxp, 30)?.saturating_add(1);
    for (at, value) in [
        (4, count),
        (6, most_points),
        (8, most_contours),
        (10, points),
        (12, contours),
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
