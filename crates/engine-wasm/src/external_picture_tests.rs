//! Issue #225 — a picture whose file is not in the document: its frame on the
//! page, its words for a screen reader and in the PDF, the commands that act
//! on it, and what a copy of it says.

use super::pdf_semantics_tests::{engine_with, export, pdf_text};
use super::story_tab_tests::apply;
use super::*;
use bridge::{PictureNotPasted, PictureSkipReason};
use format_docx::test_fixtures::{external_picture_run, external_pictures_docx, pictures_package};
use layout::{DrawingBox, DrawingItem};

const PHOTO: &str = "Linked picture: My photo.png";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn open(docx: &[u8]) -> Engine {
    engine_with(format_docx::read_docx(docx).expect("reads").document)
}

/// The drawings in the lines of the body's paragraphs, then the floating ones.
fn frames(e: &Engine) -> Vec<Arc<DrawingBox>> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut out = Vec::new();
    for page in &pages {
        for block in &page.blocks {
            let LayoutBlock::Paragraph(p) = block else {
                continue;
            };
            let glyphs = p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs);
            out.extend(glyphs.filter_map(|g| match &g.inline_picture {
                Some(layout::InlinePicture::Drawing(d)) => Some(d.clone()),
                _ => None,
            }));
        }
        out.extend(page.floats.iter().filter_map(|f| f.drawing.clone()));
    }
    out
}

/// What a frame says, held to its box.
fn label(frame: &DrawingBox) -> String {
    let mut said = Vec::new();
    for item in &frame.items {
        let DrawingItem::Text(text) = item else {
            continue;
        };
        for block in &text.blocks {
            let LayoutBlock::Paragraph(p) = block else {
                panic!("a label is a paragraph");
            };
            assert!(p.origin.y >= 0.0 && p.origin.y + p.size.height <= frame.size.height);
            for line in &p.lines {
                assert_eq!(line.height, p.lines[0].height, "even lines");
                let from = p.origin.x + line.origin.x;
                assert!(from >= 0.0 && from + line.width <= frame.size.width);
            }
        }
        said.extend(text.texts.iter().cloned());
    }
    said.join("|")
}

/// A picture of `size` EMU that is linked to `address`.
fn linked_to(address: &str, size: [i64; 2]) -> Engine {
    let image = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    let run = external_picture_run("r:link=\"rId10\"", size, "", false);
    let rows = [("rId10", image, address, true)];
    let body = format!("<w:p>{run}</w:p>");
    open(&pictures_package(&body, "<w:p/>", &rows, &[]))
}

#[test]
fn the_frame_says_which_file_is_missing() {
    let all = frames(&open(&external_pictures_docx()));
    let said: Vec<String> = all.iter().map(|f| label(f)).collect();
    /* In the line; the group, which draws its pictures; the one in VML; the
    floating one. */
    let logo = "Linked picture: logo.png";
    assert_eq!(said, [PHOTO, "", logo, logo]);
    for frame in &all {
        assert_eq!((frame.size.width, frame.size.height), (144.0, 72.0));
    }
}

/// Where the name has no room only the kind stands there, and where that has
/// none, nothing. What stands there is inside the frame (`label`).
#[test]
fn a_frame_says_as_much_as_it_has_room_for() {
    let long = "https://a.example/IMG_20261224_101522_a_long_name_without_a_blank.png";
    let said = |address, size| label(&frames(&linked_to(address, size))[0]);
    let named = "Linked picture: IMG_20261224_101522_a_long_name_without_a_blank.png";
    assert_eq!(said(long, [2_743_200, 1_828_800]), named);
    assert_eq!(said(long, [914_400, 1_828_800]), named);
    assert_eq!(said(long, [914_400, 685_800]), "Linked picture");
    assert_eq!(said(long, [228_600, 228_600]), "");
    let heights = [914_400, 457_200, 342_900, 285_750, 228_600, 190_500, 95_250];
    let shown = heights.map(|h| said(long, [800_100, h]).len());
    assert!(shown.is_sorted_by(|a, b| a >= b), "{shown:?}");
    assert_eq!((shown[0], shown[6]), ("Linked picture".len(), 0));
    /* The name an address does not say. */
    let data = "data:image/png;base64,AAAA";
    assert_eq!(said(data, [1_828_800, 914_400]), "Linked picture");
    let arabic = "file:///C:\\%D8%B5%D9%88%D8%B1%D8%A9.jpg";
    assert_eq!(
        said(arabic, [1_828_800, 914_400]),
        "Linked picture: صورة.jpg"
    );
}

