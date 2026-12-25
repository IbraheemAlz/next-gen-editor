//! Issue #797 — one glyph that draws several right-to-left letters, written so
//! that every reader finds these letters in their order.
//!
//! Noto Naskh Arabic (the Arabic of Arial, Calibri and Times New Roman here)
//! draws the لله of الله as ONE glyph. A `/ToUnicode` entry of three letters
//! holds them in reading order. But a reader collects a line from left to right
//! and then turns a right-to-left one round letter by letter, the letters of one
//! code with it: PDFium (Chrome, Edge), pdf.js (Firefox), poppler and MuPDF all
//! found, copied and read out اهلل. Word's own files have that fault with لا.
//!
//! So such a glyph gets one code for each letter. Its own code stands for its
//! LAST letter, the leftmost, and is as wide as one letter's share of the glyph;
//! the other letters stand to the right of it, each in its own share, as
//! invisible text (rendering mode 3, the text layer of a scanned page). No code
//! means more than one letter then, and none starts before the last one ends,
//! which is where poppler and pdf.js cut a word. A vowel sign stands in front of
//! its own letter's code.
//!
//! The narrower advance goes into `/W` and into the embedded program alike
//! (PDF/A compares them); every glyph has a text matrix of its own, so nothing
//! moves on the page. A CFF program keeps its advances inside the outlines: such
//! a face is left as it is, and so is a glyph whose letters have no glyphs of
//! their own.

use crate::font_program::{Outlines, sfnt_range};
use crate::moved_glyphs::{self, Lender};
use crate::text_map::{Cluster, Piece, UnicodeMap, is_vowel_sign, logical, shows};
use layout::{PositionedGlyph, VisualRun};
use rustybuzz::ttf_parser::GlyphId;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use text_pipeline::{FontStack, LoadedFont, ShapingDirection, first_strong_direction};

/// The glyphs of one face that are cut up into their letters, by glyph id.
pub(crate) type FaceSlots = BTreeMap<u16, Slots>;

/// How one glyph is cut up.
#[derive(Debug, Clone)]
pub(crate) struct Slots {
    /// Its letters in reading order, each with the glyph that stands for it and
    /// that glyph's advance in font units.
    letters: Vec<(char, u16, u16)>,
    /// One letter's share of the glyph's own advance, in font units.
    share: u16,
    units_per_em: u16,
}

/// Cut up every glyph of `maps` that stands for several right-to-left letters:
/// it keeps the last of them alone, and each letter's own glyph decodes to it.
/// The maps of a document without such a glyph stay as they are.
pub(crate) fn cut_up(
    maps: &mut HashMap<String, UnicodeMap>,
    fonts: &FontStack,
) -> HashMap<String, FaceSlots> {
    let mut out: HashMap<String, FaceSlots> = HashMap::new();
    for (font, map) in maps.iter_mut() {
        let shared: Vec<(u16, Vec<char>)> = map
            .iter()
            .filter(|(_, text)| text.len() > 1 && text.iter().all(|&c| is_rtl_letter(c)))
            .map(|(&gid, text)| (gid, text.clone()))
            .collect();
        let Some(face) = fonts.face(font).filter(|_| !shared.is_empty()) else {
            continue;
        };
        for (gid, text) in shared {
            let Some(slots) = slots_of(face, map, gid, &text) else {
                continue;
            };
            for &(letter, own, _) in &slots.letters {
                map.insert(own, vec![letter]);
            }
            map.insert(gid, text[text.len() - 1..].to_vec());
            out.entry(font.clone()).or_default().insert(gid, slots);
        }
    }
    out
}

fn is_rtl_letter(c: char) -> bool {
    first_strong_direction(c.encode_utf8(&mut [0; 4])) == Some(ShapingDirection::Rtl)
}

/// How `gid`, which stands for `text`, is cut up; `None` where it cannot be: no
/// advance to share, or a letter without a glyph that is free to stand for it.
fn slots_of(face: &LoadedFont, map: &UnicodeMap, gid: u16, text: &[char]) -> Option<Slots> {
    if Outlines::detect(face.data()) != Outlines::TrueType {
        return None;
    }
    let share = advance(face, gid)? / u16::try_from(text.len()).ok()?;
    let letters: Vec<(char, u16, u16)> = text
        .iter()
        .map(|&c| {
            let own = face.glyph_id(c).filter(|&own| own != gid)?;
            let free = map.get(&own).is_none_or(|decode| decode == &[c]);
            let wide = advance(face, own).filter(|&w| w > 0)?;
            free.then_some((c, own, wide))
        })
        .collect::<Option<_>>()?;
    (share > 0).then_some(Slots {
        letters,
        share,
        units_per_em: face.units_per_em(),
    })
}

/// The advance the file says for `gid`, where it has a place of its own there
/// (the last glyphs of a face may share one). In the file made of a variable
/// font each has.
fn advance(face: &LoadedFont, gid: u16) -> Option<u16> {
    if !face.stands_in_its_file() {
        return face.face_rustybuzz().glyph_hor_advance(GlyphId(gid));
    }
    let at = advance_at(face.data(), gid)?;
    let units = face.data().get(at..at + 2)?;
    Some(u16::from_be_bytes([units[0], units[1]]))
}

/// Where in the file the advance of `gid` stands.
fn advance_at(data: &[u8], gid: u16) -> Option<usize> {
    let hhea = data.get(sfnt_range(data, *b"hhea")?)?;
    let own = hhea.get(34..36)?;
    let hmtx = sfnt_range(data, *b"hmtx")?;
    let at = hmtx.start + usize::from(gid) * 4;
    (gid < u16::from_be_bytes([own[0], own[1]]) && at + 2 <= hmtx.end).then_some(at)
}

