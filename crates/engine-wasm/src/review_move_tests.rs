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
    let cell = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" \
         w:type=\"dxa\"/></w:tcPr>{}</w:tc></w:tr></w:tbl>{}",
        body(),
        p("Behind")
    );
    for (in_a_cell, body) in [(false, body()), (true, cell)] {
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
        /* One of the two: the other one keeps its marks. The name of a move
        whose marks stand between a cell's paragraphs is not read (#1312). */
        if in_a_cell {
            continue;
        }
        let entries = e.undo.stored().revision_entries();
        let of_first = |r: &engine::RevisionEntry| r.revision.move_name.as_deref() == Some("move1");
        let id = entries
            .iter()
            .find(|r| of_first(r))
            .expect("the first move")
            .id;
        done(apply(
            &mut e,
            Command::AcceptRevision {
                block: 0,
                start: 0,
                end: 0,
                revision_id: Some(id),
            },
        ));
        let after = main_part(&mut e);
        assert!(!after.contains("move1"), "{after}");
        assert_eq!(after.matches("RangeStart").count(), 2, "{after}");
        assert_eq!(after.matches("RangeEnd").count(), 2, "{after}");
    }
}
