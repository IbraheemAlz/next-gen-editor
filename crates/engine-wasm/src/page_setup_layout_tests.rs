//! Issues #705 / #610 / #874 — page setup from the command to the page:
//! columns of their own widths, the line between and the section direction
//! (`SetColumns.cols` / `.separator`, `SetSectionDirection`), the binding
//! gutter in every width a page has, one visit to Page Setup as one undo
//! step (`SetPageSetup`), mirrored margins on the page and in the file, and
//! the section read-back the Columns dialog, the Page Setup dialog and the
//! ruler live on.

use super::*;
use bridge::PageSetupScope;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// Send `cmd`; it must be accepted.
fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd.clone()));
    assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
    evt
}

/// A native engine over `doc` at scale 1 (1 layout unit = 1 pt), the caret
/// at the start.
fn engine_with(doc: DocumentTree) -> Engine {
    let mut e = assemble_engine(None, None);
    let latin = LoadedFont::parse(
        "test-latin".to_string(),
        include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec(),
    )
    .expect("parse LiberationSans");
    e.fonts.insert("test-latin".to_string(), Arc::new(latin));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    e.undo = UndoStack::new(doc, 100);
    e.selection = Some(SelectionState {
        anchor: bpos_top(0, 0),
        caret: bpos_top(0, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e
}

/// A Letter document: `pages` paragraphs, each opening a page of its own,
/// long enough to wrap.
fn letter_doc(pages: usize) -> DocumentTree {
    let text = "the binding edge of every page keeps its room ".repeat(12);
    let mut doc = DocumentTree::from_text(text.trim_end());
    let first = doc.blocks[0].clone();
    for _ in 1..pages {
        let mut next = first.clone();
        next.as_paragraph_mut()
            .expect("paragraph")
            .props
            .page_break_before = Some(true);
        doc.blocks.push_back(next);
    }
    doc.body_section.geometry = engine::PageGeometry::letter();
    doc
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

fn width_of(blocks: &[LayoutBlock]) -> f32 {
    match blocks.first() {
        Some(LayoutBlock::Paragraph(p)) => p.size.width,
        other => panic!("a paragraph first, got {other:?}"),
    }
}

/// `(left, right)` margin and the body / header / footnote widths of `page`.
fn widths(page: &PageBox) -> ((f32, f32), f32, f32, f32) {
    let header = page.header.as_ref().expect("a header band");
    let note = page.footnotes.entries.first().expect("a footnote");
    (
        (page.margins.left, page.margins.right),
        width_of(&page.blocks),
        width_of(&header.blocks),
        width_of(&note.blocks),
    )
}

/// The caret's section as the shell reads it.
fn section(e: &mut Engine) -> BridgeSectionGeometry {
    match e.selection_changed() {
        Event::SelectionChanged {
            section_geometry: Some(g),
            ..
        } => g,
        other => panic!("no section geometry in {other:?}"),
    }
}

/// Issue #610 — a gutter used to survive a save and lay out as if it were
/// not there: every line of a bound document was half an inch too long. It
/// takes its room from the text area on the binding edge — the left one, the
/// right one for `<w:rtlGutter/>`, the top for `<w:gutterAtTop/>` — and the
/// body, the header band and the footnotes all keep to what is left.
#[test]
fn a_binding_gutter_takes_its_room_from_every_width_of_the_page() {
    let mut doc = letter_doc(1);
    doc.body_section.geometry.gutter = 36.0;
    let mut e = engine_with(doc.clone());
    apply(
        &mut e,
        Command::InsertFootnote {
            at: Some(bpos_top(0, 3)),
        },
    );
    apply(&mut e, Command::ExitHeaderFooter);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "head".into(),
        },
    );
    apply(&mut e, Command::ExitHeaderFooter);

    let page = &pages_of(&e)[0];
    let (margins, body, header, note) = widths(page);
    assert_eq!(margins, (108.0, 72.0), "bound on the left");
    assert!(approx(body, 432.0) && approx(header, 432.0) && approx(note, 432.0));

    /* The same document bound on the right, then at the top. */
    let with = |f: &dyn Fn(&mut DocumentTree)| {
        let mut bound = e.undo.current().clone();
        f(&mut bound);
        let mut e = engine_with(bound);
        e.layout_cfg.as_mut().expect("cfg").scale = 1.0;
        pages_of(&e).remove(0)
    };
    let right = with(&|d| d.body_section.geometry.rtl_gutter = true);
    let (margins, body, header, note) = widths(&right);
    assert_eq!(margins, (72.0, 108.0), "bound on the right");
    assert!(approx(body, 432.0) && approx(header, 432.0) && approx(note, 432.0));
    let top = with(&|d| d.settings.gutter_at_top = true);
    let (margins, body, header, note) = widths(&top);
    assert_eq!(margins, (72.0, 72.0), "bound at the top");
    assert_eq!(top.margins.top, 108.0);
    assert!(approx(body, 468.0) && approx(header, 468.0) && approx(note, 468.0));
}

/// Issue #610 × #354 — under `<w:mirrorMargins/>` the gutter changes sides
/// with the margins: on the inside, an odd page's left edge and an even
/// page's right one, and the text width is the same on both pages.
/// `<w:gutterAtTop/>` says nothing there (Word binds a mirrored document on
/// its inside edge).
#[test]
fn a_mirrored_document_keeps_its_gutter_on_the_inside() {
    let mut doc = letter_doc(2);
    doc.settings.mirror_margins = true;
    let g = &mut doc.body_section.geometry;
    g.margin_left = 90.0;
    g.margin_right = 54.0;
    g.gutter = 18.0;
    for at_top in [false, true] {
        doc.settings.gutter_at_top = at_top;
        let pages = pages_of(&engine_with(doc.clone()));
        assert_eq!(pages.len(), 2);
        let sides = |p: &PageBox| (p.margins.left, p.margins.right, p.margins.top);
        assert_eq!(sides(&pages[0]), (108.0, 54.0, 72.0), "odd, {at_top}");
        assert_eq!(sides(&pages[1]), (54.0, 108.0, 72.0), "even, {at_top}");
        for p in &pages {
            assert!(approx(width_of(&p.blocks), 450.0));
        }
    }
}

/// The probe measured in Word's own page rendering (issue #610): mirrored
/// margins of 300 twips and a gutter of 900. The text of an odd page starts
/// 1200 twips in and that of an even page 300; `<w:rtlGutter/>` swaps the two
/// (the document opens to the right).
#[test]
fn a_mirrored_gutter_lies_where_word_puts_it() {
    let mut doc = letter_doc(2);
    doc.settings.mirror_margins = true;
    let g = &mut doc.body_section.geometry;
    (g.margin_left, g.margin_right, g.gutter) = (15.0, 15.0, 45.0);
    for (rtl_gutter, want) in [
        (false, [(60.0, 15.0), (15.0, 60.0)]),
        (true, [(15.0, 60.0), (60.0, 15.0)]),
    ] {
        doc.body_section.geometry.rtl_gutter = rtl_gutter;
        let pages = pages_of(&engine_with(doc.clone()));
        let got: Vec<_> = pages
            .iter()
            .map(|p| (p.margins.left, p.margins.right))
            .collect();
        assert_eq!(got, want, "rtlGutter {rtl_gutter}");
    }
}

/// The read-back says both what the document says (the margins page setup
/// edits) and where the text is (what the ruler draws).
#[test]
fn the_section_read_back_tells_the_margins_from_the_text_area() {
    let mut doc = letter_doc(1);
    doc.body_section.geometry.gutter = 36.0;
    let g = section(&mut engine_with(doc.clone()));
    assert_eq!((g.margin_left_pt, g.margin_right_pt), (72.0, 72.0));
    assert_eq!((g.text_left_pt, g.text_width_pt), (108.0, 432.0));
    doc.body_section.geometry.rtl_gutter = true;
    let g = section(&mut engine_with(doc.clone()));
    assert_eq!((g.text_left_pt, g.text_width_pt), (72.0, 432.0));
    doc.body_section.geometry.gutter = 0.0;
    let g = section(&mut engine_with(doc));
    assert_eq!((g.text_left_pt, g.text_width_pt), (72.0, 468.0));
    assert_eq!((g.columns, g.cols.len()), (1, 1), "one column, its width");
    assert_eq!(g.column_gutter_pt, 36.0, "the space the next columns get");
    assert!(approx(g.cols[0].width_pt, 468.0) && g.cols[0].space_pt == 0.0);
    assert!(g.equal_column_width && !g.column_separator);
    assert_eq!(g.direction, Direction::Ltr);
}

fn col(width_pt: f32, space_pt: f32) -> BridgeColumn {
    BridgeColumn { width_pt, space_pt }
}

/// Word's "Left" preset on a 6.5 in text area.
fn left_preset() -> Vec<BridgeColumn> {
    vec![col(132.0, 36.0), col(300.0, 0.0)]
}

fn set_columns(cols: Vec<BridgeColumn>, separator: Option<bool>) -> Command {
    Command::SetColumns {
        at: Some(bpos_top(0, 0)),
        count: 2,
        gutter_pt: 36.0,
        cols,
        separator,
    }
}

/// `(x, width)` of the columns `page` lays its paragraphs out in.
fn columns_used(page: &PageBox) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for b in &page.blocks {
        if let LayoutBlock::Paragraph(p) = b
            && !out
                .iter()
                .any(|&(x, w)| approx(x, p.origin.x) && approx(w, p.size.width))
        {
            out.push((p.origin.x, p.size.width));
        }
    }
    out
}

/// The centre lines of the rules (thin black boxes) `pages` paint.
fn rules(pages: &[PageBox]) -> Vec<f64> {
    render::scene::build_document_scene(pages, 0.0)
        .cmds
        .iter()
        .filter_map(|c| match c {
            render::scene::DisplayCmd::FillRect { rect, paint }
                if paint.solid_rgba8() == Some([0, 0, 0, 255]) && rect.x1 - rect.x0 < 1.0 =>
            {
                Some((rect.x0 + rect.x1) / 2.0)
            }
            _ => None,
        })
        .collect()
}

/// Issue #705 — `SetColumns` could only make equal columns. A `cols` list
/// lays each column out at its own width and place, `separator` paints the
/// line down the middle of the gap, and the read-back lists the same
/// columns; `count` equal columns take the list away again and leave the
/// line alone.
#[test]
fn columns_of_their_own_widths_lay_out_where_the_list_puts_them() {
    /* More than one page of text in one paragraph: both columns fill. */
    let mut doc = letter_doc(1);
    let long = "one two three four five six seven eight nine ten ".repeat(80);
    doc.blocks[0].as_paragraph_mut().expect("paragraph").text = long.trim_end().to_string();
    let mut e = engine_with(doc);

    apply(&mut e, set_columns(left_preset(), Some(true)));
    let pages = pages_of(&e);
    assert_eq!(columns_used(&pages[0]), vec![(0.0, 132.0), (168.0, 300.0)]);
    let painted = rules(&pages[..1]);
    assert_eq!(painted.len(), 1, "{painted:?}");
    assert!((painted[0] - (72.0 + 150.0)).abs() < 0.05, "{painted:?}");
    let g = section(&mut e);
    assert_eq!((g.columns, g.equal_column_width), (2, false));
    assert!(g.column_separator);
    assert!(approx(g.cols[0].width_pt, 132.0) && approx(g.cols[0].space_pt, 36.0));
    assert!(approx(g.cols[1].width_pt, 300.0) && g.cols[1].space_pt == 0.0);

    /* A right-to-left section: the first column is the rightmost. */
    apply(
        &mut e,
        Command::SetSectionDirection {
            at: Some(bpos_top(0, 0)),
            direction: Direction::Rtl,
        },
    );
    assert_eq!(
        columns_used(&pages_of(&e)[0]),
        vec![(336.0, 132.0), (0.0, 300.0)]
    );
    let g = section(&mut e);
    assert_eq!(g.direction, Direction::Rtl);
    assert!(
        approx(g.cols[0].width_pt, 132.0) && approx(g.cols[0].space_pt, 36.0),
        "the list stays in reading order: {:?}",
        g.cols
    );
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("paragraph");
    assert_eq!(p.props.direction, None, "no paragraph turned");

    /* Back to equal columns: the list goes, the line stays. */
    apply(&mut e, set_columns(Vec::new(), None));
    assert_eq!(
        columns_used(&pages_of(&e)[0]),
        vec![(252.0, 216.0), (0.0, 216.0)]
    );
    let g = section(&mut e);
    assert!(g.equal_column_width && g.column_separator);
}

/// Word's page rendering has no line beside a column the text never reached
/// (measured on a right-to-left section, issue #729): "Line between" on a
/// document of one short paragraph paints nothing yet, and the line comes
/// with the text of the second column.
#[test]
fn the_line_between_waits_for_text_in_the_second_column() {
    for direction in [Direction::Ltr, Direction::Rtl] {
        let mut doc = letter_doc(1);
        doc.blocks[0].as_paragraph_mut().expect("paragraph").text = "one line".into();
        let mut e = engine_with(doc);
        apply(&mut e, set_columns(left_preset(), Some(true)));
        apply(
            &mut e,
            Command::SetSectionDirection {
                at: Some(bpos_top(0, 0)),
                direction,
            },
        );
        assert_eq!(columns_used(&pages_of(&e)[0]).len(), 1);
        assert_eq!(rules(&pages_of(&e)), Vec::<f64>::new(), "{direction:?}");
        apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: "one two three four five six seven eight ".repeat(50),
            },
        );
        assert_eq!(columns_used(&pages_of(&e)[0]).len(), 2);
        let painted = rules(&pages_of(&e)[..1]);
        assert_eq!(painted.len(), 1, "{direction:?}: {painted:?}");
    }
}

