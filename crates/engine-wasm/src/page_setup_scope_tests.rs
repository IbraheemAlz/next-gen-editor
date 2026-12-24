//! Issues #998 / #974 — which sections a page setup command changes (the
//! ones the selection touches, one, all of them), what the menus read back
//! for several, and what the saved file has of it.

use super::*;
use bridge::{BridgePageMargins, PageSetupScope, PaperSize, SectionPart};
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

fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// A section's properties as Word writes them: Letter with these margins
/// (twips, top / right / bottom / left) and what else stands around them.
fn sect_pr(size: &str, [top, right, bottom, left]: [u32; 4]) -> String {
    format!(
        "<w:sectPr w:rsidR=\"00AB12CD\"><w:pgSz {size}/><w:pgMar w:top=\"{top}\" \
         w:right=\"{right}\" w:bottom=\"{bottom}\" w:left=\"{left}\" w:header=\"600\" \
         w:footer=\"500\" w:gutter=\"0\"/><w:cols w:space=\"720\"/><w:docGrid \
         w:linePitch=\"360\"/></w:sectPr>"
    )
}

const LETTER: &str = "w:w=\"12240\" w:h=\"15840\"";
const A4: &str = "w:w=\"11906\" w:h=\"16838\"";
const INCH: [u32; 4] = [1440; 4];

/// Three sections of two paragraphs: Letter, A4, Letter, the last with
/// margins of its own.
fn three() -> Vec<u8> {
    let p = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let last = |text: &str, sect: String| {
        format!("<w:p><w:pPr>{sect}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let body = [
        p("one"),
        last("one ends", sect_pr(LETTER, INCH)),
        p("two"),
        last("two ends", sect_pr(A4, INCH)),
        p("three"),
        p("three ends"),
    ];
    settings_docx(
        &body.concat(),
        &sect_pr(LETTER, [1000, 1100, 1200, 1300]),
        "",
        "",
    )
}

fn open(bytes: &[u8]) -> Engine {
    let bytes = bytes.to_vec();
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    run(&mut e, Command::LoadDocx { bytes });
    e
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let (start, end) = (bpos_top(from.0, from.1), bpos_top(to.0, to.1));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

fn document_xml(package: &[u8]) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("document");
    let mut xml = String::new();
    part.read_to_string(&mut xml).expect("utf-8");
    xml
}

fn saved(e: &mut Engine) -> String {
    match run(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => document_xml(&bytes),
        other => panic!("not saved: {other:?}"),
    }
}

fn geometry(e: &mut Engine) -> BridgeSectionGeometry {
    match e.selection_changed() {
        Event::SelectionChanged {
            section_geometry: Some(g),
            ..
        } => g,
        other => panic!("no section geometry in {other:?}"),
    }
}

fn narrow() -> Command {
    Command::SetPageMargins {
        at: None,
        top_pt: 36.0,
        right_pt: 36.0,
        bottom_pt: 36.0,
        left_pt: 36.0,
    }
}

fn setup(paper: Option<PaperSize>, margins: Option<BridgePageMargins>) -> Command {
    Command::SetPageSetup {
        at: None,
        apply_to: PageSetupScope::Selection,
        paper,
        orientation: None,
        direction: None,
        margins,
        mirror_margins: None,
        vertical_alignment: None,
    }
}

/// The acceptance of #998: everything selected, Narrow; every section has
/// it, nothing else of any `<w:sectPr>` moved, one Undo takes all of it back.
#[test]
fn margins_go_to_every_section_the_selection_touches() {
    let source = three();
    let with = |margins: [[u32; 4]; 3]| {
        let mut xml = document_xml(&source);
        for (size, was, now) in [
            (LETTER, INCH, margins[0]),
            (A4, INCH, margins[1]),
            (LETTER, [1000, 1100, 1200, 1300], margins[2]),
        ] {
            xml = xml.replacen(&sect_pr(size, was), &sect_pr(size, now), 1);
        }
        xml
    };
    let own = [1000, 1100, 1200, 1300];
    let half = [720; 4];

    let mut e = open(&source);
    run(&mut e, Command::SelectAll);
    let depth = e.undo.depth();
    run(&mut e, narrow());
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(saved(&mut e), with([half; 3]));
    run(&mut e, narrow());
    assert_eq!(e.undo.depth(), depth + 1, "they all have them: no step");
    run(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), document_xml(&source));

    /* A caret: its own section. Two of three: those two. */
    for (from, to, want) in [
        ((2, 1), (2, 1), [INCH, half, own]),
        ((1, 3), (3, 2), [half, half, own]),
        ((3, 0), (4, 1), [INCH, half, half]),
        /* Only the start of the third: it keeps its margins. */
        ((3, 0), (4, 0), [INCH, half, own]),
    ] {
        let mut e = open(&source);
        select(&mut e, from, to);
        run(&mut e, narrow());
        assert_eq!(saved(&mut e), with(want), "{from:?} to {to:?}");
        run(&mut e, Command::Undo);
        assert!(!e.undo.can_undo());
    }
}

