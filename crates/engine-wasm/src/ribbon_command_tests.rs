//! Issue #863 — what the ribbon sends and shows, through the real dispatcher.
//! `SetPageNumbers`: one undo step, the page shows its own number, the saved
//! file has the fields, the caret of the band being edited. `SetParagraphIndent`
//! for one side. The list kind, line spacing and indents the selection shares.
//! `fuzz-native`.

use super::*;
use bridge::{BridgePageNumbers, ErrorKind, HeaderFooterArea, LogicalRange, PageEdge, PageSide};

const BOTTOM: BridgePageNumbers = BridgePageNumbers {
    edge: PageEdge::Bottom,
    side: PageSide::Center,
    total: false,
};

fn engine(paragraphs: &[&str]) -> Engine {
    let doc = DocumentTree::from_paragraphs(paragraphs.iter().map(|t| (*t).to_owned()));
    let mut e = crate::tests::test_engine_with_doc(doc);
    caret(&mut e, 0, 0);
    e
}

fn caret(e: &mut Engine, block: u32, offset: u32) {
    let at = BridgeLogicalPos {
        path: engine_to_bridge_path(EngineBlockPath::top(block)),
        offset,
    };
    e.apply_sync(Command::SetSelection {
        range: LogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    });
}

fn set(e: &mut Engine, numbers: Option<BridgePageNumbers>) -> Event {
    e.apply_sync(Command::SetPageNumbers { numbers })
}

/// What each page paints in a band, letter by letter.
fn painted(e: &Engine, header: bool) -> Vec<String> {
    let face = &e.fonts["test-latin"];
    let letter = |glyph: u16| {
        "Page of0123456789"
            .chars()
            .find(|c| face.glyph_id(*c) == Some(glyph))
            .unwrap_or('?')
    };
    let of = |page: &layout::PageBox| -> String {
        let band = if header { &page.header } else { &page.footer };
        band.iter()
            .flat_map(|band| &band.blocks)
            .filter_map(|b| match b {
                layout::LayoutBlock::Paragraph(p) => Some(p),
                layout::LayoutBlock::Table(_) => None,
            })
            .flat_map(|p| p.lines.iter().flat_map(|l| &l.runs))
            .flat_map(|r| &r.glyphs)
            .map(|g| letter(g.id))
            .collect()
    };
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    pages.iter().map(of).collect()
}

#[test]
fn a_page_number_is_one_undo_step_and_none_when_it_is_there() {
    let mut e = engine(&["one"]);
    let steps = |e: &Engine| e.undo.revision();
    let before = steps(&e);
    set(&mut e, None);
    assert_eq!(steps(&e), before);
    set(&mut e, Some(BOTTOM));
    assert_eq!(steps(&e), before + 1);
    set(&mut e, Some(BOTTOM));
    assert_eq!(steps(&e), before + 1);
    e.apply_sync(Command::Undo);
    assert!(e.undo.current().footers.is_empty());
}

#[test]
fn every_page_shows_its_own_number() {
    let mut e = engine(&["one", "\u{000C}two", "\u{000C}three"]);
    let total = BridgePageNumbers {
        edge: PageEdge::Top,
        side: PageSide::Right,
        total: true,
    };
    set(&mut e, Some(total));
    assert_eq!(
        painted(&e, true),
        ["Page 1 of 3", "Page 2 of 3", "Page 3 of 3"]
    );
    set(&mut e, Some(BOTTOM));
    assert_eq!(painted(&e, false), ["1", "2", "3"]);

    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&bytes).expect("reopen").document;
    let fields = |bands: &std::collections::HashMap<String, Vec<engine::Block>>| -> Vec<String> {
        bands
            .values()
            .flatten()
            .filter_map(engine::Block::as_paragraph)
            .flat_map(|p| p.fields.iter().map(|f| f.instruction.trim().to_owned()))
            .collect()
    };
    assert_eq!(fields(&back.headers), ["PAGE", "NUMPAGES"]);
    assert_eq!(fields(&back.footers), ["PAGE"]);
}

/// The words follow the paragraph the caret is in.
#[test]
fn a_right_to_left_text_gets_a_right_to_left_number() {
    let mut e = engine(&["one", "two"]);
    caret(&mut e, 1, 0);
    let here = e.selection.as_ref().unwrap().caret.clone();
    e.apply_sync(Command::SetParagraphDirection {
        range: LogicalRange {
            start: here.clone(),
            end: here,
        },
        direction: bridge::Direction::Rtl,
    });
    let total = BridgePageNumbers {
        total: true,
        ..BOTTOM
    };
    set(&mut e, Some(total));
    let text = |e: &Engine| {
        let doc = e.undo.current();
        let blocks = doc.footers.values().next().unwrap();
        blocks[0].as_paragraph().unwrap().text.clone()
    };
    assert_eq!(text(&e), "صفحة 1 من 1");
    caret(&mut e, 0, 0);
    set(&mut e, Some(total));
    assert_eq!(text(&e), "Page 1 of 1");
}

