//! Issue #648 — paragraph borders take room in the layout, end to end:
//! page breaks at every zoom, caret and hit bands, table cells (their
//! cache included), header bands, the lazy band and the border command.
//! The box geometry itself is unit-tested in `layout::para_border`.

use super::*;
use render::scene::DisplayCmd;

const RED: [u8; 4] = [0xC0, 0, 0, 0xFF];

/// Lines and fills are painted on whole device pixels (issue #989).
const PX: f64 = 1.0;

fn stroke(sz: u16, space: u16) -> Option<engine::BorderStroke> {
    Some(engine::BorderStroke {
        style: engine::BorderStyle::Single,
        size_eighth_pt: sz,
        color: Some(RED),
        space_pt: Some(space),
        ..Default::default()
    })
}

/// A 1 pt red box, 4 pt from the text.
fn red_box() -> engine::CellBorders {
    engine::CellBorders {
        top: stroke(8, 4),
        left: stroke(8, 4),
        bottom: stroke(8, 4),
        right: stroke(8, 4),
        ..Default::default()
    }
}

fn para(text: &str, borders: Option<engine::CellBorders>) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        props: engine::ParaProperties {
            borders,
            ..Default::default()
        },
        ..Default::default()
    })
}

fn doc_of(blocks: Vec<engine::Block>) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    d.blocks = blocks.into_iter().collect();
    d
}

