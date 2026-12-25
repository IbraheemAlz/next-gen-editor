//! Issue #329 — metric-compatible font substitution.
//!
//! A `.docx` names the faces it was authored with (Calibri, Cambria, Times
//! New Roman, Simplified Arabic, …). When the editor does not have a named
//! face, [`crate::FontStack`] consults [`SUBSTITUTIONS`] before it falls back
//! to the per-script default: a **metric-compatible** substitute (Carlito
//! for Calibri, Liberation Sans for Arial, …) has the same advance widths,
//! so line breaks and page counts follow the original document instead of
//! drifting with whatever face the script fallback happens to pick.
//!
//! The table is keyed on **(family, script class)**, not the family alone:
//! the Latin metric clones (Liberation, Carlito, Selawik, …) carry no Arabic
//! glyphs, so Arabic text in a run named "Arial" or "Times New Roman" (the
//! stock Office theme's complex-script fonts) needs an Arabic substitute of
//! its own. None of the Arabic rows is metric-compatible — no OFL clone of
//! Simplified Arabic / Traditional Arabic exists — they pick the closest
//! shipped style (Naskh for the simplified faces, the classical Amiri for
//! the traditional ones).
//!
//! Sources: the rows are public metric-compatibility facts — each clone's
//! own documentation states the face it is metric-compatible with
//! (Liberation Sans / Serif / Mono ↔ Arial / Times New Roman / Courier New,
//! Carlito ↔ Calibri, Caladea ↔ Cambria, Gelasio ↔ Georgia, Selawik ↔
//! Segoe UI). All substitutes are SIL OFL 1.1.
//!
//! Matching is by [`family_key`]: case-, quote- and separator-insensitive,
//! so `"Times New Roman"`, `times-new-roman` (the engine's slugged
//! resolution id) and `'TIMES  NEW ROMAN'` are the same family.

use crate::fonts::{LineMetrics, ScriptOffsets};
use crate::script::Script;
use std::cell::RefCell;
use std::collections::HashMap;

/// The script class a substitution row applies to — which `<w:rFonts>`
/// slot's text the substitute must cover (ECMA-376 Part 1 §17.3.2.26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptClass {
    /// Latin / Greek / Cyrillic / symbols — the `ascii` / `hAnsi` slots.
    Latin,
    /// Arabic — the complex-script (`cs`) slot the Arabic rows serve.
    ComplexScript,
}

impl ScriptClass {
    /// The class a coarse [`Script`] is substituted under: Arabic is the
    /// only complex script the shipped substitutes cover; every other
    /// script (Latin, the script-neutral `Common`, `Other`) takes the
    /// Latin rows.
    pub fn of(script: Script) -> ScriptClass {
        match script {
            Script::Arabic => ScriptClass::ComplexScript,
            _ => ScriptClass::Latin,
        }
    }

    /// A character a substitute must map for this class (the same probes
    /// [`crate::FontStack::from_faces`] classifies faces with): BEH for
    /// Arabic, `A` for Latin.
    pub fn probe(self) -> char {
        match self {
            ScriptClass::ComplexScript => '\u{0628}',
            ScriptClass::Latin => 'A',
        }
    }
}

/// One row of [`SUBSTITUTIONS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Substitution {
    /// The family a document names (display spelling; matched through
    /// [`family_key`]).
    pub family: &'static str,
    /// The script class whose text the row substitutes.
    pub class: ScriptClass,
    /// Substitute family names in preference order; the first one the
    /// font stack holds (and that covers the class's script) wins.
    pub substitutes: &'static [&'static str],
    /// `true` when the substitutes are metric-compatible with `family`
    /// (same advance widths — line breaks follow the original). `false`
    /// marks a closest-style pick (every Arabic row).
    pub metric_compatible: bool,
    /// The family whose line metrics stand in for the ORIGINAL face's when
    /// the substitute's own differ: Arabic text in a run named "Arial" is
    /// shaped with an Arabic face, but Word lays it out with Arial's line
    /// height — which Liberation Sans (Arial's metric clone) carries. A
    /// family no shipped face measures like is named itself and answers by
    /// its [`published_line_metrics`]. `None` uses the substitute's own
    /// metrics; so does a face that is not loaded.
    pub metrics_from: Option<&'static str>,
}

