//! Plain text of several lines, pasted (issues #1094 / #309 / #1124).
//!
//! Each line is a paragraph like the one it goes into: its style, its list,
//! its direction, its own formatting. And all the text has the ONE look that
//! text typed at the paste position takes. That is what Word documents of
//! "Keep Text Only". Both are taken once, and the lines go in together through
//! the seam of every paste (`paste_seam`): a long text costs its length, not
//! its lines times the document's.

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PARAGRAPH_IDENTITY_ATTRS, Paragraph, ReviewStamp,
    SourceMarkup, SpanStyle, StyleRun,
};

impl SourceMarkup {
    /// What the file says of a new paragraph like this one: neither who it is
    /// nor what stands in its text.
    fn of_twin(&self) -> Self {
        let whose = |name: &str| PARAGRAPH_IDENTITY_ATTRS.contains(&name);
        let attrs = self.attrs.iter().filter(|a| !whose(&a.name));
        Self {
            attrs: attrs.cloned().collect(),
            ppr: self.ppr.clone(),
            ..Self::default()
        }
    }
}

impl Paragraph {
    /// An empty paragraph with everything this one has beside its text. It
    /// never looked otherwise: what is recorded of this one's look is not its.
    fn twin(&self) -> Paragraph {
        let markup = self.source_markup.as_deref();
        let mut twin = Paragraph {
            source_markup: markup.map(|m| Box::new(m.of_twin())),
            ..Paragraph::default()
        }
        .with_look_of(self);
        crate::para_change::accept(&mut twin);
        twin
    }

    /// This empty paragraph with `text` in it, in the look `look`.
    fn holding(&self, text: &str, look: &SpanStyle) -> Paragraph {
        let mut out = self.clone();
        let len = text.len() as u32;
        out.text = text.to_owned();
        if len > 0 && *look != SpanStyle::default() {
            out.spans.push(StyleRun {
                start: 0,
                end: len,
                style: look.clone(),
            });
        }
        if let Some(markup) = out.source_markup.as_deref_mut() {
            markup.text_len = len;
        }
        out
    }
}

impl DocumentTree {
    /// `text` put in at `at`, a paragraph for each of its lines (`\n`, `\r\n`
    /// or a bare `\r` ends one): the first goes on where `at` is, the text
    /// behind `at` follows the last. All of it looks like `look`, without one
    /// like text typed there. `review` records it as that author's insertion,
    /// the text and the paragraph marks it makes. Answers the new tree and the
    /// caret behind the last line.
    pub fn paste_lines(
        &self,
        at: LogicalPos,
        text: &str,
        look: Option<SpanStyle>,
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let Some((target, offset)) = self.rich_paste_target(&at) else {
            /* No paragraph to go into: the text gets one. */
            let mut base = self.clone();
            let at = LogicalPos::new(BlockPath::top(base.blocks.len() as u32), 0);
            base.blocks
                .push_back(Block::Paragraph(self.new_paragraph()));
            return base.paste_lines(at, &text, look, review);
        };
        let Some(into) = self.paragraph_at_path(&target) else {
            return (self.clone(), at);
        };
        if !text.contains('\n') {
            return self.with_line_at(LogicalPos::new(target, offset), &text, look, review);
        }
        /* Issue #1110 — struck text is no text: the lines are like the
        paragraph that will be there. */
        let one = review.and_then(|_| {
            let at = LogicalPos::new(target.clone(), offset);
            self.paragraph_when_accepted(&at)
        });
        let (into, within) = one.as_ref().map_or((into, offset), |(p, at)| (p, *at));
        let layer = self.table_layer_at(&target);
        let hidden = self.hidden_on_screen();
        let hidden = hidden.in_table_cell(layer.as_ref());
        let look = look.unwrap_or_else(|| match into.typing_joins_link(within) {
            /* Lines cut a link in two and are part of neither half. */
            true => hidden.unhidden(into, into.unlinked_style_at(within, &self.char_styles)),
            false => hidden.typing_style(into, within, &self.char_styles),
        });
        /* A mark as Enter makes it (issues #293 / #777); it shows (#857). */
        let mut line = into.twin();
        line.mark_style = into.enter_mark(into.mark_of_first_text(look.clone()));
        if hidden.mark(&line) {
            line.mark_style = hidden.shown_mark(&line);
        }
        let paragraph = |text| Block::Paragraph(line.holding(text, &look));
        let mut pasted: Vec<Block> = text.split('\n').map(paragraph).collect();
        /* The mark that was there ends the last line and stays as it is; that
        of a paragraph without text follows the new one, as when it is typed. */
        if into.says_something()
            && let Some(Block::Paragraph(last)) = pasted.last_mut()
        {
            last.mark_style.clone_from(&into.mark_style);
        }
        let (doc, caret) = self.put_in(&target, offset, pasted, review);
        (doc.with_shown_mark(&target), caret)
    }

    /// [`Self::paste_lines`] of one line, which is typed text.
    fn with_line_at(
        &self,
        at: LogicalPos,
        line: &str,
        look: Option<SpanStyle>,
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        let doc = match review {
            Some(r) => self.tracked_insert_text(at.clone(), line, r.author.into(), r.date.into()),
            None => self.insert_text(at.clone(), line),
        };
        let end = at.offset + line.len() as u32;
        let caret = LogicalPos::new(at.path.clone(), end);
        match look.filter(|_| !line.is_empty()) {
            Some(look) => (doc.set_span_style(at, end, look), caret),
            None => (doc, caret),
        }
    }
}

#[cfg(test)]
#[path = "paste_lines_tests.rs"]
mod tests;
