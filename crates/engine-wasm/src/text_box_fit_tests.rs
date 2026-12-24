//! Issue #163 — a text box with "Resize shape to fit text" is as high as its
//! text: while one types, wherever it stands, and in the file.

use super::picture_command_tests::send;
use super::picture_wrap_tests::{open_docx, saved};
use super::story_tab_tests::engine_with;
use super::text_box_object_tests::{
    boxed, content, depth, go, objects, ok, opened, para, places, select, with_box,
};
use super::*;
use bridge::ImageRect;

const NAMESPACES: &str = "xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
     xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
     xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
     xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
     xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\"";

/// Three inches wide.
const WIDTH: i64 = 2_743_200;
const PT: i64 = engine::EMU_PER_PT;

/// What a test changes of the box Word's gallery puts in.
#[derive(Clone, Copy)]
struct Look<'a> {
    /// In points, as the file says it.
    height: i64,
    shape: &'a str,
    fit: &'a str,
    vert: &'a str,
    /// The lines of its one paragraph: 15 pt each, 10 pt behind the last.
    lines: usize,
}

const LOOK: Look<'static> = Look {
    height: 50,
    shape: "rect",
    fit: "<a:spAutoFit/>",
    vert: "horz",
    lines: 6,
};

fn story(lines: usize) -> String {
    let text = vec!["<w:t>line</w:t>"; lines].join("<w:br/>");
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"200\" w:line=\"300\" \
         w:lineRule=\"exact\"/></w:pPr><w:r>{text}</w:r></w:p>"
    )
}

/// The box as Word writes it, with its twin for older readers.
fn word_box(look: Look) -> String {
    let Look {
        height,
        shape,
        fit,
        vert,
        lines,
    } = look;
    let (cy, story) = (height * PT, story(lines));
    format!(
        "<w:r><mc:AlternateContent {NAMESPACES}><mc:Choice Requires=\"wps\"><w:drawing>\
         <wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" simplePos=\"0\" \
         relativeHeight=\"251659264\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" \
         allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\">\
         <wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\">\
         <wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{WIDTH}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:wrapTopAndBottom/>\
         <wp:docPr id=\"7\" name=\"Text Box 7\"/><wp:cNvGraphicFramePr/><a:graphic>\
         <a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp><wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"{WIDTH}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"{shape}\"><a:avLst/>\
         </a:prstGeom><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill><a:ln w=\"9525\">\
         <a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></wps:spPr><wps:txbx>\
         <w:txbxContent>{story}</w:txbxContent></wps:txbx><wps:bodyPr rot=\"0\" vert=\"{vert}\" \
         wrap=\"square\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" \
         anchor=\"t\" anchorCtr=\"0\">{fit}</wps:bodyPr></wps:wsp></a:graphicData></a:graphic>\
         </wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict>{twin}</w:pict></mc:Fallback>\
         </mc:AlternateContent></w:r>",
        twin = vml_box(height, "mso-fit-shape-to-text:t", lines),
    )
}

fn vml_box(height: i64, style: &str, lines: usize) -> String {
    format!(
        "<v:shape id=\"Text Box 7\" o:spid=\"_x0000_s1026\" style=\"position:absolute;\
         margin-left:0;margin-top:0;width:216pt;height:{height}pt;z-index:251659264\" \
         strokeweight=\".75pt\"><v:textbox style=\"{style}\"><w:txbxContent>{}</w:txbxContent>\
         </v:textbox><w10:wrap xmlns:w10=\"urn:schemas-microsoft-com:office:word\" \
         type=\"topAndBottom\"/></v:shape>",
        story(lines)
    )
}

fn file(run: &str) -> Vec<u8> {
    format_docx::test_fixtures::docx_with_body(&format!(
        "<w:p>{run}</w:p><w:p><w:r><w:t>below</w:t></w:r></w:p>"
    ))
}

fn first(e: &mut Engine) -> ImageRect {
    boxed(e, &EngineBlockPath::top(0), 0)
}

fn height_of(e: &mut Engine) -> i64 {
    first(e).height_emu
}

/// The height of `lines` lines in points: 15 each, the space behind them, the
/// insets above and below and the outline.
fn needed(lines: usize) -> i64 {
    let pt = lines as f64 * 15.0 + 10.0 + 7.2 + 0.75;
    (pt * PT as f64).round() as i64
}

