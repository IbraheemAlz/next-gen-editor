//! Issue #858 — a document with formulas: the reader makes one object of
//! each, and every save writes the formula's own bytes back — wherever it
//! stands, whatever was edited around it.

use super::tests::{document_xml_of, read_docx_from_parts};
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::formulas::{
    display, docx_with_formulas, formula_paragraphs, formulas_docx, fraction, inline, quadratic,
    run, strict_docx_with_formulas,
};
use engine::{BlockPath, CommentAnchorKind, LogicalPos};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// U+FFFC in UTF-8.
const OBJECT: u32 = 3;

fn at(paragraph: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(paragraph), offset)
}

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

/// What a formula in the document says, with its place in the text.
fn formulas(p: &Paragraph) -> Vec<(u32, String)> {
    p.inline_objects
        .iter()
        .filter_map(|o| match &o.kind {
            InlineKind::Math { formula } => Some((o.at, formula.linear_text())),
            _ => None,
        })
        .collect()
}

/// Both save paths' `word/document.xml`: over the archive, and from the tree
/// alone (what the editor does).
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    let xml = document_xml_of(&write_docx(archive, doc).expect("write"));
    let ui = document_xml_of(&save_docx(doc).expect("save"));
    assert_eq!(xml, ui, "the two save paths");
    xml
}

#[test]
fn every_formula_is_one_object_and_a_zero_edit_save_is_byte_identical() {
    let source = formulas_docx();
    let archive = read_docx(&source).expect("read");
    for (i, (before, _, after, says)) in (0..).zip(formula_paragraphs()) {
        let p = archive.document.nth_paragraph(i).expect("paragraph");
        assert_eq!(p.text, format!("{before}\u{FFFC}{after}"));
        assert_eq!(formulas(p), [(before.len() as u32, says.to_owned())]);
    }
    assert_eq!(saved(&archive, &archive.document), document_xml_of(&source));
    /* And when every paragraph is written anew. */
    let report = super::regen_check::regen_check(&archive, &archive.document).expect("probe");
    assert!(report.mismatches.is_empty(), "{:?}", report.mismatches);
}

/// The paragraph the user types in is regenerated: its formulas used to be
/// left out of it.
#[test]
fn an_edited_paragraph_keeps_its_formulas_byte_for_byte() {
    let first = inline(&quadratic());
    let second = display("left", &fraction("bar", &run("a"), &run("b")));
    let body = format!(
        "<w:p w:rsidR=\"00A1\">{}{first}{}{second}<w:proofErr w:type=\"gramEnd\"/></w:p>",
        text("one "),
        text(" two "),
    );
    let archive = read_docx(&docx_with_formulas(&body)).expect("read");
    let p = archive.document.nth_paragraph(0).expect("paragraph");
    assert_eq!(p.text, "one \u{FFFC} two \u{FFFC}");
    let source = document_xml_of(&docx_with_formulas(&body));

    for (offset, inserted, want) in [
        (4, "x", body.replace(">one <", ">one x<")),
        (0, "x", body.replace(">one <", ">xone <")),
        /* Behind a formula there is no run to continue: a new one. */
        (
            4 + OBJECT,
            "x",
            body.replace(&first, &format!("{first}{}", text("x"))),
        ),
        (
            p.text.len() as u32,
            "x",
            body.replace(&second, &format!("{second}{}", text("x"))),
        ),
    ] {
        let edited = archive.document.insert_text(at(0, offset), inserted);
        assert_eq!(
            saved(&archive, &edited),
            source.replace(&body, &want),
            "typed at {offset}"
        );
        let back = read_docx(&write_docx(&archive, &edited).expect("write")).expect("reread");
        assert_eq!(
            formulas(back.document.nth_paragraph(0).expect("p")),
            formulas(edited.nth_paragraph(0).expect("p"))
        );
    }

    /* Deleting one takes its bytes and leaves the other. */
    let deleted = archive.document.delete_range(at(0, 4), at(0, 4 + OBJECT));
    assert_eq!(
        deleted.nth_paragraph(0).expect("p").text,
        "one  two \u{FFFC}"
    );
    let xml = saved(&archive, &deleted);
    assert!(!xml.contains(&first), "{xml}");
    assert!(xml.contains(&second), "{xml}");
    /* Splitting the paragraph between them leaves one on each side. */
    let split = archive.document.split_paragraph(at(0, 4 + OBJECT));
    let xml = saved(&archive, &split);
    assert!(
        xml.find(&first) < xml.find("</w:p>") && xml.find("</w:p>") < xml.find(&second),
        "{xml}"
    );
}

