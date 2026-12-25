//! Issue #1329 — the styles inside a variable font.
//!
//! Such a font is one file with axes (`fvar`): its letters, their widths and
//! the measures of a line change along them (`gvar` or `CFF2`, `HVAR`, `MVAR`).
//! Its bold and its italic are places on the axis of weight and on that of
//! slant. Each is a face of its own here, a [`LoadedFont`] with an id of its
//! own that shares the bytes of the file. So the stack finds it as it finds a
//! bold FILE, and all that is kept by a face's id (measures, laid out lines,
//! masks) is kept apart without another rule. Plain text stands at weight 400,
//! wherever the file opens: Noto Sans SC opens in its thinnest.
//!
//! A document brings fonts along, so what the axes cost is looked at once, when
//! the font is parsed ([`varies`]). One past the limits is drawn as it opens,
//! and thickened, as every variable font was before.

use crate::composite::{LetterFiles, parts, word};
use crate::fonts::{FontId, LoadedFont};
use rustybuzz::Variation;
use rustybuzz::ttf_parser::{Face, Tag};

pub(crate) const WEIGHT: Tag = Tag::from_bytes(b"wght");
pub(crate) const ITALIC: Tag = Tag::from_bytes(b"ital");
pub(crate) const SLANT: Tag = Tag::from_bytes(b"slnt");

/// The weights of plain and of bold text, and from where on a face is bold.
const PLAIN_WEIGHT: f32 = 400.0;
pub(crate) const BOLD_WEIGHT: f32 = 700.0;
pub(crate) const BOLD_FROM: f32 = 600.0;
/// An italic leans as far as its axis goes, in degrees to the left as `fvar`
/// counts them, within this; less than the second is no italic.
const MOST_SLANT: f32 = -20.0;
const LEAST_SLANT: f32 = -4.0;

/// Where on the axes of its font a face stands.
#[derive(Debug, Clone, Default)]
pub(crate) struct Place {
    /// For each axis, as every table of the font counts it (-1 to 1 in 16384
    /// steps); empty where the file opens, and for a font without axes.
    pub(crate) coords: Vec<i16>,
    /// Degrees on the axis of slant.
    pub(crate) slant: f32,
    /// The id of the face it was made from, for one that no file was loaded as.
    pub(crate) style_of: Option<FontId>,
    /// Issue #1479 — the weight the name of its family says ("Cairo SemiBold"):
    /// this family has no other.
    pub(crate) named: Option<f32>,
}

/// The id of a family's face in that style, as `fonts.json` and the shell say it.
pub fn style_id(family: &str, bold: bool, italic: bool) -> FontId {
    let style = match (bold, italic) {
        (false, false) => "",
        (true, false) => ":bold",
        (false, true) => ":italic",
        (true, true) => ":bold-italic",
    };
    format!("{family}{style}")
}

impl LoadedFont {
    /// Where on the axes of a variable font the face stands, for whoever draws
    /// from [`Self::data`]: normalized, one number for each axis. Empty for a
    /// face the file shows without them.
    pub fn coords(&self) -> &[i16] {
        &self.place.coords
    }

    /// The face this one is another style of; `None` for one that a file was
    /// loaded as.
    pub fn style_of(&self) -> Option<&str> {
        self.place.style_of.as_deref()
    }

