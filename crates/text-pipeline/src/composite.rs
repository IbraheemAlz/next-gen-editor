//! Issue #1435 — letters made of letters.
//!
//! A TrueType letter can be made of others (an Ä of an A and two dots), and
//! those of others again. Whoever reads an outline follows them 32 deep and
//! does not count them: of 33 letters, each made twice of the next, the first
//! takes 2^33 letters to read, in 2 KB of a font a document may bring along. So
//! every letter is counted, once, when a font is parsed, and a font with one
//! past the limits is not taken.

use rustybuzz::ttf_parser::{Face, Tag};

/// The most letters that are read for one: itself, and each it is made of as
/// often as it stands there. Of 387 fonts looked at none has more than 35.
const MAX_LETTERS: u32 = 256;
/// The most letters inside one another; those fonts have up to 6.
const MAX_DEPTH: u32 = 16;

/// What was counted of a letter, itself with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    letters: u32,
    depth: u32,
}

/// Whether every letter of `face` stays within the limits. One without `glyf`
/// has no letters made of letters.
pub(crate) fn letters_end(face: &Face<'_>) -> bool {
    counted(face).is_some()
}

/// Every letter of `face`; `None` when one of them is past the limits.
fn counted(face: &Face<'_>) -> Option<Vec<Option<Made>>> {
    let Some(files) = LetterFiles::of(face) else {
        return Some(Vec::new());
    };
    let letters = face.number_of_glyphs();
    let mut count = Count {
        files,
        made: vec![None; usize::from(letters)],
    };
    for letter in 0..letters {
        count.of(letter, 0)?;
    }
    Some(count.made)
}

/// What `glyf` holds of each letter.
pub(crate) struct LetterFiles<'f> {
    glyf: &'f [u8],
    loca: &'f [u8],
    /// The places in `loca` have 32 bits.
    long: bool,
}

impl<'f> LetterFiles<'f> {
    pub(crate) fn of(face: &Face<'f>) -> Option<Self> {
        let table = |tag: &[u8; 4]| face.raw_face().table(Tag::from_bytes(tag));
        Some(Self {
            glyf: table(b"glyf")?,
            loca: table(b"loca")?,
            long: table(b"head").and_then(|head| word(head, 50)) == Some(1),
        })
    }

    pub(crate) fn get(&self, letter: usize) -> Option<&'f [u8]> {
        let place = |i: usize| {
            if self.long {
                let place = self.loca.get(4 * i..4 * i + 4)?.try_into().ok()?;
                Some(u32::from_be_bytes(place) as usize)
            } else {
                Some(2 * usize::from(word(self.loca, 2 * i)?))
            }
        };
        self.glyf.get(place(letter)?..place(letter + 1)?)
    }
}

struct Count<'f> {
    files: LetterFiles<'f>,
    /// By letter, once it is counted.
    made: Vec<Option<Made>>,
}

impl Count<'_> {
    /// `letter`, with `around` letters around it. `None` past the limits; one
    /// inside itself gets there as well.
    fn of(&mut self, letter: u16, around: u32) -> Option<Made> {
        let mut made = Made {
            letters: 1,
            depth: 1,
        };
        let at = usize::from(letter);
        match self.made.get(at) {
            Some(None) => {}
            Some(counted) => return *counted,
            /* The font has no such letter: nothing is read. */
            None => return Some(made),
        }
        if around == MAX_DEPTH {
            return None;
        }
        for part in parts(self.files.get(at).unwrap_or_default())? {
            let part = self.of(part, around + 1)?;
            made.letters += part.letters;
            made.depth = made.depth.max(part.depth + 1);
            if made.letters > MAX_LETTERS || made.depth > MAX_DEPTH {
                return None;
            }
        }
        self.made[at] = Some(made);
        Some(made)
    }
}

/// The letters the one in `file` is made of, none for one with contours of its
/// own; `None` for more than the limit.
pub(crate) fn parts(file: &[u8]) -> Option<Vec<u16>> {
    const PLACE_IN_WORDS: u16 = 0x01;
    const SCALE: u16 = 0x08;
    const MORE: u16 = 0x20;
    const TWO_SCALES: u16 = 0x40;
    const MATRIX: u16 = 0x80;
    let mut parts = Vec::new();
    /* The number of its contours is below zero. */
    if file.first().is_none_or(|byte| byte & 0x80 == 0) {
        return Some(parts);
    }
    /* Behind that number and its box. */
    let mut at = 10;
    while let (Some(flags), Some(letter)) = (word(file, at), word(file, at + 2)) {
        parts.push(letter);
        if parts.len() > MAX_LETTERS as usize {
            return None;
        }
        if flags & MORE == 0 {
            break;
        }
        at += 4 + if flags & PLACE_IN_WORDS == 0 { 2 } else { 4 };
        at += match flags & (SCALE | TWO_SCALES | MATRIX) {
            0 => 0,
            SCALE => 2,
            TWO_SCALES => 4,
            MATRIX => 8,
            /* Only one may be there. Each reader believes another one, and goes
            on at another place. */
            _ => return None,
        };
    }
    Some(parts)
}

/// The big-endian number at `at`.
pub(crate) fn word(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

#[cfg(test)]
#[path = "composite_tests.rs"]
mod tests;
