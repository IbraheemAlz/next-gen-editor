//! Issue #857 — hidden text (`<w:vanish/>`, ECMA-376 §17.3.2.41): text the
//! author took out of the printed page without deleting it (a contractor's
//! comment, an exam's answer key).
//!
//! `SpanStyle::vanish` folds through the ONE text-style cascade
//! ([`StyleCascade::text_style`]: `docDefaults → table style → paragraph
//! style chain → character style → the run`), so a style can hide text and a
//! run can show itself again (`<w:vanish w:val="0"/>`). This module is the
//! ONE place that says WHICH bytes of a paragraph are hidden and how a
//! position in the text a reader sees maps to a position in the stored text
//! and back. Everything that shows, counts or hands out text goes through
//! it:
//!
//! - [`HiddenText`] — the document's rules, built once per sweep
//!   ([`DocumentTree::hidden_text`]): the hidden byte ranges of a paragraph,
//!   whether its mark is hidden, whether nothing of it shows at all;
//! - [`VisibleText`] — one paragraph's text without its hidden bytes, with
//!   both offset maps. Caret stepping, Backspace / Delete, the word model,
//!   and the layout composer (`layout::hidden`) work on it;
//! - [`DocumentTree::without_hidden_text`] — the tree a reader sees, for
//!   whoever hands the document to someone else (clipboard, HTML / plain
//!   text export). The word count is not one: Word for the web counts hidden
//!   words (`text_count`, issue #788).
//!
//! What Word prints (its reading view, 2026-12-24): a hidden run leaves no
//! gap (`AB[secret]CD` reads `ABCD`), and a paragraph hidden together with
//! its mark takes no line and no spacing. `<w:webHidden/>` (web layout only)
//! and `<w:specVanish/>` (a style separator's mark, always next to
//! `<w:vanish/>`) are transported and hide nothing by themselves.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::char_styles::CharacterStyles;
use crate::numbering::{LvlDef, NumberingDefinitions};
use crate::theme::DocumentTheme;
use crate::tracked_format::Look;
use crate::{
    Block, BlockPath, DocumentTree, InlineKind, InlineObject, LogicalPos, Paragraph, PathStep,
    RangeTarget, SpanStyle, StyleCascade, Table, TableCellLayer, TableFormat, TableStyle,
    VMergeRole, mutate_paragraph_in_top, resolve_table_layers,
};

/// How deep in one another the tables are read that a row holds, to say
/// whether anything of it shows.
const NESTED_ROWS_READ: u32 = 8;

/// Which side of a hidden range a position at its seam means: the byte
/// before the hidden bytes, or the one after them. Both are drawn at the
/// same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeamSide {
    Before,
    After,
}

/// Byte ranges left out of a text (ascending, disjoint, never adjacent) and
/// the maps between the offsets of the text with them and without them: what
/// hidden text takes out of a paragraph, and what a review view does (issue
/// #47, `review_view`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gaps(Vec<(u32, u32)>);

impl Gaps {
    pub fn new(ranges: Vec<(u32, u32)>) -> Self {
        Gaps(ranges)
    }

    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.0
    }

    /// `true` when nothing is left out: both maps are the identity.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The visible offset of the stored offset `at` (an offset inside a
    /// gap is its seam).
    pub fn to_visible(&self, at: u32) -> u32 {
        let mut cut = 0;
        for &(lo, hi) in &self.0 {
            if at <= lo {
                break;
            }
            cut += at.min(hi) - lo;
        }
        at - cut
    }

    /// The stored offset of the visible offset `v`; at a seam `side` picks
    /// the end of the gap it means.
    pub fn to_stored(&self, v: u32, side: SeamSide) -> u32 {
        let mut at = v;
        for &(lo, hi) in &self.0 {
            if at < lo || (at == lo && side == SeamSide::Before) {
                break;
            }
            at = at.saturating_add(hi - lo);
        }
        at
    }

    /// The gap `at` lies strictly inside of.
    pub fn around(&self, at: u32) -> Option<(u32, u32)> {
        self.0.iter().find(|&&(lo, hi)| lo < at && at < hi).copied()
    }
}

/// One paragraph's text as a reader sees it, and the maps between its
/// offsets and the stored ones. Borrowed, with identity maps, for a
/// paragraph that hides nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleText<'p> {
    /// The text without the hidden bytes.
    pub text: Cow<'p, str>,
    /// The hidden byte ranges of the stored text.
    hidden: Gaps,
}

impl<'p> VisibleText<'p> {
    /// `text` without the byte ranges `hidden` (ascending, disjoint, on
    /// char boundaries).
    pub fn new(text: &'p str, hidden: Vec<(u32, u32)>) -> Self {
        if hidden.is_empty() {
            return VisibleText {
                text: Cow::Borrowed(text),
                hidden: Gaps(hidden),
            };
        }
        let mut shown = String::with_capacity(text.len());
        let mut at = 0usize;
        for &(lo, hi) in &hidden {
            shown.push_str(text.get(at..lo as usize).unwrap_or(""));
            at = hi as usize;
        }
        shown.push_str(text.get(at..).unwrap_or(""));
        VisibleText {
            text: Cow::Owned(shown),
            hidden: Gaps(hidden),
        }
    }