/// Issue #705 — the stored widths follow the text area: a margin change
/// keeps the columns' proportions (what the layout did with a list that no
/// longer fits), in the MODEL, so the saved file says what is on screen.
#[test]
fn a_margin_change_rescales_the_stored_columns_with_the_text_area() {
    let mut e = engine_with(letter_doc(1));
    apply(&mut e, set_columns(left_preset(), None));
    apply(
        &mut e,
        Command::SetPageMargins {
            at: Some(bpos_top(0, 0)),
            top_pt: 72.0,
            right_pt: 36.0,
            bottom_pt: 72.0,
            left_pt: 36.0,
        },
    );
    let stored = e.undo.current().body_section.columns.cols.clone();
    let k = 540.0 / 468.0;
    assert!(approx(stored[0].width_pt, 132.0 * k), "{stored:?}");
    assert!(approx(stored[0].space_pt, 36.0 * k), "{stored:?}");
    let total: f32 = stored.iter().map(|c| c.width_pt + c.space_pt).sum();
    assert!((total - 540.0).abs() < 1e-3, "they fill the text: {total}");
    /* One undo step brings the margins and the widths back together. */
    apply(&mut e, Command::Undo);
    let section = e.undo.current().body_section.clone();
    assert_eq!(section.geometry.margin_left, 72.0);
    assert_eq!(section.columns.cols[0].width_pt, 132.0);
}

