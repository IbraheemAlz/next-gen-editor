//! Issue #1105 — a floating object whose anchor lies between selected
//! letters: the letters go, the object stays. It goes with its whole
//! paragraph, or when it is selected itself.

use super::floating_steps_tests::{
    OBJECT, content, floating_objects, one_step, page, places, press, text,
};
use super::review_record_tests::{A4, check, open, p};
use super::table_delete_command_tests::select;
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fx;

/// "Before", "one He<object>ad two", "Ne<object>xt", "After", in the body
/// and in an open header, with every kind of floating object.
fn each(check: impl Fn(&str, Engine)) {
    for (what, object) in floating_objects() {
        let mut doc = page(&object);
        let mut next = doc.blocks[1].clone();
        for (block, line) in [
            (&mut doc.blocks[1], format!("one He{OBJECT}ad two")),
            (&mut next, format!("Ne{OBJECT}xt")),
        ] {
            let p = block.as_paragraph_mut().expect("text");
            p.inline_objects[0].at = line.find(OBJECT).expect("its place") as u32;
            p.text = line;
        }
        doc.blocks.insert(2, next);
        for (place, e) in places(&doc) {
            check(&format!("{what} in the {place}"), e);
        }
    }
}

/// What is typed, sent one letter at a time.
fn type_in(e: &mut Engine, letters: &str) {
    for letter in letters.chars() {
        let text = letter.to_string();
        apply(e, Command::InsertText { at: None, text });
    }
}

fn caret_of(e: &Engine) -> BridgeLogicalPos {
    let s = e.selection.clone().expect("a caret");
    assert_eq!(s.anchor, s.caret, "nothing is selected");
    s.caret
}

#[test]
fn the_letters_go_and_the_object_stays() {
    each(|what, mut e| {
        /* "Head" is 4..11 with the object's three bytes in it; selected
        forward and backward. */
        for (from, to) in [(4, 11), (11, 4)] {
            for forward in [true, false] {
                let want = ["Before", "one * two", "Ne*xt", "After"];
                one_step(&mut e, what, &want, |e| {
                    select(e, bpos_top(1, from), bpos_top(1, to));
                    press(e, forward, false);
                    assert_eq!(caret_of(e), bpos_top(1, 4), "{what}");
                });
                let back = e.selection.clone().expect("a selection");
                assert_eq!(back.anchor, bpos_top(1, from), "{what}: selected again");
                assert_eq!(back.caret, bpos_top(1, to), "{what}: selected again");
            }
            let want = ["Before", "one XY* two", "Ne*xt", "After"];
            one_step(&mut e, what, &want, |e| {
                select(e, bpos_top(1, from), bpos_top(1, to));
                type_in(e, "XY");
                assert_eq!(caret_of(e), bpos_top(1, 6), "{what}");
            });
        }
        /* All the text of the paragraph, not its mark: the paragraph is
        there afterwards, and so is what is anchored in it. */
        one_step(&mut e, what, &["Before", "*", "Ne*xt", "After"], |e| {
            select(e, bpos_top(1, 0), bpos_top(1, 15));
            press(e, true, false);
        });
        /* A paste over the word. */
        let want = ["Before", "one new* two", "Ne*xt", "After"];
        one_step(&mut e, what, &want, |e| {
            select(e, bpos_top(1, 4), bpos_top(1, 11));
            let text = "new".to_string();
            apply(e, Command::PastePlain { text });
        });
    });
}

#[test]
fn from_one_paragraph_into_the_next_both_objects_stay() {
    each(|what, mut e| {
        for forward in [true, false] {
            one_step(&mut e, what, &["Before", "one H**t", "After"], |e| {
                select(e, bpos_top(1, 5), bpos_top(2, 6));
                press(e, forward, false);
                assert_eq!(caret_of(e), bpos_top(1, 5), "{what}");
            });
        }
        one_step(&mut e, what, &["Before", "one HXY**t", "After"], |e| {
            select(e, bpos_top(1, 5), bpos_top(2, 6));
            type_in(e, "XY");
        });
        /* Enter: the word gives way to the new paragraph. */
        let want = ["Before", "one H", "**t", "After"];
        one_step(&mut e, what, &want, |e| {
            select(e, bpos_top(1, 5), bpos_top(2, 6));
            apply(e, Command::SplitParagraph { at: None });
        });
    });
}

#[test]
fn an_object_goes_with_its_whole_paragraph() {
    each(|what, mut e| {
        /* From the paragraph's start over its mark. */
        one_step(&mut e, what, &["Before", "Ne*xt", "After"], |e| {
            select(e, bpos_top(1, 0), bpos_top(2, 0));
            press(e, true, false);
        });
        /* A paragraph between the two ends. */
        one_step(&mut e, what, &["Beffter"], |e| {
            select(e, bpos_top(0, 3), bpos_top(3, 1));
            press(e, true, false);
        });
        /* A paragraph selected with its mark (a triple click), and
        everything (Ctrl+A). */
        one_step(&mut e, what, &["Before", "", "Ne*xt", "After"], |e| {
            select(e, bpos_top(1, 0), bpos_top(1, 15));
            e.note_selection_includes_its_mark();
            press(e, true, false);
        });
        one_step(&mut e, what, &[""], |e| {
            apply(e, Command::SelectAll);
            press(e, true, false);
        });
        /* The object itself. */
        let want = ["Before", "one Head two", "Ne*xt", "After"];
        one_step(&mut e, what, &want, |e| {
            select(e, bpos_top(1, 6), bpos_top(1, 9));
            press(e, false, false);
        });
    });
}