/// Every other command of the page is for the same sections; one with a
/// place is for the section there, whatever is selected.
#[test]
fn every_page_command_reads_the_selection_the_same_way() {
    let sections = |e: &Engine, of: fn(&engine::Section) -> bool| -> Vec<bool> {
        e.undo
            .current()
            .effective_sections()
            .iter()
            .map(of)
            .collect()
    };
    type Send = fn(Option<BridgeLogicalPos>) -> Command;
    type Set = fn(&engine::Section) -> bool;
    let commands: [(Send, Set); 6] = [
        (
            |at| Command::SetPageOrientation {
                at,
                orientation: BridgePageOrientation::Landscape,
            },
            |s| s.geometry.width > s.geometry.height,
        ),
        (
            |at| Command::SetSectionDirection {
                at,
                direction: Direction::Rtl,
            },
            |s| s.bidi,
        ),
        (
            |at| Command::SetColumns {
                at,
                count: 2,
                gutter_pt: 36.0,
                cols: Vec::new(),
                separator: None,
            },
            |s| s.columns.is_multi(),
        ),
        (
            |at| Command::SetLineNumbering {
                at,
                numbering: Some(bridge::LineNumberingPatch::default()),
            },
            |s| s.line_numbering.is_some(),
        ),
        (
            |at| Command::SetPageBorders {
                at,
                borders: bridge::PageBordersPatch {
                    style: Some(bridge::BridgeBorderStyle::Single),
                    ..Default::default()
                },
                pages: bridge::PageBorderPages::ThisSection,
            },
            |s| s.page_borders.is_some(),
        ),
        (
            |at| Command::SetPageSetup {
                at,
                apply_to: PageSetupScope::Selection,
                paper: Some(PaperSize {
                    width_pt: 419.55,
                    height_pt: 595.3,
                }),
                orientation: None,
                direction: None,
                margins: None,
                mirror_margins: None,
                vertical_alignment: None,
            },
            |s| s.geometry.width == 419.55,
        ),
    ];
    for (command, changed) in commands {
        let mut e = open(&three());
        select(&mut e, (2, 0), (5, 1));
        let depth = e.undo.depth();
        run(&mut e, command(None));
        assert_eq!(sections(&e, changed), [false, true, true]);
        assert_eq!(e.undo.depth(), depth + 1);
        run(&mut e, Command::Undo);
        run(&mut e, command(Some(bpos_top(0, 0))));
        assert_eq!(sections(&e, changed), [true, false, false]);
    }
}

