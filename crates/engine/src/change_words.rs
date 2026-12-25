//! What the review pane says about a tracked change besides who made it and
//! when: the words it took or brought, and which formatting it changed.
//!
//! Measured on the cards of Word for the web (2026-12-24): "Added hello
//! world"; "Deleted old row gone" (a table row: the text of its cells);
//! "Replaced old words with new words"; "Formatted: Not Bold, Font Size";
//! "Formatted: Indent, Spacing"; "Formatted: Style". Tabs and line ends read
//! as a space, and a long text ends after 300 characters. The records of the
//! text in a table row say nothing themselves: the row's does.
//!
//! The text comes from the one walk that makes plain text of a range
//! ([`DocumentTree::targets_plain_text`]), so hidden text stays out of it.
//! What is no text ([`HELD`]) and what was formatted ([`LOOKS`]) are tokens:
//! the words for them are the shell's (`packages/ui/src/changeCards.ts`).

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};

use crate::hidden_text::HiddenText;
use crate::resolve_map::tree;
use crate::revision_refs::row_paragraphs;
use crate::text_ground::NO_COLOR;
use crate::text_input::{COLUMN_BREAK, OBJECT_SENTINEL, PAGE_BREAK};
use crate::{
    Alignment, DocumentTree, InlineKind, InlineObject, LetterLook, NoteAnchor, NoteLabels,
    ObjectText, ParaPropsChange, Paragraph, PathStep, RangeTarget, RevisionEntry, RevisionKind,
    RevisionSlot, SpanStyle, TextDirection, VertAlign,
};

/// The most characters of one record's text that are handed out: one more than
/// a card shows, so that it can say that there is more.
const MAX_CHARS: usize = 301;

/// What a changed stretch can hold that is no text.
pub const HELD: [&str; 13] = [
    "picture",
    "chart",
    "shape",
    "text-box",
    "equation",
    "horizontal-line",
    "watermark",
    "page-break",
    "column-break",
    "line-break",
    "tab",
    "space",
    "object",
];

/// Which formatting a change can be about, in the order a card lists it
/// (Word's: "Italic, Underline, Font Size, Font Color, Highlight, Font").
pub const LOOKS: [&str; 49] = [
    "style",
    "list",
    "bold",
    "not-bold",
    "italic",
    "not-italic",
    "underline",
    "not-underline",
    "strikethrough",
    "not-strikethrough",
    "double-strikethrough",
    "not-double-strikethrough",
    "superscript",
    "not-superscript",
    "subscript",
    "not-subscript",
    "all-caps",
    "not-all-caps",
    "small-caps",
    "not-small-caps",
    "hidden",
    "not-hidden",
    "font-size",
    "font-color",
    "highlight",
    "not-highlight",
    "font",
    "character-spacing",
    "underline-color",
    "emphasis-mark",
    "text-border",
    "text-effects",
    "language",
    "centered",
    "justified",
    "distributed",
    "justified-low",
    "justified-medium",
    "justified-high",
    "align-left",
    "align-right",
    "indent",
    "spacing",
    "text-direction",
    "borders",
    "shading",
    "tabs",
    "line-and-page-breaks",
    "outline-level",
];

/// What one record of [`DocumentTree::revision_entries`] says to a reader.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeWords {
    /// The first record (`revision_id`) of the [`crate::Change`] it is part of.
    pub change: u32,
    /// Where it stands among all records when they are read change by change,
    /// in the order Next goes ([`DocumentTree::changes`]): the records of a
    /// paragraph are kept in the order they were made.
    pub place: usize,
    /// The text it covers, on one line and not longer than a card needs.
    pub text: String,
    /// What else it covers ([`HELD`]), each once.
    pub holds: Vec<&'static str>,
    /// Which formatting it changed ([`LOOKS`]).
    pub look: Vec<&'static str>,
}

