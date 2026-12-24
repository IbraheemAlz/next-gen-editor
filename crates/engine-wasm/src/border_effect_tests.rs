//! Issue #1170 — Word's settings "Box" and "Shadow" of a paragraph's and of a
//! page's border: set, taken back, read, recorded and painted.

use super::*;
use crate::review_record_tests::{caret, check, done, open, p, parts, save};
use crate::story_tab_tests::apply;
use bridge::{
    BorderEdges, BridgeBorderStroke, BridgeBorderStyle, PageBorderPages, PageBorderSides,
    PageBordersPatch,
};

fn letter(body: &str) -> Vec<u8> {
    format_docx::test_fixtures::package_with_styles(body, "", "")
}

fn document(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

/// A 1 pt box whose edges say `shadow`.
fn boxed(shadow: Option<bool>) -> BridgeCellBorders {
    let edge = Some(BridgeBorderStroke {
        size_eighth_pt: 8,
        shadow,
        ..Default::default()
    });
    BridgeCellBorders {
        top: edge.clone(),
        left: edge.clone(),
        bottom: edge.clone(),
        right: edge,
        between: None,
        ..BridgeCellBorders::default()
    }
}

fn set(borders: BridgeCellBorders) -> Command {
    Command::SetParagraphBorders {
        range: None,
        borders,
        edges: None,
    }
}

/// What the four sides of the selected paragraphs say of a shadow.
fn shadows(e: &mut Engine) -> [Option<bool>; 4] {
    match e.selection_changed() {
        Event::SelectionChanged {
            paragraph_borders, ..
        } => {
            let b = paragraph_borders.expect("borders");
            [b.top, b.left, b.bottom, b.right].map(|s| s.expect("a line").shadow)
        }
        other => panic!("{other:?}"),
    }
}

fn select_all(e: &mut Engine) {
    apply(e, Command::SelectAll);
}

#[test]
fn a_shadow_is_set_with_the_box_and_taken_back() {
    let mut e = open(&letter(&format!("{}{}", p("one"), p("two"))));
    let bare = document(&mut e);
    caret(&mut e, 0, 0);
    let steps = e.undo.depth();
    done(apply(&mut e, set(boxed(Some(true)))));
    assert_eq!(e.undo.depth(), steps + 1);
    let with = document(&mut e);
    assert_eq!(with.matches(" w:shadow=\"1\"").count(), 4, "{with}");
    assert_eq!(shadows(&mut e), [Some(true); 4]);
    /* Another line alone keeps it, and once more is no edit. */
    let mut thick = boxed(None);
    for edge in [
        &mut thick.top,
        &mut thick.left,
        &mut thick.bottom,
        &mut thick.right,
    ] {
        edge.as_mut().expect("a line").size_eighth_pt = 24;
    }
    done(apply(&mut e, set(thick.clone())));
    assert_eq!(shadows(&mut e), [Some(true); 4]);
    let steps = e.undo.depth();
    done(apply(&mut e, set(thick)));
    assert_eq!(e.undo.depth(), steps);
    /* "Box": the same lines without it. */
    done(apply(&mut e, set(boxed(Some(false)))));
    assert_eq!(shadows(&mut e), [Some(false); 4]);
    assert_eq!(document(&mut e), with.replace(" w:shadow=\"1\"", ""));
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    assert_eq!(document(&mut e), bare);
}

#[test]
fn a_3d_box_says_nothing_of_a_shadow_and_keeps_its_look_until_one_is_chosen() {
    let edge = |side: &str| {
        format!(
            "<w:{side} w:val=\"thinThickSmallGap\" w:sz=\"24\" w:space=\"1\" w:color=\"FF0000\" w:frame=\"1\"/>"
        )
    };
    let sides = ["top", "left", "bottom", "right"].map(edge).concat();
    let source = letter(&format!(
        "<w:p><w:pPr><w:pBdr>{sides}</w:pBdr></w:pPr><w:r><w:t>one</w:t></w:r></w:p>{}",
        p("two")
    ));
    let mut e = open(&source);
    caret(&mut e, 0, 0);
    assert_eq!(shadows(&mut e), [None; 4]);
    let mut wave = boxed(None);
    wave.top.as_mut().expect("a line").style = BridgeBorderStyle::Wave;
    done(apply(&mut e, set(wave)));
    assert_eq!(document(&mut e).matches(" w:frame=\"1\"").count(), 4);
    done(apply(&mut e, set(boxed(Some(false)))));
    /* Nor its colour: the new lines have the automatic one. */
    let plain = document(&mut e);
    for gone in ["w:frame", "w:shadow", "FF0000"] {
        assert!(!plain.contains(gone), "{plain}");
    }
}

#[test]
fn paragraphs_that_differ_in_it_keep_their_own() {
    let mut e = open(&letter(&format!("{}{}", p("one"), p("two"))));
    caret(&mut e, 0, 0);
    done(apply(&mut e, set(boxed(Some(true)))));
    caret(&mut e, 1, 0);
    done(apply(&mut e, set(boxed(Some(false)))));
    select_all(&mut e);
    assert_eq!(shadows(&mut e), [None; 4], "they differ");
    /* The same line, so none of the edges is mixed. */
    match e.selection_changed() {
        Event::SelectionChanged {
            paragraph_borders_mixed,
            ..
        } => assert_eq!(paragraph_borders_mixed, None::<BorderEdges>),
        other => panic!("{other:?}"),
    }
    let mut double = boxed(None);
    double.bottom.as_mut().expect("a line").style = BridgeBorderStyle::Double;
    done(apply(&mut e, set(double)));
    assert_eq!(document(&mut e).matches(" w:shadow=\"1\"").count(), 4);
    done(apply(&mut e, set(boxed(Some(true)))));
    assert_eq!(shadows(&mut e), [Some(true); 4]);
    assert_eq!(document(&mut e).matches(" w:shadow=\"1\"").count(), 8);
}

#[test]
fn review_mode_records_a_shadow() {
    let plain =
        "<w:pBdr><w:top w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"auto\"/></w:pBdr>";
    let source = letter(&format!(
        "<w:p><w:pPr>{plain}</w:pPr><w:r><w:t>one</w:t></w:r></w:p>{}",
        p("two")
    ));
    check(&source, &|e| {
        caret(e, 0, 0);
        done(apply(e, set(boxed(Some(true)))));
    });
    check(&source, &|e| {
        caret(e, 0, 0);
        done(apply(e, page(Some(true))));
    });
}

const BOX: PageBorderSides = PageBorderSides {
    top: true,
    left: true,
    bottom: true,
    right: true,
};

fn page(shadow: Option<bool>) -> Command {
    Command::SetPageBorders {
        at: None,
        borders: PageBordersPatch {
            sides: Some(BOX),
            shadow,
            ..Default::default()
        },
        pages: PageBorderPages::WholeDocument,
    }
}

/// How many areas the first page fills beside its paper, and what its menu
/// says of the shadow.
fn page_shadow(e: &mut Engine) -> (usize, Option<bool>) {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let decor = pages[0].decor.borders.as_ref().expect("a page border");
    let mut areas = 0;
    decor.pieces(0.0, layout::BorderUnits::PDF, &mut |_| areas += 1);
    match e.selection_changed() {
        Event::SelectionChanged {
            section_geometry: Some(g),
            ..
        } => {
            let top = g.page_borders.expect("borders").top.expect("a line");
            (areas, top.shadow)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_border_of_a_page_has_a_shadow_or_not() {
    let mut e = open(&letter(&format!("{}{}", p("one"), p("two"))));
    caret(&mut e, 0, 0);
    done(apply(&mut e, page(None)));
    assert_eq!(page_shadow(&mut e), (4, Some(false)));
    done(apply(&mut e, page(Some(true))));
    assert_eq!(page_shadow(&mut e), (6, Some(true)));
    assert_eq!(document(&mut e).matches(" w:shadow=\"1\"").count(), 4);
    /* Nobody asks for it: it stays. */
    let steps = e.undo.depth();
    done(apply(&mut e, page(None)));
    assert_eq!(e.undo.depth(), steps);
    done(apply(&mut e, page(Some(false))));
    assert_eq!(page_shadow(&mut e), (4, Some(false)));
    assert!(!document(&mut e).contains("w:shadow"));
}

/// Two areas more; the page on the screen and the PDF draw the same pieces.
#[test]
fn a_shadow_is_in_the_picture_of_the_page() {
    let mut e = open(&letter(&format!("{}{}", p("one"), p("two"))));
    caret(&mut e, 0, 0);
    let black = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        let blocks = &pages[0].blocks;
        let mut areas = 0;
        for i in 0..blocks.len() {
            let decor = layout::paragraph_decor(blocks, i, layout::BorderUnits::PDF, None);
            for edge in decor.edges {
                edge.pieces([0.0; 2], layout::BorderUnits::PDF, &mut |_| areas += 1);
            }
        }
        areas
    };
    assert_eq!(black(&e), 0);
    done(apply(&mut e, set(boxed(Some(false)))));
    assert_eq!(black(&e), 4);
    done(apply(&mut e, set(boxed(Some(true)))));
    assert_eq!(black(&e), 6);
}
