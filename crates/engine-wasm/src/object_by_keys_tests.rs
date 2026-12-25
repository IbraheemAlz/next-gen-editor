//! Issue #1388 — a selection that is exactly one picture is that picture
//! selected, whoever made it: Shift and an arrow, a drag, a bookmark, an Undo.
//! And where the keys go on from: in the body, a cell, a header and a text box,
//! in text that runs either way, live and when the event log is replayed.

use super::object_selection_tests::{
    AT, CLICKED, LEN, PLACES, Place, document, ends, kind, line, ok, png, session,
};
use super::story_tab_tests::{apply, engine_with};
use super::tracked_picture_tests::state;
use super::*;
use bridge::{Command as C, ImageBlob, ImageFit};

/// Marked from the text.
const MARKED: SelectionKind = SelectionKind::Object { marked: true };
const TEXT: SelectionKind = SelectionKind::Linear;

fn key(direction: MoveDirection, extend: bool) -> C {
    C::MoveCaret { direction, extend }
}

fn left() -> C {
    key(MoveDirection::Left, true)
}

fn right() -> C {
    key(MoveDirection::Right, true)
}

fn typed(text: &str) -> C {
    C::InsertText {
        at: None,
        text: text.into(),
    }
}

/// What `steps` leave in the story of `name`: the flavour and the ends of the
/// selection, live and replayed.
fn after(name: &'static str, steps: impl Fn(&Place) -> Vec<C>) -> (SelectionKind, (u32, u32)) {
    let (e, reply) = session(name, steps);
    let Event::SelectionChanged {
        selection_kind,
        rects,
        range,
        ..
    } = &reply
    else {
        panic!("{name}: {reply:?}");
    };
    let (kind, ends) = (kind(&e), ends(&e));
    assert_eq!(*selection_kind, kind, "{name}");
    assert_eq!(
        (range.start.offset, range.end.offset),
        (ends.0.min(ends.1), ends.0.max(ends.1)),
        "{name}"
    );
    /* An object has its handles and no highlight. */
    let marks = ends.0 != ends.1 && kind == TEXT;
    assert_eq!(rects.is_empty(), !marks, "{name}: {rects:?}");
    (kind, ends)
}

#[test]
fn shift_and_an_arrow_select_the_picture_and_go_on_as_text() {
    for name in PLACES {
        let from = |at: u32, keys: &[C]| {
            after(name, |place| {
                let mut steps = vec![place.text(at, at)];
                steps.extend_from_slice(keys);
                steps
            })
        };
        let behind = AT + LEN;
        /* From in front of it. */
        assert_eq!(from(AT, &[right()]), (MARKED, (AT, behind)));
        assert_eq!(from(AT, &[right(), right()]), (TEXT, (AT, behind + 1)));
        assert_eq!(
            from(AT, &[right(), right(), left()]),
            (MARKED, (AT, behind))
        );
        assert_eq!(from(AT, &[right(), left()]), (TEXT, (AT, AT)));
        /* From behind it. */
        assert_eq!(from(behind, &[left()]), (MARKED, (behind, AT)));
        assert_eq!(from(behind, &[left(), left()]), (TEXT, (behind, AT - 1)));
        assert_eq!(
            from(behind, &[left(), left(), right()]),
            (MARKED, (behind, AT))
        );
        assert_eq!(from(behind, &[left(), right()]), (TEXT, (behind, behind)));
        /* A letter first: the picture is marked with it, as text. */
        assert_eq!(from(AT - 1, &[right(), right()]), (TEXT, (AT - 1, behind)));
    }
}

