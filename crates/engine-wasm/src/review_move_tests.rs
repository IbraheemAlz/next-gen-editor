//! Issue #302 — a moved passage of whole paragraphs: the marks of the move
//! stand between the paragraphs, and go with the decision about it.

use super::review_record_tests::{done, open, parts, save};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures::docx_with_styles;

const BY: &str = "w:author=\"A\" w:date=\"2026-12-24T09:00:00Z\"";

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// The line `text` with its mark, moved `way` (`From` or `To`) as `name`, its
/// marks in front of it and behind it.
fn moved(way: &str, name: &str, id: u32, text: &str) -> String {
    let wrap =
        |id: u32, inner: &str| format!("<w:move{way} w:id=\"{id}\" {BY}>{inner}</w:move{way}>");
    format!(
        "<w:move{way}RangeStart w:id=\"{id}\" w:name=\"{name}\" {BY}/>\
         <w:p><w:pPr><w:rPr>{}</w:rPr></w:pPr>{}</w:p><w:move{way}RangeEnd w:id=\"{id}\"/>",
        wrap(id + 1, "").replace(&format!("></w:move{way}>"), "/>"),
        wrap(id + 2, &format!("<w:r><w:t>{text}</w:t></w:r>")),
    )
}

/// `content` in the only cell of a table, a paragraph behind it.
fn in_a_cell(content: &str) -> String {
    let table = "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
                 <w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" \
                 w:type=\"dxa\"/></w:tcPr>";
    format!("{table}{content}</w:tc></w:tr></w:tbl>{}", p("Behind"))
}

/// Two passages on the move, their old places in front.
fn body() -> String {
    [
        p("Intro"),
        moved("From", "move1", 10, "first"),
        moved("From", "move2", 20, "second"),
        p("Between"),
        moved("To", "move1", 30, "first"),
        moved("To", "move2", 40, "second"),
        p("End"),
    ]
    .concat()
}