/// What is copied is what a cut takes: pasted where it was cut, the text is
/// back and the object is there once.
#[test]
fn a_cut_word_comes_back_without_a_second_object() {
    each(|what, mut e| {
        let doc = content(&e);
        for (start, end, words) in [
            (bpos_top(1, 4), bpos_top(1, 11), "Head"),
            (bpos_top(1, 4), bpos_top(2, 5), "Head two\nNe"),
        ] {
            select(&mut e, start.clone(), end.clone());
            let copy = Command::GetSelectionAsClipboard {
                include_docx: Some(true),
            };
            let Event::ClipboardPayload {
                plain, html, range, ..
            } = apply(&mut e, copy)
            else {
                panic!("nothing is copied");
            };
            assert_eq!(plain, words, "{what}");
            if let Some(range) = range {
                assert_eq!((range.start, range.end), (start, end), "{what}");
            }
            press(&mut e, false, false);
            apply(
                &mut e,
                Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
            );
            let objects = e.with_selection_doc(|d| {
                let of = |b: &engine::Block| b.as_paragraph().map(|p| p.inline_objects.len());
                d.blocks.iter().filter_map(of).sum::<usize>()
            });
            assert_eq!(objects, 2, "{what}: {:?}", text(&e));
            apply(&mut e, Command::Undo);
            apply(&mut e, Command::Undo);
            assert_eq!(content(&e), doc, "{what}");
        }
        /* Selected with its paragraph's mark it goes along. */
        select(&mut e, bpos_top(1, 0), bpos_top(2, 0));
        let copy = Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        };
        let Event::ClipboardPayload { html, .. } = apply(&mut e, copy) else {
            panic!("nothing is copied");
        };
        press(&mut e, false, false);
        assert_eq!(text(&e), ["Before", "Ne*xt", "After"], "{what}");
        assert!(html.contains("one He"), "{html}");
    });
}

/// "one He<box>ad two" as Word writes it, and in the cell of a table.
pub(super) fn with_a_text_box() -> Vec<u8> {
    let bound = "<mc:AlternateContent \
        xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
        xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
        xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
        xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
        xmlns:v=\"urn:schemas-microsoft-com:vml\">";
    let object = fx::alternate_content_text_box("wps").replace("<mc:AlternateContent>", bound);
    let run = |text: &str| format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    let line = format!(
        "<w:p w14:paraId=\"1A2B3C4D\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
         {}<w:r>{object}</w:r>{}</w:p>",
        run("one He"),
        run("ad two")
    );
    let cell = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"6000\" w:type=\"dxa\"/></w:tcPr>{line}</w:tc></w:tr></w:tbl>"
    );
    let body = [p("Before"), line, p("After"), cell, p("End")].concat();
    fx::settings_docx(&body, A4, "", "")
}

fn in_the_cell(offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: bridge::BlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 3 },
                BridgePathStep::Cell { row: 0, col: 0 },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

/// Recorded, the object carries no mark: rejecting gives the file back byte
/// for byte, accepting leaves the object where it was.
#[test]
fn review_mode_marks_the_letters_only() {
    let source = with_a_text_box();
    let ends: [(BridgeLogicalPos, BridgeLogicalPos); 4] = [
        (bpos_top(1, 4), bpos_top(1, 11)),
        (bpos_top(1, 0), bpos_top(1, 15)),
        (bpos_top(0, 3), bpos_top(1, 11)),
        (in_the_cell(4), in_the_cell(11)),
    ];
    for (start, end) in ends {
        for forward in [true, false] {
            check(&source, &|e| {
                select(e, start.clone(), end.clone());
                press(e, forward, false);
                let objects = |p: &engine::Paragraph| p.inline_objects.len();
                let path = bridge_to_engine_path(start.path.clone());
                let doc = e.undo.stored();
                let here = doc.paragraph_at_path(&path).map_or(0, objects);
                let next = doc.blocks[1].as_paragraph().map_or(0, objects);
                assert!(here + next > 0, "the box is there");
            });
        }
        check(&source, &|e| {
            select(e, start.clone(), end.clone());
            type_in(e, "XY");
        });
    }
}

/// What the reviewer typed on both sides goes at once, and the caret stands
/// where the letters were.
#[test]
fn a_reviewers_own_letters_go_at_once() {
    let mut e = open(&with_a_text_box());
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, bpos_top(1, 9), bpos_top(1, 9));
    type_in(&mut e, "RR");
    select(&mut e, bpos_top(1, 6), bpos_top(1, 6));
    type_in(&mut e, "LL");
    let was = "one HeLL*RRad two";
    assert_eq!(text(&e)[1], was);
    /* "eLL<box>RRa" */
    select(&mut e, bpos_top(1, 5), bpos_top(1, 14));
    press(&mut e, true, false);
    assert_eq!(text(&e)[1], "one He*ad two");
    assert_eq!(caret_of(&e), bpos_top(1, 10), "behind the marked letter");
    let p = e.undo.stored().blocks[1].as_paragraph().expect("text");
    let marks: Vec<_> = p.revisions.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(marks, [(5, 6), (9, 10)]);
}
