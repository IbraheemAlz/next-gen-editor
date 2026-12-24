//! Issue #102 — a section whose page setup, type or headers changed keeps
//! everything else its source `<w:sectPr>` says: the line grid, the paper
//! tray, the vertical alignment of a cover page (#1080), a tracked section
//! change and whatever the model does not know.

use super::ppr_splice::splice_sect_pr;
use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, ColumnSpec, LogicalPos, PageGeometry, SectionType};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

fn document(sect_pr: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w:body><w:p><w:pPr>{sect_pr}</w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>{sect_pr}</w:body></w:document>"#
    )
}

/// A cover page as Word writes one, with everything our model does not hold.
const COVER: &str = concat!(
    r#"<w:sectPr w:rsidR="00B2" w:rsidSect="00E6"><w:footnotePr><w:numFmt w:val="lowerRoman"/></w:footnotePr>"#,
    r#"<w:pgSz w:w="11906" w:h="16838" w:code="9"/>"#,
    r#"<w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="708" w:footer="708" w:gutter="0"/>"#,
    r#"<w:paperSrc w:first="7" w:other="7"/>"#,
    r#"<w:pgBorders w:offsetFrom="page"><w:top w:val="single" w:sz="4" w:space="24" w:color="auto"/></w:pgBorders>"#,
    r#"<w:lnNumType w:countBy="5" w:restart="continuous"/><w:pgNumType w:start="3" w:chapStyle="1"/>"#,
    r#"<w:cols w:space="708"/><w15:footnoteColumns w:val="2"/><w:formProt w:val="0"/><w:vAlign w:val="center"/>"#,
    r#"<w:noEndnote/><w:textDirection w:val="lrTb"/><w:docGrid w:type="lines" w:linePitch="312"/>"#,
    r#"<w:sectPrChange w:id="7" w:author="A" w:date="2026-01-02T03:04:05Z"><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:sectPrChange></w:sectPr>"#,
);

fn edited(sect_pr: &str, edit: impl Fn(&DocumentTree) -> DocumentTree) -> String {
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &document(sect_pr))).expect("read");
    let same = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(
        document_xml_of(&same),
        document(sect_pr),
        "a zero-edit save"
    );
    let bytes = write_docx(&archive, &edit(&archive.document)).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    document_xml_of(&bytes)
}

/// The body's last section and the marker paragraph's.
fn both(edit: impl Fn(&mut engine::SectionProps)) -> impl Fn(&DocumentTree) -> DocumentTree {
    move |doc| {
        let mut next = doc.clone();
        edit(&mut next.body_section);
        let mut p = next.blocks[0].as_paragraph().expect("paragraph").clone();
        let mut section = p.section_end.as_deref().expect("marker").clone();
        edit(&mut section);
        p.section_end = Some(Box::new(section));
        p.dirty = true;
        next.blocks.set(0, engine::Block::Paragraph(p));
        next
    }
}