fn main_part(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

#[test]
fn the_marks_of_a_move_go_with_the_decision() {
    let cell = in_a_cell(&body());
    let nested = in_a_cell(&(p("Above") + &cell));
    for body in [body(), cell, nested] {
        let mut e = open(&docx_with_styles(&body, ""));
        let before = main_part(&mut e);
        assert_eq!(before.matches("RangeStart").count(), 4);
        for accept in [true, false] {
            let all = match accept {
                true => Command::AcceptAllRevisions,
                false => Command::RejectAllRevisions,
            };
            done(apply(&mut e, all));
            let after = main_part(&mut e);
            assert!(!after.contains("<w:move"), "accept {accept}: {after}");
            for text in ["first", "second"] {
                assert_eq!(after.matches(text).count(), 1, "accept {accept}: {after}");
            }
            done(apply(&mut e, Command::Undo));
            assert_eq!(main_part(&mut e), before);
        }
        /* One of the two: the other one keeps its marks. */
        let records = records_of(&e, "move1");
        assert_eq!(records.len(), 4, "a line and its mark, twice");
        decide(&mut e, records[0], true);
        let after = main_part(&mut e);
        assert!(!after.contains("move1"), "{after}");
        assert_eq!(after.matches("RangeStart").count(), 2, "{after}");
        assert_eq!(after.matches("RangeEnd").count(), 2, "{after}");
        assert_eq!(after.matches("<w:move").count(), 8, "{after}");
    }
}

/// The records of the move `name`: the text of its lines and their marks, at
/// both places.
fn records_of(e: &Engine, name: &str) -> Vec<u32> {
    let entries = e.undo.stored().revision_entries();
    let of_it = |r: &&engine::RevisionEntry| r.revision.move_name.as_deref() == Some(name);
    entries.iter().filter(of_it).map(|r| r.id).collect()
}

/// Accept or reject the record `id`.
fn decide(e: &mut Engine, id: u32, accept: bool) {
    let (block, start, end, revision_id) = (0, 0, 0, Some(id));
    done(apply(
        e,
        match accept {
            true => Command::AcceptRevision {
                block,
                start,
                end,
                revision_id,
            },
            false => Command::RejectRevision {
                block,
                start,
                end,
                revision_id,
            },
        },
    ));
}

/// `table` with `open` in front of its first cell and `close` behind it.
fn beside_the_cell(table: &str, open: &str, close: &str) -> String {
    let table = table.replacen("<w:tc>", &format!("{open}<w:tc>"), 1);
    table.replacen("</w:tc>", &format!("</w:tc>{close}"), 1)
}

/// Issue #1312 — the marks of a move stand between the paragraphs of the text
/// or of a cell, between the rows of a table, in front of it or in a
/// paragraph: its two halves are one change wherever they are, a line and its
/// mark together. Whichever of the records is decided, the whole move is.
#[test]
fn both_halves_of_a_move_are_decided_together_in_a_table_too() {
    let half = |way: &str, id: u32| {
        let whole = moved(way, "move1", id, "first");
        let (start, rest) = whole.split_at(whole.find("<w:p>").expect("the line"));
        let (line, end) = rest.split_at(rest.find("</w:p>").expect("its end") + "</w:p>".len());
        [start, line, end].map(str::to_owned)
    };
    let table = |rows: &str| {
        let table = in_a_cell("|");
        let (row, open) = ("<w:tr><w:tc>", "<w:tcPr>");
        let start = table.find(row).expect("the row");
        let end = table.find("</w:tr>").expect("its end") + "</w:tr>".len();
        assert!(table[start..].contains(open));
        let one = &table[start..end];
        let rows: String = rows
            .split('#')
            .map(|part| match part.strip_prefix('@') {
                Some(cell) => one.replace('|', cell),
                None => part.to_owned(),
            })
            .collect();
        format!("{}{rows}{}", &table[..start], &table[end..])
    };
    let ([a, from, b], [c, to, d]) = (half("From", 10), half("To", 30));
    let plain = p("plain");
    /* `mark` in front of the text of `line`, or behind it. */
    let first = |mark: &str, line: &str| {
        let at = ["</w:pPr>", "<w:p>"].into_iter().find(|t| line.contains(t));
        let at = at.expect("a line");
        line.replacen(at, &format!("{at}{mark}"), 1)
    };
    let last = |mark: &str, line: &str| line.replace("</w:p>", &format!("{mark}</w:p>"));
    let halves = [(&a, &from, &b), (&c, &to, &d)];
    /* Word's way: opened in the first line, closed in the one behind it. */
    let [words_from, words_to] =
        halves.map(|(open, line, close)| first(open, line) + &first(close, &plain));
    /* LibreOffice's: closed in the last line, behind its text. */
    let [libre_from, libre_to] = halves.map(|(open, line, close)| first(open, &last(close, line)));
    let [two_from, two_to] = halves.map(|(open, line, close)| {
        let second = line
            .replace(">first<", ">second<")
            .replace("w:id=\"", "w:id=\"7");
        first(open, line) + &last(close, &second)
    });
    let bodies = [
        format!("{words_from}{words_to}"),
        table(&format!("@{words_from}{words_to}")),
        table(&format!("@{words_to}#@{plain}{words_from}")),
        format!("{libre_to}{plain}{libre_from}{plain}"),
        table(&format!("@{libre_from}{plain}#@{plain}{libre_to}{plain}")),
        table(&format!("@{two_from}{plain}{two_to}{plain}")),
        /* From the text into a cell. */
        format!("{a}{from}{b}{}", table(&format!("@{c}{to}{d}"))),
        /* The marks between the rows, and around the table. */
        table(&format!("@{plain}#{a}#@{from}#{b}{c}#@{to}#{d}")),
        format!(
            "{a}{}{b}{c}{}{d}",
            table(&format!("@{from}")),
            table(&format!("@{to}"))
        ),
        /* The moved line behind a table, both between its marks. */
        halves
            .map(|(open, line, close)| {
                let above = table(&format!("@{plain}"));
                format!("{open}{above}{line}{close}{plain}")
            })
            .concat(),
        /* Between the cells of a row. */
        beside_the_cell(&table(&format!("@{from}")), &a, &b)
            + &beside_the_cell(&table(&format!("@{to}")), &c, &d),
        /* Opened in one paragraph, closed behind it. */
        table(&format!("@{a}{from}{b}#@{}{d}", first(&c, &to))),
    ];
    for body in bodies {
        let mut e = open(&docx_with_styles(&body, ""));
        let before = main_part(&mut e);
        let cards = e.undo.stored().changes();
        assert_eq!(cards.len(), 2, "one for each half: {cards:?} {body}");
        let records = records_of(&e, "move1");
        let written = |way: &str| body.matches(&format!("<w:move{way} ")).count();
        assert_eq!(records.len(), written("From") + written("To"), "{body}");
        for accept in [true, false] {
            done(apply(
                &mut e,
                match accept {
                    true => Command::AcceptAllRevisions,
                    false => Command::RejectAllRevisions,
                },
            ));
            let whole = main_part(&mut e);
            assert_eq!(whole.matches(">first<").count(), 1, "{whole}");
            assert!(!whole.contains("<w:move"), "accept {accept}: {whole}");
            done(apply(&mut e, Command::Undo));
            for (k, id) in records.iter().enumerate() {
                decide(&mut e, *id, accept);
                let after = main_part(&mut e);
                assert_eq!(after, whole, "accept {accept}, record {k} of {body}");
                done(apply(&mut e, Command::Undo));
                assert_eq!(main_part(&mut e), before);
            }
        }
    }
}
