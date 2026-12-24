//! Issue #185 — which tables stand beside the text (`<w:tblpPr>`), and where.
//!
//! Such a table belongs to the paragraph behind it: the body's loop lays it
//! out where it comes and keeps it ([`SideTables`]) until that paragraph does.
//! The paginator puts it on that one's page (`layout::table_beside`), where it
//! is a block like any other.
//!
//! In the flow, as if the file said nothing of a place, stay:
//! * a table higher than the text of a page: its rows go from page to page
//!   (Word lets one beside the text do that too: #1351);
//! * one with notes in its cells: they are reserved with the lines of the flow;
//! * one no paragraph of its section comes behind (an ordinary table is in
//!   between), or one that parts two paragraphs of one border box;
//! * one that finds no place to rest at
//!   ([`layout::WrapCutout::TABLES_IN_FLOW`]).
//!
//! `w:jc` and `w:tblInd` do not move it: its place says where it stands.
//! Counted from the left on right-to-left tables too (not measured in Word).

use super::*;
use engine::{HRelativeFrom, TableAnchor, TableOffset, VRelativeFrom};
use layout::{FloatOffsetPx, SideTable, TablePlace, WrapCutout};

/// So many blocks behind a table are looked at for its paragraph.
const FAR: usize = 64;

/// The tables that wait for their paragraph.
#[derive(Default)]
pub(crate) struct SideTables(Vec<SideTable>);

/// Where in the document a table stands.
pub(crate) struct Around<'a, I> {
    /// The last block in front of it that is on a page.
    pub above: Option<&'a engine::Block>,
    /// The shown ones behind it in its section.
    pub behind: I,
}

/// Whether the file puts the block beside the text.
pub(crate) fn is_beside(block: &engine::Block) -> bool {
    matches!(block, engine::Block::Table(t) if t.props.position.is_some())
}

impl SideTables {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Take `laid`, the box of `table`, if it can leave the flow; else it
    /// comes back.
    pub(crate) fn take_in<'a>(
        &mut self,
        table: &engine::Table,
        laid: TableBox,
        around: Around<'a, impl Iterator<Item = &'a engine::Block>>,
        pag: &Paginator<'_>,
        (scale, sctx): (f32, &StyleContext),
    ) -> Option<TableBox> {
        let Some(position) = table.props.position else {
            return Some(laid);
        };
        let anchor = around.behind.take(FAR).find(|b| !is_beside(b));
        let stays = anchor.is_none_or(|b| b.as_paragraph().is_none())
            || !pag.holds_whole(laid.size.height)
            || laid.rows.iter().any(|row| row.cells.facts().notes)
            || paragraph_decor::may_share_border_box(around.above, anchor);
        if stays {
            return Some(laid);
        }
        let place = place_of(table, position, scale, sctx);
        self.0.push(SideTable { table: laid, place });
        None
    }

    /// The paragraph `id` comes next: they stand beside the text of its page,
    /// or, when the last pass found them no place (`cuts`), in the flow.
    pub(crate) fn hand_out(&mut self, pag: &mut Paginator<'_>, id: u32, cuts: &[WrapCutout]) {
        if cuts.contains(&WrapCutout::TABLES_IN_FLOW) {
            self.flow(pag);
        } else {
            pag.stand_beside(id, std::mem::take(&mut self.0));
        }
    }

    /// Put them into the flow, where they stand in the document.
    pub(crate) fn flow(&mut self, pag: &mut Paginator<'_>) {
        for side in std::mem::take(&mut self.0) {
            pag.push_block(LayoutBlock::Table(side.table), 0.0, 0.0);
        }
    }
}

/// `position` in units of the page.
fn place_of(
    table: &engine::Table,
    position: engine::TablePosition,
    scale: f32,
    sctx: &StyleContext,
) -> TablePlace {
    let px = |twips: i32| twips_to_layout_px(twips, scale);
    let offset = |o: TableOffset| match o {
        TableOffset::Twips(twips) => FloatOffsetPx::Px(px(twips)),
        TableOffset::Align(align) => FloatOffsetPx::Align(align),
    };
    let from_text = position.from_text;
    let [start, end] = StyledTable::new(table, sctx, 0, scale).rooms.outside(None);
    TablePlace {
        spec: layout::FloatSpec {
            h_frame: match position.h_anchor {
                TableAnchor::Text => HRelativeFrom::Column,
                TableAnchor::Margin => HRelativeFrom::Margin,
                TableAnchor::Page => HRelativeFrom::Page,
            },
            h_offset: offset(position.h),
            v_frame: match position.v_anchor {
                TableAnchor::Text => VRelativeFrom::Paragraph,
                TableAnchor::Margin => VRelativeFrom::Margin,
                TableAnchor::Page => VRelativeFrom::Page,
            },
            v_offset: offset(position.v),
            simple_pos: None,
            z_order: 0,
            behind_doc: false,
            hidden: false,
        },
        wrap: layout::FloatWrap {
            kind: engine::WrapKind::Square,
            side: layout::WrapSide::Both,
            dist_top: px(from_text.top as i32),
            dist_bottom: px(from_text.bottom as i32),
            dist_left: px(from_text.left as i32),
            dist_right: px(from_text.right as i32),
            polygon: None,
        },
        reach: match table.props.is_bidi_visual(sctx.table_styles) {
            true => [end, start],
            false => [start, end],
        },
        apart: position.apart,
    }
}