/// Issue #474 — `(family, ascent, descent, script letters)` in 2048ths of an
/// em: what Word makes a line of a family from ([`LineMetrics`]: the `usWin`
/// extent with the external leading) that no face shipped here measures like.
/// Caladea and Gelasio have the widths of Cambria and Georgia, not their line
/// height (1.150 for 1.172 em, 1.270 for 1.136 em); the Arabic families have
/// no clone at all.
///
/// Facts. The first six each from two public listings of the files that agree
/// (Georgia and Tahoma: Capsize's `systemFonts.json`, MIT, and Wine's own
/// Tahoma among them). The others are issue #1288's, read off the pages of
/// Word's own PDF (24 and 25 December 2026, two or three lines of 24 pt in each
/// family, `fonts` and `fonts-more` of `tools/layout-compare/make_probes.py`),
/// which also has the six as they stand here. Most of these families have no
/// substitute: see [`published_family`]. The last three numbers, as the files
/// inside that PDF say: how far the font asks raised and lowered letters to
/// stand off the baseline, and their size ([`ScriptOffsets`]).
const PUBLISHED: &[(&str, i16, i16, [i16; 3])] = &[
    ("Cambria", 1946, 455, [503, 156, 1331]),
    ("Georgia", 1878, 449, [542, 155, 1331]),
    ("Tahoma", 2049, 423, [928, 293, 1331]),
    ("Simplified Arabic", 2416, 979, [928, 293, 1331]),
    ("Traditional Arabic", 2036, 1025, [928, 293, 1331]),
    ("Sakkal Majalla", 1810, 1050, [977, 283, 1331]),
    ("Aptos", 1923, 577, [717, 154, 1229]),
    ("Verdana", 2059, 430, [928, 293, 1331]),
    ("Trebuchet MS", 1923, 455, [928, 293, 1331]),
    ("Garamond", 1765, 539, [469, 189, 1331]),
    ("Book Antiqua", 1967, 578, [496, 184, 1331]),
    ("Palatino Linotype", 2150, 613, [560, 0, 1230]),
    ("Century Gothic", 2059, 451, [530, 138, 1331]),
    ("Franklin Gothic Book", 1877, 445, [502, 136, 1331]),
    ("Gill Sans MT", 1903, 472, [424, 141, 1331]),
    ("Candara", 1950, 550, [928, 293, 1331]),
    ("Corbel", 1950, 550, [976, 286, 1331]),
    ("Constantia", 1950, 550, [976, 286, 1331]),
    ("Consolas", 1884, 514, [977, 287, 1331]),
    ("Symbol", 2059, 450, [928, 293, 1331]),
    ("Wingdings", 1841, 432, [790, 790, 1230]),
    ("Wingdings 2", 1727, 432, [790, 790, 1230]),
    ("Wingdings 3", 1900, 432, [790, 790, 1230]),
    ("Webdings", 1638, 410, [790, 790, 1230]),
    ("Arabic Typesetting", 1435, 899, [928, 293, 1331]),
    ("Dubai", 2312, 1145, [717, 154, 1229]),
    ("MS Gothic", 2067, 595, [1760, 736, 1024]),
    ("Arial Narrow", 1888, 431, [523, 147, 1331]),
    ("Arial Black", 2254, 634, [439, 130, 1331]),
    ("Comic Sans MS", 2257, 597, [928, 293, 1331]),
    ("Impact", 2066, 432, [800, 0, 1081]),
    ("Lucida Console", 1616, 432, [469, 163, 1331]),
    ("Lucida Sans Unicode", 2246, 901, [496, 163, 1331]),
    ("Lucida Sans", 1984, 427, [790, 790, 1065]),
    ("Lucida Bright", 1984, 427, [790, 790, 1065]),
    ("Century", 2019, 442, [527, 135, 1331]),
    ("Century Schoolbook", 2019, 442, [527, 135, 1331]),
    ("Bookman Old Style", 1941, 469, [488, 163, 1331]),
    ("Rockwell", 1937, 468, [840, 300, 1360]),
    ("Tw Cen MT", 1753, 477, [495, 136, 1331]),
    ("Franklin Gothic Medium", 1877, 445, [502, 136, 1331]),
    ("Microsoft Sans Serif", 1888, 430, [977, 283, 1331]),
    ("Calisto MT", 1894, 470, [870, 290, 1229]),
    ("Goudy Old Style", 1963, 491, [840, 300, 1230]),
    ("Perpetua", 1679, 668, [385, 186, 1331]),
    ("Baskerville Old Face", 1805, 531, [910, 0, 852]),
    ("Bell MT", 1646, 545, [715, 155, 1230]),
    ("Bodoni MT", 1878, 578, [475, 186, 1331]),
    ("Californian FB", 1803, 523, [928, 293, 1331]),
    ("High Tower Text", 1840, 543, [928, 293, 1331]),
    ("Monotype Corsiva", 1685, 619, [493, 183, 1331]),
    ("Brush Script MT", 1820, 692, [368, 151, 1331]),
    ("Papyrus", 2155, 1068, [977, 283, 1331]),
    ("Bahnschrift", 2036, 422, [716, 153, 1229]),
    ("Sylfaen", 2062, 635, [580, 0, 1229]),
    ("Segoe UI", 2210, 514, [977, 283, 1331]),
    ("Segoe UI Symbol", 2210, 514, [977, 283, 1331]),
    ("Ebrima", 2261, 514, [977, 283, 1331]),
    ("Nirmala UI", 2210, 514, [977, 283, 1331]),
    ("Leelawadee UI", 2210, 514, [977, 283, 1331]),
    ("Sitka Text", 2063, 498, [977, 287, 1331]),
    ("Tenorite", 1952, 506, [716, 153, 1229]),
    ("Grandview", 2036, 422, [716, 153, 1229]),
    ("Seaford", 2152, 448, [716, 153, 1229]),
    ("Skeena", 1993, 465, [1345, 289, 2314]),
    ("Bierstadt", 1930, 532, [716, 153, 1229]),
    ("Avenir Next LT Pro", 1972, 512, [716, 153, 1229]),
    ("Amasis MT Pro", 1968, 489, [717, 154, 1229]),
    ("Walbaum Text", 2103, 627, [716, 153, 1229]),
    ("Posterama", 2134, 590, [977, 287, 1331]),
    ("Gill Sans Nova", 2054, 612, [717, 154, 1229]),
    ("Georgia Pro", 1549, 444, [542, 155, 1331]),
    ("Rockwell Nova", 2099, 600, [717, 154, 1229]),
    ("Open Sans", 2189, 600, [977, 287, 1331]),
    ("Roboto", 1946, 512, [977, 287, 1331]),
    ("Montserrat", 1982, 514, [717, 154, 1229]),
    ("MS Mincho", 2067, 595, [1760, 736, 1024]),
    ("SimSun", 2067, 595, [1024, 128, 1024]),
    ("Microsoft YaHei", 2581, 939, [581, 182, 1331]),
    ("Malgun Gothic", 2645, 896, [700, 285, 1331]),
    ("Yu Gothic", 2411, 1026, [0, 307, 1579]),
    ("Yu Mincho", 2432, 1004, [717, 154, 1229]),
    ("Andalus", 2263, 863, [928, 293, 1331]),
    ("Aldhabi", 2853, 731, [404, 0, 1489]),
    ("Simplified Arabic Fixed", 1638, 598, [928, 293, 1331]),
    ("Urdu Typesetting", 2806, 682, [928, 293, 1331]),
    ("Microsoft Uighur", 1400, 648, [976, 286, 1331]),
    ("Arial Unicode MS", 2602, 963, [523, 152, 1331]),
    /* Its Arabic letters, without the room Word gives an East Asian font. */
    ("Arial Unicode MS Arabic", 2189, 555, [523, 152, 1331]),
];

