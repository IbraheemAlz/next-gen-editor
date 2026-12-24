//! Issue #660 — the records of a table, a row and a cell set another way:
//! made, settled, decided, left behind by a copy.

use super::*;
use crate::{
    Alignment, CellWidth, LogicalPos, RevisionKind, RowHeight, TablePropsEdit, VMergeRole,
};

const ANN: ReviewStamp<'static> = ReviewStamp {
    author: "Ann",
    date: "2026-12-24T09:00:00Z",
};
const RED: [u8; 4] = [0xC0, 0, 0, 0xFF];
const BLUE: [u8; 4] = [0x15, 0x60, 0x82, 0xFF];

fn at() -> BlockPath {
    BlockPath::top(0)
}

fn doc() -> DocumentTree {
    DocumentTree::from_text("after").insert_table(at(), 3, 3)
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&at()).unwrap()
}

/// `doc` after `edit` of its table, as a command does it.
fn set(
    doc: &DocumentTree,
    review: Option<ReviewStamp<'_>>,
    edit: impl Fn(&mut Table),
) -> DocumentTree {
    let mut next = doc.clone();
    let mut t = table(doc).clone();
    edit(&mut t);
    replace_block_in_top(&mut next.blocks, &at(), Block::Table(t)).unwrap();
    next.settle_table_changes(doc, &at(), review).unwrap()
}

fn fill(row: usize, col: usize, color: Option<[u8; 4]>) -> impl Fn(&mut Table) {
    move |t| t.rows[row].cells[col].props.shading = color
}

fn slots(doc: &DocumentTree) -> Vec<RevisionSlot> {
    let entries = doc.revision_entries();
    assert!(entries.iter().all(|e| e.at.path == at()));
    let kinds = entries.iter().map(|e| e.revision.kind);
    assert!(kinds.clone().all(|k| k == RevisionKind::FormatChange));
    entries.iter().map(|e| e.at.slot).collect()
}

#[test]
fn each_thing_set_another_way_records_what_it_was_at_first() {
    let first = doc();
    let one = set(&first, Some(ANN), |t| {
        t.props.alignment = Some(Alignment::Center);
        t.grid[0] += 100;
        t.rows[1].props.height = Some(RowHeight::Exact { twips: 400 });
        t.rows[2].cells[0].props.shading = Some(RED);
    });
    let want = [
        RevisionSlot::Table,
        RevisionSlot::RowProps { row: 1 },
        RevisionSlot::CellProps { row: 2, col: 0 },
    ];
    assert_eq!(slots(&one), want);
    let ids: std::collections::BTreeSet<u32> =
        one.revision_entries().iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), 3, "each with an id of its own");
    assert_eq!(one.changes().len(), 1, "one change of one table");
    let change = table(&one).props.change().unwrap();
    assert_eq!(change.revision.author, "Ann");
    assert_eq!(change.before, table(&first).props);
    assert_eq!(change.grid, table(&first).grid);
    /* Changed again, by somebody else: the record stays the first one. */
    let bob = ReviewStamp {
        author: "Bob",
        ..ANN
    };
    let two = set(&one, Some(bob), |t| {
        fill(2, 0, Some(BLUE))(t);
        t.grid[0] += 100;
    });
    assert_eq!(slots(&two), want);
    let cell = &table(&two).rows[2].cells[0].props;
    assert_eq!(cell.change().unwrap().revision.author, "Ann");
    assert_eq!(cell.change().unwrap().before.shading, None);
    /* As at first again, with or without review mode: no record. */
    let back = set(&two, None, |t| {
        fill(2, 0, None)(t);
        t.grid[0] -= 200;
        t.props.alignment = None;
        t.rows[1].props.height = None;
    });
    assert!(!back.has_revisions());
    assert_eq!(table(&back).props, table(&first).props);
    /* What nobody records is not recorded. */
    assert!(!set(&first, None, fill(0, 0, Some(RED))).has_revisions());
}

#[test]
fn a_decision_reaches_the_record_it_names_and_no_other() {
    let first = doc();
    let one = set(&first, Some(ANN), |t| {
        fill(0, 0, Some(RED))(t);
        fill(0, 1, Some(BLUE))(t);
        t.rows[0].props.header = true;
    });
    let id_of = |slot| {
        let entries = one.revision_entries();
        let found = entries.iter().find(|e| e.at.slot == slot);
        RevisionPick::Only(vec![found.unwrap().at.clone()].into_iter().collect())
    };
    let cell = id_of(RevisionSlot::CellProps { row: 0, col: 1 });
    let shades = |d: &DocumentTree| {
        let cells = &table(d).rows[0].cells;
        [cells[0].props.shading, cells[1].props.shading]
    };
    let kept = one.resolve_revisions(true, &cell);
    assert_eq!(shades(&kept), [Some(RED), Some(BLUE)]);
    assert_eq!(slots(&kept).len(), 2);
    let gone = one.resolve_revisions(false, &cell);
    assert_eq!(shades(&gone), [Some(RED), None]);
    assert_eq!(slots(&gone).len(), 2);
    assert!(table(&gone).dirty, "the table is written anew");
    let row = id_of(RevisionSlot::RowProps { row: 0 });
    let gone = one.resolve_revisions(false, &row);
    assert!(!table(&gone).rows[0].props.header);
    assert_eq!(shades(&gone), [Some(RED), Some(BLUE)]);
    let none = one.resolve_all_revisions(false);
    assert_eq!(shades(&none), [None, None]);
    assert_eq!(table(&none).rows[0].props, table(&first).rows[0].props);
    let all = one.resolve_all_revisions(true);
    assert!(!all.has_revisions() && table(&all).rows[0].props.header);
}

