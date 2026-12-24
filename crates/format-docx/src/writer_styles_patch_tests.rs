//! Issue #371 — `ModifyStyle` patches `styles.xml` instead of regenerating
//! it: the edited style element changes, every other byte (character,
//! table and numbering styles, `<w:latentStyles>`, `<w:docDefaults>`, the
//! unmodeled children of the edited style itself) stays.

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{STYLES_PATCH_XML, styles_patch_docx};
use engine::{Alignment, ParaProperties, SpanStyle};

fn styles_xml_of(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = zip.by_name("word/styles.xml").unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
    s
}

fn open() -> DocxArchive {
    read_docx(&styles_patch_docx()).expect("read fixture")
}

fn save_styles(archive: &DocxArchive, doc: &engine::DocumentTree) -> (Vec<u8>, String) {
    let bytes = write_docx(archive, doc).expect("write");
    let styles = styles_xml_of(&bytes);
    (bytes, styles)
}

/// A run-property change on `Heading 1` rewrites exactly its `<w:sz>` and
/// (issue #801) the one of its linked character style, the same style in
/// Word: the theme fonts, the theme colour, `<w:kern>`, `<w:uiPriority>`,
/// `<w:rsid>`, every other style and `<w:latentStyles>` stay.
#[test]
fn modify_style_rewrites_only_the_edited_child() {
    let archive = open();
    let bigger = SpanStyle {
        font_size: Some(20.0),
        ..Default::default()
    };
    let doc = archive
        .document
        .modify_style("Heading1", None, Some(bigger), None, None);
    let (bytes, out) = save_styles(&archive, &doc);
    assert_eq!(
        STYLES_PATCH_XML.matches(r#"<w:sz w:val="32"/>"#).count(),
        2,
        "Heading 1 and Heading 1 Char"
    );
    assert_eq!(
        out,
        STYLES_PATCH_XML.replace(r#"<w:sz w:val="32"/>"#, r#"<w:sz w:val="40"/>"#)
    );
    let back = read_docx(&bytes).expect("re-read").document;
    assert_eq!(
        back.resolve_style_run_cascade(Some("Heading1")).font_size,
        Some(20.0)
    );
    assert_eq!(
        back.char_styles["Heading1Char"].run.font_size,
        Some(20.0),
        "both halves"
    );
}

/// A paragraph-property change splices the style's `<w:pPr>`; a rename
/// rewrites only `<w:name>`; an untouched document keeps the part.
#[test]
fn ppr_change_and_rename_touch_one_child_each() {
    let archive = open();
    let (_, zero) = save_styles(&archive, &archive.document);
    assert_eq!(zero, STYLES_PATCH_XML, "zero-edit identity");

    let centered = ParaProperties {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    let doc = archive
        .document
        .modify_style("Quote2", Some(centered), None, None, None);
    let (_, out) = save_styles(&archive, &doc);
    assert_eq!(
        out,
        STYLES_PATCH_XML.replacen(
            r#"<w:ind w:left="720"/></w:pPr>"#,
            r#"<w:ind w:left="720"/><w:jc w:val="center"/></w:pPr>"#,
            1
        )
    );

    let doc = archive
        .document
        .modify_style("Quote2", None, None, None, Some("Chapter".into()));
    let (_, out) = save_styles(&archive, &doc);
    assert_eq!(
        out,
        STYLES_PATCH_XML.replacen(
            r#"<w:name w:val="Zitat &amp; Quelle"/>"#,
            r#"<w:name w:val="Chapter"/>"#,
            1
        )
    );
}

/// Issue #1300 — a style the document deleted is cut out, wherever the source
/// has it; nothing else moves.
#[test]
fn a_deleted_style_is_cut_out() {
    let archive = open();
    let mut doc = archive.document.clone();
    doc.styles.remove("Quote2").expect("the fixture has it");
    doc.styles_dirty = true;
    let (bytes, out) = save_styles(&archive, &doc);
    let head = r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Quote2">"#;
    let (before, rest) = STYLES_PATCH_XML.split_once(head).expect("its start");
    let (_, after) = rest.split_once("</w:style>").expect("its end");
    assert_eq!(out, format!("{before}{after}"));
    let back = read_docx(&bytes).expect("re-read").document;
    assert!(!back.styles.contains_key("Quote2"));
}

/// A style the source does not have is appended before `</w:styles>`;
/// nothing else moves.
#[test]
fn a_new_style_is_appended() {
    let archive = open();
    let mut doc = archive.document.clone();
    doc.styles.insert(
        "TOC1".into(),
        engine::ParagraphStyle {
            id: "TOC1".into(),
            name: "toc 1".into(),
            based_on: Some("Normal".into()),
            ..Default::default()
        },
    );
    doc.styles_dirty = true;
    let (_, out) = save_styles(&archive, &doc);
    assert_eq!(
        out,
        STYLES_PATCH_XML.replacen(
            "</w:styles>",
            r#"<w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/><w:basedOn w:val="Normal"/></w:style></w:styles>"#,
            1
        )
    );
}

/// Issue #1375 — a style that was given a language says it beside the ones of
/// its other text, one made here brings its languages along; the kerning beside
/// them and every other byte stay.
#[test]
fn the_languages_of_a_style_are_written() {
    let style = |kind: &str, id: &str, lang: &str| {
        format!(
            r#"<w:style w:type="{kind}" w:customStyle="1" w:styleId="{id}"><w:name w:val="{id}"/><w:rPr>{lang}</w:rPr></w:style>"#
        )
    };
    let own = |bidi: &str| {
        let lang = format!(
            r#"<w:kern w:val="28"/><w:cs/><w:lang w:val="de-DE" w:eastAsia="ja-JP"{bidi}/>"#
        );
        style("paragraph", "Own", &lang)
    };
    let source = crate::test_fixtures::package_with_styles("<w:p/>", "", &own(""));
    let archive = read_docx(&source).expect("read");
    let egypt = SpanStyle {
        lang: Some(Box::new(engine::Lang {
            bidi: Some("ar-EG".into()),
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut doc = archive
        .document
        .modify_style("Own", None, Some(egypt.clone()), None, None);
    let loud = CharacterStyle {
        id: "Loud".into(),
        name: "Loud".into(),
        run: egypt,
        ..Default::default()
    };
    doc.char_styles.insert("Loud".into(), loud);
    let (bytes, out) = save_styles(&archive, &doc);
    let bidi = r#" w:bidi="ar-EG""#;
    let fresh = style("character", "Loud", &format!("<w:lang{bidi}/>"));
    let expected = styles_xml_of(&source).replace(&own(""), &(own(bidi) + &fresh));
    assert_eq!(out, expected);
    let back = read_docx(&bytes).expect("re-read").document;
    assert_eq!(back.styles["Own"].run.lang, doc.styles["Own"].run.lang);
    assert_eq!(back.char_styles["Loud"].run, doc.char_styles["Loud"].run);
}

/// Issue #658 — the reader keeps each paragraph style's user-interface
/// children (`<w:uiPriority>`, `<w:qFormat>`, `<w:semiHidden>`,
/// `<w:unhideWhenUsed>`, `<w:hidden>`) on the engine model; a style the
/// writer builds from the table spells them back in CT_Style order, and a
/// source style the patch leaves alone keeps its own bytes.
#[test]
fn gallery_children_are_read_and_written_back() {
    let archive = open();
    let styles = &archive.document.styles;
    assert_eq!(
        styles["Heading1"].gallery,
        engine::StyleGallery {
            ui_priority: Some(9),
            q_format: true,
            ..Default::default()
        }
    );
    assert!(styles["Normal"].gallery.q_format);
    assert_eq!(styles["Normal"].gallery.ui_priority, None);
    assert!(
        styles["Quote2"].gallery.is_unset(),
        "a custom style without them"
    );

    /* A style built from the table (an engine-authored package). */
    let mut doc = engine::DocumentTree::from_text("x");
    doc.styles.insert(
        "Caption".into(),
        engine::ParagraphStyle {
            id: "Caption".into(),
            name: "caption".into(),
            next: Some("Normal".into()),
            gallery: engine::StyleGallery {
                ui_priority: Some(35),
                q_format: true,
                semi_hidden: true,
                unhide_when_used: true,
                hidden: false,
            },
            ..Default::default()
        },
    );
    let xml = String::from_utf8(build_styles_xml(&doc)).unwrap();
    assert!(
        xml.contains(
            r#"<w:next w:val="Normal"/><w:uiPriority w:val="35"/><w:semiHidden/><w:unhideWhenUsed/><w:qFormat/>"#
        ),
        "{xml}"
    );
    let reread = crate::parts::styles::parse_styles_xml(xml.as_bytes()).unwrap();
    assert_eq!(
        reread.by_id["Caption"].gallery,
        doc.styles["Caption"].gallery
    );

    /* An untouched source style keeps its bytes (no duplicate children). */
    let mut edited = archive.document.modify_style(
        "Heading1",
        None,
        Some(SpanStyle {
            font_size: Some(20.0),
            ..Default::default()
        }),
        None,
        None,
    );
    edited.styles_dirty = true;
    let (_, out) = save_styles(&archive, &edited);
    assert_eq!(out.matches("<w:uiPriority w:val=\"9\"/>").count(), 2);
    assert_eq!(out.matches("<w:qFormat/>").count(), 2);
}
