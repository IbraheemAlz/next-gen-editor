//! Issue #1082 — Windows metafiles (WMF, EMF), played into the vector
//! vocabulary of the box tree.
//!
//! A metafile is a list of the calls that drew the picture: a pen is chosen, a
//! line goes from here to there. [`read`] runs them against a device context
//! of its own ([`canvas::Canvas`], shared by both formats) and keeps what they
//! paint, in paint order and in the picture's own units: paths, words, bitmaps
//! ([`Mark`]). Nothing is laid out and no pixel is decoded here: engine-wasm
//! fits the marks into the picture's frame and sets the words in the faces the
//! editor has. The records are those of [MS-WMF] and [MS-EMF]; what a record
//! does is documented with the Win32 function of its name.
//!
//! What is not understood is left out and the rest still shows: raster
//! operations that read what is already painted, glyphs without their
//! characters, clip shapes other than rectangles (their box counts), the
//! records of EMF+ (its files usually say everything a second time as EMF). A
//! picture of which nothing shows answers `None`.
//!
//! **Bounded**, whatever the file says: every record moves on in the file, and
//! what is kept is counted (the constants below).

mod canvas;
mod code_pages;
mod dib;
mod emf;
mod wmf;

#[cfg(test)]
mod tests;

use crate::boxes::{Point, Size};
use crate::vector::PathItem;
use engine::ImageBlob;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// What one picture may paint, all told; real ones stay far below. The rest of
/// a larger one is not shown.
pub const MAX_MARKS: usize = 50_000;
const MAX_SEGMENTS: usize = 400_000;
pub const MAX_WORDS: usize = 3_000;
/// Issue #1408 — the letters of all words together. Each becomes a glyph of 64
/// bytes every time the picture is drawn, and [`MAX_WORDS`] full lines, 16 KB of
/// a file, were 12 million. A page of a book has 3,000.
const MAX_LETTERS: usize = 200_000;
pub const MAX_BITMAPS: usize = 500;
/// Pixels of one bitmap, and of all of them.
const MAX_BITMAP_PIXELS: u64 = 8_000_000;
const MAX_PIXELS: u64 = 16_000_000;
/// What the file may hold on to: device contexts put aside, pens and brushes.
const MAX_SAVED: usize = 256;
const MAX_OBJECTS: usize = 65_536;
/// Records looked at.
const MAX_RECORDS: usize = 2_000_000;

/// A metafile, played.
#[derive(Debug, Clone, Default)]
pub struct Metafile {
    /// The size of the picture, in the units of [`Self::marks`]; its top-left
    /// corner is the origin. Never empty.
    pub size: Size,
    /// In paint order: a later one covers an earlier one.
    pub marks: Vec<Mark>,
    /// A hash of the file.
    pub key: u64,
    /// The file draws more than is kept of one picture (the constants above):
    /// the rest of it does not show, and whoever opened it is told.
    pub cut_short: bool,
    bitmaps: Vec<dib::Dib>,
}

/// One painted thing.
#[derive(Debug, Clone)]
pub struct Mark {
    /// `[x0, y0, x1, y1]`: it shows only there.
    pub clip: Option<[f32; 4]>,
    pub what: What,
}

#[derive(Debug, Clone)]
pub enum What {
    /// The width of a hairline is 0, and dashes are counted in pen widths:
    /// both become lengths once the picture has its size on the page.
    Path(PathItem),
    Words(Box<Words>),
    Bitmap(Placed),
}

/// Where in a text its reference point stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Across {
    #[default]
    Left,
    Centre,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Down {
    #[default]
    Top,
    Baseline,
    Bottom,
}

/// A line of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Words {
    pub text: String,
    /// The reference point; the text also turns about it.
    pub at: Point,
    pub across: Across,
    pub down: Down,
    /// Clockwise on the page, radians.
    pub turn: f32,
    /// The size of the font (its em) in the picture's units, down; how much
    /// wider the picture is across than down.
    pub em: f32,
    pub stretch: f32,
    /// How long the text is, where the file says it.
    pub width: Option<f32>,
    /// The family by its name, empty where the file says none.
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub right_to_left: bool,
    pub color: [u8; 4],
    /// The colour behind the letters.
    pub ground: Option<[u8; 4]>,
}

/// Bitmap `number` of the file ([`Metafile::bitmap`]) in `rect`,
/// `[x0, y0, x1, y1]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub number: usize,
    pub rect: [f32; 4],
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Metafile {
    /// How many bitmaps the file holds.
    pub fn bitmaps(&self) -> usize {
        self.bitmaps.len()
    }

    /// The pixels bitmap `number` paints, as a file (PNG, or a JPEG the
    /// metafile holds whole). `file` is what the metafile was read from. `None`
    /// for a broken bitmap.
    pub fn bitmap(&self, file: &[u8], number: usize) -> Option<Vec<u8>> {
        self.bitmaps.get(number)?.png(file)
    }

    /// Marks and segments.
    fn weight(&self) -> usize {
        let of = |m: &Mark| match &m.what {
            What::Path(item) => 4 + item.path.segs().len(),
            _ => 8,
        };
        self.marks.iter().map(of).sum()
    }
}