// ---- one visit to Page Setup (issues #874 / #610) ------------------------------

fn letter_margins(left_pt: f32, right_pt: f32) -> bridge::BridgePageMargins {
    bridge::BridgePageMargins {
        top_pt: Some(72.0),
        right_pt: Some(right_pt),
        bottom_pt: Some(72.0),
        left_pt: Some(left_pt),
    }
}

/// What the page setup of a document is, for a before / after comparison.
fn setup(e: &Engine) -> Vec<u8> {
    let doc = e.undo.current();
    engine::snapshot::encode(&(&doc.body_section, &doc.settings, doc.settings_dirty))
        .expect("encode")
}

fn refusal(evt: &Event) -> (Option<bridge::ErrorKind>, &str) {
    match evt {
        Event::Error { kind, message, .. } => (*kind, message),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Issue #874 — turning the page and moving a margin in one visit took two
/// Ctrl+Z. Everything Apply changes is one step now: one Undo takes all of
/// it back, one Redo makes all of it again.
#[test]
fn one_page_setup_is_one_undo_step() {
    let mut e = engine_with(letter_doc(2));
    let (before, depth, pages) = (setup(&e), e.undo.depth(), pages_of(&e));
    let evt = apply(
        &mut e,
        Command::SetPageSetup {
            at: Some(bpos_top(0, 0)),
            apply_to: PageSetupScope::Selection,
            orientation: Some(BridgePageOrientation::Landscape),
            direction: Some(Direction::Rtl),
            margins: Some(letter_margins(144.0, 36.0)),
            mirror_margins: Some(true),
            paper: None,
            vertical_alignment: None,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(e.undo.depth(), depth + 1);
    let g = section(&mut e);
    assert_eq!((g.width_pt, g.height_pt), (792.0, 612.0));
    assert_eq!((g.margin_left_pt, g.margin_right_pt), (144.0, 36.0));
    assert_eq!(g.orientation, BridgePageOrientation::Landscape);
    assert_eq!(g.direction, Direction::Rtl);
    assert!(g.mirror_margins);
    let after = setup(&e);

    apply(&mut e, Command::Undo);
    assert_eq!(setup(&e), before);
    assert!(!section(&mut e).mirror_margins);
    assert_eq!(
        layout::geometry_fingerprint(&pages_of(&e)),
        layout::geometry_fingerprint(&pages)
    );
    apply(&mut e, Command::Redo);
    assert_eq!(setup(&e), after);
}

/// Issue #812 for the whole visit: parts that say what is there take no step
/// and leave nothing to save, and a refused one makes none of its parts.
#[test]
fn a_page_setup_is_made_as_a_whole_or_not_at_all() {
    let mut e = engine_with(letter_doc(1));
    let (before, depth) = (setup(&e), e.undo.depth());
    let revision = e.document_mutation_seq();
    for (orientation, direction, margins, mirror_margins) in [
        (None, None, None, None),
        (
            Some(BridgePageOrientation::Portrait),
            Some(Direction::Ltr),
            Some(letter_margins(72.0, 72.0)),
            Some(false),
        ),
    ] {
        apply(
            &mut e,
            Command::SetPageSetup {
                at: Some(bpos_top(0, 0)),
                apply_to: PageSetupScope::Selection,
                orientation,
                direction,
                margins,
                mirror_margins,
                paper: None,
                vertical_alignment: None,
            },
        );
        assert_eq!((setup(&e), e.undo.depth()), (before.clone(), depth));
        assert_eq!(e.document_mutation_seq(), revision);
    }

    /* 4.25 in on either side: nothing left of a portrait page, 2.5 in of a
    landscape one. The mirror switch goes with the refusal. */
    let visit = |orientation| Command::SetPageSetup {
        at: Some(bpos_top(0, 0)),
        apply_to: PageSetupScope::Selection,
        orientation: Some(orientation),
        direction: Some(Direction::Rtl),
        margins: Some(letter_margins(306.0, 306.0)),
        mirror_margins: Some(true),
        paper: None,
        vertical_alignment: None,
    };
    let evt = block_on(e.apply(visit(BridgePageOrientation::Portrait)));
    let (kind, message) = refusal(&evt);
    assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange));
    assert!(
        message.starts_with("SetPageSetup: left_pt + right_pt "),
        "{message}"
    );
    assert_eq!((setup(&e), e.undo.depth()), (before, depth));
    apply(&mut e, visit(BridgePageOrientation::Landscape));
    assert_eq!(e.undo.depth(), depth + 1);

    /* And a margin past Word's 22 in names its field. */
    let evt = block_on(e.apply(Command::SetPageSetup {
        at: Some(bpos_top(0, 0)),
        apply_to: PageSetupScope::Selection,
        orientation: None,
        direction: None,
        margins: Some(letter_margins(72.0, 1585.0)),
        mirror_margins: None,
        paper: None,
        vertical_alignment: None,
    }));
    let (kind, message) = refusal(&evt);
    assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange));
    assert!(
        message.starts_with("SetPageSetup: margins.right_pt 1585 "),
        "{message}"
    );
}

