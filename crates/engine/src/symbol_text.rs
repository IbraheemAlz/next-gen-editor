//! Issue #766 — the text of a paragraph as the page shows it: what a symbol
//! font (Symbol, Wingdings, Wingdings 2 / 3) draws in the place of its codes.
//! U+F0B7 in Symbol is a bullet on the page, so it is one for the screen
//! reader, in a copied text, in a table of contents.
//!
//! Which font a character is in is a word of the whole cascade: the
//! document's defaults, the table's style, the paragraph's, the character
//! style, the run, and the theme. Whoever hands text to a reader asks
//! [`HiddenText::displayed`] (a paragraph) or
//! [`run_content::displayed_run_text`] (one run, its formatting at hand),
//! never a run's own formatting. The stored text is not changed.

use std::borrow::Cow;

use crate::{HiddenText, InlineKind, ObjectText, Paragraph, SpanStyle, run_content, snap_offset};

const SENTINEL: char = crate::text_input::OBJECT_SENTINEL;

impl HiddenText<'_> {
    /// The bytes `[lo, hi)` of `p` as the page shows them (module docs),
    /// borrowed where that is what is stored. `p` stands where these rules are
    /// for ([`Self::in_table_cell`]); `lo` and `hi` are char boundaries
    /// ([`Paragraph::snap_offset`]).
    pub fn displayed<'p>(&self, p: &'p Paragraph, lo: usize, hi: usize) -> Cow<'p, str> {
        let Some(stored) = p.text.get(lo..hi).filter(|t| !t.is_empty()) else {
            return Cow::Borrowed("");
        };
        let base = self.cascade.run(self.run_defaults, p.style_id.as_deref());
        let mut out: Option<String> = None;
        let mut done = lo;
        let mut read = |from: usize, to: usize, own: Option<&SpanStyle>| {
            let Some(text) = p.text.get(from..to).filter(|t| !t.is_empty()) else {
                return;
            };
            let style = self.cascade.text_style(&base, own);
            let shown = run_content::displayed_run_text(&style, self.theme, text);
            if let Cow::Owned(shown) = shown {
                let out = out.get_or_insert_with(|| String::with_capacity(hi - lo));
                out.push_str(&p.text[done..from]);
                out.push_str(&shown);
                done = to;
            }
        };
        let mut at = lo;
        for run in &p.spans {
            let (from, to) = ((run.start as usize).max(at), (run.end as usize).min(hi));
            if from < to {
                read(at, from, None);
                read(from, to, Some(&run.style));
                at = to;
            }
        }
        read(at, hi, None);
        match out {
            Some(mut out) => {
                out.push_str(&p.text[done..hi]);
                Cow::Owned(out)
            }
            None => Cow::Borrowed(stored),
        }
    }

    /// Issue #730 — [`Self::displayed`] with every `<w:sym>` in the range read
    /// as its character too (a clipboard's plain text), every form field as
    /// what it shows (#275) and every formula as its linear text (#858);
    /// `objects` says what the other objects are. ONE pass: the edits move
    /// bytes, so they cannot be applied one after the other over stored
    /// offsets.
    pub fn displayed_with_objects<'p>(
        &self,
        p: &'p Paragraph,
        lo: usize,
        hi: usize,
        objects: ObjectText<'_>,
    ) -> Cow<'p, str> {
        let mut edits: Vec<(usize, String)> = p
            .inline_objects
            .iter()
            .filter_map(|o| {
                let at = snap_offset(&p.text, o.at) as usize;
                let shown = match &o.kind {
                    InlineKind::Symbol { font, char } => {
                        run_content::symbol_char(font, char).to_string()
                    }
                    InlineKind::FormField { field } => field.shown_text(),
                    InlineKind::Math { formula } => formula.linear_text(),
                    kind => objects.of(kind)?,
                };
                Some((at, shown))
            })
            .filter(|(at, _)| {
                let is_object = |t: &str| t.starts_with(SENTINEL);
                (lo..hi.min(p.text.len())).contains(at) && p.text.get(*at..).is_some_and(is_object)
            })
            .collect();
        if edits.is_empty() {
            return objects.without_orphans(self.displayed(p, lo, hi));
        }
        crate::sort::by_key(&mut edits, |(at, _)| *at);
        let mut out = String::with_capacity(hi.saturating_sub(lo));
        let mut cursor = lo;
        for (at, replacement) in edits {
            if at < cursor {
                continue;
            }
            out.push_str(&self.displayed(p, cursor, at));
            out.push_str(&replacement);
            cursor = at + SENTINEL.len_utf8();
        }
        if cursor < hi {
            out.push_str(&self.displayed(p, cursor, hi));
        }
        objects.without_orphans(Cow::Owned(out))
    }
}
