//! Issues #932 / #1016 — what the reader makes of a file that does not say
//! how it looks, and Word's own definitions of its styles.

use crate::test_fixtures::{docx_with_body, docx_with_styles};
use crate::{build_minimal_docx, read_docx, write_docx};
use engine::builtin_styles::builtin_paragraph_style;
use engine::{DocumentTree, FontFamily, LineHeight, SpanStyle};

const BODY: &str = "<w:p><w:r><w:t>text</w:t></w:r></w:p>";

fn read(bytes: &[u8]) -> DocumentTree {
    read_docx(bytes).expect("read").document
}

fn run(doc: &DocumentTree) -> SpanStyle {
    let p = doc.nth_paragraph(0).expect("a paragraph");
    doc.resolve_text_style(p.style_id.as_deref(), None)
}

fn family(name: &str) -> Option<FontFamily> {
    FontFamily::from_display_name(name)
}

/// Word's 10 pt Times New Roman for what a styles part leaves open, each of
/// the two scripts on its own; its paragraphs are single and close.
#[test]
fn a_styles_part_that_says_nothing_means_words_defaults() {
    let sized = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Verdana" w:hAnsi="Verdana"/><w:sz w:val="26"/></w:rPr></w:rPrDefault></w:docDefaults>"#;
    let empty = "<w:docDefaults><w:rPrDefault/><w:pPrDefault/></w:docDefaults>";
    for (styles, latin, size) in [
        ("", "Times New Roman", 10.0),
        (empty, "Times New Roman", 10.0),
        (sized, "Verdana", 13.0),
    ] {
        let bytes = docx_with_styles(BODY, styles);
        let archive = read_docx(&bytes).expect("read");
        let got = run(&archive.document);
        assert_eq!(got.font_family, family(latin), "{styles}");
        assert_eq!(got.font_family_cs, family("Times New Roman"), "{styles}");
        assert_eq!((got.font_size, got.font_size_cs), (Some(size), Some(10.0)));
        let p = archive.document.nth_paragraph(0).unwrap();
        assert_eq!(p.props.line_height, None);
        assert_eq!(p.props.spacing.after_twips, 0);
        /* What the file means is not an edit of it. */
        let saved = write_docx(&archive, &archive.document).expect("write");
        let again = read_docx(&saved).expect("read");
        assert_eq!(again.other_entries, archive.other_entries);
    }
}

/// Without a styles part a file has the look of Word's own new document.
#[test]
fn a_file_without_a_styles_part_has_words_new_look() {
    let doc = read(&docx_with_body(BODY));
    let got = run(&doc);
    assert_eq!(got.font_family, family("Calibri"));
    assert_eq!((got.font_size, got.font_size_cs), (Some(12.0), Some(12.0)));
    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.props.line_height, Some(LineHeight::Auto { twips: 278 }));
    assert_eq!(p.props.spacing.after_twips, 160);
}

/// A new document's look goes into the file and comes back out of it.
#[test]
fn a_new_document_keeps_its_look_through_a_save() {
    let new = DocumentTree::new_document();
    let back = read(&build_minimal_docx(&new).expect("write"));
    /* (The bag holds the bytes the writer spells the language with.) */
    let mut said = run(&new);
    said.grab_bag = None;
    assert_eq!(run(&back), said);
    let (p, q) = (
        back.nth_paragraph(0).unwrap(),
        new.nth_paragraph(0).unwrap(),
    );
    assert_eq!(p.props, q.props);
    assert_eq!(p.direct_overrides, q.direct_overrides, "nothing is baked");
    assert!(back.styles["Normal"].is_default);
}

/// Word for the web's own definitions, as it saves them (2026-12-24, theme
/// fonts and colours left out): the built-ins we add are these. Word writes
/// `<w:pPr>` BEHIND `<w:rPr>` there, so both orders are read.
#[test]
fn the_built_in_styles_are_words() {
    const DEFINITIONS: &str = concat!(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Title"><w:uiPriority w:val="10"/><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr><w:pPr><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="NoSpacing"><w:uiPriority w:val="1"/><w:name w:val="No Spacing"/><w:qFormat/><w:pPr><w:spacing w:after="0"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:uiPriority w:val="9"/><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:color w:val="0F4761"/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr><w:pPr><w:keepNext w:val="1"/><w:keepLines w:val="1"/><w:spacing w:before="360" w:after="80"/><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Quote"><w:uiPriority w:val="29"/><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:i w:val="1"/><w:iCs w:val="1"/><w:color w:val="404040"/></w:rPr><w:pPr><w:spacing w:before="160"/><w:jc w:val="center"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="IntenseQuote"><w:uiPriority w:val="30"/><w:name w:val="Intense Quote"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:i w:val="1"/><w:iCs w:val="1"/><w:color w:val="0F4761"/></w:rPr><w:pPr><w:spacing w:before="360" w:after="360"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:uiPriority w:val="34"/><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing/><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>"#,
    );
    let doc = read(&docx_with_styles(BODY, DEFINITIONS));
    for id in [
        "Title",
        "NoSpacing",
        "Heading1",
        "Quote",
        "IntenseQuote",
        "ListParagraph",
    ] {
        let word = &doc.styles[id];
        let mut ours = builtin_paragraph_style(id, "Normal").expect(id);
        /* Ours keeps the half point the desktop program condenses it by. */
        ours.run.advanced = Default::default();
        assert_eq!(ours.para, word.para, "{id}");
        assert_eq!(ours.run, word.run, "{id}");
        assert_eq!(ours.based_on, word.based_on, "{id}");
        assert_eq!(ours.next, word.next, "{id}");
        assert_eq!(ours.gallery.ui_priority, word.gallery.ui_priority, "{id}");
        assert_eq!(ours.gallery.q_format, word.gallery.q_format, "{id}");
    }
}
