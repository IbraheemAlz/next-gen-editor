//! Issue #1077 — the "Text Wrapping" break end to end: the page of a `.docx`
//! as Word for the web shows it (24 December 2026: lines of 20 pt, an object
//! of 80 x 70 pt at the left and one of 80 x 110 pt at the right, both beside
//! the line with the break), and `Command::InsertTextWrappingBreak`.

use super::*;
use format_docx::test_fixtures::settings_docx;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

fn run(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The bytes `from..to` of the first paragraph.
fn select(e: &mut Engine, from: u32, to: u32) {
    let (start, end) = (bpos_top(0, from), bpos_top(0, to));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

/// The break as Word writes it.
const ALL: &str = r#"<w:br w:type="textWrapping" w:clear="all"/>"#;
const SQUARE: &str = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// An object 80 pt wide at the `side` edge of the text, its top at the
/// paragraph's.
fn object(side: &str, height: u32, wrap: &str) -> String {
    let (cx, cy, id) = (80 * 12_700, height * 12_700, height);
    format!(
        "<w:r><w:drawing><wp:anchor xmlns:wp=\"{WP}\" behindDoc=\"0\" relativeHeight=\"{id}\" simplePos=\"0\" \
         locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"margin\"><wp:align>{side}</wp:align></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>{wrap}<wp:docPr id=\"{id}\" name=\"s\"/>\
         <a:graphic xmlns:a=\"{A}\"><a:graphicData uri=\"s\"><wps:wsp xmlns:wps=\"{WPS}\"><wps:spPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>\
         <a:ln><a:noFill/></a:ln></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData>\
         </a:graphic></wp:anchor></w:drawing></w:r>"
    )
}

/// `objects`, then `one`, `br` and `two two`, and a paragraph behind it.
fn source(objects: &str, br: &str, rtl: bool) -> Vec<u8> {
    let (bidi, mark) = if rtl {
        ("<w:bidi/>", "<w:rPr><w:rtl/></w:rPr>")
    } else {
        ("", "")
    };
    let ppr = format!(
        "<w:pPr>{bidi}<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"400\" \
         w:lineRule=\"exact\"/></w:pPr>"
    );
    let words = if rtl {
        ["واحد", "اثنان اثنان", "بعد"]
    } else {
        ["one", "two two", "next"]
    };
    let [one, two, next] = words.map(|t| format!("<w:t>{t}</w:t>"));
    let body = format!(
        "<w:p>{ppr}{objects}<w:r>{mark}{one}{br}{two}</w:r></w:p>\
         <w:p>{ppr}<w:r>{mark}{next}</w:r></w:p>"
    );
    let sect = "<w:sectPr><w:pgSz w:w=\"6000\" w:h=\"5600\"/><w:pgMar w:top=\"0\" w:right=\"0\" \
        w:bottom=\"0\" w:left=\"0\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/></w:sectPr>";
    settings_docx(&body, sect, "", "")
}

fn open(bytes: &[u8]) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.scale = 1.0;
        cfg.base_scale = 1.0;
        cfg.zoom = 1.0;
    }
    run(
        &mut e,
        Command::OpenDocument {
            bytes: bytes.to_vec(),
            format: DocFormat::Docx,
            name: Some("break.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

fn save(e: &mut Engine) -> Vec<u8> {
    let format = DocFormat::Docx;
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocument { format }) else {
        panic!("saved");
    };
    bytes
}

/// The part `name` of a package.
fn part(package: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name(name).expect("the part");
    part.read_to_string(&mut xml).expect("utf-8");
    xml
}

fn saved_xml(e: &mut Engine) -> String {
    part(&save(e), "word/document.xml")
}

/// The tops of the first paragraph's two lines and of the next paragraph, and
/// where the second line may start and end.
fn tops(e: &Engine) -> ([f32; 3], (f32, f32)) {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let blocks = &pages[0].blocks;
    let [first, next] = [0, 1].map(|i| blocks[i].as_paragraph().expect("text"));
    assert_eq!(first.lines.len(), 2);
    let top = first.origin.y;
    let line = &first.lines[1];
    let room = line.segment_range().map_or((0.0, 300.0), |s| (s.x0, s.x1));
    let lines = [first.lines[0].origin.y, line.origin.y, next.origin.y - top];
    (lines, room)
}

fn clears(value: &str) -> String {
    format!("<w:br w:type=\"textWrapping\" w:clear=\"{value}\"/>")
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.05, "{what}: got {got}, want {want}");
}

#[test]
fn the_next_line_starts_where_word_starts_it() {
    let (left, right) = (object("left", 70, SQUARE), object("right", 110, SQUARE));
    let free = "<wp:wrapNone/>";
    let (both, none) = (format!("{left}{right}"), String::new());
    let beside = format!("{}{}", object("left", 70, free), object("right", 110, free));
    /* The objects, the break, the second line's top in left-to-right text and
    in right-to-left text. */
    for (objects, clear, ltr, rtl) in [
        (&both, "all", 110.0, 110.0),
        (&both, "left", 70.0, 110.0),
        (&both, "right", 110.0, 70.0),
        (&both, "none", 20.0, 20.0),
        (&left, "left", 70.0, 20.0),
        (&left, "right", 20.0, 70.0),
        (&right, "left", 20.0, 110.0),
        (&right, "right", 110.0, 20.0),
        (&beside, "all", 20.0, 20.0),
        (&none, "all", 20.0, 20.0),
    ] {
        for (is_rtl, want) in [(false, ltr), (true, rtl)] {
            let what = format!("{clear}, rtl {is_rtl}");
            let bytes = source(objects, &clears(clear), is_rtl);
            let mut e = open(&bytes);
            let ([first, second, next], room) = tops(&e);
            near(first, 0.0, &what);
            near(second, want, &what);
            near(next, want + 20.0, &format!("{what}: the next paragraph"));
            if objects == &both {
                let left = if want < 70.0 { 80.0 } else { 0.0 };
                let right = if want < 110.0 { 220.0 } else { 300.0 };
                near(room.0, left, &what);
                near(room.1, right, &what);
            }
            assert_eq!(
                saved_xml(&mut e),
                part(&bytes, "word/document.xml"),
                "{what}: saved as it came"
            );
        }
    }
    let plain = open(&source(&both, "<w:br/>", false));
    near(tops(&plain).0[1], 20.0, "Shift+Enter");
}

/// The text of a table cell and of a header runs around the objects in it
/// (#138), so the break leads below them there too.
#[test]
fn in_a_cell_and_a_header_the_next_line_starts_below_the_objects() {
    use format_docx::test_fixtures::docx_of;
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let objects = [("left", 70), ("right", 110)]
        .map(|(side, height)| object(side, height, SQUARE))
        .concat()
        .replace("relativeFrom=\"margin\"", "relativeFrom=\"column\"");
    let text = |br: &str| {
        format!(
            "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"400\" \
             w:lineRule=\"exact\"/></w:pPr>{objects}<w:r><w:t>one</w:t>{br}<w:t>two two</w:t>\
             </w:r></w:p>"
        )
    };
    for (br, want) in [(ALL, 110.0), ("<w:br/>", 20.0)] {
        let text = text(br);
        let document = format!(
            "<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body><w:tbl><w:tblPr>\
             <w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"6000\"/>\
             </w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"6000\" w:type=\"dxa\"/></w:tcPr>{text}\
             </w:tc></w:tr></w:tbl><w:p/><w:sectPr><w:headerReference w:type=\"default\" \
             r:id=\"rId1\"/><w:pgSz w:w=\"8000\" w:h=\"16000\"/><w:pgMar w:top=\"1000\" \
             w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" w:header=\"400\" w:footer=\"400\" \
             w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
        );
        let header = format!("<w:hdr xmlns:w=\"{W}\">{text}</w:hdr>");
        let docx = docx_of(
            &document,
            &[("word/header1.xml", header.as_bytes())],
            &[("rId1", &format!("{R}/header"), "header1.xml")],
        );
        let doc = format_docx::read_docx(&docx).expect("read").document;
        let e = tests::test_engine_with_doc(doc);
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        let LayoutBlock::Table(table) = &pages[0].blocks[0] else {
            panic!("the table");
        };
        let header = pages[0].header.as_ref().expect("the header");
        let stories = [
            ("the cell", &table.rows[0].cells[0].content),
            ("the header", &header.blocks),
        ];
        for (story, blocks) in stories {
            let lines = &blocks[0].as_paragraph().expect("text").lines;
            assert_eq!(lines.len(), 2, "{story}, {br}");
            near(lines[0].origin.y, 0.0, story);
            near(lines[1].origin.y, want, &format!("{story}, {br}"));
        }
    }
}

/// Layout > Breaks > Text Wrapping in the document of the measurement: the
/// line goes below the deeper object, and Shift+Enter in its place does not.
#[test]
fn the_command_breaks_the_line_below_the_objects() {
    let both = format!(
        "{}{}",
        object("left", 70, SQUARE),
        object("right", 110, SQUARE)
    );
    let mut e = open(&source(&both, "<w:t xml:space=\"preserve\"> </w:t>", false));
    let before = saved_xml(&mut e);
    let depth = e.undo.depth();
    let start = {
        let doc = e.undo.current();
        doc.paragraph_text(0)
            .expect("text")
            .find("one ")
            .expect("one") as u32
            + 4
    };
    select(&mut e, start, start);
    run(&mut e, Command::InsertTextWrappingBreak);
    near(tops(&e).0[1], 110.0, "the command");
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    assert_eq!(caret, bpos_top(0, start + 3), "behind the break");
    let xml = saved_xml(&mut e);
    assert_eq!(xml.matches(ALL).count(), 1, "{xml}");
    let again = open(&save(&mut e));
    near(tops(&again).0[1], 110.0, "opened again");

    run(&mut e, Command::Undo);
    assert_eq!(saved_xml(&mut e), before);
    select(&mut e, start, start);
    let text = "\u{2028}".to_string();
    run(&mut e, Command::InsertText { at: None, text });
    near(tops(&e).0[1], 20.0, "Shift+Enter in the same place");
    assert!(!saved_xml(&mut e).contains("w:clear"));
}

/// Recorded in review mode, in place of what was selected: accepted it is the
/// break, rejected nothing of it is left.
#[test]
fn review_mode_records_the_break() {
    let changed = || {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("abcd"));
        let before = saved_xml(&mut e);
        run(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, 1, 3);
        run(&mut e, Command::InsertTextWrappingBreak);
        let xml = saved_xml(&mut e);
        let inserted = xml.split("<w:ins ").nth(1).expect("an insertion");
        assert!(
            inserted.split("</w:ins>").next().unwrap().contains(ALL),
            "{xml}"
        );
        assert!(xml.contains("<w:delText"), "{xml}");
        (e, before)
    };
    let (mut e, _) = changed();
    run(&mut e, Command::AcceptAllRevisions);
    assert_eq!(e.undo.current().paragraph_text(0), Some("a\u{2028}d"));
    assert_eq!(saved_xml(&mut e).matches(ALL).count(), 1);
    let (mut e, before) = changed();
    run(&mut e, Command::RejectAllRevisions);
    assert_eq!(saved_xml(&mut e), before);
}

/// It goes into a table and a header, as Shift+Enter does, and nowhere without
/// a caret.
#[test]
fn a_cell_and_a_header_take_the_break() {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("abcd"));
    select(&mut e, 4, 4);
    run(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
    run(&mut e, Command::InsertTextWrappingBreak);
    let xml = saved_xml(&mut e);
    let cell = xml.split("<w:tc>").nth(1).expect("the cell");
    assert!(cell.split("</w:tc>").next().unwrap().contains(ALL), "{xml}");

    run(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    run(&mut e, Command::InsertTextWrappingBreak);
    run(&mut e, Command::ExitHeaderFooter);
    let package = save(&mut e);
    assert_eq!(part(&package, "word/header1.xml").matches(ALL).count(), 1);
    assert_eq!(part(&package, "word/document.xml").matches(ALL).count(), 1);

    e.selection = None;
    let Event::Error { kind, .. } = apply(&mut e, Command::InsertTextWrappingBreak) else {
        panic!("no caret, no break");
    };
    assert_eq!(kind, Some(bridge::ErrorKind::NoSelection));
}