/// The bold files whose lines are not those of the regular file, as
/// [`PUBLISHED`]. Those of Arial, Calibri, Cambria, Georgia, Sakkal Majalla and
/// Verdana agree with theirs in the same PDF.
const BOLD_FILES: &[(&str, i16, i16, [i16; 3])] =
    &[("Traditional Arabic Bold", 2095, 1044, [928, 293, 1331])];

fn published(family: &str) -> Option<&'static (&'static str, i16, i16, [i16; 3])> {
    let mut rows = PUBLISHED.iter().chain(BOLD_FILES);
    rows.find(|row| row.0 == family)
}

/// Whose published lines text in `family` has at this weight: its own, or those
/// of its bold file.
pub(crate) fn published_file(family: &str, bold: bool) -> Option<&'static str> {
    let mut bolds = BOLD_FILES.iter().filter(|_| bold);
    let own = bolds.find(|row| row.0.strip_suffix(" Bold") == Some(family));
    own.or_else(|| published(family)).map(|row| row.0)
}

/// The line metrics [`PUBLISHED`] has for `family`, spelled as there.
pub fn published_line_metrics(family: &str) -> Option<LineMetrics> {
    published(family).map(|&(_, ascent, descent, _)| LineMetrics {
        units_per_em: 2048,
        ascent: ascent.into(),
        descent: descent.into(),
        line_gap: 0,
    })
}

/// What [`PUBLISHED`] has of the script letters of `family`, spelled as there.
pub(crate) fn published_script_offsets(family: &str) -> Option<ScriptOffsets> {
    published(family).map(|row| ScriptOffsets::asked(row.3, 2048))
}

