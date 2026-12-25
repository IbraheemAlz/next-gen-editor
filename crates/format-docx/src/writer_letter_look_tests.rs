//! Issues #1208 / #1342 / #912 — what is drawn at letters (`<w:dstrike>`,
//! `<w:bdr>`, `<w:u w:color>`, `<w:em>`, the four effects) and how they stand
//! (`<w:kern>`, `<w14:ligatures>`): read into the model, written from it, kept
//! byte for byte where nobody changed it.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::*;
use crate::opc::archive::read_docx;
use engine::{
    BlockPath, BorderStyle, EmphasisMark, Ligatures, LogicalPos, Typography, UnderlineStyle,
};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const W14: &str = "xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"";
const MC: &str = "xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";
const RED: [u8; 4] = [255, 0, 0, 255];

/// Two styles and the text of `body`; the root of neither part binds `w14`.
fn open(body: &str) -> (String, DocxArchive) {
    let prolog = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let xml = format!("{prolog}<w:document {W}><w:body>{body}<w:sectPr/></w:body></w:document>");
    let archive = read_docx(&build_docx_with_styles(&styles(""), &xml)).expect("read fixture");
    (xml, archive)
}

/// `rpr` is what the paragraph style "Title" says.
fn styles(rpr: &str) -> String {
    let normal = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>";
    let title = format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:rPr><w:b/>{rpr}</w:rPr></w:style>"
    );
    format!("<w:styles {W}>{normal}{title}</w:styles>")
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a package");
    let mut out = String::new();
    let mut file = zip.by_name(name).expect(name);
    std::io::Read::read_to_string(&mut file, &mut out).expect("text");
    out
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    document_xml_of(&write_docx(archive, doc).expect("write"))
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn look_of(doc: &DocumentTree) -> SpanStyle {
    doc.nth_paragraph(0).expect("a paragraph").style_at(0)
}

/// In schema order, in Word's spelling.
const ALL: &str = "<w:dstrike/><w:outline/><w:shadow/><w:kern w:val=\"28\"/><w:u w:val=\"dotDotDash\" w:color=\"FF0000\"/><w:bdr w:val=\"double\" w:sz=\"6\" w:space=\"0\" w:color=\"008000\"/><w:em w:val=\"circle\"/>";

fn everything() -> SpanStyle {
    let mut s = SpanStyle {
        underline: Some(UnderlineStyle::DotDotDash),
        typography: Typography {
            kern_from_half_pt: Some(28),
            ..Typography::default()
        },
        ..SpanStyle::default()
    };
    let l = &mut s.letters;
    l.line_color = Some(RED);
    l.double_strike = Some(true);
    l.outline = Some(true);
    l.shadow = Some(true);
    l.emphasis = Some(EmphasisMark::Circle);
    l.border = Some(Box::new(BorderStroke {
        style: BorderStyle::Double,
        size_eighth_pt: 6,
        space_pt: Some(0),
        color: Some([0, 128, 0, 255]),
        ..Default::default()
    }));
    s
}

#[test]
fn what_is_drawn_at_letters_reaches_the_model_and_stays_in_the_file() {
    let (xml, archive) = open(&format!(
        "<w:p><w:r><w:rPr>{ALL}</w:rPr><w:t>word</w:t></w:r></w:p>"
    ));
    let mut look = look_of(&archive.document);
    /* The kerning's bytes ride along as well. */
    look.grab_bag = None;
    assert_eq!(look, everything());
    assert_eq!(saved(&archive, &archive.document), xml);
    let typed = archive.document.insert_text(at(4), "s");
    assert_eq!(saved(&archive, &typed), xml.replace(">word<", ">words<"));
}