/// Picked as a whole it has no moving end: the key says to which side.
#[test]
fn a_clicked_picture_grows_to_the_side_of_the_key() {
    use MoveDirection as D;
    let behind = AT + LEN;
    let end = behind + 2;
    for name in PLACES {
        let clicked = |keys: &[C]| {
            after(name, |place| {
                let mut steps = vec![place.select()];
                steps.extend_from_slice(keys);
                steps
            })
        };
        assert_eq!(clicked(&[right()]), (TEXT, (AT, behind + 1)));
        assert_eq!(clicked(&[left()]), (TEXT, (behind, AT - 1)));
        assert_eq!(clicked(&[right(), left()]), (MARKED, (AT, behind)));
        assert_eq!(clicked(&[left(), right()]), (MARKED, (behind, AT)));
        assert_eq!(clicked(&[key(D::LineEnd, true)]), (TEXT, (AT, end)));
        assert_eq!(clicked(&[key(D::LineHome, true)]), (TEXT, (behind, 0)));
        assert_eq!(clicked(&[key(D::WordRight, true)]), (TEXT, (AT, end)));
        assert_eq!(clicked(&[key(D::WordLeft, true)]), (TEXT, (behind, 0)));
        /* Without Shift: Left and Right to its two sides, the others from the
        line it stands on. */
        assert_eq!(clicked(&[key(D::Left, false)]), (TEXT, (AT, AT)));
        assert_eq!(clicked(&[key(D::Right, false)]), (TEXT, (behind, behind)));
        assert_eq!(clicked(&[key(D::LineHome, false)]), (TEXT, (0, 0)));
        assert_eq!(clicked(&[key(D::LineEnd, false)]), (TEXT, (end, end)));
        /* Escape leaves what one is in; in the body that is nothing. */
        let escaped = match name {
            "body" | "cell" => (CLICKED, (AT, behind)),
            _ => (TEXT, (AT, AT)),
        };
        assert_eq!(clicked(&[C::StepOut]), escaped, "{name}");
    }
}

/// From a marked one the same keys leave it the same way.
#[test]
fn the_keys_without_shift_leave_a_marked_picture_too() {
    use MoveDirection as D;
    let behind = AT + LEN;
    for (first, start) in [(right(), AT), (left(), behind)] {
        for (then, at) in [
            (key(D::Left, false), AT),
            (key(D::Right, false), behind),
            (key(D::LineHome, false), 0),
            (key(D::LineEnd, false), behind + 2),
        ] {
            let left_at = after("body", |place| {
                vec![place.text(start, start), first.clone(), then.clone()]
            });
            assert_eq!(left_at, (TEXT, (at, at)), "{then:?}");
        }
    }
    /* Escape does not: it is as if it had not been pressed. */
    for more in [vec![], vec![right()], vec![typed("x")]] {
        let keys = |escape: Option<C>| {
            let steps = [vec![right()], escape.into_iter().collect(), more.clone()].concat();
            after("body", |place| {
                [vec![place.text(AT, AT)], steps.clone()].concat()
            })
        };
        assert_eq!(keys(Some(C::StepOut)), keys(None), "{more:?}");
    }
}

/// Up and Down go from the picture's own line, on its own side.
#[test]
fn up_and_down_start_at_the_picture() {
    use MoveDirection as D;
    let lands = |select: bool, direction, extend| {
        let (e, _) = session("body", |place| {
            let first = if select {
                vec![place.select()]
            } else {
                vec![place.text(AT, AT), right()]
            };
            [first, vec![key(direction, extend)]].concat()
        });
        let sel = e.selection.clone().expect("a selection");
        (sel.anchor, sel.caret.path)
    };
    let row = BridgeBlockPath::top;
    for select in [true, false] {
        assert_eq!(lands(select, D::Up, false).1, row(0));
        assert_eq!(lands(select, D::Down, false).1, row(2));
        let (anchor, caret) = lands(select, D::Down, true);
        assert_eq!((anchor.offset, caret), (AT, row(2)));
    }
    let (anchor, caret) = lands(true, D::Up, true);
    assert_eq!((anchor.offset, caret), (AT + LEN, row(0)));
}