    /// This text of `p` without what is tracked as deleted either: what a
    /// field that repeats it shows (issue #1095).
    pub(crate) fn without_deleted(self, p: &'p Paragraph) -> Self {
        let end = p.text.len() as u32;
        let shown = visible_pieces(self.hidden(), 0, end);
        let live = p.live_ranges(0, end);
        if live == [(0, end)] || end == 0 {
            return self;
        }
        let kept: Vec<(u32, u32)> = shown
            .iter()
            .flat_map(|&(a, b)| {
                live.iter()
                    .map(move |&(c, d)| (a.max(c), b.min(d)))
                    .filter(|(s, e)| s < e)
            })
            .collect();
        VisibleText::new(&p.text, crate::tracked::subtract(&[(0, end)], &kept))
    }

    /// The hidden byte ranges of the stored text.
    pub fn hidden(&self) -> &[(u32, u32)] {
        self.hidden.ranges()
    }

    /// `true` when nothing is hidden: both maps are the identity.
    pub fn is_whole(&self) -> bool {
        self.hidden.is_empty()
    }

    /// The visible offset of the stored offset `at` (an offset inside a
    /// hidden range is its seam).
    pub fn to_visible(&self, at: u32) -> u32 {
        self.hidden.to_visible(at)
    }

    /// The stored offset of the visible offset `v`; at a seam `side` picks
    /// the end of the hidden range it means.
    pub fn to_stored(&self, v: u32, side: SeamSide) -> u32 {
        self.hidden.to_stored(v, side)
    }

    /// Whether nothing a reader sees stands in front of the stored offset
    /// `at`: for them it is the paragraph's start.
    pub fn at_start(&self, at: u32) -> bool {
        self.to_visible(at) == 0
    }

    /// Whether nothing a reader sees stands behind the stored offset `at`:
    /// for them it is the paragraph's end.
    pub fn at_end(&self, at: u32) -> bool {
        self.to_visible(at) as usize == self.text.len()
    }

    /// The stored offset `at`, behind the hidden text that ends the
    /// paragraph when nothing else follows: at the end of what a reader sees
    /// they are at the end of the paragraph.
    pub fn past_hidden_tail(&self, at: u32) -> u32 {
        if self.at_end(at) {
            self.to_stored(self.to_visible(at), SeamSide::After)
        } else {
            at
        }
    }

    /// The stored bytes of the visible range `[lo, hi)`, the hidden ones
    /// inside it left out: ascending, never empty pieces.
    pub fn stored_pieces(&self, lo: u32, hi: u32) -> Vec<(u32, u32)> {
        if lo >= hi {
            return Vec::new();
        }
        let start = self.to_stored(lo, SeamSide::After);
        let end = self.to_stored(hi, SeamSide::Before);
        visible_pieces(self.hidden(), start, end)
    }

    /// `p`, the paragraph this text is of, as a reader sees it.
    pub fn paragraph<'q>(&self, p: &'q Paragraph) -> Cow<'q, Paragraph> {
        if self.is_whole() {
            Cow::Borrowed(p)
        } else {
            Cow::Owned(without_ranges(p, self.hidden()))
        }
    }

    /// `at` moved out of the hidden range it lies strictly inside of (to
    /// the end `side` names); an offset at a seam or in visible text is
    /// kept.
    pub fn out_of_hidden(&self, at: u32, side: SeamSide) -> u32 {
        match self.hidden.around(at) {
            Some((lo, _)) if side == SeamSide::Before => lo,
            Some((_, hi)) => hi,
            None => at,
        }
    }
}

/// The parts of `[lo, hi)` no range of `hidden` (ascending, disjoint)
/// covers.
pub fn visible_pieces(hidden: &[(u32, u32)], lo: u32, hi: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut at = lo;
    for &(a, b) in hidden {
        if b <= at {
            continue;
        }
        if a >= hi {
            break;
        }
        if a > at {
            out.push((at, a));
        }
        at = b;
    }
    if at < hi {
        out.push((at, hi));
    }
    out
}

/// What the document hides (module docs), built once per sweep; and what the
/// rest of its text shows, where that is not what is stored
/// (`symbol_text.rs`).
#[derive(Clone, Copy)]
pub struct HiddenText<'a> {
    pub(crate) cascade: StyleCascade<'a>,
    pub(crate) run_defaults: &'a SpanStyle,
    /// Issue #766 — the fonts of a theme are among those of the text.
    pub(crate) theme: Option<&'a DocumentTheme>,
    table_styles: &'a HashMap<String, TableStyle>,
    /// Some paragraph / character style or the document defaults hide
    /// text: a paragraph with no hidden run of its own may still hide some.
    styles_hide: bool,
    /// A table style does: a cell's paragraphs need its layer.
    tables_hide: bool,
    /// Issue #766 — a table style names a font: what a cell's text shows needs
    /// its layer.
    tables_name_fonts: bool,
    /// Issue #916 — the document's lists ([`Self::with_lists`]), whose levels
    /// can hide their numbers.
    lists: Option<&'a NumberingDefinitions>,
    /// Some level of them does.
    lists_hide: bool,
    /// The "show hidden text" view: nothing counts as hidden.
    shown: bool,
}

