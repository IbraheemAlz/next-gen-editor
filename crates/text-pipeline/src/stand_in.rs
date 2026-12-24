//! Issue #1288 — what stands in for a font nobody has.
//!
//! A document names fonts that neither the editor nor its tables know: a
//! company's own, one that came with another program. Word goes by what the
//! document's font table (`word/fontTable.xml`) says of the font, and so do we,
//! or its text would have other lines and other line ends than there. Read off
//! Word's own PDF of a page in eighteen such fonts (`unknown` of
//! `tools/layout-compare/make_probes.py`).

use crate::substitution::ScriptClass;
use std::collections::BTreeMap;

/// What a font table says of one font, as far as it decides what stands in
/// for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct FontFacts {
    /// `<w:altName>`: the font it may be taken for.
    pub other_name: Option<String>,
    /// `<w:charset>`.
    pub charset: u8,
    /// `<w:family w:val="roman"/>`: its letters have serifs.
    pub roman: bool,
}

/// A document's font table: each font under its [`crate::family_key`].
pub type FontTable = BTreeMap<String, FontFacts>;

/// Whose letters and lines Arabic text has in a font one has that has none.
/// Arial's, which Word takes for the fonts without serifs, is as high.
pub(crate) const WITHOUT_ARABIC: &str = "Times New Roman";

const SYMBOL_CHARSET: u8 = 0x02;
const ARABIC_CHARSET: u8 = 0xB2;

/// The family Word sets text of `class` in, in a font of which its document's
/// font table says `facts` (`None`: it does not list the font).
/// [`FontFacts::other_name`], where that is a font one has, comes before it.
pub fn stand_in(facts: Option<&FontFacts>, class: ScriptClass) -> &'static str {
    let (charset, roman) = facts.map_or((0, true), |f| (f.charset, f.roman));
    match (charset, roman, class) {
        (SYMBOL_CHARSET, ..) => "Symbol",
        (ARABIC_CHARSET, true, _) => "Sakkal Majalla",
        (ARABIC_CHARSET, false, _) => "Arial",
        (_, true, ScriptClass::Latin) => "Cambria",
        (_, true, ScriptClass::ComplexScript) => "Times New Roman",
        (_, false, _) => "Calibri",
    }
}

#[cfg(test)]
#[path = "stand_in_tests.rs"]
mod tests;
