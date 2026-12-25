//! Issue #968 — shapes, groups, charts, text boxes and form fields cross the
//! clipboard as what they are, through the commands of the shell.

use super::*;
use engine::html_object::travels_whole;
use engine::{Block, InlineObject, Paragraph};
use format_docx::test_fixtures as fx;

pub(super) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

pub(super) fn open(docx: &[u8]) -> Engine {
    Engine::new_headless(format_docx::read_docx(docx).expect("a document").document)
}

pub(super) fn saying(text: &str) -> Engine {
    Engine::new_headless(DocumentTree::from_blocks([Block::Paragraph(Paragraph {
        text: text.into(),
        ..Paragraph::default()
    })]))
}

pub(super) fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

/// Ctrl+A: the last paragraph's mark too, and with it the shapes anchored there
/// (issue #1105).
pub(super) fn select_all(e: &mut Engine) {
    ok(e, Command::SelectAll);
}

/// What a copy of the selection writes: plain text, HTML, our own HTML.
pub(super) fn copied(e: &mut Engine) -> (String, String, String) {
    let cmd = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload {
        plain,
        html,
        own_html,
        ..
    } = ok(e, cmd)
    else {
        panic!("no payload");
    };
    let own = own_html.unwrap_or_else(|| html.clone());
    (plain, html, own)
}

/// Paste `html` at the caret; what the reply says stayed behind.
pub(super) fn paste(e: &mut Engine, html: &str) -> Vec<bridge::PictureNotPasted> {
    let html = html.to_string();
    let evt = ok(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    pictures_not_pasted
}

fn objects(e: &Engine) -> Vec<InlineObject> {
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&e.undo.current().blocks, &mut |_, p| {
        let whole = p.inline_objects.iter().filter(|o| travels_whole(&o.kind));
        out.extend(whole.cloned());
    });
    out
}

/// How large the objects are that the pages paint; a horizontal line is as
/// wide as the page it is on.
fn sizes(e: &mut Engine) -> Vec<(i64, i64)> {
    let Event::ImageRects { images } = ok(e, Command::GetImageRects) else {
        panic!("rects");
    };
    let sizes = images.iter().map(|i| (i.width_emu, i.height_emu));
    sizes.filter(|&(_, height)| height > 100_000).collect()
}

pub(super) fn saved(e: &mut Engine) -> Vec<u8> {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("not saved");
    };
    bytes
}

fn labels(e: &Engine) -> Vec<String> {
    let charts = e.undo.current().charts.clone().unwrap_or_default();
    let all = objects(e);
    let parts = all.iter().filter_map(|o| o.kind.chart_part());
    parts
        .map(|part| charts.get(part).map_or("?".into(), |c| c.label()))
        .collect()
}

