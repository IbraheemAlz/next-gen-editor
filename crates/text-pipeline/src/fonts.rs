//! Font loading + glyph metrics + glyph rasterization via `swash`.

use crate::color_glyph::pictures_fit;
use crate::composite::letters_end;
use crate::coverage::needs_glyph;
use crate::instance::{BOLD_FROM, BOLD_WEIGHT, Place, moved_metric, varies};
use crate::language::LanguageForms;
use crate::named_face::{Letters, serves_its_name};
use crate::owned_face::OwnedFace;
use crate::script::{Script, script_of};
use crate::shape::ShapePlans;
use crate::stand_in::{FontTable, WITHOUT_ARABIC, stand_in};
use crate::substitution::{
    ScriptClass, Substitution, family_key, is_known, is_own, published_family, published_file,
    published_line_metrics, published_script_offsets, substitution_for,
};
use rustybuzz::Variation;
use rustybuzz::ttf_parser::{GlyphId, Tag, name_id};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use swash::FontRef;
use swash::scale::ScaleContext;
use swash::zeno::{Bounds, Mask, Origin};
use thiserror::Error;

/// Font identifier — a key into the engine's font map.
pub type FontId = String;

#[derive(Debug, Error)]
pub enum FontError {
    #[error("font parse failed (invalid TTF/OTF/WOFF2)")]
    Parse,
    #[error("glyph missing for U+{0:04X}")]
    GlyphMissing(u32),
    #[error("rasterizer produced no image")]
    NoImage,
    /// Issue #422 — the requested pixel size is non-finite, not positive,
    /// or above [`MAX_RASTER_PX`], or the letter itself is too large for a
    /// mask at that size (issue #1394); nothing was rasterized.
    #[error("glyph pixel size outside the rasterizable range")]
    SizeOutOfRange,
}

/// Issue #422 — the largest pixel size [`LoadedFont::rasterize_glyph`]
/// rasterizes. The size is untrusted (a span's font size from a `.docx`
/// `w:sz`, a restored snapshot or a wire `ApplyFormatting`, times the zoom
/// and device scale): a fuzz-restored snapshot asked for a 20 720 638 px
/// glyph and `swash` reserved a 1.4 GB coverage mask for it. 4096 device
/// px keeps one mask at most ~16 MB; it is 3072 pt at 100 % zoom on a 1×
/// display (Word's own maximum font size is 1638 pt) and ~300 pt at the
/// 450 % zoom on a 3× display. A larger glyph is not rasterized — the
/// Canvas2D renderer fills its [`LoadedFont::glyph_outline`] as a path
/// instead (issue #436).
pub const MAX_RASTER_PX: f32 = 4096.0;

/// Issue #1394 — whether an outline may have a mask. How large a letter is
/// at a size is what its font says, and a document brings fonts with it: in an
/// em of 16 units a letter of 12 pt can be 65 534 px to a side. A mask holds
/// what a letter as large as [`MAX_RASTER_PX`] fills, and no side of it is
/// longer than four of those: the widest letter of the shipped faces, 11.5 em,
/// has one up to 960 px.
fn fits_a_mask(b: Bounds) -> bool {
    let far = 4.0 * MAX_RASTER_PX;
    let near = |v: f32| v.abs() <= far;
    near(b.min.x)
        && near(b.min.y)
        && near(b.max.x)
        && near(b.max.y)
        && (b.width() + 1.0) * (b.height() + 1.0) <= MAX_RASTER_PX * MAX_RASTER_PX
}

/// Issue #436 — the largest pixel size [`LoadedFont::glyph_outline`] scales
/// an outline to. An outline's memory is its point count, independent of
/// the size, so this only keeps the scaled coordinates inside what `f32`
/// and a canvas path represent exactly (2^20 px); a glyph between
/// [`MAX_RASTER_PX`] and this is drawn as a filled path instead of a mask.
pub const MAX_OUTLINE_PX: f32 = 1_048_576.0;

/// One path element of a scaled glyph outline, in pixels relative to the
/// pen position with **y up** (the font's own orientation; the consumer
/// flips). Quadratic and cubic segments are kept as authored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutlineCmd {
    MoveTo([f32; 2]),
    LineTo([f32; 2]),
    QuadTo([f32; 2], [f32; 2]),
    CurveTo([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

#[derive(Debug, Clone, Copy)]
pub struct FontMetrics {
    pub units_per_em: u16,
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
    pub cap_height: f32,
    pub x_height: f32,
}

/// Issue #329 — a face's line metrics under **Word's rule** (Windows Word,
/// the platform Arabic documents are authored on), in font units:
///
/// - `OS/2.fsSelection` bit 7 (`USE_TYPO_METRICS`) set → the typographic
///   ascender / descender / line gap;
/// - otherwise `usWinAscent` / `usWinDescent`, plus GDI's *external
///   leading* — the part of `hhea.lineGap` the win extent does not already
///   absorb: `max(0, hhea.lineGap − ((winAscent + winDescent) −
///   (hhea.ascender − hhea.descender)))`. That is what makes Word's single
///   spacing for 12 pt Times New Roman 13.8 pt rather than 13.3 pt;
/// - no usable `OS/2` → the `hhea` values.
///
/// Issue #709 — a hostile or broken face cannot make a line (or the caret,
/// [`Self::caret_extents`]) zero or negative: every ascent / descent is
/// clamped at 0, a `USE_TYPO_METRICS` face whose typographic extent is not
/// positive takes the win rule instead, and a face whose every source is
/// degenerate gets the em square with its baseline at 80 % of the em.
///
/// A single line is `ascent + descent + line_gap` tall; the gap sits above
/// the ascent (GDI's external leading is leading *above* the text). Mac
/// Word uses the `hhea` values instead — see [`LoadedFont::line_metrics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMetrics {
    pub units_per_em: u16,
    pub ascent: i32,
    pub descent: i32,
    pub line_gap: i32,
}

impl LineMetrics {
    /// `(ascent + line gap, descent)` in px at `px_size`: the line box's
    /// split at the baseline for one line of this face.
    pub fn scaled(&self, px_size: f32) -> (f32, f32) {
        let upem = f32::from(self.units_per_em.max(1));
        let k = px_size / upem;
        (
            (self.ascent + self.line_gap) as f32 * k,
            self.descent as f32 * k,
        )
    }

    /// Issue #557 — `(ascent, descent)` in px at `px_size`: the text's own
    /// extent around the baseline, WITHOUT the line gap. The caret is this
    /// tall (Word / OnlyOffice draw it from the caret run's font, never the
    /// line box, whose gap and line-spacing extra sit above the text).
    pub fn caret_extents(&self, px_size: f32) -> (f32, f32) {
        let upem = f32::from(self.units_per_em.max(1));
        let k = px_size / upem;
        (self.ascent as f32 * k, self.descent as f32 * k)
    }

    /// The single-spaced line height in em (`(ascent + descent + gap) / upem`).
    pub fn line_height_em(&self) -> f32 {
        (self.ascent + self.descent + self.line_gap) as f32 / f32::from(self.units_per_em.max(1))
    }
}

/// Issue #1288 — how a font asks for raised and lowered letters: how far off
/// the baseline they stand and how large they are, in em of the text beside
/// them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScriptOffsets {
    pub up: f32,
    pub down: f32,
    pub size: f32,
}

impl ScriptOffsets {
    /// What most fonts ask for, those of Office before Aptos among them.
    pub const USUAL_SIZE: f32 = 0.65;
    /// Word's own, instead of what a font asks for that would have its script
    /// letters too large, too small or not raised enough to tell: MS Gothic,
    /// Garamond, Gill Sans.
    const INSTEAD: ScriptOffsets = ScriptOffsets {
        up: 0.4,
        down: 0.12,
        size: 0.6,
    };

    /// `[up, down, size]` in font units, as the `OS/2` table has them. A font
    /// that says nothing asks for a whole em: the line of the text beside them
    /// is the limit then.
    pub(crate) fn asked(units: [i16; 3], units_per_em: u16) -> Self {
        let em = f32::from(units_per_em.max(1));
        let [up, down, size] = units.map(|v| f32::from(v) / em);
        if units[0] <= 0 && units[1] <= 0 {
            return ScriptOffsets {
                up: 1.0,
                down: 1.0,
                size: Self::USUAL_SIZE,
            };
        }
        let usual = up > 0.24 && (0.58..0.7).contains(&size);
        match usual {
            true => ScriptOffsets {
                up,
                down: down.max(0.0),
                size,
            },
            false => Self::INSTEAD,
        }
    }

    /// As the `OS/2` table says.
    fn of(face: &rustybuzz::Face<'_>) -> Self {
        let tables = face.tables();
        let asked = tables.os2.map_or([0; 3], |os2| {
            let (up, down) = (os2.superscript_metrics(), os2.subscript_metrics());
            [up.y_offset, down.y_offset, up.y_size]
        });
        Self::asked(asked, tables.head.units_per_em)
    }
}

/// Issue #709 — the ascent, in thousandths of the em, of the em-square
/// stand-in [`word_line_metrics`] gives a face whose every vertical-metrics
/// source is degenerate (the rest of the em is the descent).
const DEGENERATE_ASCENT_PERMILLE: i32 = 800;

/// Issue #329 — [`LineMetrics`] for `face` (Word's rule; see there), at its
/// place on the axes of a variable font (issue #1329).
pub(crate) fn word_line_metrics(face: &rustybuzz::Face<'_>) -> LineMetrics {
    let tables = face.tables();
    let hhea = tables.hhea;
    let upem = tables.head.units_per_em;
    let moved = |tag: &[u8; 4], value: i16| i32::from(value) + moved_metric(face, tag);
    let hhea_ascent = moved(b"hasc", hhea.ascender);
    let hhea_descent = -moved(b"hdsc", hhea.descender);
    let hhea_gap = moved(b"hlgp", hhea.line_gap);
    /* Issue #709 — clamped: a face with `hhea.ascender <= 0` or a positive
    `hhea.descender` must not hand out a negative extent. */
    let hhea_metrics = non_degenerate(LineMetrics {
        units_per_em: upem,
        ascent: hhea_ascent.max(0),
        descent: hhea_descent.max(0),
        line_gap: hhea_gap.max(0),
    });
    let Some(os2) = tables.os2 else {
        return hhea_metrics;
    };
    if os2.use_typographic_metrics() {
        let typo = LineMetrics {
            units_per_em: upem,
            ascent: moved(b"hasc", os2.typographic_ascender()).max(0),
            descent: (-moved(b"hdsc", os2.typographic_descender())).max(0),
            line_gap: moved(b"hlgp", os2.typographic_line_gap()).max(0),
        };
        /* Issue #709 — a typographic extent that is not positive is no
        line at all: the win rule below answers instead. */
        if typo.ascent + typo.descent > 0 {
            return typo;
        }
    }
    /* `usWinAscent` / `usWinDescent` (OS/2 bytes 74..78) are unsigned;
    ttf-parser reads them as `i16` and negates the descent, which
    overflows on a hostile 0x8000 — read the raw bytes instead. */
    let raw = face
        .raw_face()
        .table(rustybuzz::ttf_parser::Tag::from_bytes(b"OS/2"))
        .and_then(|d| {
            let u16_at = |at: usize| Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]));
            Some((u16_at(74)?, u16_at(76)?))
        });
    let Some((win_ascent, win_descent)) = raw else {
        return hhea_metrics;
    };
    let win_ascent = (i32::from(win_ascent) + moved_metric(face, b"hcla")).max(0);
    let win_descent = (i32::from(win_descent) + moved_metric(face, b"hcld")).max(0);
    if win_ascent + win_descent <= 0 {
        return hhea_metrics;
    }
    let hhea_extent = hhea_ascent + hhea_descent;
    let external_leading = (hhea_gap - ((win_ascent + win_descent) - hhea_extent)).max(0);
    LineMetrics {
        units_per_em: upem,
        ascent: win_ascent,
        descent: win_descent,
        line_gap: external_leading,
    }
}