/// Issue #1288 — how large letters raised or lowered in `family` are, of the
/// text beside them.
pub fn script_scale(family: Option<&str>) -> f32 {
    let name = family.and_then(table_name);
    name.and_then(published_script_offsets)
        .map_or(ScriptOffsets::USUAL_SIZE, |asked| asked.size)
}

/// What the tables of this module know of a family.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Known {
    /// The name they have it by: its own in their spelling, else that of the
    /// family it is a cut of, the longest one its name begins with. `Aptos
    /// Narrow` and `Segoe UI Light` have the lines of `Aptos` and `Segoe UI`; a
    /// cut that differs has a row (`Arial Black`).
    name: Option<&'static str>,
    /// The [`SUBSTITUTIONS`] row of that name for Latin text, and for that of a
    /// complex script.
    latin: Option<&'static Substitution>,
    complex: Option<&'static Substitution>,
    /// See [`is_own`].
    own: bool,
}

impl Known {
    fn of(family: &str) -> Self {
        let substituted = SUBSTITUTIONS.iter().map(|row| row.family);
        let names = substituted.chain(PUBLISHED.iter().map(|row| row.0));
        let known = names.filter(|name| begins_with(family, name));
        let name = known.max_by_key(|name| name.len());
        let row = |class| {
            let mut rows = SUBSTITUTIONS.iter();
            rows.find(|row| row.class == class && Some(row.family) == name)
        };
        let shown = SUBSTITUTIONS.iter().flat_map(|row| row.substitutes);
        let mut shown = shown.chain(&["liberation", "noto-naskh"]);
        Self {
            name,
            latin: row(ScriptClass::Latin),
            complex: row(ScriptClass::ComplexScript),
            own: shown.any(|name| same_family(name, family)),
        }
    }
}

/// Of how many families [`known`] keeps the answer: more than any document
/// names, and few enough for one that names a new font for every word.
const MAX_KNOWN: usize = 1024;

/// Issue #1492 — [`Known::of`], asked once of each name: every word that is
/// measured asks for the font of its text, and the tables have ninety rows.
fn known(family: &str) -> Known {
    thread_local! {
        static ASKED: RefCell<HashMap<String, Known>> = RefCell::default();
    }
    ASKED.with_borrow_mut(|asked| {
        if let Some(known) = asked.get(family) {
            return *known;
        }
        if asked.len() >= MAX_KNOWN {
            asked.clear();
        }
        let known = Known::of(family);
        asked.insert(family.to_string(), known);
        known
    })
}

/// See [`Known::name`].
fn table_name(family: &str) -> Option<&'static str> {
    known(family).name
}

/// Whether `family` is one of the editor's own, that stand in for others: by
/// its name, or by the id the document model has for it
/// (`engine::FontFamily::id`). While no face of it is loaded the default's shows
/// its text with its own lines: nothing stands in for a stand-in.
pub(crate) fn is_own(family: &str) -> bool {
    known(family).own
}

/// Whether the tables of this module know a font of this name.
pub(crate) fn is_known(family: &str) -> bool {
    table_name(family).is_some()
}

/// Issue #1288 — the family of [`PUBLISHED`] whose lines text of `class` in
/// `family` has while no loaded face stands in for it. It shows in the
/// script's default face, and its lines are as high as in its own font all
/// the same: a page in Aptos or Verdana holds as many lines as in Word (the
/// widths, and so the line ends, are the default face's), and a line behind
/// Word's bullet (`Symbol`) is as high as there.
pub fn published_family(family: &str, class: ScriptClass) -> Option<&'static str> {
    let measured = match substitution_for(family, class) {
        Some(row) => row.metrics_from?,
        /* None of them has Arabic letters: those are another font's. */
        None if class == ScriptClass::Latin => table_name(family)?,
        None => return None,
    };
    published(measured).map(|row| row.0)
}

const NASKH: &[&str] = &["Noto Naskh Arabic", "Amiri"];
const TRADITIONAL: &[&str] = &["Amiri", "Scheherazade New"];

const fn latin(family: &'static str, substitutes: &'static [&'static str]) -> Substitution {
    Substitution {
        family,
        class: ScriptClass::Latin,
        substitutes,
        metric_compatible: true,
        metrics_from: None,
    }
}

const fn arabic(
    family: &'static str,
    substitutes: &'static [&'static str],
    metrics_from: Option<&'static str>,
) -> Substitution {
    Substitution {
        family,
        class: ScriptClass::ComplexScript,
        substitutes,
        metric_compatible: false,
        metrics_from,
    }
}

