//! Issues #146 / #148 / #984 — a table of contents in a saved file: every
//! way a program writes the field is updated as one, its styles are defined
//! in `word/styles.xml`, and the field is closed whatever is edited at its
//! end.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, DocumentTree, LogicalPos, TocPlace};

#[path = "writer_toc_cell_tests.rs"]
mod cell_tests;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;

fn heading(text: &str, level: u8) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

fn open(contents: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{contents}{}{}<w:sectPr/></w:body></w:document>"#,
        heading("One", 1),
        heading("Two", 2)
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    (xml, archive)
}

/// The document read back from the saved `doc`, its `document.xml` and its
/// `styles.xml`; every field of it is whole.
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> (DocumentTree, String, String) {
    let bytes = write_docx(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    let xml = document_xml_of(&bytes);
    let marks = |kind: &str| xml.matches(&format!("fldCharType=\"{kind}\"")).count();
    assert_eq!(marks("begin"), marks("end"), "{xml}");
    assert_eq!(marks("begin"), marks("separate"), "{xml}");
    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).expect("a package");
    let mut part = zip.by_name("word/styles.xml").expect("a styles part");
    let mut styles = String::new();
    std::io::Read::read_to_string(&mut part, &mut styles).expect("text");
    drop(part);
    (read_docx(&bytes).expect("reopen").document, xml, styles)
}

fn texts(doc: &DocumentTree) -> Vec<&str> {
    let paragraph = |b| Some(doc.nth_paragraph(b)?.text.as_str());
    (0..doc.blocks.len() as u32).filter_map(paragraph).collect()
}

const PAGE: &dyn Fn(TocPlace) -> Option<String> = &|_| Some("1".to_owned());

const CODE: &str =
    r#"<w:r><w:instrText xml:space="preserve"> TOC \o &quot;1-3&quot; \h </w:instrText></w:r>"#;

/// What libraries write and leave for Word to update.
fn forms() -> Vec<(&'static str, String)> {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let simple = r#"<w:fldSimple w:instr=" TOC \o &quot;1-3&quot; \h ""#;
    let hint = "<w:r><w:t>Update me</w:t></w:r>";
    vec![
        ("simple", format!("{simple}>{hint}</w:fldSimple>")),
        ("simple, no result", format!("{simple}></w:fldSimple>")),
        ("simple, one tag", format!("{simple}/>")),
        (
            "no separate",
            [mark("begin"), CODE.into(), mark("end")].concat(),
        ),
        (
            "no result",
            [mark("begin"), CODE.into(), mark("separate"), mark("end")].concat(),
        ),
        (
            "a hint",
            [
                mark("begin"),
                CODE.into(),
                mark("separate"),
                hint.into(),
                mark("end"),
            ]
            .concat(),
        ),
    ]
}

