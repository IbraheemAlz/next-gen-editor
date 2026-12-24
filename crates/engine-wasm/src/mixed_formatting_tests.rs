//! Issue #308 — a selection that has a formatting in part says so, for raised
//! and lowered text and capitals like for bold, wherever the formatting comes
//! from (the text itself, a style, the table's style); the first press of the
//! button gives it to all of it, the second takes it away.

use super::*;
use crate::composition_style_tests::{document, paragraph};
use crate::review_record_tests::{open, p};
use crate::story_tab_tests::apply;
use bridge::FormattingToggle as Toggle;
use format_docx::test_fixtures as fixtures;

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) -> Event {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret })
}

fn press(e: &mut Engine, attr: Toggle) -> Event {
    let underline_style = None;
    apply(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    )
}

/// (in part, on where the selection starts) of `attr`.
#[track_caller]
fn button(evt: &Event, attr: Toggle) -> (bool, bool) {
    let Event::SelectionChanged {
        attrs_mixed: m,
        attrs_at_caret: a,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    let part = |flag: Option<bool>| flag == Some(true);
    match attr {
        Toggle::Superscript => (
            part(m.superscript),
            matches!(a.script, bridge::VerticalScript::Superscript),
        ),
        Toggle::Subscript => (
            part(m.subscript),
            matches!(a.script, bridge::VerticalScript::Subscript),
        ),
        Toggle::Caps => (part(m.caps), a.caps),
        Toggle::SmallCaps => (part(m.small_caps), a.small_caps),
        _ => (m.bold, a.bold),
    }
}

const ALL: [Toggle; 4] = [
    Toggle::Superscript,
    Toggle::Subscript,
    Toggle::Caps,
    Toggle::SmallCaps,
];

#[test]
fn a_selection_that_has_it_in_part_says_so_and_the_first_press_gives_it_to_all() {
    for attr in ALL {
        let mut e = document(vec![
            paragraph("Some text", None, None),
            paragraph("The second", None, None),
        ]);
        select(&mut e, bpos_top(0, 5), bpos_top(0, 9));
        let evt = press(&mut e, attr);
        assert_eq!(button(&evt, attr), (false, true), "{attr:?} on a word");
        let all = |e: &mut Engine| select(e, bpos_top(0, 0), bpos_top(1, 10));
        let evt = all(&mut e);
        for other in ALL {
            assert_eq!(
                button(&evt, other),
                (other == attr, false),
                "{attr:?}: {other:?}"
            );
        }
        let evt = press(&mut e, attr);
        assert_eq!(button(&evt, attr), (false, true), "{attr:?}: all of it");
        let evt = press(&mut e, attr);
        assert_eq!(button(&evt, attr), (false, false), "{attr:?}: none of it");
        // A caret is in one place.
        let evt = select(&mut e, bpos_top(0, 5), bpos_top(0, 5));
        assert_eq!(button(&evt, attr), (false, false));
    }
}

#[test]
fn what_the_tables_style_gives_counts() {
    let look = "<w:tblPr><w:tblStyle w:val=\"Head\"/><w:tblLook w:val=\"0020\" \
         w:firstRow=\"1\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>";
    let row = |text: &str| format!("<w:tr><w:tc>{}</w:tc></w:tr>", p(text));
    let body = format!("<w:tbl>{look}{}{}</w:tbl><w:p/>", row("Head"), row("Rest"));
    let style = "<w:style w:type=\"table\" w:styleId=\"Head\"><w:name w:val=\"Head\"/>\
         <w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/><w:caps/></w:rPr></w:tblStylePr></w:style>";
    let mut e = open(&fixtures::docx_with_styles(&body, style));
    let cell = |row, offset| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                bridge::PathStep::Block { idx: 0 },
                bridge::PathStep::Cell { row, col: 0 },
                bridge::PathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    let evt = select(&mut e, cell(0, 0), cell(0, 4));
    for attr in [Toggle::Bold, Toggle::Caps] {
        assert_eq!(button(&evt, attr), (false, true), "the head row: {attr:?}");
    }
    let evt = select(&mut e, cell(0, 0), cell(1, 4));
    for attr in [Toggle::Bold, Toggle::Caps] {
        assert_eq!(button(&evt, attr), (true, true), "both rows: {attr:?}");
    }
}
