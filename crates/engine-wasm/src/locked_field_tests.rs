//! Issue #1205 — a locked field (`w:fldLock`, Ctrl+F11 in Word) goes on showing
//! the result it has: on the page, in the saved file, after F9.

use super::review_record_tests::{parts, save};
use super::shared_page_tests::{apply as ok, at_scale_1};
use super::*;
use format_docx::test_fixtures::zip_entries;

const LOCK: &str = " w:fldLock=\"1\"";

/// The date of a contract, and the day somebody opens it.
const SIGNED: &str = "1 January 2020";
const TODAY: &str = "24 December 2026";
const DATE: &str = "DATE \\@ &quot;d MMMM yyyy&quot;";

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn paragraph(content: &str) -> String {
    format!("<w:p>{content}</w:p>")
}

/// A field of `code` around `result`, in field characters.
fn field(lock: &str, code: &str, result: &str) -> String {
    let mark =
        |kind: &str, lock: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"{lock}/></w:r>");
    [
        mark("begin", lock),
        format!("<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>"),
        mark("separate", ""),
        result.to_owned(),
        mark("end", ""),
    ]
    .concat()
}

fn simple_field(lock: &str, code: &str, result: &str) -> String {
    format!("<w:fldSimple w:instr=\" {code} \"{lock}>{result}</w:fldSimple>")
}

fn table(cell: &str) -> String {
    let cell = format!("<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{cell}</w:tc>");
    let grid = "<w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid>";
    format!("<w:tbl><w:tblPr/>{grid}<w:tr>{cell}</w:tr></w:tbl>")
}

fn text_box(story: &str) -> String {
    let shape = concat!(
        "<wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>",
        "<a:ext cx=\"1828800\" cy=\"914400\"/></a:xfrm>",
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></wps:spPr>",
    );
    let uri = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
    let text = format!("<wps:txbx><w:txbxContent>{story}</w:txbxContent></wps:txbx><wps:bodyPr/>");
    let place = concat!(
        "distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"1\" ",
        "behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">",
        "<wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\">",
        "<wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\">",
        "<wp:posOffset>0</wp:posOffset></wp:positionV>",
    );
    format!(
        "<w:r><w:drawing><wp:anchor {place}<wp:extent cx=\"1828800\" cy=\"914400\"/>\
         <wp:wrapNone/><wp:docPr id=\"1\" name=\"Box\"/>\
         <a:graphic><a:graphicData uri=\"{uri}\"><wps:wsp>{shape}{text}</wps:wsp>\
         </a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"
    )
}

/// A file whose pages have the header `header`.
fn file(body: &str, header: &str) -> Vec<u8> {
    let ns = concat!(
        "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" ",
        "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" ",
        "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" ",
        "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" ",
        "xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"",
    );
    let part = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = |id: &str, kind: &str, target: &str| {
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"{id}\" Type=\"{rel}/{kind}\" Target=\"{target}\"/></Relationships>"
        )
    };
    let types = format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{part}.document.main+xml\"/>\
         <Override PartName=\"/word/header1.xml\" ContentType=\"{part}.header+xml\"/></Types>"
    );
    let sect = "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/></w:sectPr>";
    let document = format!("<w:document {ns}><w:body>{body}{sect}</w:body></w:document>");
    let header = format!("<w:hdr {ns}>{header}</w:hdr>");
    let (of_package, of_document) = (
        rels("rId1", "officeDocument", "word/document.xml"),
        rels("rId7", "header", "header1.xml"),
    );
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", of_package.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", of_document.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
    ])
}

