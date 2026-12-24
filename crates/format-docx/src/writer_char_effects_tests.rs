//! Issues #857 / #855 — hidden text and the character spacing, scale and
//! position through a read → edit → write cycle: read into the model from a
//! run and from both kinds of style, written back from it, everything next to
//! them kept.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, CharAdvanced, LogicalPos};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Secret"><w:name w:val="Secret"/><w:basedOn w:val="Normal"/><w:rPr><w:vanish/><w:spacing w:val="20"/></w:rPr></w:style><w:style w:type="character" w:styleId="Gone"><w:name w:val="Gone"/><w:rPr><w:vanish/></w:rPr></w:style></w:styles>"#;

fn open(body: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read fixture");
    (xml, archive)
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    document_xml_of(&write_docx(archive, doc).expect("write"))
}

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset as u32)
}

/// What a reader of the document sees.
fn shown(doc: &DocumentTree) -> Vec<String> {
    let doc = doc.without_hidden_text();
    let texts = doc.blocks.iter().filter_map(|b| b.as_paragraph());
    texts.map(|p| p.text.clone()).collect()
}

#[test]
fn a_run_a_character_style_and_a_paragraph_style_hide_text() {
    let (xml, archive) = open(
        r#"<w:p><w:r><w:t>one</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t></w:r><w:r><w:rPr><w:vanish w:val="0"/></w:rPr><w:t>two</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rStyle w:val="Gone"/></w:rPr><w:t>secret</w:t></w:r><w:r><w:t>three</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Secret"/></w:pPr><w:r><w:t>secret</w:t></w:r><w:r><w:rPr><w:vanish w:val="false"/></w:rPr><w:t>four</w:t></w:r></w:p>"#,
    );
    assert_eq!(shown(&archive.document), ["onetwo", "three", "four"]);
    assert_eq!(saved(&archive, &archive.document), xml);
    let words = archive.document.to_plain_text();
    assert!(!words.contains("secret"), "{words}");
}

#[test]
fn typing_in_a_paragraph_with_hidden_text_only_inserts() {
    let (xml, archive) = open(
        r#"<w:p><w:r><w:t>one</w:t></w:r><w:r><w:rPr><w:b/><w:vanish/><w:sz w:val="40"/></w:rPr><w:t>secret</w:t></w:r><w:r><w:t>two</w:t></w:r></w:p>"#,
    );
    let doc = archive.document.insert_text(at(0, 12), "X");
    assert_eq!(saved(&archive, &doc), xml.replace("two<", "twoX<"));
}