/// A formula stands wherever a run may.
#[test]
fn formulas_inside_every_wrapper_survive_an_edit() {
    let f = inline(&run("x"));
    let wrapped = [
        format!("<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">{f}</w:ins>"),
        format!("<w:del w:id=\"2\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">{f}</w:del>"),
        format!(
            "<w:hyperlink w:anchor=\"b\">{}{f}</w:hyperlink>",
            text("link ")
        ),
        format!(
            "<w:sdt><w:sdtPr><w:id w:val=\"7\"/></w:sdtPr><w:sdtContent>{f}</w:sdtContent></w:sdt>"
        ),
        format!("<w:smartTag w:element=\"e\">{f}</w:smartTag>"),
        format!("<w:fldSimple w:instr=\"QUOTE\">{f}</w:fldSimple>"),
        format!("<w:bookmarkStart w:id=\"3\" w:name=\"n\"/>{f}<w:bookmarkEnd w:id=\"3\"/>"),
        f.clone(),
    ];
    for inner in wrapped {
        let body = format!("<w:p>{}{inner}{}</w:p>", text("a "), text(" b"));
        let archive = read_docx(&docx_with_formulas(&body)).expect("read");
        let p = archive.document.nth_paragraph(0).expect("paragraph");
        assert_eq!(formulas(p).len(), 1, "{inner}");
        let source = document_xml_of(&docx_with_formulas(&body));
        assert_eq!(saved(&archive, &archive.document), source, "{inner}");
        let edited = archive.document.insert_text(at(0, 1), "!");
        assert_eq!(
            saved(&archive, &edited),
            source.replace(">a <", ">a! <"),
            "{inner}"
        );
    }
}

/// Field code is not text: a formula in it is the field's own business, one
/// in the result is shown.
#[test]
fn a_formula_in_field_code_is_not_shown() {
    let field = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let body = format!(
        "<w:p>{}{}<w:r><w:instrText> QUOTE </w:instrText></w:r>{}{}{}{}</w:p>",
        text("a "),
        field("begin"),
        inline(&run("hidden")),
        field("separate"),
        inline(&run("shown")),
        field("end"),
    );
    let archive = read_docx(&docx_with_formulas(&body)).expect("read");
    let p = archive.document.nth_paragraph(0).expect("paragraph");
    assert_eq!(formulas(p), [(2, "shown".to_owned())]);
    let source = document_xml_of(&docx_with_formulas(&body));
    let edited = archive.document.insert_text(at(0, 1), "!");
    assert_eq!(saved(&archive, &edited), source.replace(">a <", ">a! <"));
}

/// An element with nothing in it, and one between two paragraphs, stay the
/// markup they were.
#[test]
fn a_formula_that_shows_nothing_stays_in_the_file() {
    let body = format!(
        "<w:p>{}<m:oMath/>{}<m:oMath></m:oMath></w:p>{}<w:p>{}</w:p><m:oMathPara/>",
        text("a "),
        text("b"),
        inline(&run("between")),
        text("c"),
    );
    let archive = read_docx(&docx_with_formulas(&body)).expect("read");
    let doc = &archive.document;
    assert_eq!(doc.nth_paragraph(0).expect("p").text, "a b");
    assert_eq!(doc.nth_paragraph(1).expect("p").text, "c");
    let source = document_xml_of(&docx_with_formulas(&body));
    assert_eq!(saved(&archive, doc), source);
    let edited = doc.insert_text(at(0, 1), "!").insert_text(at(1, 1), "!");
    assert_eq!(
        saved(&archive, &edited),
        source.replace(">a <", ">a! <").replace(">c<", ">c!<")
    );
}

/// The same reader and writer serve every story and every table cell.
#[test]
fn formulas_in_cells_headers_and_notes_survive_an_edit() {
    let f = inline(&quadratic());
    let m = crate::parts::omml::NS_MATH;
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let paragraph = format!("<w:p>{}{f}</w:p>", text("a "));
    let document = format!(
        "{head}<w:document xmlns:w=\"{W}\" xmlns:r=\"{REL}\" xmlns:m=\"{m}\"><w:body>\
         <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{paragraph}</w:tc></w:tr></w:tbl>\
         <w:p>{}<w:r><w:footnoteReference w:id=\"2\"/></w:r></w:p>\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/></w:sectPr>\
         </w:body></w:document>",
        text("body")
    );
    let header = format!("{head}<w:hdr xmlns:w=\"{W}\" xmlns:m=\"{m}\">{paragraph}</w:hdr>");
    let notes = format!(
        "{head}<w:footnotes xmlns:w=\"{W}\" xmlns:m=\"{m}\"><w:footnote w:id=\"2\">{paragraph}\
         </w:footnote></w:footnotes>"
    );
    let rels = format!(
        "{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{REL}/header\" Target=\"header1.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{REL}/footnotes\" Target=\"footnotes.xml\"/>\
         </Relationships>"
    );
    let archive = read_docx_from_parts(&[
        ("word/document.xml", &document),
        ("word/header1.xml", &header),
        ("word/footnotes.xml", &notes),
        ("word/_rels/document.xml.rels", &rels),
    ]);
    let doc = &archive.document;
    let stories = doc.story_refs();
    assert_eq!(stories.len(), 3, "body, header, footnote");
    let mut edited = doc.clone();
    for story in stories {
        let tree = doc.story_tree(&story).expect("story");
        let path = if story.is_body() {
            BlockPath {
                steps: vec![
                    PathStep::Block(0),
                    PathStep::Cell { row: 0, col: 0 },
                    PathStep::Block(0),
                ],
            }
        } else {
            BlockPath::top(0)
        };
        let p = tree.paragraph_at_path(&path).expect("paragraph");
        assert_eq!(formulas(p).len(), 1, "{story:?}");
        let typed = tree.insert_text(LogicalPos::new(path, 1), "!");
        edited = edited
            .with_story_blocks(&story, typed.blocks.iter().cloned().collect())
            .expect("story written");
    }
    let bytes = write_docx(&archive, &edited).expect("write");
    let part = |name: &str| {
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).expect("zip");
        let mut s = String::new();
        std::io::Read::read_to_string(&mut zip.by_name(name).expect(name), &mut s).expect("utf-8");
        s
    };
    for name in [
        "word/document.xml",
        "word/header1.xml",
        "word/footnotes.xml",
    ] {
        let xml = part(name);
        assert!(xml.contains(&f), "{name}: {xml}");
        assert!(xml.contains(">a! <"), "{name}: {xml}");
    }
}

/// A comment on a part of a formula is on the formula: read, not doubled by
/// an edit, and gone with the comment.
#[test]
fn a_comment_inside_a_formula_is_its_own() {
    let f = format!(
        "<m:oMath><w:commentRangeStart w:id=\"4\"/>{}<w:commentRangeEnd w:id=\"4\"/>\
         <w:r><w:commentReference w:id=\"4\"/></w:r>{}</m:oMath>",
        run("x"),
        run("+y")
    );
    let m = crate::parts::omml::NS_MATH;
    let document = format!(
        "<w:document xmlns:w=\"{W}\" xmlns:m=\"{m}\"><w:body><w:p>{}{f}</w:p><w:sectPr/></w:body>\
         </w:document>",
        text("a ")
    );
    let comments = format!(
        "<w:comments xmlns:w=\"{W}\"><w:comment w:id=\"4\" w:author=\"A\"><w:p>{}</w:p>\
         </w:comment></w:comments>",
        text("why?")
    );
    let rels = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{REL}/comments\" Target=\"comments.xml\"/></Relationships>"
    );
    let archive = read_docx_from_parts(&[
        ("word/document.xml", &document),
        ("word/comments.xml", &comments),
        ("word/_rels/document.xml.rels", &rels),
    ]);
    let doc = &archive.document;
    let range = &doc.comment_ranges[0];
    assert_eq!(
        (range.id, range.start.offset, range.end.offset),
        (4, 2, 2 + OBJECT)
    );
    let count = |xml: &str| {
        [
            CommentAnchorKind::RangeStart,
            CommentAnchorKind::RangeEnd,
            CommentAnchorKind::Reference,
        ]
        .map(|kind| {
            comment_anchors::anchors_in(xml.as_bytes())
                .iter()
                .filter(|a| a.kind == kind)
                .count()
        })
    };
    let write = |doc: &DocumentTree| document_xml_of(&write_docx(&archive, doc).expect("write"));
    assert_eq!(count(&write(doc)), [1, 1, 1]);
    let edited = doc.insert_text(at(0, 1), "!");
    let xml = write(&edited);
    assert_eq!(count(&xml), [1, 1, 1], "{xml}");
    assert!(xml.contains(&f), "{xml}");
    let xml = write(&edited.delete_comment(4));
    assert_eq!(count(&xml), [0, 0, 0], "{xml}");
    assert!(xml.contains(&run("x")), "{xml}");
}

