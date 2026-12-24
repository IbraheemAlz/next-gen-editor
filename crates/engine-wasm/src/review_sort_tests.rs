//! Issue #1095 — a table sorted with review mode on: a row that changes its
//! place is deleted where it stood and inserted where it goes, and the sort
//! goes through the whole life of a record ([`crate::review_record_tests`]).

use crate::review_record_tests::{
    A4, assert_reads_the_same, assert_same_package, check, open, p, parts, save, track,
};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{ErrorKind, HeaderFooterArea, TableSortKey, TableSortKind};
use engine::RevisionKind;
use format_docx::test_fixtures as fixtures;

/// A cell as Word writes it: a paragraph of two runs, one of them bold.
fn cell(n: usize, text: &str) -> String {
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"4508\" w:type=\"dxa\"/></w:tcPr>\
         <w:p w:rsidR=\"00A{n}\"><w:pPr><w:spacing w:after=\"40\"/></w:pPr>\
         <w:r w:rsidRPr=\"00B{n}\"><w:rPr><w:b/></w:rPr><w:t>{text}</w:t></w:r>\
         <w:r><w:t>.</w:t></w:r></w:p></w:tc>"
    )
}

fn row(n: usize, cells: &[&str]) -> String {
    let cells: String = cells.iter().map(|c| cell(n, c)).collect();
    format!("<w:tr w:rsidR=\"00C{n}\"><w:trPr><w:cantSplit/></w:trPr>{cells}</w:tr>")
}

fn table_of(rows: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         <w:tblLook w:val=\"04A0\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"4508\"/>\
         <w:gridCol w:w=\"4508\"/></w:tblGrid>{rows}</w:tbl>"
    )
}

const FRUIT: [[&str; 2]; 5] = [
    ["pear", "3"],
    ["apple", "10"],
    ["fig", "2"],
    ["plum", "7"],
    ["cherry", "1"],
];

fn fruit() -> String {
    let rows = FRUIT.iter().enumerate();
    table_of(&rows.map(|(n, cells)| row(n, cells)).collect::<String>())
}

/// The fruit between two paragraphs.
fn list() -> Vec<u8> {
    let body = format!("{}{}{}", p("Before."), fruit(), p("After."));
    fixtures::settings_docx(&body, A4, "", "")
}

fn at(steps: &[BridgePathStep]) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: steps.to_vec(),
    }
}