/// Issue #709 — `m`, or the em square ([`DEGENERATE_ASCENT_PERMILLE`]) when
/// its ascent and descent are both zero (the last source
/// [`word_line_metrics`] has; the earlier ones fall through to it).
fn non_degenerate(m: LineMetrics) -> LineMetrics {
    if m.ascent + m.descent > 0 {
        return m;
    }
    let em = i32::from(m.units_per_em.max(1));
    let ascent = em * DEGENERATE_ASCENT_PERMILLE / 1000;
    LineMetrics {
        ascent,
        descent: em - ascent,
        ..m
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GlyphMetrics {
    pub advance_width: f32,
}

#[derive(Debug, Clone)]
pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    /// Horizontal offset from pen position to bitmap's left edge.
    pub left: i32,
    /// Vertical offset from baseline to bitmap's top edge (positive = above).
    pub top: i32,
    /// 8-bit alpha coverage, row-major, top-left origin. `len == width * height`.
    pub alpha: Vec<u8>,
}

/// A loaded font face. The `rustybuzz::Face` — whose construction parses and
/// table-indexes the whole font file — is built once at load and cached;
/// re-parsing it per `shape_text` call dominated multi-page layout
/// (Backlog #13). `swash::FontRef` stays rebuilt per access (genuinely cheap).
pub struct LoadedFont {
    pub(crate) id: String,
    /// See [`Self::serial`].
    serial: u64,
    /// The font file and the parsed + table-indexed rustybuzz face — built
    /// once, reused for every shaping call; both go with this font (#376).
    file: OwnedFace,
    /// Issue #1306 — the scripts a face that serves only its name has
    /// letters of ([`serves_its_name`]); `None` for the editor's own faces.
    letters: Option<Letters>,
    units_per_em: u16,
    /// Issue #329 — the face's own family names from its `name` table
    /// (name ID 16, the typographic family, then name ID 1), deduplicated.
    /// [`FontStack`] matches a document's family name against these as
    /// well as against the face's id, so a face registered under any id
    /// still answers to its real name ("Liberation Sans" → `liberation`).
    pub(crate) family_names: Vec<String>,
    /// See [`Self::family_name`].
    pub(crate) family_name: Option<String>,
    /// Issue #329 — Word's line metrics for the face ([`LineMetrics`]).
    line_metrics: LineMetrics,
    script_offsets: ScriptOffsets,
    /// Issue #707 — the face's own weight class and italic / oblique flag
    /// (`OS/2`), read once: [`FontStack`] ranks a family's faces by them on
    /// every shaped piece.
    weight: u16,
    italic: bool,
    /// Issue #861 — the glyphs are colour pictures ([`Self::is_color`]).
    color: bool,
    /// Issue #858 — a face for formulas ([`Self::has_math_table`]).
    math: bool,
    /// Issue #1329 — where on the axes of a variable font it stands, and
    /// whether they are used at all ([`crate::instance`]).
    pub(crate) place: Place,
    pub(crate) varies: bool,
    /// Issue #1287 — made for the texts shaped so far.
    plans: ShapePlans,
    languages: OnceLock<Vec<LanguageForms>>,
    /// See [`Self::kerns_spaces`].
    kerns_spaces: OnceLock<bool>,
}

/// See [`LoadedFont::serial`].
fn next_serial() -> u64 {
    static LOADED: AtomicU64 = AtomicU64::new(0);
    LOADED.fetch_add(1, Ordering::Relaxed)
}

fn is_slanted(style: swash::Style) -> bool {
    !matches!(style, swash::Style::Normal)
}

/// Issue #329 — identifies the face (id, units per em, family names);
/// the font bytes are never dumped.
impl std::fmt::Debug for LoadedFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedFont")
            .field("id", &self.id)
            .field("units_per_em", &self.units_per_em)
            .field("family_names", &self.family_names)
            .finish_non_exhaustive()
    }
}

impl LoadedFont {
    pub fn parse(id: String, data: Vec<u8>) -> Result<Self, FontError> {
        if FontRef::from_index(&data, 0).is_none() {
            return Err(FontError::Parse);
        }
        let file = OwnedFace::parse(data).ok_or(FontError::Parse)?;
        let face = FontRef::from_index(file.bytes(), 0).ok_or(FontError::Parse)?;
        let upem = face.metrics(&[]).units_per_em;
        let rb_face = file.face();
        let has = |tag: &[u8; 4]| {
            let table = rb_face.raw_face().table(Tag::from_bytes(tag));
            table.is_some()
        };
        let color = has(b"CBDT") || has(b"sbix");
        /* A file cut short names tables it does not hold: no letter of such a
        font is drawn. */
        let outlines = has(b"glyf") || has(b"CFF ") || has(b"CFF2");
        if !has(b"cmap") || !(outlines || color) {
            return Err(FontError::Parse);
        }
        if !letters_end(rb_face) || color && !pictures_fit(rb_face) {
            return Err(FontError::Parse);
        }
        let family_names = name_table_families(rb_face);
        let family_name = listed_family(rb_face, name_id::FAMILY);
        let family_name = family_name.or_else(|| family_names.first().cloned());
        let line_metrics = word_line_metrics(rb_face);
        let attributes = face.attributes();
        let math = rb_face.tables().math;
        let math = math.is_some_and(|table| table.constants.is_some());
        let named_only = serves_its_name(&id);
        let varies = varies(rb_face);
        let mut font = Self {
            id,
            serial: next_serial(),
            letters: None,
            units_per_em: upem,
            family_names,
            family_name,
            line_metrics,
            script_offsets: ScriptOffsets::of(rb_face),
            weight: attributes.weight().0,
            italic: is_slanted(attributes.style()),
            color,
            math,
            place: Place::default(),
            varies,
            file,
            plans: ShapePlans::default(),
            languages: OnceLock::new(),
            kerns_spaces: OnceLock::new(),
        };
        font.letters = named_only.then(|| Letters::of(&font));
        let plain = font.styled(font.is_bold(), font.is_italic());
        Ok(match plain.filter(|plain| !plain.coords().is_empty()) {
            None => font,
            Some(mut plain) => {
                /* Windows lists a file that opens in its thinnest as "Family
                Thin". Its plain face is that of the family. */
                let family = listed_family(plain.file.face(), name_id::TYPOGRAPHIC_FAMILY);
                plain.family_name = family.or(plain.family_name);
                plain
            }
        })
    }

    /// Issue #1329 — the same font at `place` on its axes.
    pub(crate) fn at(&self, place: &[Variation], weight: u16, italic: bool, slant: f32) -> Self {
        let file = self.file.at(place);
        let on_axes = file.face().variation_coordinates();
        let coords = match on_axes.iter().any(|c| c.get() != 0) {
            true => on_axes.iter().map(|c| c.get()).collect(),
            false => Vec::new(),
        };
        Self {
            id: self.id.clone(),
            serial: next_serial(),
            letters: self.letters,
            units_per_em: self.units_per_em,
            family_names: self.family_names.clone(),
            family_name: self.family_name.clone(),
            line_metrics: word_line_metrics(file.face()),
            script_offsets: self.script_offsets,
            weight,
            italic,
            color: self.color,
            math: self.math,
            place: Place {
                coords,
                slant,
                style_of: self.place.style_of.clone(),
                named: self.place.named,
            },
            varies: self.varies,
            file,
            plans: ShapePlans::default(),
            languages: OnceLock::new(),
            kerns_spaces: OnceLock::new(),
        }
    }

    /// Whether the file opens in a bold and in an italic style.
    pub(crate) fn opening_style(&self) -> (bool, bool) {
        let style = self.face().attributes();
        (style.weight().0 >= 600, is_slanted(style.style()))
    }

    /// Issue #1306 — the face as the one a document's font table lists: it
    /// answers to `names` and no longer to what its own `name` table says (a
    /// part of a font may carry any name, or none), and its weight and slant
    /// are those of its place in the table. A variable font takes them from its
    /// axes (issue #1329); one whose axes are not used is drawn in the style it
    /// opens with whatever place it stands in, so it is not bold in the place of
    /// the bold one, and bold text is thickened.
    ///
    /// Issue #1479 — a name can say a weight of the font ("Cairo SemiBold"): the
    /// plain place is that weight then.
    pub fn listed_as(mut self, names: Vec<String>, bold: bool, italic: bool) -> Self {
        let named = self.weight_called(&names);
        let named = named.map(|weight| {
            if bold {
                weight.max(BOLD_WEIGHT)
            } else {
                weight
            }
        });
        let bold = named.map_or(bold, |weight| weight >= BOLD_FROM);
        self.place.named = named;
        self.family_name = names.first().cloned();
        self.family_names = names;
        let tables = self.face_rustybuzz().raw_face();
        if tables.table(Tag::from_bytes(b"fvar")).is_some() {
            return self.nearest_style(bold, italic).unwrap_or(self);
        }
        if bold != self.is_bold() {
            self.weight = if bold { 700 } else { 400 };
        }
        self.italic = italic;
        self
    }

    /// Which parse of a font this is: no two of a session share it, also not
    /// two under one id. For whoever keeps something made from the font.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Issue #861 — a colour-bitmap face (Noto Color Emoji): its glyphs are
    /// pictures ([`Self::color_glyph`]), drawn without the text's colour,
    /// weight or slant. The stack offers it for emoji
    /// ([`FontStack::resolve_color_cluster`]) and, for other text, only when
    /// no other face has the character.
    pub fn is_color(&self) -> bool {
        self.color
    }

    /// Issue #415 — whether the face is one for Chinese, Japanese or Korean:
    /// it has one of their four alphabets (one for Japanese has no Hangul).
    pub fn has_east_asian_letters(&self) -> bool {
        ['一', 'あ', '가', 'ㄅ'].iter().any(|&c| self.covers(c))
    }

    /// Issue #858 — is this a font made for formulas (a usable `MATH` table)?
    pub fn has_math_table(&self) -> bool {
        self.math
    }

    /// Issues #861 / #1029 — a face ordinary text takes a character from only
    /// while no other loaded face has it: one for formulas, then a colour
    /// one. The shell is still told about such a character, because a text
    /// face it has not fetched yet may draw it: which face a page is painted
    /// in must not depend on which one was loaded first.
    pub fn is_last_resort(&self) -> bool {
        self.color || self.math
    }

    /// Issue #329 — the family names the face's `name` table declares
    /// (typographic family first, then the legacy family), as written.
    pub fn family_names(&self) -> &[String] {
        &self.family_names
    }

    /// Issue #430 — the name a document says for this face: the legacy family
    /// (name id 1), under which Windows and Word list a font. The typographic
    /// one joins what they keep apart ("Segoe UI" for "Segoe UI Light").
    pub fn family_name(&self) -> Option<&str> {
        self.family_name.as_deref()
    }

    /// Issue #329 — the face's line metrics under Word's (Windows) rule,
    /// which a `.docx` document's font-derived line pitch is built from.
    /// Unlike [`Self::metrics`] (swash: typographic metrics when
    /// `USE_TYPO_METRICS`, else `hhea`, no line gap) this follows what
    /// Word does with the `OS/2` win extent and GDI's external leading.
    pub fn line_metrics(&self) -> LineMetrics {
        self.line_metrics
    }

    /// Issue #860 — the face's `(ascent, descent)` in em as text stretched
    /// to a shape fills it: the design's own em where the typographic
    /// metrics name one (`ascent + descent` = 1 em, Calibri's 0.75 + 0.25,
    /// measured in Word's page rendering), else the `hhea` extent.
    pub fn em_extents(&self) -> (f32, f32) {
        let tables = self.face_rustybuzz().tables();
        let upem = i32::from(tables.head.units_per_em.max(1));
        let em = |a: i32, d: i32| (a as f32 / upem as f32, d as f32 / upem as f32);
        if let Some(os2) = tables.os2 {
            let a = i32::from(os2.typographic_ascender());
            let d = -i32::from(os2.typographic_descender());
            if a > 0 && d >= 0 && a + d == upem {
                return em(a, d);
            }
        }
        let a = i32::from(tables.hhea.ascender).max(0);
        let d = (-i32::from(tables.hhea.descender)).max(0);
        if a + d > 0 { em(a, d) } else { (0.8, 0.2) }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// The raw font-file bytes. Of a variable font they show the style it opens
    /// with: whoever draws from them needs [`Self::coords`], and a PDF, which
    /// knows no axes, takes [`Self::still_file`].
    pub fn data(&self) -> &[u8] {
        self.file.bytes()
    }

    /// The same bytes to share with one that outlives this borrow (Vello's
    /// `peniko::Blob`): nothing is copied, and they go with their last holder.
    pub fn shared_data(&self) -> Arc<Vec<u8>> {
        self.file.bytes().clone()
    }

    fn face(&self) -> FontRef<'_> {
        FontRef::from_index(self.data(), 0).expect("validated in parse")
    }