#[test]
fn every_kind_of_line_and_mark_is_read_and_written() {
    let kinds = [
        "single",
        "words",
        "double",
        "thick",
        "dotted",
        "dottedHeavy",
        "dash",
        "dashedHeavy",
        "dashLong",
        "dashLongHeavy",
        "dotDash",
        "dashDotHeavy",
        "dotDotDash",
        "dashDotDotHeavy",
        "wave",
        "wavyHeavy",
        "wavyDouble",
    ];
    let lines = kinds.map(|kind| format!("<w:u w:val=\"{kind}\"/>"));
    let marks = ["dot", "comma", "circle", "underDot"];
    let marks = marks.map(|mark| format!("<w:em w:val=\"{mark}\"/>"));
    for rpr in lines.iter().chain(&marks) {
        let run =
            |text: &str| format!("<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>{text}</w:t></w:r></w:p>");
        let (xml, archive) = open(&run("one"));
        assert_eq!(saved(&archive, &archive.document), xml);
        /* Given by hand to a text without it. */
        let (_, plain) = open("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
        let given = plain
            .document
            .apply_style(at(0), at(3), look_of(&archive.document));
        assert_eq!(saved(&plain, &given), xml, "{rpr}");
    }
}

#[test]
fn a_look_given_by_hand_is_written_and_read_again() {
    let (_, archive) = open("<w:p><w:r><w:t>word</w:t></w:r></w:p>");
    let mut look = everything();
    look.typography.ligatures = Some(Ligatures::from_token("standardHistorical"));
    let doc = archive.document.apply_style(at(0), at(4), look.clone());
    let bytes = write_docx(&archive, &doc).expect("write");
    let xml = document_xml_of(&bytes);
    let ligatures = "<w14:ligatures w14:val=\"standardHistorical\"/>";
    assert!(
        xml.contains(&format!("<w:rPr>{ALL}{ligatures}</w:rPr>")),
        "{xml}"
    );
    /* As Word has it: a program that does not know them passes over them. */
    let root = format!("<w:document {W} {W14} {MC} mc:Ignorable=\"w14\">");
    assert!(xml.contains(&root), "{xml}");
    let again = read_docx(&bytes).expect("read again");
    let mut read = look_of(&again.document);
    read.grab_bag = None;
    assert_eq!(read, look);
    assert_eq!(saved(&again, &again.document), xml);

    /* All of it taken back is a file that never had it. */
    let nothing = SpanStyle {
        underline: Some(UnderlineStyle::None),
        letters: engine::LetterLook {
            double_strike: Some(false),
            outline: Some(false),
            shadow: Some(false),
            border: Some(Box::new(engine::no_border())),
            emphasis: Some(EmphasisMark::None),
            ..Default::default()
        },
        ..SpanStyle::default()
    };
    let plain = again.document.apply_style(at(0), at(4), nothing);
    let xml = saved(&again, &plain);
    for gone in [
        "w:dstrike",
        "w:u ",
        "w:color",
        "w:bdr",
        "w:em ",
        "w:outline",
        "w:shadow",
    ] {
        assert!(!xml.contains(gone), "{gone} in {xml}");
    }
}

/// Another colour, another width, another mark: only that is written again.
#[test]
fn a_change_of_one_leaves_the_others() {
    let (xml, archive) = open(&format!(
        "<w:p><w:r><w:rPr>{ALL}</w:rPr><w:t>word</w:t></w:r></w:p>"
    ));
    let mut blue = SpanStyle::default();
    blue.letters.line_color = Some([0, 0, 255, 255]);
    let doc = archive.document.apply_style(at(0), at(4), blue);
    assert_eq!(saved(&archive, &doc), xml.replace("FF0000", "0000FF"));
    let mut dot = SpanStyle::default();
    dot.letters.emphasis = Some(EmphasisMark::Dot);
    let doc = archive.document.apply_style(at(0), at(4), dot);
    assert_eq!(saved(&archive, &doc), xml.replace("\"circle\"", "\"dot\""));
}

#[test]
fn a_style_says_them_and_the_root_of_its_part_binds_what_it_needs() {
    let body = "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:t>word</w:t></w:r></w:p>";
    let (_, archive) = open(body);
    let mut look = everything();
    look.typography.ligatures = Some(Ligatures::from_token("all"));
    let doc = archive
        .document
        .modify_style("Title", None, Some(look), None, None);
    let bytes = write_docx(&archive, &doc).expect("write");
    let xml = part(&bytes, "word/styles.xml");
    let said = format!("{ALL}<w14:ligatures w14:val=\"all\"/>");
    let whole = styles(&said).replace(
        &format!("<w:styles {W}>"),
        &format!("<w:styles {W} {W14} {MC} mc:Ignorable=\"w14\">"),
    );
    assert_eq!(xml, whole);
    let again = read_docx(&bytes).expect("read again").document;
    let title = &again.styles["Title"].run;
    assert_eq!(title.letters, everything().letters);
    assert_eq!(
        title.typography.ligatures,
        Some(Ligatures::from_token("all"))
    );
    /* Without a change the part stays as it came. */
    let zero = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(part(&zero, "word/styles.xml"), styles(""));
}

#[test]
fn what_no_word_would_write_says_nothing_and_stays() {
    for rpr in [
        "<w:u w:val=\"single\" w:color=\"nocolor\"/>",
        "<w:em w:val=\"star\"/>",
        "<w:em/>",
        "<w:bdr/>",
        "<w:kern w:val=\"many\"/>",
    ] {
        let (xml, archive) = open(&format!(
            "<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>word</w:t></w:r></w:p>"
        ));
        let look = look_of(&archive.document);
        assert_eq!(look.letters.line_color, None, "{rpr}");
        assert!(
            look.letters
                .emphasis
                .is_none_or(|m| m == EmphasisMark::None)
        );
        assert!(look.letters.box_line().is_none(), "{rpr}");
        assert_eq!(saved(&archive, &archive.document), xml, "{rpr}");
        let typed = archive.document.insert_text(at(4), "s");
        assert_eq!(
            saved(&archive, &typed),
            xml.replace(">word<", ">words<"),
            "{rpr}"
        );
    }
}