/// Where the paragraph behind the box begins, whatever story is open.
fn below(e: &mut Engine) -> f32 {
    let laid = e.ensure_layout_snapshot(e.scale(), false, None);
    assert!(laid.is_ok(), "laid out");
    let snapshot = e.layout_snapshot.borrow();
    let page = &snapshot.as_ref().expect("a layout").pages[0];
    page.blocks.last().expect("the paragraph below").origin().y
}

fn into_text(e: &mut Engine) {
    let im = first(e);
    ok(e, select(&im));
    ok(e, Command::StepIn);
}

fn type_in(e: &mut Engine, text: &str) {
    let insert = Command::InsertText {
        at: None,
        text: text.into(),
    };
    ok(e, insert);
}

fn part(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("the body");
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut part, &mut xml).expect("UTF-8");
    xml
}

/// Word's gallery box is 110.6 pt high for six lines of Calibri 11 at 1.15
/// (92.65 pt), 10 pt behind them, 3.6 pt above and below and a line of 0.75 pt.
#[test]
fn a_box_is_as_high_as_its_text() {
    for lines in [1, 6, 9] {
        let look = Look { lines, ..LOOK };
        let mut e = opened(file(&word_box(look)));
        let high = needed(lines).max(LOOK.height * PT);
        assert_eq!(height_of(&mut e), high, "{lines} lines");
        let im = first(&mut e);
        let pt = im.rect.h / e.scale();
        assert!((pt - high as f32 / PT as f32).abs() < 0.01, "{pt}");
    }
}

/// What a file says about its size stays when it says no more, is about the
/// other direction, or is one shape of several.
#[test]
fn any_other_box_keeps_its_height() {
    let fixed = [
        (
            "no autofit",
            Look {
                fit: "<a:noAutofit/>",
                ..LOOK
            },
        ),
        ("silent", Look { fit: "", ..LOOK }),
        (
            "shrinks its text",
            Look {
                fit: "<a:normAutofit/>",
                ..LOOK
            },
        ),
        (
            "runs upwards",
            Look {
                vert: "vert270",
                ..LOOK
            },
        ),
        (
            "higher than its text",
            Look {
                height: 300,
                ..LOOK
            },
        ),
    ];
    for (what, look) in fixed {
        let mut e = opened(file(&word_box(look)));
        assert_eq!(height_of(&mut e), look.height * PT, "{what}");
    }
}

#[test]
fn a_vml_box_says_it_in_its_style() {
    let styles = [
        ("mso-fit-shape-to-text:t", needed(6)),
        ("mso-fit-shape-to-text:t;mso-next-textbox:#a", needed(6)),
        ("mso-fit-shape-to-text:f", 50 * PT),
        ("", 50 * PT),
        ("layout-flow:vertical;mso-fit-shape-to-text:t", 50 * PT),
    ];
    for (style, high) in styles {
        let vml = vml_box(50, style, 6);
        let run = format!("<w:r><w:pict {NAMESPACES}>{vml}</w:pict></w:r>");
        let mut e = opened(file(&run));
        assert_eq!(height_of(&mut e), high, "{style}");
    }
}

/// The text of an ellipse stands in the rectangle inside it: 71 % of its
/// height, whatever that is.
#[test]
fn a_shape_leaves_its_text_the_rectangle_inside_it() {
    let ellipse = Look {
        shape: "ellipse",
        ..LOOK
    };
    let mut e = opened(file(&word_box(ellipse)));
    let text = 6.0 * 15.0 + 10.0 + 7.2 + 0.75;
    let high = height_of(&mut e) as f64 / PT as f64;
    assert!((high * 0.5_f64.sqrt() - text).abs() < 0.3, "{high}");
}