/// Issue #610 — "Multiple pages: Mirror margins" on the open document: the
/// even pages turn their margins around at once, and back.
#[test]
fn mirrored_margins_are_switched_on_the_laid_out_document() {
    let mut e = engine_with(letter_doc(3));
    let mirror = |on: bool| Command::SetPageSetup {
        at: Some(bpos_top(0, 0)),
        apply_to: PageSetupScope::Selection,
        orientation: None,
        direction: None,
        margins: on.then(|| letter_margins(108.0, 54.0)),
        mirror_margins: Some(on),
        paper: None,
        vertical_alignment: None,
    };
    let sides = |e: &Engine| -> Vec<(f32, f32)> {
        pages_of(e)
            .iter()
            .map(|p| (p.margins.left, p.margins.right))
            .collect()
    };
    apply(&mut e, mirror(true));
    assert_eq!(sides(&e), [(108.0, 54.0), (54.0, 108.0), (108.0, 54.0)]);
    /* The caret of the even page stands where its text now starts. */
    let evt = apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(1, 0),
                end: bpos_top(1, 0),
            },
            caret: bpos_top(1, 0),
        },
    );
    let Event::SelectionChanged { caret, .. } = evt else {
        panic!("a caret");
    };
    assert!(approx(caret.x, 54.0), "{caret:?}");
    apply(&mut e, mirror(false));
    assert_eq!(sides(&e), [(108.0, 54.0); 3]);
    assert!(!section(&mut e).mirror_margins);
}