impl DocumentTree {
    /// Issue #857 — what this document hides from its readers: the rules of
    /// whatever leaves the program (a PDF, a copy, an export). They stay the
    /// same while the screen shows hidden text.
    pub fn hidden_text(&self) -> HiddenText<'_> {
        HiddenText::new(
            self.style_cascade(),
            &self.style_run_defaults,
            &self.table_styles,
        )
        .with_lists(&self.numbering)
        .with_theme(self.theme.as_deref())
    }

    /// Issue #910 — what it hides from the one who works on it: nothing while
    /// the screen shows hidden text ([`Self::hidden_shown`]). The rules of
    /// the page on the screen, of the caret and of every edit, so that these
    /// see one and the same text.
    pub fn hidden_on_screen(&self) -> HiddenText<'_> {
        self.hidden_text().shown(self.hidden_shown)
    }

    /// This document as it leaves the program, whatever the screen shows of
    /// it (issue #910).
    pub fn as_printed(self) -> Self {
        DocumentTree {
            hidden_shown: false,
            ..self
        }
    }

    /// The document the one who works on it sees
    /// ([`Self::hidden_on_screen`]): all of it, or
    /// [`Self::without_hidden_text`].
    pub fn seen_on_screen(&self) -> Cow<'_, DocumentTree> {
        match self.hidden_shown {
            true => Cow::Borrowed(self),
            false => self.without_hidden_text(),
        }
    }

    /// Whether anything in this document may be hidden. This reads every
    /// paragraph: a question for a switch, never for a key.
    pub fn hides_text(&self) -> bool {
        self.hidden_text().any_in_document(self)
    }

    /// Text just put at `at` (`len` bytes) shows, also where the text beside
    /// it is hidden: it takes the formatting of the visible text there
    /// ([`HiddenText::typing_style`]). Every door that puts text in asks it.
    /// While hidden text shows (issue #910) it is text like any other, and
    /// what is typed in it is hidden with it.
    pub fn with_shown_text(self, at: &LogicalPos, len: usize) -> DocumentTree {
        let end = at.offset.saturating_add(len as u32);
        let style = self.paragraph_at_path(&at.path).and_then(|p| {
            let hidden = self.hidden_on_screen();
            let hides = hidden
                .visible_at(&self, &at.path, p)
                .hidden()
                .iter()
                .any(|&(lo, hi)| lo < end && hi > at.offset);
            hides.then(|| {
                let layer = self.table_layer_at(&at.path);
                hidden.in_table_cell(layer.as_ref()).typing_style(
                    &p.delete_text(at.offset, end),
                    at.offset,
                    &self.char_styles,
                )
            })
        });
        match style {
            Some(style) => self.set_span_style(at.clone(), end, style),
            None => self,
        }
    }

    /// Issue #857 — this tree with the mark of the paragraph at `path`
    /// shown: a paragraph the user has just made must have a line for the
    /// caret, whatever text its mark took its formatting from.
    pub fn with_shown_mark(&self, path: &BlockPath) -> DocumentTree {
        let hidden = self.hidden_on_screen();
        let layer = self.table_layer_at(path);
        let hidden = hidden.in_table_cell(layer.as_ref());
        let Some(p) = self.paragraph_at_path(path).filter(|p| hidden.mark(p)) else {
            return self.clone();
        };
        let mark = hidden.shown_mark(p);
        let mut out = self.clone();
        let _ = mutate_paragraph_in_top(&mut out.blocks, path, |p| {
            p.mark_style = mark;
            p.dirty = true;
        });
        out
    }

    /// Issue #857 — the document a reader sees: this tree without its
    /// hidden text and without the paragraphs nothing of which shows, in
    /// every story (body, headers, footers, notes, text boxes, table
    /// cells). For whoever hands the text on — the clipboard, the HTML and
    /// plain-text exports; never for a `.docx` save, which keeps everything.
    /// Borrowed when nothing is hidden.
    ///
    /// A container keeps at least one paragraph, and a hidden paragraph
    /// that ends a section stays as an empty one: the break is structure,
    /// not text.
    pub fn without_hidden_text(&self) -> Cow<'_, DocumentTree> {
        let hidden = self.hidden_text();
        if !hidden.any_in_document(self) {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        let body: Vec<Block> = self.blocks.iter().cloned().collect();
        out.blocks = hidden.strip_blocks(&body, 0).into_iter().collect();
        for part in out.headers.values_mut().chain(out.footers.values_mut()) {
            *part = hidden.strip_blocks(part, 0);
        }
        for story in out
            .footnote_stories
            .values_mut()
            .chain(out.endnote_stories.values_mut())
        {
            story.body = hidden.strip_blocks(&story.body, 0);
        }
        Cow::Owned(out)
    }
}