/// A formula that binds a prefix of its own is a formula all the same, and an
/// edit next to it does not lose it. One whose names cannot be respelled
/// (its attributes lean on the root's `m`) is not shown, and not lost either.
#[test]
fn a_formula_under_another_prefix_survives_an_edit() {
    let math = crate::parts::omml::NS_MATH;
    let formula = inline(&fraction("lin", &run("x"), &run("2")));
    let respelled = |prefix: &str| {
        formula
            .replace("<m:", &format!("<{prefix}"))
            .replace("</m:", &format!("</{prefix}"))
    };
    let own = respelled("x:")
        .replace(" m:val", " x:val")
        .replacen('>', &format!(" xmlns:x=\"{math}\">"), 1);
    let unnamed = respelled("").replacen('>', &format!(" xmlns=\"{math}\">"), 1);
    let source = docx_with_formulas(&format!(
        "<w:p>{}{own}</w:p><w:p>{}{unnamed}</w:p>",
        text("a "),
        text("b ")
    ));
    let archive = read_docx(&source).expect("read");
    assert_eq!(saved(&archive, &archive.document), document_xml_of(&source));
    let doc = &archive.document;
    assert_eq!(
        formulas(doc.nth_paragraph(0).expect("p")),
        [(2, "x/2".to_owned())]
    );
    let doc = doc
        .insert_text(at(0, 1), "X")
        .insert_text(at(1, 1), "X");
    let xml = saved(&archive, &doc);
    assert!(xml.contains(&unnamed), "{xml}");
    let back = read_docx(&write_docx(&archive, &doc).expect("write")).expect("reread");
    assert_eq!(
        formulas(back.document.nth_paragraph(0).expect("p")),
        [(3, "x/2".to_owned())]
    );
}

