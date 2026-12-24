//! Issue #496 — "Open what can be read": every damaged file here is made by
//! cutting or changing a sound one.

use super::archive::{DocxArchive, read_docx_repaired};
use super::part_names::{rels_entry_name, target_candidates};
use super::relationships::{TargetMode, parse_relationships};
use crate::error::{DamagedPart, DocxError, DocxWarning};
use crate::opc::content_types::parse_content_types;
use crate::opc::limits::{PackageLimits, read_package_entries};
use crate::test_fixtures::{compressible_bomb_docx, docx_with_body, flag_png, zip_entries};
use crate::{read_docx, write_docx};
use engine::Block;

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn repaired(bytes: &[u8]) -> Result<DocxArchive, DocxError> {
    let settings = engine::DocumentSettings::default();
    read_docx_repaired(
        bytes,
        None,
        settings.default_page_size,
        settings.widow_control_default,
        &PackageLimits::DEFAULT,
    )
}

fn picture(id: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
         <wp:extent cx=\"914400\" cy=\"914400\"/><wp:docPr id=\"1\" name=\"P\"/>\
         <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:nvPicPr><pic:cNvPr id=\"1\" name=\"P\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

/// The parts of a report as Word orders them: a heading, forty paragraphs, a
/// picture, a link, a note, a header, a table.
fn parts() -> Vec<(&'static str, Vec<u8>)> {
    let types = |rows: &[(&str, &str)]| {
        let rows: String = rows
            .iter()
            .map(|(part, kind)| {
                format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.{kind}+xml\"/>")
            })
            .collect();
        format!(
            "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/>{rows}</Types>"
        )
    };
    let rels = |rows: &[(&str, &str, &str)]| {
        let rows: String = rows
            .iter()
            .map(|(id, kind, target)| {
                let mode = if target.starts_with("http") {
                    " TargetMode=\"External\""
                } else {
                    ""
                };
                format!(
                    "<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{target}\"{mode}/>"
                )
            })
            .collect();
        format!(
            "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>"
        )
    };
    let lines: String = (1..=40)
        .map(|n| format!("<w:p><w:r><w:t xml:space=\"preserve\">Line {n} of the report, {}.</w:t></w:r></w:p>", n * 7919))
        .collect();
    let document = format!(
        "<?xml version=\"1.0\"?><w:document {W}><w:body>\
         <w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Report</w:t></w:r></w:p>\
         <w:p><w:r><w:t>Seen</w:t></w:r>{}</w:p>\
         <w:p><w:hyperlink r:id=\"rId4\"><w:r><w:t>a link</w:t></w:r></w:hyperlink>\
         <w:r><w:footnoteReference w:id=\"1\"/></w:r></w:p>\
         <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"900\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         {lines}<w:p><w:r><w:t>The end.</w:t></w:r></w:p>\
         <w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId3\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>\
         </w:body></w:document>",
        picture("rId2"),
    );
    let note = |id: i32, kind: &str, text: &str| {
        format!(
            "<w:footnote{kind} w:id=\"{id}\"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:footnote>"
        )
    };
    let notes = format!(
        "<w:footnotes {W}>{}{}</w:footnotes>",
        note(0, " w:type=\"separator\"", ""),
        note(1, "", "The note."),
    );
    let word = |kind: &str| format!("wordprocessingml.{kind}");
    vec![
        (
            "[Content_Types].xml",
            types(&[
                ("word/document.xml", &word("document.main")),
                ("word/footnotes.xml", &word("footnotes")),
                ("word/header1.xml", &word("header")),
                ("word/settings.xml", &word("settings")),
                ("word/styles.xml", &word("styles")),
            ])
            .into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")]).into_bytes()),
        ("word/document.xml", document.into_bytes()),
        (
            "word/_rels/document.xml.rels",
            rels(&[
                ("rId1", "styles", "styles.xml"),
                ("rId2", "image", "media/image1.png"),
                ("rId3", "header", "header1.xml"),
                ("rId4", "hyperlink", "https://example.com/a?b=1&amp;c=2"),
                ("rId5", "footnotes", "footnotes.xml"),
                ("rId6", "settings", "settings.xml"),
            ])
            .into_bytes(),
        ),
        ("word/footnotes.xml", notes.into_bytes()),
        (
            "word/header1.xml",
            format!("<w:hdr {W}><w:p><w:r><w:t>The header</w:t></w:r></w:p></w:hdr>").into_bytes(),
        ),
        ("word/media/image1.png", flag_png()),
        ("word/settings.xml", format!("<w:settings {W}><w:evenAndOddHeaders/></w:settings>").into_bytes()),
        (
            "word/styles.xml",
            format!(
                "<w:styles {W}><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
                 <w:rPr><w:b/></w:rPr></w:style></w:styles>"
            )
            .into_bytes(),
        ),
    ]
}

fn zipped(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    zip_entries(parts.iter().map(|(n, d)| (*n, d.as_slice())).collect())
}

fn report() -> Vec<u8> {
    zipped(&parts())
}

fn position(bytes: &[u8], mark: &[u8]) -> usize {
    bytes
        .windows(mark.len())
        .position(|w| w == mark)
        .expect("is there")
}

/// Where the packed data of a part starts, and how long it is.
fn data_of(package: &[u8], part: &str) -> std::ops::Range<usize> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    let file = zip.by_name(part).expect(part);
    let start = file.data_start() as usize;
    start..start + file.compressed_size() as usize
}

