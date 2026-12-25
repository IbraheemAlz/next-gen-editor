//! Issues #861 / #763 / #474 / #1196 / #907 — tell the shell what no loaded
//! face draws: a character, the bold / italic of a family, or a family.
//!
//! The symbols and emoji faces are not loaded at boot, nor any bold or italic
//! file. The layout names every character it had to paint as the visible
//! stand-in, and every style it made up (`layout::take_missing_text`); the
//! worker drains the new ones after each command and broadcasts them as
//! `Event::MissingGlyphs`. The shell's font registry then loads the manifest
//! face that declares them and repaints, or tells the user that no font has
//! them.
//!
//! Each is reported ONCE per set of loaded faces and per document: a
//! paragraph re-shaped on every keystroke must not repeat it, a face that
//! arrived without the glyph must (the shell then tries its next candidate),
//! and so must the next document.

use crate::Engine;
use crate::font_substitution::{visit_document, visit_document_faces};
use bridge::Event;
use engine::InlineKind;
use engine::math::{MathFormula, MathKind};
use std::collections::{BTreeSet, HashSet};
use text_pipeline::{FamilyMatch, FontStack, Script};

impl Engine {
    /// A face arrived: the next [`Self::missing_glyphs_event`] names all the
    /// document is still missing, so a shell never keeps saying what a face
    /// has settled.
    pub(crate) fn forget_reported_glyphs(&mut self) {
        let _ = layout::take_missing_text();
        self.reported_missing = layout::MissingText::default();
        self.document_unread = true;
    }

    /// Another document is about to replace this one: it is read whole at the
    /// next [`Self::missing_glyphs_event`]. The layout cache is keyed by
    /// content, so a paragraph both documents hold would not be shaped (and
    /// named) again: it goes when it holds such a paragraph.
    pub(crate) fn begin_document_glyphs(&mut self) {
        if !self.reported_missing.is_empty() {
            self.layout_cache.get_mut().clear();
        }
        self.forget_reported_glyphs();
    }

    /// A paste can reach far below the pages that will be laid out for it.
    pub(crate) fn expect_far_glyphs(&mut self) {
        self.document_unread = true;
    }

    /// Name what the open document needs beyond the pages laid out so far:
    /// every paragraph a reader sees, those of text boxes and shapes too. The
    /// answer is the families whose letters are drawn in other widths.
    fn read_document_glyphs(&mut self) -> BTreeSet<String> {
        let mut replaced = BTreeSet::new();
        if !self.has_faces() || !std::mem::take(&mut self.document_unread) {
            return replaced;
        }
        let primary = self.layout_cfg.as_ref().map_or("", |c| c.font_id.as_str());
        let stack = self.font_stack(primary);
        let mut seen = HashSet::new();
        let doc = self.undo.current().seen_on_screen();
        let look = doc.hidden_text();
        visit_document(&doc, &mut |para, layer| {
            note_paragraph(para, &look.in_table_cell(layer), &stack, &mut seen);
        });
        /* Issues #474 / #1196 — its bold and italic text, and its fonts. */
        let mut families: HashSet<String> = HashSet::new();
        let mut lettered: HashSet<(Script, String)> = HashSet::new();
        visit_document_faces(&doc, &mut |script, face| {
            let family = face.font_family.filter(|f| !families.contains(*f));
            if family.is_some() || face.bold || face.italic {
                families.extend(family.map(String::from));
                layout::text_face(&stack, script, face.font_family, face.bold, face.italic);
            }
            /* A space in a font nobody has moves no line. */
            if let Some(name) = face.font_family
                && script != Script::Common
                && lettered.insert((script, name.to_string()))
                && match stack.resolve_family(name, script, false, false) {
                    Some(r) => {
                        matches!(r.matched, FamilyMatch::Substituted(row) if !row.metric_compatible)
                    }
                    None => true,
                }
            {
                replaced.insert(name.to_string());
            }
        });
        replaced
    }

