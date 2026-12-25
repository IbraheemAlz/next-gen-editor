//! Issues #643 / #673 — the small faults two readings of the code had listed,
//! each with what it is judged by. What other tests say already is not said
//! again here: the depth of the walk to the first and the last paragraph
//! (`engine`: `story_end_tests.rs`), a character style in a paragraph's cache
//! key (`paragraph_cache_key_tests.rs`), Backspace and Delete at the edges of a
//! header's table (`story_delete_tests.rs`), a composition that Undo ends
//! (`composed_typing_tests.rs`).

use super::*;
use crate::paragraph_cache::paragraph_box_bytes;

fn first_paragraph(doc: &DocumentTree) -> &engine::Paragraph {
    let block = doc.blocks.get(0).expect("a block");
    block.as_paragraph().expect("a paragraph")
}

/// The first paragraph of `e`'s document, 400 px wide.
fn laid(e: &Engine) -> ParagraphBox {
    let cfg = e.layout_cfg.clone().expect("cfg");
    let doc = e.undo.current().clone();
    let (fonts, look) = (e.font_stack(&cfg.font_id), StyleContext::of(&doc));
    layout_paragraph_wrapped_uncached(first_paragraph(&doc), &fonts, &cfg, 1.0, 400.0, look, &[])
}

/// #643, note 6 — a run owns the names of its faces, and the budget of the
/// paragraph cache counts every byte that is owned.
#[test]
fn a_run_is_charged_for_the_names_of_its_faces() {
    let e = tests::test_engine_with_doc(DocumentTree::from_text("hello"));
    let mut p = laid(&e);
    let mut charged = |font: &str, metrics: Option<&str>| {
        let run = &mut p.lines[0].runs[0];
        run.font = font.to_owned();
        run.metrics_font = metrics.map(str::to_owned);
        paragraph_box_bytes(&p)
    };
    let short = charged("a", None);
    assert_eq!(charged(&"a".repeat(101), None), short + 100);
    let both = charged("a", Some("bb"));
    assert!(both > short + 2, "{short} -> {both}");
    assert_eq!(charged("a", Some(&"b".repeat(102))), both + 100);
}

/// #643, note 8 — another default face is another layout, also of a paragraph
/// that is in the cache.
#[test]
fn another_default_face_lays_out_what_was_in_the_cache_anew() {
    let mut e = font_substitution_tests::engine_with_editor_faces(DocumentTree::from_text("Hello"));
    e.layout_cfg.as_mut().expect("cfg").font_id = "amiri".to_owned();
    let face = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("a layout");
        let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
        p.lines[0].runs[0].font.clone()
    };
    for (id, was) in [("liberation", "amiri"), ("amiri", "liberation")] {
        assert_eq!((face(&e), face(&e)), (was.to_owned(), was.to_owned()));
        let latin = bridge::FontPriority {
            script: bridge::Script::Latin,
            ids: vec![id.to_owned()],
        };
        undo_story_tests::ok(
            &mut e,
            Command::SetFontPriority {
                priorities: vec![latin],
            },
        );
        assert_eq!(face(&e), id);
    }
}

/// #643, note 7 — whatever numbers a file or a stored session gives a floating
/// picture, every way in holds them to a page's length (issue #679), and with
/// those no line of the text beside the picture, and none behind it, stands at a
/// place that is no number.
#[test]
fn no_number_of_a_floating_picture_sends_the_text_nowhere() {
    use engine::{FloatOffset, WrapKind};
    let doc = format_docx::read_docx(&format_docx::test_fixtures::framed_pictures_docx())
        .expect("the fixture")
        .document;
    let last = doc.blocks.len() - 1;
    let host = doc.blocks[last].as_paragraph().expect("the host").clone();
    let far = [i64::MIN, 0, i64::MAX];
    let kinds = [WrapKind::Square, WrapKind::Tight, WrapKind::TopAndBottom];
    for (wrap, at, dist) in kinds
        .iter()
        .flat_map(|w| far.iter().map(move |at| (w, at)))
        .flat_map(|(w, at)| far.iter().map(move |dist| (*w, *at, *dist)))
    {
        let mut p = host.clone();
        let object = &mut p.inline_objects[0];
        object.source_xml = None;
        let anchor = object.anchor.as_mut().expect("it floats");
        anchor.wrap = wrap;
        anchor.wrap_polygon = Some(vec![(at, dist), (dist, at), (0, 0), (at, at)]);
        anchor.position_h.offset = FloatOffset::Emu(at);
        anchor.position_v.offset = FloatOffset::Emu(at);
        anchor.dist_top_emu = dist;
        anchor.dist_bottom_emu = dist;
        anchor.dist_left_emu = dist;
        anchor.dist_right_emu = dist;
        p.source_markup = None;
        let mut doc = doc.clone();
        doc.blocks.set(last, engine::Block::Paragraph(p));
        let beyond = at.min(dist) == i64::MIN || at.max(dist) == i64::MAX || dist < 0;
        assert_eq!(doc.repair_bounds() > 0, beyond, "{at}, {dist}");
        let e = tests::test_engine_with_doc(doc);
        let (pages, ..) = e.build_pages(1.0, false, None).expect("a layout");
        let lines = pages.iter().flat_map(|page| &page.blocks);
        for b in lines.filter_map(|b| b.as_paragraph()) {
            for l in &b.lines {
                let y = b.origin.y + l.origin.y + l.height;
                let x = b.origin.x + l.origin.x;
                assert!(
                    x.is_finite() && y.is_finite(),
                    "{wrap:?} at {at}, {dist} away: a line at {x}, {y}"
                );
            }
        }
        let shown: usize = pages
            .iter()
            .flat_map(|page| &page.blocks)
            .filter_map(|b| b.as_paragraph())
            .map(|b| b.lines.len())
            .sum();
        assert!(shown >= 5, "{wrap:?} at {at}, {dist} away: {shown} lines");
    }
}

/// #673, note 7 — Page Down in the last line and Page Up in the first leave the
/// caret where it is in the line; only the view moves. Measured in Word for the
/// web on 25 December 2026.
#[test]
fn a_page_key_at_the_edge_of_the_text_moves_no_caret() {
    use undo_story_tests::{ok, p, place, put_caret};
    let long = "middle ".repeat(4_000);
    for text in [
        ["the first line", "middle", "the end"],
        ["السطر الأول", "وسط", "النهاية هنا"],
        ["the first line", &long, "the end"],
    ] {
        let mut e = story_tab_tests::engine_with(DocumentTree::from_blocks(text.map(p)));
        for (line, direction) in [(2, MoveDirection::PageDown), (0, MoveDirection::PageUp)] {
            ok(&mut e, put_caret(line, 4));
            for extend in [false, true] {
                ok(&mut e, Command::MoveCaret { direction, extend });
                assert_eq!(place(&e).2, (line, 4), "{direction:?}, {extend}");
            }
            let sel = e.selection.as_ref().expect("a selection");
            assert_eq!(sel.anchor, sel.caret, "{direction:?}");
        }
    }
}
