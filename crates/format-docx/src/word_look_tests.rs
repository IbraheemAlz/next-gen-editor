//! Issues #932 / #1016 — what the reader makes of a file that does not say
//! how it looks, and Word's own definitions of its styles.

use crate::test_fixtures::{
    docx_with_body, docx_with_styles, theme_settings_xml, with_theme_parts, word_default_theme_xml,
};
use crate::{build_minimal_docx, read_docx, write_docx};
use engine::builtin_styles::builtin_paragraph_style;
use engine::{BlockPath, DocumentTree, FontFamily, LineHeight, LogicalPos, SpanStyle};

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

/// Word for the web's own definitions, as it saves them (2026-12-24; without
/// the font names and the `FF` tints that repeat what the theme says, and with
/// `majorHAnsi`, as the desktop program writes it, for its `majorAscii`): the
/// built-ins we add are these (issue #795: theme fonts and colours, too). Word
/// writes `<w:pPr>` BEHIND `<w:rPr>` there, so both orders are read.
#[test]
fn the_built_in_styles_are_words() {
    const DEFINITIONS: &str = concat!(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Title"><w:uiPriority w:val="10"/><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:cstheme="majorBidi"/><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr><w:pPr><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Subtitle"><w:uiPriority w:val="11"/><w:name w:val="Subtitle"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:rFonts w:eastAsiaTheme="majorEastAsia" w:cstheme="majorBidi"/><w:color w:val="595959" w:themeColor="text1" w:themeTint="A6"/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="NoSpacing"><w:uiPriority w:val="1"/><w:name w:val="No Spacing"/><w:qFormat/><w:pPr><w:spacing w:after="0"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:uiPriority w:val="9"/><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:cstheme="majorBidi"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr><w:pPr><w:keepNext w:val="1"/><w:keepLines w:val="1"/><w:spacing w:before="360" w:after="80"/><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:uiPriority w:val="9"/><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:unhideWhenUsed/><w:qFormat/><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:cstheme="majorBidi"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr><w:pPr><w:keepNext w:val="1"/><w:keepLines w:val="1"/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading3"><w:uiPriority w:val="9"/><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:unhideWhenUsed/><w:qFormat/><w:rPr><w:rFonts w:eastAsiaTheme="majorEastAsia" w:cstheme="majorBidi"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr><w:pPr><w:keepNext w:val="1"/><w:keepLines w:val="1"/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="2"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Quote"><w:uiPriority w:val="29"/><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:i w:val="1"/><w:iCs w:val="1"/><w:color w:val="404040" w:themeColor="text1" w:themeTint="BF"/></w:rPr><w:pPr><w:spacing w:before="160"/><w:jc w:val="center"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="IntenseQuote"><w:uiPriority w:val="30"/><w:name w:val="Intense Quote"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:rPr><w:i w:val="1"/><w:iCs w:val="1"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/></w:rPr><w:pPr><w:spacing w:before="360" w:after="360"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:uiPriority w:val="34"/><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing/><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>"#,
    );
    let doc = read(&docx_with_styles(BODY, DEFINITIONS));
    for id in [
        "Title",
        "Subtitle",
        "NoSpacing",
        "Heading1",
        "Heading2",
        "Heading3",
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

/// Issue #795 - a heading added to a document with a theme says the theme in
/// the file, beside the colour that theme gives, and reads back as it was.
#[test]
fn an_added_heading_says_the_theme_in_the_file() {
    let theme = word_default_theme_xml().replace("4472C4", "2A9D8F");
    let docx = docx_with_styles(BODY, "");
    let docx = with_theme_parts(&docx, &theme, Some(&theme_settings_xml()));
    let archive = read_docx(&docx).expect("read");
    let at = LogicalPos::new(BlockPath::top(0), 0);
    let edited = &archive.document;
    let edited = edited.set_paragraph_style(at.clone(), at, Some("Heading1".into()));
    let saved = write_docx(&archive, &edited).expect("write");
    let again = read_docx(&saved).expect("read");
    let (_, styles) = again
        .other_entries
        .iter()
        .find(|(name, _)| name == "word/styles.xml")
        .expect("styles");
    let styles = std::str::from_utf8(styles).expect("utf-8");
    for said in [
        r#"<w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/>"#,
        r#"<w:color w:val="1F756B" w:themeColor="accent1" w:themeShade="BF"/>"#,
    ] {
        /* The heading and its character half. */
        assert_eq!(styles.matches(said).count(), 2, "{said} in {styles}");
    }
    assert_eq!(
        again.document.styles["Heading1"].run,
        edited.styles["Heading1"].run
    );
}