/// "Apply to: Whole document" with a caret in one section.
#[test]
fn the_whole_document_is_changed_from_one_section() {
    let mut e = open(&three());
    let change = |apply_to| Command::SetPageSetup {
        at: None,
        apply_to,
        paper: None,
        orientation: Some(BridgePageOrientation::Landscape),
        direction: None,
        margins: None,
        mirror_margins: None,
        vertical_alignment: None,
    };
    let selection = e.selection.take();
    let evt = block_on(e.apply(change(PageSetupScope::Selection)));
    assert!(
        matches!(&evt, Event::Error { kind: Some(bridge::ErrorKind::NoSelection), message, .. }
            if message.starts_with("SetPageSetup: ")),
        "{evt:?}"
    );
    e.selection = selection;
    run(&mut e, change(PageSetupScope::WholeDocument));
    let xml = saved(&mut e);
    assert_eq!(xml.matches("w:orient=\"landscape\"").count(), 3);
    /* Issue #974 — each section's own margins turned with its page. */
    assert!(
        xml.contains(
            "<w:pgMar w:top=\"1300\" w:right=\"1000\" w:bottom=\"1100\" w:left=\"1200\" \
             w:header=\"600\" w:footer=\"500\" w:gutter=\"0\"/>"
        ),
        "{xml}"
    );
}

/// What the menus and the dialog read: how many sections a change is for and
/// which of the parts they show has no one value.
#[test]
fn the_read_back_says_what_the_selected_sections_do_not_agree_on() {
    use SectionPart as Part;
    let mut e = open(&three());
    let read = |e: &mut Engine, from, to| {
        select(e, from, to);
        let g = geometry(e);
        (g.section_index, g.selected_sections, g.mixed)
    };
    assert_eq!(read(&mut e, (2, 1), (2, 1)), (1, 1, vec![]));
    assert_eq!(read(&mut e, (0, 0), (1, 2)), (0, 1, vec![]));
    assert_eq!(read(&mut e, (0, 0), (2, 2)), (1, 2, vec![Part::PaperSize]));
    let margins = [
        Part::MarginTop,
        Part::MarginRight,
        Part::MarginBottom,
        Part::MarginLeft,
    ];
    let all = [&[Part::PaperSize][..], &margins].concat();
    assert_eq!(read(&mut e, (0, 0), (5, 3)), (2, 3, all));
    run(&mut e, narrow());
    assert_eq!(geometry(&mut e).mixed, [Part::PaperSize]);
    run(
        &mut e,
        setup(
            Some(PaperSize {
                width_pt: 612.0,
                height_pt: 792.0,
            }),
            None,
        ),
    );
    assert_eq!(geometry(&mut e).mixed, []);

    /* One of three turned, in two columns, right to left, numbered, framed. */
    let at = || Some(bpos_top(2, 0));
    run(
        &mut e,
        Command::SetPageOrientation {
            at: at(),
            orientation: BridgePageOrientation::Landscape,
        },
    );
    run(
        &mut e,
        Command::SetColumns {
            at: at(),
            count: 2,
            gutter_pt: 36.0,
            cols: Vec::new(),
            separator: None,
        },
    );
    run(
        &mut e,
        Command::SetSectionDirection {
            at: at(),
            direction: Direction::Rtl,
        },
    );
    run(
        &mut e,
        Command::SetLineNumbering {
            at: at(),
            numbering: Some(bridge::LineNumberingPatch::default()),
        },
    );
    run(
        &mut e,
        Command::SetPageBorders {
            at: at(),
            borders: bridge::PageBordersPatch {
                style: Some(bridge::BridgeBorderStyle::Single),
                ..Default::default()
            },
            pages: bridge::PageBorderPages::ThisSection,
        },
    );
    assert_eq!(
        geometry(&mut e).mixed,
        [
            Part::Orientation,
            Part::Direction,
            Part::Columns,
            Part::LineNumbering,
            Part::PageBorders
        ]
    );
}

