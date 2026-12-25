//! Issue #1454 — the letters of a language. Many are written in one script:
//! Urdu has a 4, a 6 and a 7 of its own, the Turkish i keeps its dot behind an
//! f. A font has such forms in the language systems of its `GSUB` and `GPOS`
//! tables and sets them where the shaper is told the language.

use crate::fonts::LoadedFont;
use rustybuzz::ttf_parser::Tag;
use rustybuzz::ttf_parser::opentype_layout::LayoutTable;
use rustybuzz::{Face, Language, UnicodeBuffer};

/// The languages fonts have forms for: the subtag of ISO 639 and OpenType's own
/// name.
const LANGUAGES: [(&str, &[u8; 4]); 33] = [
    /* In Arabic letters. Amiri sets the first of two tehs closer in Arabic than
    in a text it is told nothing of. */
    ("ar", b"ARA "),
    ("ckb", b"KUR "),
    ("fa", b"FAR "),
    ("ks", b"KSH "),
    ("ku", b"KUR "),
    ("ky", b"KIR "),
    ("ms", b"MLY "),
    ("ps", b"PAS "),
    ("rhg", b"RHG "),
    ("sd", b"SND "),
    ("ug", b"UYG "),
    ("ur", b"URD "),
    ("wo", b"WLF "),
    /* In Latin ones. */
    ("az", b"AZE "),
    ("ca", b"CAT "),
    ("crh", b"CRT "),
    ("gaa", b"GAD "),
    ("kk", b"KAZ "),
    ("mh", b"MAH "),
    ("mo", b"MOL "),
    ("nl", b"NLD "),
    ("pl", b"PLK "),
    ("ro", b"ROM "),
    ("se", b"NSM "),
    ("sma", b"SSM "),
    ("smj", b"LSM "),
    ("smn", b"ISM "),
    ("sms", b"SKS "),
    ("tr", b"TRK "),
    ("tt", b"TAT "),
    /* In Cyrillic ones. */
    ("bg", b"BGR "),
    ("mk", b"MKD "),
    ("sr", b"SRB "),
];

/// How many language systems of a file are looked at (Scheherazade New has 8).
const MAX_SYSTEMS: usize = 512;

/// The forms of one of [`LANGUAGES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageForms(u8);

impl LanguageForms {
    /// Of the language a document names (`ur-PK`). `None`: no font has any.
    pub fn of(language: &str) -> Option<Self> {
        let subtag = language.split('-').next()?;
        let named = |row: &(&str, _)| row.0.eq_ignore_ascii_case(subtag);
        LANGUAGES.iter().position(named).map(|row| Self(row as u8))
    }

    /// Turkish or Azerbaijani: the capital of their `i` keeps its dot.
    pub fn is_turkic(self) -> bool {
        matches!(LANGUAGES[usize::from(self.0)].0, "az" | "tr")
    }

    /// As the shaper is told it.
    pub(crate) fn language(self) -> Option<Language> {
        LANGUAGES[usize::from(self.0)].0.parse().ok()
    }

    /// The letters `tag`, a language system of a font, is for.
    fn of_system(tag: Tag) -> impl Iterator<Item = Self> {
        let rows = LANGUAGES.iter().enumerate();
        rows.filter(move |(_, (_, name))| Tag::from_bytes(name) == tag)
            .map(|(row, _)| Self(row as u8))
    }

    /// Those `face` has.
    pub(crate) fn all_in(face: &Face<'_>) -> Vec<Self> {
        let tables = [face.tables().gsub, face.tables().gpos];
        let systems = tables.into_iter().flatten().flat_map(own_systems);
        let mut all: Vec<Self> = systems.flat_map(Self::of_system).collect();
        all.sort_unstable_by_key(|forms| forms.0);
        all.dedup();
        all.retain(|&forms| !forms.lose_the_cedilla(face));
        all
    }

    /// Caladea, which stands in for Cambria, sets Turkish with the ş of
    /// Romanian: a comma where the cedilla belongs. Its usual ş is the right one.
    fn lose_the_cedilla(self, face: &Face<'_>) -> bool {
        let (subtag, _) = LANGUAGES[usize::from(self.0)];
        let [cedilla, comma] = ['ş', 'ș'].map(|c| face.glyph_index(c));
        let written = ["az", "crh", "kk", "ku", "tr", "tt"].contains(&subtag);
        let Some(comma) = comma.filter(|_| written && cedilla != comma) else {
            return false;
        };
        let mut letter = UnicodeBuffer::new();
        letter.push_str("ş");
        if let Some(language) = self.language() {
            letter.set_language(language);
        }
        let shaped = rustybuzz::shape(face, &[], letter);
        let glyph = shaped.glyph_infos().first();
        glyph.is_some_and(|glyph| glyph.glyph_id == u32::from(comma.0))
    }
}

/// The language systems of `table` that ask for other features than their
/// script does without a language.
fn own_systems(table: LayoutTable<'_>) -> impl Iterator<Item = Tag> {
    let systems = table.scripts.into_iter().flat_map(|script| {
        let usual = script.default_language;
        script.languages.into_iter().map(move |own| (own, usual))
    });
    systems.take(MAX_SYSTEMS).filter_map(|(own, usual)| {
        let as_usual = usual.is_some_and(|usual| {
            usual.required_feature == own.required_feature
                && usual.feature_indices.len() == own.feature_indices.len()
                && usual.feature_indices.into_iter().eq(own.feature_indices)
        });
        (!as_usual).then_some(own.tag)
    })
}

impl LoadedFont {
    /// `forms` where this font has them. `None` is a text like any other: it
    /// shares its shaping buffer and its plan with the text around it.
    pub fn with_forms(&self, forms: Option<LanguageForms>) -> Option<LanguageForms> {
        let known = || LanguageForms::all_in(self.face_rustybuzz());
        forms.filter(|forms| self.languages().get_or_init(known).contains(forms))
    }
}

#[cfg(test)]
#[path = "language_tests.rs"]
mod tests;
