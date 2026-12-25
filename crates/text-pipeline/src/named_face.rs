//! Issues #1306 / #1307 / #907 — the faces that are not the editor's: the ones
//! a document brings along, the font files a user added, the fonts of their
//! computer.
//!
//! Such a face draws the text that NAMES it and nothing else, or a page would
//! look different on a computer that lacks it. The editor's own faces come
//! before it in every walk of the stack; it is asked only for what none of
//! them has.
//!
//! What a document brings often holds only the letters it uses. So "does it
//! have this script" is asked of all its letters and not of one, and a letter
//! it lacks comes from where the family's text would come from without it
//! ([`FontStack::resolve_cluster_for`]).

use crate::coverage::needs_glyph;
use crate::fonts::{FamilyMatch, FontStack, LoadedFont, Resolved, Synthesis};
use crate::script::{Script, script_of};
use crate::substitution::{ScriptClass, family_key, substitution_for};
use rustybuzz::ttf_parser::Permissions;

/// The ids such faces are loaded under begin with one of these. No font a
/// document names does: a colon is in no family's name.
const PREFIXES: [&str; 3] = ["doc:", "own:", "local:"];

/// Whether the face loaded under `id` serves only text that names it.
pub fn serves_its_name(id: &str) -> bool {
    PREFIXES.iter().any(|p| id.starts_with(p))
}

/// The scripts a face has letters of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Letters {
    latin: bool,
    arabic: bool,
    east_asian: bool,
}

impl Letters {
    /// Looks at the letters one by one: a range a hostile file declares is
    /// never walked.
    pub(crate) fn of(face: &LoadedFont) -> Self {
        let any = |from: char, to: char| (from..=to).any(|c| face.covers(c));
        Self {
            latin: any('A', 'Z') || any('a', 'z') || any('\u{c0}', '\u{24f}'),
            arabic: any('\u{620}', '\u{64a}')
                || any('\u{671}', '\u{6d3}')
                || any('\u{fe80}', '\u{fefc}'),
            east_asian: any('\u{3041}', '\u{30ff}')
                || any('\u{3105}', '\u{312f}')
                || any('\u{4e00}', '\u{9fff}')
                || any('\u{ac00}', '\u{d7a3}'),
        }
    }

    pub(crate) fn has(self, script: Script) -> bool {
        match script {
            Script::Latin => self.latin,
            Script::Arabic => self.arabic,
            Script::EastAsian => self.east_asian,
            Script::Common | Script::Other => true,
        }
    }
}

/// What a font's maker allows (`OS/2` `fsType`, OpenType specification).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontRights {
    /// "Restricted licence embedding", or bitmaps only: it may not travel in
    /// a document of any kind.
    pub may_travel: bool,
    /// It may travel in parts.
    pub may_be_cut: bool,
}

impl LoadedFont {
    /// Read off the `OS/2` table; a font without one forbids nothing.
    pub fn rights(&self) -> FontRights {
        let os2 = self.face_rustybuzz().tables().os2;
        let restricted = os2.is_some_and(|t| t.permissions() == Some(Permissions::Restricted));
        FontRights {
            may_travel: !restricted && os2.is_none_or(|t| t.is_outline_embedding_allowed()),
            may_be_cut: os2.is_none_or(|t| t.is_subsetting_allowed()),
        }
    }
}

impl FontStack {
    /// [`Self::resolve_cluster`] for text of the face `own`, which lacks the
    /// cluster: another face of its family comes first ([`Self::sibling_with`]).
    /// When `own` is one of the faces this module is about, that is one of its
    /// name, then the family's substitute.
    pub fn resolve_cluster_for(
        &self,
        own: &LoadedFont,
        cluster: &str,
        bold: bool,
        italic: bool,
    ) -> Option<Resolved<'_>> {
        let script = script_of(cluster.chars().find(|&c| needs_glyph(c))?);
        let has = |face: &LoadedFont| cluster.chars().all(|c| !needs_glyph(c) || face.covers(c));
        let of_the_name = |family: &String| {
            let substitutes = substitution_for(family, ScriptClass::of(script))
                .map_or(&[][..], |row| row.substitutes);
            std::iter::once(family.as_str())
                .chain(substitutes.iter().copied())
                .find_map(|name| self.pick_family(&family_key(name), script, bold, italic, has))
        };
        let found = if serves_its_name(own.id()) {
            own.family_names().iter().find_map(of_the_name)
        } else {
            self.sibling_with(own.id(), script, bold, italic, has)
        };
        let Some((id, face)) = found else {
            return self.resolve_cluster(cluster, bold, italic);
        };
        Some(Resolved {
            id,
            face,
            synthesis: Synthesis::lacking(face, bold, italic),
            matched: Some(FamilyMatch::Name),
            metrics_id: None,
        })
    }
}

#[cfg(test)]
#[path = "named_face_tests.rs"]
mod tests;