/// The package with noise in the last quarter of the part.
fn broken(package: &[u8], part: &str) -> Vec<u8> {
    let mut out = package.to_vec();
    let data = data_of(package, part);
    for (i, byte) in out[data.start + data.len() / 4 * 3..data.end]
        .iter_mut()
        .enumerate()
    {
        *byte = (i * 131 + 0xF7) as u8;
    }
    out
}

fn text(archive: &DocxArchive) -> Vec<String> {
    let block = |b: &Block| match b {
        Block::Paragraph(p) => p.text.clone(),
        Block::Table(_) => "[table]".to_string(),
    };
    archive.document.blocks.iter().map(block).collect()
}

fn damage(archive: &DocxArchive) -> Vec<(DamagedPart, String)> {
    let row = |w: &DocxWarning| match w {
        DocxWarning::Damaged { what, .. } => Some((*what, w.detail())),
        _ => None,
    };
    archive.warnings.iter().filter_map(row).collect()
}

/// A save of what was repaired is a file with nothing left to repair: every
/// part is well-formed and has its type, every id and every target exists.
fn assert_saves_sound(archive: &DocxArchive) -> Vec<(String, Vec<u8>)> {
    let saved = write_docx(archive, &archive.document).expect("saves");
    let again = read_docx(&saved).expect("opens again");
    assert_eq!(again.warnings, [], "the saved file needs no repair");
    assert_eq!(text(&again), text(archive));
    let entries = read_package_entries(&saved, &PackageLimits::DEFAULT).expect("package");
    let find = |name: &str| entries.iter().find(|(n, _)| n == name).map(|(_, d)| d);
    let types = parse_content_types(find("[Content_Types].xml").expect("types")).expect("types");
    for o in &types.overrides {
        assert!(
            find(&o.part_name[1..]).is_some(),
            "{} is not there",
            o.part_name
        );
    }
    for (name, data) in &entries {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            assert_eq!(super::well_formed::defects(data), None, "{name}");
        }
        assert!(
            name == "[Content_Types].xml" || types.lookup(&format!("/{name}")).is_some(),
            "{name}"
        );
        if name.ends_with(".rels") || !name.ends_with(".xml") {
            continue;
        }
        let rows = find(&rels_entry_name(name)).map(|d| parse_relationships(d).expect("rels"));
        let rows = rows.unwrap_or_default();
        for row in rows
            .items
            .iter()
            .filter(|r| r.target_mode == TargetMode::Internal)
        {
            let targets = target_candidates(name, &row.target).expect("target");
            assert!(targets.iter().any(|t| find(t).is_some()), "{name}: {row:?}");
        }
        let xml = String::from_utf8_lossy(data);
        for (at, _) in xml.match_indices(" r:") {
            let id = xml[at..].split('"').nth(1).expect("a value");
            assert!(rows.by_id(id).is_some(), "{name} names {id}");
        }
        /* Issue #1422 — a drawing is whole (ECMA-376 Part 1 §20.4.2.8). */
        for drawing in xml.split("<w:drawing>").skip(1) {
            let drawing = drawing.split("</w:drawing>").next().unwrap_or_default();
            for part in ["<wp:extent ", "<wp:docPr ", "<pic:spPr", "</a:graphic>"] {
                assert!(drawing.contains(part), "{name}: {drawing}");
            }
        }
    }
    entries
}