/// Issue #329 — the substitution table, consulted by
/// [`crate::FontStack::resolve_family`] after an exact / name match and
/// before the per-script fallback. Keyed on (family, script class).
pub static SUBSTITUTIONS: &[Substitution] = &[
    /* Latin — metric-compatible clones. */
    latin("Calibri", &["Carlito"]),
    /* Word's stock heading face ("+Headings" in the Office 2013–2022
    theme). Carlito ships no Light weight; the regular face keeps the
    Calibri family's widths closer than any script fallback. */
    Substitution {
        metric_compatible: false,
        ..latin("Calibri Light", &["Carlito"])
    },
    Substitution {
        metrics_from: Some("Cambria"),
        ..latin("Cambria", &["Caladea"])
    },
    /* The same letters, in the family Word names in every formula. */
    Substitution {
        metrics_from: Some("Cambria"),
        ..latin("Cambria Math", &["Caladea"])
    },
    latin("Arial", &["Liberation Sans"]),
    latin("Helvetica", &["Liberation Sans"]),
    latin("Arimo", &["Liberation Sans"]),
    latin("Arabic Transparent", &["Liberation Sans"]),
    latin("PT Bold Heading", &["Liberation Sans"]),
    latin("Times New Roman", &["Liberation Serif"]),
    latin("Times", &["Liberation Serif"]),
    latin("Tinos", &["Liberation Serif"]),
    latin("Courier New", &["Liberation Mono"]),
    latin("Courier", &["Liberation Mono"]),
    latin("Cousine", &["Liberation Mono"]),
    Substitution {
        metrics_from: Some("Georgia"),
        ..latin("Georgia", &["Gelasio"])
    },
    /* Selawik has its lines, and asks for other raised letters. */
    Substitution {
        metrics_from: Some("Segoe UI"),
        ..latin("Segoe UI", &["Selawik"])
    },
    /* Arabic faces Word documents name (none has an OFL metric clone). */
    arabic("Simplified Arabic", NASKH, Some("Simplified Arabic")),
    arabic("Sakkal Majalla", NASKH, Some("Sakkal Majalla")),
    arabic(
        "Traditional Arabic",
        TRADITIONAL,
        Some("Traditional Arabic"),
    ),
    arabic(
        "Arabic Typesetting",
        TRADITIONAL,
        Some("Arabic Typesetting"),
    ),
    arabic("Dubai", NASKH, Some("Dubai")),
    arabic("Andalus", TRADITIONAL, Some("Andalus")),
    arabic("Aldhabi", TRADITIONAL, Some("Aldhabi")),
    arabic("Urdu Typesetting", TRADITIONAL, Some("Urdu Typesetting")),
    arabic(
        "Simplified Arabic Fixed",
        NASKH,
        Some("Simplified Arabic Fixed"),
    ),
    arabic("Microsoft Uighur", NASKH, Some("Microsoft Uighur")),
    arabic("Microsoft Sans Serif", NASKH, Some("Microsoft Sans Serif")),
    arabic("Arial Unicode MS", NASKH, Some("Arial Unicode MS Arabic")),
    /* Word sets both in Arial. */
    arabic("Arabic Transparent", NASKH, Some("Liberation Sans")),
    arabic("PT Bold Heading", NASKH, Some("Liberation Sans")),
    /* Latin-named faces in Arabic runs: Office's theme complex-script
    fonts (Arial body, Times New Roman headings) and the UI faces. The
    Latin clones above carry no Arabic glyphs; the line metrics come from
    the original's Latin clone, which shares its vertical metrics, else from
    the original itself. */
    arabic("Arial", NASKH, Some("Liberation Sans")),
    arabic("Times New Roman", NASKH, Some("Liberation Serif")),
    arabic("Tahoma", NASKH, Some("Tahoma")),
    arabic("Segoe UI", NASKH, Some("Segoe UI")),
    arabic("Calibri", NASKH, Some("Carlito")),
    arabic("Calibri Light", NASKH, Some("Carlito")),
    arabic("Cambria", NASKH, Some("Liberation Serif")),
    arabic("Cambria Math", NASKH, Some("Liberation Serif")),
    arabic("Courier New", NASKH, Some("Liberation Mono")),
    /* Issue #1288 — families without Arabic letters: Word sets them in Arial,
    Times New Roman or Courier New, and the line is as high as in that one
    (measured, as [`PUBLISHED`]). */
    arabic("Aptos", NASKH, Some("Liberation Sans")),
    arabic("Verdana", NASKH, Some("Liberation Sans")),
    arabic("Trebuchet MS", NASKH, Some("Liberation Sans")),
    arabic("Century Gothic", NASKH, Some("Liberation Sans")),
    arabic("Franklin Gothic Book", NASKH, Some("Liberation Sans")),
    arabic("Gill Sans MT", NASKH, Some("Liberation Sans")),
    arabic("Candara", NASKH, Some("Liberation Sans")),
    arabic("Corbel", NASKH, Some("Liberation Sans")),
    arabic("Garamond", NASKH, Some("Liberation Serif")),
    arabic("Book Antiqua", NASKH, Some("Liberation Serif")),
    arabic("Palatino Linotype", NASKH, Some("Liberation Serif")),
    arabic("Constantia", NASKH, Some("Liberation Serif")),
    arabic("Georgia", NASKH, Some("Liberation Serif")),
    arabic("Consolas", NASKH, Some("Liberation Mono")),
];