/// Play the metafile `file`; `None` when it is none or shows nothing.
pub fn read(file: &[u8]) -> Option<Metafile> {
    let mut played = if Fields(file).u32(40) == Some(emf::SIGNATURE) {
        emf::play(file)
    } else {
        wmf::play(file)
    }?;
    let Size { width, height } = played.size;
    let there = width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0;
    if !there || played.marks.is_empty() {
        return None;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    file.hash(&mut h);
    played.key = h.finish();
    Some(played)
}

/// What [`played`] has read.
#[derive(Default)]
struct Played {
    /// A file by where its bytes are, their number and a sample of them.
    files: HashMap<(usize, usize, u64), Option<Arc<Metafile>>>,
    /// What they weigh, in marks and segments.
    held: usize,
}

/// The most of it (about 40 MB).
const MAX_HELD: usize = 1_000_000;

thread_local! {
    static PLAYED: RefCell<Played> = RefCell::default();
}

/// [`read`], once per file of a document: the layout, the browser's list of
/// pictures (after every command) and an export all ask.
pub fn played(file: &[u8]) -> Option<Arc<Metafile>> {
    let known = (
        file.as_ptr() as usize,
        file.len(),
        engine::media::media_fingerprint(file),
    );
    PLAYED.with_borrow_mut(|memo| {
        if let Some(played) = memo.files.get(&known) {
            return played.clone();
        }
        let played = read(file).map(Arc::new);
        let weight = 1_000 + played.as_ref().map_or(0, |m| m.weight());
        if memo.held + weight > MAX_HELD {
            *memo = Played::default();
        }
        memo.held += weight;
        memo.files.insert(known, played.clone());
        played
    })
}

/// The name of bitmap `number` of the metafile `key`, both among the media of a
/// document: what a drawing calls it.
pub fn bitmap_key(key: &str, number: usize) -> String {
    format!("{key}#{number}")
}

/// The metafile a name of [`bitmap_key`] is about, and the number.
pub fn held_bitmap<'a>(
    media: &'a HashMap<String, ImageBlob>,
    key: &str,
) -> Option<(&'a ImageBlob, usize)> {
    let (file, number) = key.rsplit_once('#')?;
    Some((media.get(file)?, number.parse().ok()?))
}

/// The file with the pixels of the bitmap that [`bitmap_key`] names.
pub fn bitmap_file(media: &HashMap<String, ImageBlob>, key: &str) -> Option<Vec<u8>> {
    let (blob, number) = held_bitmap(media, key)?;
    played(&blob.data)?.bitmap(&blob.data, number)
}

/// The little-endian numbers of a record; past its end there are none.
#[derive(Clone, Copy)]
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn bytes(self, at: usize, len: usize) -> Option<&'a [u8]> {
        self.0.get(at..at.checked_add(len)?)
    }

    fn u8(self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }

    fn u16(self, at: usize) -> Option<u16> {
        let b = self.bytes(at, 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(self, at: usize) -> Option<u32> {
        let b = self.bytes(at, 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// An offset or a length.
    fn usize(self, at: usize) -> Option<usize> {
        usize::try_from(self.u32(at)?).ok()
    }

    fn i16(self, at: usize) -> Option<i16> {
        self.u16(at).map(|v| v as i16)
    }

    fn i32(self, at: usize) -> Option<i32> {
        self.u32(at).map(|v| v as i32)
    }

    fn f32(self, at: usize) -> Option<f64> {
        let v = f32::from_bits(self.u32(at)?);
        v.is_finite().then_some(f64::from(v))
    }

    /// `N` coordinates in a row, of two bytes or of four.
    fn shorts<const N: usize>(self, at: usize) -> Option<[f64; N]> {
        let mut out = [0.0; N];
        for (i, v) in out.iter_mut().enumerate() {
            *v = f64::from(self.i16(at + 2 * i)?);
        }
        Some(out)
    }

    fn longs<const N: usize>(self, at: usize) -> Option<[f64; N]> {
        let mut out = [0.0; N];
        for (i, v) in out.iter_mut().enumerate() {
            *v = f64::from(self.i32(at + 4 * i)?);
        }
        Some(out)
    }

    /// Up to `count` points from `at` on, as many as are there.
    fn points(self, at: usize, count: usize, wide: bool) -> Vec<(f64, f64)> {
        let size = if wide { 8 } else { 4 };
        let there = self.0.len().saturating_sub(at) / size;
        /* One more than there is room for: a line of so many shows it. */
        (0..count.min(there).min(MAX_SEGMENTS + 1))
            .filter_map(|i| {
                let at = at + i * size;
                let [x, y] = if wide {
                    self.longs(at)
                } else {
                    self.shorts(at)
                }?;
                Some((x, y))
            })
            .collect()
    }
}