    /// The styles its axes hold beside its own, as faces for the stack. Their
    /// ids are those of [`style_id`] in the family the face's own id names.
    pub fn other_styles(&self) -> Vec<LoadedFont> {
        let own = (self.is_bold(), self.is_italic());
        let family = self.id().strip_suffix(&style_id("", own.0, own.1));
        let family = family.unwrap_or(self.id());
        [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .filter(|&style| style != own)
            .filter_map(|(bold, italic)| {
                let mut face = self.styled(bold, italic)?;
                face.place.style_of = Some(self.id().to_string());
                face.id = match self.place.named {
                    Some(_) => style_id(self.id(), false, italic),
                    None => style_id(family, bold, italic),
                };
                if face.id == self.id {
                    face.id.push_str(":regular");
                }
                Some(face)
            })
            .collect()
    }

    /// The face in the style of its place in a font table, or as near to it as
    /// the axes come; `None` for a font without any.
    pub(crate) fn nearest_style(&self, bold: bool, italic: bool) -> Option<LoadedFont> {
        let own = (self.is_bold(), self.is_italic());
        [(bold, italic), (bold, own.1), (own.0, italic), own]
            .into_iter()
            .find_map(|(bold, italic)| self.styled(bold, italic))
    }

    /// The same font at the place of that style; `None` where no axis leads
    /// there.
    pub(crate) fn styled(&self, bold: bool, italic: bool) -> Option<LoadedFont> {
        self.styled_at(self.place.named, bold, italic)
    }

    /// [`Self::styled`], in a family of the weight `named` alone.
    pub(crate) fn styled_at(
        &self,
        named: Option<f32>,
        bold: bool,
        italic: bool,
    ) -> Option<LoadedFont> {
        if !self.varies {
            return None;
        }
        let face = self.face_rustybuzz();
        let axis = |tag| face.variation_axes().into_iter().find(|a| a.tag == tag);
        let on = |axis: rustybuzz::ttf_parser::VariationAxis, value: f32| {
            value.max(axis.min_value).min(axis.max_value)
        };
        let (opens_bold, opens_italic) = self.opening_style();
        let mut place = Vec::new();
        let mut set = |tag, value| place.push(Variation { tag, value });

        let weight = match axis(WEIGHT) {
            Some(axis) => {
                let usual = if bold { BOLD_WEIGHT } else { PLAIN_WEIGHT };
                let weight = on(axis, named.unwrap_or(usual));
                set(WEIGHT, weight);
                ((weight >= BOLD_FROM) == bold).then_some(weight as u16)?
            }
            None => (opens_bold == bold).then_some(self.weight())?,
        };
        let mut slant = 0.0;
        let leans = match (axis(ITALIC), axis(SLANT)) {
            (None, None) => opens_italic,
            (upright, slope) => {
                let turned = upright.is_some_and(|axis| {
                    let value = on(axis, if italic { 1.0 } else { 0.0 });
                    set(ITALIC, value);
                    value > 0.5
                });
                let sloped = slope.is_some_and(|axis| {
                    slant = on(axis, if italic { MOST_SLANT } else { 0.0 });
                    set(SLANT, slant);
                    slant <= LEAST_SLANT
                });
                turned || sloped
            }
        };
        (leans == italic).then(|| {
            let mut face = self.at(&place, weight, italic, slant);
            face.place.named = named;
            face
        })
    }
}

/// What the measure `tag` of a line gains where `face` stands (`MVAR`), in font
/// units.
pub(crate) fn moved_metric(face: &Face<'_>, tag: &[u8; 4]) -> i32 {
    let table = face.tables().mvar;
    let gain =
        table.and_then(|t| t.metric_offset(Tag::from_bytes(tag), face.variation_coordinates()));
    gain.map_or(0, |units| units.round() as i32)
}

/// The most axes that are read (`ttf-parser` keeps no more places).
const MAX_AXES: u16 = 63;
/// The most regions that change one number.
const MAX_REGIONS: u16 = 1024;
/// The changes of a letter are read point by point: this many points for one
/// letter with all it is made of, and for all letters of the font. The fonts
/// looked at have up to 928, and 250 000.
const MAX_STEPS: u32 = 1 << 18;
const MAX_ALL_STEPS: u64 = 1 << 26;
/// A point without a change of its own is asked about among all the others
/// where the box of a letter is measured (`ttf-parser`): up to 110 000 there.
const MAX_BOX_STEPS: u64 = 1 << 22;
/// The most changes of one letter `ttf-parser` reads. Without `HVAR` the widths
/// come from them.
const MAX_CHANGES: u16 = 32;

/// Whether the axes of `face` are used: it has some that change its letters,
/// and none of its tables asks for work out of proportion.
pub(crate) fn varies(face: &Face<'_>) -> bool {
    let table = |tag: &[u8; 4]| face.raw_face().table(Tag::from_bytes(tag));
    let axes = face.variation_axes().len();
    if axes == 0 || axes > MAX_AXES {
        return false;
    }
    let store = |tag: &[u8; 4], place: &dyn Fn(&[u8]) -> Option<usize>| {
        let Some(table) = table(tag) else {
            return true;
        };
        match place(table) {
            None | Some(0) => true,
            Some(at) => table.get(at..).is_some_and(regions_end),
        }
    };
    let measured = store(b"HVAR", &|t| long(t, 4))
        && store(b"MVAR", &|t| Some(usize::from(word(t, 10)?)))
        && store(b"GDEF", &|t| match (word(t, 0)?, word(t, 2)?) {
            (1, 3..) => long(t, 14),
            _ => None,
        });
    measured
        && match (LetterFiles::of(face), table(b"gvar")) {
            (Some(files), Some(gvar)) => changes_end(face, &files, gvar).is_some(),
            _ => table(b"CFF2").is_some(),
        }
}

/// Whether every number an `ItemVariationStore` gives is made of few regions.
fn regions_end(store: &[u8]) -> bool {
    let all = || {
        let regions = long(store, 2)?;
        let known = word(store, regions.checked_add(2)?)?;
        for i in 0..usize::from(word(store, 6)?) {
            let data = store.get(long(store, 8 + 4 * i)?..)?;
            let (words, count) = (word(data, 2)? & 0x7fff, word(data, 4)?);
            let among = |i: u16| Some(word(data, 6 + 2 * usize::from(i))? < known);
            if count > MAX_REGIONS || words > count || !(0..count).all(|i| among(i) == Some(true)) {
                return None;
            }
        }
        Some(())
    };
    all().is_some()
}

/// `None` when a letter, or all of them together, has more points and changes
/// than the limits.
fn changes_end(face: &Face<'_>, files: &LetterFiles<'_>, gvar: &[u8]) -> Option<()> {
    let widths = face.tables().hvar.is_some();
    let long_places = word(gvar, 14)? & 1 == 1;
    let data = gvar.get(long(gvar, 16)?..)?;
    let known = word(gvar, 12)?;
    let changes = |letter: u16| -> Option<u16> {
        let place = |i: usize| match long_places {
            true => long(gvar, 20 + 4 * i),
            false => Some(2 * usize::from(word(gvar, 20 + 2 * i)?)),
        };
        let at = usize::from(letter);
        let (from, to) = (place(at)?, place(at + 1)?);
        match letter < known && from < to {
            true => Some(word(data.get(from..to)?, 0)? & 0x0fff),
            false => Some(0),
        }
    };
    let letters = face.number_of_glyphs();
    let mut own = Vec::with_capacity(usize::from(letters));
    for letter in 0..letters {
        let changes = changes(letter)?;
        if changes > MAX_CHANGES && !widths {
            return None;
        }
        let points = u64::from(points(files.get(usize::from(letter))));
        let steps = u64::from(changes) * points;
        if changes <= MAX_CHANGES && steps * points > MAX_BOX_STEPS {
            return None;
        }
        own.push(u32::try_from(steps).ok()?);
    }
    let mut steps = Steps {
        files,
        whole: vec![None; own.len()],
        own,
    };
    let mut all = 0;
    for letter in 0..letters {
        all += u64::from(steps.of(letter)?);
    }
    (all <= MAX_ALL_STEPS).then_some(())
}

/// The steps of a font's letters.
struct Steps<'a> {
    files: &'a LetterFiles<'a>,
    own: Vec<u32>,
    /// With those of the letters one is made of, once they are added up.
    whole: Vec<Option<u32>>,
}

impl Steps<'_> {
    /// `None` past the limit. How deep letters stand in one another was looked
    /// at before (`letters_end`).
    fn of(&mut self, letter: u16) -> Option<u32> {
        let at = usize::from(letter);
        match self.whole.get(at) {
            Some(None) => {}
            Some(known) => return *known,
            None => return Some(0),
        }
        let mut all = self.own[at];
        for part in parts(self.files.get(at).unwrap_or_default())? {
            all = all.saturating_add(self.of(part)?);
        }
        if all > MAX_STEPS {
            return None;
        }
        self.whole[at] = Some(all);
        Some(all)
    }
}

/// How many points a letter's changes are about: those of its outline or one
/// for each letter it is made of, and the four of its room.
fn points(file: Option<&[u8]>) -> u32 {
    let outline = || {
        let file = file?;
        let contours = word(file, 0)?;
        if contours & 0x8000 != 0 {
            return u32::try_from(parts(file)?.len()).ok();
        }
        let last = word(file, 8 + 2 * usize::from(contours))?;
        (contours > 0).then_some(u32::from(last) + 1)
    };
    outline().unwrap_or(0) + 4
}

pub(crate) fn long(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes) as usize)
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;