/// Issue #1422 — the picture a text breaks off in is no picture of the saved
/// file, and the report says that one is missing.
#[test]
fn a_picture_the_text_breaks_off_in_goes_as_a_whole() {
    let docx = report();
    let mut lost = 0;
    for cut in data_of(&docx, "word/document.xml") {
        let Ok(archive) = repaired(&docx[..cut]) else {
            continue;
        };
        let read = text(&archive);
        if read.len() > 2 {
            break;
        }
        let said = damage(&archive);
        let of_the_text = |(what, parts): &(DamagedPart, String)| {
            *what == DamagedPart::Picture && parts.contains("word/document.xml")
        };
        if said.iter().any(of_the_text) {
            lost += 1;
            assert_eq!(read, ["Report", "Seen"], "{cut}: {said:?}");
            assert_saves_sound(&archive);
        }
    }
    assert!(lost > 10, "{lost}");
}

#[test]
fn a_sound_file_opens_as_it_always_does() {
    for docx in [
        report(),
        docx_with_body("<w:p><w:r><w:t>a</w:t></w:r></w:p>"),
    ] {
        let (plain, repaired) = (read_docx(&docx).unwrap(), repaired(&docx).unwrap());
        assert_eq!(repaired.warnings, []);
        assert_eq!(repaired.other_entries, plain.other_entries);
        let save = |a: &DocxArchive| write_docx(a, &a.document).unwrap();
        assert_eq!(save(&repaired), save(&plain));
    }
}

#[test]
fn a_download_that_broke_off_opens_as_far_as_it_came() {
    let docx = report();
    let whole = text(&read_docx(&docx).unwrap());
    let body = data_of(&docx, "word/document.xml");
    let mut opened = 0;
    for cut in (body.start..docx.len()).step_by(37) {
        assert!(read_docx(&docx[..cut]).is_err(), "cut at {cut}");
        let Ok(archive) = repaired(&docx[..cut]) else {
            assert!(
                cut < body.start + 300,
                "nothing at {cut}, the text starts at {}",
                body.start
            );
            continue;
        };
        opened += 1;
        let read = text(&archive);
        let said = damage(&archive);
        if cut < body.end {
            assert!(
                said.iter().any(|(what, _)| *what == DamagedPart::Text),
                "{cut}: {said:?}"
            );
            /* The beginning, the last paragraph perhaps only in part. */
            let same = read.iter().zip(&whole).take_while(|(a, b)| a == b).count();
            assert!(read.len() <= same + 2, "{cut}: {read:?}");
        } else {
            assert_eq!(read, whole, "{cut}");
        }
        assert_saves_sound(&archive);
    }
    assert!(opened > 20, "{opened}");
}

#[test]
fn a_cut_off_file_says_what_is_missing() {
    let docx = report();
    let cut = data_of(&docx, "word/header1.xml").start;
    let archive = repaired(&docx[..cut]).unwrap();
    let said = damage(&archive);
    let what: Vec<DamagedPart> = said.iter().map(|(what, _)| *what).collect();
    assert_eq!(
        what,
        [DamagedPart::Story, DamagedPart::Look, DamagedPart::Picture],
        "{said:?}"
    );
    assert_eq!(said[1].1, "word/settings.xml, word/styles.xml");
    let entries = assert_saves_sound(&archive);
    let grey = entries
        .iter()
        .find(|(n, _)| n.starts_with("word/media/"))
        .expect("a grey picture");
    assert!(grey.1.starts_with(b"\x89PNG") && grey.1.ends_with(b"IEND\xaeB`\x82"));
    assert_eq!(
        archive.document.headers.len(),
        1,
        "an empty header stands in"
    );
}

