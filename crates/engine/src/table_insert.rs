//! Inserting a table where the caret is, and getting text above a table
//! that starts its container — Word's rules (oracle epic #733).
//!
//! - [`DocumentTree::insert_table_at_caret`] (issue #600) — Insert Table
//!   at the caret: a caret inside a paragraph's text splits it and the
//!   table goes between the halves; at the start of a paragraph the table
//!   goes above it; at its end (an empty paragraph included) below it. The
//!   new table takes its insertion point's formatting ([`TableSeed`]).
//! - [`TableSeed`] (issues #771 / #779) — what a new table's paragraphs
//!   take from the insertion point: the character formatting typing there
//!   would use (on every cell's paragraph mark, so the cells type in it),
//!   and the direction: a table inserted from a right-to-left paragraph is
//!   a right-to-left table (`<w:bidiVisual/>`, `<w:bidi/>` cell
//!   paragraphs). A cell minted into an existing table (a new row, column
//!   or split cell) takes the same from the end of its neighbour cell
//!   ([`TableSeed::like_cell_end`]).
//! - [`DocumentTree::paragraph_above_leading_table`] (issue #759) — Enter
//!   at the very start of the first cell of a table with no paragraph in
//!   front of it in its container (the document start, a header / footer,
//!   a cell, or right after another table) inserts an empty paragraph
//!   ABOVE the table instead of splitting the cell: Word's only keyboard
//!   way to get text in front of such a table.

use crate::{
    Block, BlockList, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, RevisionKind,
    SpanStyle, TableCell, TableError, TextDirection, block_path_in, check_table_dims,
    mutate_cell_blocks_in_top,
};

/// What a table the editor inserts takes from its insertion point
/// (issues #771 / #779). The default — no mark, left-to-right — is a
/// table built from the document's cascade alone
/// ([`DocumentTree::insert_table`] at an explicit block position).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableSeed {
    /// The character formatting typing at the insertion point would use
    /// ([`DocumentTree::typing_style_at`], modeled fields only): the mark of
    /// every new paragraph, so text typed into an empty cell takes it
    /// (issue #293). `None` for unformatted text.
    pub mark: Option<Box<SpanStyle>>,
    /// The insertion paragraph lays out right-to-left: the table is
    /// `<w:bidiVisual/>` (first cell on the right, Tab moving leftwards)
    /// and its paragraphs carry `<w:bidi/>`.
    pub rtl: bool,
}

impl TableSeed {
    /// The seed of an insertion at byte `offset` of `para`, whose resolved
    /// base direction is right-to-left when `rtl` (the caller resolves it
    /// exactly as the layout does: the paragraph's own `<w:bidi>`, else its
    /// style cascade's — a table cell's style layer included — else the
    /// document default). `doc` is the document `para` is in.
    pub(crate) fn at(doc: &DocumentTree, para: &Paragraph, offset: u32, rtl: bool) -> Self {
        let typed = para.typing_style_beside_links(offset, &doc.char_styles);
        let style = SpanStyle {
            grab_bag: None,
            /* Issue #857 — beside hidden text too, a new cell shows. */
            vanish: typed.vanish.filter(|hidden| !hidden),
            ..typed
        };
        Self {
            mark: (style != SpanStyle::default()).then(|| Box::new(style)),
            rtl,
        }
    }

    /// Issue #771 — the seed of a cell minted beside `donor` in an
    /// existing table (a Tab-added row, Insert Row / Column, a split): the
    /// insertion formatting at the end of the donor's last paragraph (the
    /// end-of-cell mark Word copies into the new cell) and its DIRECT
    /// `<w:bidi/>` (a direction its style gives it the new cell's cascade
    /// gives it too — nothing direct is minted for it, #560).
    pub(crate) fn like_cell_end(doc: &DocumentTree, donor: &TableCell) -> Self {
        donor
            .blocks
            .iter()
            .rev()
            .find_map(Block::as_paragraph)
            .map_or_else(Self::default, |p| {
                Self::at(
                    doc,
                    p,
                    p.text.len() as u32,
                    p.direct_overrides.direction == Some(TextDirection::Rtl),
                )
            })
    }

    /// Format `para`, a paragraph the inserted table mints (a cell's, the
    /// escape paragraph after the table): the seed's mark, and `<w:bidi/>`
    /// for a right-to-left seed. A default seed changes nothing.
    pub(crate) fn format(&self, para: &mut Paragraph) {
        if self.mark.is_some() {
            para.mark_style = self.mark.clone();
        }
        if self.rtl {
            para.props.direction = Some(TextDirection::Rtl);
            para.direct_overrides.direction = Some(TextDirection::Rtl);
        }
    }
}