impl DocumentTree {
    /// [`ChangeWords`] of every one of `entries`, which are all of
    /// [`Self::revision_entries`]. A reference to a note reads as the number
    /// `notes` gives it.
    pub fn change_words(
        &self,
        entries: &[RevisionEntry<'_>],
        notes: NoteLabels,
    ) -> Vec<ChangeWords> {
        let mut change_of: HashMap<u32, (u32, usize)> = HashMap::with_capacity(entries.len());
        for change in self.changes_among(entries) {
            for id in &change.ids {
                change_of.insert(*id, (change.ids[0], change_of.len()));
            }
        }
        /* The rows that said their text, by their change. */
        let mut said: SaidRows<'_> = HashSet::new();
        /* The numbers of the notes take a walk over the whole document. */
        let markers = LazyCell::new(notes);
        let mut out = Vec::with_capacity(entries.len());
        for of_story in entries.chunk_by(|a, b| a.at.story == b.at.story) {
            let Some(first) = of_story.first() else {
                continue;
            };
            let story = tree(self, &first.at.story);
            let hidden = story.as_ref().map(|s| s.hidden_on_screen());
            for e in of_story {
                let last = (e.id, entries.len());
                let (change, place) = change_of.get(&e.id).copied().unwrap_or(last);
                let mut words = match (&story, &hidden) {
                    (Some(story), Some(hidden)) if !in_a_row(&said, change, e) => {
                        let reader = Reader {
                            story,
                            hidden,
                            markers: &markers,
                        };
                        reader.words_of(e)
                    }
                    _ => ChangeWords::default(),
                };
                (words.change, words.place) = (change, place);
                if let RevisionSlot::Row { row, .. } = e.at.slot {
                    said.insert((change, &e.at.path.steps, row));
                }
                out.push(words);
            }
            said.clear();
        }
        out
    }
}

/// Rows of a table: their change, the steps to the table, the row.
type SaidRows<'a> = HashSet<(u32, &'a [PathStep], u32)>;

/// Whether `e` lies in one of the rows `said` holds of its change: one
/// question for each table around it, however many rows there are.
fn in_a_row(said: &SaidRows<'_>, change: u32, e: &RevisionEntry<'_>) -> bool {
    let steps = &e.at.path.steps;
    steps.iter().enumerate().any(|(depth, step)| {
        matches!(step, PathStep::Cell { row, .. } if said.contains(&(change, &steps[..depth], *row)))
    })
}

/// Reads the records of one story.
struct Reader<'a, 'n> {
    story: &'a DocumentTree,
    hidden: &'a HiddenText<'a>,
    markers: &'a LazyCell<HashMap<NoteAnchor, String>, NoteLabels<'n>>,
}

impl Reader<'_, '_> {
    fn words_of(&self, e: &RevisionEntry<'_>) -> ChangeWords {
        let r = e.revision;
        let formatted = r.kind == RevisionKind::FormatChange;
        let mut words = ChangeWords::default();
        match (e.at.slot, e.paragraph) {
            (RevisionSlot::Text(_), Some(p)) if formatted => {
                let was = r.prev_attrs.clone().unwrap_or_default();
                let now = p
                    .spans
                    .iter()
                    .filter(|s| s.start < r.end && r.start < s.end);
                let mut any = false;
                for span in now {
                    any = true;
                    text_look(&span.style, &was, &mut words.look);
                }
                if !any {
                    text_look(&SpanStyle::default(), &was, &mut words.look);
                }
            }
            (RevisionSlot::Mark(_), Some(p)) if formatted => {
                let now = p.mark_style.as_deref().cloned().unwrap_or_default();
                let was = r.prev_attrs.clone().unwrap_or_default();
                text_look(&now, &was, &mut words.look);
            }
            (RevisionSlot::Props, Some(p)) => {
                if let Some(was) = p.props_change() {
                    paragraph_look(p, was, &mut words.look);
                }
            }
            (RevisionSlot::Text(_), Some(p)) => {
                let target = RangeTarget {
                    path: e.at.path.clone(),
                    lo: r.start,
                    hi: r.end,
                    mark: false,
                };
                held(p, r.start, r.end, &mut words.holds);
                words.text = self.text(&[target]);
            }
            (RevisionSlot::Row { row, .. }, _) => {
                let paragraphs = row_paragraphs(self.story, &e.at.path, row);
                let targets: Vec<RangeTarget> = paragraphs
                    .into_iter()
                    .map(|(path, p)| {
                        held(p, 0, p.text.len() as u32, &mut words.holds);
                        RangeTarget {
                            path,
                            lo: 0,
                            hi: p.text.len() as u32,
                            mark: false,
                        }
                    })
                    .collect();
                words.text = self.text(&targets);
            }
            _ => {}
        }
        in_order(&mut words.look);
        words
    }