    /// The cached rustybuzz face — parsed and table-indexed once at load.
    pub fn face_rustybuzz(&self) -> &rustybuzz::Face<'_> {
        self.file.face()
    }

    pub(crate) fn shape_plans(&self) -> &ShapePlans {
        &self.plans
    }

    /// Issue #1454 — whose letters it has forms for, read when a text asks.
    pub(crate) fn languages(&self) -> &OnceLock<Vec<LanguageForms>> {
        &self.languages
    }

    /// Issue #108 — whether a text in this face may be narrower or wider than
    /// its words and spaces are together: a rule of the face moves letters
    /// across a space.
    pub fn kerns_spaces(&self) -> bool {
        *(self.kerns_spaces).get_or_init(|| crate::space_kerning::kerns_spaces(self.file.face()))
    }

    /// Per-glyph horizontal advance widths in 1000-em units — the PDF font
    /// `/W` array convention. PDF/A-1b §6.3.5 requires the values to match
    /// the embedded font program's `hmtx` advances.
    pub fn widths_em1000(&self) -> Vec<f32> {
        let face = self.file.face();
        let upem = face.units_per_em() as f32;
        let n = face.number_of_glyphs();
        let scale = if upem > 0.0 { 1000.0 / upem } else { 1.0 };
        (0..n)
            .map(|gid| {
                let adv = face
                    .glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(gid))
                    .unwrap_or(0) as f32;
                (adv * scale).round()
            })
            .collect()
    }

    /// Whether the font's cmap maps `ch` to a real (non-`.notdef`) glyph.
    pub fn covers(&self, ch: char) -> bool {
        self.face().charmap().map(ch) != 0
    }

    /// Glyph id for `ch` via the font's cmap; `None` when unmapped
    /// (`.notdef`). Used to look up the Tatweel (U+0640) for Kashida ink.
    pub fn glyph_id(&self, ch: char) -> Option<u16> {
        let gid = self.face().charmap().map(ch);
        (gid != 0).then_some(gid)
    }

    /// Whether the font's own OS/2 metadata marks it a bold weight (>= 600).
    /// The renderer synthesizes bold only on a face below that; which face
    /// of a family a bold run takes is the closest [`Self::weight`]
    /// (issue #707, [`FontStack::resolve_detailed`]).
    pub fn is_bold(&self) -> bool {
        self.weight() >= 600
    }

    /// Issue #707 — the face's own weight class (`OS/2.usWeightClass`, 400
    /// regular, 700 bold).
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Whether the font's own metadata marks it italic or oblique.
    pub fn is_italic(&self) -> bool {
        self.italic
    }

    pub fn metrics(&self, px_size: f32) -> FontMetrics {
        let m = self.face().metrics(self.coords()).scale(px_size);
        FontMetrics {
            units_per_em: self.units_per_em,
            ascent: m.ascent,
            descent: m.descent,
            leading: m.leading,
            cap_height: m.cap_height,
            x_height: m.x_height,
        }
    }

    pub fn glyph_metrics(&self, ch: char, px_size: f32) -> Result<GlyphMetrics, FontError> {
        let face = self.face();
        let gid = face.charmap().map(ch);
        if gid == 0 {
            return Err(FontError::GlyphMissing(ch as u32));
        }
        let advance_width = if self.coords().is_empty() {
            face.glyph_metrics(&[]).scale(px_size).advance_width(gid)
        } else {
            /* `swash` finds what a width gains in `HVAR` alone. */
            let em = f32::from(self.units_per_em.max(1));
            let advance = self.face_rustybuzz().glyph_hor_advance(GlyphId(gid));
            f32::from(advance.unwrap_or(0)) * px_size / em
        };
        Ok(GlyphMetrics { advance_width })
    }

    /// Rasterize a glyph by character (does charmap lookup internally).
    pub fn rasterize(&self, ch: char, px_size: f32) -> Result<RasterizedGlyph, FontError> {
        let gid = {
            let face = self.face();
            let gid = face.charmap().map(ch);
            if gid == 0 {
                return Err(FontError::GlyphMissing(ch as u32));
            }
            gid
        };
        self.rasterize_glyph(gid, px_size)
    }

    /// Issue #436 — the glyph's scaled (unhinted) outline at `px_size`, for
    /// a glyph too large for [`rasterize_glyph`](Self::rasterize_glyph).
    /// `Err(SizeOutOfRange)` outside `(0, MAX_OUTLINE_PX]`; `Err(NoImage)`
    /// when the font has no outline for the glyph. A blank glyph (a space)
    /// yields an empty command list.
    pub fn glyph_outline(&self, gid: u16, px_size: f32) -> Result<Vec<OutlineCmd>, FontError> {
        if !(px_size.is_finite() && px_size > 0.0 && px_size <= MAX_OUTLINE_PX) {
            return Err(FontError::SizeOutOfRange);
        }
        self.outline_at(gid, px_size)
    }

    /// [`Self::glyph_outline`]; in font units at size 0.
    pub(crate) fn outline_at(&self, gid: u16, px_size: f32) -> Result<Vec<OutlineCmd>, FontError> {
        use swash::zeno::{Command, PathData};
        let face = self.face();
        let mut ctx = ScaleContext::new();
        let scaler = ctx.builder(face).size(px_size).hint(false);
        let mut scaler = scaler.normalized_coords(self.coords()).build();
        let outline = scaler.scale_outline(gid).ok_or(FontError::NoImage)?;
        let xy = |p: swash::zeno::Point| [p.x, p.y];
        Ok(outline
            .path()
            .commands()
            .map(|c| match c {
                Command::MoveTo(p) => OutlineCmd::MoveTo(xy(p)),
                Command::LineTo(p) => OutlineCmd::LineTo(xy(p)),
                Command::QuadTo(a, b) => OutlineCmd::QuadTo(xy(a), xy(b)),
                Command::CurveTo(a, b, c) => OutlineCmd::CurveTo(xy(a), xy(b), xy(c)),
                Command::Close => OutlineCmd::Close,
            })
            .collect())
    }

    /// Rasterize a glyph by its glyph id (skipping the charmap lookup;
    /// used after `rustybuzz` shaping returns glyph ids directly).
    pub fn rasterize_glyph(&self, gid: u16, px_size: f32) -> Result<RasterizedGlyph, FontError> {
        if !(px_size.is_finite() && px_size > 0.0 && px_size <= MAX_RASTER_PX) {
            return Err(FontError::SizeOutOfRange);
        }
        let face = self.face();
        let mut ctx = ScaleContext::new();
        let scaler = ctx.builder(face).size(px_size).hint(true);
        let mut scaler = scaler.normalized_coords(self.coords()).build();
        let outline = scaler.scale_outline(gid).ok_or(FontError::NoImage)?;
        if !fits_a_mask(outline.bounds()) {
            return Err(FontError::SizeOutOfRange);
        }
        /* `inspect` works the size out. Without it the library takes the height
        for 0, and `top` is the letter's lowest edge. */
        let (alpha, placement) = Mask::new(outline.path())
            .origin(Origin::BottomLeft)
            .inspect(|_, _, _| {})
            .render();
        Ok(RasterizedGlyph {
            width: placement.width,
            height: placement.height,
            left: placement.left,
            top: placement.top,
            alpha,
        })
    }
}

/// Issue #1395 — the most families a face says it is, and the longest record
/// that is a name: a table can hold 65 535 of them with 64 KB each, and each is
/// compared with those before it. Windows knows no name longer than 31
/// characters, and a face names itself in a few languages.
const MAX_FAMILY_NAMES: usize = 64;
const MAX_NAME_BYTES: usize = 1024;

/// Issue #329 — decode the family names (name IDs 16 and 1) of a face's
/// `name` table: Unicode / Windows records are UTF-16BE, Macintosh Roman
/// records are kept when they are plain ASCII. Typographic family first,
/// duplicates (the same name in several platform records) dropped.
fn name_table_families(face: &rustybuzz::Face<'_>) -> Vec<String> {
    use rustybuzz::ttf_parser::name_id::{FAMILY, TYPOGRAPHIC_FAMILY};
    let mut out: Vec<String> = Vec::new();
    for wanted in [TYPOGRAPHIC_FAMILY, FAMILY] {
        for name in face.names() {
            if out.len() == MAX_FAMILY_NAMES {
                return out;
            }
            if name.name_id != wanted {
                continue;
            }
            if let Some(n) = decoded_name(&name)
                && !out.iter().any(|o| family_key(o) == family_key(&n))
            {
                out.push(n);
            }
        }
    }
    out
}

/// The text of a `name` record; `None` for a blank one, one too long to be a
/// name, and for an encoding that is not read.
fn decoded_name(name: &rustybuzz::ttf_parser::name::Name<'_>) -> Option<String> {
    use rustybuzz::ttf_parser::PlatformId;
    if name.name.len() > MAX_NAME_BYTES {
        return None;
    }
    let text = match name.platform_id {
        PlatformId::Unicode | PlatformId::Windows => {
            let units: Vec<u16> = name
                .name
                .chunks_exact(2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&units).ok()?
        }
        PlatformId::Macintosh if name.name.is_ascii() => {
            String::from_utf8_lossy(name.name).into_owned()
        }
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// [`LoadedFont::family_name`]: the record `kind` in English (a face may name
/// itself in its own language too), else its first one.
pub(crate) fn listed_family(face: &rustybuzz::Face<'_>, kind: u16) -> Option<String> {
    use rustybuzz::ttf_parser::PlatformId;
    let mut first = None;
    for name in face.names() {
        if name.name_id != kind {
            continue;
        }
        let Some(text) = decoded_name(&name) else {
            continue;
        };
        /* The low ten bits of a Windows language id are the language. */
        if name.platform_id == PlatformId::Windows && name.language_id & 0x3ff == 0x009 {
            return Some(text);
        }
        first.get_or_insert(text);
    }
    first
}

/// Issue #329 — how [`FontStack::resolve_family`] matched a requested
/// family to a loaded face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyMatch {
    /// The family string is a loaded font id verbatim (Backlog #9).
    Exact,
    /// The family's [`family_key`] equals a loaded face's id key or one of
    /// its `name`-table family names ("Liberation Sans" → `liberation`).
    Name,
    /// The family is not loaded; a [`crate::SUBSTITUTIONS`] row for it
    /// (and the piece's script class) named a loaded substitute.
    Substituted(&'static Substitution),
}

/// Issue #329 — the outcome of [`FontStack::resolve_family`].
#[derive(Debug, Clone, Copy)]
pub struct FamilyResolution<'a> {
    pub id: &'a FontId,
    pub face: &'a LoadedFont,
    pub matched: FamilyMatch,
    /// Whose line metrics stand in for the requested family's, for
    /// [`FontStack::line_metrics`] (a substitution row's
    /// [`Substitution::metrics_from`]: a loaded face's id, else the family
    /// itself when its metrics are published); `None` uses [`Self::face`]'s
    /// own.
    pub metrics_id: Option<&'a str>,
}

/// Issue #474 — the line metrics a [`Resolved::metrics_id`] stands for: a
/// loaded face's, else a replaced family's own, as published.
pub fn line_metrics_of(faces: &HashMap<FontId, Arc<LoadedFont>>, id: &str) -> Option<LineMetrics> {
    match faces.get(id) {
        Some(face) => Some(face.line_metrics()),
        None => published_line_metrics(id),
    }
}

/// Issue #329 — [`FontStack::resolve_detailed`]: a face for one shaped
/// piece, the synthesis it needs, and how a requested family matched
/// (`None` when the piece named no family or the stack fell back).
#[derive(Debug, Clone, Copy)]
pub struct Resolved<'a> {
    pub id: &'a FontId,
    pub face: &'a LoadedFont,
    pub synthesis: Synthesis,
    pub matched: Option<FamilyMatch>,
    /// See [`FamilyResolution::metrics_id`]. A family without any stand-in
    /// has one too when its measures are known ([`published_family`]).
    pub metrics_id: Option<&'a str>,
}

/// Which synthetic styles the renderer must apply because no real font face
/// covered the requested weight / slant (Backlog #1 — faux bold / italic).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Synthesis {
    pub faux_bold: bool,
    pub faux_italic: bool,
}

impl Synthesis {
    /// The requested weight / slant `face` does not have.
    pub(crate) fn lacking(face: &LoadedFont, bold: bool, italic: bool) -> Self {
        if face.is_color() {
            return Self::default();
        }
        Self {
            faux_bold: bold && !face.is_bold(),
            faux_italic: italic && !face.is_italic(),
        }
    }
}

/// A per-script font resolver (PHASE_3_RENDER_RTL.md §13.A).
///
/// Holds every loaded face plus, for each script, the ids of the faces that
/// cover it. [`resolve`](FontStack::resolve) picks the best face for a script
/// and requested weight/slant, falling through `fallback_chain` and flagging
/// synthetic styling when no real face variant exists.
pub struct FontStack {
    faces: HashMap<FontId, Arc<LoadedFont>>,
    by_script: HashMap<Script, Vec<FontId>>,
    fallback_chain: Vec<FontId>,
    /// Issue #329 — [`family_key`] → the ids of the faces answering to it:
    /// each face under its own id's key, then under every `name`-table
    /// family name. Sorted, deduplicated.
    by_family: HashMap<String, Vec<FontId>>,
    /// Issue #472 — the **explicit** per-script priority: the face ids a
    /// caller declared (via [`FontStack::with_priority`]) as the default
    /// for a script, in preference order. Consulted BEFORE the id-sorted
    /// `by_script` list and the fallback chain, so "Latin text with no
    /// family goes to Liberation Sans" no longer depends on how the faces
    /// happen to be named. Only ids that are loaded (and, for Latin /
    /// Arabic, cover the script) are kept.
    priority: HashMap<Script, Vec<FontId>>,
    /// Issue #707 — every face's FAMILY: the ids of the loaded faces that
    /// share one of its `name`-table family names (its own id key when it
    /// has none), itself included, sorted. A bold or italic run takes the
    /// closest weight / slant among these, never a face of another family.
    families: HashMap<FontId, Vec<FontId>>,
    /// Issue #858 — the first (by id) face with a `MATH` table.
    math: Option<FontId>,
    /// Issue #1288 — what the document's font table says of its fonts.
    font_table: Arc<FontTable>,
}

