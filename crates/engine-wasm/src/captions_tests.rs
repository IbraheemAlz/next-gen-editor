//! Issue #866 — Insert Caption through the real dispatcher.

use super::super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::Command;
use engine::DocumentTree;

fn insert(label: &str, text: &str, above: bool) -> Command {
    Command::InsertCaption {
        label: label.into(),
        text: text.into(),
        number: CaptionNumber::Arabic,
        above,
        without_label: false,
        picture: None,
    }
}

fn texts(e: &Engine) -> Vec<String> {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(e.undo.current().blocks.iter(), &mut |_, p| {
        out.push(p.text.clone());
    });
    out
}

fn caret_at(e: &mut Engine, path: BridgeBlockPath, offset: u32) {
    let at = BridgeLogicalPos { path, offset };
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
}

fn context(e: &mut Engine) -> (CaptionSubject, bool, Vec<(String, String)>) {
    let evt = apply(e, Command::GetCaptionContext { picture: None });
    let Event::CaptionContext {
        subject,
        rtl,
        labels,
    } = evt
    else {
        panic!("{evt:?}")
    };
    let labels = labels
        .into_iter()
        .map(|l| (l.label, format!("{}, {}", l.above.join(" "), l.below[0])))
        .collect();
    (subject, rtl, labels)
}

#[test]
fn a_caption_is_one_undo_step_with_the_renumbering_of_the_others() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    caret_at(&mut e, BridgeBlockPath::top(1), 1);
    apply(&mut e, insert("Figure", "second", false));
    caret_at(&mut e, BridgeBlockPath::top(0), 0);
    assert_eq!(
        context(&mut e),
        (
            CaptionSubject::Text,
            false,
            vec![("Figure".into(), "1 a A i I, 1".into())]
        )
    );
    let steps = e.undo.depth();
    apply(&mut e, insert("Figure", "first", false));
    assert_eq!(texts(&e), ["a", "Figure 1 first", "b", "Figure 2 second"]);
    let caret = e.selection.as_ref().map(|s| s.caret.clone());
    assert_eq!(
        caret,
        Some(BridgeLogicalPos {
            path: BridgeBlockPath::top(1),
            offset: 14
        })
    );
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(context(&mut e).2[0].1, "1 a A i I, 2");
    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["a", "b", "Figure 1 second"]);
}

#[test]
fn a_table_is_captioned_from_inside_and_an_arabic_label_reads_right_to_left() {
    let mut e = engine_with(
        DocumentTree::from_paragraphs(["a".into(), "b".into()]).insert_table(
            EngineBlockPath::top(1),
            1,
            1,
        ),
    );
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    caret_at(&mut e, cell, 0);
    assert_eq!(context(&mut e).0, CaptionSubject::Table);
    apply(&mut e, insert("جدول", "المجموع", true));
    assert_eq!(texts(&e), ["a", "جدول 1 المجموع", "", "b"]);
    assert_eq!(
        e.paragraph_direction_at(&BridgeBlockPath::top(1)),
        ShapingDirection::Rtl
    );
    caret_at(&mut e, BridgeBlockPath::top(1), 0);
    assert!(context(&mut e).1, "the Arabic labels fit there");
}

#[test]
fn review_mode_records_a_caption() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_at(&mut e, BridgeBlockPath::top(0), 1);
    apply(&mut e, insert("Figure", "", false));
    assert_eq!(texts(&e), ["a", "Figure 1", "b"]);
    assert!(e.undo.current().has_revisions());
    let back = e.undo.current().resolve_all_revisions(false);
    assert_eq!(back.blocks.len(), 2, "rejected, it is gone");
}

#[test]
fn what_cannot_be_captioned_is_refused_and_changes_nothing() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into()]));
    caret_at(&mut e, BridgeBlockPath::top(0), 0);
    let refused = |e: &mut Engine, cmd| match apply(e, cmd) {
        Event::Error { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refused(&mut e, insert(" ", "x", false)),
        Some(ErrorKind::InvalidArgument)
    );
    let nowhere = Some(BridgeLogicalPos {
        path: BridgeBlockPath::top(0),
        offset: 0,
    });
    assert_eq!(
        refused(&mut e, Command::GetCaptionContext { picture: nowhere }),
        Some(ErrorKind::OutOfRange)
    );
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let steps = e.undo.depth();
    let kind = refused(&mut e, insert("Figure", "x", false));
    assert_eq!(kind, Some(ErrorKind::InStory));
    assert_eq!(texts(&e), ["a"]);
    assert_eq!(e.undo.depth(), steps);
}

#[test]
fn a_field_update_numbers_the_captions_again() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    for block in [1, 0] {
        caret_at(&mut e, BridgeBlockPath::top(block), 1);
        apply(&mut e, insert("Figure", "x", false));
    }
    assert_eq!(texts(&e), ["a", "Figure 1 x", "b", "Figure 2 x"]);
    apply(
        &mut e,
        Command::DeleteRange {
            range: BridgeLogicalRange {
                start: BridgeLogicalPos {
                    path: BridgeBlockPath::top(0),
                    offset: 1,
                },
                end: BridgeLogicalPos {
                    path: BridgeBlockPath::top(1),
                    offset: 10,
                },
            },
        },
    );
    assert_eq!(texts(&e), ["a", "b", "Figure 2 x"]);
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(texts(&e), ["a", "b", "Figure 1 x"]);
    assert_eq!(e.undo.depth(), steps + 1);
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "current fields are no edit");
}
