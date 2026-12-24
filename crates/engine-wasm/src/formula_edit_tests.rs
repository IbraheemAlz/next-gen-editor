//! Issue #898 — a formula made, typed, walked through and changed: live, and
//! again from the event log alone.

use super::formula_tests::{open, with_fonts};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{EquationAlign, EquationState, ErrorKind, HeaderFooterArea};
use format_docx::test_fixtures::formulas as omml;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn blank(text: &str) -> Engine {
    with_fonts(engine_with(DocumentTree::from_text(text)))
}

fn caret_at(e: &mut Engine, block: u32, offset: u32) {
    let at = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    ok(e, Command::SetSelection { range, caret: at });
}

fn equation(linear: &str) -> Command {
    Command::InsertEquation {
        linear: linear.into(),
        replace: false,
    }
}

/// One key after the other, as the keyboard sends them.
fn type_keys(e: &mut Engine, text: &str) {
    for c in text.chars() {
        let text = c.to_string();
        ok(e, Command::InsertText { at: None, text });
    }
}

fn press(e: &mut Engine, direction: MoveDirection) -> Event {
    let extend = false;
    ok(e, Command::MoveCaret { direction, extend })
}

fn delete(e: &mut Engine, forward: bool) -> Event {
    let by_word = false;
    ok(e, Command::DeleteAtCaret { forward, by_word })
}

/// The text of every paragraph of the story in front, a formula as `[…]`.
fn says(e: &Engine) -> Vec<String> {
    let doc = e.selection_doc();
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
        let mut said = String::new();
        for (at, c) in p.text.char_indices() {
            let object = p.inline_objects.iter().find(|o| o.at as usize == at);
            match object.map(|o| &o.kind) {
                Some(engine::InlineKind::Math { formula }) => {
                    said.push_str(&format!("[{}]", formula.linear_text()));
                }
                _ => said.push(c),
            }
        }
        out.push(said);
    });
    out
}

fn state(e: &mut Engine) -> Option<EquationState> {
    match e.selection_changed() {
        Event::SelectionChanged { equation, .. } => equation,
        other => panic!("{other:?}"),
    }
}

fn caret_rect(e: &mut Engine) -> BridgeRect {
    match e.selection_changed() {
        Event::SelectionChanged { caret, .. } => caret,
        other => panic!("{other:?}"),
    }
}

/// The caret stands inside the frame of the formula it is in.
fn caret_is_inside(e: &mut Engine) {
    assert!(e.in_equation(), "{:?}", e.selection);
    let frame = state(e).expect("an equation").rects[0].clone();
    let caret = caret_rect(e);
    let near = |v: f32, lo: f32, hi: f32| lo - 1.0 <= v && v <= hi + 1.0;
    assert!(
        near(caret.x, frame.x, frame.x + frame.w)
            && near(caret.y, frame.y, frame.y + frame.h)
            && near(caret.y + caret.h, frame.y, frame.y + frame.h),
        "{caret:?} in {frame:?}"
    );
}

/// What a formula of the body is written as.
fn bytes(e: &Engine, nth: usize) -> String {
    let doc = e.undo.current();
    let mut all = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
        for o in &p.inline_objects {
            if matches!(o.kind, engine::InlineKind::Math { .. }) {
                all.push(String::from_utf8(o.source_xml.clone().unwrap()).unwrap());
            }
        }
    });
    all.swap_remove(nth)
}

/// The document as it is after a save and an open.
fn reopened(e: &Engine) -> Engine {
    let package = format_docx::save_docx(e.undo.current()).expect("a package");
    let mut again = blank("");
    let evt = again.load_docx_bytes(&package, "OpenDocument", None);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    again
}