/// Typing past the bottom makes the box higher and moves the text below it;
/// deleting brings both back. The height is no step of the history.
#[test]
fn it_grows_and_shrinks_with_what_is_typed() {
    let mut e = opened(file(&word_box(LOOK)));
    let (high, y) = (height_of(&mut e), below(&mut e));
    into_text(&mut e);
    let steps = depth(&e);
    type_in(&mut e, "one\u{2028}two\u{2028}three\u{2028}");
    assert_eq!(height_of(&mut e), high + 45 * PT);
    assert!((below(&mut e) - y - 45.0 * e.scale()).abs() < 0.1);
    assert_eq!(depth(&e), steps + 1);
    ok(&mut e, Command::Undo);
    assert_eq!(height_of(&mut e), high);
    assert!((below(&mut e) - y).abs() < 0.01);
    ok(&mut e, Command::Redo);
    assert_eq!(height_of(&mut e), high + 45 * PT);

    ok(&mut e, Command::SelectAll);
    type_in(&mut e, "short");
    assert_eq!(height_of(&mut e), needed(1), "under the height of the file");
    assert!(below(&mut e) < y);
}

/// A box may stand in a cell, a header or another box, and the one around it
/// grows with it.
#[test]
fn it_grows_wherever_it_stands() {
    for (place, e, _) in places() {
        let mut e = engine_with(fitted(e.undo.current()));
        let im = go(&mut e, place);
        let one = im.height_emu;
        assert!(one < 914_400, "{place}: as high as one line, {one}");
        if place == "header" {
            /* Its text cannot be entered yet (#162). */
            reopens_the_same(&mut e, place);
            continue;
        }
        ok(&mut e, select(&im));
        ok(&mut e, Command::StepIn);
        type_in(&mut e, "\u{2028}\u{2028}");
        let mut all = objects(&mut e).into_iter();
        let now = all.find(|now| (&now.path, now.at, &now.story) == (&im.path, im.at, &im.story));
        let three = now.expect("the same box").height_emu;
        /* Two more lines of 18.4 pt. */
        let grown = three - one - 36 * PT - PT * 4 / 5;
        assert!(grown.abs() <= PT / 10, "{place}: {one} -> {three}");
        assert_eq!(warm(&mut e), cold(&mut e), "{place}");
        reopens_the_same(&mut e, place);
    }
}

/// Every box of `doc` fits its text.
fn fitted(doc: &DocumentTree) -> DocumentTree {
    fn all(blocks: &mut [engine::Block]) {
        for block in blocks {
            match block {
                engine::Block::Paragraph(p) => {
                    for io in &mut p.inline_objects {
                        if let engine::InlineKind::TextBox { story, .. } = &mut io.kind {
                            (story.auto_fit, story.dirty) = (true, true);
                            all(&mut story.body);
                        }
                    }
                }
                engine::Block::Table(t) => {
                    let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
                    cells.for_each(|c| all(&mut c.blocks));
                }
            }
        }
    }
    let mut doc = doc.clone();
    let mut blocks: Vec<_> = doc.blocks.iter().cloned().collect();
    all(&mut blocks);
    doc.blocks = blocks.into_iter().collect();
    doc.headers.values_mut().for_each(|b| all(b));
    doc
}

fn warm(e: &mut Engine) -> Vec<(i64, i64)> {
    let sizes = objects(e)
        .into_iter()
        .map(|im| (im.width_emu, im.height_emu));
    sizes.collect()
}

fn cold(e: &mut Engine) -> Vec<(i64, i64)> {
    e.layout_cache.borrow_mut().clear();
    text_box_fit::forget_measured();
    e.invalidate_layout_snapshot();
    let _whole = incremental_layout::FullLayouts::on();
    warm(e)
}

fn reopens_the_same(e: &mut Engine, what: &str) {
    let bytes = saved(e);
    let shown = warm(e);
    let mut again = opened(bytes.clone());
    if what == "header" {
        go(&mut again, what);
    }
    assert_eq!(warm(&mut again), shown, "{what}");
    assert_eq!(
        part(&saved(&mut again)),
        part(&bytes),
        "{what}: a second save"
    );
}

