//! Issue #1100 - what floats in a table inside a table stands in its own
//! cell, at any depth: painted, listed under its address, moved, entered,
//! saved, exported, also on the second page of a table that is cut.

use super::picture_command_tests::{apply, the_picture, with_picture};
use super::*;
use bridge::ImageWrapMode as Mode;
use render::scene::DisplayCmd;

fn block(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn table(rows: Vec<Vec<engine::Block>>) -> engine::Block {
    let cell = |blocks| engine::TableCell {
        blocks,
        ..Default::default()
    };
    engine::Block::Table(engine::Table {
        grid: vec![1200, 7000],
        rows: rows
            .into_iter()
            .map(|content| engine::TableRow {
                cells: vec![cell(vec![block("side")]), cell(content)],
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    })
}

fn into_row(at: EngineBlockPath, row: u32) -> EngineBlockPath {
    at.push(EnginePathStep::Cell { row, col: 1 })
        .push(EnginePathStep::Block(0))
}

/// `depth` tables one in the other, and the way to the paragraph in the
/// middle of them.
fn tables(depth: usize) -> (DocumentTree, EngineBlockPath) {
    let mut content = vec![block("in the middle")];
    let mut path = EngineBlockPath::top(1);
    for _ in 0..depth {
        content = vec![table(vec![content]), block("")];
        path = into_row(path, 0);
    }
    let mut doc = DocumentTree::from_paragraphs(["intro".to_string()]);
    doc.blocks.push_back(content.remove(0));
    doc.blocks.push_back(block("outro"));
    (doc, path)
}

fn wrap(im: &bridge::ImageRect, wrap: Mode) -> Command {
    Command::SetImageWrap {
        path: im.path.clone(),
        at: im.at,
        wrap,
        story: im.story.clone(),
        place: None,
    }
}

/// Where the page paints its one picture.
fn painted(e: &Engine) -> [f64; 4] {
    let (pages, _, _, _) = e.build_pages(e.scale(), false, None).expect("layout");
    let cmds = render::scene::build_document_scene(&pages, render::scene::PAGE_GAP_PT * e.scale());
    let mut at = cmds.cmds.iter().filter_map(|c| match c {
        DisplayCmd::DrawImage { rect, .. } => Some([rect.x0, rect.y0, rect.x1, rect.y1]),
        _ => None,
    });
    let only = at.next().expect("a picture is painted");
    assert_eq!(at.next(), None);
    only
}

#[track_caller]
fn shown_where_listed(e: &mut Engine, what: &str) -> bridge::ImageRect {
    let im = the_picture(e);
    let r = &im.rect;
    let listed = [r.x, r.y, r.x + r.w, r.y + r.h].map(f64::from);
    let painted = painted(e);
    let off = listed.iter().zip(painted).map(|(a, b)| (a - b).abs());
    assert!(
        off.fold(0.0, f64::max) < 0.05,
        "{what}: {listed:?}, {painted:?}"
    );
    im
}

#[test]
fn a_picture_floats_in_its_own_cell_at_any_depth() {
    for depth in 1..=5 {
        let what = format!("{depth} deep");
        let (doc, path) = tables(depth);
        let mut e = tests::test_engine_with_doc(with_picture(&doc, path.clone()));
        let inline = the_picture(&mut e);
        assert!(inline.can_float, "{what}");
        apply(&mut e, wrap(&inline, Mode::InFrontOfText));
        let im = shown_where_listed(&mut e, &what);
        assert_eq!(bridge_to_engine_path(im.path.clone()), path, "{what}");
        assert_eq!((im.floating, im.wrap), (true, Some(Mode::InFrontOfText)));
        /* It stays where it stood, measured from its own cell. */
        assert!((im.rect.x - inline.rect.x).abs() < 0.05, "{what}");
        assert!((im.rect.y - inline.rect.y).abs() < 0.05, "{what}");
        assert!((im.frame_x - inline.frame_x).abs() < 0.05, "{what}");

        let to = Command::MoveImage {
            path: im.path.clone(),
            at: im.at,
            offset_h_emu: 254_000,
            offset_v_emu: 127_000,
            story: Vec::new(),
        };
        apply(&mut e, to);
        let moved = shown_where_listed(&mut e, &what);
        let pt = e.scale();
        assert!(
            (moved.rect.x - im.frame_x - 20.0 * pt).abs() < 0.05,
            "{what}"
        );
        assert!(
            (moved.rect.y - im.frame_y - 10.0 * pt).abs() < 0.05,
            "{what}"
        );

        let Event::PdfExported { bytes, notes, .. } = apply(&mut e, pdf()) else {
            panic!("{what}: no PDF");
        };
        assert!(notes.is_empty(), "{what}: {notes:?}");
        let has = |part: &[u8]| bytes.windows(part.len()).any(|w| w == part);
        assert!(has(b"/Subtype /Image"), "{what}: the PDF shows it");

        let save = Command::SaveDocument {
            format: DocFormat::Docx,
        };
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, save) else {
            panic!("{what}: not saved");
        };
        let mut again = tests::test_engine_with_doc(DocumentTree::new());
        let open = Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            password: None,
            defaults: None,
            limits: None,
        };
        apply(&mut again, open);
        let back = shown_where_listed(&mut again, &what);
        assert_eq!((&back.path, back.floating), (&moved.path, true), "{what}");
    }
}

fn pdf() -> Command {
    Command::ExportPdf {
        conformance: bridge::PdfConformance::Plain,
        page_background: None,
    }
}

/// A row of the inner table that stands on the second page counts from there
/// on the page, from the table's start in the document.
#[test]
fn the_address_counts_the_rows_of_a_cut_table_from_its_start() {
    let rows = (0..70)
        .map(|i| vec![block(&format!("row {i}")), block("more")])
        .collect();
    let mut doc = DocumentTree::from_paragraphs(["intro".to_string()]);
    doc.blocks
        .push_back(table(vec![vec![table(rows), block("")]]));
    let path = into_row(into_row(EngineBlockPath::top(1), 0), 60);
    assert!(doc.paragraph_at_path(&path).is_some());
    let mut e = tests::test_engine_with_doc(with_picture(&doc, path.clone()));
    let inline = the_picture(&mut e);
    let (pages, ..) = e.build_pages(e.scale(), false, None).expect("layout");
    assert!(inline.rect.y > pages[0].size.height, "{inline:?}");
    apply(&mut e, wrap(&inline, Mode::Square));
    let im = shown_where_listed(&mut e, "row 60");
    assert_eq!(bridge_to_engine_path(im.path.clone()), path);
    assert!(
        im.floating && (im.rect.y - inline.rect.y).abs() < 0.05,
        "{im:?}"
    );
}

/// A text box in a nested cell shows its text, and a click goes into it.
#[test]
fn a_text_box_in_a_nested_cell_is_shown_and_entered() {
    let (doc, path) = tables(2);
    let at = EnginePos::new(path.clone(), 0);
    let (doc, host, at) = doc.insert_text_box_at(at, 1_270_000, 635_000);
    assert_eq!(host, path);
    let mut e = tests::test_engine_with_doc(doc);
    let (pages, paths) = {
        let (pages, _, paths, _) = e.build_pages(e.scale(), false, None).expect("layout");
        (pages, paths)
    };
    let boxed: Vec<_> = pages[0].floats.iter().collect();
    let [f] = boxed[..] else {
        panic!("{} floats", boxed.len());
    };
    assert_eq!(float_host_path(&paths[0], f), Some(path));
    assert!(!f.text_box.as_ref().expect("a box").blocks.is_empty());
    let middle = BridgePoint {
        x: f.origin.x + f.size.width / 2.0,
        y: f.origin.y + f.size.height / 2.0,
    };
    apply(
        &mut e,
        Command::PlaceCaretAtPoint {
            page: 0,
            at: middle,
        },
    );
    assert!(
        matches!(&e.active_story, StoryTarget::TextBox { .. }),
        "the click enters the box"
    );
    let typed = Command::InsertText {
        text: "typed".into(),
        at: None,
    };
    apply(&mut e, typed);
    let story = e.undo.current().text_box_story_tree(&[(host, at)]);
    let first = story.expect("the box").blocks[0].as_paragraph().cloned();
    assert_eq!(first.expect("a paragraph").text, "typed");
}

/// The last level that is a grid may hold the paragraphs of deeper tables,
/// which have no address (#318): a picture there stays in the line, for the
/// pointer as for the layout, and nothing breaks.
#[test]
fn a_float_past_the_deepest_grid_is_left_alone() {
    let depth = MAX_TABLE_LAYOUT_DEPTH as usize;
    for (depth, placed) in [(depth - 1, 1), (depth, 0), (depth + 2, 0)] {
        let (doc, path) = tables(depth);
        let at = EnginePos::new(path, 0);
        let (doc, ..) = doc.insert_text_box_at(at, 635_000, 635_000);
        let e = tests::test_engine_with_doc(doc);
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let floats: usize = pages.iter().map(|p| p.floats.len()).sum();
        assert_eq!(floats, placed, "{depth} deep");
    }
}