impl FontStack {
    /// Build a stack from loaded faces, classifying each by the scripts it
    /// covers (probed against a representative codepoint). `primary` seeds the
    /// fallback chain so a script with no dedicated face still resolves.
    pub fn from_faces(faces: HashMap<FontId, Arc<LoadedFont>>, primary: &str) -> Self {
        /* Issue #858 — a font for formulas is loaded when a document has
        one: it must never change what other faces draw. So it is no
        script's default and ends the fallback chain (#1029): text gets only
        what no text face has from it, a plain `∈` or `ℝ`. */
        let text_faces = |ids: Vec<FontId>| {
            let (math, text): (Vec<_>, Vec<_>) = ids
                .into_iter()
                /* Issue #1479 — nor what draws one weight of a family by its
                own name. */
                .filter(|id| !faces[id].is_named_weight())
                .partition(|id| id != primary && faces[id].has_math_table());
            if text.is_empty() { math } else { text }
        };
        let mut math: Vec<FontId> = faces
            .iter()
            .filter(|(_, f)| f.has_math_table() && !f.is_named_weight())
            .map(|(id, _)| id.clone())
            .collect();
        math.sort();
        let mut by_script: HashMap<Script, Vec<FontId>> = HashMap::new();
        for id in text_faces(faces.keys().cloned().collect()) {
            for script in [Script::Arabic, Script::Latin, Script::EastAsian] {
                if has_letters_of(&faces[&id], script) {
                    by_script.entry(script).or_default().push(id.clone());
                }
            }
        }
        /* Deterministic priority within each script: the editor's own faces
        by id, then those that serve only their name (issue #1306). */
        let in_order = |ids: &mut Vec<FontId>| {
            ids.sort_by(|a, b| (serves_its_name(a), a).cmp(&(serves_its_name(b), b)));
        };
        by_script.values_mut().for_each(in_order);
        /* Fallback chain: the primary first, then the rest in id order. */
        let mut fallback_chain: Vec<FontId> = Vec::new();
        if faces.contains_key(primary) {
            fallback_chain.push(primary.to_string());
        }
        let mut others: Vec<FontId> = text_faces(faces.keys().cloned().collect())
            .into_iter()
            .filter(|k| k != primary)
            .collect();
        in_order(&mut others);
        fallback_chain.extend(others);
        for id in &math {
            if !fallback_chain.contains(id) {
                fallback_chain.push(id.clone());
            }
        }
        /* Issue #329 — the family-name index. */
        let mut by_family: HashMap<String, Vec<FontId>> = HashMap::new();
        /* Issue #861 — never a colour face: it maps digits and spaces too,
        for its keycaps, and draws nothing for them. */
        for (id, face) in faces.iter().filter(|(_, face)| !face.is_color()) {
            let keys = std::iter::once(family_key(id))
                .chain(face.family_names().iter().map(|n| family_key(n)));
            for key in keys.filter(|k| !k.is_empty()) {
                let ids = by_family.entry(key).or_default();
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        by_family.values_mut().for_each(in_order);
        /* Issue #707 — the family index. */
        let mut families: HashMap<FontId, Vec<FontId>> = HashMap::new();
        for (id, face) in &faces {
            let mut keys: Vec<String> = face
                .family_names()
                .iter()
                .map(|n| family_key(n))
                .filter(|k| !k.is_empty())
                .collect();
            if keys.is_empty() {
                keys.push(family_key(id));
            }
            let mut members: Vec<FontId> = keys
                .iter()
                .filter_map(|k| by_family.get(k))
                .flatten()
                .cloned()
                .chain(std::iter::once(id.clone()))
                .collect();
            in_order(&mut members);
            members.dedup();
            families.insert(id.clone(), members);
        }
        Self {
            faces,
            by_script,
            fallback_chain,
            by_family,
            priority: HashMap::new(),
            families,
            math: math.into_iter().next(),
            font_table: Arc::default(),
        }
    }

    /// Issue #858 — the loaded face made for formulas, if there is one.
    pub fn math_face(&self) -> Option<(&FontId, &LoadedFont)> {
        let (id, face) = self.faces.get_key_value(self.math.as_ref()?)?;
        Some((id, face.as_ref()))
    }

    /// Issue #472 — declare the default faces for `script`, in preference
    /// order, and return the stack (builder form of
    /// [`Self::set_priority`]).
    ///
    /// [`Self::resolve`] for a run that names no family (or a family nothing
    /// resolves) walks, in this order: the script's **priority** list, then
    /// the faces that cover the script sorted by id, then the fallback
    /// chain (the primary face, then every face by id). Without a priority
    /// the order is by id alone, which is how a dual-script face such as
    /// Amiri (`amiri` < `liberation`) used to win Latin text.
    ///
    /// An id that is not loaded is skipped; so is a face that does not
    /// cover the script (`has_letters_of`, which [`Self::from_faces`]
    /// classifies with too). `Script::Common` and `Script::Other` are not
    /// probed, so any loaded id is accepted for them. A later call for the
    /// same script replaces the earlier list.
    pub fn with_priority<S: AsRef<str>>(mut self, script: Script, ids: &[S]) -> Self {
        self.set_priority(script, ids);
        self
    }

    /// Issue #859 — which faces this stack holds and in which order it
    /// tries them: two stacks with the same answer shape every text alike.
    /// For caches of laid-out text that outlive one stack.
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        for id in &self.fallback_chain {
            id.hash(&mut h);
            if let Some(face) = self.faces.get(id) {
                face.serial().hash(&mut h);
            }
        }
        for script in SCRIPTS {
            self.priority.get(&script).hash(&mut h);
        }
        self.font_table.hash(&mut h);
        h.finish()
    }

    /// Issue #1288 — the stack of a document with this font table, which
    /// decides what stands in for a font nobody has.
    pub fn with_font_table(mut self, table: Arc<FontTable>) -> Self {
        self.font_table = table;
        self
    }

    /// The family Word sets text of `class` in, in `family`, which has no
    /// loaded face for it: `family` itself when its measures are known, else
    /// what [`stand_in`] says of it.
    fn stand_in_for<'a>(&'a self, family: &'a str, class: ScriptClass) -> &'a str {
        let here = |name: &&str| is_known(name) || self.by_family.contains_key(&family_key(name));
        let facts = self.font_table.get(&family_key(family));
        let other = || facts?.other_name.as_deref().filter(here);
        let letters = |name: &str| {
            class == ScriptClass::Latin
                || substitution_for(name, class).is_some()
                || self
                    .resolve_family(name, Script::Arabic, false, false)
                    .is_some()
        };
        match Some(family).filter(here).or_else(other) {
            Some(name) if letters(name) => name,
            Some(_) => WITHOUT_ARABIC,
            None => stand_in(facts, class),
        }
    }

    /// Issue #472 — [`Self::with_priority`] in place. An empty (or fully
    /// filtered-out) list clears the script's priority.
    pub fn set_priority<S: AsRef<str>>(&mut self, script: Script, ids: &[S]) {
        let mut ordered: Vec<FontId> = Vec::new();
        for id in ids {
            let id = id.as_ref();
            let Some(face) = self.faces.get(id) else {
                continue;
            };
            if !has_letters_of(face, script) || ordered.iter().any(|o| o == id) {
                continue;
            }
            ordered.push(id.to_string());
        }
        if ordered.is_empty() {
            self.priority.remove(&script);
        } else {
            self.priority.insert(script, ordered);
        }
    }

    /// Issue #472 — the effective explicit priority for `script` (loaded,
    /// covering ids in the order they were declared); empty when none.
    pub fn priority(&self, script: Script) -> &[FontId] {
        self.priority.get(&script).map_or(&[], Vec::as_slice)
    }

    /// Issue #329 — the loaded face a document's `family` name stands for
    /// when `script` text is shaped in it, before any per-script fallback:
    ///
    /// 1. **Exact** — `family` is a loaded font id (Backlog #9). Issue
    ///    #707: the id names its face's FAMILY — a bold run in `liberation`
    ///    takes a loaded Liberation Sans Bold file — but never drops a
    ///    weight or slant the named face has (an id registered for a bold
    ///    file stays bold on a regular run).
    /// 2. **Name** — `family`'s [`family_key`] is a loaded face's id key or
    ///    one of its `name`-table families.
    /// 3. **Substituted** — the [`crate::SUBSTITUTIONS`] row for
    ///    (`family`, the script's [`ScriptClass`]) names a loaded face that
    ///    covers the class (Carlito for Calibri, Noto Naskh Arabic for
    ///    Arabic text in Simplified Arabic or Arial, …).
    ///
    /// Issue #709 — every branch only matches faces that cover `script`
    /// ([`Self::covers`]): Arabic text in a
    /// run named "Liberation Sans" (the ribbon's picker sets both slots) is
    /// not shaped to `.notdef` with it — like Word's font fallback, it
    /// takes the script's default family, keeping its weight / slant.
    ///
    /// Among several faces answering to one name, the one closest to
    /// `bold` / `italic` wins (issue #707, [`closest_style`]). `None` when
    /// nothing matches: the caller falls back to the per-script default.
    pub fn resolve_family(
        &self,
        family: &str,
        script: Script,
        bold: bool,
        italic: bool,
    ) -> Option<FamilyResolution<'_>> {
        let covers = |face: &LoadedFont| self.covers(face, script);
        if let Some((id, face)) = self.faces.get_key_value(family)
            && covers(face)
            && !face.is_color()
        {
            let (id, face) = closest_style(
                self.family_members(id, script),
                bold || face.is_bold(),
                italic || face.is_italic(),
            )?;
            return Some(FamilyResolution {
                id,
                face,
                matched: FamilyMatch::Exact,
                metrics_id: None,
            });
        }
        if let Some((id, face)) =
            self.pick_family(&family_key(family), script, bold, italic, covers)
        {
            return Some(FamilyResolution {
                id,
                face,
                matched: FamilyMatch::Name,
                metrics_id: None,
            });
        }
        let class = ScriptClass::of(script);
        let row = substitution_for(family, class)?;
        let (id, face) = row.substitutes.iter().find_map(|name| {
            self.pick_family(&family_key(name), script, bold, italic, |face| {
                face.covers(class.probe()) && covers(face)
            })
        })?;
        /* Issue #709 — the original family's line metrics are its Latin
        metric clone's at the RUN's weight / slant, the clone's files
        ranked by the Latin declared order (it stands in for a Latin face
        such as Arial whatever script the run is). */
        let metrics_id = row.metrics_from.and_then(|m| {
            self.pick_family(&family_key(m), Script::Latin, bold, italic, |_| true)
                .map(|(id, _)| id.as_str())
                .or_else(|| published_file(m, bold))
        });
        Some(FamilyResolution {
            id,
            face,
            matched: FamilyMatch::Substituted(row),
            metrics_id,
        })
    }

    /// Whether `face` can be the one for `script` text: it has the script's
    /// letters, as far as one character tells. While no loaded face has East
    /// Asian ones any will do: the text keeps the face its run names, and
    /// its line that height, until the cluster lookup finds what draws it.
    fn covers(&self, face: &LoadedFont, script: Script) -> bool {
        let nobody = script == Script::EastAsian && !self.by_script.contains_key(&script);
        nobody || has_letters_of(face, script)
    }

    /// The face answering to family `key` (see [`Self::resolve_family`]):
    /// of those `fits` accepts the closest to `bold` / `italic`
    /// ([`closest_style`], issue #707).
    ///
    /// Issue #472 — when several loaded faces answer to one name (the same
    /// family registered under two ids, a regular and a bold file, …) the
    /// ones in `script`'s explicit [priority](Self::with_priority) come
    /// first, in declared order; the rest keep their id order — the order
    /// [`closest_style`] breaks ties in. The substitution row's own family
    /// order is untouched: it is the document's mapping, the priority only
    /// orders faces that answer to the same name.
    pub(crate) fn pick_family(
        &self,
        key: &str,
        script: Script,
        bold: bool,
        italic: bool,
        fits: impl Fn(&LoadedFont) -> bool,
    ) -> Option<(&FontId, &LoadedFont)> {
        let mut candidates: Vec<(&FontId, &LoadedFont)> = self
            .by_family
            .get(key)?
            .iter()
            .filter_map(|id| self.faces.get_key_value(id))
            .map(|(id, face)| (id, face.as_ref()))
            .filter(|(_, face)| fits(face))
            .collect();
        if let Some(ranked) = self.priority.get(&script) {
            /* Stable: ties (ids outside the priority) keep id order. */
            candidates
                .sort_by_key(|(id, _)| ranked.iter().position(|r| r == *id).unwrap_or(usize::MAX));
        }
        closest_style(candidates, bold, italic)
    }

    /// Issue #707 — `anchor` and the other loaded faces of its family
    /// (the `families` index), `anchor` first, the rest in `script`'s
    /// declared order then by id. When `anchor` covers `script`
    /// ([`Self::covers`]) a sibling must too, so a
    /// family's bold file can never bring `.notdef` into text its regular
    /// face shapes.
    fn family_members(&self, anchor: &str, script: Script) -> Vec<(&FontId, &LoadedFont)> {
        let Some((anchor_id, anchor_face)) = self.faces.get_key_value(anchor) else {
            return Vec::new();
        };
        let covered = self.covers(anchor_face, script);
        let mut siblings: Vec<(&FontId, &LoadedFont)> = self
            .families
            .get(anchor)
            .into_iter()
            .flatten()
            .filter(|id| id.as_str() != anchor)
            .filter_map(|id| self.faces.get_key_value(id))
            .map(|(id, face)| (id, face.as_ref()))
            .filter(|(_, face)| !covered || self.covers(face, script))
            .collect();
        if let Some(ranked) = self.priority.get(&script) {
            siblings
                .sort_by_key(|(id, _)| ranked.iter().position(|r| r == *id).unwrap_or(usize::MAX));
        }
        let mut members = vec![(anchor_id, anchor_face.as_ref())];
        members.extend(siblings);
        members
    }

    /// Issue #707 — the face a run that names no family (or one nothing
    /// resolves) takes: the script's default FAMILY first, then the face of
    /// that family closest to `bold` / `italic`. The default family is the
    /// family of the first face of [`Self::walk_order`] whose family has an
    /// upright, regular-weight face (a family represented only by a bold or
    /// italic file is skipped — regular text cannot use it, and bold text
    /// must not switch families to get it); when no family has one, the
    /// first face's. A loaded bold face of ANOTHER family is never taken
    /// just for being bold: the caller synthesizes the missing weight /
    /// slant on the family's own face instead.
    fn default_face(
        &self,
        script: Script,
        bold: bool,
        italic: bool,
    ) -> Option<(&FontId, &LoadedFont)> {
        self.walk_families(script, bold, italic, |_| true)
    }

