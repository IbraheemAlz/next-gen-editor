//! Issue #899 — a formula Word recorded as put in or deleted: one tracked
//! change over one object, however many marks the file has in it.

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::formulas::{docx_with_formulas, fraction, inline, run};
use engine::{BlockPath, LogicalPos, RevisionKind};

const WHO: &str = "w:author=\"Mona\" w:date=\"2026-05-04T10:00:00Z\"";

/// `x = a / b` as Word writes it when all of it was put in (`w:ins`) or
/// deleted (`w:del`) with Track Changes on.
fn recorded(tag: &str) -> String {
    let marked = |id: u32, what: &str| format!("<{tag} w:id=\"{id}\" {WHO}>{what}</{tag}>");
    let bar = marked(
        2,
        "<w:rPr><w:rFonts w:ascii=\"Cambria Math\"/><w:i/></w:rPr>",
    );
    inline(&format!(
        "{}<m:f><m:fPr><m:ctrlPr>{bar}</m:ctrlPr></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
        marked(1, &run("x=")),
        marked(3, &run("a")),
        marked(4, &run("b")),
    ))
}

/// The same without the marks.
fn decided() -> String {
    let bar = "<w:rPr><w:rFonts w:ascii=\"Cambria Math\"/><w:i/></w:rPr>";
    inline(&format!(
        "{}<m:f><m:fPr><m:ctrlPr>{bar}</m:ctrlPr></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
        run("x="),
        run("a"),
        run("b"),
    ))
}

fn page(formula: &str) -> Vec<u8> {
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    docx_with_formulas(&format!("<w:p>{}{formula}{}</w:p>", text("a "), text(" b")))
}

fn first(doc: &DocumentTree) -> &Paragraph {
    doc.nth_paragraph(0).expect("a paragraph")
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    document_xml_of(&write_docx(archive, doc).expect("write"))
}

#[test]
fn a_formula_recorded_as_a_whole_is_one_change() {
    for (tag, kind) in [
        ("w:ins", RevisionKind::Insert),
        ("w:del", RevisionKind::Delete),
    ] {
        let source = page(&recorded(tag));
        let archive = read_docx(&source).expect("read");
        let p = first(&archive.document);
        assert_eq!(p.text, "a \u{FFFC} b");
        let [change] = p.revisions.as_slice() else {
            panic!("{tag}: {:?}", p.revisions);
        };
        assert_eq!(
            (
                change.start,
                change.end,
                change.kind,
                change.author.as_str()
            ),
            (2, 5, kind, "Mona")
        );
        assert_eq!(change.date, "2026-05-04T10:00:00Z");
        /* Unless something changes, the file keeps its own spelling. */
        assert_eq!(saved(&archive, &archive.document), document_xml_of(&source));

        /* An edit beside it: the same change, around the formula. */
        let typed = archive
            .document
            .insert_text(LogicalPos::new(BlockPath::top(0), 1), "X");
        let xml = saved(&archive, &typed);
        let around = format!("<{tag} w:id=\"1\" {WHO}>{}</{tag}>", decided());
        assert!(xml.contains(&around), "{xml}");
        let again = read_docx(&write_docx(&archive, &typed).expect("write")).expect("reread");
        let (now, then) = (first(&again.document), first(&typed));
        assert_eq!(now.text, then.text);
        assert_eq!(now.revisions, then.revisions);
    }
}

/// Changed in part, by two people, or changed twice: the marks stay where
/// they are, and the formula reads as the changed one.
#[test]
fn a_formula_changed_in_part_keeps_its_marks() {
    let ins = |id: u32, who: &str, what: &str| {
        let when = "w:date=\"2026-05-04T10:00:00Z\"";
        format!("<w:ins w:id=\"{id}\" w:author=\"{who}\" {when}>{what}</w:ins>")
    };
    let del = |what: &str| format!("<w:del w:id=\"8\" {WHO}>{what}</w:del>");
    let (x, y) = (ins(5, "Mona", &run("x")), run("y"));
    let cases = [
        (run("x+") + &ins(5, "Mona", &y), "x+y"),
        (x.clone() + &ins(6, "Omar", &y), "xy"),
        (x.clone() + &del(&y), "x"),
        (x + &ins(6, "Mona", &del(&y)), "x"),
        (fraction("bar", &ins(5, "Mona", &y), &run("b")), "y/b"),
    ];
    for (content, says) in cases {
        let formula = inline(&content);
        let archive = read_docx(&page(&formula)).expect("read");
        let p = first(&archive.document);
        assert!(p.revisions.is_empty(), "{content}: {:?}", p.revisions);
        let InlineKind::Math { formula: tree } = &p.inline_objects[0].kind else {
            panic!("no formula: {content}");
        };
        assert_eq!(tree.linear_text(), says);
        let typed = archive
            .document
            .insert_text(LogicalPos::new(BlockPath::top(0), 1), "X");
        assert!(saved(&archive, &typed).contains(&formula), "{content}");
    }
}