#[test]
fn a_screen_reader_and_the_pdf_say_it_too() {
    let e = open(&external_pictures_docx());
    let mirror = format!("{:?}", e.build_a11y_nodes());
    let alt = |words: &str| format!("alt: Some({words:?})");
    assert_eq!(mirror.matches(&alt(PHOTO)).count(), 2, "{mirror}");
    /* What somebody wrote about a picture says more. */
    assert_eq!(mirror.matches(&alt("The logo")).count(), 1);
    let pdf = pdf_text(&export(&e, format_pdf::PdfProfile::Ua1));
    assert!(pdf.contains("/Alt (Linked picture: My photo.png)"));
    assert!(pdf.contains("/Alt (The logo)"));
    for address in ["writer", "pictures.example"] {
        assert!(!pdf.contains(address) && !mirror.contains(address));
    }
}

fn saved(e: &mut Engine) -> DocumentTree {
    let cmd = Command::SaveDocument {
        format: DocFormat::Docx,
    };
    match ok(e, cmd) {
        Event::DocumentSaved { bytes, .. } => {
            format_docx::read_docx(&bytes).expect("reads").document
        }
        other => panic!("{other:?}"),
    }
}

/// The first object of a body paragraph: what it says and its size.
fn first(doc: &DocumentTree, block: usize) -> (Option<String>, [i64; 2]) {
    let object = &doc.blocks[block]
        .as_paragraph()
        .expect("text")
        .inline_objects[0];
    let engine::InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = object.kind
    else {
        panic!("{object:?}");
    };
    (object.external_picture(), [width_emu, height_emu])
}

#[test]
fn it_is_sized_and_moved_like_a_picture() {
    let mut e = open(&external_pictures_docx());
    let steps = e.undo.current_step();
    let resize = Command::ResizeImage {
        path: BridgeBlockPath::top(0),
        at: 7,
        width_emu: 914_400,
        height_emu: 457_200,
        story: Vec::new(),
    };
    ok(&mut e, resize);
    assert_ne!(e.undo.current_step(), steps);
    let small = (Some(PHOTO.to_string()), [914_400, 457_200]);
    assert_eq!(first(e.undo.current(), 0), small);
    let drag = Command::MoveImage {
        path: BridgeBlockPath::top(1),
        at: 0,
        offset_h_emu: 12_700,
        offset_v_emu: 25_400,
        story: Vec::new(),
    };
    ok(&mut e, drag);
    let doc = saved(&mut e);
    assert_eq!(first(&doc, 0), small);
    let object = &doc.blocks[1].as_paragraph().expect("text").inline_objects[0];
    let anchor = object.anchor.as_deref().expect("floating");
    assert_eq!(anchor.position_h.offset, engine::FloatOffset::Emu(12_700));
    assert_eq!(
        first(&doc, 1).0.as_deref(),
        Some("Linked picture: logo.png")
    );
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(first(e.undo.current(), 0).1, [1_828_800, 914_400]);
}

/// A copy has the words of the frame and not the address; a paste says why the
/// picture is not there.
#[test]
fn a_copy_says_what_stayed_behind() {
    let mut e = open(&external_pictures_docx());
    let end = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("text")
        .text
        .len();
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, end as u32),
    };
    let caret = range.end.clone();
    ok(&mut e, Command::SetSelection { range, caret });
    let cmd = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload { html, .. } = ok(&mut e, cmd) else {
        panic!("a copy");
    };
    assert!(!html.contains("writer") && html.contains(PHOTO), "{html}");
    let mut other = engine_with(DocumentTree::from_text(""));
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = ok(
        &mut other,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    )
    else {
        panic!("a paste");
    };
    let one = PictureNotPasted {
        reason: PictureSkipReason::LinkedFile,
        count: 1,
    };
    assert_eq!(pictures_not_pasted, [one]);
    let p = other.undo.current().blocks[0]
        .as_paragraph()
        .expect("text")
        .clone();
    assert_eq!(p.text, format!("Before {PHOTO} after"));
    assert!(p.inline_objects.is_empty());
}

/// Names come from files: a restored one is as short as one that was read.
#[test]
fn a_restored_name_is_held_to_its_bound() {
    let mut drawing = engine::drawing::Drawing {
        file: Some("ن".repeat(5_000)),
        ..Default::default()
    };
    assert_eq!(drawing.repair_bounds(), 1);
    assert_eq!(drawing.file.as_deref(), Some(&*"ن".repeat(255)));
    assert_eq!(drawing.repair_bounds(), 0);
}