/// `keys` live, and from a snapshot and the log: the same document, the same
/// place in the formula.
fn session(
    start: Engine,
    keys: impl Fn(&mut Engine, &mut dyn FnMut(&mut Engine, Command)),
) -> Engine {
    let mut live = start;
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    let mut log_tail = Vec::new();
    keys(&mut live, &mut |e, cmd| {
        let evt = apply(e, cmd.clone());
        let done = !matches!(evt, Event::Error { .. });
        log_tail.push(e.journal_entry_for(&cmd, done));
    });
    let mut back = blank("stale");
    ok(
        &mut back,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    let saved = |e: &Engine| format_docx::save_docx(e.undo.current()).expect("a package");
    assert!(
        saved(&back) == saved(&live),
        "{:?} / {:?}",
        says(&back),
        says(&live)
    );
    let place = |e: &Engine| e.selection.clone().map(|s| (s.anchor, s.caret, s.kind));
    assert_eq!(place(&back), place(&live));
    assert_eq!(back.undo.depth(), live.undo.depth());
    live
}

#[test]
fn an_equation_is_typed_and_built_up() {
    let mut e = blank("");
    ok(&mut e, equation(""));
    let empty = state(&mut e).expect("the caret is in an equation");
    assert!(empty.display && empty.text.is_empty(), "{empty:?}");
    caret_is_inside(&mut e);
    type_keys(&mut e, "x^2");
    assert_eq!(says(&e), ["[x^2]"]);
    type_keys(&mut e, " ");
    let built = bytes(&e, 0);
    assert!(built.contains("<m:sSup>"), "{built}");
    type_keys(&mut e, "+(a+b)/c =");
    assert_eq!(says(&e), ["[x^2+(a+b)/c=]"]);
    assert!(bytes(&e, 0).contains("<m:f>"));
    caret_is_inside(&mut e);
    let again = reopened(&e);
    assert_eq!(says(&again), says(&e));
    assert_eq!(bytes(&again, 0), bytes(&e, 0));
}

/// The first Ctrl+Z gives the typed line back, the next one takes it away.
#[test]
fn what_is_built_up_is_a_step_of_its_own() {
    let mut e = blank("");
    ok(&mut e, equation(""));
    let steps = e.undo.depth();
    type_keys(&mut e, "a/b ");
    assert_eq!(e.undo.depth(), steps + 2);
    assert!(bytes(&e, 0).contains("<m:f>"));
    ok(&mut e, Command::Undo);
    assert!(!bytes(&e, 0).contains("<m:f>"));
    caret_is_inside(&mut e);
    ok(&mut e, Command::Undo);
    assert_eq!(state(&mut e).unwrap().text, "");
    caret_is_inside(&mut e);
    ok(&mut e, Command::Undo);
    assert_eq!(says(&e), [""]);
    assert!(!e.in_equation());
    for _ in 0..3 {
        ok(&mut e, Command::Redo);
    }
    assert!(bytes(&e, 0).contains("<m:f>"));
    caret_is_inside(&mut e);
    type_keys(&mut e, "+1");
    assert_eq!(says(&e), ["[a/b+1]"]);
}

#[test]
fn the_arrows_go_in_through_and_out() {
    let mut e = blank("ab");
    caret_at(&mut e, 0, 1);
    ok(&mut e, equation("x/y"));
    assert!(!state(&mut e).unwrap().display, "text stands beside it");
    caret_at(&mut e, 0, 1);
    let mut inside = 0;
    while !(press(&mut e, MoveDirection::Right), e.in_equation()).1 {
        inside += 1;
        assert!(inside < 2, "one step from the text into the formula");
    }
    let mut places = 0;
    while e.in_equation() {
        caret_is_inside(&mut e);
        press(&mut e, MoveDirection::Right);
        places += 1;
        assert!(places < 20);
    }
    /* In front, numerator twice, denominator twice, behind. */
    assert_eq!(places, 6);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 4));
    press(&mut e, MoveDirection::Left);
    let mut back = 0;
    while e.in_equation() {
        press(&mut e, MoveDirection::Left);
        back += 1;
    }
    assert_eq!(back, places);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 1));
}

/// In a right-to-left paragraph the formula still runs from left to right.
#[test]
fn in_arabic_text_the_arrows_point_the_same_way() {
    let mut e = blank("\u{645}\u{645}");
    ok(
        &mut e,
        Command::SetParagraphDirection {
            range: Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 4),
            }),
            direction: Direction::Rtl,
        },
    );
    caret_at(&mut e, 0, 2);
    ok(&mut e, equation("xy"));
    caret_at(&mut e, 0, 2);
    press(&mut e, MoveDirection::Left);
    caret_is_inside(&mut e);
    let right = caret_rect(&mut e).x;
    press(&mut e, MoveDirection::Left);
    assert!(caret_rect(&mut e).x < right);
    while e.in_equation() {
        press(&mut e, MoveDirection::Left);
    }
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 5));
}