fn cell_doc(cell: Vec<engine::Block>) -> DocumentTree {
    let table = engine::Table {
        props: engine::TableProperties {
            cell_margins: engine::CellMargins::STOCK,
            ..Default::default()
        },
        rows: vec![engine::TableRow {
            cells: vec![engine::TableCell {
                blocks: cell,
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    doc_of(vec![
        para("before", None),
        engine::Block::Table(table),
        para("after", None),
    ])
}

fn pages_at(engine: &Engine, scale: f32) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// The horizontal / vertical red strokes of the pages' display list.
fn red_strokes(pages: &[PageBox]) -> (Vec<Rect>, Vec<Rect>) {
    render::scene::build_document_scene(pages, 0.0)
        .cmds
        .into_iter()
        .filter_map(|c| match c {
            DisplayCmd::FillRect { rect, paint } if paint.solid_rgba8() == Some(RED) => Some(rect),
            _ => None,
        })
        .partition(|r| r.width() > r.height())
}

fn line_tops(blocks: &[LayoutBlock]) -> Vec<f32> {
    blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .flat_map(|p| p.lines.iter().map(|l| p.origin.y + l.origin.y))
        .collect()
}

/// The page breaks of a bordered document are the same at 100 %, on a
/// 4/3-scale screen and at 200 % there — a hairline the painter clamps to
/// one device pixel takes its nominal width in the layout.
#[test]
fn page_breaks_do_not_depend_on_the_zoom() {
    let hair = |n: u16| engine::CellBorders {
        top: stroke(n, 1),
        bottom: stroke(n, 2),
        ..Default::default()
    };
    let blocks = (0..90)
        .map(|i| para(&format!("Paragraph {i}"), Some(hair(2 + i % 3))))
        .collect();
    let engine = tests::test_engine_with_doc(doc_of(blocks));
    let per_page = |scale: f32| -> Vec<usize> {
        let pages = pages_at(&engine, scale);
        for p in &pages {
            let content = p.size.height - p.margins.top - p.margins.bottom;
            let last = p.blocks.last().expect("content");
            assert!(last.origin().y + last.size().height <= content + 0.01);
        }
        pages.iter().map(|p| p.blocks.len()).collect()
    };
    let at_1 = per_page(1.0);
    assert!(at_1.len() > 2, "{at_1:?}");
    assert_eq!(at_1, per_page(4.0 / 3.0));
    assert_eq!(at_1, per_page(8.0 / 3.0));
}

/// The caret sits on the text, not on the border; a click anywhere in the
/// box — the border's room above and below the text included — lands in the
/// bordered paragraph.
#[test]
fn the_caret_and_the_hit_bands_follow_the_border_room() {
    let blocks = vec![
        para("above", None),
        para("Boxed", Some(red_box())),
        para("below", None),
    ];
    let engine = tests::test_engine_with_doc(doc_of(blocks));
    let geom = engine.document_geometry().expect("geometry");
    /* The test engine lays out at scale 2: (4 + 1) pt = 10 px. */
    let (above, boxed, below) = (&geom[0], &geom[1], &geom[2]);
    let top_room = boxed.y_top - (above.y_top + above.height);
    assert!((top_room - 10.0).abs() < 0.01, "{top_room}");
    let bottom_room = below.y_top - (boxed.y_top + boxed.height);
    assert!((bottom_room - 10.0).abs() < 0.01, "{bottom_room}");
    let hit = |y: f32| {
        nearest_line(&geom, boxed.start_x + 1.0, y)
            .expect("a line")
            .path
            .clone()
    };
    assert_eq!(hit(boxed.y_top - 8.0), boxed.path, "in the top room");
    assert_eq!(hit(boxed.y_top + boxed.height + 8.0), boxed.path);
    assert_eq!(hit(above.y_top + above.height - 2.0), above.path);
    assert_eq!(hit(below.y_top + 2.0), below.path);
    /* The caret and the selection highlight cover the text line only. */
    let mut engine = engine;
    engine.selection = Some(SelectionState {
        anchor: bpos_top(1, 0),
        caret: bpos_top(1, 5),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    let Event::SelectionChanged { caret, rects, .. } = engine.selection_changed() else {
        panic!("a selection reply");
    };
    assert!(
        caret.y >= boxed.y_top - 0.01 && caret.y + caret.h <= boxed.y_top + boxed.height + 0.01,
        "{caret:?}"
    );
    assert_eq!(rects.len(), 1);
    assert!((rects[0].y - boxed.y_top).abs() < 0.01 && (rects[0].h - boxed.height).abs() < 0.01);
}

/// Consecutive cell paragraphs with the same borders are one box inside
/// the cell, and the row grows by its room.
#[test]
fn a_cell_groups_its_bordered_paragraphs_and_grows_by_their_room() {
    let build = |b: Option<engine::CellBorders>| {
        let engine = tests::test_engine_with_doc(cell_doc(vec![
            para("one", b.clone()),
            para("two", b),
            para("three", None),
        ]));
        pages_at(&engine, 1.0)
    };
    let (bare, boxed) = (build(None), build(Some(red_box())));
    let row = |p: &[PageBox]| {
        let t = p[0].blocks[1].as_table().expect("table");
        t.rows[0].size.height
    };
    assert!((row(&boxed) - row(&bare) - 10.0).abs() < 0.01);
    let (h, v) = red_strokes(&boxed);
    assert_eq!((h.len(), v.len()), (2, 2), "one box: {h:?} {v:?}");
    /* Its side lines stand in the cell padding (5.4 pt), text unmoved. */
    let t = boxed[0].blocks[1].as_table().expect("table");
    let cell_x = boxed[0].margins.left + t.origin.x;
    let text_x = f64::from(cell_x + t.rows[0].cells[0].padding_left);
    assert!(v[0].x0 >= f64::from(cell_x) && (v[0].x1 - (text_x - 4.0)).abs() < PX);
    /* The box runs from the first text's top room to the second's bottom:
    5 px, the two lines, 5 px. */
    let tops = line_tops(&t.rows[0].cells[0].content);
    assert_eq!(tops[0], 5.0);
    assert!((v[0].height() - f64::from(tops[2])).abs() < PX, "{v:?}");
}

/// Issues #623 / #826 with #648 — the spacing between two members of one box
/// (the larger of the first's after and the second's before) lies inside it,
/// in a cell as in the body.
#[test]
fn a_cells_paragraph_spacing_lies_inside_the_box() {
    let spaced = |text: &str| {
        let mut b = para(text, Some(red_box()));
        if let engine::Block::Paragraph(p) = &mut b {
            p.props.spacing.before_twips = 100;
            p.props.spacing.after_twips = 200;
        }
        b
    };
    let engine = tests::test_engine_with_doc(cell_doc(vec![spaced("one"), spaced("two")]));
    let pages = pages_at(&engine, 1.0);
    let (h, v) = red_strokes(&pages);
    assert_eq!((h.len(), v.len()), (2, 2), "one box: {h:?}");
    let t = pages[0].blocks[1].as_table().expect("table");
    let content = &t.rows[0].cells[0].content;
    let tops = line_tops(content);
    let line = content[0].as_paragraph().expect("p").text_height();
    /* 5 pt before, 5 of border room; then the line and the larger of 10
    after and 5 before. */
    assert!((tops[0] - 10.0).abs() < 0.01, "{tops:?}");
    assert!((tops[1] - (tops[0] + line + 10.0)).abs() < 0.01, "{tops:?}");
    /* The box spans both lines, the gap and its own room; the spacing above
    and below stays outside, inside the row. */
    let want = f64::from(2.0 * line + 10.0 + 10.0);
    assert!((v[0].height() - want).abs() < PX, "{v:?} vs {want}");
    assert!((t.rows[0].size.height - (2.0 * line + 35.0)).abs() < 0.01);
}

/// The table cache serves a cell whose neighbours' borders changed the
/// join of an untouched paragraph never stale, and still hits when nothing
/// changed.
#[test]
fn a_border_edit_in_a_cell_rejoins_its_neighbours() {
    let _strict = StrictLayoutNotes::on();
    let mut engine = tests::test_engine_with_doc(cell_doc(vec![
        para("one", Some(red_box())),
        para("two", Some(red_box())),
    ]));
    let first = pages_at(&engine, 1.0);
    assert_eq!(red_strokes(&first).0.len(), 2);
    table_cache::TABLE_CACHE_HITS.with(|n| n.set(0));
    let again = pages_at(&engine, 1.0);
    assert_eq!(format!("{first:?}"), format!("{again:?}"));
    assert_eq!(table_cache::TABLE_CACHE_HITS.with(std::cell::Cell::get), 1);

    let mut edited = engine.undo.current().clone();
    if let Some(engine::Block::Table(t)) = edited.blocks.get_mut(1)
        && let engine::Block::Paragraph(p) = &mut t.rows[0].cells[0].blocks[1]
    {
        p.props.borders = Some(engine::CellBorders {
            top: stroke(16, 4),
            ..red_box()
        });
    }
    engine.undo.push(edited.clone());
    let warm = pages_at(&engine, 1.0);
    let fresh = pages_at(&tests::test_engine_with_doc(edited), 1.0);
    assert_eq!(format!("{warm:?}"), format!("{fresh:?}"));
    assert_eq!(red_strokes(&warm).0.len(), 4, "two boxes now");
}

/// A row split inside its cells (issue #155) cuts a border group: the box
/// goes on over the page break (issue #823) — a top border on the first
/// page, a bottom border on the last, side lines on all, inside the row.
#[test]
fn a_row_split_through_a_group_leaves_the_box_open() {
    let cell = (0..70)
        .map(|i| para(&format!("member {i}"), Some(red_box())))
        .collect();
    let engine = tests::test_engine_with_doc(cell_doc(cell));
    let pages = pages_at(&engine, 1.0);
    assert!(pages.len() > 1);
    let mut members = 0;
    for (i, page) in pages.iter().enumerate() {
        let one = std::slice::from_ref(page);
        let (h, v) = red_strokes(one);
        let ends = usize::from(i == 0) + usize::from(i + 1 == pages.len());
        assert_eq!((h.len(), v.len()), (ends, 2), "page {i}: one box");
        let t = page
            .blocks
            .iter()
            .find_map(LayoutBlock::as_table)
            .expect("the table's fragment");
        members += t.rows[0].cells[0].content.len();
        let row_top = page.margins.top + t.origin.y;
        let row_bottom = row_top + t.size.height;
        assert!(
            h.iter()
                .all(|r| r.y0 > f64::from(row_top) - PX && r.y1 < f64::from(row_bottom) + PX)
        );
        assert!(row_bottom <= page.size.height - page.margins.bottom + 0.01);
    }
    assert_eq!(members, 70);
}

/// Two identically bordered header paragraphs are one box in the band.
#[test]
fn a_header_band_groups_too() {
    let doc = doc_of(vec![para("body", None)])
        .with_updated_header_part(
            "ngeHdr648",
            vec![para("one", Some(red_box())), para("two", Some(red_box()))],
        )
        .set_section_hf_ref_at(
            engine::LogicalPos::new(engine::BlockPath::top(0), 0),
            true,
            engine::HeaderFooterRole::Default,
            Some("ngeHdr648"),
        );
    let pages = pages_at(&tests::test_engine_with_doc(doc), 1.0);
    let (h, v) = red_strokes(&pages);
    assert_eq!((h.len(), v.len()), (2, 2), "{h:?}");
    let band = pages[0].header.as_ref().expect("band");
    let tops = line_tops(&band.blocks);
    let line_h = band.blocks[0].as_paragraph().expect("p").text_height();
    assert!((tops[1] - tops[0] - line_h).abs() < 0.01, "no room between");
}

/// A viewport band that stops between two members of one box leaves its
/// last page provisional: growing it re-joins the seam without a
/// `FastPathMismatch`, and the culled bands stay culled (a document that is
/// one long box must not force a full layout).
#[test]
fn a_band_stopping_inside_a_border_group_expands_without_demotion() {
    let blocks = (0..400)
        .map(|i| para(&format!("member {i}"), Some(red_box())))
        .collect();
    let engine = tests::test_engine_with_doc(doc_of(blocks));
    let (full, ..) = engine.build_pages(1.0, false, None).expect("full");
    let mut culled = 0;
    for step in 1..6 {
        engine
            .ensure_layout_snapshot(1.0, false, Some(step as f32 * 333.0))
            .expect("band");
        let snap = engine.layout_snapshot.borrow();
        let s = snap.as_ref().expect("snapshot");
        assert!(s.info.degradations.is_empty(), "{:?}", s.info.degradations);
        culled += usize::from(!s.info.is_full_layout);
        assert_eq!(s.info.open_from_page, Some(s.pages.len() - 1));
        assert_eq!(
            layout::verify_prefix_open(&s.pages, &full, s.info.open_from_page),
            Ok(())
        );
    }
    assert_eq!(culled, 5, "every band is a band");
}

/// The same where every member ends in a page break: the box a band leaves
/// closed is on a page that is finished already.
#[test]
fn a_band_stopping_at_a_page_break_inside_a_box_expands_without_demotion() {
    let blocks = (0..12)
        .map(|i| para(&format!("member {i}\u{c}"), Some(red_box())))
        .collect();
    let engine = tests::test_engine_with_doc(doc_of(blocks));
    let (full, ..) = engine.build_pages(1.0, false, None).expect("full");
    for step in 1..5 {
        engine
            .ensure_layout_snapshot(1.0, false, Some(step as f32 * 900.0))
            .expect("band");
        let snap = engine.layout_snapshot.borrow();
        let s = snap.as_ref().expect("snapshot");
        assert!(!s.info.is_full_layout);
        assert!(s.info.degradations.is_empty(), "{:?}", s.info.degradations);
        let open = s.info.open_from_page.expect("a box that goes on");
        let check = |open| layout::verify_prefix_open(&s.pages, &full, Some(open));
        assert_eq!(check(open), Ok(()), "open from page {open}");
        assert!(check(open + 1).is_err(), "page {open} is not final");
    }
}

/// The border dialog's command: the wire carries no `w:space`, so a new
/// edge gets Word's default (1 pt above / below, 4 pt beside the text) and
/// the text moves out from under the line.
#[test]
fn a_border_set_by_command_keeps_off_the_text() {
    let mut engine =
        tests::test_engine_with_doc(doc_of(vec![para("Boxed", None), para("next", None)]));
    let bare = engine.document_geometry().expect("geometry");
    let edge = || {
        Some(bridge::BridgeBorderStroke {
            size_eighth_pt: 8,
            ..Default::default()
        })
    };
    let evt = engine.do_set_paragraph_borders(
        BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(0, 0),
        },
        bridge::BridgeCellBorders {
            top: edge(),
            left: edge(),
            bottom: edge(),
            right: edge(),
            ..Default::default()
        },
        None,
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let shown = engine.undo.current().blocks[0]
        .as_paragraph()
        .and_then(|p| p.props.borders.clone())
        .expect("borders");
    let spaces: Vec<_> = [shown.top, shown.left, shown.bottom, shown.right]
        .into_iter()
        .map(|e| e.and_then(|s| s.space_pt))
        .collect();
    assert_eq!(spaces, [Some(1), Some(4), Some(1), Some(4)]);
    /* Scale 2: 1 pt space + 1 pt line = 4 px above, 8 px to the next. */
    let geom = engine.document_geometry().expect("geometry");
    assert!((geom[0].y_top - bare[0].y_top - 4.0).abs() < 0.01);
    assert!((geom[1].y_top - bare[1].y_top - 8.0).abs() < 0.01);
    assert_eq!(geom[0].start_x, bare[0].start_x, "the text does not move");
}

/// The PDF strokes the same one box, clear of the text, as an artifact in a
/// tagged export.
#[test]
fn the_pdf_strokes_one_box_for_a_group() {
    let engine = tests::test_engine_with_doc(doc_of(vec![
        para("one", Some(red_box())),
        para("two", Some(red_box())),
    ]));
    let stream = |profile| {
        let Event::PdfExported { bytes, .. } = engine.do_export_pdf(profile) else {
            panic!("export");
        };
        format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect::<String>()
    };
    let red = "0.7529412 0 0 RG\n";
    let plain = stream(format_pdf::PdfProfile::Plain);
    assert_eq!(plain.matches(red).count(), 1, "one path: {plain}");
    let path = &plain[plain.find(red).expect("a box")..];
    let path = &path[..path.find("\nS").expect("stroked")];
    assert_eq!(path.matches(" m\n").count(), 4, "four edges: {path}");
    /* `1 w x y m x y l …`: the top edge, 4.5 pt above the text's top at
    72 + 5 = 77, i.e. centred at 72.5 pt from the page's top. */
    let at = plain.find(red).expect("top edge");
    let ops: Vec<f32> = plain[at + red.len()..]
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .take(5)
        .collect();
    let page_h = pages_at(&engine, 1.0)[0].size.height;
    assert!((page_h - ops[2] - 72.5).abs() < 0.01, "{ops:?}");
    assert_eq!(ops[2], ops[4], "horizontal");
    let tagged = stream(format_pdf::PdfProfile::Ua1);
    for (at, _) in tagged.match_indices(red) {
        let open = tagged[..at].rfind("/Artifact").expect("artifact opened");
        assert!(!tagged[open..at].contains("EMC"), "outside an artifact");
    }
}

/// Issue #822 — a shaded paragraph without borders is filled from its left
/// indent to its right one, 1.5 pt outside the text, a hanging first line
/// included; the spacing down to a shaded paragraph with the same indents
/// is filled in the upper one's colour. The canvas and the PDF agree.
#[test]
fn shading_runs_from_indent_to_indent_and_over_the_gap() {
    const YELLOW: [u8; 4] = [255, 255, 0, 255];
    const GREEN: [u8; 4] = [0, 128, 0, 255];
    let shaded = |text: &str, rgba, start: i32, hanging: i32| {
        engine::Block::Paragraph(engine::Paragraph {
            text: text.into(),
            props: engine::ParaProperties {
                shading: Some(rgba),
                indent: engine::Indent {
                    start_twips: start,
                    end_twips: 720,
                    hanging_twips: hanging,
                    ..Default::default()
                },
                spacing: engine::Spacing {
                    before_twips: 100,
                    after_twips: 200,
                },
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let engine = tests::test_engine_with_doc(doc_of(vec![
        para("before", None),
        shaded("upper", YELLOW, 720, 0),
        shaded("lower", GREEN, 720, 0),
        shaded("hanging", YELLOW, 720, 720),
    ]));
    let pages = pages_at(&engine, 2.0);
    let page = &pages[0];
    let fills = |rgba: [u8; 4]| -> Vec<Rect> {
        render::scene::build_document_scene(&pages, 0.0)
            .cmds
            .into_iter()
            .filter_map(|c| match c {
                DisplayCmd::FillRect { rect, paint } if paint.solid_rgba8() == Some(rgba) => {
                    Some(rect)
                }
                _ => None,
            })
            .collect()
    };
    let near = |got: f64, want: f32| {
        assert!((got - f64::from(want)).abs() < PX, "{got} vs {want}");
    };
    let (yellow, green) = (fills(YELLOW), fills(GREEN));
    assert_eq!((yellow.len(), green.len()), (2, 1));
    let (left, right) = (page.margins.left, page.size.width - page.margins.right);
    /* 36 pt indents and 1.5 pt, two units to the point. */
    near(yellow[0].x0, left + 72.0 - 3.0);
    near(yellow[0].x1, right - 72.0 + 3.0);
    near(yellow[1].x0, left - 3.0);
    /* The gap (10 pt, the larger of 10 and 5) is yellow, the one to other
    indents bare. */
    let line = page.blocks[1].size().height;
    near(yellow[0].height(), line + 20.0);
    assert_eq!(green[0].y0, yellow[0].y1, "they touch");
    near(green[0].height(), line);

    let Event::PdfExported { bytes, .. } = engine.do_export_pdf(format_pdf::PdfProfile::Plain)
    else {
        panic!("export");
    };
    let content: String = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    let rect = content
        .find("1 1 0 rg\n")
        .map(|at| &content[at + 9..])
        .expect("the yellow fill");
    let ops: Vec<f64> = rect
        .split_whitespace()
        .map_while(|t| t.parse().ok())
        .collect();
    let exact = [left / 2.0 + 36.0 - 1.5, (right - left) / 2.0 - 72.0 + 3.0];
    for (got, want) in [ops[0], ops[2]].into_iter().zip(exact) {
        assert!((got - f64::from(want)).abs() < 0.01, "PDF: {got} vs {want}");
    }
}

/// `w:left` / `w:right` of a paragraph border are the PHYSICAL sides, in a
/// right-to-left paragraph too (checked in Word's page rendering). Its
/// indents are logical: the start indent moves the right line.
#[test]
fn the_sides_of_a_right_to_left_paragraph_stay_physical() {
    const BLUE: [u8; 4] = [0, 0, 0xC0, 0xFF];
    let borders = engine::CellBorders {
        left: stroke(8, 4),
        right: Some(engine::BorderStroke {
            color: Some(BLUE),
            ..stroke(24, 4).expect("a stroke")
        }),
        ..Default::default()
    };
    let engine::Block::Paragraph(mut p) = para("text", Some(borders)) else {
        unreachable!();
    };
    p.props.direction = Some(engine::TextDirection::Rtl);
    p.props.indent.start_twips = 720;
    let engine = tests::test_engine_with_doc(doc_of(vec![engine::Block::Paragraph(p)]));
    let pages = pages_at(&engine, 1.0);
    let (left, right) = (
        f64::from(pages[0].margins.left),
        f64::from(pages[0].size.width - pages[0].margins.right),
    );
    let (_, red) = red_strokes(&pages);
    assert_eq!(red.len(), 1);
    assert!((red[0].x1 - (left - 4.0)).abs() < PX, "{red:?}");
    let blue = render::scene::build_document_scene(&pages, 0.0)
        .cmds
        .into_iter()
        .find_map(|c| match c {
            DisplayCmd::FillRect { rect, paint } if paint.solid_rgba8() == Some(BLUE) => Some(rect),
            _ => None,
        })
        .expect("the right line");
    assert!((blue.x0 - (right - 36.0 + 4.0)).abs() < PX, "{blue:?}");
    assert!((blue.width() - 3.0).abs() < 0.01);
}

/// A text is painted after what lies under it, so that the canvas mixes its
/// letters with that (`render::canvas2d_text`): the fill of its cell, over it
/// the paragraph's, over both a highlight.
#[test]
fn text_stands_on_the_nearest_fill() {
    const CELL: [u8; 4] = [0, 0, 128, 255];
    const PARA: [u8; 4] = [255, 255, 0, 255];
    const MARKER: [u8; 4] = [0, 255, 0, 255];
    let shaded = |text: &str, rgba| {
        let engine::Block::Paragraph(mut p) = para(text, None) else {
            unreachable!();
        };
        p.props.shading = rgba;
        p
    };
    let mut lit = shaded("lit", Some(PARA));
    lit.spans = vec![engine::StyleRun {
        start: 0,
        end: 3,
        style: engine::SpanStyle {
            bg_color: Some(MARKER),
            ..Default::default()
        },
    }];
    let mut doc = cell_doc(vec![
        engine::Block::Paragraph(shaded("cell", None)),
        engine::Block::Paragraph(shaded("para", Some(PARA))),
        engine::Block::Paragraph(lit),
    ]);
    let at = doc
        .blocks
        .iter()
        .position(|b| matches!(b, engine::Block::Table(_)))
        .expect("the table");
    if let engine::Block::Table(t) = &mut doc.blocks[at] {
        t.rows[0].cells[0].props.shading = Some(CELL);
    }
    let engine = tests::test_engine_with_doc(doc);
    let pages = pages_at(&engine, 1.0);
    let (mut fills, mut under) = (Vec::new(), Vec::new());
    for c in render::scene::build_document_scene(&pages, 0.0).cmds {
        match c {
            DisplayCmd::FillRect { rect, paint } => fills.push((rect, paint.solid_rgba8())),
            DisplayCmd::DrawGlyphRun(run) => {
                let (x, y) = (run.glyphs[0].x, run.glyphs[0].y);
                let here =
                    |(r, _): &&(kurbo::Rect, _)| r.x0 <= x && x < r.x1 && r.y0 <= y && y < r.y1;
                under.extend(fills.iter().rev().find(here).and_then(|(_, rgba)| *rgba));
            }
            _ => {}
        }
    }
    assert_eq!(under, [CELL, PARA, MARKER]);
}

/// Issue #923 — a boxed paragraph whose box goes on in the next one stays on
/// the page its last line has room on; the closing line is drawn, and has its
/// room, only where the box ends.
#[test]
fn a_box_that_goes_on_keeps_its_last_line_on_the_page() {
    /* The height of the page's content area, a line's and a border's room. */
    let probe = tests::test_engine_with_doc(doc_of(vec![para("a", Some(red_box()))]));
    let page = &pages_at(&probe, 1.0)[0];
    let content = page.size.height - page.margins.top - page.margins.bottom;
    let room = 5.0;
    let line = page.blocks[0].size().height - 2.0 * room;
    /* What a paragraph of `n` lines leaves of the page below its text is
    less than the closing line needs. */
    let n = ((content - room) / line).floor() as usize - 1;
    let gap = content - room - n as f32 * line - 2.0;
    let pages = |next: Option<engine::CellBorders>| -> Vec<Vec<usize>> {
        let mut first = para(&vec!["x"; n].join("\u{2028}"), Some(red_box()));
        if let engine::Block::Paragraph(p) = &mut first {
            p.props.spacing.before_twips = (gap * 20.0) as i32;
            p.props.widow_control = Some(false);
        }
        let engine = tests::test_engine_with_doc(doc_of(vec![first, para("next", next)]));
        let lines = |b: &LayoutBlock| b.as_paragraph().unwrap().lines.len();
        pages_at(&engine, 1.0)
            .iter()
            .map(|p| p.blocks.iter().map(lines).collect())
            .collect()
    };
    assert_eq!(pages(Some(red_box())), [vec![n], vec![1]]);
    assert_eq!(pages(None), [vec![n - 1], vec![1, 1]]);
    /* Another box begins: the first one closes above it. */
    let mut other = red_box();
    other.top = stroke(16, 4);
    assert_eq!(pages(Some(other)), [vec![n - 1], vec![1, 1]]);
}
