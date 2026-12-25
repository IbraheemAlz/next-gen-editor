//! Issue #1480 — a file without a styles part has a look nobody wrote down
//! (`engine::word_defaults`). What a person chooses there is written, also
//! where it is that look.

use crate::test_fixtures::{docx_with_body, docx_with_styles};
use crate::{DocxArchive, read_docx, write_docx};
use engine::{BlockPath, DocumentTree, FontFamily, LogicalPos, RangeTarget, SpanStyle};

const CAIRO: &str = r#"<w:rFonts w:ascii="Cairo" w:hAnsi="Cairo" w:cs="Cairo"/>"#;
const BIG: &str = r#"<w:sz w:val="40"/><w:szCs w:val="40"/>"#;
const CALIBRI: &str = r#"<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/>"#;
const TWELVE: &str = r#"<w:sz w:val="24"/><w:szCs w:val="24"/>"#;

/// The styles of a file that says itself what is assumed of one that does not.
const SAID: &str = concat!(
    r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Arial"/>"#,
    r#"<w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault>"#,
    r#"<w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="278" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
);

fn body(ppr: &str, rpr: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t>world</w:t></w:r></w:p>")
}

fn open(bytes: &[u8]) -> DocxArchive {
    read_docx(bytes).expect("read")
}

fn document_xml(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("text");
    xml
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

/// "world", in both scripts' fonts and sizes.
fn chosen(font: Option<&str>, size: Option<f32>) -> SpanStyle {
    let font = font.and_then(FontFamily::from_display_name);
    SpanStyle {
        font_family: font.clone(),
        font_family_cs: font,
        font_size: size,
        font_size_cs: size,
        ..SpanStyle::default()
    }
}

/// The text of `word/document.xml` of `archive` saved with `edited`, which
/// reads back as it is and brings no part along.
fn saved(archive: &DocxArchive, edited: &DocumentTree) -> String {
    let bytes = write_docx(archive, edited).expect("write");
    let again = open(&bytes);
    assert_eq!(again.other_entries, archive.other_entries);
    let (now, then) = (
        edited.nth_paragraph(0).unwrap(),
        again.document.nth_paragraph(0).unwrap(),
    );
    assert_eq!(then.style_at(0).font_family, now.style_at(0).font_family);
    assert_eq!(then.style_at(0).font_size, now.style_at(0).font_size);
    assert_eq!(then.props, now.props);
    document_xml(&bytes)
}

/// The font and the size of the look that is assumed, chosen over others and
/// over nothing.
#[test]
fn a_chosen_font_or_size_is_written_where_no_styles_part_says_it() {
    let arabic = SpanStyle {
        font_family_cs: FontFamily::from_display_name("Arial"),
        ..SpanStyle::default()
    };
    let cases = [
        (CAIRO, chosen(Some("Calibri"), None), CALIBRI),
        ("", chosen(Some("Calibri"), None), CALIBRI),
        (
            CAIRO,
            arabic.clone(),
            r#"<w:rFonts w:ascii="Cairo" w:hAnsi="Cairo" w:cs="Arial"/>"#,
        ),
        ("", arabic, r#"<w:rFonts w:cs="Arial"/>"#),
        (BIG, chosen(None, Some(12.0)), TWELVE),
        ("", chosen(None, Some(12.0)), TWELVE),
    ];
    for (own, patch, says) in cases {
        let archive = open(&docx_with_body(&body("", own)));
        let edited = archive.document.apply_style(at(0), at(5), patch.clone());
        let xml = saved(&archive, &edited);
        assert!(xml.contains(says), "{own} -> {says}: {xml}");
        /* Once: it says it already. */
        let targets = edited.range_targets(&at(0), &at(5));
        assert!(edited.try_apply_style_targets(&targets, patch).is_none());
    }
}

/// With review mode on the choice is a change like any other, and a rejection
/// leaves the file as it was.
#[test]
fn the_choice_is_recorded_and_taken_back() {
    for own in [CAIRO, ""] {
        let archive = open(&docx_with_body(&body("", own)));
        let doc = &archive.document;
        let targets = doc.range_targets(&at(0), &at(5));
        let patch = chosen(Some("Calibri"), None);
        let edited = doc.tracked_apply_style_targets(&targets, patch, "A", "2026-12-25T00:00:00Z");
        let xml = saved(&archive, &edited);
        assert!(xml.contains(CALIBRI), "{own}: {xml}");
        assert!(xml.contains("<w:rPrChange "), "{own}: {xml}");
        let back = edited.resolve_all_revisions(false);
        assert_eq!(
            back.nth_paragraph(0).unwrap().spans,
            doc.nth_paragraph(0).unwrap().spans,
            "{own}"
        );
    }
}

/// The format painter carries what its source says itself, and no more.
#[test]
fn a_painted_font_and_size_are_written_where_no_styles_part_says_them() {
    let run = |rpr: &str| format!("<w:r><w:rPr>{rpr}</w:rPr><w:t>world</w:t></w:r>");
    let painted = |styles: Option<&str>, source: &str| {
        let text = format!(
            "<w:p>{}{}</w:p>",
            run(source),
            run(&format!("{CAIRO}{BIG}"))
        );
        let bytes = match styles {
            Some(styles) => docx_with_styles(&text, styles),
            None => docx_with_body(&text),
        };
        let archive = open(&bytes);
        let target = |lo, hi| {
            [RangeTarget {
                path: BlockPath::top(0),
                lo,
                hi,
                mark: false,
            }]
        };
        let (doc, defaults) = (&archive.document, SpanStyle::default());
        let copied = doc.copy_formatting(&target(0, 5), &defaults);
        let edited = doc.try_paste_formatting(&target(5, 10), &copied.unwrap(), &defaults, None);
        saved(&archive, &edited.expect("a change"))
    };
    let said = |xml: &str| (xml.matches(CALIBRI).count(), xml.matches(TWELVE).count());

    let chosen = format!("{CALIBRI}{TWELVE}");
    let xml = painted(None, &chosen);
    assert_eq!(said(&xml), (2, 2), "{xml}");
    let xml = painted(None, "");
    assert!(!xml.contains("rFonts") && !xml.contains("w:sz"), "{xml}");
    let xml = painted(Some(SAID), &chosen);
    assert_eq!(said(&xml), (1, 1), "{xml}");
}

/// The spacing that is assumed of such a file is no word of it either.
#[test]
fn chosen_paragraph_spacing_is_written_where_no_styles_part_says_it() {
    for own in [
        r#"<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>"#,
        "",
    ] {
        let archive = open(&docx_with_body(&body(own, "")));
        let doc = &archive.document;
        let edited = doc
            .try_set_paragraph_spacing(at(0), at(0), None, Some(8.0))
            .and_then(|doc| doc.try_set_line_spacing(at(0), at(0), 278.0 / 240.0))
            .expect("two edits");
        let xml = saved(&archive, &edited);
        let says = r#"<w:spacing w:after="160" w:line="278" w:lineRule="auto"/>"#;
        assert!(xml.contains(says), "{own}: {xml}");
        let again = edited.try_set_paragraph_spacing(at(0), at(0), None, Some(8.0));
        assert!(again.is_none(), "it says it already");
        /* No space above is what a file means that says nothing. */
        let above = doc.try_set_paragraph_spacing(at(0), at(0), Some(0.0), None);
        assert!(above.is_none(), "{own}");
    }
}

/// A file that says its look itself is saved as before: what its styles say
/// is not repeated on the text.
#[test]
fn what_the_styles_of_a_file_say_is_not_repeated() {
    let rpr = format!("{CAIRO}{BIG}");
    let spacing = r#"<w:spacing w:after="0"/>"#;
    let archive = open(&docx_with_styles(&body(spacing, &rpr), SAID));
    let edited = archive
        .document
        .apply_style(at(0), at(5), chosen(None, Some(12.0)))
        .apply_style(
            at(0),
            at(5),
            SpanStyle {
                font_family: FontFamily::from_display_name("Calibri"),
                font_family_cs: FontFamily::from_display_name("Arial"),
                ..SpanStyle::default()
            },
        )
        .try_set_paragraph_spacing(at(0), at(0), None, Some(8.0))
        .expect("an edit");
    let xml = saved(&archive, &edited);
    for word in ["w:rFonts", "w:sz", "w:spacing"] {
        assert!(!xml.contains(word), "{word}: {xml}");
    }
}

/// A style that is added brings the part, and the part says the look.
#[test]
fn a_file_that_gets_a_style_says_its_look_there() {
    let archive = open(&docx_with_body(&body("", CAIRO)));
    let heading = archive
        .document
        .set_paragraph_style(at(0), at(0), Some("Heading1".into()))
        .set_paragraph_style(at(0), at(0), None);
    let edited = heading.apply_style(at(0), at(5), chosen(Some("Calibri"), None));
    let bytes = write_docx(&archive, &edited).expect("write");
    let again = open(&bytes);
    let own = again.document.nth_paragraph(0).unwrap().style_at(0);
    assert_eq!(own.font_family, None);
    let shown = again.document.resolve_text_style(None, Some(&own));
    assert_eq!(shown.font_family, FontFamily::from_display_name("Calibri"));
}
