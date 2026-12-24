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
//! which is where poppler and pdf.js cut a word.
//!
//! The narrower advance goes into `/W` and into the embedded program alike
//! (PDF/A compares them); every glyph has a text matrix of its own, so nothing
//! moves on the page. A CFF program keeps its advances inside the outlines: such
//! a face is left as it is, and so is a glyph whose letters have no glyphs of
//! their own.

use crate::FontObj;
use crate::font_program::{Outlines, sfnt_range};
use crate::text_map::{Cluster, UnicodeMap, shows};
use layout::VisualRun;
use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Str};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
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
/// (the last glyphs of a face may share one).
fn advance(face: &LoadedFont, gid: u16) -> Option<u16> {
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
/// one share.
pub(crate) fn embedded_data<'a>(face: &'a LoadedFont, slots: Option<&FaceSlots>) -> Cow<'a, [u8]> {
    let mut data = Cow::Borrowed(face.data());
    for (&gid, s) in slots.into_iter().flatten() {
        if let Some(at) = advance_at(face.data(), gid) {
            data.to_mut()[at..at + 2].copy_from_slice(&s.share.to_be_bytes());
        }
    }
    data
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

/// How cluster `c` of `run` is cut up: its one glyph shows exactly the letters
/// it was cut up into.
pub(crate) fn of<'a>(
    run: &VisualRun,
    c: &Cluster<'_>,
    slots: Option<&'a FaceSlots>,
) -> Option<&'a Slots> {
    let slots = slots.filter(|_| run.direction == ShapingDirection::Rtl)?;
    let mut shown = run.glyphs[c.glyphs.clone()].iter().filter(|g| shows(g));
    let found = slots.get(&shown.next()?.id)?;
    let letters = found.letters.iter().map(|l| l.0);
    (shown.next().is_none() && c.text.as_deref()?.chars().eq(letters)).then_some(found)
}

impl Slots {
    fn em(&self, units: u16) -> f32 {
        f32::from(units) / f32::from(self.units_per_em)
    }

    /// Show the letters in front of the last one, invisibly, to the right of the
    /// glyph's own code at `x`, `y`. `size` is the run's size with its horizontal
    /// scale. The caller sets its rendering mode again.
    pub(crate) fn show_others(
        &self,
        content: &mut Content,
        fo: &FontObj,
        size: [f32; 2],
        [x, y]: [f32; 2],
    ) {
        let [px, scale] = size;
        content.set_text_rendering_mode(TextRenderingMode::Invisible);
        let mut at = x;
        for &(_, own, wide) in self.letters.iter().rev().skip(1) {
            at += self.em(self.share) * px * scale;
            let narrow = f32::from(self.share) / f32::from(wide) * scale;
            content.set_text_matrix([narrow, 0.0, 0.0, 1.0, at, y]);
            content.show(Str(&fo.show_code(own).to_be_bytes()));
        }
    }
}