    /// The walk behind [`Self::default_face`] and [`Self::resolve_cluster`],
    /// over the faces `fits` accepts: the family of the first face of
    /// [`Self::walk_order`] with an upright, regular-weight member (else the
    /// first face's), then that family's closest weight / slant. Colour faces
    /// come after every other (issue #861).
    fn walk_families(
        &self,
        script: Script,
        bold: bool,
        italic: bool,
        fits: impl Fn(&LoadedFont) -> bool,
    ) -> Option<(&FontId, &LoadedFont)> {
        self.walk_families_of(script, bold, italic, |f| !f.is_color() && fits(f))
            .or_else(|| self.walk_families_of(script, bold, italic, |f| f.is_color() && fits(f)))
    }

    fn walk_families_of(
        &self,
        script: Script,
        bold: bool,
        italic: bool,
        fits: impl Fn(&LoadedFont) -> bool,
    ) -> Option<(&FontId, &LoadedFont)> {
        let mut first: Option<&FontId> = None;
        for id in self.walk_order(script) {
            let Some((id, face)) = self.faces.get_key_value(id) else {
                continue;
            };
            if !fits(face) {
                continue;
            }
            if let Some(members) = self.family_with_regular(id, script, &fits) {
                return closest_style(members, bold, italic);
            }
            /* Issue #474 — a bold or italic file comes and goes with the text
            that asks for it: what it has and its family's regular face lacks
            is drawn by none of them, or a page would depend on the others. */
            if first.is_none() && self.family_with_regular(id, script, |_| true).is_none() {
                first = Some(id);
            }
        }
        let mut members = self.family_members(first?, script);
        members.retain(|(_, face)| fits(face));
        closest_style(members, bold, italic)
    }

    /// The faces of `anchor`'s family that `fits` accepts, when its upright one
    /// of regular weight is among them.
    fn family_with_regular(
        &self,
        anchor: &str,
        script: Script,
        fits: impl Fn(&LoadedFont) -> bool,
    ) -> Option<Vec<(&FontId, &LoadedFont)>> {
        let mut members = self.family_members(anchor, script);
        members.retain(|(_, face)| fits(face));
        let regular = |face: &LoadedFont| !face.is_bold() && !face.is_italic();
        let found = members.iter().any(|(_, face)| regular(face));
        found.then_some(members)
    }

    /// Issue #474 — the face of `own`'s family for a cluster that `own`, its
    /// bold or italic file, lacks (`has` says which have it): the italic of
    /// Caladea has no `ș`, its regular face does.
    pub(crate) fn sibling_with(
        &self,
        own: &str,
        script: Script,
        bold: bool,
        italic: bool,
        has: impl Fn(&LoadedFont) -> bool,
    ) -> Option<(&FontId, &LoadedFont)> {
        closest_style(self.family_with_regular(own, script, has)?, bold, italic)
    }

    /// Issue #790 — the face for a piece of ordinary text the run's own face
    /// does not map: one grapheme cluster (`cluster`, as it will be shaped),
    /// looked up whole so a letter and its marks, or an emoji sequence, come
    /// from ONE face.
    ///
    /// The same walk as a run with no family takes
    /// ([`Self::resolve_detailed`]: [`Self::walk_order`] for the script of
    /// the cluster's first visible character, the family first, then its
    /// closest weight / slant, then synthesis), over the faces whose cmap
    /// has EVERY character of the cluster that is meant to be seen
    /// ([`needs_glyph`]). `None` when no loaded face has them all, or when
    /// the cluster holds nothing to draw.
    pub fn resolve_cluster(&self, cluster: &str, bold: bool, italic: bool) -> Option<Resolved<'_>> {
        let first = cluster.chars().find(|&c| needs_glyph(c))?;
        let (id, face) = self.walk_families(script_of(first), bold, italic, |face| {
            cluster.chars().all(|c| !needs_glyph(c) || face.covers(c))
        })?;
        Some(Resolved {
            id,
            face,
            synthesis: Synthesis::lacking(face, bold, italic),
            matched: None,
            metrics_id: None,
        })
    }

    /// Issue #861 — the loaded colour face that has all of an emoji cluster
    /// ([`crate::emoji_presentation`]).
    pub fn resolve_color_cluster(&self, cluster: &str) -> Option<Resolved<'_>> {
        let (id, face) = self
            .walk_order(Script::Common)
            .filter_map(|id| self.faces.get_key_value(id))
            .find(|(_, face)| {
                face.is_color() && cluster.chars().all(|c| !needs_glyph(c) || face.covers(c))
            })?;
        Some(Resolved {
            id,
            face,
            synthesis: Synthesis::default(),
            matched: None,
            metrics_id: None,
        })
    }

    /// Resolve `script` plus an optional explicit font `family` and the
    /// requested weight/slant to a font id, its loaded face, and the
    /// [`Synthesis`] the renderer must apply. An explicit `family` wins
    /// when it resolves ([`Self::resolve_family`]: a loaded id, a face's
    /// name, or — issue #329 — a metric-compatible / closest-style
    /// substitute); otherwise the script's default family answers
    /// (issue #707, see [`Self::resolve_detailed`]). The weight / slant the
    /// chosen face lacks is flagged for synthesis (Backlog #1). `None`
    /// only when the stack holds no faces.
    pub fn resolve(
        &self,
        script: Script,
        family: Option<&str>,
        bold: bool,
        italic: bool,
    ) -> Option<(&FontId, &LoadedFont, Synthesis)> {
        self.resolve_detailed(script, family, bold, italic)
            .map(|r| (r.id, r.face, r.synthesis))
    }

    /// Issue #329 — [`Self::resolve`], also reporting how `family`
    /// matched and which face's line metrics stand in for it.
    ///
    /// Issue #707 — Word's order: the FAMILY first (the run's `family`
    /// when it resolves, else the script's default family — the first
    /// family of [`Self::walk_order`] with a regular face), then the face
    /// of that family closest to the requested weight / slant, then faux
    /// synthesis of what that face lacks. A bold or italic face of another
    /// family is never taken because it is bold or italic: it would change
    /// the text's family (widths, line breaks) and, when it lacks the
    /// script, shape `.notdef`.
    pub fn resolve_detailed(
        &self,
        script: Script,
        family: Option<&str>,
        bold: bool,
        italic: bool,
    ) -> Option<Resolved<'_>> {
        let (id, face, matched, metrics_id) =
            match family.and_then(|fam| self.resolve_family(fam, script, bold, italic)) {
                Some(r) => (r.id, r.face, Some(r.matched), r.metrics_id),
                None => {
                    let class = ScriptClass::of(script);
                    let loaded = |fam: &str| self.by_family.contains_key(&family_key(fam));
                    /* Whose East Asian text it would be is another slot's. */
                    let instead = family
                        .filter(|fam| script != Script::EastAsian && !fam.trim().is_empty())
                        .filter(|fam| !is_own(fam) || loaded(fam))
                        .map(|fam| self.stand_in_for(fam, class));
                    match instead.and_then(|fam| self.resolve_family(fam, script, bold, italic)) {
                        Some(r) => (r.id, r.face, None, r.metrics_id),
                        None => {
                            let lines_of = instead.or(family);
                            let lines_of = lines_of.and_then(|fam| published_family(fam, class));
                            let lines_of = lines_of.and_then(|fam| published_file(fam, bold));
                            let (id, face) = self.default_face(script, bold, italic)?;
                            (id, face, None, lines_of)
                        }
                    }
                }
            };
        Some(Resolved {
            id,
            face,
            synthesis: Synthesis::lacking(face, bold, italic),
            matched,
            metrics_id,
        })
    }

    /// The loaded face for an exact font id, if the stack holds it.
    pub fn face(&self, id: &str) -> Option<&LoadedFont> {
        self.faces.get(id).map(|f| f.as_ref())
    }

    /// [`line_metrics_of`] this stack's faces.
    pub fn line_metrics(&self, id: &str) -> Option<LineMetrics> {
        line_metrics_of(&self.faces, id)
    }

    /// What the font `r` is measured by asks of raised and lowered letters:
    /// the one whose lines it has, where that is another.
    pub fn script_offsets(&self, r: &Resolved<'_>) -> ScriptOffsets {
        let other = r.metrics_id.and_then(|id| match self.faces.get(id) {
            Some(face) => Some(face.script_offsets),
            None => published_script_offsets(id),
        });
        other.unwrap_or(r.face.script_offsets)
    }

    /// Issues #472 / #490 — the ONE order in which the stack walks its
    /// faces for `script`: the script's explicit **priority** (declared
    /// via [`Self::with_priority`]), then the faces covering the script
    /// sorted by id, then the primary face, the declared defaults of the
    /// other scripts (an Arabic comma is `Common` and in no Latin face) and
    /// every face by id. [`Self::resolve_detailed`] takes the FAMILY of the
    /// first face of this walk whose family has a regular face, then that
    /// family's closest weight / slant (issue #707);
    /// [`Self::resolve_cluster`] does the same over the faces that have the
    /// text (issue #790); [`Self::resolve_covering`] the first one whose
    /// cmap has the glyph. All go through here, so no consumer can answer
    /// "which face?" from the id-sorted chain while another honours the
    /// declared default.
    fn walk_order(&self, script: Script) -> impl Iterator<Item = &FontId> + '_ {
        let explicit = self.priority(script).iter();
        let preferred = self.by_script.get(&script).into_iter().flatten();
        let declared = SCRIPTS.into_iter().flat_map(|s| self.priority(s));
        let primary = self.fallback_chain.first().into_iter();
        let by_id = self.fallback_chain.iter();
        let own = explicit.chain(preferred);
        own.chain(primary).chain(declared).chain(by_id)
    }

    /// The first loaded face whose cmap covers `ch`, walking the stack in
    /// the declared order for `ch`'s own script ([`Self::walk_order`] of
    /// [`script_of`]`(ch)`): the script's explicit priority first — a Latin
    /// letter prefers the Latin default, an Arabic letter the Arabic
    /// default, a script-neutral glyph (a bullet, a digit) the `common`
    /// default — then the id-sorted covering faces, then the fallback chain
    /// (the primary face first). A script with no declared priority keeps
    /// the pre-#490 answer (the primary face when it covers, else the
    /// first covering face by id); a glyph only one face has comes from
    /// that face whatever the order. The face of a family is its regular one
    /// ([`Self::regular_face`]).
    ///
    /// Issue #68: `resolve` picks a face by script only and never checks
    /// glyph coverage, so a direction-derived Arabic face can be selected
    /// for a universal list-marker glyph (`◦`, `▪`) it lacks, mapping it
    /// to `.notdef` (invisible). Callers use this to swap in a loaded face
    /// that actually has the glyph before shaping. Issue #490: that swap
    /// used to walk the id-sorted chain alone, so a bullet could come from
    /// Amiri beside Liberation text.
    pub fn resolve_covering(&self, ch: char) -> Option<(&FontId, &LoadedFont)> {
        self.walk_families(script_of(ch), false, false, |face| face.covers(ch))
    }

    /// Issue #474 — the regular face of the family `id` belongs to, else the
    /// loaded one nearest to it: what a shell knows the family by, whichever
    /// of its files a run is drawn with.
    pub fn regular_face<'a>(&'a self, id: &'a str) -> &'a str {
        closest_style(self.family_members(id, Script::Common), false, false)
            .map_or(id, |(id, _)| id)
    }
}

/// Every script a face can be the default of, in the order their defaults are
/// asked for text of another one.
const SCRIPTS: [Script; 5] = [
    Script::Latin,
    Script::Arabic,
    Script::Common,
    Script::EastAsian,
    Script::Other,
];

/// Whether `face` counts as covering `script`, told by one letter: BEH for
/// Arabic, `A` for Latin. The script-neutral `Common` and the unspecialised
/// `Other` have no such letter: every face will do.
fn has_letters_of(face: &LoadedFont, script: Script) -> bool {
    if let Some(letters) = face.letters {
        return letters.has(script);
    }
    match script {
        Script::Arabic => face.covers('\u{0628}'),
        Script::Latin => face.covers('A'),
        Script::EastAsian => face.has_east_asian_letters(),
        Script::Common | Script::Other => true,
    }
}