pub(super) fn recovered(snapshot: Vec<u8>, log_tail: Vec<Command>) -> Engine {
    let mut back = assemble_engine(None, None);
    let evt = ok(
        &mut back,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    back
}

#[test]
fn every_drawing_of_a_document_is_drawn_in_another_one() {
    let mut a = open(&fx::shapes_docx());
    let want = sizes(&mut a);
    select_all(&mut a);
    let (plain, html, own) = copied(&mut a);
    assert!(!plain.contains('\u{FFFC}') && !html.contains('\u{FFFC}'));

    let mut b = saying("There");
    let depth = b.undo.depth();
    assert_eq!(paste(&mut b, &own), []);
    assert_eq!(sizes(&mut b), want);
    assert_eq!(b.undo.depth(), depth + 1);
    let mut again = open(&saved(&mut b));
    assert_eq!(sizes(&mut again), want);
    ok(&mut b, Command::Undo);
    assert_eq!(sizes(&mut b), []);
}

/// Issue #1129 — what is pasted is another drawing than the one copied: it has
/// another number in the file, and those of the file keep theirs.
#[test]
fn a_pasted_drawing_has_a_number_of_its_own() {
    let shared = |docx: &[u8]| {
        let doc = format_docx::read_docx(docx).expect("a document").document;
        doc.source_package
            .expect("its package")
            .drawings_alike
            .clone()
    };
    let file = fx::shapes_docx();
    let mut a = open(&file);
    select_all(&mut a);
    let (.., own) = copied(&mut a);
    let mut b = saying("There");
    for (e, alike) in [(&mut a, shared(&file)), (&mut b, Vec::new())] {
        let before = objects(e).len();
        assert_eq!((paste(e, &own), paste(e, &own)), (vec![], vec![]));
        assert!(objects(e).len() > before);
        assert_eq!(shared(&saved(e)), alike);
    }
}

#[test]
fn a_chart_is_copied_moved_and_recovered() {
    let docx = fx::one_chart_docx(&fx::chart_part_xml(
        Some("Sales"),
        &fx::bar_plot_xml("col", "clustered"),
        None,
    ));
    let mut e = open(&docx);
    let at = e
        .undo
        .current()
        .blocks
        .iter()
        .position(|b| {
            b.as_paragraph()
                .is_some_and(|p| !p.inline_objects.is_empty())
        })
        .expect("the chart") as u32;
    select(&mut e, (at, 0), (at, 3));
    let (plain, html, own) = copied(&mut e);
    assert_eq!(plain, "");
    assert!(html.contains("Chart: Sales"), "other programs get its name");

    /* A copy behind it. */
    select(&mut e, (at, 3), (at, 3));
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let range = BridgeLogicalRange {
        start: bpos_top(at, 3),
        end: bpos_top(at, 3),
    };
    let tail = vec![
        Command::SetSelection {
            caret: range.end.clone(),
            range,
        },
        Command::PasteHtml {
            html: own.clone(),
            media: Vec::new(),
        },
    ];
    assert_eq!(paste(&mut e, &own), []);
    assert_eq!(labels(&e), ["Chart: Sales", "Chart: Sales"]);
    assert_eq!(sizes(&mut e).len(), 2);
    let bytes = saved(&mut e);
    assert_eq!(labels(&open(&bytes)), ["Chart: Sales", "Chart: Sales"]);

    /* The journal pastes it again, a snapshot has it. */
    let mut back = recovered(snapshot, tail);
    assert_eq!(labels(&back), ["Chart: Sales", "Chart: Sales"]);
    assert_eq!(saved(&mut back), bytes);
    let mut back = recovered(e.snapshot_bytes().expect("a snapshot"), Vec::new());
    assert_eq!(labels(&back), ["Chart: Sales", "Chart: Sales"]);
    assert_eq!(saved(&mut back), bytes);

    /* Cut and pasted, it is the one it was. */
    let mut e = open(&docx);
    select(&mut e, (at, 0), (at, 3));
    let part = objects(&e)[0]
        .kind
        .chart_part()
        .expect("a chart")
        .to_string();
    let cut = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(&mut e, cut);
    assert!(objects(&e).is_empty());
    assert_eq!(paste(&mut e, &own), []);
    assert_eq!(objects(&e)[0].kind.chart_part(), Some(part.as_str()));
    assert_eq!(labels(&open(&saved(&mut e))), ["Chart: Sales"]);
}

/// A graphic of SmartArt: three parts nothing but a move can take along.
fn smart_art() -> Vec<u8> {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let dgm = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let dsp = "http://schemas.microsoft.com/office/drawing/2008/diagram";
    let xml = format!(
        "<w:document xmlns:w=\"{w}\" xmlns:r=\"{office}\" xmlns:a=\"{a}\" xmlns:wp=\"{wp}\">\
         <w:body><w:p><w:r><w:t>Steps: </w:t></w:r><w:r><w:drawing><wp:inline>\
         <wp:extent cx=\"2000000\" cy=\"1000000\"/><wp:docPr id=\"1\" name=\"D\"/><a:graphic>\
         <a:graphicData uri=\"{dgm}\"><dgm:relIds xmlns:dgm=\"{dgm}\" r:dm=\"rId1\"/>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"
    );
    let data = format!(
        "<dgm:dataModel xmlns:dgm=\"{dgm}\"><dgm:extLst><a:ext xmlns:a=\"{a}\" uri=\"x\">\
         <dsp:dataModelExt xmlns:dsp=\"{dsp}\" relId=\"rId6\"/></a:ext></dgm:extLst>\
         </dgm:dataModel>"
    );
    let drawing = format!(
        "<dsp:drawing xmlns:dsp=\"{dsp}\" xmlns:a=\"{a}\"><dsp:spTree><dsp:sp modelId=\"1\">\
         <dsp:spPr><a:xfrm><a:off x=\"100\" y=\"200\"/><a:ext cx=\"900000\" cy=\"900000\"/>\
         </a:xfrm><a:prstGeom prst=\"rect\"/></dsp:spPr><dsp:txBody><a:bodyPr/><a:p>\
         <a:pPr algn=\"ctr\"/><a:r><a:t>Step one</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>"
    );
    fx::docx_of(
        &xml,
        &[
            ("word/diagrams/data1.xml", data.as_bytes()),
            ("word/diagrams/drawing1.xml", drawing.as_bytes()),
        ],
        &[
            (
                "rId1",
                &format!("{office}/diagramData"),
                "diagrams/data1.xml",
            ),
            (
                "rId6",
                "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing",
                "diagrams/drawing1.xml",
            ),
        ],
    )
}

#[test]
fn a_drawing_only_its_document_can_show_is_moved_or_leaves_its_text() {
    let mut e = open(&smart_art());
    let whole = objects(&e)[0].clone();
    let len = e.undo.current().blocks[0]
        .as_paragraph()
        .unwrap()
        .text
        .len() as u32;
    select(&mut e, (0, 0), (0, len));
    let (plain, _, own) = copied(&mut e);
    assert_eq!(plain, "Steps: ");
    /* While it stands there, a second one would share its data. */
    for mut e in [open(&smart_art()), saying("There")] {
        let end = e.undo.current().blocks[0]
            .as_paragraph()
            .unwrap()
            .text
            .len() as u32;
        let before = objects(&e).len();
        select(&mut e, (0, end), (0, end));
        let left = paste(&mut e, &own);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].reason, bridge::PictureSkipReason::Drawing);
        assert_eq!(objects(&e).len(), before);
        let text = &e.undo.current().blocks[0].as_paragraph().unwrap().text;
        assert!(text.ends_with("Steps: Step one"), "{text}");
    }
    /* Moved it is the same one. */
    let cut = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(&mut e, cut);
    assert_eq!(paste(&mut e, &own), []);
    let moved = objects(&e)[0].clone();
    assert_eq!(moved.drawing, whole.drawing);
    let mut back = open(&saved(&mut e));
    assert_eq!(objects(&back)[0].drawing, whole.drawing);
    assert_eq!(sizes(&mut back), [(2_000_000, 1_000_000)]);
}

