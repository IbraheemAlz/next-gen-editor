//! Issues #861 / #763 / #474 / #1196 — what the loaded faces cannot draw:
//! characters, the weights and slants of a family, and whole families.
//!
//! A shell does not load every face it ships at boot: the symbols and emoji
//! faces are megabytes most documents never need, and a family's bold and
//! italic files wait for text that asks for them. The layout is the one that
//! finds out, while it shapes: every place that paints the visible stand-in
//! (`glyph_fallback`, a symbol piece, a list marker) names the characters it
//! stands for here, every text drawn thickened or slanted names its style, and
//! every text drawn in another font than its own names that ([`text_face`]).
//! `Engine::missing_glyphs_event` hands them to the shell, which loads a face
//! that has them (or tells the user there is none).
//!
//! A thread-local set, like the engine's layout notes: a paragraph is laid
//! out many calls below the engine, and the set must not become an input of
//! the layout. A paragraph served from the layout cache was named when it was
//! shaped; `Command::LoadFont` clears the cache, so a character that is still
//! missing is named again.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use text_pipeline::{
    FamilyMatch, FontId, FontStack, LoadedFont, Resolved, Script, Synthesis, emoji_presentation,
    grapheme_boundaries, may_hold_emoji, needs_glyph,
};

/// Issue #474 — a weight and slant text asks for that no loaded face of its
/// family has. The text is drawn thickened / slanted, in letters of another
/// width, until the shell loads the family's own file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MissingStyle {
    /// The family's regular face ([`FontStack::regular_face`]).
    pub face: FontId,
    pub bold: bool,
    pub italic: bool,
}

/// Characters no loaded face draws as they are meant to be seen: the ones
/// painted as the stand-in, and text only a face of last resort has
/// ([`LoadedFont::is_last_resort`]: a plain `✔` that comes out as a picture
/// until the symbols face is loaded).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingText {
    /// Meant as text: a text face will do, a colour one if there is no other.
    pub text: BTreeSet<char>,
    /// Meant as colour emoji, and no loaded colour face has them: of each the
    /// characters that are meant to be seen, which ONE face must have
    /// ([`FontStack::resolve_color_cluster`]; issue #908, the emoji face comes
    /// in parts).
    pub emoji: BTreeSet<String>,
    /// The styles that are made up.
    pub styles: BTreeSet<MissingStyle>,
    /// Issue #1196 — the font families, as the text names them, that no loaded
    /// face is of: another one draws the text.
    pub families: BTreeSet<String>,
}

impl MissingText {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
            && self.emoji.is_empty()
            && self.styles.is_empty()
            && self.families.is_empty()
    }
}

thread_local! {
    static MISSING: RefCell<MissingText> = const {
        RefCell::new(MissingText {
            text: BTreeSet::new(),
            emoji: BTreeSet::new(),
            styles: BTreeSet::new(),
            families: BTreeSet::new(),
        })
    };
}

/// The face text is set in ([`FontStack::resolve_detailed`]), with what is
/// not loaded named: the style its family's faces lack (issue #474), and the
/// family itself when it is another one that is drawn (issue #1196). A page
/// must be the same whichever file arrived first. Whoever shapes or measures
/// text asks here; a read-back that draws nothing asks the stack.
pub fn text_face<'f>(
    fonts: &'f FontStack,
    script: Script,
    family: Option<&str>,
    bold: bool,
    italic: bool,
) -> Option<Resolved<'f>> {
    let resolved = fonts.resolve_detailed(script, family, bold, italic)?;
    note_style(fonts, &resolved, bold, italic);
    if let Some(family) = family
        && !matches!(
            resolved.matched,
            Some(FamilyMatch::Exact | FamilyMatch::Name)
        )
    {
        MISSING.with_borrow_mut(|m| {
            if !m.families.contains(family) {
                m.families.insert(family.to_string());
            }
        });
    }
    Some(resolved)
}

/// Name the weight and slant `face`, chosen for text that asks for `bold` /
/// `italic`, does not have.
pub(crate) fn note_style(fonts: &FontStack, face: &Resolved, bold: bool, italic: bool) {
    if face.synthesis == Synthesis::default() {
        return;
    }
    let style = MissingStyle {
        face: fonts.regular_face(face.id).to_string(),
        bold,
        italic,
    };
    MISSING.with_borrow_mut(|m| m.styles.insert(style));
}

/// Name the family of `face`, which lacks a letter of its text, when it came
/// with the document: what comes with one is often a part of the font.
pub(crate) fn note_partial(face: &LoadedFont) {
    if !text_pipeline::serves_its_name(face.id()) {
        return;
    }
    if let Some(family) = face.family_name() {
        MISSING.with_borrow_mut(|m| m.families.insert(family.to_string()));
    }
}

/// Name the characters of `text` that are meant to be seen and `drawn`
/// denies.
pub(crate) fn note_text(text: &str, drawn: impl Fn(char) -> bool) {
    MISSING.with_borrow_mut(|m| {
        m.text
            .extend(text.chars().filter(|&c| needs_glyph(c) && !drawn(c)));
    });
}

/// Name the characters of `text` that `face`, the best there is for it, does
/// not draw as a text face does.
pub(crate) fn note_undrawn(text: &str, face: &LoadedFont) {
    note_text(text, |c| face.covers(c) && !face.is_last_resort());
}

/// `text` instead of what has been named: a layout nobody sees (a PDF without
/// some of the fonts) names what the page does not lack.
pub fn put_missing_text(text: MissingText) {
    MISSING.with_borrow_mut(|m| *m = text);
}

/// Name the characters of `cluster`, an emoji no loaded colour face has. The
/// digit of a keycap is not one of them: every text face has it, and a shell
/// that looks it up among its emoji and symbols faces finds none.
pub(crate) fn note_emoji(cluster: &str) {
    let seen = cluster.chars().filter(|&c| c > '\u{7e}' && needs_glyph(c));
    let named: String = seen.collect();
    if !named.is_empty() {
        MISSING.with_borrow_mut(|m| m.emoji.insert(named));
    }
}

/// Name what no face of `fonts` draws of a text that is not laid out yet (a
/// document just opened: its far pages must not wait for their faces until
/// they are scrolled to, or printed). `seen` carries the characters already
/// looked at from one call to the next.
pub fn note_unseen_text(text: &str, fonts: &FontStack, seen: &mut HashSet<char>) {
    if may_hold_emoji(text) {
        let bounds: Vec<usize> = grapheme_boundaries(text).collect();
        for cluster in bounds.windows(2).map(|w| &text[w[0]..w[1]]) {
            if !emoji_presentation(cluster) {
                note_unseen_chars(cluster, fonts, seen);
            } else if fonts.resolve_color_cluster(cluster).is_none() {
                note_emoji(cluster);
            }
        }
    } else {
        note_unseen_chars(text, fonts, seen);
    }
}

fn note_unseen_chars(text: &str, fonts: &FontStack, seen: &mut HashSet<char>) {
    for c in text.chars().filter(|&c| c > '\u{7e}') {
        let by_text_face = || {
            fonts
                .resolve_covering(c)
                .is_some_and(|(_, f)| !f.is_last_resort())
        };
        if seen.insert(c) && !by_text_face() {
            note_text(c.encode_utf8(&mut [0; 4]), |_| false);
        }
    }
}

/// What was named since the last call.
pub fn take_missing_text() -> MissingText {
    MISSING.with_borrow_mut(std::mem::take)
}
