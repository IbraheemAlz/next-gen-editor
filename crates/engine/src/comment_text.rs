//! Issue #1180 — the text of a comment: how it is cut into paragraphs, and
//! how it is changed once the comment is there.
//!
//! The model keeps a comment as plain text, one string per `<w:p>`; a soft
//! break (`<w:br/>`) is a `U+2028` inside its string, a tab a tab. The shell
//! shows and hands back the paragraphs joined by line feeds.

use crate::char_styles::CharacterStyles;
use crate::links::{LinkScope, ParagraphLink};
use crate::text_input::{LINE_BREAK, is_break};
use crate::{BlockPath, CommentDef, DocumentTree, LogicalPos, Paragraph};
use crate::{SpanStyle, StyleRun, TextDirection};
use text_pipeline::{ShapingDirection, first_strong_direction};

/// The paragraphs of a comment whose text is `text`: one per line. A comment
/// has no pages and no columns, so a page or a column break is an end of a
/// line there too.
pub fn comment_paragraphs(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split(|c| c != LINE_BREAK && is_break(c))
        .map(str::to_owned)
        .collect()
}

impl CommentDef {
    /// The text as the shell shows it: a line per paragraph.
    pub fn text(&self) -> String {
        self.paragraphs.join("\n")
    }

    /// The paragraphs a save writes: one at least, and each one line (a
    /// comment made before #1180 holds its whole text in one).
    pub fn lines(&self) -> Vec<String> {
        comment_paragraphs(&self.text())
    }
}

/// A change of the words of a paragraph: `[start, end)` of its text becomes
/// `text`; an empty range is a place where words go in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordChange<'a> {
    pub start: u32,
    pub end: u32,
    pub text: &'a str,
}

impl Paragraph {
    /// This paragraph of a comment, as its file has it, with `changes` made
    /// (in order, none over another). Everything around the changed words
    /// stays as it is, and new words look like the ones they replace.
    /// `hidden`: what of the text the reader of the comment does not see (a
    /// picture, a tracked deletion); it stays.
    ///
    /// A link whose words change becomes text: the comment is edited as plain
    /// text, where nobody sees that a word leads somewhere, and to where. The
    /// link a picture has itself (#894) stays with it.
    /// With no word of the old text left (`all_new`) the new ones say which
    /// way the paragraph runs, as in an empty one.
    pub fn reworded(
        self,
        changes: &[WordChange<'_>],
        hidden: &[(u32, u32)],
        all_new: bool,
        styles: &CharacterStyles,
    ) -> Option<Paragraph> {
        let path = BlockPath::top(0);
        let mut before = DocumentTree::from_rich_paragraphs([self]);
        *before.char_styles = styles.clone();
        let mut doc = before.clone();
        for change in changes.iter().rev() {
            let (lo, hi) = (change.start, change.end);
            let links = doc.paragraph_at_path(&path)?.links();
            let of_words = |l: &ParagraphLink| !l.is_drawing() && l.start < hi && lo < l.end;
            for link in links.into_iter().filter(of_words) {
                doc = doc.without_link(&path, link)?;
            }
            if lo == hi {
                doc = doc.insert_text(LogicalPos::new(path.clone(), lo), change.text);
            } else {
                let mut p = doc.paragraph_at_path(&path)?.clone();
                p.replace_in_place(&[(lo, hi, change.text)], hidden);
                doc = doc.with_only_paragraph(p);
            }
        }
        let mut p = doc.paragraph_at_path(&path)?.clone();
        if all_new {
            p.run_as_typed();
        }
        p.dirty = true;
        let marked = doc.with_only_paragraph(p).with_run_marks(&before, None);
        marked.paragraph_at_path(&path).cloned()
    }

    /// A new paragraph behind this one, as Enter makes one, that says `text`.
    pub fn followed_by(&self, text: &str, styles: &CharacterStyles) -> Option<Paragraph> {
        let (_, new) = self.split_at(self.text.len() as u32);
        let new = Paragraph {
            inline_objects: Vec::new(),
            ..new
        };
        let end = new.text.len() as u32;
        let words = WordChange {
            start: end,
            end,
            text,
        };
        new.reworded(&[words], &[], true, styles)
    }

    /// The direction typing the text into an empty paragraph gives it (issue
    /// #731). A text without a letter leaves it as it is.
    fn run_as_typed(&mut self) {
        let was = self.props.direction;
        let now = match first_strong_direction(&self.text) {
            Some(ShapingDirection::Rtl) => TextDirection::Rtl,
            Some(ShapingDirection::Ltr) if was == Some(TextDirection::Rtl) => TextDirection::Ltr,
            _ => return,
        };
        if was != Some(now) {
            self.props.direction = Some(now);
            self.direct_overrides.direction = Some(now);
        }
    }
}

impl DocumentTree {
    /// This tree with the text of `link` as text: it looks like no link any
    /// more, and a mention like no name that was told.
    fn without_link(&self, path: &BlockPath, link: ParagraphLink) -> Option<Self> {
        let (start, end) = (link.start, link.end);
        let path = path.clone();
        let (doc, _) = self.try_remove_links(&LinkScope::Link { path, link }, None)?;
        let mention = |id: &String| {
            let style = doc.char_styles.get(id);
            style
                .map_or(id, |s| &s.name)
                .eq_ignore_ascii_case("mention")
        };
        let p = doc.paragraph_at_path(&BlockPath::top(0))?;
        let is_told = |r: &StyleRun| r.style.char_style.as_ref().is_some_and(mention);
        let told = p
            .spans
            .iter()
            .any(|r| r.start < end && start < r.end && is_told(r));
        let p = told.then(|| p.apply_style(start, end, SpanStyle::char_style_patch(None)));
        Some(match p {
            Some(p) => doc.with_only_paragraph(p),
            None => doc,
        })
    }

    /// A tree of one paragraph, with `p` as that one.
    fn with_only_paragraph(mut self, p: Paragraph) -> Self {
        self.blocks = std::iter::once(crate::Block::Paragraph(p)).collect();
        self
    }

    /// This document with `text` in the comment or reply `id`. Its author,
    /// date, range and thread stay. `None` when no comment has the id, or it
    /// says that already.
    pub fn edit_comment(&self, id: u32, text: &str) -> Option<Self> {
        let paragraphs = comment_paragraphs(text);
        if self.comment_defs.get(&id)?.paragraphs == paragraphs {
            return None;
        }
        let mut doc = self.clone();
        let def = doc.comment_defs.get_mut(&id)?;
        def.paragraphs = paragraphs;
        def.edited = true;
        Some(doc)
    }
}