#[test]
fn up_and_down_go_between_the_parts() {
    let mut e = blank("line one");
    ok(&mut e, Command::SplitParagraph { at: None });
    let mut e = blank("first\nsecond");
    caret_at(&mut e, 0, 5);
    ok(&mut e, equation("a/b"));
    press(&mut e, MoveDirection::Left);
    let below = caret_rect(&mut e);
    press(&mut e, MoveDirection::Up);
    let above = caret_rect(&mut e);
    assert!(above.y < below.y, "{above:?} {below:?}");
    press(&mut e, MoveDirection::Down);
    assert_eq!(caret_rect(&mut e).y, below.y);
    press(&mut e, MoveDirection::Down);
    assert!(!e.in_equation());
    assert_eq!(
        e.selection.as_ref().unwrap().caret.path,
        bpos_top(1, 0).path
    );
}

#[test]
fn tab_fills_in_one_part_after_the_other() {
    let mut e = blank("");
    ok(&mut e, equation("⬚/⬚"));
    type_keys(&mut e, "a");
    ok(&mut e, Command::TabKey { shift: false });
    type_keys(&mut e, "b");
    assert_eq!(says(&e), ["[a/b]"]);
    ok(&mut e, Command::TabKey { shift: true });
    type_keys(&mut e, "c");
    assert!(says(&e)[0].contains('c'), "{:?}", says(&e));
    for _ in 0..4 {
        ok(&mut e, Command::TabKey { shift: false });
    }
    assert!(
        !e.in_equation(),
        "behind the last one is behind the formula"
    );
    press(&mut e, MoveDirection::Left);
    press(&mut e, MoveDirection::OutOfEquation);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 3));
}

#[test]
fn backspace_takes_a_part_then_the_formula() {
    let mut e = blank("a");
    caret_at(&mut e, 0, 1);
    ok(&mut e, equation(""));
    type_keys(&mut e, "x");
    delete(&mut e, false);
    assert_eq!(state(&mut e).unwrap().text, "");
    delete(&mut e, false);
    assert_eq!(says(&e), ["a"]);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 1));
    ok(&mut e, Command::Undo);
    caret_is_inside(&mut e);
}

/// Page 0, the point `(x, y)` of the document.
fn click(e: &mut Engine, x: f32, y: f32) -> Event {
    ok(
        e,
        Command::PlaceCaretAtPoint {
            page: 0,
            at: BridgePoint { x, y },
        },
    )
}

#[test]
fn a_click_goes_into_the_formula_and_a_drag_selects_in_it() {
    let mut e = open(&omml::inline(&omml::fraction("", "ab", "c")));
    let bytes_before = bytes(&e, 0);
    caret_at(&mut e, 0, 0);
    let clicked = e.document_geometry().expect("layout");
    let line = &clicked[0];
    let run = line.runs.iter().find(|r| r.formula.is_some()).unwrap();
    let (math, x) = run.formula.clone().unwrap();
    let (top, bottom) = (line.baseline - math.ascent, line.baseline + math.descent);
    click(&mut e, x + math.width - 1.0, top + 2.0);
    caret_is_inside(&mut e);
    let numerator = caret_rect(&mut e);
    click(&mut e, x + math.width / 2.0, bottom - 2.0);
    assert!(caret_rect(&mut e).y > numerator.y);
    click(&mut e, x, top + 2.0);
    let drag = |e: &mut Engine, x: f32, y: f32| {
        let at = BridgePoint { x, y };
        ok(e, Command::ExtendSelectionToPoint { page: 0, at })
    };
    let Event::SelectionChanged { rects, .. } = drag(&mut e, x + math.width, top + 2.0) else {
        panic!("a selection");
    };
    assert_eq!(rects.len(), 1, "a part of the formula is selected");
    let copied = ok(
        &mut e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(true),
        },
    );
    let Event::ClipboardPayload {
        plain,
        html,
        range,
        docx_fragment,
        ..
    } = copied
    else {
        panic!("a payload");
    };
    assert_eq!((plain.as_str(), range), ("ab", None));
    assert!(html.contains("data-nge-omml"), "{html}");
    assert!(!docx_fragment.is_empty());
    /* Past the formula: all of it and the text on the way. */
    drag(&mut e, x + math.width + 200.0, line.baseline);
    let sel = e.selection.clone().unwrap();
    assert_eq!(sel.kind, SelectionKind::Linear);
    assert_eq!(bytes(&e, 0), bytes_before, "looking changes nothing");
}

