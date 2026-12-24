//! Issue #1070 — the text colour "Automatic": the command, what the toolbar
//! reads back, the page, review mode and the style dialog.

use super::*;
use crate::review_record_tests::{caret, check, done, open, parts, save};
use crate::story_tab_tests::apply;

const AUTOMATIC: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A red heading, a red word and a red word in a dark cell.
fn letter() -> Vec<u8> {
    let red = "<w:rPr><w:color w:val=\"FF0000\"/></w:rPr>";
    let run = |props: &str, text: &str| format!("<w:r>{props}<w:t>{text}</w:t></w:r>");
    let body = format!(
        "<w:p><w:pPr><w:pStyle w:val=\"Red\"/></w:pPr>{}</w:p><w:p>{}</w:p>\
         <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"1F3864\"/></w:tcPr><w:p>{}</w:p></w:tc>\
         </w:tr></w:tbl><w:p/>",
        run("", "title"),
        run(red, "words"),
        run(red, "white"),
    );
    let style = format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Red\"><w:name w:val=\"Red\"/>{red}</w:style>"
    );
    format_docx::test_fixtures::package_with_styles(&body, "", &style)
}

fn cell() -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: bridge::BlockPath {
            steps: vec![
                bridge::PathStep::Block { idx: 2 },
                bridge::PathStep::Cell { row: 0, col: 0 },
                bridge::PathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    }
}

fn whole(start: BridgeLogicalPos) -> BridgeLogicalRange {
    let end = BridgeLogicalPos {
        offset: 5,
        ..start.clone()
    };
    BridgeLogicalRange { start, end }
}

fn paint(range: BridgeLogicalRange, color: Color) -> Command {
    Command::ApplyFormatting {
        range: Some(range),
        attrs: TextAttrsPatch {
            color: Some(color),
            ..Default::default()
        },
    }
}

/// The colour of every run on the page.
fn colors(e: &Engine) -> Vec<[u8; 4]> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut out = Vec::new();
    for block in pages.iter().flat_map(|p| &p.blocks) {
        let mut text = |p: &layout::ParagraphBox| {
            out.extend(p.lines.iter().flat_map(|l| &l.runs).map(|r| r.attrs.color));
        };
        match block {
            LayoutBlock::Paragraph(p) => text(p),
            LayoutBlock::Table(t) => {
                for inner in t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .flat_map(|c| &c.content)
                {
                    if let LayoutBlock::Paragraph(p) = inner {
                        text(p);
                    }
                }
            }
        }
    }
    out
}

fn attrs(e: &mut Engine, at: BridgeLogicalPos) -> TextAttrs {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    match apply(e, Command::SetSelection { range, caret: at }) {
        Event::SelectionChanged { attrs_at_caret, .. } => attrs_at_caret,
        other => panic!("{other:?}"),
    }
}

#[test]
fn automatic_takes_the_colour_off_and_follows_the_ground() {
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    let mut e = open(&letter());
    assert_eq!(colors(&e), [RED; 3]);
    let places = [bpos_top(0, 0), bpos_top(1, 0), cell()];
    for at in &places {
        let shown = attrs(&mut e, at.clone());
        assert!(!shown.color_automatic);
        done(apply(&mut e, paint(whole(at.clone()), AUTOMATIC)));
    }
    assert_eq!(colors(&e), [BLACK, BLACK, WHITE]);
    let shown = places.map(|at| {
        let a = attrs(&mut e, at);
        assert!(a.color_automatic);
        [a.color.r, a.color.g, a.color.b, a.color.a]
    });
    assert_eq!(shown, [BLACK, BLACK, WHITE]);
    /* Again is no step. */
    let steps = e.undo.revision();
    done(apply(&mut e, paint(whole(bpos_top(1, 0)), AUTOMATIC)));
    assert_eq!(e.undo.revision(), steps);
    /* The file says so where a style gives a colour, and reads back the same. */
    let saved = save(&mut e);
    let auto = parts(&saved)["word/document.xml"]
        .matches("<w:color w:val=\"auto\"/>")
        .count();
    assert_eq!(auto, 1);
    assert_eq!(colors(&open(&saved)), [BLACK, BLACK, WHITE]);
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    assert_eq!(colors(&e), [RED; 3]);
}

/// A caret arms it for the text that is typed next.
#[test]
fn a_caret_types_on_in_the_automatic_colour() {
    let mut e = open(&letter());
    let at = caret(&mut e, 1, 5);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at,
    };
    done(apply(&mut e, paint(range, AUTOMATIC)));
    done(apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "!".into(),
        },
    ));
    let p = e.undo.current().nth_paragraph(1).expect("p").clone();
    assert_eq!(p.text, "words!");
    assert_eq!(p.style_at(0).color, Some(RED));
    assert_eq!(p.style_at(5).named_color(), None);
}

#[test]
fn it_is_recorded_and_taken_back() {
    for at in [bpos_top(0, 0), bpos_top(1, 0), cell()] {
        check(&letter(), &|e| {
            done(apply(e, paint(whole(at.clone()), AUTOMATIC)));
        });
    }
}

/// "Edit style": the text of the style is automatic from now on.
#[test]
fn a_style_becomes_automatic() {
    let mut e = open(&letter());
    let run_props = bridge::BridgeSpanStylePatch {
        color: Some(AUTOMATIC),
        ..Default::default()
    };
    let properties = BridgeStyleProperties {
        run_props: Some(run_props),
        ..Default::default()
    };
    let style_id = "Red".to_owned();
    let edit = Command::ModifyStyle {
        style_id,
        properties,
    };
    done(apply(&mut e, edit));
    assert_eq!(colors(&e)[0], [0, 0, 0, 255]);
    let styles = parts(&save(&mut e))["word/styles.xml"].clone();
    assert!(!styles.contains("FF0000"), "{styles}");
}