impl<'a> HiddenText<'a> {
    /// What the run cascade `cascade` over `run_defaults` hides, in a
    /// document with `table_styles`.
    pub fn new(
        cascade: StyleCascade<'a>,
        run_defaults: &'a SpanStyle,
        table_styles: &'a HashMap<String, TableStyle>,
    ) -> Self {
        let hides = |s: &SpanStyle| s.vanish == Some(true);
        let in_tables = |says: &dyn Fn(&SpanStyle) -> bool| {
            let mut parts = table_styles.values().flat_map(|t| t.parts.values());
            parts.any(|p| says(&p.run))
        };
        HiddenText {
            styles_hide: hides(run_defaults)
                || cascade.default_character().is_some_and(hides)
                || cascade.styles.values().any(|s| hides(&s.run))
                || cascade
                    .character_styles()
                    .is_some_and(|styles| styles.values().any(|s| hides(&s.run))),
            tables_hide: in_tables(&hides),
            tables_name_fonts: in_tables(&|s| {
                s.names_latin_family() || s.font_family_cs.is_some() || s.font_bindings.is_some()
            }),
            cascade,
            run_defaults,
            theme: None,
            table_styles,
            lists: None,
            lists_hide: false,
            shown: false,
        }
    }

    /// Issue #916 — these rules with the document's lists: whether the number
    /// of an item shows ([`Self::marker`]) is the level's word too.
    pub fn with_lists(mut self, lists: &'a NumberingDefinitions) -> Self {
        self.lists = Some(lists);
        self.lists_hide = lists.levels().any(|l| {
            let own = l.marker_style.as_deref();
            own.is_some_and(|s| s.vanish == Some(true))
        });
        self
    }

    /// Issue #766 — these rules with the document's theme: its fonts are
    /// among those a run can be in.
    fn with_theme(mut self, theme: Option<&'a DocumentTheme>) -> Self {
        self.theme = theme;
        self
    }

    /// These rules under the "show hidden text" view (`on`): nothing is
    /// hidden while it is on. The screen's come from
    /// [`DocumentTree::hidden_on_screen`].
    pub fn shown(mut self, on: bool) -> Self {
        self.shown = on;
        self
    }

    /// Whether the "show hidden text" view is on ([`Self::shown`]).
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Issue #910 — whether text with the effective formatting `style` shows
    /// only because the view does: a dotted line stands under it.
    pub fn shows_hidden(&self, style: &SpanStyle) -> bool {
        self.shown && style.vanish == Some(true)
    }

    /// Whether text with the effective formatting `style`
    /// ([`StyleCascade::text_style`]) is hidden.
    pub fn hides(&self, style: &SpanStyle) -> bool {
        !self.shown && style.vanish == Some(true)
    }