/// `face`'s file as it is embedded: every glyph that is cut up is as wide as
/// one share. For a style of a variable font it is a file of that style with the
/// outlines of the glyphs `shown` (issue #1329); `None` where none can be made.
pub(crate) fn embedded_data<'a>(
    face: &'a LoadedFont,
    slots: Option<&FaceSlots>,
    shown: Option<&BTreeSet<u16>>,
) -> Option<Cow<'a, [u8]>> {
    let mut data = match face.stands_in_its_file() {
        true => Cow::Borrowed(face.data()),
        false => Cow::Owned(face.still_file(shown)?),
    };
    for (&gid, s) in slots.into_iter().flatten() {
        if let Some(at) = advance_at(&data, gid) {
            data.to_mut()[at..at + 2].copy_from_slice(&s.share.to_be_bytes());
        }
    }
    Some(data)
}

/// The advances of `face` in 1000 units to the em, as [`embedded_data`] has them.
pub(crate) fn widths_em1000(face: &LoadedFont, slots: Option<&FaceSlots>) -> Vec<f32> {
    let mut widths = face.widths_em1000();
    for (&gid, s) in slots.into_iter().flatten() {
        if let Some(w) = widths.get_mut(usize::from(gid)) {
            *w = (s.em(s.share) * 1000.0).round();
        }
    }
    widths
}

/// The advance glyph `gid` has as it is embedded, where it is cut up.
pub(crate) fn share(slots: Option<&FaceSlots>, gid: u16) -> Option<u16> {
    slots?.get(&gid).map(|s| s.share)
}

/// Cluster `c` of `run`, cut up: its codes from left to right, each letter
/// behind its vowel signs. The first letter shows the glyph; every other is
/// invisible, and so many times narrower than its own glyph. The strokes that
/// draw a justified line out in front of the glyph are shown by a code that
/// reads as the letter they lead to. `None` for a cluster that is not exactly
/// one such glyph, its strokes and its signs.
pub(crate) fn of(
    run: &VisualRun,
    c: &Cluster<'_>,
    slots: Option<&FaceSlots>,
    from: Option<&Lender<'_>>,
) -> Option<Vec<Piece>> {
    let slots = slots.filter(|_| run.direction == ShapingDirection::Rtl)?;
    let decodes = from.and_then(|from| from.decodes);
    let mut shown = logical(run, c.glyphs.clone())
        .filter(|g| shows(g))
        .peekable();
    let mut strokes = Vec::new();
    while let Some(stroke) = shown.next_if(|g| g.synthetic) {
        strokes.push(stroke);
    }
    let whole = shown.next()?;
    let cut = slots.get(&whole.id)?;
    let (mut letters, mut signs) = (Vec::new(), Vec::new());
    for ch in c.text.as_deref()?.chars() {
        if is_vowel_sign(ch) {
            signs.push((ch, letters.len().checked_sub(1)?));
        } else {
            letters.push(ch);
        }
    }
    if !letters.iter().eq(cut.letters.iter().map(|l| &l.0)) {
        return None;
    }
    let mut signs = signs.as_slice();
    let mut signs_of = vec![Vec::new(); letters.len()];
    for glyph in shown {
        let drawn = decodes?.get(&glyph.id).filter(|_| glyph.x_advance == 0.0)?;
        let (own, others) = signs.split_at_checked(drawn.len())?;
        let letter = own.first()?.1;
        if own.iter().any(|(c, l)| *l != letter || !drawn.contains(c)) {
            return None;
        }
        signs_of[letter].push(glyph);
        signs = others;
    }
    if !signs.is_empty() {
        return None;
    }
    let share = cut.em(cut.share) * run.attrs.px_size * run.attrs.fx.x_scale;
    let mut out = Vec::new();
    let mut left = 0.0;
    for (at, (&(_, own, wide), signs)) in cut.letters.iter().zip(signs_of).rev().enumerate() {
        for sign in signs.into_iter().rev() {
            let x_offset = sign.x_offset - left;
            out.push(Piece::of(PositionedGlyph {
                x_offset,
                ..sign.clone()
            }));
        }
        let first = at + 1 == letters.len();
        if first && !strokes.is_empty() {
            let room = whole.x_advance - left;
            out.push(moved_glyphs::strokes(
                run, &strokes, room, letters[0], from?,
            )?);
            break;
        }
        let mut letter = whole.clone();
        letter.x_advance = match first {
            true => whole.x_advance - left,
            false => share,
        };
        let mut narrow = None;
        if at > 0 {
            letter.id = own;
            narrow = Some(f32::from(cut.share) / f32::from(wide));
        }
        out.push(Piece {
            narrow,
            ..Piece::of(letter)
        });
        left += share;
    }
    /* The glyph of condensed text begins left of the pen: so do the signs in
    front of it, or they would stand behind the letter's code (issue #1504). */
    let ahead = whole.x_offset.min(0.0);
    if ahead < 0.0 && strokes.is_empty() {
        for piece in &mut out {
            piece.glyph.x_offset -= ahead;
        }
        let first = &mut out.first_mut()?.glyph;
        first.x_offset += ahead;
        first.x_advance += ahead;
        out.last_mut()?.glyph.x_advance -= ahead;
    }
    Some(out)
}

impl Slots {
    fn em(&self, units: u16) -> f32 {
        f32::from(units) / f32::from(self.units_per_em)
    }
}
