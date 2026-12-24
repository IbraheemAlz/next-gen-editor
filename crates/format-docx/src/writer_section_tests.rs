//! Issue #102 — a changed section keeps what its `<w:sectPr>` says beside the
//! change.

use engine::{ColumnSpec, HeaderFooterRefs, SectionType};

use super::*;

const GRID: &str = "<w:vAlign w:val=\"center\"/> <w:docGrid w:linePitch=\"360\"/>";

/// The section `src` says, read as a document's is.
fn read(src: &str) -> SectionProps {
    SectionProps {
        source_xml: Some(src.as_bytes().to_vec()),
        ..parse_sect_pr_fragment(src.as_bytes(), PageGeometry::a4())
    }
}

/// `src` as written after `edit`.
fn edited(src: &str, edit: impl Fn(&mut SectionProps)) -> String {
    let mut props = read(src);
    edit(&mut props);
    let mut out = String::new();
    emit_sect_pr(&props, &mut out);
    out
}

#[test]
fn only_what_changed_is_written_anew() {
    let open = "<w:sectPr w:rsidR=\"00A1\">\n  <w:headerReference w:type=\"default\" r:id=\"a\"/>";
    let size = "<w:pgSz w:h=\"16838\" w:w=\"11906\" w:code=\"9\"/>";
    let margins = "<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
w:header=\"708\" w:footer=\"708\"/>";
    let rest = format!("<w:paperSrc w:first=\"7\"/><w:cols w:space=\"708\"/>{GRID}");
    let src = format!("{open}{size}{margins}{rest}</w:sectPr>");
    assert_eq!(edited(&src, |_| ()), src);
    /* A margin: that element alone. */
    let narrow = margins.replace("w:left=\"1440\"", "w:left=\"720\"");
    assert_eq!(
        edited(&src, |s| s.geometry.margin_left = 36.0),
        format!("{open}{size}{narrow}{rest}</w:sectPr>")
    );
    /* The page turned: it is still the same paper. */
    let turned = "<w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\" w:code=\"9\"/>";
    let turn = |s: &mut SectionProps| {
        let g = &mut s.geometry;
        std::mem::swap(&mut g.width, &mut g.height);
    };
    assert_eq!(
        edited(&src, turn),
        format!("{open}{turned}{margins}{rest}</w:sectPr>")
    );
    /* What was not there goes to its place. */
    let two = rest.replace("<w:cols ", "<w:cols w:num=\"2\" ");
    let two = two.replace("<w:docGrid", "<w:bidi/><w:docGrid");
    let columns = |s: &mut SectionProps| {
        s.columns = ColumnSpec::equal(2, 35.4);
        s.bidi = true;
        s.section_type = SectionType::Continuous;
    };
    let kind = "<w:type w:val=\"continuous\"/>";
    let got = edited(&src, columns);
    let want = format!("{open}{kind}{size}{margins}{two}</w:sectPr>");
    assert_eq!(got.replace("> <", "><"), want.replace("> <", "><"));
}

#[test]
fn only_the_references_change() {
    let new = |s: &mut SectionProps| {
        s.header_refs = HeaderFooterRefs {
            first: Some("new".into()),
            ..HeaderFooterRefs::default()
        };
        s.footer_refs = HeaderFooterRefs::default();
    };
    let rest = format!("<w:pgSz w:w=\"11906\"/>{GRID}");
    let open = "<w:sectPr w:rsidR=\"00A1\">";
    let one = "<w:headerReference w:type=\"first\" r:id=\"new\"/>";
    for old in [
        "",
        "<w:headerReference w:type=\"default\" r:id=\"a\"/>",
        "<w:headerReference r:id=\"a\"></w:headerReference><w:footerReference r:id=\"b\"/>",
        "<w:headerReference w:type=\"first\" r:id=\"a\"/>",
    ] {
        let src = format!("{open}{old}{rest}</w:sectPr>");
        assert_eq!(edited(&src, new), format!("{open}{one}{rest}</w:sectPr>"));
    }
}

/// What a section leaves out is a page of Word's own default size: one whose
/// page is set here says all of it.
#[test]
fn whoever_changes_the_page_states_all_of_it() {
    let src = format!("<w:sectPr w:rsidR=\"00A1\">{GRID}</w:sectPr>");
    let xml = edited(&src, |s| s.geometry.margin_left = 36.0);
    assert!(xml.starts_with(
        "<w:sectPr w:rsidR=\"00A1\"><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top="
    ));
    assert!(xml.ends_with(&src["<w:sectPr w:rsidR=\"00A1\">".len()..]));
    /* Another change leaves that to Word, as it was. */
    let xml = edited(&src, |s| s.title_pg = true);
    assert!(!xml.contains("w:pgSz") && xml.contains("<w:titlePg/>"));
    let one = edited("<w:sectPr/>", |s| s.title_pg = true);
    assert_eq!(one, "<w:sectPr><w:titlePg/></w:sectPr>");
}

#[test]
fn what_cannot_be_taken_apart_is_written_whole() {
    let whole = |src: &str| {
        let mut props = read(src);
        props.title_pg = true;
        let mut out = String::new();
        emit_sect_pr(&props, &mut out);
        out == generated(&props)
    };
    assert!(whole(
        "<w:sectPr><!-- odd --><w:cols w:space=\"708\"/></w:sectPr>"
    ));
    assert!(whole("<w:sectPr>text</w:sectPr>"));
    assert!(whole(""));
    /* A child given twice: the last one counts, the first is compared. */
    let twice = "<w:sectPr><w:titlePg/><w:bidi/><w:titlePg w:val=\"0\"/></w:sectPr>";
    assert!(whole(twice));
    assert!(!whole("<w:sectPr><w:bidi/></w:sectPr>"));
}