/// Issue #707 — the face of ONE family's `members` (in preference order)
/// closest to the requested weight / slant, the earliest on a tie:
///
/// 1. fewest styles the face has but the run does not ask for (a bold
///    face for regular text — the renderer can add weight or slant, never
///    take it away);
/// 2. then the requested weight before the requested slant (a bold face
///    with faux italic beats an italic face with faux bold, as GDI
///    prefers the weight match);
/// 3. then the closest `usWeightClass` to 700 (bold) / 400 (regular), so
///    a family's Bold beats its SemiBold for a bold run and its Regular
///    beats its Medium for a regular one.
///
/// The caller synthesizes whatever the chosen face still lacks.
fn closest_style<'a>(
    members: impl IntoIterator<Item = (&'a FontId, &'a LoadedFont)>,
    bold: bool,
    italic: bool,
) -> Option<(&'a FontId, &'a LoadedFont)> {
    let target: u16 = if bold { 700 } else { 400 };
    members.into_iter().min_by_key(|(_, face)| {
        let (face_bold, face_italic) = (face.is_bold(), face.is_italic());
        (
            u8::from(face_bold && !bold) + u8::from(face_italic && !italic),
            bold && !face_bold,
            italic && !face_italic,
            face.weight().abs_diff(target),
            /* A file of that style before the axes of another. */
            face.style_of().is_some(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /* Nightly-fuzz regression (#323/#324 follow-up): garbage and empty
    bytes are a typed `Parse` error, and the validation happens before the
    buffer is leaked (LeakSanitizer would flag the stranded buffer). */
    #[test]
    fn parse_rejects_garbage_without_leaking() {
        for bytes in [vec![], vec![0u8; 8], b"not a font at all".to_vec()] {
            assert!(matches!(
                LoadedFont::parse("junk".to_string(), bytes),
                Err(FontError::Parse)
            ));
        }
    }

    /* Issue #422 — a hostile pixel size (the fuzz-restored snapshot asked
    for 20 720 638 px, a 1.4 GB mask) is a typed refusal, not a giant
    allocation; nominal sizes and the cap itself still rasterize. */
    #[test]
    fn rasterize_refuses_sizes_outside_the_cap() {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let font = LoadedFont::parse("lib".to_string(), bytes).expect("font");
        for px in [
            20_720_638.0,
            MAX_RASTER_PX + 1.0,
            f32::INFINITY,
            f32::NAN,
            0.0,
            -12.0,
        ] {
            assert!(
                matches!(font.rasterize('H', px), Err(FontError::SizeOutOfRange)),
                "{px}"
            );
        }
        assert!(font.rasterize('H', 16.0).is_ok());
        let at_cap = font
            .rasterize('H', MAX_RASTER_PX)
            .expect("the cap rasterizes");
        assert!((at_cap.width as usize) * (at_cap.height as usize) <= 4096 * 4096 * 2);
    }

    /* Issue #436 — above the raster cap the glyph still has an outline. */
    #[test]
    fn outline_covers_sizes_above_the_raster_cap() {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let font = LoadedFont::parse("lib".to_string(), bytes).expect("font");
        let gid = font.face().charmap().map('H');
        let big = MAX_RASTER_PX * 2.0;
        assert!(font.rasterize_glyph(gid, big).is_err());
        let cmds = font.glyph_outline(gid, big).expect("outline");
        assert!(matches!(cmds.first(), Some(OutlineCmd::MoveTo(_))));
        let ys = cmds.iter().flat_map(|c| match *c {
            OutlineCmd::MoveTo(p) | OutlineCmd::LineTo(p) => vec![p[1]],
            _ => vec![],
        });
        let top = ys.fold(0.0_f32, f32::max);
        /* Cap height of 'H' is ~0.7 em, y-up. */
        assert!(top > big * 0.6 && top < big * 0.8, "{top}");
        for px in [f32::NAN, 0.0, -1.0, MAX_OUTLINE_PX * 2.0] {
            assert!(matches!(
                font.glyph_outline(gid, px),
                Err(FontError::SizeOutOfRange)
            ));
        }
    }

    /* Issue #23 — a dynamically-registered custom font (here `cairo`, the
    `fonts.json` worked example) resolves by its string id for both Latin and
    Arabic, proving the string-backed `FontFamily` reaches the layout engine's
    real glyphs rather than falling back. The bytes are the committed Cairo
    face under `ts/public/fonts/`. */
    fn cairo_stack() -> FontStack {
        let cairo = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf").to_vec();
        let liberation = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let mut faces: HashMap<FontId, Arc<LoadedFont>> = HashMap::new();
        faces.insert(
            "cairo".to_string(),
            Arc::new(LoadedFont::parse("cairo".to_string(), cairo).expect("parse Cairo")),
        );
        faces.insert(
            "liberation".to_string(),
            Arc::new(
                LoadedFont::parse("liberation".to_string(), liberation).expect("parse Liberation"),
            ),
        );
        // `liberation` is the primary/fallback root — a correct resolve must
        // pick `cairo` *because the family was requested*, not by fallback.
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn custom_font_parses_and_covers_scripts() {
        let stack = cairo_stack();
        let cairo = stack.face("cairo").expect("cairo loaded");
        assert!(cairo.covers('A'), "Cairo should cover Latin");
        assert!(cairo.covers('\u{0628}'), "Cairo should cover Arabic (ب)");
    }

    #[test]
    fn custom_font_id_resolves_to_loaded_face() {
        let stack = cairo_stack();
        let (id, _face, synth) = stack
            .resolve(Script::Latin, Some("cairo"), false, false)
            .expect("resolve latin");
        assert_eq!(id, "cairo", "explicit custom family must win for Latin");
        assert!(!synth.faux_bold && !synth.faux_italic);

        let (id, _face, _synth) = stack
            .resolve(Script::Arabic, Some("cairo"), false, false)
            .expect("resolve arabic");
        assert_eq!(id, "cairo", "explicit custom family must win for Arabic");
    }

    #[test]
    fn unknown_family_id_falls_back_not_panics() {
        // A requested-but-unloaded id resolves through the fallback chain.
        let stack = cairo_stack();
        let (id, _f, _s) = stack
            .resolve(Script::Latin, Some("not-loaded"), false, false)
            .expect("resolve falls back");
        assert!(id == "cairo" || id == "liberation");
    }

    /* Issue #329 — the shipped faces under their `FontFamily` ids, the
    stack the editor and the theme fixtures run with. */
    fn shipped_stack(with_noto: bool) -> FontStack {
        let mut faces: HashMap<FontId, Arc<LoadedFont>> = HashMap::new();
        let mut add = |id: &str, bytes: &[u8]| {
            faces.insert(
                id.to_string(),
                Arc::new(LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("parse")),
            );
        };
        add(
            "liberation",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        );
        add(
            "amiri",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        );
        if with_noto {
            add(
                "noto-naskh",
                include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
            );
        }
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn name_table_families_are_read() {
        let stack = shipped_stack(true);
        assert_eq!(
            stack.face("liberation").unwrap().family_names(),
            ["Liberation Sans"]
        );
        assert_eq!(
            stack.face("noto-naskh").unwrap().family_names(),
            ["Noto Naskh Arabic"]
        );
        assert_eq!(stack.face("amiri").unwrap().family_names(), ["Amiri"]);
    }

    #[test]
    fn resolve_family_matches_exact_then_name_then_substitution() {
        let stack = shipped_stack(true);
        let r = |fam: &str, script| {
            stack
                .resolve_family(fam, script, false, false)
                .map(|r| (r.id.as_str(), r.matched, r.metrics_id))
        };
        /* A loaded id, and a face's own name in any spelling. */
        assert_eq!(
            r("liberation", Script::Latin),
            Some(("liberation", FamilyMatch::Exact, None))
        );
        assert_eq!(
            r("Liberation Sans", Script::Latin),
            Some(("liberation", FamilyMatch::Name, None))
        );
        assert_eq!(
            r("LIBERATION-sans", Script::Common),
            Some(("liberation", FamilyMatch::Name, None))
        );
        assert_eq!(
            r("noto-naskh-arabic", Script::Arabic),
            Some(("noto-naskh", FamilyMatch::Name, None))
        );
        /* Arial's metric clone for Latin text; the Naskh face for Arabic
        text in the same family, with Arial's (= Liberation Sans's) line
        metrics. */
        let (id, m, metrics) = r("arial", Script::Latin).expect("arial latin");
        assert_eq!((id, metrics), ("liberation", None));
        assert!(matches!(m, FamilyMatch::Substituted(row) if row.metric_compatible));
        let (id, m, metrics) = r("Arial", Script::Arabic).expect("arial arabic");
        assert_eq!((id, metrics), ("noto-naskh", Some("liberation")));
        assert!(matches!(m, FamilyMatch::Substituted(row) if !row.metric_compatible));
        /* The Arabic faces Word documents name. */
        assert_eq!(
            r("simplified-arabic", Script::Arabic).unwrap().0,
            "noto-naskh"
        );
        assert_eq!(r("Sakkal Majalla", Script::Arabic).unwrap().0, "noto-naskh");
        assert_eq!(r("traditional-arabic", Script::Arabic).unwrap().0, "amiri");
        assert_eq!(r("Arabic Typesetting", Script::Arabic).unwrap().0, "amiri");
        /* An Arabic face's Latin text has no row; an unshipped substitute
        (Carlito) leaves the family to the script fallback. */
        assert_eq!(r("simplified-arabic", Script::Latin), None);
        assert_eq!(r("calibri", Script::Latin), None);
        assert_eq!(r("not-a-font", Script::Latin), None);
    }

    #[test]
    fn substitution_walks_the_preference_list_and_checks_coverage() {
        /* Without Noto Naskh, the simplified faces take Amiri (their
        second choice). */
        let stack = shipped_stack(false);
        let (id, _, _) = stack
            .resolve(Script::Arabic, Some("simplified-arabic"), false, false)
            .expect("resolve");
        assert_eq!(id, "amiri");
        /* Liberation Sans has no Arabic: never an Arabic substitute even
        though the row's metrics face is loaded. */
        let r = stack
            .resolve_detailed(Script::Arabic, Some("arial"), false, false)
            .expect("resolve");
        assert_eq!(r.id, "amiri");
        assert_eq!(r.metrics_id, Some("liberation"));
        /* `resolve` keeps faux styling on a substitute. */
        let (_, _, synth) = stack
            .resolve(Script::Latin, Some("Times New Roman"), true, false)
            .expect("resolve");
        assert!(synth.faux_bold);
    }

    /* Issue #472 — the explicit per-script priority. `amiri` sorts before
    `liberation` and covers Latin too, so by id alone it wins Latin text
    (the interactive editor's bug); the priority declares the Latin face
    without renaming anything. */
    fn resolve_id(stack: &FontStack, script: Script, family: Option<&str>) -> String {
        stack
            .resolve(script, family, false, false)
            .map(|(id, _, _)| id.clone())
            .expect("a face")
    }

    /// `n` copies of Liberation Sans under the given ids.
    fn liberation_copies(ids: &[&str]) -> HashMap<FontId, Arc<LoadedFont>> {
        let mut faces: HashMap<FontId, Arc<LoadedFont>> = HashMap::new();
        for id in ids {
            let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
            faces.insert(
                (*id).to_string(),
                Arc::new(LoadedFont::parse((*id).to_string(), bytes).expect("parse")),
            );
        }
        faces
    }

    #[test]
    fn id_order_alone_picks_the_dual_script_face_for_latin() {
        /* The behaviour #472 fixes, pinned so the priority tests below
        are known to change something. */
        let stack = shipped_stack(true);
        assert_eq!(resolve_id(&stack, Script::Latin, None), "amiri");
        assert!(stack.priority(Script::Latin).is_empty());
    }

    #[test]
    fn priority_puts_latin_on_the_declared_face_and_leaves_arabic_alone() {
        let stack = shipped_stack(true).with_priority(Script::Latin, &["liberation"]);
        assert_eq!(resolve_id(&stack, Script::Latin, None), "liberation");
        assert_eq!(stack.priority(Script::Latin), ["liberation".to_string()]);
        /* Liberation Sans has no Arabic and no Arabic priority is declared:
        the id-sorted covering list still answers (`amiri` < `noto-naskh`). */
        assert_eq!(resolve_id(&stack, Script::Arabic, None), "amiri");
        /* An explicit family still wins over the priority. */
        assert_eq!(resolve_id(&stack, Script::Latin, Some("amiri")), "amiri");
    }

    #[test]
    fn arabic_priority_follows_the_configured_order() {
        let pick = |order: &[&str]| {
            let stack = shipped_stack(true).with_priority(Script::Arabic, order);
            resolve_id(&stack, Script::Arabic, None)
        };
        assert_eq!(pick(&["amiri", "noto-naskh"]), "amiri");
        assert_eq!(pick(&["noto-naskh", "amiri"]), "noto-naskh");
        /* An id that is not loaded, and a face without Arabic coverage,
        are skipped. */
        assert_eq!(pick(&["missing", "liberation", "noto-naskh"]), "noto-naskh");
        let stack = shipped_stack(true).with_priority(Script::Arabic, &["liberation", "missing"]);
        assert!(stack.priority(Script::Arabic).is_empty());
        assert_eq!(resolve_id(&stack, Script::Arabic, None), "amiri");
        /* Duplicates collapse; a later call replaces the earlier list. */
        let stack = shipped_stack(true)
            .with_priority(Script::Arabic, &["noto-naskh", "noto-naskh", "amiri"])
            .with_priority(Script::Arabic, &["amiri"]);
        assert_eq!(stack.priority(Script::Arabic), ["amiri".to_string()]);
    }

    #[test]
    fn scripts_without_a_priority_keep_the_primary_then_id_chain() {
        /* `Other` / `Common` have no covering list: the fallback chain
        answers - the primary face first, whatever it is called. */
        let stack = shipped_stack(true).with_priority(Script::Latin, &["liberation"]);
        assert_eq!(resolve_id(&stack, Script::Other, None), "liberation");
        assert_eq!(resolve_id(&stack, Script::Common, None), "liberation");
        /* No loaded primary: the first id of the chain. */
        let stack = FontStack::from_faces(liberation_copies(&["zeta", "alpha"]), "absent");
        assert_eq!(resolve_id(&stack, Script::Other, None), "alpha");
        /* A priority for such a script is honoured too. */
        let stack = stack.with_priority(Script::Other, &["zeta"]);
        assert_eq!(resolve_id(&stack, Script::Other, None), "zeta");
    }

    #[test]
    fn priority_face_carries_the_faux_synthesis() {
        /* No bold file is loaded: the declared Latin face is synthesized
        bold, not a different face picked for having "no variant". */
        let stack = shipped_stack(true).with_priority(Script::Latin, &["liberation"]);
        let (id, _, synth) = stack
            .resolve(Script::Latin, None, true, true)
            .expect("a face");
        assert_eq!(id, "liberation");
        assert!(synth.faux_bold && synth.faux_italic);
    }

    #[test]
    fn priority_orders_faces_that_answer_to_one_family_name() {
        /* The same family registered under two ids: id order picks `a-lib`;
        the script's priority picks the declared one, through both the
        name match and a substitution row (Arial -> Liberation Sans). */
        let faces = liberation_copies(&["a-lib", "b-lib"]);
        let plain = FontStack::from_faces(faces.clone(), "a-lib");
        assert_eq!(
            resolve_id(&plain, Script::Latin, Some("Liberation Sans")),
            "a-lib"
        );
        assert_eq!(resolve_id(&plain, Script::Latin, Some("Arial")), "a-lib");
        let ranked = FontStack::from_faces(faces, "a-lib").with_priority(Script::Latin, &["b-lib"]);
        assert_eq!(
            resolve_id(&ranked, Script::Latin, Some("Liberation Sans")),
            "b-lib"
        );
        assert_eq!(resolve_id(&ranked, Script::Latin, Some("Arial")), "b-lib");
        /* The Arabic slot is a different script: untouched. */
        assert_eq!(resolve_id(&ranked, Script::Arabic, None), "a-lib");
    }

    /* Issue #490 — `resolve_covering` (the list-marker / symbol glyph
    fallback) walks the same declared order as `resolve`. Coverage of the
    shipped faces, probed once (the `covers` asserts pin it): U+2022 is in
    Liberation Sans AND Amiri, U+25E6 / U+25AA only in Liberation Sans,
    U+2213 (Common) and U+061C (Arabic) only in Amiri, U+0661 (Arabic) in
    Amiri and Noto Naskh Arabic. */
    fn resolve_covering_id(stack: &FontStack, ch: char) -> Option<String> {
        stack.resolve_covering(ch).map(|(id, _)| id.clone())
    }

    /// The shipped faces with `primary` as the fallback root.
    fn shipped_stack_with_primary(primary: &str) -> FontStack {
        let base = shipped_stack(true);
        FontStack::from_faces(base.faces.clone(), primary)
    }

    #[test]
    fn covering_fixture_coverage_is_as_documented() {
        let stack = shipped_stack(true);
        let covers = |id: &str, ch: char| stack.face(id).expect("face").covers(ch);
        assert!(covers("liberation", '\u{2022}') && covers("amiri", '\u{2022}'));
        assert!(covers("liberation", '\u{25E6}') && !covers("amiri", '\u{25E6}'));
        assert!(covers("liberation", '\u{25AA}') && !covers("amiri", '\u{25AA}'));
        for ch in ['\u{2213}', '\u{061C}'] {
            assert!(covers("amiri", ch));
            assert!(!covers("liberation", ch) && !covers("noto-naskh", ch));
        }
        assert!(covers("amiri", '\u{0661}') && covers("noto-naskh", '\u{0661}'));
        assert!(!covers("liberation", '\u{0661}'));
    }

    /// The Arabic comma belongs to no script and is in no Latin face: it comes
    /// from the declared Arabic default, not from the face whose id sorts
    /// first.
    #[test]
    fn a_sign_the_common_default_lacks_comes_from_another_declared_one() {
        let stack = |arabic: &[&str]| {
            shipped_stack_with_primary("liberation")
                .with_priority(Script::Common, &["liberation"])
                .with_priority(Script::Arabic, arabic)
        };
        assert_eq!(script_of('\u{060C}'), Script::Common);
        for (declared, drawn) in [
            (&["noto-naskh", "amiri"][..], "noto-naskh"),
            (&["amiri", "noto-naskh"][..], "amiri"),
            (&[][..], "amiri"),
        ] {
            let found = resolve_covering_id(&stack(declared), '\u{060C}');
            assert_eq!(found.as_deref(), Some(drawn), "{declared:?}");
        }
    }

    #[test]
    fn covering_follows_the_declared_common_default_for_a_bullet() {
        /* The seed face is Amiri (the stack's primary), Amiri covers the
        bullet, and by id it sorts first: before #490 the bullet came from
        Amiri beside the Liberation text. The declared Common default
        decides, whatever the primary or the id order. */
        let bare = shipped_stack_with_primary("amiri");
        assert_eq!(
            resolve_covering_id(&bare, '\u{2022}').as_deref(),
            Some("amiri")
        );
        let declared = shipped_stack_with_primary("amiri")
            .with_priority(Script::Latin, &["liberation"])
            .with_priority(Script::Common, &["liberation"]);
        for bullet in ['\u{2022}', '\u{25E6}', '\u{25AA}', '1', '.'] {
            assert_eq!(
                resolve_covering_id(&declared, bullet).as_deref(),
                Some("liberation"),
                "{bullet:?}"
            );
        }
        /* A Common default that does not cover the glyph falls through:
        `resolve` and `resolve_covering` share the walk, so it is the
        id-sorted tail then (`liberation` is the only face with U+25E6). */
        let amiri_common =
            shipped_stack_with_primary("liberation").with_priority(Script::Common, &["amiri"]);
        assert_eq!(
            resolve_covering_id(&amiri_common, '\u{2022}').as_deref(),
            Some("amiri")
        );
        assert_eq!(
            resolve_covering_id(&amiri_common, '\u{25E6}').as_deref(),
            Some("liberation")
        );
    }

    #[test]
    fn covering_uses_the_script_of_the_glyph_for_letters() {
        /* A Latin letter takes the Latin default, an Arabic letter the
        Arabic default - the same lists `resolve` walks for those scripts. */
        let stack = shipped_stack_with_primary("amiri")
            .with_priority(Script::Latin, &["liberation"])
            .with_priority(Script::Arabic, &["noto-naskh", "amiri"]);
        assert_eq!(
            resolve_covering_id(&stack, 'a').as_deref(),
            Some("liberation")
        );
        assert_eq!(
            resolve_covering_id(&stack, '\u{0661}').as_deref(),
            Some("noto-naskh")
        );
        for (ch, script) in [('a', Script::Latin), ('\u{0661}', Script::Arabic)] {
            let (resolved, _, _) = stack.resolve(script, None, false, false).expect("face");
            assert_eq!(
                resolve_covering_id(&stack, ch).as_deref(),
                Some(resolved.as_str()),
                "{ch:?} agrees with resolve({script:?})"
            );
        }
    }

    #[test]
    fn covering_finds_the_only_face_with_the_glyph_whatever_the_order() {
        /* U+061C (Arabic) and U+2213 (Common) exist only in Amiri: no
        declared order, primary or id layout can pick another face. */
        for order in [&["amiri", "noto-naskh"][..], &["noto-naskh", "amiri"][..]] {
            for primary in ["liberation", "amiri", "noto-naskh"] {
                let stack = shipped_stack_with_primary(primary)
                    .with_priority(Script::Latin, &["liberation"])
                    .with_priority(Script::Common, &["liberation"])
                    .with_priority(Script::Arabic, order);
                for ch in ['\u{061C}', '\u{2213}'] {
                    assert_eq!(
                        resolve_covering_id(&stack, ch).as_deref(),
                        Some("amiri"),
                        "{ch:?} order {order:?} primary {primary}"
                    );
                }
            }
        }
        /* A glyph nothing covers is `None`, not an arbitrary face. */
        let stack = shipped_stack(true).with_priority(Script::Latin, &["liberation"]);
        assert_eq!(resolve_covering_id(&stack, '\u{4E2D}'), None);
    }

    #[test]
    fn covering_without_a_declared_priority_keeps_the_primary_first_walk() {
        /* No priorities: the pre-#490 answer - the primary when it covers,
        else the first covering face by id. */
        let stack = shipped_stack_with_primary("liberation");
        assert_eq!(
            resolve_covering_id(&stack, '\u{2022}').as_deref(),
            Some("liberation")
        );
        assert_eq!(
            resolve_covering_id(&stack, '\u{0661}').as_deref(),
            Some("amiri")
        );
        let stack = shipped_stack_with_primary("noto-naskh");
        assert_eq!(
            resolve_covering_id(&stack, '\u{2022}').as_deref(),
            Some("amiri")
        );
    }

    /* Issue #490 — a digits-only (script-neutral) run resolves through the
    explicit `common` default, not the seed face. */
    #[test]
    fn a_digits_only_run_resolves_to_the_declared_common_face() {
        use crate::script::segment_by_script;
        let digits = "2026";
        let runs = segment_by_script(digits);
        assert_eq!(runs, vec![(0..4, Script::Common)]);
        /* The seed face is Amiri (what an implicit common default would
        pick): only the declaration moves the digits to Liberation. */
        let implicit = shipped_stack_with_primary("amiri");
        assert_eq!(resolve_id(&implicit, runs[0].1, None), "amiri");
        let declared =
            shipped_stack_with_primary("amiri").with_priority(Script::Common, &["liberation"]);
        assert_eq!(resolve_id(&declared, runs[0].1, None), "liberation");
        assert_eq!(
            declared.priority(Script::Common),
            ["liberation".to_string()]
        );
        /* Real-script runs are untouched by the common default. */
        assert_eq!(resolve_id(&declared, Script::Arabic, None), "amiri");
    }

    /* Issue #329 — Word's line metrics, against the published vertical
    metrics of the shipped faces (see `LineMetrics`): Liberation Sans
    (no USE_TYPO_METRICS) takes its win extent plus 67 units of external
    leading — Arial's 1.15 em; Carlito the win extent (Calibri's 1.22 em);
    Amiri and Noto Naskh Arabic set USE_TYPO_METRICS and take the
    typographic values (Amiri 1.758 em, not its 2.76 em win extent). */
    #[test]
    fn line_metrics_follow_words_rule() {
        let lm = |bytes: &[u8]| {
            LoadedFont::parse("f".into(), bytes.to_vec())
                .expect("parse")
                .line_metrics()
        };
        let liberation = lm(include_bytes!(
            "../../../ts/fonts/LiberationSans-Regular.ttf"
        ));
        assert_eq!(
            liberation,
            LineMetrics {
                units_per_em: 2048,
                ascent: 1854,
                descent: 434,
                line_gap: 67
            }
        );
        assert!((liberation.line_height_em() - 1.149).abs() < 0.001);
        let carlito = lm(include_bytes!(
            "../../../ts/public/fonts/Carlito-Regular.ttf"
        ));
        assert_eq!(
            (carlito.ascent, carlito.descent, carlito.line_gap),
            (1950, 550, 0)
        );
        let amiri = lm(include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"));
        assert_eq!(
            (amiri.ascent, amiri.descent, amiri.line_gap),
            (1124, 634, 0)
        );
        let naskh = lm(include_bytes!(
            "../../../ts/fonts/NotoNaskhArabic-Regular.ttf"
        ));
        assert_eq!(
            (naskh.ascent, naskh.descent, naskh.line_gap),
            (1069, 634, 0)
        );
        /* `scaled` puts the gap above the baseline. */
        let (a, d) = liberation.scaled(2048.0);
        assert_eq!((a, d), (1921.0, 434.0));
        /* Issue #557 — the caret's extent is the text's own, without the
        gap: shorter than the line wherever the face has one. */
        assert_eq!(liberation.caret_extents(2048.0), (1854.0, 434.0));
        assert_eq!(amiri.caret_extents(2048.0), amiri.scaled(2048.0));
    }

    /* ================================================================
    Issue #707 — a bold / italic run takes its FAMILY's closest face,
    never a bold / italic face of another family. The variants are made
    here (`crate::test_fonts::restyled`: the source's outlines and family
    name, another weight / slant); the shipped ones: `style_file_tests`.
    ================================================================ */

    const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    const AMIRI: &[u8] = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
    const LIBERATION_SERIF: &[u8] =
        include_bytes!("../../../ts/public/fonts/LiberationSerif-Regular.ttf");

    /// The shipped boot faces plus `extra`, declared like the shell
    /// (`fonts.json` `defaults_by_script`).
    fn declared_stack(extra: &[(&str, Vec<u8>)]) -> FontStack {
        let mut faces = shipped_stack(true).faces.clone();
        for (id, bytes) in extra {
            faces.insert(
                (*id).to_string(),
                Arc::new(LoadedFont::parse((*id).to_string(), bytes.clone()).expect("parse")),
            );
        }
        FontStack::from_faces(faces, "liberation")
            .with_priority(Script::Latin, &["liberation"])
            .with_priority(Script::Arabic, &["amiri", "noto-naskh"])
            .with_priority(Script::Common, &["liberation"])
    }

    fn bold(bytes: &[u8]) -> Vec<u8> {
        crate::test_fonts::restyled(bytes, 700, false)
    }

    fn italic(bytes: &[u8]) -> Vec<u8> {
        crate::test_fonts::restyled(bytes, 400, true)
    }

    /// `(id, faux bold, faux italic)` for a run that names `family`.
    fn styled(
        stack: &FontStack,
        script: Script,
        family: Option<&str>,
        b: bool,
        i: bool,
    ) -> (String, bool, bool) {
        let (id, _, synth) = stack.resolve(script, family, b, i).expect("a face");
        (id.clone(), synth.faux_bold, synth.faux_italic)
    }

    #[test]
    fn arabic_bold_with_no_family_stays_in_the_arabic_default_family() {
        /* A loaded bold face of ANOTHER family that covers Arabic (a JIT
        Cairo Bold): it used to win every bold Arabic run. */
        let stack = declared_stack(&[("cairo-bold", bold(CAIRO))]);
        assert_eq!(
            styled(&stack, Script::Arabic, None, true, false),
            ("amiri".to_string(), true, false)
        );
        /* A Latin-only bold face (Liberation Serif Bold) used to win it
        too, shaping Arabic to `.notdef`. */
        let stack = declared_stack(&[("serif-bold", bold(LIBERATION_SERIF))]);
        let (id, face, synth) = stack
            .resolve(Script::Arabic, None, true, false)
            .expect("a face");
        assert_eq!(id, "amiri");
        assert!(face.covers('\u{0628}'));
        assert!(synth.faux_bold && !synth.faux_italic);
        /* Arabic in a font nobody has is in Times New Roman (issue #1288),
        and Noto Naskh stands in for that. */
        assert_eq!(
            styled(&stack, Script::Arabic, Some("not-loaded"), true, false),
            ("noto-naskh".to_string(), true, false)
        );
    }

    #[test]
    fn latin_italic_and_bold_with_no_family_stay_liberation() {
        let stack = declared_stack(&[("cairo-italic", italic(CAIRO)), ("cairo-bold", bold(CAIRO))]);
        assert_eq!(
            styled(&stack, Script::Latin, None, false, true),
            ("liberation".to_string(), false, true)
        );
        assert_eq!(
            styled(&stack, Script::Latin, None, true, false),
            ("liberation".to_string(), true, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, None, true, true),
            ("liberation".to_string(), true, true)
        );
        /* Script-neutral text (digits, spaces) follows the Common default. */
        assert_eq!(
            styled(&stack, Script::Common, None, true, false),
            ("liberation".to_string(), true, false)
        );
        /* Regular text is untouched. */
        assert_eq!(
            styled(&stack, Script::Latin, None, false, false),
            ("liberation".to_string(), false, false)
        );
    }

    #[test]
    fn a_default_family_s_own_bold_file_serves_bold_text() {
        let stack = declared_stack(&[
            ("cairo-bold", bold(CAIRO)),
            ("liberation-bold", bold(LIBERATION)),
            ("amiri-bold", bold(AMIRI)),
            ("liberation-italic", italic(LIBERATION)),
        ]);
        assert_eq!(
            styled(&stack, Script::Latin, None, true, false),
            ("liberation-bold".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, None, false, true),
            ("liberation-italic".to_string(), false, false)
        );
        /* Bold italic: the weight match first, the slant synthesized. */
        assert_eq!(
            styled(&stack, Script::Latin, None, true, true),
            ("liberation-bold".to_string(), false, true)
        );
        assert_eq!(
            styled(&stack, Script::Arabic, None, true, false),
            ("amiri-bold".to_string(), false, false)
        );
        /* Regular text keeps the declared regular face. */
        assert_eq!(
            styled(&stack, Script::Latin, None, false, false),
            ("liberation".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Arabic, None, false, false),
            ("amiri".to_string(), false, false)
        );
    }

    #[test]
    fn the_closest_weight_of_the_family_wins() {
        let semi = crate::test_fonts::restyled(LIBERATION, 600, false);
        let medium = crate::test_fonts::restyled(LIBERATION, 500, false);
        let stack = declared_stack(&[
            ("liberation-semibold", semi.clone()),
            ("liberation-bold", bold(LIBERATION)),
            ("liberation-medium", medium),
        ]);
        assert_eq!(
            styled(&stack, Script::Latin, None, true, false),
            ("liberation-bold".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, None, false, false),
            ("liberation".to_string(), false, false)
        );
        /* A SemiBold file is the family's bold when it has no Bold: a real
        heavy face, no faux stroke on top. */
        let stack = declared_stack(&[("liberation-semibold", semi)]);
        assert_eq!(
            styled(&stack, Script::Latin, None, true, false),
            ("liberation-semibold".to_string(), false, false)
        );
    }

    #[test]
    fn a_family_known_only_by_a_bold_file_is_not_the_default() {
        /* No declared priority: the id-sorted walk reaches Cairo Bold
        first. Regular text cannot use it, and bold text must not switch
        to it - both take Liberation Sans. */
        let mut faces = liberation_copies(&["liberation"]);
        faces.insert(
            "cairo-bold".to_string(),
            Arc::new(LoadedFont::parse("cairo-bold".into(), bold(CAIRO)).expect("parse")),
        );
        let stack = FontStack::from_faces(faces, "liberation");
        assert_eq!(
            styled(&stack, Script::Latin, None, false, false),
            ("liberation".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, None, true, false),
            ("liberation".to_string(), true, false)
        );
        /* A stack of styled faces only still answers (its first face). */
        let mut faces = HashMap::new();
        faces.insert(
            "cairo-bold".to_string(),
            Arc::new(LoadedFont::parse("cairo-bold".into(), bold(CAIRO)).expect("parse")),
        );
        let stack = FontStack::from_faces(faces, "cairo-bold");
        assert_eq!(
            styled(&stack, Script::Latin, None, false, false),
            ("cairo-bold".to_string(), false, false)
        );
    }

    #[test]
    fn a_named_family_takes_its_own_closest_face() {
        let stack = declared_stack(&[
            ("cairo-bold", bold(CAIRO)),
            ("liberation-bold", bold(LIBERATION)),
            (
                "liberation-bold-italic",
                crate::test_fonts::restyled(LIBERATION, 700, true),
            ),
        ]);
        /* The id of the family's regular face (the toolbar / a `.docx`
        "Liberation Sans" resolve to `liberation`), and its name. */
        assert_eq!(
            styled(&stack, Script::Latin, Some("liberation"), true, false),
            ("liberation-bold".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, Some("Liberation Sans"), true, false),
            ("liberation-bold".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, Some("liberation"), true, true),
            ("liberation-bold-italic".to_string(), false, false)
        );
        /* Through a substitution row: Arial -> Liberation Sans. */
        assert_eq!(
            styled(&stack, Script::Latin, Some("Arial"), true, false),
            ("liberation-bold".to_string(), false, false)
        );
        /* An id registered for a bold file stays bold on a regular run:
        an explicit id never loses a style its face has. */
        assert_eq!(
            styled(&stack, Script::Latin, Some("liberation-bold"), false, false),
            ("liberation-bold".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, Some("liberation-bold"), false, true),
            ("liberation-bold-italic".to_string(), false, false)
        );
        /* A family with no bold file synthesizes on its own face. */
        assert_eq!(
            styled(&stack, Script::Arabic, Some("amiri"), true, false),
            ("amiri".to_string(), true, false)
        );
    }

    /* Issue #709 (3) — the `metrics_from` face of a substitution row is
    picked at the run's weight / slant, the Latin declared order ranking
    the metric clone's files. */
    #[test]
    fn substitution_metrics_face_follows_the_run_style_and_the_latin_order() {
        let stack = declared_stack(&[("liberation-bold", bold(LIBERATION))]);
        let metrics = |b: bool| {
            stack
                .resolve_detailed(Script::Arabic, Some("Arial"), b, false)
                .expect("a face")
                .metrics_id
                .map(str::to_string)
        };
        assert_eq!(metrics(true).as_deref(), Some("liberation-bold"));
        assert_eq!(metrics(false).as_deref(), Some("liberation"));
        /* Two registrations of Liberation Sans: the declared Latin one
        measures (id order alone took `a-lib`). */
        let mut faces = liberation_copies(&["a-lib", "b-lib"]);
        faces.insert(
            "noto-naskh".to_string(),
            Arc::new(
                LoadedFont::parse(
                    "noto-naskh".into(),
                    include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf").to_vec(),
                )
                .expect("parse"),
            ),
        );
        let stack = FontStack::from_faces(faces, "b-lib").with_priority(Script::Latin, &["b-lib"]);
        let r = stack
            .resolve_detailed(Script::Arabic, Some("Arial"), false, false)
            .expect("a face");
        assert_eq!(r.id, "noto-naskh");
        assert_eq!(r.metrics_id, Some("b-lib"));
    }

    /* Issue #709 (1) — a named family that does not cover the run's
    script does not shape it (`.notdef`): the script's default family
    answers, with the run's weight / slant. Script-neutral text has no
    probe and keeps the named face. */
    #[test]
    fn a_named_family_without_the_script_gives_it_to_another() {
        let stack = declared_stack(&[("amiri-bold", bold(AMIRI))]);
        for named in ["liberation", "Liberation Sans"] {
            assert!(
                stack
                    .resolve_family(named, Script::Arabic, false, false)
                    .is_none(),
                "{named}"
            );
            /* Issue #1288 — as in a font nobody has. */
            for (b, i) in [(false, false), (true, true)] {
                assert_eq!(
                    styled(&stack, Script::Arabic, Some(named), b, i),
                    ("noto-naskh".to_string(), b, i),
                    "{named}"
                );
            }
            assert_eq!(
                styled(&stack, Script::Common, Some(named), false, false),
                ("liberation".to_string(), false, false),
                "{named}"
            );
        }
        /* A covering named family is untouched. */
        assert_eq!(
            styled(&stack, Script::Arabic, Some("noto-naskh"), false, false),
            ("noto-naskh".to_string(), false, false)
        );
        assert_eq!(
            styled(&stack, Script::Latin, Some("amiri"), false, false),
            ("amiri".to_string(), false, false)
        );
    }

    /* Issue #709 (2) — degenerate vertical metrics never give a zero or
    negative line / caret. */
    #[test]
    fn degenerate_line_metrics_are_clamped() {
        use crate::test_fonts::patched;
        let lm = |bytes: Vec<u8>| {
            LoadedFont::parse("f".into(), bytes)
                .expect("parse")
                .line_metrics()
        };
        /* No usable win extent (both zero) -> hhea, whose descender is
        positive (below-baseline extent negative): clamped at 0. */
        let no_win = patched(LIBERATION, b"OS/2", 74, &[0; 4]);
        let m = lm(patched(&no_win, b"hhea", 6, &50i16.to_be_bytes()));
        assert_eq!((m.ascent, m.descent), (1854, 0));
        /* hhea wholly degenerate too: the em square, baseline at 80 %. */
        let m = lm(patched(
            &no_win,
            b"hhea",
            4,
            &[(-100i16).to_be_bytes(), 50i16.to_be_bytes()].concat(),
        ));
        assert_eq!((m.ascent, m.descent), (1638, 410));
        let (a, d) = m.caret_extents(20.0);
        assert!(a > 0.0 && d > 0.0);
        /* USE_TYPO_METRICS with an empty typographic extent (Amiri sets
        the bit) takes the win rule, as if the bit were clear. */
        let os2 = crate::test_fonts::sfnt_table(AMIRI, b"OS/2")
            .expect("OS/2")
            .0;
        let fs = u16::from_be_bytes([AMIRI[os2 + 62], AMIRI[os2 + 63]]);
        assert_ne!(fs & 0x80, 0, "Amiri sets USE_TYPO_METRICS");
        let win = lm(patched(AMIRI, b"OS/2", 62, &(fs & !0x80).to_be_bytes()));
        let empty_typo = lm(patched(AMIRI, b"OS/2", 68, &[0; 4]));
        assert_eq!(empty_typo, win);
        assert!(win.ascent > 0 && win.descent > 0);
    }

    /* Issue #790 — the cluster lookup: the declared order for the
    cluster's own script, one face for ALL of it, the family's closest
    style, and `None` when no face has it or there is nothing to draw. */
    #[test]
    fn a_cluster_resolves_whole_through_the_one_walk() {
        let face = |id: &str, bytes: Vec<u8>| {
            Arc::new(LoadedFont::parse(id.to_string(), bytes).expect("parse"))
        };
        let liberation = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
        let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
        let cairo = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
        let bold = crate::test_fonts::restyled(liberation, 700, false);
        let faces: HashMap<FontId, Arc<LoadedFont>> = [
            ("liberation", liberation.to_vec()),
            /* Sorts before its regular face, as a host's file may. */
            ("lib-bold", bold),
            ("amiri", amiri.to_vec()),
            ("cairo", cairo.to_vec()),
        ]
        .into_iter()
        .map(|(id, bytes)| (id.to_string(), face(id, bytes)))
        .collect();
        let stack = FontStack::from_faces(faces, "cairo")
            .with_priority(Script::Arabic, &["cairo", "amiri"])
            .with_priority(Script::Latin, &["cairo"])
            .with_priority(Script::Common, &["liberation"]);
        let id = |text: &str, bold: bool| {
            stack
                .resolve_cluster(text, bold, false)
                .map(|r| (r.id.as_str(), r.synthesis.faux_bold))
        };
        /* Arabic: Cairo is declared first and has beh, not the beeh. */
        assert_eq!(id("\u{0628}", false), Some(("cairo", false)));
        assert_eq!(id("\u{067B}", false), Some(("amiri", false)));
        /* A base Cairo has with a mark it lacks: one face for both. */
        assert_eq!(id("q", false), Some(("cairo", false)));
        assert_eq!(id("q\u{0307}", false), Some(("amiri", false)));
        /* Only Liberation has Hebrew: its closest file, points included. */
        assert_eq!(id("\u{05E9}\u{05C1}", false), Some(("liberation", false)));
        assert_eq!(id("\u{05E9}\u{05C1}", true), Some(("lib-bold", false)));
        /* No bold Amiri: the weight is synthesized, the face stays. */
        assert_eq!(id("\u{067B}", true), Some(("amiri", true)));
        /* An invisible character never decides (nor blocks) a face. */
        assert_eq!(id("\u{2192}\u{FE0E}", false), Some(("liberation", false)));
        assert_eq!(id("\u{4E2D}", false), None);
        assert_eq!(id("\u{200D}", false), None);
        assert_eq!(id("", false), None);
    }
}