/// What a caret in a formula copies: nothing, as in the text.
#[test]
fn a_caret_copies_nothing() {
    let mut e = blank("");
    ok(&mut e, equation("ab"));
    let evt = ok(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    );
    let Event::ClipboardPayload { plain, html, .. } = evt else {
        panic!("a payload");
    };
    assert_eq!((plain.as_str(), html.as_str()), ("", ""));
}

#[test]
fn text_and_formulas_are_pasted_into_a_formula() {
    let mut e = blank("");
    ok(&mut e, equation("x="));
    ok(&mut e, Command::PastePlain { text: "1/2".into() });
    assert_eq!(says(&e), ["[x=1/2]"]);
    ok(&mut e, Command::SelectAll);
    let copied = ok(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    );
    let Event::ClipboardPayload { html, .. } = copied else {
        panic!("a payload");
    };
    let mut other = blank("");
    ok(&mut other, equation("y+"));
    ok(&mut other, Command::PasteHtml { html });
    assert_eq!(says(&other), ["[y+x=1/2]"]);
}

/// A key in a formula leaves every byte of the others, and of the rest of its
/// own.
#[test]
fn a_key_changes_only_what_it_is_about() {
    let old = omml::fraction("", "a", "b");
    let body = format!(
        "{}{}",
        omml::display("left", &old),
        omml::inline(&omml::run("z"))
    );
    let mut e = open(&body);
    let before = [bytes(&e, 0), bytes(&e, 1)];
    let at = |e: &Engine| {
        let mut found = None;
        engine::fields::for_each_paragraph_deep(&e.undo.current().blocks, &mut |path, p| {
            let math = p
                .inline_objects
                .iter()
                .find(|o| matches!(o.kind, engine::InlineKind::Math { .. }));
            if let (None, Some(o)) = (&found, math) {
                found = Some((path, o.at));
            }
        });
        found.unwrap()
    };
    let (path, offset) = at(&e);
    let place = BridgeLogicalPos {
        path: engine_to_bridge_path(path),
        offset,
    };
    let range = BridgeLogicalRange {
        start: place.clone(),
        end: place.clone(),
    };
    ok(
        &mut e,
        Command::SetSelection {
            range,
            caret: place,
        },
    );
    press(&mut e, MoveDirection::Right);
    press(&mut e, MoveDirection::LineEnd);
    type_keys(&mut e, "c");
    let after = [bytes(&e, 0), bytes(&e, 1)];
    assert_eq!(after[1], before[1]);
    let common = before[0]
        .bytes()
        .zip(after[0].bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let tail = &before[0][common..];
    assert!(after[0].ends_with(tail), "{before:?}\n{after:?}");
    ok(&mut e, Command::Undo);
    assert_eq!([bytes(&e, 0), bytes(&e, 1)], before);
}

#[test]
fn enter_ends_the_formula_and_shift_enter_gives_it_a_line() {
    let mut e = blank("");
    ok(&mut e, equation("a=b"));
    type_keys(&mut e, "\u{2028}");
    type_keys(&mut e, "c=d");
    let tree = says(&e);
    assert_eq!(tree.len(), 1);
    caret_is_inside(&mut e);
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(says(&e).len(), 2);
    assert!(!e.in_equation());
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(1, 0));
}

/// Review mode: one insertion for a new formula, however many keys; a changed
/// one is the old one deleted and the new one inserted.
#[test]
fn review_mode_records_a_formula_as_one_change() {
    let mut e = open(&omml::inline(&omml::run("x")));
    let before = bytes(&e, 0);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_at(&mut e, 0, 0);
    for _ in 0..80 {
        press(&mut e, MoveDirection::Right);
        if e.in_equation() {
            break;
        }
    }
    type_keys(&mut e, "a/b +c");
    assert!(e.in_equation());
    let list = e.undo.current().revision_entries();
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(bytes(&e, 0), before);
    let changed = e.undo.current().clone();
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(bytes(&e, 0), before);
    let again = blank("");
    let mut again = Engine {
        undo: UndoStack::new(changed, 100),
        ..again
    };
    ok(&mut again, Command::AcceptAllRevisions);
    assert!(says(&again)[0].contains("a/b+c"), "{:?}", says(&again));
}