/// The file has the height that is shown, in the shape, its frame and the
/// twin; a box nobody typed in keeps every byte.
#[test]
fn the_file_gets_the_height_that_is_shown() {
    let bytes = file(&word_box(LOOK));
    let mut e = opened(bytes.clone());
    assert_eq!(
        height_of(&mut e),
        needed(6),
        "shown higher than the file says"
    );
    assert_eq!(part(&saved(&mut e)), part(&bytes));

    into_text(&mut e);
    type_in(&mut e, "\u{2028}");
    let high = needed(7);
    assert_eq!(height_of(&mut e), high);
    let xml = part(&saved(&mut e));
    assert!(
        xml.contains(&format!("<wp:extent cx=\"{WIDTH}\" cy=\"{high}\"/>")),
        "{xml}"
    );
    assert!(
        xml.contains(&format!("<a:ext cx=\"{WIDTH}\" cy=\"{high}\"/>")),
        "{xml}"
    );
    assert!(xml.contains("height:122.95pt"), "{xml}");
    assert!(xml.contains("<a:spAutoFit/>") && xml.contains("mso-fit-shape-to-text:t"));
    reopens_the_same(&mut e, "body");
}

/// The width is the user's, the height the text's.
#[test]
fn a_new_width_sets_the_text_again() {
    let mut e = opened(file(&word_box(Look {
        height: 300,
        ..LOOK
    })));
    let resize = |width_emu, height_emu| Command::ResizeImage {
        path: engine_to_bridge_path(EngineBlockPath::top(0)),
        at: 0,
        width_emu,
        height_emu,
        story: vec![],
    };
    /* Pulled at the bottom: from now on it is as high as its text. */
    let steps = depth(&e);
    ok(&mut e, resize(WIDTH, 200 * PT));
    assert_eq!(height_of(&mut e), needed(6));
    assert_eq!(depth(&e), steps + 1);
    let doc = content(&e);
    ok(&mut e, resize(WIDTH, 90 * PT));
    assert_eq!(content(&e), doc);
    assert_eq!(depth(&e), steps + 1, "nothing to undo");

    /* 14.4 of the 28 pt are insets: "line" breaks in two. */
    ok(&mut e, resize(28 * PT, 10 * PT));
    let im = first(&mut e);
    assert_eq!((im.width_emu, im.height_emu), (28 * PT, needed(12)));
    ok(&mut e, Command::Undo);
    assert_eq!(height_of(&mut e), needed(6));
    ok(&mut e, Command::Undo);
    assert_eq!(height_of(&mut e), 300 * PT, "as the file says");
    reopens_the_same(&mut e, "body");
}

/// The height follows what the text takes from elsewhere: the cached
/// paragraph is not found again under the old one.
#[test]
fn a_changed_style_changes_the_height() {
    let doc = with_box(
        &DocumentTree::from_blocks([para("host"), para("below")]),
        EnginePos::new(EngineBlockPath::top(0), 0),
        vec![para("one"), para("two")],
    );
    let mut e = engine_with(fitted(&doc));
    let small = height_of(&mut e);
    let mut doc = e.undo.current().clone();
    doc.style_run_defaults.font_size = Some(40.0);
    e.undo.push(doc);
    let large = height_of(&mut e);
    assert!(large > small * 2, "{small} -> {large}");
    assert_eq!(warm(&mut e), cold(&mut e));
}

/// A document written by nobody: a box as wide as a letter, one that is all
/// inset, and boxes in boxes past the depth that is laid out.
#[test]
fn a_box_without_room_still_ends() {
    let mut doc = with_box(
        &DocumentTree::from_blocks([para("host"), para("below")]),
        EnginePos::new(EngineBlockPath::top(0), 0),
        vec![para(&"text ".repeat(400))],
    );
    for _ in 0..4 {
        let inner: Vec<_> = doc.blocks.iter().cloned().collect();
        let host = DocumentTree::from_blocks([para("host"), para("below")]);
        doc = with_box(&host, EnginePos::new(EngineBlockPath::top(0), 0), inner);
    }
    let mut e = engine_with(fitted(&doc));
    for width in [1, 200_000, engine::MAX_DRAWING_EMU] {
        let resize = Command::ResizeImage {
            path: engine_to_bridge_path(EngineBlockPath::top(0)),
            at: 0,
            width_emu: width,
            height_emu: 1,
            story: vec![],
        };
        ok(&mut e, resize);
        let high = height_of(&mut e);
        assert!(
            (1..=engine::MAX_DRAWING_EMU).contains(&high),
            "{width}: {high}"
        );
    }
    let bytes = saved(&mut e);
    assert!(!matches!(
        send(&mut e, open_docx(bytes)),
        Event::Error { .. }
    ));
}