#[test]
fn a_turned_page_says_so_and_nothing_else_changes() {
    let turned = edited(
        COVER,
        both(|s| std::mem::swap(&mut s.geometry.width, &mut s.geometry.height)),
    );
    let want = COVER.replace(
        r#"<w:pgSz w:w="11906" w:h="16838" w:code="9"/>"#,
        r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape" w:code="9"/>"#,
    );
    /* The marker's record of the tracked section change is a second one with
    the same id: it gets its own. */
    let marker = want.replace(r#"w:id="7""#, r#"w:id="8""#);
    assert_eq!(
        turned,
        document("SECTION")
            .replacen("SECTION", &marker, 1)
            .replacen("SECTION", &want, 1)
    );
}

#[test]
fn another_paper_is_not_the_printers_paper_any_more() {
    let legal = edited(
        COVER,
        both(|s| (s.geometry.width, s.geometry.height) = (612.0, 1008.0)),
    );
    assert!(
        legal.contains(r#"<w:pgSz w:w="12240" w:h="20160"/>"#),
        "{legal}"
    );
    assert_eq!(legal.matches("<w:docGrid").count(), 2);
}

/// One child each: what it says is new, its neighbours keep their bytes.
#[test]
fn a_changed_child_leaves_its_neighbours_alone() {
    type Edit = fn(&mut engine::SectionProps);
    let cases: [(Edit, &str, &str); 6] = [
        /* A margin; the empty gutter stays spelled out. */
        (
            |s| s.geometry.margin_left = 36.0,
            r#"w:left="1800""#,
            r#"w:left="720""#,
        ),
        (
            |s| s.columns = ColumnSpec::equal(2, 36.0),
            r#"<w:cols w:space="708"/>"#,
            r#"<w:cols w:num="2" w:space="720"/>"#,
        ),
        /* New children land in the schema's sequence, whatever stands
        between them. */
        (
            |s| s.title_pg = true,
            r#"<w:textDirection"#,
            r#"<w:titlePg/><w:textDirection"#,
        ),
        (|s| s.bidi = true, r#"<w:docGrid"#, r#"<w:bidi/><w:docGrid"#),
        (
            |s| s.section_type = SectionType::Continuous,
            r#"<w:pgSz"#,
            r#"<w:type w:val="continuous"/><w:pgSz"#,
        ),
        /* The chapter numbers in front of the page number stay. */
        (
            |s| s.page_num.start = Some(9),
            r#"<w:pgNumType w:start="3" w:chapStyle="1"/>"#,
            r#"<w:pgNumType w:start="9" w:chapStyle="1"/>"#,
        ),
    ];
    for (edit, was, is) in cases {
        let bare = COVER.replace(
            &COVER
                [COVER.find("<w:sectPrChange").unwrap()..COVER.find("</w:sectPrChange>").unwrap()],
            "",
        );
        let bare = bare.replace("</w:sectPrChange>", "");
        let out = edited(&bare, both(edit));
        assert_eq!(out, document(&bare.replacen(was, is, 1)), "{is}");
    }
}

/// Issue #998 — a margin between two twips is written rounded, and that is
/// no reason to write the rest of the section anew.
#[test]
fn a_margin_between_two_twips_keeps_the_rest() {
    let out = edited(COVER, both(|s| s.geometry.margin_top = 23.76));
    assert!(out.contains(r#"w:top="475""#), "{out}");
    assert_eq!(out.matches("<w:docGrid").count(), 2);
}

/// A section that never said its page or its margins says both once one of
/// them changed: Word fills in the other its own way.
#[test]
fn a_page_that_changed_says_its_size_and_its_margins() {
    let silent = r#"<w:sectPr w:rsidR="00B2"><w:docGrid w:linePitch="360"/></w:sectPr>"#;
    let out = edited(silent, both(|s| s.geometry.margin_top = 36.0));
    let a4 = PageGeometry::a4();
    let tw = |pt: f32| (pt * 20.0).round() as i64;
    let want = format!(
        r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="{}" w:h="{}"/><w:pgMar w:top="720" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/><w:docGrid w:linePitch="360"/></w:sectPr>"#,
        tw(a4.width),
        tw(a4.height),
        tw(a4.margin_right),
        tw(a4.margin_bottom),
        tw(a4.margin_left),
        tw(a4.header_offset),
        tw(a4.footer_offset),
    );
    assert_eq!(out, document(&want));
    /* Columns are no page. */
    let out = edited(silent, both(|s| s.columns = ColumnSpec::equal(2, 36.0)));
    let want = silent.replace(
        "<w:docGrid",
        r#"<w:cols w:num="2" w:space="720"/><w:docGrid"#,
    );
    assert_eq!(out, document(&want));
}

/// Both halves of a section with a break in it keep what the model does not
/// know.
#[test]
fn a_section_break_leaves_both_halves_their_line_grid() {
    let plain = r#"<w:sectPr w:rsidR="00B2"><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:vAlign w:val="center"/><w:docGrid w:linePitch="360"/></w:sectPr>"#;
    let out = edited(plain, |doc| {
        doc.insert_section_break_at(
            LogicalPos::new(BlockPath::top(1), 1),
            SectionType::Continuous,
        )
    });
    assert_eq!(out.matches(r#"<w:docGrid w:linePitch="360"/>"#).count(), 3);
    assert_eq!(out.matches(r#"<w:vAlign w:val="center"/>"#).count(), 3);
    assert_eq!(out.matches(r#"<w:type w:val="continuous"/>"#).count(), 1);
}

const NEW: &str = "<w:headerReference w:type=\"first\" r:id=\"new\"/>";

fn with_reference(src: &str, was: &[&str], is: &[&str]) -> Option<String> {
    let rank =
        |xml: &str| crate::schema::ct_sectpr::sect_pr_child_rank(fragment_qname(xml.as_bytes()));
    let list = |xml: &[&str]| -> Vec<(u16, String)> {
        xml.iter().map(|x| (rank(x), x.to_string())).collect()
    };
    splice_sect_pr(src, &list(was), &list(is))
}

/// The header and footer references of a section are its own: a new one goes
/// in front, one that went is gone, the others keep their bytes.
#[test]
fn only_the_references_change() {
    let rest = "<w:pgSz w:w=\"11906\"/> <w:vAlign w:val=\"center\"/>\
<w:sectPrChange w:id=\"1\"><w:sectPr><w:headerReference r:id=\"old\"/></w:sectPr></w:sectPrChange>";
    let open = "<w:sectPr w:rsidR=\"00A1\">";
    let a = "<w:headerReference w:type=\"default\" r:id=\"a\"/>";
    let b = "<w:footerReference w:type=\"default\" r:id=\"b\"/>";
    let src = |refs: &str| format!("{open}{refs}{rest}</w:sectPr>");
    assert_eq!(with_reference(&src(""), &[], &[NEW]), Some(src(NEW)));
    /* A role the source leaves out is the default one. */
    let spelled =
        "<w:headerReference r:id=\"a\"></w:headerReference><w:footerReference r:id=\"b\"/>";
    assert_eq!(
        with_reference(&src(spelled), &[a, b], &[a, NEW, b]),
        Some(src(&format!(
            "<w:headerReference r:id=\"a\"></w:headerReference>{NEW}<w:footerReference r:id=\"b\"/>"
        )))
    );
    assert_eq!(
        with_reference(&src(spelled), &[a, b], &[b]),
        Some(src("<w:footerReference r:id=\"b\"/>"))
    );
    assert_eq!(with_reference(&src(spelled), &[a, b], &[]), Some(src("")));
    let c = "<w:headerReference w:type=\"default\" r:id=\"c\"/>";
    assert_eq!(
        with_reference(&src(a), &[a], &[c]),
        Some(src(c)),
        "another part in the same role"
    );
}

/// Issue #1295 - an element that says nothing gets what changed and no page
/// size beside it.
#[test]
fn an_empty_element_gets_what_changed() {
    let page = "<w:pgSz w:w=\"11906\" w:h=\"16838\"/>";
    for (src, open) in [
        ("<w:sectPr/>", "<w:sectPr>"),
        ("<w:sectPr w:rsidR=\"1\"/>", "<w:sectPr w:rsidR=\"1\">"),
        ("<w:sectPr></w:sectPr>", "<w:sectPr>"),
    ] {
        assert_eq!(
            with_reference(src, &[page], &[NEW, page]),
            Some(format!("{open}{NEW}</w:sectPr>")),
            "{src}"
        );
    }
}

#[test]
fn a_broken_element_is_written_anew() {
    for src in ["<w:sectPr><w:pgSz></w:sectPr>", ""] {
        assert_eq!(with_reference(src, &[], &[NEW]), None, "{src}");
    }
}

/// Two references of one role, which no schema allows: the reader takes the
/// last, so the splice would leave the old one in charge. The section is
/// written anew instead.
#[test]
fn a_splice_that_would_read_back_differently_is_not_used() {
    let twice = concat!(
        r#"<w:sectPr><w:headerReference w:type="default" r:id="a"/><w:headerReference w:type="default" r:id="b"/>"#,
        r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708"/></w:sectPr>"#,
    );
    let out = edited(
        twice,
        both(|s| s.header_refs.default = Some("c".to_string())),
    );
    assert_eq!(out.matches("<w:headerReference").count(), 2, "{out}");
    assert_eq!(out.matches(r#"r:id="c""#).count(), 2, "{out}");
}