fn block(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn sort(table: &[BridgePathStep], column: u32, kind: TableSortKind, descending: bool) -> Command {
    sort_to(4, table, column, kind, descending)
}

/// Rows `0 ..= to` sorted.
fn sort_to(
    to: u32,
    table: &[BridgePathStep],
    column: u32,
    kind: TableSortKind,
    descending: bool,
) -> Command {
    Command::SortTable {
        table_path: at(table),
        from: 0,
        to,
        keys: vec![TableSortKey {
            column,
            kind,
            descending,
        }],
        header: false,
    }
}

fn by_name(table: &[BridgePathStep]) -> Command {
    sort(table, 0, TableSortKind::Text, false)
}

#[track_caller]
fn run(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Each row's first word, and what is recorded of the row.
fn rows(e: &Engine, table: u32) -> Vec<(String, Vec<RevisionKind>)> {
    let t = e.undo.stored().blocks[table as usize].as_table().unwrap();
    let word = |r: &engine::TableRow| {
        let first = r.cells[0].blocks[0].as_paragraph().unwrap();
        first.text.trim_end_matches('.').to_owned()
    };
    t.rows
        .iter()
        .map(|r| (word(r), r.props.revisions.iter().map(|x| x.kind).collect()))
        .collect()
}

/// The source with `content` in its header.
fn with_header(content: &str) -> Vec<u8> {
    let source = parts(&fixtures::page_margins_docx(1440, 1440, 1, 0));
    let xml = &source["word/header1.xml"];
    let from = xml.find("<w:p>").unwrap();
    let xml = format!("{}{content}<w:p/></w:hdr>", &xml[..from]);
    let entries = source.iter().map(|(name, old)| {
        let new = if name == "word/header1.xml" {
            &xml
        } else {
            old
        };
        (name.as_str(), new.as_bytes())
    });
    fixtures::zip_entries(entries.collect())
}

#[test]
fn a_sort_is_recorded_whatever_moves() {
    let (text, number) = (TableSortKind::Text, TableSortKind::Number);
    for (column, kind) in [(0, text), (1, number), (1, text)] {
        for descending in [false, true] {
            let cmd = sort(&[block(1)], column, kind, descending);
            check(&list(), &|e| run(e, cmd.clone()));
        }
    }
    let Command::SortTable {
        table_path,
        from,
        to,
        keys,
        ..
    } = by_name(&[block(1)])
    else {
        unreachable!()
    };
    let cmd = Command::SortTable {
        table_path,
        from,
        to,
        keys,
        header: true,
    };
    check(&list(), &|e| run(e, cmd.clone()));
}

#[test]
fn a_sort_is_recorded_in_a_nested_table_and_in_a_header() {
    let outer = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"9016\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9016\" \
         w:type=\"dxa\"/></w:tcPr>{}{}</w:tc></w:tr></w:tbl>{}",
        fruit(),
        p("Inside."),
        p("After.")
    );
    let inner = [block(0), BridgePathStep::Cell { row: 0, col: 0 }, block(0)];
    check(&fixtures::settings_docx(&outer, A4, "", ""), &|e| {
        run(e, by_name(&inner))
    });
    check(&with_header(&fruit()), &|e| {
        let area = HeaderFooterArea::Header;
        let (page, slot) = (0, None);
        run(e, Command::EnterHeaderFooter { page, area, slot });
        run(e, by_name(&[block(0)]));
    });
}

/// Only the rows that change their place among the others are recorded, the
/// old one in front of the new one where both stand together.
#[test]
fn the_fewest_rows_are_recorded() {
    let mut e = open(&list());
    track(&mut e, true);
    run(&mut e, by_name(&[block(1)]));
    let (gone, new) = (RevisionKind::Delete, RevisionKind::Insert);
    let row = |name: &str, kinds: &[RevisionKind]| (name.to_owned(), kinds.to_vec());
    assert_eq!(
        rows(&e, 1),
        [
            row("pear", &[gone]),
            row("apple", &[]),
            row("cherry", &[new]),
            row("fig", &[]),
            row("pear", &[new]),
            row("plum", &[]),
            row("cherry", &[gone]),
        ]
    );
    /* Sorted already: nothing to record and no step. */
    let step = e.undo.revision();
    run(&mut e, by_name(&[block(1)]));
    assert_eq!(e.undo.revision(), step);
}

/// The reviewer's own new rows are theirs: a second sort moves them, and the
/// rows it takes from their first place are recorded once.
#[test]
fn a_second_sort_moves_the_reviewers_own_rows() {
    let twice = |e: &mut Engine| {
        run(e, by_name(&[block(1)]));
        run(e, sort_to(6, &[block(1)], 1, TableSortKind::Number, true));
    };
    let mut e = open(&list());
    track(&mut e, true);
    twice(&mut e);
    let shown = rows(&e, 1);
    let count = |kind| shown.iter().filter(|(_, k)| *k == [kind]).count();
    assert_eq!(count(RevisionKind::Delete), count(RevisionKind::Insert));
    assert!(shown.len() <= 10, "{shown:?}");
    let left = |accept: bool| {
        let doc = e.undo.stored().resolve_all_revisions(accept);
        let t = doc.blocks[1].as_table().unwrap();
        let text = |r: &engine::TableRow| r.cells[0].blocks[0].as_paragraph().unwrap().text.clone();
        t.rows.iter().map(text).collect::<Vec<_>>()
    };
    assert_eq!(left(true), ["apple.", "plum.", "pear.", "fig.", "cherry."]);
    assert_eq!(left(false), ["pear.", "apple.", "fig.", "plum.", "cherry."]);
}

/// Rows somebody else changed before: the new row reads what the old one
/// reads now, their change stays with the old one, and a row that is deleted
/// already stays where it is.
#[test]
fn a_sort_over_somebody_elses_changes() {
    let by = |kind: &str, id: u32, inner: &str| {
        format!(
            "<w:{kind} w:id=\"{id}\" w:author=\"Mona\" w:date=\"2026-12-01T08:00:00Z\">{inner}</w:{kind}>"
        )
    };
    let edited = format!(
        "{}{}",
        by("del", 1, "<w:r><w:delText>zebra</w:delText></w:r>"),
        by("ins", 2, "<w:r><w:t>banana</w:t></w:r>")
    );
    let edited = row(1, &["@", "x"]).replacen(
        "<w:r w:rsidRPr=\"00B1\"><w:rPr><w:b/></w:rPr><w:t>@</w:t></w:r>",
        &edited,
        1,
    );
    let marked = |kind: &str, id: u32, row: String| {
        let mark = format!(
            "<w:cantSplit/><w:{kind} w:id=\"{id}\" w:author=\"Mona\" w:date=\"2026-12-01T08:00:00Z\"/>"
        );
        row.replacen("<w:cantSplit/>", &mark, 1)
    };
    let rows = [
        row(0, &["fig", "x"]),
        edited,
        marked("del", 3, row(2, &["quince", "x"])),
        marked("ins", 4, row(3, &["apple", "x"])),
        row(4, &["cherry", "x"]),
    ];
    let body = format!(
        "{}{}{}",
        p("Before."),
        table_of(&rows.concat()),
        p("After.")
    );
    let source = fixtures::settings_docx(&body, A4, "", "");
    let decided = |tracked: Option<bool>, accept: bool| {
        let mut e = open(&source);
        if let Some(on) = tracked {
            track(&mut e, on);
            run(&mut e, by_name(&[block(1)]));
            track(&mut e, false);
        }
        run(
            &mut e,
            match accept {
                true => Command::AcceptAllRevisions,
                false => Command::RejectAllRevisions,
            },
        );
        parts(&save(&mut e))
    };
    assert_same_package(
        &decided(None, false),
        &decided(Some(true), false),
        "rejected",
    );
    assert_reads_the_same(
        &decided(Some(false), true),
        &decided(Some(true), true),
        "accepted",
    );
}

/// What exists once (a bookmark here) cannot be in the row that goes and in
/// the one that comes: its row stays where it is and the others move around
/// it, and where two such rows would have to pass each other the sort is
/// refused and nothing changes.
#[test]
fn what_exists_once_stays_or_refuses_the_sort() {
    let marked = |n: usize, text: &str| {
        let plain = row(n, &[text, "x"]);
        plain.replacen(
            "<w:r w",
            &format!("<w:bookmarkStart w:id=\"{n}\" w:name=\"Mark{n}\"/><w:bookmarkEnd w:id=\"{n}\"/><w:r w"),
            1,
        )
    };
    let table = |rows: String| {
        let body = format!("{}{}{}", p("Before."), table_of(&rows), p("After."));
        fixtures::settings_docx(&body, A4, "", "")
    };
    let one = table(format!(
        "{}{}{}",
        marked(1, "pear"),
        row(2, &["apple", "x"]),
        row(3, &["fig", "x"])
    ));
    let by_name = |last| sort_to(last, &[block(1)], 0, TableSortKind::Text, false);
    check(&one, &|e| run(e, by_name(2)));
    let two = table(format!("{}{}", marked(1, "pear"), marked(2, "apple")));
    let mut e = open(&two);
    track(&mut e, true);
    let step = e.undo.revision();
    let evt = apply(&mut e, by_name(1));
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::CannotTrackChange),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo.revision(), step);
    track(&mut e, false);
    run(&mut e, by_name(1));
    assert_eq!(rows(&e, 1)[0].0, "apple");
}