/// A selection that ends where the next section starts: the caret stands in
/// that one, the change and what the dialog shows are of the ones selected.
#[test]
fn the_read_back_is_of_the_sections_a_change_is_for() {
    let mut e = open(&three());
    select(&mut e, (0, 0), (4, 0));
    let g = geometry(&mut e);
    assert_eq!((g.section_index, g.selected_sections), (2, 2));
    assert_eq!((g.margin_top_pt, g.margin_left_pt), (72.0, 72.0));
    assert!((g.width_pt - 595.3).abs() < 0.01, "section 2's page");
    /* The caret alone: its own. */
    select(&mut e, (4, 0), (4, 0));
    let g = geometry(&mut e);
    assert_eq!((g.section_index, g.selected_sections), (2, 1));
    assert_eq!((g.margin_top_pt, g.margin_left_pt), (50.0, 65.0));
}

/// One side for several sections: the others stay each section's own.
#[test]
fn one_margin_is_set_alone() {
    let mut e = open(&three());
    run(&mut e, Command::SelectAll);
    let left = BridgePageMargins {
        left_pt: Some(100.0),
        ..Default::default()
    };
    run(&mut e, setup(None, Some(left)));
    let sections = e.undo.current().effective_sections();
    let margins: Vec<_> = sections
        .iter()
        .map(|s| (s.geometry.margin_top, s.geometry.margin_left))
        .collect();
    assert_eq!(margins, [(72.0, 100.0), (72.0, 100.0), (50.0, 100.0)]);
}

/// Paper Word cannot have is refused by name and changes nothing, like
/// margins that leave no text on one of the pages.
#[test]
fn a_refused_page_setup_changes_no_section() {
    let mut e = open(&three());
    run(&mut e, Command::SelectAll);
    let before = saved(&mut e);
    let paper = |width_pt, height_pt| {
        Some(PaperSize {
            width_pt,
            height_pt,
        })
    };
    let wide = BridgePageMargins {
        left_pt: Some(530.0),
        ..Default::default()
    };
    for (cmd, message) in [
        (
            setup(paper(7.0, 595.3), None),
            "SetPageSetup: paper.width_pt 7 ",
        ),
        (
            setup(paper(595.3, 1584.5), None),
            "SetPageSetup: paper.height_pt 1584.5 ",
        ),
        (
            setup(paper(f32::NAN, 595.3), None),
            "SetPageSetup: paper.width_pt is ",
        ),
        /* 10 pt of text on Letter, none on A4. */
        (setup(None, Some(wide)), "SetPageSetup: left_pt + right_pt "),
    ] {
        let depth = e.undo.depth();
        let evt = block_on(e.apply(cmd));
        let Event::Error { message: got, .. } = &evt else {
            panic!("expected a refusal, got {evt:?}");
        };
        assert!(got.starts_with(message), "{got}");
        assert_eq!(e.undo.depth(), depth);
    }
    assert_eq!(saved(&mut e), before);
}

/// The journal keeps the selection, not the sections: a replay changes the
/// same ones (issue #708).
#[test]
fn a_replayed_page_setup_is_for_the_same_sections() {
    let source = three();
    let mut e = open(&source);
    run(&mut e, Command::SelectAll);
    let selected = e.journal_entry_for(&Command::SelectAll, true);
    run(&mut e, narrow());
    let want = saved(&mut e);

    let mut cold = tests::test_engine_with_doc(DocumentTree::from_text(""));
    cold.layout_cfg = None;
    let evt = block_on(cold.apply(Command::Recover {
        snapshot: Vec::new(),
        log_tail: vec![
            Command::LoadDocx {
                bytes: source.clone(),
            },
            selected,
            narrow(),
        ],
        renderer_downgrade: None,
        package: None,
    }));
    let Event::Recovered {
        applied_commands,
        refused_commands,
        skipped_commands,
        ..
    } = evt
    else {
        panic!("not recovered: {evt:?}");
    };
    assert_eq!(
        (applied_commands, refused_commands, skipped_commands),
        (3, 0, 0)
    );
    assert_eq!(saved(&mut cold), want);
}