#[test]
fn every_form_of_the_field_is_one_that_can_be_updated() {
    for (form, field) in forms() {
        let (xml, archive) = open(&format!("<w:p>{field}</w:p>"));
        let doc = &archive.document;
        let regions = doc.toc_regions();
        assert_eq!(regions.len(), 1, "{form}");
        assert!(regions[0].closed, "{form}");
        assert_eq!(regions[0].instruction, r#"TOC \o "1-3" \h"#, "{form}");
        let bytes = write_docx(&archive, doc).expect("write");
        assert_eq!(document_xml_of(&bytes), xml, "{form}: untouched");

        let (updated, changed) = doc.regenerate_tocs(PAGE);
        assert!(changed, "{form}");
        assert_eq!(
            texts(&updated),
            ["One\t1", "Two\t1", "One", "Two"],
            "{form}"
        );
        let (again, xml, styles) = saved(&archive, &updated);
        assert!(!xml.contains("fldSimple"), "{form}: {xml}");
        assert_eq!(texts(&again), texts(&updated), "{form}");
        assert!(!again.regenerate_tocs(PAGE).1, "{form}: up to date");
        assert!(styles.contains(r#"<w:name w:val="toc 1"/>"#), "{styles}");
    }
}

/// Text is typed into the paragraph of a field nobody updated.
#[test]
fn an_edit_beside_the_field_keeps_it() {
    for (form, field) in forms() {
        let run = "<w:r><w:t>Contents </w:t></w:r>";
        let (_, archive) = open(&format!("<w:p>{run}{field}</w:p>"));
        let at = LogicalPos::new(BlockPath::top(0), 3);
        let doc = archive.document.insert_text(at, "X");
        let (again, _, _) = saved(&archive, &doc);
        let regions = again.toc_regions();
        assert_eq!(regions.len(), 1, "{form}");
        assert!(regions[0].closed, "{form}");
        let first = again.nth_paragraph(0).expect("its paragraph");
        let head = &first.fields[regions[0].field_index];
        assert_eq!(first.text.get(..head.start as usize), Some("ConXtents "));
    }
}

/// Issue #146 — the entries name their styles, `styles.xml` defines them,
/// and Word gets the look from there.
#[test]
fn the_styles_of_the_entries_are_saved() {
    let (_, archive) = open(&format!("<w:p>{}</w:p>", forms()[5].1));
    let (doc, _) = archive.document.regenerate_tocs(PAGE);
    let (again, xml, styles) = saved(&archive, &doc);
    for (id, left) in [("TOC1", None), ("TOC2", Some(220))] {
        let from = styles
            .find(&format!("w:styleId=\"{id}\""))
            .unwrap_or_else(|| panic!("{id} in {styles}"));
        let style = &styles[from..from + styles[from..].find("</w:style>").expect("its end")];
        assert!(style.contains(r#"<w:basedOn w:val="Normal"/>"#), "{style}");
        assert!(style.contains(r#"<w:next w:val="Normal"/>"#), "{style}");
        assert!(style.contains(r#"<w:uiPriority w:val="39"/>"#), "{style}");
        assert!(style.contains(r#"<w:unhideWhenUsed/>"#), "{style}");
        assert!(style.contains(r#"w:after="100""#), "{style}");
        let step = left.map(|l| format!(r#"w:start="{l}""#));
        let left = left.map(|l| format!(r#"w:left="{l}""#));
        assert_eq!(
            style.contains("<w:ind"),
            left.is_some(),
            "the first level is flush: {style}"
        );
        if let (Some(a), Some(b)) = (step, left) {
            assert!(style.contains(&a) || style.contains(&b), "{style}");
        }
        assert!(xml.contains(&format!(r#"<w:pStyle w:val="{id}"/>"#)));
        assert_eq!(again.styles[id].para.spacing.after_twips, 100);
    }
    /* No look of its own on the entry, only the stop for the number. */
    let entry = &xml[..xml.find("One").expect("the first entry")];
    let ppr = &entry[entry.rfind("<w:pPr>").expect("its properties")..];
    assert!(ppr.contains("<w:tabs>") && !ppr.contains("<w:spacing") && !ppr.contains("<w:ind"));
}

/// Issue #984 — review mode beside the closing mark, saved and reopened.
#[test]
fn the_field_is_closed_after_a_tracked_change_beside_its_end() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let contents = format!(
        "<w:p>{}{CODE}{}<w:r><w:t>Old</w:t></w:r></w:p><w:p>{}<w:r><w:t>Some words</w:t></w:r></w:p>",
        mark("begin"),
        mark("separate"),
        mark("end")
    );
    let (_, archive) = open(&contents);
    let doc = &archive.document;
    let at = |b, o| LogicalPos::new(BlockPath::top(b), o);
    let (who, when) = ("R".to_owned(), "2026-12-24T09:00:00Z".to_owned());
    let typed = doc.tracked_insert_text(at(1, 0), "x", who.clone(), when.clone());
    let taken = typed.tracked_delete_range(at(1, 0), at(1, 1), who.clone(), when.clone());
    let cut = doc.tracked_delete_range(at(1, 0), at(1, 5), who.clone(), when.clone());
    let entry = doc.tracked_delete_range(at(0, 0), at(0, 3), who, when);
    for (what, edited, text) in [
        ("typed", typed.clone(), "xSome words"),
        ("typed and taken back", taken, "Some words"),
        ("rejected", typed.resolve_all_revisions(false), "Some words"),
        ("accepted", typed.resolve_all_revisions(true), "xSome words"),
        ("deleted", cut.clone(), "Some words"),
        ("deleted for good", cut.resolve_all_revisions(true), "words"),
        (
            "its entry gone",
            entry.resolve_all_revisions(true),
            "Some words",
        ),
    ] {
        let (again, _, _) = saved(&archive, &edited);
        let r = &again.toc_regions()[0];
        assert!(r.closed && r.tail_kept, "{what}: {r:?}");
        assert_eq!((r.first, r.last, r.tail_end), (0, 1, 0), "{what}");
        assert_eq!(texts(&again)[1], text, "{what}");
        let (updated, _) = again.regenerate_tocs(PAGE);
        assert_eq!(texts(&updated)[..3], ["One\t1", "Two\t1", text], "{what}");
    }
}

/// Issue #1177 — a field the file never closes: an edit in its paragraph keeps
/// the runs that begin it, like all markup the model does not hold.
#[test]
fn a_field_that_is_never_closed_survives_an_edit() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let before = "<w:r><w:t>See</w:t></w:r><w:proofErr w:type=\"spellStart\"/>";
    let old = "<w:r><w:t>Old</w:t></w:r>";
    let (xml, archive) = open(&format!(
        "<w:p>{before}{}{CODE}{}{old}</w:p>",
        mark("begin"),
        mark("separate")
    ));
    for (at, was, is) in [(1, ">See<", ">SXee<"), (5, ">Old<", ">OlXd<")] {
        let at = LogicalPos::new(BlockPath::top(0), at);
        let edited = archive.document.insert_text(at, "X");
        let bytes = write_docx(&archive, &edited).expect("write");
        assert_eq!(document_xml_of(&bytes), xml.replace(was, is));
    }
}

/// Issue #1171 — a second field over several paragraphs begins at the byte the
/// first one ends at, or both begin at one byte: a letter typed beside them is
/// all that changes.
#[test]
fn two_fields_that_meet_keep_their_order_when_the_paragraph_is_edited() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let begin = |code: &str| {
        let code =
            format!(r#"<w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>"#);
        [mark("begin"), code, mark("separate")].concat()
    };
    let text = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
    let p = |parts: &[String]| format!("<w:p>{}</w:p>", parts.concat());
    let link = |text: &str| {
        format!(r#"<w:hyperlink w:anchor="Here"><w:r><w:t>{text}</w:t></w:r></w:hyperlink>"#)
    };
    let place = r#"<w:bookmarkStart w:id="7" w:name="Here"/><w:bookmarkEnd w:id="7"/>"#;
    let contents = begin(r#"TOC \o &quot;1-3&quot; \h"#);
    let figures = begin(r#"TOC \h \c &quot;Figure&quot;"#);
    let other = begin("INCLUDETEXT a.docx");
    let meets = |between: &str| {
        [
            p(&[contents.clone(), link("Old")]),
            p(&[mark("end"), between.into(), figures.clone(), link("List")]),
            p(&[mark("end")]),
        ]
        .concat()
    };
    let nested = [
        p(&[other, contents.clone(), text("List")]),
        p(&[text("Old"), mark("end"), text("Mine")]),
        p(&[text("Mine"), mark("end")]),
    ];
    let empty = p(&[contents.clone(), mark("end"), text("List")]);
    let two = vec![(0, 1), (1, 2)];
    for (body, block, regions) in [
        (meets(""), 1, two.clone()),
        (meets(place), 1, two),
        (nested.concat(), 0, vec![(0, 1)]),
        (empty, 0, vec![(0, 0)]),
    ] {
        let (xml, archive) = open(&body);
        let doc = &archive.document;
        let of = |doc: &DocumentTree| -> Vec<(u32, u32)> {
            let regions = doc.toc_regions().into_iter();
            regions.map(|r| (r.first, r.last)).collect()
        };
        assert_eq!(of(doc), regions, "{body}");
        let bytes = write_docx(&archive, doc).expect("write");
        assert_eq!(document_xml_of(&bytes), xml, "untouched");
        let at = LogicalPos::new(BlockPath::top(block), 2);
        let typed = doc.insert_text(at, "X");
        let (again, saved_xml, _) = saved(&archive, &typed);
        assert_eq!(saved_xml, xml.replace("List", "LiXst"));
        assert_eq!(of(&again), regions, "{body}");
        let (updated, _) = typed.regenerate_tocs(PAGE);
        let (again, _, _) = saved(&archive, &updated);
        assert_eq!(texts(&again), texts(&updated));
        assert!(!again.regenerate_tocs(PAGE).1, "{body}: up to date");
    }
}