/// Issue #780 holds for it: what is typed or put in goes behind the picture.
#[test]
fn what_is_typed_goes_behind_a_marked_picture() {
    for name in PLACES {
        for (start, over) in [(AT, right()), (AT + LEN, left())] {
            let (mut e, _) = session(name, |place| {
                vec![place.text(start, start), over.clone(), typed("x")]
            });
            let path = e.selection.clone().expect("a caret").caret.path;
            assert_eq!(line(&e, &path), "ab\u{FFFC}xcd", "{name}");
            ok(&mut e, C::Undo);
            assert_eq!(line(&e, &path), "ab\u{FFFC}cd", "{name}");
            assert_eq!((kind(&e), ends(&e)), (TEXT, (AT + LEN, AT + LEN)));
        }
    }
    /* Delete takes it, and Undo brings it back selected. */
    let (mut e, _) = session("body", |place| {
        let delete = C::DeleteAtCaret {
            forward: true,
            by_word: false,
        };
        vec![place.text(AT, AT), right(), delete]
    });
    assert_eq!(line(&e, &BridgeBlockPath::top(1)), "abcd");
    ok(&mut e, C::Undo);
    assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)));
}

fn picture(pasted: bool) -> C {
    C::InsertImage {
        at: None,
        image: ImageBlob {
            bytes: png().data.to_vec(),
            mime: "image/png".into(),
            width: 8,
            height: 8,
        },
        fit: ImageFit::Original,
        more: Vec::new(),
        pasted,
    }
}

/// A picture takes the place of the one that is selected, off the clipboard or
/// out of a file, in one step; so does the next one (issue #965).
#[test]
fn a_new_picture_takes_the_place_of_the_selected_one() {
    let media = |e: &Engine| {
        let path = e.selection.clone().expect("a selection").caret.path;
        let path = bridge_to_engine_path(path);
        e.with_selection_doc(|d| {
            let p = d.paragraph_at_path(&path).expect("a line");
            p.inline_objects.iter().map(|o| o.at).collect::<Vec<_>>()
        })
    };
    for name in PLACES {
        for select in [true, false] {
            let steps = |place: &Place, more: &[C]| {
                let first = match select {
                    true => vec![place.select()],
                    false => vec![place.text(AT, AT), right()],
                };
                [first, more.to_vec()].concat()
            };
            for pasted in [true, false] {
                for keys in [vec![picture(pasted)], vec![picture(true), picture(pasted)]] {
                    let (mut e, _) = session(name, |place| steps(place, &keys));
                    assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)), "{name}");
                    assert_eq!(media(&e), [AT], "{name}");
                    for _ in &keys {
                        ok(&mut e, C::Undo);
                        assert_eq!((kind(&e), media(&e)), (CLICKED, vec![AT]), "{name}");
                    }
                    assert!(!e.undo.can_undo(), "{name}: one step each");
                }
            }
        }
    }
}

/// With the changes recorded nothing is lost: the new picture stands where a
/// letter typed over a word does, in front of the old one, which is marked as
/// deleted, and a rejection leaves no trace. The next one takes the place of
/// the one put in.
#[test]
fn with_the_changes_recorded_the_replaced_picture_stays() {
    use engine::RevisionKind::{Delete, Insert};
    let (doc, at) = place_in_a_line();
    let doc = doc.insert_inline_image_at(at, png(), 914_400, 457_200);
    let whole = |doc: &DocumentTree| {
        let p = doc.nth_paragraph(0).expect("a line").clone();
        (p.text, p.revisions, p.inline_objects)
    };
    let both = "ab\u{FFFC}\u{FFFC}cd";
    let (new, old) = ((AT, AT + LEN), (AT + LEN, AT + 2 * LEN));
    for pasted in [false, true] {
        let mut e = selected_in(doc.clone());
        ok(&mut e, C::ToggleTrackChanges { enabled: true });
        for times in 1..=2 {
            ok(&mut e, picture(pasted));
            let (text, mut changes, _) = state(&e);
            changes.sort_by_key(|c| c.1);
            let expected = [(Insert, new.0, new.1), (Delete, old.0, old.1)];
            assert_eq!(
                (text.as_str(), changes),
                (both, expected.to_vec()),
                "{times}"
            );
            assert_eq!((kind(&e), ends(&e)), (CLICKED, new), "{times}");
        }
        ok(&mut e, C::RejectAllRevisions);
        assert_eq!(whole(e.undo.current()), whole(&doc), "{pasted}");
    }
}