/// `doc` with a formula from the clipboard behind the first two characters.
fn with_pasted(doc: &DocumentTree, xml: &str) -> DocumentTree {
    let mut object = crate::pasted_formula(xml).expect("formula");
    object.at = 2;
    let mut doc = doc.insert_text(at(0, 2), "\u{FFFC}");
    let mut p = doc.nth_paragraph(0).expect("p").clone();
    p.inline_objects.push(object);
    doc.blocks[0] = Block::Paragraph(p);
    doc
}

/// Issue #325 — in a Strict document a pasted formula is Strict, not of a
/// second family next to the document's.
#[test]
fn a_formula_pasted_into_a_strict_document_is_strict() {
    let source = strict_docx_with_formulas(&format!("<w:p>{}</w:p>", text("a ")));
    let archive = read_docx(&source).expect("read");
    let doc = with_pasted(&archive.document, &inline(&run("x")));
    let xml = saved(&archive, &doc);
    assert!(!xml.contains("schemas.openxmlformats.org"), "{xml}");
    let back = read_docx(&write_docx(&archive, &doc).expect("write")).expect("reread");
    assert_eq!(
        formulas(back.document.nth_paragraph(0).expect("p")),
        [(2, "x".to_owned())]
    );
}

/// Issue #857 — `xml` with every run hidden text.
fn secret(xml: &str) -> String {
    xml.replace("</w:rPr>", "<w:vanish/></w:rPr>")
}

/// What the page shows of the first paragraph.
fn shown(doc: &DocumentTree) -> String {
    let doc = doc.without_hidden_text();
    doc.nth_paragraph(0).expect("paragraph").text.clone()
}

/// Issue #857 — a formula whose runs are hidden text in the file is hidden on
/// the page, and an edit next to it leaves it as it is.
#[test]
fn a_formula_hidden_in_the_file_is_hidden_text() {
    let formula = secret(&inline(&quadratic()));
    let source = docx_with_formulas(&format!("<w:p>{}{formula}{}</w:p>", text("a "), text(" b")));
    let archive = read_docx(&source).expect("read");
    let p = archive.document.nth_paragraph(0).expect("p");
    assert_eq!(p.text, "a \u{FFFC} b");
    assert_eq!(shown(&archive.document), "a  b");
    assert_eq!(saved(&archive, &archive.document), document_xml_of(&source));
    let doc = archive.document.insert_text(at(0, 1), "X");
    let xml = saved(&archive, &doc);
    assert_eq!(
        xml,
        document_xml_of(&source).replace(">a </w:t>", ">aX </w:t>")
    );
}