#[test]
fn one_broken_part_costs_no_text() {
    let docx = report();
    let whole = text(&read_docx(&docx).unwrap());
    for (part, what) in [
        ("word/media/image1.png", DamagedPart::Picture),
        ("word/styles.xml", DamagedPart::Look),
        ("word/settings.xml", DamagedPart::Look),
        ("word/header1.xml", DamagedPart::Story),
        ("word/footnotes.xml", DamagedPart::Story),
        ("word/_rels/document.xml.rels", DamagedPart::Other),
        ("[Content_Types].xml", DamagedPart::Other),
        ("_rels/.rels", DamagedPart::Other),
    ] {
        let archive = repaired(&broken(&docx, part)).unwrap_or_else(|e| panic!("{part}: {e}"));
        assert_eq!(text(&archive), whole, "{part}");
        let said = damage(&archive);
        assert!(
            said.iter()
                .any(|(w, parts)| *w == what && parts.contains(part)),
            "{part}: {said:?}"
        );
        assert_saves_sound(&archive);
    }
}

#[test]
fn a_broken_main_part_keeps_the_text_in_front_of_the_damage() {
    let archive = repaired(&broken(&report(), "word/document.xml")).unwrap();
    let read = text(&archive);
    assert_eq!(read[0], "Report");
    assert_eq!(read[2], "a link\u{FFFC}");
    assert_eq!(read[3], "[table]");
    assert!(
        read.iter().any(|t| t == "Line 5 of the report, 39595."),
        "{read:?}"
    );
    assert_eq!(
        damage(&archive),
        [(DamagedPart::Text, "word/document.xml".to_string())]
    );
    assert_saves_sound(&archive);
}

#[test]
fn parts_are_found_by_their_own_headers_when_the_directory_leads_astray() {
    let docx = report();
    let whole = text(&read_docx(&docx).unwrap());
    /* Three bytes too many in front of a part: every offset behind is wrong. */
    let at = data_of(&docx, "word/header1.xml").start - 30 - "word/header1.xml".len();
    assert_eq!(&docx[at..at + 4], b"PK\x03\x04");
    let shifted = [&docx[..at], b"???", &docx[at..]].concat();
    let archive = repaired(&shifted).unwrap();
    assert_eq!(text(&archive), whole);
    assert_eq!(damage(&archive), []);
    assert_saves_sound(&archive);
}

#[test]
fn a_text_with_tags_that_do_not_match_keeps_every_word() {
    for (body, words) in [
        (
            "<w:p><w:r><w:t>a</w:t></w:r><w:p><w:r><w:t>b</w:t></w:r></w:p></w:p>",
            vec!["a", "b"],
        ),
        (
            "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:r><w:t>b</w:t></w:r>",
            vec!["a", "b"],
        ),
        (
            "<w:p><w:r><w:t>a</w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>",
            vec!["a", "b"],
        ),
    ] {
        let docx = docx_with_body(body);
        assert!(
            matches!(read_docx(&docx), Err(DocxError::MalformedXml(_))),
            "{body}"
        );
        let archive = repaired(&docx).unwrap();
        assert_eq!(text(&archive), words, "{body}");
        assert_eq!(damage(&archive).len(), 1);
        assert_saves_sound(&archive);
    }
}

/// One bracket is gone: the paragraph keeps its look, and no setting stands loose
/// in the saved file, which Word would refuse.
#[test]
fn settings_that_lost_their_start_are_read_and_saved_in_their_place() {
    for (body, saved) in [
        (
            "<w:p>;w:pPr><w:bidi/><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
            "<w:p><w:pPr><w:bidi/><w:jc w:val=\"center\"/></w:pPr><w:r>",
        ),
        (
            "<w:p><w:pPr><w:bidi/><w:jc w:val=\"center\"/></w:pPr><w:r>;w:rPr><w:b/></w:rPr>\
             <w:t>a</w:t></w:r></w:p>",
            "<w:r><w:rPr><w:b/></w:rPr><w:t>a</w:t></w:r>",
        ),
    ] {
        let docx = docx_with_body(body);
        assert!(read_docx(&docx).is_err(), "{body}");
        let archive = repaired(&docx).unwrap();
        assert_eq!(text(&archive), ["a"], "{body}");
        let Block::Paragraph(p) = &archive.document.blocks[0] else {
            panic!("a paragraph");
        };
        assert_eq!(p.props.alignment, Some(engine::Alignment::Center), "{body}");
        let entries = assert_saves_sound(&archive);
        let main = entries.iter().find(|(n, _)| n == "word/document.xml");
        let main = String::from_utf8_lossy(&main.expect("the text").1);
        assert!(main.contains(saved), "{main}");
    }
}