/// The first line of `doc` holds an object at [`AT`]: a session that has it
/// selected.
fn selected_in(doc: DocumentTree) -> Engine {
    let mut e = engine_with(doc);
    let select = C::SelectObject {
        path: BridgeBlockPath::top(0),
        at: AT,
        story_area: None,
        story_rid: String::new(),
    };
    ok(&mut e, select);
    assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)));
    e
}

fn place_in_a_line() -> (DocumentTree, EnginePos) {
    let doc = DocumentTree::from_paragraphs(["abcd".to_owned()]);
    (doc, EnginePos::new(EngineBlockPath::top(0), AT))
}

/// A text box, and a picture the text flows around: no letter of the line. A
/// picture out of a file goes behind it, only what is pasted takes its place.
/// Escape leads back to the text: the arrows move what floats, so no other key
/// would.
#[test]
fn a_text_box_and_a_picture_that_floats_are_no_letter_of_the_line() {
    let (doc, at) = place_in_a_line();
    let floats = C::SetImageWrap {
        path: BridgeBlockPath::top(0),
        at: AT,
        wrap: bridge::ImageWrapMode::Square,
        story: Vec::new(),
        place: None,
    };
    let photo = doc.insert_inline_image_at(at.clone(), png(), 914_400, 457_200);
    let (text_box, ..) = doc.insert_text_box_at(at, 914_400, 914_400);
    for (doc, lift) in [(text_box, None), (photo, Some(floats))] {
        let after = |cmd: C| {
            let mut e = selected_in(doc.clone());
            if let Some(lift) = lift.clone() {
                ok(&mut e, lift);
                assert_eq!(kind(&e), CLICKED);
            }
            ok(&mut e, cmd);
            e
        };
        let text = |e: &Engine| line(e, &BridgeBlockPath::top(0));
        assert_eq!(text(&after(picture(false))), "ab\u{FFFC}\u{FFFC}cd");
        assert_eq!(text(&after(picture(true))), "ab\u{FFFC}cd");
        let e = after(C::StepOut);
        assert_eq!((kind(&e), ends(&e)), (TEXT, (AT, AT)));
    }
}

/// In a right-to-left line Left goes on in the text and Right goes back; in a
/// left-to-right one it is the other way round, among Arabic letters too.
#[test]
fn the_arrows_go_the_way_the_line_is_read() {
    let line_of = |text: &str, at: u32, rtl: bool| {
        let doc = DocumentTree::from_text(text);
        let at = EnginePos::new(EngineBlockPath::top(0), at);
        let doc = doc.insert_inline_image_at(at, png(), 914_400, 457_200);
        let mut e = engine_with(doc);
        if rtl {
            let direction = Direction::Rtl;
            let range = Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 0),
            });
            ok(&mut e, C::SetParagraphDirection { range, direction });
        }
        e
    };
    /* Two letters of two bytes, the picture, two more. */
    for rtl in [true, false] {
        use MoveDirection::{Left, Right};
        let (on, back) = if rtl { (Left, Right) } else { (Right, Left) };
        let mut e = line_of("\u{0627}\u{0628}\u{062A}\u{062B}", 4, rtl);
        let behind = 4 + LEN;
        let place = |at: u32| {
            let range = BridgeLogicalRange {
                start: bpos_top(0, at),
                end: bpos_top(0, at),
            };
            let caret = bpos_top(0, at);
            C::SetSelection { range, caret }
        };
        let select = || C::SelectObject {
            path: BridgeBlockPath::top(0),
            at: 4,
            story_area: None,
            story_rid: String::new(),
        };
        let mut run = |steps: &[C]| {
            for step in steps {
                ok(&mut e, step.clone());
            }
            (kind(&e), ends(&e))
        };
        let grow = |direction| key(direction, true);
        assert_eq!(run(&[place(4), grow(on)]), (MARKED, (4, behind)), "{rtl}");
        assert_eq!(run(&[grow(on)]), (TEXT, (4, behind + 2)), "{rtl}");
        assert_eq!(run(&[grow(back)]), (MARKED, (4, behind)), "{rtl}");
        assert_eq!(run(&[grow(back)]), (TEXT, (4, 4)), "{rtl}");
        let taken = run(&[place(behind), grow(back)]);
        assert_eq!(taken, (MARKED, (behind, 4)), "{rtl}");
        let grown = run(&[select(), grow(on)]);
        assert_eq!(grown, (TEXT, (4, behind + 2)), "{rtl}");
        let grown = run(&[select(), grow(back)]);
        assert_eq!(grown, (TEXT, (behind, 2)), "{rtl}");
        let leave = |direction| key(direction, false);
        let gone = (TEXT, (behind, behind));
        assert_eq!(run(&[select(), leave(on)]), gone, "{rtl}");
        assert_eq!(run(&[select(), leave(back)]), (TEXT, (4, 4)), "{rtl}");
    }
}