/// A row's own insertion is no property of it: a rejection of how the row is
/// set leaves it, and so does it leave a vertical merge.
#[test]
fn a_rejection_leaves_what_the_record_does_not_say() {
    let one = set(&doc(), Some(ANN), |t| {
        t.rows[1].props.header = true;
        fill(1, 1, Some(RED))(t);
    });
    let mut later = one.clone();
    let mut t = table(&one).clone();
    let inserted = crate::tracked::mark_change(RevisionKind::Insert, "Bob", "");
    t.rows[1].props.revisions = vec![inserted.clone()];
    t.rows[0].cells[1].props.v_merge = VMergeRole::Restart;
    t.rows[1].cells[1].props.v_merge = VMergeRole::Continue;
    replace_block_in_top(&mut later.blocks, &at(), Block::Table(t)).unwrap();
    let mut picked = later.clone();
    let pick = |doc: &DocumentTree| {
        let entries = doc.revision_entries();
        let formatted = entries
            .iter()
            .filter(|e| e.revision.kind == RevisionKind::FormatChange);
        RevisionPick::Only(formatted.map(|e| e.at.clone()).collect())
    };
    let pick = pick(&later);
    picked.resolve_table_changes(false, &pick);
    let row = &table(&picked).rows[1];
    assert!(!row.props.header && row.props.revisions == [inserted]);
    let cell = &row.cells[1].props;
    assert_eq!((cell.shading, cell.v_merge), (None, VMergeRole::Continue));
}

/// Columns that came since stay when an older width of the table comes back.
#[test]
fn a_rejection_never_breaks_the_grid() {
    let one = set(&doc(), Some(ANN), |t| {
        for row in t.rows.iter_mut() {
            row.cells[0].props.width = Some(CellWidth::Dxa(500));
        }
        t.grid[0] = 500;
    });
    let wider = one.insert_column(at(), 1);
    let back = wider.resolve_all_revisions(false);
    assert_eq!(back.table_shape_defects(), 0);
    assert_eq!(
        table(&back).grid,
        table(&wider).grid,
        "four columns, no three"
    );
    assert!(!back.has_revisions());
    let narrow = one.resolve_all_revisions(false);
    assert_eq!(table(&narrow).grid, table(&doc()).grid);
}

/// A table of fixed widths whose cells say otherwise is put on them by the
/// commands (`Table::fixed_columns`): that alone is no change of its columns.
#[test]
fn a_grid_the_command_did_not_mean_stays() {
    let first = set(&doc(), None, |t| {
        t.props.layout = TableLayout::Fixed;
        for row in t.rows.iter_mut() {
            row.cells[0].props.width = Some(CellWidth::Dxa(900));
        }
    });
    let edit = TablePropsEdit {
        alignment: Some(Alignment::Center),
        ..TablePropsEdit::default()
    };
    let next = first.try_edit_table_props(&at(), &edit).unwrap();
    let next = next.settle_table_changes(&first, &at(), Some(ANN)).unwrap();
    assert_eq!(table(&next).grid, table(&first).grid);
    let change = table(&next).props.change().unwrap();
    assert!(change.grid.is_empty(), "{change:?}");
    assert_eq!(slots(&next), [RevisionSlot::Table]);
}

/// A copy and a new row are nobody's change of how the table is set.
#[test]
fn a_copy_and_a_new_row_leave_the_record_behind() {
    let one = set(&doc(), Some(ANN), |t| {
        t.props.alignment = Some(Alignment::Center);
        t.rows[0].props.header = true;
        fill(0, 0, Some(RED))(t);
        t.rows[0].cells[0].props.v_merge = VMergeRole::Restart;
        fill(1, 0, Some(RED))(t);
        t.rows[1].cells[0].props.v_merge = VMergeRole::Continue;
    });
    let end = LogicalPos::new(BlockPath::top(1), 5);
    let start = LogicalPos::new(
        BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
            ],
        },
        0,
    );
    let copied = one.slice_blocks(start, end);
    let Some(Block::Table(copy)) = copied.first() else {
        panic!("a table: {copied:?}")
    };
    assert!(!copy.has_props_change());
    assert_eq!(
        copy.rows[0].cells[0].props.shading,
        Some(RED),
        "as it is now"
    );
    let more = one.insert_row(at(), 1);
    let t = table(&more);
    assert_eq!(t.rows[1].cells[0].props.v_merge, VMergeRole::Continue);
    assert!(!t.rows[1].has_props_change(), "the new row");
    assert!(t.rows[0].has_props_change() && t.rows[2].has_props_change());
}

#[test]
fn a_child_is_found_at_its_own_level_only() {
    let xml = b"<w:tcPr>\n <w:x><w:shd w:val=\"a>b\"/></w:x><w:shd w:val=\"c\"/> </w:tcPr>";
    assert_eq!(child(xml, "w:shd"), Some(&b"<w:shd w:val=\"c\"/>"[..]));
    assert_eq!(child(b"<w:tcPr/>", "w:shd"), None);
    assert_eq!(child(b"<w:tcPr><w:shd", "w:shd"), None, "cut off");
    let mut cut = xml.to_vec();
    cut_child(&mut cut, "w:x");
    assert_eq!(&cut[..], b"<w:tcPr>\n <w:shd w:val=\"c\"/> </w:tcPr>");
    assert!(!is_empty_element(&cut));
    cut_child(&mut cut, "w:shd");
    assert!(is_empty_element(&cut) && is_empty_element(b"<w:tcPr/>"));
}