#[test]
fn a_chart_whose_part_is_lost_goes_and_a_link_keeps_its_words() {
    let chart = "<w:p><w:r><w:t>a</w:t></w:r><w:r><w:drawing><wp:inline xmlns:wp=\"urn:wp\">\
        <a:graphic xmlns:a=\"urn:a\"><a:graphicData uri=\"urn:c\"><c:chart xmlns:c=\"urn:c\" \
        xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId9\"/>\
        </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>\
        <w:hyperlink xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
        r:id=\"rId8\"><w:r><w:t>b</w:t></w:r></w:hyperlink></w:p><w:p><w:r><w:t>c";
    let archive = repaired(&docx_with_body(chart)).unwrap();
    assert_eq!(text(&archive)[..2], ["ab", "c"]);
    let entries = assert_saves_sound(&archive);
    let document = String::from_utf8_lossy(
        &entries
            .iter()
            .find(|(n, _)| n == "word/document.xml")
            .unwrap()
            .1,
    )
    .into_owned();
    assert!(!document.contains("w:drawing"), "{document}");
}

#[test]
fn nothing_to_read_is_a_refusal() {
    let docx = report();
    let types_only = data_of(&docx, "_rels/.rels").start;
    for nothing in [
        &b""[..],
        b"PK\x03\x04",
        b"no package at all",
        &docx[..types_only],
        &docx[docx.len() - 40..],
    ] {
        assert!(matches!(repaired(nothing), Err(DocxError::MalformedXml(_))));
    }
    /* A text that breaks off before its first word is none. */
    let at = data_of(&docx, "word/document.xml").start;
    assert!(repaired(&docx[..at + 20]).is_err());
}

#[test]
fn the_limits_hold_in_a_repair_too() {
    let bomb = compressible_bomb_docx(65 << 20);
    let cut = position(&bomb, b"PK\x01\x02");
    for bytes in [&bomb[..], &bomb[..cut]] {
        assert!(matches!(
            repaired(bytes),
            Err(DocxError::PackageTooLarge { .. })
        ));
    }
    let many = docx_with_body("<w:p/>");
    let header = &many[..position(&many, b"PK\x01\x02")];
    let many = header.repeat(4000);
    let started = std::time::Instant::now();
    assert!(repaired(&many).is_err());
    assert!(started.elapsed().as_secs() < 60);
}

/// A glossary has styles of its own: they do not become the document's when
/// the list of the document's parts is lost.
#[test]
fn the_parts_of_a_glossary_stay_the_glossarys() {
    let mut all = parts();
    let styles = |all: &[(&str, Vec<u8>)]| {
        let part = all.iter().find(|(n, _)| *n == "word/styles.xml");
        part.expect("styles").1.clone()
    };
    let copy = styles(&all);
    all.insert(0, ("word/glossary/styles.xml", copy));
    all.retain(|(n, _)| *n != "word/_rels/document.xml.rels");
    let archive = repaired(&zipped(&all)).unwrap();
    let entries = assert_saves_sound(&archive);
    let rels = entries
        .iter()
        .find(|(n, _)| n == "word/_rels/document.xml.rels")
        .expect("a new list");
    let rows = parse_relationships(&rels.1).expect("rels").items;
    let targets: Vec<&str> = rows
        .iter()
        .filter(|r| r.rel_type.ends_with("/styles"))
        .map(|r| r.target.as_str())
        .collect();
    assert_eq!(targets, ["/word/styles.xml"]);
}