    /// The text of `targets` on one line.
    fn text(&self, targets: &[RangeTarget]) -> String {
        let has_note = |o: &InlineObject| {
            matches!(
                o.kind,
                InlineKind::FootnoteRef { .. } | InlineKind::EndnoteRef { .. }
            )
        };
        let noted = targets
            .iter()
            .filter_map(|t| self.story.paragraph_at_path(&t.path))
            .any(|p| p.inline_objects.iter().any(has_note));
        let objects = match noted {
            true => ObjectText::Notes(self.markers),
            false => ObjectText::Left,
        };
        let text = self.story.targets_text_as(targets, self.hidden, objects);
        let one_line = text.chars().map(|c| match c {
            '\n' | '\t' | PAGE_BREAK => ' ',
            other => other,
        });
        one_line.take(MAX_CHARS).collect()
    }
}

/// What bytes `lo..hi` of `p` hold that is no text, behind `out`.
fn held(p: &Paragraph, lo: u32, hi: u32, out: &mut Vec<&'static str>) {
    let (lo, hi) = (p.snap_offset(lo), p.snap_offset(hi));
    let Some(text) = p.text.get(lo as usize..hi.max(lo) as usize) else {
        return;
    };
    for (at, c) in text.char_indices() {
        let token = match c {
            OBJECT_SENTINEL => {
                let at = lo + at as u32;
                match p.inline_objects.iter().find(|o| o.at == at) {
                    Some(o) => object(o),
                    None => continue,
                }
            }
            PAGE_BREAK => "page-break",
            COLUMN_BREAK => "column-break",
            '\u{2028}' | '\n' | '\r' => "line-break",
            '\t' => "tab",
            c if c.is_whitespace() => "space",
            _ => continue,
        };
        if !out.contains(&token) {
            out.push(token);
        }
    }
}

fn object(o: &InlineObject) -> &'static str {
    match &o.kind {
        InlineKind::Image { .. } if o.kind.chart_part().is_some() => "chart",
        InlineKind::Image { .. } if o.external_picture().is_some() => "picture",
        InlineKind::Image { .. } if o.drawing.is_some() => "shape",
        InlineKind::Image { .. } => "picture",
        InlineKind::TextBox { .. } => "text-box",
        InlineKind::Math { .. } => "equation",
        InlineKind::HorizontalLine(_) => "horizontal-line",
        InlineKind::Watermark(_) => "watermark",
        InlineKind::PositionalTab { .. } => "tab",
        InlineKind::FootnoteRef { .. }
        | InlineKind::EndnoteRef { .. }
        | InlineKind::NoteSelfRef { .. }
        | InlineKind::Symbol { .. }
        | InlineKind::FormField { .. } => "object",
    }
}

/// `look` in the order of [`LOOKS`], every token once.
fn in_order(look: &mut Vec<&'static str>) {
    if look.len() > 1 {
        let found = std::mem::take(look);
        look.extend(LOOKS.iter().filter(|l| found.contains(l)));
    }
}