#[test]
fn the_caret_of_the_edited_footer_stands_behind_its_number() {
    let mut e = engine(&["one"]);
    e.apply_sync(Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Footer,
        slot: None,
    });
    assert!(e.story_active());
    e.apply_sync(Command::InsertText {
        at: None,
        text: "Secret".into(),
    });
    set(&mut e, Some(BOTTOM));
    assert!(e.story_active());
    e.apply_sync(Command::InsertText {
        at: None,
        text: "!".into(),
    });
    let lines = |e: &Engine| -> Vec<String> {
        let band = e.story_doc().expect("the footer");
        let text = |b: &engine::Block| b.as_paragraph().unwrap().text.clone();
        band.blocks.iter().map(text).collect()
    };
    assert_eq!(lines(&e), ["1!", "Secret"]);
    e.apply_sync(Command::Undo);

    /* A header's number does not move the caret of the footer; taking the
    footer's away leaves it on text that is there. */
    let before = e.selection.clone().unwrap();
    let top = BridgePageNumbers {
        edge: PageEdge::Top,
        ..BOTTOM
    };
    set(&mut e, Some(top));
    assert!(e.selection.clone().unwrap() == before);
    set(&mut e, None);
    assert_eq!(lines(&e), ["Secret"]);
    let caret = e.selection.as_ref().unwrap().caret.clone();
    assert!(caret.offset <= 6, "{caret:?}");
    assert_eq!(e.undo.current().headers.len(), 1);
}

#[test]
fn a_page_number_is_refused_in_review_mode() {
    let mut e = engine(&["one"]);
    e.apply_sync(Command::ToggleTrackChanges { enabled: true });
    let evt = set(&mut e, Some(BOTTOM));
    let Event::Error { kind, .. } = evt else {
        panic!("{evt:?}")
    };
    assert_eq!(kind, Some(ErrorKind::CannotTrackChange));
    assert!(e.undo.current().footers.is_empty());
    /* Nothing to take away is nothing to refuse. */
    assert!(!matches!(set(&mut e, None), Event::Error { .. }));
}

/// Select from the start of paragraph `from` to the start of `to`, and what
/// the ribbon learns with it.
fn select(e: &mut Engine, from: u32, to: u32) -> Shown {
    let at = |block| BridgeLogicalPos {
        path: engine_to_bridge_path(EngineBlockPath::top(block)),
        offset: 0,
    };
    let evt = e.apply_sync(Command::SetSelection {
        range: LogicalRange {
            start: at(from),
            end: at(to),
        },
        caret: at(to),
    });
    let Event::SelectionChanged {
        list_kind,
        paragraph_spacing,
        ..
    } = evt
    else {
        panic!("{evt:?}")
    };
    Shown {
        list: list_kind,
        line: paragraph_spacing.line,
        indents: (paragraph_spacing.start_pt, paragraph_spacing.end_pt),
    }
}

struct Shown {
    list: Option<bridge::ListKind>,
    line: Option<f32>,
    indents: (Option<f32>, Option<f32>),
}

fn format(e: &mut Engine, block: u32, op: bridge::SelectionFormat) {
    select(e, block, block);
    e.apply_sync(Command::FormatSelection { op });
}

#[test]
fn the_selection_says_its_list_and_its_line_spacing() {
    use bridge::{ListKind, SelectionFormat as F};
    let mut e = engine(&["one", "two", "three"]);
    let plain = select(&mut e, 0, 2);
    assert_eq!((plain.list, plain.line), (None, Some(1.0)));
    format(&mut e, 0, F::BulletList);
    format(&mut e, 0, F::SpacingOneAndHalf);
    let one = select(&mut e, 0, 0);
    assert_eq!((one.list, one.line), (Some(ListKind::Bullet), Some(1.5)));
    let mixed = select(&mut e, 0, 1);
    assert_eq!((mixed.list, mixed.line), (None, None));
    format(&mut e, 1, F::NumberedList);
    assert_eq!(select(&mut e, 1, 1).list, Some(ListKind::Number));
    assert_eq!(select(&mut e, 0, 1).list, None);
}

/// One side of the indent changes in every selected paragraph, the others stay
/// what each of them has.
#[test]
fn an_indent_box_changes_its_own_side_only() {
    let mut e = engine(&["one", "two"]);
    let set = |e: &mut Engine, from: u32, to: u32, sides: [Option<f32>; 3]| {
        select(e, from, to);
        let sel = e.selection.clone().unwrap();
        e.apply_sync(Command::SetParagraphIndent {
            range: LogicalRange {
                start: sel.anchor,
                end: sel.caret,
            },
            start_pt: sides[0],
            end_pt: sides[1],
            first_line_pt: sides[2],
        })
    };
    set(&mut e, 0, 0, [Some(18.0), None, Some(-18.0)]);
    set(&mut e, 1, 1, [Some(36.0), Some(9.0), None]);
    assert_eq!(select(&mut e, 0, 1).indents, (None, None));

    set(&mut e, 0, 1, [Some(54.0), None, None]);
    let indent = |e: &Engine, i: u32| {
        let doc = e.undo.current();
        let p = doc.paragraph_at_path(&EngineBlockPath::top(i)).unwrap();
        let i = p.shown_indent();
        [
            i.start_twips,
            i.end_twips,
            i.first_line_twips - i.hanging_twips,
        ]
    };
    assert_eq!(indent(&e, 0), [1080, 0, -360]);
    assert_eq!(indent(&e, 1), [1080, 180, 0]);
    assert_eq!(select(&mut e, 0, 1).indents, (Some(54.0), None));

    let before = e.undo.revision();
    set(&mut e, 0, 1, [Some(54.0), None, None]);
    set(&mut e, 0, 1, [None, None, None]);
    assert_eq!(e.undo.revision(), before, "nothing new is no undo step");
}