/// The pointer marks it too; Shift and a click grow a picture that was picked
/// as a whole, and it stays in the selection to either side.
#[test]
fn a_drag_over_exactly_the_picture_selects_it() {
    let mut e = engine_with(document());
    let row = |offset| bpos_top(1, offset);
    let extend = |e: &mut Engine, to: u32| {
        let extend = C::ExtendSelection {
            to: row(to),
            modifier: bridge::SelectionModifier::Shift,
        };
        ok(e, extend);
        (kind(e), ends(e))
    };
    let caret = |at: u32| C::SetSelection {
        range: BridgeLogicalRange {
            start: row(at),
            end: row(at),
        },
        caret: row(at),
    };
    ok(&mut e, caret(AT));
    assert_eq!(extend(&mut e, AT + LEN), (MARKED, (AT, AT + LEN)));
    assert_eq!(extend(&mut e, AT + LEN + 1), (TEXT, (AT, AT + LEN + 1)));
    assert_eq!(extend(&mut e, AT + LEN), (MARKED, (AT, AT + LEN)));
    assert_eq!(extend(&mut e, 1), (TEXT, (AT, 1)));

    let select = || C::SelectObject {
        path: BridgeBlockPath::top(1),
        at: AT,
        story_area: None,
        story_rid: String::new(),
    };
    ok(&mut e, select());
    assert_eq!(extend(&mut e, 1), (TEXT, (AT + LEN, 1)));
    ok(&mut e, select());
    assert_eq!(extend(&mut e, AT + LEN + 2), (TEXT, (AT, AT + LEN + 2)));
    ok(&mut e, select());
    assert_eq!(extend(&mut e, AT), (MARKED, (AT + LEN, AT)));
}

/// More than the picture is not the picture: its paragraph with the mark, the
/// content of a cell that Tab goes through.
#[test]
fn a_paragraph_and_a_cell_that_hold_one_picture_stay_text() {
    let picture = |doc: DocumentTree, path: EngineBlockPath| {
        doc.insert_inline_image_at(EnginePos::new(path, 0), png(), 914_400, 457_200)
    };
    let two = DocumentTree::from_paragraphs([String::new(), "next".into()]);
    let mut e = engine_with(picture(two, EngineBlockPath::top(0)));
    let whole = |e: &Engine| (kind(e), ends(e), e.live_mark_selection().is_some());
    ok(&mut e, right());
    assert_eq!(whole(&e), (MARKED, (0, LEN), false));
    ok(&mut e, key(MoveDirection::LineHome, false));
    ok(&mut e, key(MoveDirection::LineEnd, true));
    assert_eq!(whole(&e), (TEXT, (0, LEN), true));
    /* The text that takes its place, and its deletion undone. */
    ok(&mut e, typed("x"));
    assert_eq!(line(&e, &BridgeBlockPath::top(0)), "x");
    ok(&mut e, C::Undo);
    assert_eq!(whole(&e), (TEXT, (0, LEN), true));

    /* Tab, Tab: the cell with the logo, and the one behind it. */
    let doc = DocumentTree::from_paragraphs(["a line".to_owned()]);
    let doc = doc.insert_table(EngineBlockPath::top(1), 1, 3);
    let cell = |col| {
        use engine::PathStep as S;
        EngineBlockPath {
            steps: vec![S::Block(1), S::Cell { row: 0, col }, S::Block(0)],
        }
    };
    let mut e = engine_with(picture(doc, cell(1)));
    let start = BridgeLogicalPos {
        path: engine_to_bridge_path(cell(0)),
        offset: 0,
    };
    let range = BridgeLogicalRange {
        start: start.clone(),
        end: start.clone(),
    };
    ok(
        &mut e,
        C::SetSelection {
            range,
            caret: start,
        },
    );
    ok(&mut e, C::TabKey { shift: false });
    assert_eq!((kind(&e), ends(&e)), (TEXT, (0, LEN)));
    ok(&mut e, C::TabKey { shift: false });
    let caret = e.selection.clone().expect("a caret").caret;
    assert_eq!(bridge_to_engine_path(caret.path), cell(2));
}

