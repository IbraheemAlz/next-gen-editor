//! Issues #861 / #763 — which characters no loaded face draws.
//!
//! A shell does not load every face it ships at boot: the symbols and emoji
//! faces are megabytes most documents never need. The layout is the one that
//! finds out, while it shapes: every place that paints the visible stand-in
//! (`glyph_fallback`, a symbol piece, a list marker) names the characters it
//! stands for here, and `Engine::drain_missing_glyphs` hands them to the
//! shell, which loads a face that has them (or tells the user there is none).
//!
//! A thread-local set, like the engine's layout notes: a paragraph is laid
//! out many calls below the engine, and the set must not become an input of
//! the layout. A paragraph served from the layout cache was named when it was
//! shaped; `Command::LoadFont` clears the cache, so a character that is still
//! missing is named again.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use text_pipeline::{
    FontStack, emoji_presentation, grapheme_boundaries, may_hold_emoji, needs_glyph,
};

/// Characters no loaded face draws as they are meant to be seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingText {
    /// Painted as the stand-in: any face that has them will do.
    pub text: BTreeSet<char>,
    /// Meant as colour emoji, and no loaded colour face has them.
    pub emoji: BTreeSet<char>,
}

impl MissingText {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.emoji.is_empty()
    }
}

thread_local! {
    static MISSING: RefCell<MissingText> = const {
        RefCell::new(MissingText { text: BTreeSet::new(), emoji: BTreeSet::new() })
    };
}

/// Name the characters of `text` that are meant to be seen and `drawn`
/// denies.
pub(crate) fn note_text(text: &str, drawn: impl Fn(char) -> bool) {
    MISSING.with_borrow_mut(|m| {
        m.text
            .extend(text.chars().filter(|&c| needs_glyph(c) && !drawn(c)));
    });
}

/// Name the characters of `cluster`, an emoji no loaded colour face has.
pub(crate) fn note_emoji(cluster: &str) {
    MISSING.with_borrow_mut(|m| m.emoji.extend(cluster.chars().filter(|&c| needs_glyph(c))));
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
        if seen.insert(c) && fonts.resolve_covering(c).is_none() {
            note_text(c.encode_utf8(&mut [0; 4]), |_| false);
        }
    }
}

/// What was named since the last call.
pub fn take_missing_text() -> MissingText {
    MISSING.with_borrow_mut(std::mem::take)
}
