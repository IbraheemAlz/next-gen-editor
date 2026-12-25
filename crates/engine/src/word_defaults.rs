//! What a document looks like that does not say (issue #932), and what a new
//! one says.
//!
//! A `.docx` need not name a font or a size: ECMA-376 leaves them to the
//! application, and Word has its own. Measured on the pages Word for the web
//! prints (2026-12-24):
//!
//! | the file | size | face | lines | after a paragraph |
//! |---|---|---|---|---|
//! | its `<w:docDefaults>` say nothing | 10 pt | Times New Roman | single | nothing |
//! | … name a font only | 10 pt | that font | single | nothing |
//! | it has no `word/styles.xml` | 12 pt | Word's sans face, as wide as Calibri | 278/240 | 8 pt |
//!
//! The `.docx` reader fills [`DocumentTree::style_defaults`] and
//! [`DocumentTree::style_run_defaults`] with them, below every style, so
//! layout, the toolbar, the clipboard and the PDF read one answer. They are
//! what the file MEANS, not an edit of it: a save writes them only into a
//! `word/styles.xml` it has to make anyway, where Word would take the first
//! row of the table for silence.
//!
//! A document made here ([`DocumentTree::new_document`]: the start of the
//! program, File > New) says its look, as Word's own new documents do: the
//! last row in [`NEW_DOCUMENT_FONT`]. Word has that font on every machine and
//! the editor draws it with a face of the same widths (`text_pipeline::
//! SUBSTITUTIONS`, Liberation Sans), so the lines break alike in both. Its
//! Arabic is in [`NEW_DOCUMENT_ARABIC_FONT`], which the editor has itself.

use crate::style_gallery::builtin_gallery;
use crate::{
    DocumentTree, FontBinding, FontFamily, GrabBag, Lang, Ligatures, LineHeight, ParaProperties,
    ParagraphStyle, SpanStyle, Typography,
};

/// The font of a new document.
pub const NEW_DOCUMENT_FONT: &str = "Arial";
/// ... and of the Arabic in it, as the owner of the product chose it
/// (2026-12-25). Word shows it on a computer that has it.
pub const NEW_DOCUMENT_ARABIC_FONT: &str = "Cairo";

/// Word's font for text no part of a document names one for.
const UNNAMED_FONT: &str = "Times New Roman";
/// … and its size.
const UNNAMED_SIZE_PT: f32 = 10.0;

/// Word's own new document: 12 pt, 278/240 lines, 8 pt after a paragraph.
pub(crate) const NEW_SIZE_PT: f32 = 12.0;
const NEW_LINE_TWIPS: i32 = 278;
const NEW_AFTER_TWIPS: i32 = 160;

/// Its languages, as Word writes them: `w:bidi` is the language of the
/// Arabic typed into it (issue #852).
const NEW_LANG: (&str, &str) = ("en-US", "ar-SA");

/// Its letters are kerned at every size and form their ligatures, said the
/// way desktop Word says it in a new document: a file that says nothing gets
/// neither ([`Typography`], issue #912).
const NEW_TYPOGRAPHY: Typography = Typography {
    kern_from_half_pt: Some(2),
    ligatures: Some(Ligatures::USUAL),
    lining_digits: None,
    tabular_digits: None,
    stylistic_sets: None,
    contextual_shapes: None,
};

fn fonts(latin: &str, complex_script: &str, size_pt: f32) -> SpanStyle {
    SpanStyle {
        font_family: FontFamily::from_display_name(latin),
        font_family_cs: FontFamily::from_display_name(complex_script),
        font_size: Some(size_pt),
        font_size_cs: Some(size_pt),
        ..Default::default()
    }
}