    /// What was named since the last call and not reported yet.
    pub(crate) fn missing_glyphs_event(&mut self) -> Option<Event> {
        let replaced = self.read_document_glyphs();
        let named = layout::take_missing_text();
        let reported = &mut self.reported_missing;
        let text: String = named
            .text
            .into_iter()
            .filter(|&c| reported.text.insert(c))
            .collect();
        let emoji_clusters: Vec<String> = named
            .emoji
            .into_iter()
            .filter(|e| reported.emoji.insert(e.clone()))
            .collect();
        let characters: BTreeSet<char> = emoji_clusters.iter().flat_map(|e| e.chars()).collect();
        let emoji = String::from_iter(characters);
        let styles: Vec<bridge::MissingStyle> = named
            .styles
            .into_iter()
            .filter(|s| self.reported_missing.styles.insert(s.clone()))
            .map(|s| bridge::MissingStyle {
                font_id: s.face,
                bold: s.bold,
                italic: s.italic,
            })
            .collect();
        let families: Vec<String> = named
            .families
            .into_iter()
            .filter(|f| self.reported_missing.families.insert(f.clone()))
            .map(|f| self.document_fonts.spelled(f))
            .collect();
        let any =
            !(text.is_empty() && emoji.is_empty() && styles.is_empty() && families.is_empty());
        let substituted = if families.is_empty() {
            Vec::new()
        } else {
            self.font_substitutions()
        };
        any.then_some(Event::MissingGlyphs {
            text,
            emoji,
            emoji_clusters,
            styles,
            families,
            replaced: replaced
                .into_iter()
                .map(|f| self.document_fonts.spelled(f))
                .collect(),
            substituted,
        })
    }
}

/// Name what no face of `fonts` draws of `para`, under the `look` of its place.
/// The characters its symbols and formulas show are read from the objects: in
/// the text each is a U+FFFC, which needs no glyph.
fn note_paragraph(
    para: &engine::Paragraph,
    look: &engine::HiddenText<'_>,
    fonts: &FontStack,
    seen: &mut HashSet<char>,
) {
    let shown = look.displayed(para, 0, para.text.len());
    /* Issue #862 — a check box is drawn, whatever faces there are. */
    layout::note_unseen_text(&layout::without_drawn_boxes(&shown), fonts, seen);
    for object in &para.inline_objects {
        match &object.kind {
            InlineKind::Symbol { font, char } => {
                let shown = engine::run_content::symbol_char(font, char);
                layout::note_unseen_text(shown.encode_utf8(&mut [0; 4]), fonts, seen);
            }
            InlineKind::Math { formula } => note_formula(formula, fonts, seen),
            _ => {}
        }
    }
    if let Some(marker) = &para.resolved_marker {
        layout::note_unseen_text(&layout::without_drawn_boxes(marker), fonts, seen);
    }
}

/// A formula is set in the math face, which no other text may use: until it
/// is loaded it is all a formula asks for, and then only what neither it nor
/// a text face has is missing. Never read `linear_text` for this: it spells
/// `∛` where the page shows a root and a 3.
fn note_formula(formula: &MathFormula, fonts: &FontStack, seen: &mut HashSet<char>) {
    let Some((_, math)) = fonts.math_face() else {
        crate::formula::want_face();
        return;
    };
    let mut shown = String::new();
    for node in formula.nodes() {
        match &node.kind {
            MathKind::Run(run) => shown.push_str(&run.text),
            MathKind::Nary { operator, .. } => shown.extend(operator),
            MathKind::Delimiters {
                open,
                separator,
                close,
                ..
            } => shown.extend([open, separator, close].into_iter().flatten()),
            MathKind::Accent { mark } | MathKind::GroupCharacter { mark, .. } => shown.extend(mark),
            /* What the others draw is a rule, or the sign of a root: that is
            the math face's own. */
            _ => {}
        }
        shown.push('\n');
    }
    shown.retain(|c| !math.covers(c));
    layout::note_unseen_text(&shown, fonts, seen);
}

#[cfg(test)]
#[path = "missing_glyphs_tests.rs"]
mod tests;