#[test]
fn a_formula_can_be_made_wherever_text_can() {
    for (area, story) in [
        (Some(HeaderFooterArea::Header), "header"),
        (Some(HeaderFooterArea::Footer), "footer"),
        (None, "cell"),
    ] {
        let mut e = blank("");
        match area {
            Some(area) => {
                let enter = Command::EnterHeaderFooter {
                    page: 0,
                    area,
                    slot: None,
                };
                ok(&mut e, enter);
            }
            None => {
                ok(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
            }
        }
        ok(&mut e, equation(""));
        type_keys(&mut e, "x_1 ");
        caret_is_inside(&mut e);
        assert!(
            says(&e).contains(&"[x_1]".to_string()),
            "{story}: {:?}",
            says(&e)
        );
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::Undo);
        assert!(state(&mut e).unwrap().text.is_empty(), "{story}");
    }
}

#[test]
fn selected_words_become_the_equation() {
    let mut e = blank("let a/b be");
    let range = BridgeLogicalRange {
        start: bpos_top(0, 4),
        end: bpos_top(0, 7),
    };
    let caret = range.end.clone();
    ok(&mut e, Command::SetSelection { range, caret });
    ok(&mut e, equation(""));
    assert_eq!(says(&e), ["let [a/b] be"]);
    assert!(bytes(&e, 0).contains("<m:f>"));
}

#[test]
fn an_equation_stands_where_it_is_put() {
    let mut e = blank("");
    ok(&mut e, equation("x"));
    let put = |display, align| Command::SetEquationLayout { display, align };
    ok(&mut e, put(true, EquationAlign::Left));
    let now = state(&mut e).unwrap();
    assert_eq!((now.display, now.align), (true, EquationAlign::Left));
    assert!(
        bytes(&e, 0).contains("<m:jc m:val=\"left\"/>"),
        "{}",
        bytes(&e, 0)
    );
    let depth = e.undo.depth();
    ok(&mut e, put(true, EquationAlign::Left));
    assert_eq!(e.undo.depth(), depth, "it stands there already");
    ok(&mut e, put(false, EquationAlign::CenterGroup));
    assert!(!state(&mut e).unwrap().display);
    caret_is_inside(&mut e);
    let mut e = blank("x");
    let refused = apply(&mut e, put(true, EquationAlign::Left));
    assert!(
        matches!(
            refused,
            Event::Error {
                kind: Some(ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{refused:?}"
    );
}

/// What is no text goes behind the formula, and formatting is the formula's.
#[test]
fn other_commands_see_the_formula_selected() {
    let mut e = blank("a");
    caret_at(&mut e, 0, 1);
    ok(&mut e, equation("x"));
    ok(&mut e, Command::InsertHorizontalLine);
    assert!(says(&e)[0].starts_with("a[x]\u{FFFC}"), "{:?}", says(&e));
    ok(&mut e, Command::Undo);
    caret_is_inside(&mut e);
}

#[test]
fn a_replay_gives_the_same_formula_and_the_same_place() {
    let live = session(blank("ab"), |e, key| {
        key(e, equation("⬚/⬚"));
        for c in "x^2 ".chars() {
            key(
                e,
                Command::InsertText {
                    at: None,
                    text: c.to_string(),
                },
            );
        }
        key(e, Command::TabKey { shift: false });
        key(
            e,
            Command::InsertText {
                at: None,
                text: "y".into(),
            },
        );
        key(
            e,
            Command::MoveCaret {
                direction: MoveDirection::Up,
                extend: false,
            },
        );
        key(
            e,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        );
        key(e, Command::Undo);
        key(
            e,
            Command::InsertText {
                at: None,
                text: "z".into(),
            },
        );
        key(
            e,
            Command::MoveCaret {
                direction: MoveDirection::Left,
                extend: true,
            },
        );
        key(
            e,
            Command::MoveCaret {
                direction: MoveDirection::Right,
                extend: false,
            },
        );
    });
    assert!(live.in_equation());
}

/// An IME (or a dead key: `^` on many keyboards) composes into the formula.
#[test]
fn what_is_composed_goes_into_the_formula() {
    let mut e = blank("");
    ok(&mut e, equation("x"));
    let compose = |e: &mut Engine, text: &str| {
        ok(e, Command::BeginComposition { at: None });
        let update = Command::UpdateComposition {
            text: text.into(),
            target_range: None,
        };
        ok(e, update);
        ok(e, Command::EndComposition { commit: true });
    };
    compose(&mut e, "^");
    type_keys(&mut e, "2 ");
    assert_eq!(says(&e), ["[x^2]"]);
    assert!(bytes(&e, 0).contains("<m:sSup>"));
    compose(&mut e, "\u{4F60}");
    assert!(says(&e)[0].contains('\u{4F60}'));
    caret_is_inside(&mut e);
}