/// `bytes` opened today.
fn open(bytes: &[u8]) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let file = Command::OpenDocument {
        bytes: bytes.to_vec(),
        format: DocFormat::Docx,
        name: Some("contract.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    ok(&mut e, file);
    let today = Command::SetRenderDate {
        year: 2026,
        month: 12,
        day: 24,
        hour: Some(9),
        minute: Some(5),
        second: Some(0),
        utc_offset: None,
    };
    ok(&mut e, today);
    e
}

/// The date in every place a field can stand, both spellings.
fn dated(lock: &str) -> Vec<u8> {
    let date = field(lock, DATE, &run(SIGNED));
    let simple = simple_field(lock, DATE, &run(SIGNED));
    let boxed = text_box(&paragraph(&date));
    let body = [
        paragraph(&[run("Signed on "), date.clone()].concat()),
        paragraph(&simple),
        table(&paragraph(&date)),
        paragraph(&boxed),
    ];
    file(&body.concat(), &paragraph(&date))
}

/// The values the pages show in place of what is stored.
fn worked_out(e: &Engine) -> Vec<String> {
    let mut out = Vec::new();
    let mut read = |pb: &ParagraphBox| {
        for run in pb.lines.iter().flat_map(|line| &line.runs) {
            if let Some(layout::ReadsAs::Live(live)) = &run.reads_as {
                out.push(live.text.clone());
            }
        }
    };
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    for page in &pages {
        layout::boxes::for_each_paragraph_in_blocks(&page.blocks, &mut read);
        if let Some(header) = &page.header {
            header.for_each_paragraph(&mut read);
        }
        for frame in page.floats.iter().filter_map(|f| f.text_box.as_deref()) {
            layout::boxes::for_each_paragraph_in_blocks(&frame.blocks, &mut read);
        }
    }
    out
}

/// F9: whether it changed the document, in one step, or said that there was
/// nothing to do.
fn update(e: &mut Engine) -> bool {
    e.pending_announcements.clear();
    let steps = e.undo.depth();
    ok(e, Command::UpdateFields);
    let said = &e.pending_announcements[0].1;
    match e.undo.depth() - steps {
        0 => assert_eq!(said, "Fields are up to date"),
        1 => assert_eq!(said, "Fields updated"),
        steps => panic!("{steps} steps"),
    }
    e.undo.depth() > steps
}

#[test]
fn a_locked_date_stays_what_it_is() {
    let source = dated(LOCK);
    let mut e = open(&source);
    assert_eq!(worked_out(&e), [""; 0]);

    /* The save without an edit writes the text parts as they were. */
    let (was, is) = (parts(&source), parts(&save(&mut e)));
    for part in ["word/document.xml", "word/header1.xml"] {
        assert_eq!(is[part], was[part], "{part}");
    }

    assert!(!update(&mut e));
    assert_eq!(
        parts(&save(&mut e))["word/document.xml"],
        was["word/document.xml"]
    );
}

#[test]
fn the_same_date_without_the_lock_is_todays() {
    let source = dated("");
    let mut e = open(&source);
    let shown = worked_out(&e);
    assert_eq!(shown.len(), 5, "{shown:?}");
    assert!(shown.iter().all(|text| text.ends_with(TODAY)), "{shown:?}");
    let is = parts(&save(&mut e));
    let dates = |part: &str| {
        (
            is[part].matches(TODAY).count(),
            is[part].matches(SIGNED).count(),
        )
    };
    assert_eq!(dates("word/header1.xml"), (1, 0));
    let (updated, _) = dates("word/document.xml");
    assert!(updated >= 3, "{updated}");
    assert!(update(&mut e));
    assert!(!is["word/document.xml"].contains("fldLock"));
}

/// What every other kind of field shows in this file, none of it true.
const STALE: [&str; 10] = [
    "Old one\t61",
    "Old two\t62",
    "Figure 63",
    "Old words",
    "page 64",
    "of 65",
    "on 66",
    "old.docx",
    "1:01 AM",
    "Part 67",
];

/// A heading, a table of contents over two paragraphs, and a line per kind
/// of field.
fn every_kind(lock: &str) -> Vec<u8> {
    let of = |code: &str, result: &str| field(lock, code, &run(result));
    let heading = "<w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr>\
                   <w:bookmarkStart w:id=\"1\" w:name=\"_Ref1\"/><w:r><w:t>Intro</w:t></w:r>\
                   <w:bookmarkEnd w:id=\"1\"/>";
    let entries = [&run("Old one\t61"), "</w:p><w:p>", &run("Old two\t62")].concat();
    let nested = field("", "NUMPAGES", &run("67"));
    let lines = [
        heading.to_owned(),
        field(lock, "TOC \\u \\h", &entries),
        [run("Figure "), of("SEQ Figure \\* ARABIC", "63")].concat(),
        of("REF _Ref1 \\h", "Old words"),
        [run("page "), of("PAGEREF _Ref1 \\h", "64")].concat(),
        [run("of "), of("NUMPAGES", "65")].concat(),
        [run("on "), of("PAGE", "66")].concat(),
        of("FILENAME", "old.docx"),
        of("TIME \\@ &quot;h:mm AM/PM&quot;", "1:01 AM"),
        /* The field inside the result of another one is part of it. */
        field(
            lock,
            "QUOTE &quot;Part&quot;",
            &[run("Part "), nested].concat(),
        ),
    ];
    file(
        &lines.map(|line| paragraph(&line)).concat(),
        &paragraph(&run("top")),
    )
}

fn text(e: &Engine) -> String {
    let doc = e.undo.current();
    let paragraphs = doc.blocks.iter().filter_map(engine::Block::as_paragraph);
    let texts: Vec<&str> = paragraphs.map(|p| p.text.as_str()).collect();
    texts.join("\n")
}

#[test]
fn an_update_leaves_every_kind_of_locked_field_alone() {
    let source = every_kind(LOCK);
    let mut e = open(&source);
    let before = text(&e);
    assert!(STALE.iter().all(|line| before.contains(line)), "{before}");
    assert_eq!(worked_out(&e), [""; 0]);
    assert!(!update(&mut e));
    assert_eq!(text(&e), before);
    let saved = parts(&save(&mut e));
    assert_eq!(
        saved["word/document.xml"],
        parts(&source)["word/document.xml"]
    );

    let mut free = open(&every_kind(""));
    assert!(update(&mut free));
    let after = text(&free);
    let left: Vec<&&str> = STALE.iter().filter(|line| after.contains(**line)).collect();
    /* A part of a field nobody works out is still a page count. */
    assert_eq!(left, [&""; 0], "{after}");
    assert!(after.contains("Part 1"), "{after}");
}

/// The number of a locked caption stays, and the next one counts on.
#[test]
fn a_locked_number_counts() {
    let caption = |lock: &str| {
        let number = field(lock, "SEQ Figure \\* ARABIC", &run("9"));
        paragraph(&[run("Figure "), number].concat())
    };
    let body = [caption(""), caption(LOCK), caption("")].concat();
    let mut e = open(&file(&body, &paragraph("")));
    assert!(update(&mut e));
    assert_eq!(text(&e), "Figure 1\nFigure 9\nFigure 3");
}

/// The first field of the body's paragraph `n`.
fn field_of(e: &Engine, n: u32) -> engine::Field {
    let p = e.undo.current().nth_paragraph(n).expect("a paragraph");
    p.fields.first().expect("a field").clone()
}

#[test]
fn another_code_keeps_the_lock_and_the_result() {
    let arabic = "<w:pPr><w:bidi/></w:pPr>";
    let result = "<w:r><w:rPr><w:rtl/></w:rPr><w:t>1 January 2020</w:t></w:r>";
    let body = [
        paragraph(&field(LOCK, DATE, &run(SIGNED))),
        paragraph(&simple_field(LOCK, DATE, &run(SIGNED))),
        paragraph(&[arabic, &field(LOCK, DATE, result)].concat()),
    ];
    let mut e = open(&file(&body.concat(), &paragraph("")));
    for n in 0..3 {
        let instruction = "DATE \\@ \"yyyy\"".into();
        let at = Some(bpos_top(n, 0));
        ok(&mut e, Command::SetFieldInstruction { at, instruction });
    }
    assert_eq!(text(&e), [SIGNED; 3].join("\n"));
    assert_eq!(worked_out(&e), [""; 0]);
    assert!(!update(&mut e));

    let bytes = save(&mut e);
    let xml = &parts(&bytes)["word/document.xml"];
    let count = |what: &str| xml.matches(what).count();
    let locked = "<w:fldChar w:fldCharType=\"begin\" w:fldLock=\"1\"/>";
    assert_eq!((count(locked), count("w:fldLock")), (2, 3), "{xml}");
    /* Each is written the way the file wrote it (issue #274). */
    let code = DATE.replace("d MMMM ", "");
    assert_eq!(count(&format!(" {code} ")), 3, "{xml}");
    let e = open(&bytes);
    assert_eq!(text(&e), [SIGNED; 3].join("\n"));
    assert!((0..3).all(|n| field_of(&e, n).is_locked()));
}

/// Nothing is what it shows, and that stays: no page number moves in.
#[test]
fn a_locked_page_number_without_a_result_stays_empty() {
    let empty = "<w:fldSimple w:instr=\" PAGE \" w:fldLock=\"1\"/>".to_owned();
    for code in [empty, field(LOCK, "PAGE", "")] {
        let source = file(&paragraph(&[run("Page "), code].concat()), &paragraph(""));
        let mut e = open(&source);
        assert_eq!(text(&e), "Page ");
        let saved = parts(&save(&mut e));
        assert_eq!(
            saved["word/document.xml"],
            parts(&source)["word/document.xml"]
        );
        let typed = Command::InsertText {
            at: Some(bpos_top(0, 0)),
            text: "x".into(),
        };
        ok(&mut e, typed);
        let saved = parts(&save(&mut e));
        let kept = saved["word/document.xml"]
            .matches("w:fldLock=\"1\"")
            .count();
        assert_eq!(kept, 1, "{}", saved["word/document.xml"]);
    }
}

fn copied(e: &mut Engine, from: u32, to: (u32, u32)) -> String {
    let range = BridgeLogicalRange {
        start: bpos_top(from, 0),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
    let include_docx = Some(false);
    match ok(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("{other:?}"),
    }
}

fn pasted(html: &str) -> Engine {
    let mut e = open(&file(&paragraph(""), &paragraph("")));
    ok(
        &mut e,
        Command::PasteHtml {
            html: html.into(),
            media: Vec::new(),
        },
    );
    e
}

#[test]
fn a_copy_is_locked_like_the_field() {
    let mut e = open(&dated(LOCK));
    let html = copied(&mut e, 0, (0, 24));
    let copy = pasted(&html);
    assert_eq!(text(&copy), "Signed on 1 January 2020");
    assert!(field_of(&copy, 0).is_locked(), "{html}");
    assert_eq!(worked_out(&copy), [""; 0]);

    let mut free = open(&dated(""));
    let html = copied(&mut free, 0, (0, 24));
    assert!(!field_of(&pasted(&html), 0).is_locked(), "{html}");

    /* One over several paragraphs, in Word's comments. */
    let mut e = open(&every_kind(LOCK));
    let copy = pasted(&copied(&mut e, 0, (3, 0)));
    assert!(text(&copy).starts_with("Intro\nOld one\t61\nOld two\t62"));
    let regions = copy.undo.current().toc_regions();
    assert!(regions[0].closed && regions[0].locked);
}

/// The reader finds what the page shows.
#[test]
fn a_locked_date_is_found_by_its_words() {
    for (lock, wanted) in [(LOCK, 1), ("", 0)] {
        let body = paragraph(&[run("Signed on "), field(lock, DATE, &run(SIGNED))].concat());
        let mut e = open(&file(&body, &paragraph("")));
        let find = Command::Find {
            query: bridge::FindQuery {
                text: "on 1 January 2020".into(),
                ..Default::default()
            },
            first_row: 0,
            rows: 5,
        };
        match ok(&mut e, find) {
            Event::FindResults { count, .. } => assert_eq!(count, wanted, "{lock}"),
            other => panic!("{other:?}"),
        }
    }
}

/// A crash brings the document back with its locks.
#[test]
fn a_recovered_field_is_still_locked() {
    let e = open(&every_kind(LOCK));
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut back = at_scale_1(DocumentTree::from_text("another"));
    let recover = Command::Recover {
        snapshot,
        log_tail: Vec::new(),
        renderer_downgrade: None,
        package: None,
    };
    ok(&mut back, recover);
    /* The shell loads them again. */
    back.fonts = e.fonts.clone();
    assert_eq!(text(&back), text(&e));
    assert!(!update(&mut back));
}