/// Normalize a font family name (or a slugged resolution id) to its
/// matching key: trimmed, surrounding quotes dropped, ASCII-lowercased,
/// whitespace / `-` / `_` runs collapsed to one `-`. `"Times New Roman"`,
/// `"times-new-roman"` and `" 'TIMES_NEW  ROMAN' "` all key as
/// `times-new-roman`. Empty for a blank name.
pub fn family_key(name: &str) -> String {
    family_words(name)
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

/// The words two spellings of one family share.
fn family_words(name: &str) -> impl Iterator<Item = &str> {
    name.trim()
        .trim_matches(['"', '\''])
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
}

/// Issue #430 — whether `a` and `b` have one [`family_key`], without making
/// either. A blank name is no family.
pub fn same_family(a: &str, b: &str) -> bool {
    begins_with(a, b) && begins_with(b, a)
}

/// Whether the words of `family` begin with those of `name`, which has one.
fn begins_with(family: &str, name: &str) -> bool {
    let (mut words, mut name) = (family_words(family), family_words(name).peekable());
    name.peek().is_some() && name.all(|w| words.next().is_some_and(|v| v.eq_ignore_ascii_case(w)))
}

/// Issue #430 — `family` as the font itself spells it, when the table knows
/// it: "Segoe UI" for `segoe-ui`, which no rule for capitals finds.
pub fn known_spelling(family: &str) -> Option<&'static str> {
    SUBSTITUTIONS
        .iter()
        .map(|row| row.family)
        .find(|name| same_family(name, family))
}

