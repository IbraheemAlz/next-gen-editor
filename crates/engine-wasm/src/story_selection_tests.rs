//! Issue #1138 — a key does the same to the selection in a header, a
//! footnote and a text box as in the body and in a cell: a formatting command
//! leaves both of its ends where they are.

use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::{
    Alignment, ClearFormattingScope, HeaderFooterArea, LetterCaseChange, ListKind, SelectionFormat,
    TextAttrsPatch,
};

#[track_caller]
fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The caret in an empty paragraph of each kind of place.
fn places() -> Vec<(&'static str, Engine)> {
    let table = Command::InsertTable {
        at: BridgeBlockPath::top(0),
        rows: 2,
        cols: 2,
    };
    let header = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    let note = Command::InsertFootnote {
        at: Some(bpos_top(0, 0)),
    };
    let boxed = Command::InsertTextBox {
        at: Some(bpos_top(0, 0)),
        width_emu: 1_828_800,
        height_emu: 914_400,
    };
    let go = [
        ("body", None, false),
        ("cell", Some(table), false),
        ("header", Some(header), true),
        ("note", Some(note), true),
        ("box", Some(boxed), true),
    ];
    let at = |(name, cmd, story): (&'static str, Option<Command>, bool)| {
        let mut e = engine_with(DocumentTree::from_text(""));
        if let Some(cmd) = cmd {
            ok(&mut e, cmd);
        }
        assert_eq!(e.story_active(), story, "{name}");
        (name, e)
    };
    go.into_iter().map(at).collect()
}

fn formatting() -> Vec<Command> {
    let range = None;
    let bold = TextAttrsPatch {
        bold: Some(true),
        ..TextAttrsPatch::default()
    };
    let mut all = vec![
        Command::ApplyFormatting { range, attrs: bold },
        Command::ApplyCharacterStyle {
            range: None,
            style_id: Some("Strong".into()),
        },
        Command::ApplyStyle {
            range: None,
            style_id: Some("Quote".into()),
        },
        Command::SetParagraphAlign {
            range: None,
            align: Alignment::Center,
        },
        Command::SetParagraphIndent {
            range: None,
            start_pt: Some(36.0),
            end_pt: None,
            first_line_pt: None,
        },
        Command::SetLineSpacing {
            range: None,
            multiplier: 2.0,
        },
        Command::ToggleList {
            range: None,
            kind: ListKind::Bullet,
        },
        Command::ChangeCase {
            to: LetterCaseChange::Upper,
        },
        Command::ClearFormatting {
            scope: ClearFormattingScope::All,
        },
    ];
    use SelectionFormat::*;
    let ops = [
        AlignRight,
        IndentMore,
        SpacingDouble,
        NumberedList,
        FontLarger,
        FontPointDown,
    ];
    all.extend(ops.map(|op| Command::FormatSelection { op }));
    all
}

#[test]
fn formatting_moves_no_end_of_a_selection_made_backwards() {
    for cmd in formatting() {
        for (place, mut e) in places() {
            let text = "one two three".to_string();
            ok(&mut e, Command::InsertText { at: None, text });
            for _ in 0..5 {
                let back = Command::MoveCaret {
                    direction: MoveDirection::Left,
                    extend: true,
                };
                ok(&mut e, back);
            }
            let ends = |e: &Engine| {
                let s = e.selection.as_ref().expect("a selection");
                (s.anchor.clone(), s.caret.clone(), s.kind.clone())
            };
            let was = ends(&e);
            assert_eq!(was.0.offset - was.1.offset, 5, "{place}");
            ok(&mut e, cmd.clone());
            assert_eq!(ends(&e), was, "{place}: {cmd:?}");
        }
    }
}