/// A shape, a line, a chart and a text box in the line are objects too, and a
/// formula is selected with its tab as before.
#[test]
fn every_object_in_the_line_is_reached() {
    let doc = DocumentTree::from_paragraphs(["abcd".to_owned()]);
    let caret = |at: u32| C::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(0, at),
            end: bpos_top(0, at),
        },
        caret: bpos_top(0, at),
    };
    let objects = [
        C::InsertChart {
            data: bridge::ChartData {
                kind: Some(bridge::ChartKind::Column),
                title: None,
                legend: None,
                labels: false,
                categories: vec!["One".into()],
                series: vec![bridge::ChartSeriesData {
                    name: "Sales".into(),
                    values: vec![Some(1.0)],
                    source: None,
                }],
            },
        },
        picture(false),
    ];
    for object in objects {
        let mut e = engine_with(doc.clone());
        ok(&mut e, caret(2));
        ok(&mut e, object.clone());
        assert_eq!(line(&e, &BridgeBlockPath::top(0)), "ab\u{FFFC}cd");
        ok(&mut e, caret(2));
        ok(&mut e, right());
        assert_eq!((kind(&e), ends(&e)), (MARKED, (2, 5)), "{object:?}");
        assert_eq!(e.image_geometry().expect("a layout").len(), 1);
    }
    let mut e = engine_with(doc);
    ok(&mut e, caret(2));
    let linear = "x/y".into();
    ok(
        &mut e,
        C::InsertEquation {
            linear,
            replace: false,
        },
    );
    ok(&mut e, caret(2));
    let evt = ok(&mut e, right());
    let Event::SelectionChanged { equation, .. } = evt else {
        panic!("{evt:?}");
    };
    assert!(equation.is_some(), "the tab of the formula");
}

/// Said aloud: the picture when it is marked, then the letter alone.
#[test]
fn a_screen_reader_hears_what_came_into_the_selection() {
    let mut e = engine_with(document());
    ok(
        &mut e,
        C::SetCaretReading {
            on: true,
            passed: false,
        },
    );
    let place = C::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(1, AT),
            end: bpos_top(1, AT),
        },
        caret: bpos_top(1, AT),
    };
    ok(&mut e, place);
    let _ = e.drain_caret_reading();
    let mut said = |cmd: C| {
        ok(&mut e, cmd);
        match e.drain_caret_reading() {
            Some(Event::Announcement { message, .. }) => message,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(said(right()), "picture, selected");
    assert_eq!(said(right()), "c, selected");
    assert_eq!(said(left()), "c, unselected");
    assert_eq!(said(left()), "unselected, picture");
}

/// A selection the journal of an older engine holds as text stays text: its
/// next letter took the picture's place then.
#[test]
fn a_restored_selection_is_what_it_was() {
    let mut e = engine_with(document());
    e.selection = Some(SelectionState {
        anchor: bpos_top(1, AT),
        caret: bpos_top(1, AT + LEN),
        ideal_x: None,
        kind: TEXT,
    });
    let state = e.journal_entry_for(&left(), true);
    assert!(matches!(state, C::RestoreSelection { .. }), "{state:?}");
    let mut back = engine_with(document());
    apply(&mut back, state);
    assert_eq!((kind(&back), ends(&back)), (TEXT, (AT, AT + LEN)));
    ok(&mut back, typed("x"));
    assert_eq!(line(&back, &BridgeBlockPath::top(1)), "abxcd");
}