#[test]
fn a_pasted_shape_is_tracked_and_can_be_refused() {
    let mut a = open(&fx::shapes_docx());
    select_all(&mut a);
    let (_, _, own) = copied(&mut a);
    let mut b = saying("There");
    let before = saved(&mut b);
    ok(&mut b, Command::ToggleTrackChanges { enabled: true });
    assert_eq!(paste(&mut b, &own), []);
    assert_eq!(objects(&b).len(), objects(&a).len());
    let mut tracked = open(&saved(&mut b));
    assert_eq!(objects(&tracked).len(), objects(&a).len());
    ok(&mut tracked, Command::RejectAllRevisions);
    assert!(objects(&tracked).is_empty());
    let text = |e: &Engine| e.undo.current().to_plain_text();
    assert_eq!(text(&tracked), text(&open(&before)));
}

/// Check boxes, lists and blanks of a form: in the new document they have
/// their names, entries and values, and take new ones.
#[test]
fn the_fields_of_a_form_are_fields_of_another_document() {
    let mut a = open(&fx::form_fields_docx(""));
    select_all(&mut a);
    let (_, _, own) = copied(&mut a);
    let mut b = saying("");
    assert_eq!(paste(&mut b, &own), []);
    let kinds = |e: &Engine| -> Vec<_> { objects(e).into_iter().map(|o| o.kind).collect() };
    let blanks = |e: &Engine| -> Vec<_> {
        let blocks = &e.undo.current().blocks;
        let all = blocks.iter().filter_map(Block::as_paragraph);
        all.flat_map(|p| {
            let field = |f: &engine::Field| {
                let settings = f
                    .source
                    .as_ref()
                    .map(|s| String::from_utf8_lossy(&s.open).into_owned());
                let limit = settings.is_some_and(|s| s.contains("w:maxLength"));
                (
                    f.instruction.clone(),
                    p.text[f.start as usize..f.end as usize].to_string(),
                    limit,
                )
            };
            p.fields.iter().map(field).collect::<Vec<_>>()
        })
        .collect()
    };
    assert!(
        kinds(&a).len() > 2 && blanks(&a).iter().any(|b| b.2),
        "{:?}",
        blanks(&a)
    );
    assert_eq!(kinds(&b), kinds(&a));
    assert_eq!(blanks(&b), blanks(&a));
    let again = open(&saved(&mut b));
    assert_eq!(kinds(&again), kinds(&a));
    assert_eq!(blanks(&again), blanks(&a));
}