/// The [`SUBSTITUTIONS`] row for `family` (any spelling — see
/// [`family_key`]) in `class`, if the table has one: a cut without a row of its
/// own has its family's ([`Known::name`]).
pub fn substitution_for(family: &str, class: ScriptClass) -> Option<&'static Substitution> {
    let known = known(family);
    match class {
        ScriptClass::Latin => known.latin,
        ScriptClass::ComplexScript => known.complex,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_key_folds_case_quotes_and_separators() {
        assert_eq!(family_key("Times New Roman"), "times-new-roman");
        assert_eq!(family_key("times-new-roman"), "times-new-roman");
        assert_eq!(family_key(" 'TIMES_NEW  ROMAN' "), "times-new-roman");
        assert_eq!(family_key("\"Calibri\""), "calibri");
        assert_eq!(family_key("   "), "");
    }

    /// Issue #430 — two spellings are one family exactly when their keys are.
    #[test]
    fn same_family_is_an_equal_key() {
        let names = [
            "Times New Roman",
            " 'TIMES_NEW  ROMAN' ",
            "times-new-roman",
            "Times New Roman PS",
            "Times",
            "\"Calibri\"",
            "",
            " ",
        ];
        for a in names {
            for b in names {
                let equal = family_key(a) == family_key(b) && !family_key(a).is_empty();
                assert_eq!(same_family(a, b), equal, "{a:?} / {b:?}");
            }
        }
        assert_eq!(known_spelling("segoe-ui"), Some("Segoe UI"));
        assert_eq!(known_spelling("hp-simplified"), None);
    }

    #[test]
    fn rows_key_on_family_and_script_class() {
        let arial = substitution_for("Arial", ScriptClass::Latin).expect("Arial latin");
        assert_eq!(arial.substitutes, &["Liberation Sans"]);
        assert!(arial.metric_compatible);
        let arial_cs =
            substitution_for("arial", ScriptClass::ComplexScript).expect("Arial complex script");
        assert_eq!(arial_cs.substitutes, NASKH);
        assert_eq!(arial_cs.metrics_from, Some("Liberation Sans"));
        assert!(!arial_cs.metric_compatible);
        /* An Arabic face has no Latin row: its Latin text keeps the
        script fallback. */
        assert!(substitution_for("Simplified Arabic", ScriptClass::Latin).is_none());
        assert_eq!(
            substitution_for("simplified-arabic", ScriptClass::ComplexScript)
                .map(|r| r.substitutes),
            Some(NASKH)
        );
        assert_eq!(
            substitution_for("Traditional Arabic", ScriptClass::ComplexScript)
                .map(|r| r.substitutes),
            Some(TRADITIONAL)
        );
        assert!(substitution_for("Comic Sans MS", ScriptClass::Latin).is_none());
        assert!(substitution_for("", ScriptClass::Latin).is_none());
    }

    /// Issue #1492 — also behind more names than are kept.
    #[test]
    fn a_name_has_one_answer_however_often_it_is_asked() {
        let rows = SUBSTITUTIONS.iter().map(|row| row.family);
        let names = rows.chain(PUBLISHED.iter().map(|row| row.0));
        let names: Vec<&str> = names
            .chain(["Aptos Narrow", "house & co", "carlito", "liberation", ""])
            .collect();
        for _ in 0..3 {
            for name in &names {
                assert_eq!(known(name), Known::of(name), "{name}");
            }
            (0..MAX_KNOWN).for_each(|n| assert_eq!(known(&format!("Font {n}")).name, None));
        }
    }

    #[test]
    fn every_row_is_unique_per_class() {
        for (i, a) in SUBSTITUTIONS.iter().enumerate() {
            for b in &SUBSTITUTIONS[i + 1..] {
                assert!(
                    !(a.class == b.class && family_key(a.family) == family_key(b.family)),
                    "duplicate row {} / {:?}",
                    a.family,
                    a.class
                );
            }
            assert!(!a.substitutes.is_empty(), "{} has no substitute", a.family);
        }
    }

    /* Issue #329 — every substitute the editor ships (`ts/public/fonts/`,
    registered under its `fonts.json` id) answers to the spelling the
    table uses, through its `name` table, and covers its row's class:
    a typo in a row or a renamed font file fails here, not as a silent
    fallback in the field. Issue #474: every name a row lists is a face
    the editor ships (`every_listed_substitute_is_a_shipped_face`) — a
    listed fallback nothing can resolve is dead table. */
    const SHIPPED: &[(&str, &[u8])] = &[
        (
            "amiri",
            include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf"),
        ),
        (
            "liberation",
            include_bytes!("../../../ts/public/fonts/LiberationSans-Regular.ttf"),
        ),
        (
            "noto-naskh",
            include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf"),
        ),
        (
            "carlito",
            include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
        ),
        (
            "caladea",
            include_bytes!("../../../ts/public/fonts/Caladea-Regular.ttf"),
        ),
        (
            "liberation-serif",
            include_bytes!("../../../ts/public/fonts/LiberationSerif-Regular.ttf"),
        ),
        (
            "liberation-mono",
            include_bytes!("../../../ts/public/fonts/LiberationMono-Regular.ttf"),
        ),
        (
            "gelasio",
            include_bytes!("../../../ts/public/fonts/Gelasio-Regular.ttf"),
        ),
        (
            "selawik",
            include_bytes!("../../../ts/public/fonts/Selawik-Regular.ttf"),
        ),
        (
            "scheherazade-new",
            include_bytes!("../../../ts/public/fonts/ScheherazadeNew-Regular.ttf"),
        ),
    ];

    /// The shipped faces as a font stack, minus any id in `without`.
    fn shipped_stack(without: &[&str]) -> crate::FontStack {
        use crate::{FontStack, LoadedFont};
        use std::collections::HashMap;
        use std::sync::Arc;
        let faces: HashMap<String, Arc<LoadedFont>> = SHIPPED
            .iter()
            .filter(|(id, _)| !without.contains(id))
            .map(|(id, bytes)| {
                let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("parse");
                (id.to_string(), Arc::new(face))
            })
            .collect();
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn every_shipped_substitute_resolves_through_its_name_table() {
        use crate::{FamilyMatch, Script};
        let stack = shipped_stack(&[]);
        for row in SUBSTITUTIONS {
            let script = match row.class {
                ScriptClass::Latin => Script::Latin,
                ScriptClass::ComplexScript => Script::Arabic,
            };
            let r = stack
                .resolve_family(row.family, script, false, false)
                .unwrap_or_else(|| {
                    panic!("{} / {:?} has no shipped substitute", row.family, row.class)
                });
            assert!(
                matches!(r.matched, FamilyMatch::Substituted(m) if std::ptr::eq(m, row)),
                "{} / {:?} resolved {:?}",
                row.family,
                row.class,
                r.matched
            );
            assert!(r.face.covers(row.class.probe()));
            /* The first listed substitute wins while it is loaded
            (Scheherazade New only ever follows Amiri). */
            assert_eq!(
                family_key(row.substitutes[0]),
                family_key(&r.face.family_names()[0]),
                "{}",
                row.family
            );
            if let Some(m) = row.metrics_from {
                let id = r
                    .metrics_id
                    .unwrap_or_else(|| panic!("{}: nobody measures {m}", row.family));
                match stack.face(id) {
                    Some(face) => {
                        assert_eq!(family_key(m), family_key(&face.family_names()[0]));
                        assert!(published_line_metrics(m).is_none(), "{m} ships");
                    }
                    None => assert_eq!(id, m),
                }
                assert!(stack.line_metrics(id).is_some(), "{m}");
            }
        }
    }

    /* Issue #474 — a line of a replaced family is as high as Word makes it
    in the family itself: 12 pt Cambria 14.07 pt (Caladea alone: 13.8),
    Georgia 13.63 (Gelasio: 15.23), Arabic in Tahoma 14.48 (Naskh: 20.44). */
    #[test]
    fn a_line_is_as_high_as_in_the_replaced_family() {
        let stack = shipped_stack(&[]);
        let em = |family: &str, script| {
            let r = stack.resolve_family(family, script, false, false).unwrap();
            let of = r.metrics_id.and_then(|id| stack.line_metrics(id));
            of.unwrap_or(r.face.line_metrics()).line_height_em()
        };
        for (family, script, want) in [
            ("Cambria", Script::Latin, 1.1724),
            ("Cambria Math", Script::Latin, 1.1724),
            ("Georgia", Script::Latin, 1.1362),
            ("Calibri", Script::Latin, 1.2207),
            ("Segoe UI", Script::Latin, 1.3301),
            ("Cambria", Script::Arabic, 1.1499),
            ("Tahoma", Script::Arabic, 1.2070),
            ("Arial", Script::Arabic, 1.1499),
            ("Simplified Arabic", Script::Arabic, 1.6577),
            ("Traditional Arabic", Script::Arabic, 1.4946),
            ("Sakkal Majalla", Script::Arabic, 1.3965),
        ] {
            let got = em(family, script);
            assert!((got - want).abs() < 1e-4, "{family} {script:?}: {got}");
        }
        /* A family by its own name keeps its own lines. */
        assert!((em("Caladea", Script::Latin) - 1.15).abs() < 1e-4);
        assert!((em("Gelasio", Script::Latin) - 1.2695).abs() < 1e-4);
    }
    /* Issue #474 — a row may only list a family the editor ships: every
    name of every row answers, through its `name` table, to one of the
    shipped faces, and that face covers the row's class. The `fonts.json`
    `substitutes` list is the shell's half of the same promise
    (`tools/harness-fonts` pins it against the manifest), so a row naming
    an unshipped face - Scheherazade New used to be one - fails here. */
    #[test]
    fn every_listed_substitute_is_a_shipped_face() {
        use crate::LoadedFont;
        for row in SUBSTITUTIONS {
            for name in row.substitutes {
                let shipped = SHIPPED.iter().any(|(id, bytes)| {
                    let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("parse");
                    face.family_names()
                        .iter()
                        .any(|n| family_key(n) == family_key(name))
                        && face.covers(row.class.probe())
                });
                assert!(
                    shipped,
                    "{} / {:?} lists {name}, which no shipped face provides",
                    row.family, row.class
                );
            }
        }
    }

    /* Issue #474 — Scheherazade New is reachable, not just present: with
    Amiri (the first listed substitute) out of the stack, Traditional
    Arabic and Arabic Typesetting resolve to it as a substitution row. */
    #[test]
    fn scheherazade_new_follows_amiri_for_the_traditional_arabic_rows() {
        use crate::{FamilyMatch, Script};
        let stack = shipped_stack(&["amiri"]);
        for family in ["Traditional Arabic", "Arabic Typesetting"] {
            let r = stack
                .resolve_family(family, Script::Arabic, false, false)
                .unwrap_or_else(|| panic!("{family} resolves nothing without Amiri"));
            assert!(matches!(r.matched, FamilyMatch::Substituted(_)), "{family}");
            assert_eq!(
                family_key(&r.face.family_names()[0]),
                family_key("Scheherazade New"),
                "{family}"
            );
            assert!(r.face.covers(ScriptClass::ComplexScript.probe()));
        }
    }
}