    /// Which of a container's `blocks` (a section of the body, a header, a
    /// note, a text box, a table cell) take no room: its hidden paragraphs
    /// ([`Self::paragraph`]) — but a container nothing else of which shows
    /// keeps its last one, as one empty line, so there is always a place
    /// for the caret. Empty when none does, the answer of every ordinary
    /// container.
    pub fn collapsed<'b>(&self, blocks: impl IntoIterator<Item = &'b Block>) -> Vec<bool> {
        let mut any = false;
        let mut out: Vec<bool> = blocks
            .into_iter()
            .map(|b| {
                let gone = b.as_paragraph().is_some_and(|p| self.paragraph(p));
                any |= gone;
                gone
            })
            .collect();
        if !any {
            return Vec::new();
        }
        if out.iter().all(|&gone| gone)
            && let Some(last) = out.last_mut()
        {
            *last = false;
        }
        out
    }

    /// Issue #915 — which rows of `table`, a table of this document, take no
    /// room: nothing of them shows, neither a paragraph of their cells
    /// ([`Self::paragraph`]) nor a table in one, and the table looks as if
    /// they were not there. Two such rows stay, as empty ones: the last row
    /// of a table nothing of which shows (the caret needs a place, as in
    /// [`Self::collapsed`]), and a row in which a merged cell begins that goes
    /// on below it. Empty when no row goes, the answer of every ordinary
    /// table.
    pub fn collapsed_rows(&self, table: &Table) -> Vec<bool> {
        let layers = self.table_layers(table);
        let mut out: Vec<bool> = (0..table.rows.len())
            .map(|r| self.row_is_hidden(table, layers.as_ref(), r, 0))
            .collect();
        if !out.contains(&true) {
            return Vec::new();
        }
        /* From below: a row that stays keeps the ones whose merged cells
        reach it. */
        for r in (0..out.len()).rev() {
            let stands_below = |c: usize| {
                table.rows[r].cells[c].props.v_merge == VMergeRole::Restart
                    && table
                        .cell_region(r as u32, c as u32)
                        .is_some_and(|at| (r + 1..=at.bottom as usize).any(|b| !out[b]))
            };
            if out[r] && (0..table.rows[r].cells.len()).any(stands_below) {
                out[r] = false;
            }
        }
        if out.iter().all(|&gone| gone)
            && let Some(last) = out.last_mut()
        {
            *last = false;
        }
        if out.contains(&true) { out } else { Vec::new() }
    }

    /// `table` as it looks: without the rows that take no room
    /// ([`Self::collapsed_rows`]), and which row of `table` each of its rows
    /// is. `None` when every row takes some.
    pub fn shown_table(&self, table: &Table) -> Option<(Table, Vec<u32>)> {
        let gone = self.collapsed_rows(table);
        let shown = |r: &u32| gone.get(*r as usize) != Some(&true);
        let rows: Vec<u32> = (0..table.rows.len() as u32).filter(shown).collect();
        (rows.len() < table.rows.len()).then(|| {
            let mut seen = Table {
                grid: table.grid.clone(),
                props: table.props.clone(),
                dirty: true,
                ..Table::default()
            };
            /* The very rows of `table`: a layout knows them again. */
            for row in rows.iter().filter_map(|&r| table.rows.shared(r as usize)) {
                seen.rows.push_shared(std::sync::Arc::clone(row));
            }
            self.without_the_look_that_hid(table, &rows, &mut seen);
            (seen, rows)
        })
    }

    /// Issue #1039 — what a table style gives the first or the last row goes
    /// with the row it hides: the next one, first (last) in `seen`, would be
    /// hidden by it in its turn. `rows`: which row of `table` each row of
    /// `seen` is.
    fn without_the_look_that_hid(&self, table: &Table, rows: &[u32], seen: &mut Table) {
        let (Some(was), Some(now)) = (self.table_layers(table), self.table_layers(seen)) else {
            return;
        };
        let hides = |format: &TableFormat, row: usize, cells: usize| {
            let hidden = |l: &TableCellLayer| l.run.vanish == Some(true);
            (0..cells).any(|c| format.layer(row, c).is_some_and(hidden))
        };
        let newly = |at: usize| {
            let (Some(row), Some(&source)) = (seen.rows.get(at), rows.get(at)) else {
                return false;
            };
            let cells = row.cells.len();
            hides(&now, at, cells) && !hides(&was, source as usize, cells)
        };
        let mut look = seen.props.effective_look();
        look.first_row &= !newly(0);
        look.last_row &= !newly(rows.len().saturating_sub(1));
        if look != seen.props.effective_look() {
            seen.props.look = Some(look);
        }
    }

    /// Whether row `row` of `table` is one of its [`Self::collapsed_rows`].
    pub fn row_collapses(&self, table: &Table, row: usize) -> bool {
        self.row_is_hidden(table, self.table_layers(table).as_ref(), row, 0)
            && self.collapsed_rows(table).get(row) == Some(&true)
    }

    /// Whether nothing of row `row` of `table` shows; `layers` are its cells'
    /// ([`Self::table_layers`]). The rest of a merged cell holds nothing to
    /// show. A table nested deeper than [`NESTED_ROWS_READ`] counts as shown.
    fn row_is_hidden(
        &self,
        table: &Table,
        layers: Option<&TableFormat>,
        row: usize,
        depth: u32,
    ) -> bool {
        let Some(cells) = table.rows.get(row).map(|r| &r.cells) else {
            return false;
        };
        let mut own = false;
        let all = cells.iter().enumerate().all(|(c, cell)| {
            if cell.props.v_merge == VMergeRole::Continue {
                return true;
            }
            own = true;
            let layer = layers.and_then(|f| f.layer(row, c));
            let here = (*self).in_table_cell(layer);
            let hides = |b: &Block| match b {
                Block::Paragraph(p) => here.paragraph(p),
                Block::Table(t) => {
                    let layers = self.table_layers(t);
                    let gone = |r| self.row_is_hidden(t, layers.as_ref(), r, depth + 1);
                    depth < NESTED_ROWS_READ && !t.rows.is_empty() && (0..t.rows.len()).all(gone)
                }
            };
            !cell.blocks.is_empty() && cell.blocks.iter().all(hides)
        });
        all && own
    }

    /// Whether the cell path `path` leads into a row that takes no room
    /// ([`Self::collapsed_rows`]), of any of the tables around it.
    fn in_collapsed_row(&self, doc: &DocumentTree, path: &BlockPath) -> bool {
        path.steps.iter().enumerate().any(|(i, step)| {
            let PathStep::Cell { row, .. } = step else {
                return false;
            };
            let table = BlockPath {
                steps: path.steps[..i].to_vec(),
            };
            doc.table_at_path(&table)
                .is_some_and(|t| self.row_collapses(t, *row as usize))
        })
    }

    /// These rules for a paragraph of a table cell whose table style gives
    /// its text `layer` (`StyleCascade::in_table_cell`).
    pub fn in_table_cell(mut self, layer: Option<&'a TableCellLayer>) -> Self {
        self.cascade = self.cascade.in_table_cell(layer);
        self
    }

    /// Whether a table style of the document hides text: a cell's
    /// paragraphs then need its layer ([`Self::in_table_cell`]).
    pub fn reads_tables(&self) -> bool {
        self.tables_hide
    }

    /// The layers of `table`'s cells when a table style of the document
    /// hides text ([`Self::in_table_cell`] needs them); `None` otherwise.
    pub fn table_layers(&self, table: &Table) -> Option<TableFormat> {
        self.tables_hide
            .then(|| resolve_table_layers(table, self.table_styles))
    }

    /// These rules for the paragraph at `path` of `doc` — the tree they
    /// were built from — handed to `f`: a table cell's paragraph reads its
    /// table style's layer too.
    pub(crate) fn at<R>(
        &self,
        doc: &DocumentTree,
        path: &BlockPath,
        f: impl FnOnce(&HiddenText<'_>) -> R,
    ) -> R {
        if !self.tables_hide {
            return f(self);
        }
        let layer = doc.table_layer_at(path);
        f(&(*self).in_table_cell(layer.as_ref()))
    }

    /// Issue #766 — [`Self::at`] for who hands on what the text shows
    /// ([`Self::displayed`]).
    pub fn reading_at<R>(
        &self,
        doc: &DocumentTree,
        path: &BlockPath,
        f: impl FnOnce(&HiddenText<'_>) -> R,
    ) -> R {
        if !(self.tables_hide || self.tables_name_fonts) {
            return f(self);
        }
        let layer = doc.table_layer_at(path);
        f(&(*self).in_table_cell(layer.as_ref()))
    }

    /// Issue #766 — [`Self::table_layers`] for who hands on what the text
    /// shows ([`Self::displayed`]).
    pub(crate) fn reading_layers(&self, table: &Table) -> Option<TableFormat> {
        (self.tables_hide || self.tables_name_fonts)
            .then(|| resolve_table_layers(table, self.table_styles))
    }

    /// [`Self::visible`] for the paragraph `p` at `path` of `doc`.
    pub fn visible_at<'p>(
        &self,
        doc: &DocumentTree,
        path: &BlockPath,
        p: &'p Paragraph,
    ) -> VisibleText<'p> {
        self.at(doc, path, |h| h.visible(p))
    }

    /// [`Self::paragraph`] for the paragraph `p` at `path` of `doc`.
    pub fn paragraph_at(&self, doc: &DocumentTree, path: &BlockPath, p: &Paragraph) -> bool {
        self.at(doc, path, |h| h.paragraph(p))
    }

    /// Whether the paragraph `p` at `path` of `doc` takes a line of the
    /// page: something of it shows, or it is the one empty line that a
    /// container nothing of which shows keeps ([`Self::collapsed`]), outside
    /// the rows that take no room (issue #915). The caret rests only in such
    /// paragraphs.
    pub fn takes_a_line(&self, doc: &DocumentTree, path: &BlockPath, p: &Paragraph) -> bool {
        if !self.paragraph_at(doc, path, p) {
            return true;
        }
        if self.in_collapsed_row(doc, path) {
            return false;
        }
        let gone = |h: &HiddenText<'_>, b: &Block| b.as_paragraph().is_some_and(|p| h.paragraph(p));
        self.at(doc, path, |h| match path.steps.as_slice() {
            [PathStep::Block(at)] => {
                /* The container is the paragraph's section. */
                let ends = |b: &Block| b.as_paragraph().is_some_and(|p| p.section_end.is_some());
                let at = *at as usize;
                (p.section_end.is_some() || at + 1 >= doc.blocks.len())
                    && (0..at)
                        .rev()
                        .filter_map(|i| doc.blocks.get(i))
                        .take_while(|b| !ends(b))
                        .all(|b| gone(h, b))
            }
            [table @ .., PathStep::Cell { row, col }, PathStep::Block(at)] => {
                let table = BlockPath {
                    steps: table.to_vec(),
                };
                doc.table_at_path(&table)
                    .and_then(|t| t.rows.get(*row as usize)?.cells.get(*col as usize))
                    .is_some_and(|c| {
                        *at as usize + 1 >= c.blocks.len() && c.blocks.iter().all(|b| gone(h, b))
                    })
            }
            _ => false,
        })
    }

    /// The formatting of text typed at byte `at` of `p`, where hidden text
    /// does not show ([`Paragraph::typing_style_at`] of what a reader sees
    /// there: the visible character before `at`, at the visible start the
    /// one after it, the paragraph mark's when no text shows) — and the
    /// typed text shows, whatever hides the text around it. At either end
    /// of a link it does not look like one (issue #846, `styles`: the
    /// document's character styles, [`Paragraph::typing_style_beside_links`]).
    pub fn typing_style(&self, p: &Paragraph, at: u32, styles: &CharacterStyles) -> SpanStyle {
        let seen = self.visible(p);
        let style = if seen.is_whole() {
            p.typing_style_beside_links(at, styles)
        } else {
            without_ranges(p, seen.hidden()).typing_style_beside_links(seen.to_visible(at), styles)
        };
        self.unhidden(p, style)
    }

    /// The own formatting `style` of a run of `p`, changed only as far as
    /// it takes for the run to show: its own `vanish` goes; where a style
    /// (its character style too) hides it then, it says that it is not
    /// hidden.
    pub(crate) fn unhidden(&self, p: &Paragraph, style: SpanStyle) -> SpanStyle {
        let base = self.cascade.run(self.run_defaults, p.style_id.as_deref());
        let hides = |own: &SpanStyle| self.hides(&self.cascade.text_style(&base, Some(own)));
        if !hides(&style) {
            return style;
        }
        let bare = SpanStyle {
            vanish: None,
            ..style
        };
        if !hides(&bare) {
            return bare;
        }
        SpanStyle {
            vanish: Some(false),
            ..bare
        }
    }

    /// The formatting of `p`'s mark, changed only as far as it takes for the
    /// mark to show.
    pub(crate) fn shown_mark(&self, p: &Paragraph) -> Option<Box<SpanStyle>> {
        let mark = self.unhidden(p, p.mark_style.as_deref().cloned().unwrap_or_default());
        (mark != SpanStyle::default()).then(|| Box::new(mark))
    }

    /// `true` when no paragraph can hide anything through a style: only a
    /// run that says so itself does.
    fn runs_only(&self) -> bool {
        !self.styles_hide
            && self
                .cascade
                .table_layer()
                .is_none_or(|l| l.run.vanish != Some(true))
    }

    /// The hidden byte ranges of `p`: ascending, disjoint, never adjacent.
    /// Empty — and cheap — for a paragraph that hides nothing.
    pub fn ranges(&self, p: &Paragraph) -> Vec<(u32, u32)> {
        if self.shown || p.text.is_empty() {
            return Vec::new();
        }
        if self.runs_only() && !p.spans.iter().any(|r| r.style.vanish == Some(true)) {
            return Vec::new();
        }
        let base = self.cascade.run(self.run_defaults, p.style_id.as_deref());
        let hides = |own: Option<&SpanStyle>| self.hides(&self.cascade.text_style(&base, own));
        let gap_hides = hides(None);
        let mut out: Vec<(u32, u32)> = Vec::new();
        let mut push = |lo: u32, hi: u32| {
            if lo >= hi {
                return;
            }
            match out.last_mut() {
                Some(last) if last.1 >= lo => last.1 = last.1.max(hi),
                _ => out.push((lo, hi)),
            }
        };
        let mut at = 0u32;
        for run in &p.spans {
            let (lo, hi) = (p.snap_offset(run.start).max(at), p.snap_offset(run.end));
            if gap_hides {
                push(at, lo);
            }
            if hides(Some(&run.style)) {
                push(lo, hi);
            }
            at = at.max(hi);
        }
        if gap_hides {
            push(at, p.text.len() as u32);
        }
        out
    }

    /// `p`'s text as a reader sees it.
    pub fn visible<'p>(&self, p: &'p Paragraph) -> VisibleText<'p> {
        VisibleText::new(&p.text, self.ranges(p))
    }

    /// Whether `p`'s paragraph MARK is hidden.
    pub fn mark(&self, p: &Paragraph) -> bool {
        if self.shown
            || (self.runs_only()
                && p.mark_style
                    .as_deref()
                    .is_none_or(|m| m.vanish != Some(true)))
        {
            return false;
        }
        let base = self.cascade.run(self.run_defaults, p.style_id.as_deref());
        self.hides(&self.cascade.text_style(&base, p.mark_style.as_deref()))
    }

    /// Issue #916 — the number (or bullet) a reader sees in front of `p`: its
    /// resolved marker, unless its look hides it
    /// ([`StyleCascade::marker_style`]: a hidden paragraph mark, or a hidden
    /// level; the item counts all the same). Whoever shows a number or hands
    /// one on asks this, never `resolved_marker`. An empty one is an answer
    /// too: a level that shows no number still sets its text off.
    ///
    /// Issue #1226 — in front of an item of a checklist stands its box, with
    /// the tick in it or without.
    pub fn marker<'p>(&self, p: &'p Paragraph) -> Option<&'p str> {
        let marker = p.resolved_marker.as_deref()?;
        (!self.hides_marker(p)).then(|| match self.ticked(p) {
            Some(ticked) => crate::check_items::box_of(ticked),
            None => marker,
        })
    }

    /// The level of the document's lists `p` is an item of.
    pub(crate) fn list_level(&self, p: &Paragraph) -> Option<&LvlDef> {
        self.lists?.level_of(p)
    }

    /// How the text of `p` looks.
    pub(crate) fn look_in(&self, p: &Paragraph) -> Look<'_> {
        Look::new(self.cascade, self.run_defaults, p.style_id.as_deref())
    }

    pub(crate) fn hides_marker(&self, p: &Paragraph) -> bool {
        let mark = p.mark_style.as_deref();
        let mark_hides = mark.is_some_and(|m| m.vanish == Some(true));
        if self.shown || (self.runs_only() && !self.lists_hide && !mark_hides) {
            return false;
        }
        let base = self.cascade.run(self.run_defaults, p.style_id.as_deref());
        self.hides(&self.cascade.marker_style(&base, p, self.list_level(p)))
    }

    /// Whether nothing of `p` shows: its mark is hidden and so is all of
    /// its text (an empty paragraph has none). Such a paragraph takes no
    /// line and no spacing.
    pub fn paragraph(&self, p: &Paragraph) -> bool {
        self.mark(p)
            && match self.ranges(p).as_slice() {
                [] => p.text.is_empty(),
                [(0, end)] => *end as usize == p.text.len(),
                _ => false,
            }
    }

    /// Whether anything in `blocks` may be hidden: a style that hides text
    /// may apply to any of them.
    fn any_in<'b>(&self, blocks: impl IntoIterator<Item = &'b Block>) -> bool {
        self.styles_hide
            || self.tables_hide
            || self.lists_hide
            || blocks.into_iter().any(block_hides)
    }

    /// [`Self::any_in`] for every story of `doc`, the tree these rules were
    /// built from: `false` is the fast answer of every ordinary document.
    fn any_in_document(&self, doc: &DocumentTree) -> bool {
        self.any_in(&doc.blocks)
            || self.any_in(doc.headers.values().chain(doc.footers.values()).flatten())
            || doc
                .footnote_stories
                .values()
                .chain(doc.endnote_stories.values())
                .any(|s| self.any_in(&s.body))
    }

    /// The part of the paragraph `p` that `target` covers, as a reader sees
    /// it — for a copy. `None`: nothing in `p` is hidden, take it as it is;
    /// `Some(None)`: nothing of `p` shows.
    pub(crate) fn clip(
        &self,
        doc: &DocumentTree,
        target: &RangeTarget,
        p: &Paragraph,
    ) -> Option<Option<Paragraph>> {
        self.at(doc, &target.path, |h| {
            let ranges = h.ranges(p);
            let in_a_box = p
                .inline_objects
                .iter()
                .flat_map(InlineObject::stories)
                .any(|s| h.any_in(&s.body));
            if ranges.is_empty() && !h.mark(p) && !in_a_box {
                return None;
            }
            if h.paragraph(p) {
                return Some(None);
            }
            let (lo, hi) = (p.snap_offset(target.lo), p.snap_offset(target.hi));
            let mut clip = without_ranges(p, &ranges);
            let shown = VisibleText::new(&p.text, ranges);
            let (lo, hi) = (shown.to_visible(lo), shown.to_visible(hi));
            let controls = crate::control_copy::of_the_line(&clip, (lo, hi));
            if (hi as usize) < clip.text.len() {
                clip = clip.split_at(hi).0;
            }
            if lo > 0 {
                clip = clip.split_at(lo).1;
            }
            clip.source_markup = controls;
            Some(Some(h.strip_boxes(clip, 0)))
        })
    }

    /// `blocks` — one container's — without what they hide (see
    /// [`DocumentTree::without_hidden_text`]).
    fn strip_blocks(&self, blocks: &[Block], depth: u32) -> Vec<Block> {
        let collapsed = self.collapsed(blocks);
        let gone = |i: usize, b: &Block| {
            collapsed.get(i) == Some(&true)
                && b.as_paragraph().is_none_or(|p| p.section_end.is_none())
        };
        blocks
            .iter()
            .enumerate()
            .filter(|&(i, b)| !gone(i, b))
            .map(|(_, b)| match b {
                Block::Paragraph(p) => Block::Paragraph(self.strip_paragraph(p, depth)),
                Block::Table(t) => Block::Table(self.strip_table(t, depth)),
            })
            .collect()
    }

    fn strip_paragraph(&self, p: &Paragraph, depth: u32) -> Paragraph {
        let mut out = without_ranges(p, &self.ranges(p));
        if self.paragraph(p) || self.hides_marker(p) {
            out.resolved_marker = None;
        }
        self.strip_boxes(out, depth)
    }

    /// `p` with the stories of its text boxes stripped. A box that hid
    /// something is written from the model from now on: its verbatim
    /// source — and its host paragraph's — still holds the hidden words.
    fn strip_boxes(&self, mut p: Paragraph, depth: u32) -> Paragraph {
        /* The model nests at most `MAX_TEXT_BOX_NESTING` text boxes. */
        if depth >= crate::MAX_TEXT_BOX_NESTING {
            return p;
        }
        for io in &mut p.inline_objects {
            if !io.stories().any(|s| self.any_in(&s.body)) {
                continue;
            }
            for story in io.stories_mut() {
                story.body = self.strip_blocks(&story.body, depth + 1);
                story.dirty = true;
            }
            /* The texts of a drawing (#856) are only read: a save writes the
            drawing's bytes, whatever this view of them says. */
            if matches!(io.kind, InlineKind::TextBox { .. }) {
                p.dirty = true;
                p.source_xml = None;
            }
        }
        p
    }

    fn strip_table(&self, t: &Table, depth: u32) -> Table {
        let mut out = match self.shown_table(t) {
            Some((shown, _)) => shown,
            None => t.clone(),
        };
        let layers = self.table_layers(&out);
        for (r, row) in out.rows.iter_mut().enumerate() {
            for (c, cell) in row.cells.iter_mut().enumerate() {
                let layer = layers.as_ref().and_then(|f| f.layer(r, c));
                cell.blocks = (*self)
                    .in_table_cell(layer)
                    .strip_blocks(&cell.blocks, depth);
            }
        }
        out
    }
}

/// `p` without the byte `ranges` (ascending, disjoint).
fn without_ranges(p: &Paragraph, ranges: &[(u32, u32)]) -> Paragraph {
    let mut out = p.clone();
    for &(lo, hi) in ranges.iter().rev() {
        out = out.delete_text(lo, hi);
    }
    out
}

/// Whether a run or a paragraph mark somewhere in `b` says it is hidden, or a
/// small text over a word may (issue #1505: its bytes name the property).
fn block_hides(b: &Block) -> bool {
    let named = |guide: &[u8]| guide.windows(6).any(|w| w == b"vanish");
    match b {
        Block::Paragraph(p) => {
            p.spans.iter().any(|r| r.style.vanish == Some(true))
                || p.guided_words().iter().any(|(_, guide)| named(guide))
                || p.mark_style
                    .as_deref()
                    .is_some_and(|m| m.vanish == Some(true))
                || p.inline_objects
                    .iter()
                    .flat_map(InlineObject::stories)
                    .any(|s| s.body.iter().any(block_hides))
        }
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|c| c.blocks.iter().any(block_hides)),
    }
}

#[cfg(test)]
#[path = "hidden_text_tests.rs"]
mod tests;