impl DocumentTree {
    /// Issue #600 — insert an empty `rows × cols` table at the caret
    /// `caret` (a paragraph position in the body, a story or a table cell
    /// at any depth), Word's placement:
    ///
    /// - inside the paragraph's text: the paragraph is split there and the
    ///   table goes between the two halves;
    /// - at the start of a paragraph that has text: above it;
    /// - at the end of a paragraph (an empty paragraph included — Google
    ///   Docs, like us, keeps an empty paragraph above the table; Word
    ///   replaces it): below it. A paragraph whose mark ends a section is
    ///   split at its end instead (or, empty, gets the table above it), so
    ///   the table stays in the caret's section.
    ///
    /// Issue #1045 — in a content control that can hold a table, the table
    /// stays in it, at its first and last paragraph too.
    ///
    /// The table takes the insertion point's formatting
    /// ([`TableSeed::at`]; `rtl` = the caret paragraph's resolved base
    /// direction). With `review` (author, date) the split is a tracked
    /// paragraph-mark insertion and the table's rows are recorded as
    /// inserted ([`Self::tracked_insert_table`]). Returns the new tree and
    /// the caret's new home: the start of the table's first cell. A caret
    /// that addresses no paragraph, or dimensions past the caps, are
    /// refused.
    pub fn insert_table_at_caret(
        &self,
        caret: &LogicalPos,
        rows: u32,
        cols: u32,
        rtl: bool,
        review: Option<(&str, &str)>,
    ) -> Result<(Self, LogicalPos), TableError> {
        check_table_dims(rows, cols)?;
        let refuse = || TableError::NoInsertPosition {
            path: caret.path.clone(),
        };
        let para = self.paragraph_at_path(&caret.path).ok_or_else(refuse)?;
        let Some((PathStep::Block(idx), container)) = caret.path.steps.split_last() else {
            return Err(refuse());
        };
        let idx = *idx;
        let offset = para.snap_offset(caret.offset);
        let len = para.text.len() as u32;
        let ends_section = para.section_end.is_some();
        let seed = TableSeed::at(self, para, offset, rtl);
        let split_here = |doc: &Self| match review {
            Some((author, date)) => doc.tracked_split_paragraph(
                LogicalPos::new(caret.path.clone(), offset),
                author,
                date,
            ),
            None => doc.split_paragraph(LogicalPos::new(caret.path.clone(), offset)),
        };
        /* Above: the start of a paragraph with text, or an empty paragraph
        whose mark ends the section. Below: the end of any other paragraph.
        Otherwise split (mid-text, or the end of a section's last
        paragraph: its mark — the break — goes after the table). */
        /* Issue #857 — by what shows: no empty line for hidden words. */
        let seen = self.hidden_on_screen().visible_at(self, &caret.path, para);
        let above = if seen.text.is_empty() {
            ends_section
        } else {
            seen.at_start(offset)
        };
        let below = seen.past_hidden_tail(offset) >= len && !ends_section;
        let (base, slot) = if above {
            (self.clone(), idx)
        } else if below {
            (self.clone(), idx + 1)
        } else {
            (split_here(self), idx + 1)
        };
        let at = block_path_in(container, slot);
        let mut out = match review {
            Some((author, date)) => {
                base.tracked_insert_table_seeded(at.clone(), rows, cols, author, date, &seed)
            }
            None => base.insert_table_seeded(at.clone(), rows, cols, &seed),
        };
        let mut controls = self.content_controls_at(caret, caret).into_iter();
        let held = controls
            .find(|c| !c.is_run_level())
            .is_some_and(|c| !c.control.placeholder && c.control.holds_blocks());
        if held && (above || below) {
            let (new, old) = (slot as usize, if above { slot + 1 } else { idx } as usize);
            if container.is_empty() {
                crate::envelope::put_in_with(&mut out.blocks, old, new);
            } else {
                let _ = mutate_cell_blocks_in_top(&mut out.blocks, container, |cell| {
                    crate::envelope::put_in_with(cell, old, new);
                });
            }
        }
        let mut steps = at.steps;
        steps.extend([PathStep::Cell { row: 0, col: 0 }, PathStep::Block(0)]);
        Ok((out, LogicalPos::new(BlockPath { steps }, 0)))
    }

    /// Issue #759 — Enter with the caret (collapsed) at `caret`: when it is
    /// the very start of the first cell of a table that has no paragraph in
    /// front of it in its own container (the first block of the body, of a
    /// header / footer story or of a cell, or a table right after another
    /// table), an empty paragraph is inserted ABOVE the table and the caret
    /// moves into it — Word's rule; the cell is not split. The paragraph
    /// takes the document's cascade and, on its mark, the formatting typing
    /// at the cell's start would use. With `review` its mark is recorded
    /// as inserted. `None` everywhere else (the caller splits as usual).
    pub fn paragraph_above_leading_table(
        &self,
        caret: &LogicalPos,
        review: Option<(&str, &str)>,
    ) -> Option<(Self, LogicalPos)> {
        let [
            container @ ..,
            PathStep::Block(t),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ] = caret.path.steps.as_slice()
        else {
            return None;
        };
        let first = self.paragraph_at_path(&caret.path)?;
        if first.snap_offset(caret.offset) != 0 {
            return None;
        }
        self.table_at_path(&block_path_in(container, *t))?;
        let in_front = t
            .checked_sub(1)
            .and_then(|i| self.block_at(&block_path_in(container, i)));
        if matches!(in_front, Some(Block::Paragraph(_))) {
            return None;
        }
        let mut para = self.new_paragraph();
        TableSeed::at(self, first, 0, false).format(&mut para);
        if let Some((author, date)) = review {
            para.mark_revisions = vec![crate::tracked::mark_change(
                RevisionKind::Insert,
                author,
                date,
            )];
        }
        self.with_line_above(container, *t, para)
    }

    /// `para`, an empty one made for it, in front of block `t` of
    /// `container`, and its start.
    pub(crate) fn with_line_above(
        &self,
        container: &[PathStep],
        t: u32,
        para: Paragraph,
    ) -> Option<(Self, LogicalPos)> {
        let minted = para.clone();
        let mut blocks = self.blocks.clone();
        let at = t as usize;
        let inserted = if container.is_empty() {
            blocks.insert_block(at, Block::Paragraph(para));
            true
        } else {
            mutate_cell_blocks_in_top(&mut blocks, container, |cell| {
                cell.insert_block(at, Block::Paragraph(para))
            })
            .is_some()
        };
        if !inserted {
            return None;
        }
        let mut out = self.with_blocks(blocks);
        /* The table and every later block of its container slid down one:
        keep comment anchors on their paragraphs (#152). */
        out.remap_block_splice(container, t, 0, 1);
        let out = out.with_minted_list_markers(Some(&minted));
        Some((out, LogicalPos::new(block_path_in(container, t), 0)))
    }
}