fn parts(zip: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).expect("zip");
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).expect("entry");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("read");
            (entry.name().to_string(), bytes)
        })
        .collect()
}

fn saved(e: &mut Engine) -> std::collections::BTreeMap<String, Vec<u8>> {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => parts(&bytes),
        other => panic!("not saved: {other:?}"),
    }
}

/// Issue #610, the acceptance: the saved `settings.xml` gains and loses
/// exactly `<w:mirrorMargins/>`, and no other part moves a byte.
#[test]
fn switching_mirrored_margins_writes_that_element_and_nothing_else() {
    let mirror = |on: bool| Command::SetPageSetup {
        at: Some(bpos_top(0, 0)),
        apply_to: PageSetupScope::Selection,
        orientation: None,
        direction: None,
        margins: None,
        mirror_margins: Some(on),
        paper: None,
        vertical_alignment: None,
    };
    let source = format_docx::test_fixtures::mirror_margins_docx();
    let with = parts(&source);
    let settings = String::from_utf8(with["word/settings.xml"].clone()).expect("utf-8");
    assert_eq!(settings.matches("<w:mirrorMargins/>").count(), 1);
    let without = settings.replace("<w:mirrorMargins/>", "");

    let mut e = engine_with(letter_doc(1));
    apply(
        &mut e,
        Command::LoadDocx {
            bytes: source.clone(),
        },
    );
    for (on, want) in [(false, &without), (true, &settings)] {
        apply(&mut e, mirror(on));
        let now = saved(&mut e);
        assert_eq!(
            String::from_utf8_lossy(&now["word/settings.xml"]),
            want.as_str()
        );
        assert_eq!(
            now.keys().collect::<Vec<_>>(),
            with.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in with.iter().filter(|(n, _)| *n != "word/settings.xml") {
            assert_eq!(&now[name], bytes, "{name}");
        }
    }
}

/// Recovery replays the journal without a layout: the visit is one step
/// there too, and one Undo takes all of it back.
#[test]
fn a_recovered_page_setup_is_still_one_undo_step() {
    let mut cold = engine_with(letter_doc(1));
    let evt = apply(
        &mut cold,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: vec![
                Command::OpenDocument {
                    bytes: b"one line".to_vec(),
                    format: bridge::DocFormat::PlainText,
                    name: None,
                    defaults: None,
                    limits: None,
                    password: None,
                },
                Command::SetPageSetup {
                    at: Some(bpos_top(0, 0)),
                    apply_to: PageSetupScope::Selection,
                    orientation: Some(BridgePageOrientation::Landscape),
                    direction: None,
                    margins: Some(letter_margins(144.0, 36.0)),
                    mirror_margins: Some(true),
                    paper: None,
                    vertical_alignment: None,
                },
            ],
            renderer_downgrade: None,
            package: None,
        },
    );
    let Event::Recovered {
        applied_commands, ..
    } = evt
    else {
        panic!("not recovered: {evt:?}");
    };
    assert_eq!(applied_commands, 2);
    assert!(cold.undo.can_undo());
    let doc = cold.undo.current();
    let g = doc.body_section.geometry;
    assert!(g.width > g.height && g.margin_left == 144.0 && doc.settings.mirror_margins);
    let _ = block_on(cold.apply(Command::Undo));
    let doc = cold.undo.current();
    let g = doc.body_section.geometry;
    assert!(g.width < g.height && g.margin_left == 72.0 && !doc.settings.mirror_margins);
    assert!(!cold.undo.can_undo());
}