#[test]
fn hiding_and_showing_a_range_writes_and_drops_vanish() {
    let (_, archive) = open(r#"<w:p><w:r><w:t>one two</w:t></w:r></w:p>"#);
    let hide = |on| SpanStyle {
        vanish: Some(on),
        ..SpanStyle::default()
    };
    let hidden = archive.document.apply_style(at(0, 0), at(0, 3), hide(true));
    let xml = saved(&archive, &hidden);
    assert!(xml.contains("<w:rPr><w:vanish/></w:rPr>"), "{xml}");
    let bytes = write_docx(&archive, &hidden).expect("write");
    assert_eq!(
        shown(&read_docx(&bytes).expect("reread").document),
        [" two"]
    );
    let back = hidden.apply_style(at(0, 0), at(0, 7), hide(false));
    let xml = saved(&archive, &back);
    assert!(!xml.contains("<w:vanish/>"), "{xml}");
}

/// Two neighbours of `<w:vanish>` that hide nothing in print stay what they
/// were: transported.
#[test]
fn web_hidden_and_spec_vanish_are_kept_and_hide_nothing() {
    let rpr = r#"<w:rPr><w:webHidden/><w:specVanish/></w:rPr>"#;
    let (_, archive) = open(&format!(
        r#"<w:p><w:r>{rpr}<w:t>web</w:t></w:r><w:r><w:t>end</w:t></w:r></w:p>"#
    ));
    assert_eq!(shown(&archive.document), ["webend"]);
    let doc = archive.document.insert_text(at(0, 6), "X");
    let xml = saved(&archive, &doc);
    assert!(xml.contains("<w:webHidden/>"), "{xml}");
    assert!(xml.contains("<w:specVanish/>"), "{xml}");
}

fn advanced(doc: &DocumentTree, block: u32) -> CharAdvanced {
    doc.nth_paragraph(block).unwrap().style_at(0).advanced
}

#[test]
fn spacing_scale_and_position_are_read_and_written_from_the_model() {
    let rpr = r#"<w:rPr><w:b/><w:spacing w:val="-15"/><w:w w:val="150"/><w:kern w:val="28"/><w:position w:val="-12"/><w:sz w:val="40"/><w:em w:val="dot"/></w:rPr>"#;
    let (xml, archive) = open(&format!(r#"<w:p><w:r>{rpr}<w:t>wide</w:t></w:r></w:p>"#));
    let want = CharAdvanced {
        spacing_twips: Some(-15),
        scale_pct: Some(150),
        position_half_pt: Some(-12),
    };
    assert_eq!(advanced(&archive.document, 0), want);
    assert_eq!(saved(&archive, &archive.document), xml);
    // An edit only inserts; what is not modelled rides along.
    let doc = archive.document.insert_text(at(0, 4), "X");
    assert_eq!(saved(&archive, &doc), xml.replace("wide<", "wideX<"));

    // Taken back to Word's normal: nothing is left of it (issue #1199).
    let normal = SpanStyle {
        advanced: CharAdvanced {
            spacing_twips: Some(0),
            scale_pct: Some(100),
            position_half_pt: Some(0),
        },
        ..SpanStyle::default()
    };
    let doc = archive.document.apply_style(at(0, 0), at(0, 4), normal);
    let without = [
        r#"<w:spacing w:val="-15"/>"#,
        r#"<w:w w:val="150"/>"#,
        r#"<w:position w:val="-12"/>"#,
    ]
    .iter()
    .fold(xml, |xml, value| xml.replace(value, ""));
    assert_eq!(saved(&archive, &doc), without);
}

#[test]
fn a_spacing_beyond_words_range_is_held_inside_it() {
    let body = |rpr: &str| format!(r#"<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>x</w:t></w:r></w:p>"#);
    let of = |rpr: &str| advanced(&open(&body(rpr)).1.document, 0);
    let far =
        of(r#"<w:spacing w:val="99999999999"/><w:w w:val="1"/><w:position w:val="-99999999999"/>"#);
    assert_eq!(far.spacing_twips, Some(31_680));
    assert_eq!(far.scale_pct, Some(1));
    assert_eq!(far.position_half_pt, Some(-3_168));
    // Lengths with a unit (the strict family) and a percent sign.
    let strict = of(r#"<w:spacing w:val="1.5pt"/><w:w w:val="80%"/><w:position w:val="3pt"/>"#);
    assert_eq!(strict.spacing_twips, Some(30));
    assert_eq!(strict.scale_pct, Some(80));
    assert_eq!(strict.position_half_pt, Some(6));
    // Not a number: as if it were not there.
    let none = of(r#"<w:spacing w:val="wide"/><w:w w:val="NaN"/><w:position/>"#);
    assert_eq!(none, CharAdvanced::default());
}

/// Issue #1039, measured in Word for the web: a width of 0 or of more than
/// 600 % shows the letters at their own width, 1 and 600 are applied. The file
/// keeps what it said, through an edit and a change of the same run's
/// formatting too.
#[test]
fn a_character_width_out_of_range_says_nothing_and_stays_in_the_file() {
    for (val, want) in [
        ("0", None),
        ("1", Some(1)),
        ("33", Some(33)),
        ("600", Some(600)),
        ("601", None),
        ("1000", None),
        ("-50", None),
    ] {
        let width = format!(r#"<w:w w:val="{val}"/>"#);
        let body = format!(r#"<w:p><w:r><w:rPr>{width}</w:rPr><w:t>wide</w:t></w:r></w:p>"#);
        let (xml, archive) = open(&body);
        let doc = &archive.document;
        assert_eq!(advanced(doc, 0).scale_pct, want, "{val}");
        assert_eq!(saved(&archive, doc), xml, "{val}");
        let typed = saved(&archive, &doc.insert_text(at(0, 4), "X"));
        assert_eq!(typed, xml.replace("wide<", "wideX<"), "{val}");
        let bold = SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        };
        let bolded = saved(&archive, &doc.apply_style(at(0, 0), at(0, 4), bold));
        assert!(bolded.contains(&width), "{val}: {bolded}");
        assert!(bolded.contains("<w:b/>"), "{val}: {bolded}");
    }
}

#[test]
fn a_style_carries_them_and_a_run_overrides_it() {
    let (_, archive) = open(
        r#"<w:p><w:pPr><w:pStyle w:val="Secret"/></w:pPr><w:r><w:rPr><w:spacing w:val="0"/></w:rPr><w:t>x</w:t></w:r></w:p>"#,
    );
    let doc = &archive.document;
    let style = &doc.styles["Secret"].run;
    assert_eq!(style.advanced.spacing_twips, Some(20));
    assert_eq!(style.vanish, Some(true));
    assert_eq!(advanced(doc, 0).spacing_twips, Some(0));
}