/// Issue #857 — hidden in part: the page shows the rest, the file keeps all
/// of it.
#[test]
fn a_formula_hidden_in_part_shows_the_rest() {
    let formula = inline(&(run("x=") + &secret(&run("y+")) + &run("1")));
    let source = docx_with_formulas(&format!("<w:p>{}{formula}</w:p>", text("a ")));
    let archive = read_docx(&source).expect("read");
    let p = archive.document.nth_paragraph(0).expect("p");
    assert_eq!(formulas(p), [(2, "x=1".to_owned())]);
    assert_eq!(shown(&archive.document), "a \u{FFFC}");
    let doc = archive.document.insert_text(at(0, 1), "X");
    assert!(saved(&archive, &doc).contains(&formula));
}

/// Issue #857 — hiding a formula in the editor hides it in the file, and
/// showing it again shows it there: right away, and after a reopen.
#[test]
fn hiding_and_showing_a_formula_is_saved() {
    let source = docx_with_formulas(&format!(
        "<w:p>{}{}{}</w:p>",
        text("a "),
        inline(&quadratic()),
        text(" b")
    ));
    let archive = read_docx(&source).expect("read");
    let set = |doc: &DocumentTree, vanish| {
        let vanish = SpanStyle {
            vanish: Some(vanish),
            ..SpanStyle::default()
        };
        doc.apply_style(at(0, 0), at(0, 5), vanish)
    };
    let says = formulas(archive.document.nth_paragraph(0).expect("p"));
    let hidden = set(&archive.document, true);
    assert_eq!(shown(&hidden), " b");
    let again = read_docx(&write_docx(&archive, &hidden).expect("write")).expect("reread");
    assert_eq!(shown(&again.document), " b");
    for (from, doc) in [(&archive, &hidden), (&again, &again.document)] {
        let doc = set(doc, false);
        assert!(!saved(from, &doc).contains("<w:vanish/>"));
        let back = read_docx(&write_docx(from, &doc).expect("write")).expect("reread");
        assert_eq!(shown(&back.document), "a \u{FFFC} b");
        assert_eq!(formulas(back.document.nth_paragraph(0).expect("p")), says);
    }
}

/// A formula from the clipboard is written into a part whose root never
/// named the math namespace.
#[test]
fn a_pasted_formula_brings_its_namespace() {
    let archive = read_docx(&crate::test_fixtures::docx_with_body(&format!(
        "<w:p>{}</w:p>",
        text("a ")
    )))
    .expect("read");
    let doc = with_pasted(&archive.document, &inline(&run("x")));
    let xml = saved(&archive, &doc);
    assert!(xml.contains(crate::parts::omml::NS_MATH), "{xml}");
    let back = read_docx(&write_docx(&archive, &doc).expect("write")).expect("reread");
    assert_eq!(
        formulas(back.document.nth_paragraph(0).expect("p")),
        [(2, "x".to_owned())]
    );
    /* A document made in the editor has no source root at all. */
    let mut fresh = DocumentTree::from_text("a \u{FFFC}");
    let mut p = fresh.nth_paragraph(0).expect("p").clone();
    p.inline_objects = doc.nth_paragraph(0).expect("p").inline_objects.clone();
    fresh.blocks[0] = Block::Paragraph(p);
    let back = read_docx(&save_docx(&fresh).expect("save")).expect("reread");
    assert_eq!(
        formulas(back.document.nth_paragraph(0).expect("p")),
        [(2, "x".to_owned())]
    );
}

/// The document part the `formulas` golden and the end-to-end test open, as
/// text. `NGE_UPDATE_FIXTURES=1 cargo test -p format-docx formula` writes it.
#[test]
fn the_text_fixture_is_the_fixture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/formulas_document.xml"
    );
    let xml = document_xml_of(&formulas_docx());
    if std::env::var_os("NGE_UPDATE_FIXTURES").is_some() {
        std::fs::write(path, &xml).expect("write the fixture");
    }
    assert_eq!(std::fs::read_to_string(path).expect("the fixture"), xml);
}