/// What text formatted `now` has or lacks that was different as `was`. Which
/// way its letters run is no formatting anyone chose (`run_direction`).
fn text_look(now: &SpanStyle, was: &SpanStyle, out: &mut Vec<&'static str>) {
    let mut switch = |pairs: &[(Option<bool>, Option<bool>)], on, off| {
        if let Some((now, was)) = pairs.iter().find(|(now, was)| now != was) {
            /* A switch that says nothing any more is what the style says:
            the other way round. */
            let is_on = now.unwrap_or(*was == Some(false));
            out.push(if is_on { on } else { off });
        }
    };
    let bold = [(now.bold, was.bold), (now.bold_cs, was.bold_cs)];
    switch(&bold, "bold", "not-bold");
    let italic = [(now.italic, was.italic), (now.italic_cs, was.italic_cs)];
    switch(&italic, "italic", "not-italic");
    let line = |s: &SpanStyle| s.underline.map(|u| u.is_visible());
    if now.underline != was.underline {
        /* Another kind of line is a line all the same. */
        let was_line = line(was).filter(|_| line(now) != line(was));
        let was_line = was_line.or(line(now).map(|on| !on));
        switch(&[(line(now), was_line)], "underline", "not-underline");
    }
    switch(
        &[(now.strike, was.strike)],
        "strikethrough",
        "not-strikethrough",
    );
    let (now_look, was_look) = (&now.letters, &was.letters);
    switch(
        &[(now_look.double_strike, was_look.double_strike)],
        "double-strikethrough",
        "not-double-strikethrough",
    );
    switch(&[(now.caps, was.caps)], "all-caps", "not-all-caps");
    switch(
        &[(now.small_caps, was.small_caps)],
        "small-caps",
        "not-small-caps",
    );
    switch(&[(now.vanish, was.vanish)], "hidden", "not-hidden");
    if now.vert_align != was.vert_align {
        let is = now.vert_align.unwrap_or_default();
        let before = was.vert_align.unwrap_or_default();
        out.push(match (is, before) {
            (VertAlign::Superscript, _) => "superscript",
            (VertAlign::Subscript, _) => "subscript",
            (VertAlign::Baseline, VertAlign::Subscript) => "not-subscript",
            (VertAlign::Baseline, _) => "not-superscript",
        });
    }
    if now.highlight != was.highlight {
        let none = now.highlight.is_none_or(|c| c == NO_COLOR);
        out.push(if none { "not-highlight" } else { "highlight" });
    }
    let mut say = |changed: bool, token| {
        if changed {
            out.push(token);
        }
    };
    say(
        (now.font_size, now.font_size_cs) != (was.font_size, was.font_size_cs),
        "font-size",
    );
    say(
        (now.color, &now.color_theme) != (was.color, &was.color_theme),
        "font-color",
    );
    /* The colour behind text is kept as both: one is said. */
    let shade = |s: &SpanStyle| (s.bg_color, s.bg_pattern.clone());
    say(
        shade(now) != shade(was) && now.highlight == was.highlight,
        "shading",
    );
    let font = |s: &SpanStyle| {
        let named = (s.font_family.clone(), s.font_family_cs.clone());
        let kept = (s.raw_font_family.clone(), s.font_theme.clone());
        (named, kept, s.font_bindings.clone())
    };
    say(font(now) != font(was), "font");
    /* How far the letters stand apart: kerning and ligatures too. */
    let apart = |s: &SpanStyle| (s.advanced, s.typography.settable());
    say(apart(now) != apart(was), "character-spacing");
    let line_color = |l: &LetterLook| (l.line_color, l.line_color_theme.clone());
    say(
        line_color(now_look) != line_color(was_look),
        "underline-color",
    );
    say(now_look.emphasis != was_look.emphasis, "emphasis-mark");
    say(now_look.border != was_look.border, "text-border");
    let effects = |l: &LetterLook| [l.outline, l.shadow, l.emboss, l.imprint];
    say(effects(now_look) != effects(was_look), "text-effects");
    say(now.lang != was.lang, "language");
    say(now.char_style != was.char_style, "style");
}

/// What the paragraph `p` says of itself that it did not say as `was`.
fn paragraph_look(p: &Paragraph, was: &ParaPropsChange, out: &mut Vec<&'static str>) {
    let (now, before) = (&p.direct_overrides, &was.props);
    let mut say = |changed: bool, token| {
        if changed {
            out.push(token);
        }
    };
    say(p.style_id != was.style_id, "style");
    say(p.direct_list_binding() != before.list_item, "list");
    let rtl = p.props.direction == Some(TextDirection::Rtl);
    let edge = match (p.props.alignment.unwrap_or(Alignment::Start), rtl) {
        (Alignment::Center, _) => "centered",
        (Alignment::Justify, _) => "justified",
        (Alignment::Distribute, _) => "distributed",
        (Alignment::LowKashida, _) => "justified-low",
        (Alignment::MediumKashida, _) => "justified-medium",
        (Alignment::HighKashida, _) => "justified-high",
        (Alignment::Start, false) | (Alignment::End, true) => "align-left",
        (Alignment::End, false) | (Alignment::Start, true) => "align-right",
    };
    say(now.alignment != before.alignment, edge);
    say(now.indent != before.indent, "indent");
    say(
        now.spacing != before.spacing
            || now.spacing_zero != before.spacing_zero
            || now.auto_spacing != before.auto_spacing
            || now.contextual_spacing != before.contextual_spacing
            || now.line_height != before.line_height,
        "spacing",
    );
    say(now.direction != before.direction, "text-direction");
    say(now.borders != before.borders, "borders");
    say(
        now.shading != before.shading || now.shading_pattern != before.shading_pattern,
        "shading",
    );
    say(now.tab_stops != before.tab_stops, "tabs");
    say(
        now.keep_next != before.keep_next
            || now.keep_lines != before.keep_lines
            || now.page_break_before != before.page_break_before
            || now.widow_control != before.widow_control,
        "line-and-page-breaks",
    );
    say(now.outline_level != before.outline_level, "outline-level");
}