/// Fill in what the `<w:rPrDefault>` of a styles part leaves open, each of
/// the two scripts on its own: Word's 10 pt Times New Roman, its letters
/// neither kerned nor joined ([`Typography`], issue #912).
pub fn complete_run_defaults(run: &mut SpanStyle) {
    let bound = run.font_bindings.as_deref();
    let theme = |slot: Option<&FontBinding>| matches!(slot, Some(FontBinding::Theme(_)));
    let latin_named = run.font_family.is_some()
        || run.raw_font_family.is_some()
        || bound.is_some_and(|b| theme(b.ascii.as_ref()) || theme(b.h_ansi.as_ref()));
    let cs_named = run.font_family_cs.is_some() || bound.is_some_and(|b| theme(b.cs.as_ref()));
    let word = fonts(UNNAMED_FONT, UNNAMED_FONT, UNNAMED_SIZE_PT);
    if !latin_named {
        run.font_family = word.font_family;
    }
    if !cs_named {
        run.font_family_cs = word.font_family_cs;
    }
    run.font_size = run.font_size.or(word.font_size);
    run.font_size_cs = run.font_size_cs.or(word.font_size_cs);
    run.typography = Typography::OF_SILENCE.merged_with(run.typography);
}

/// Text no document speaks for is kerned and joined on the page. `run` says
/// so, for a package made from it.
pub fn say_shown_typography(run: &mut SpanStyle) {
    if run.typography.is_unset() {
        run.typography = NEW_TYPOGRAPHY;
    }
}

fn new_paragraph_defaults() -> ParaProperties {
    let mut para = ParaProperties {
        line_height: Some(LineHeight::Auto {
            twips: NEW_LINE_TWIPS,
        }),
        ..Default::default()
    };
    para.set_space_after(NEW_AFTER_TWIPS);
    para
}

/// The `<w:docDefaults>` of a package that has no styles part. What a person
/// chooses in one is written, also where it is this
/// ([`DocumentTree::look_is_assumed`]).
pub fn without_a_styles_part() -> (ParaProperties, SpanStyle) {
    let run = SpanStyle {
        typography: Typography::OF_SILENCE,
        ..fonts("Calibri", "Arial", NEW_SIZE_PT)
    };
    (new_paragraph_defaults(), run)
}

impl DocumentTree {
    /// Issue #1480 — is the look beneath the text one no part of the file
    /// says ([`without_a_styles_part`])? A value a person sets is written
    /// then, also where it shows already: another program assumes another
    /// look. The first style a document gets brings the part that says it.
    pub(crate) fn look_is_assumed(&self) -> bool {
        let (para, run) = without_a_styles_part();
        !self.styles_dirty
            && self.styles.is_empty()
            && self.style_defaults == para
            && self.style_run_defaults == run
    }

    /// A new document: one empty paragraph in Word's look for one (module
    /// docs).
    pub fn new_document() -> Self {
        Self::from_text("").with_new_document_look(true)
    }

    /// `self`, built here from content that brings no look of its own, in
    /// the look of a new document. `spaced: false` leaves the paragraphs
    /// unspaced, for a text file: its lines are paragraphs here, and Word's
    /// "Plain Text" sets them close.
    pub fn with_new_document_look(mut self, spaced: bool) -> Self {
        let (val, bidi) = NEW_LANG;
        self.style_run_defaults = SpanStyle {
            lang: Some(Box::new(Lang {
                val: Some(val.into()),
                bidi: Some(bidi.into()),
                ..Default::default()
            })),
            grab_bag: Some(Box::new(GrabBag {
                fragments: vec![format!(r#"<w:lang w:val="{val}" w:bidi="{bidi}"/>"#).into_bytes()],
            })),
            ..fonts(NEW_DOCUMENT_FONT, NEW_DOCUMENT_ARABIC_FONT, NEW_SIZE_PT)
        };
        say_shown_typography(&mut self.style_run_defaults);
        self.style_defaults = if spaced {
            new_paragraph_defaults()
        } else {
            ParaProperties::default()
        };
        if self.style_cascade().default_style().is_none() {
            self.styles
                .entry("Normal".into())
                .or_insert_with(|| ParagraphStyle {
                    id: "Normal".into(),
                    name: "Normal".into(),
                    gallery: builtin_gallery("Normal"),
                    ..Default::default()
                })
                .is_default = true;
        }
        self.styles_dirty = true;
        self.with_styles_applied()
    }
}

#[cfg(test)]
#[path = "word_defaults_tests.rs"]
mod tests;
