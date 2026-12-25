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

/// A paragraph of a file with the formula `content` in it.
fn line(content: &str) -> String {
    format!("<w:p>{}</w:p>", omml::inline(content))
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

/// The caret stands in the frame of the formula it is in: with its middle, for
/// it is taller than a line without tall letters.
fn caret_is_inside(e: &mut Engine) {
    assert!(e.in_equation(), "{:?}", e.selection);
    let frame = state(e).expect("an equation").rects[0];
    let caret = caret_rect(e);
    let near = |v: f32, lo: f32, hi: f32| lo - 1.0 <= v && v <= hi + 1.0;
    assert!(
        near(caret.x, frame.x, frame.x + frame.w)
            && near(caret.y + caret.h / 2.0, frame.y, frame.y + frame.h),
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
    let lines = ["first", "second"].map(str::to_owned);
    let mut e = with_fonts(engine_with(DocumentTree::from_paragraphs(lines)));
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
    ok(&mut e, Command::TabKey { shift: false });
    caret_is_inside(&mut e);
    ok(&mut e, Command::TabKey { shift: false });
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

/// The first formula of the story in front as it is set: its box, its left
/// edge, its baseline.
fn as_set(e: &Engine) -> (Arc<layout::math::MathBox>, f32, f32) {
    let geom = e.document_geometry().expect("layout");
    let set = geom.iter().find_map(|line| {
        let run = line.runs.iter().find(|r| r.formula.is_some())?;
        let (math, x) = run.formula.clone()?;
        Some((math, x, line.baseline))
    });
    set.expect("a formula")
}

/// The point in front of item `item` of the part `path` leads to, in the
/// formula the first paragraph begins with.
fn stop(e: &Engine, path: &[u32], item: u32) -> BridgePoint {
    let (math, x, baseline) = as_set(e);
    let doc = e.undo.current();
    let object = doc.formula_at(&EngineBlockPath::top(0), 0);
    let Some(engine::InlineKind::Math { formula }) = object.map(|o| &o.kind) else {
        panic!("a formula");
    };
    let node = formula.row_node(path).expect("a part");
    let at = math.place(node, item).expect("a place");
    BridgePoint {
        x: x + at.x,
        y: baseline + at.y - 2.0,
    }
}

fn drag(e: &mut Engine, at: BridgePoint) -> Event {
    ok(e, Command::ExtendSelectionToPoint { page: 0, at })
}

/// A file with `ab/c`, and the points of the numerator's three stops.
fn a_fraction() -> (Engine, [BridgePoint; 3]) {
    let fraction = omml::fraction("", &omml::run("ab"), &omml::run("c"));
    let mut e = open(&line(&fraction));
    caret_at(&mut e, 0, 0);
    let points = [0, 1, 2].map(|i| stop(&e, &[0, 0, 0], i));
    (e, points)
}

#[test]
fn a_click_goes_into_the_formula_and_a_drag_selects_in_it() {
    let (mut e, [first, _, last]) = a_fraction();
    let bytes_before = bytes(&e, 0);
    let (math, x, baseline) = as_set(&e);
    click(&mut e, last.x, last.y);
    caret_is_inside(&mut e);
    let numerator = caret_rect(&mut e);
    click(&mut e, x + math.width / 2.0, baseline + math.descent - 2.0);
    caret_is_inside(&mut e);
    assert!(caret_rect(&mut e).y > numerator.y);
    click(&mut e, first.x, first.y);
    let Event::SelectionChanged { rects, .. } = drag(&mut e, last) else {
        panic!("a selection");
    };
    assert_eq!(rects.len(), 1, "a part of the formula is selected");
    let include_docx = Some(true);
    let copied = ok(&mut e, Command::GetSelectionAsClipboard { include_docx });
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
    let beyond = BridgePoint {
        x: x + math.width + 200.0,
        y: baseline,
    };
    drag(&mut e, beyond);
    let sel = e.selection.clone().unwrap();
    assert_eq!(sel.kind, SelectionKind::Linear);
    assert_eq!((sel.anchor.offset, sel.caret.offset), (0, 3));
    /* Its paragraph's mark too, until the caret is in it again. */
    assert!(e.mark_selection.is_some());
    click(&mut e, first.x, first.y);
    assert!(e.mark_selection.is_none());
    assert_eq!(bytes(&e, 0), bytes_before, "looking changes nothing");
}

/// A double click takes the name or number under it; what is typed then takes
/// its place. The shell sends both commands: the press, and the click once the
/// button is up.
#[test]
fn a_double_click_selects_a_word_of_the_formula() {
    let (mut e, [_, middle, _]) = a_fraction();
    let select = Command::SelectUnitsInPage {
        page: 0,
        from: middle,
        to: middle,
        unit: SelectionUnit::Word,
    };
    ok(&mut e, select);
    ok(&mut e, Command::SelectWordAt { at: middle });
    type_keys(&mut e, "z");
    assert_eq!(says(&e), ["[z/c]"]);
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
    ok(
        &mut other,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(says(&other), ["[y+x=1/2]"]);
}

/// A key in a formula leaves every byte of the others, and of the rest of its
/// own.
#[test]
fn a_key_changes_only_what_it_is_about() {
    let old = omml::fraction("", &omml::run("a"), &omml::run("b"));
    let first = format!("<w:p>{}</w:p>", omml::display("left", &old));
    let mut e = open(&(first + &line(&omml::run("z"))));
    let before = [bytes(&e, 0), bytes(&e, 1)];
    caret_at(&mut e, 0, 0);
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
    let mut e = open(&line(&omml::run("x")));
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
    let doc = e.undo.current();
    let list = doc.revision_entries();
    assert_eq!(list.len(), 2, "{list:?}");
    /* The review pane: one card, "Replaced x with a/b+cx". */
    let mut words = doc.change_words(&list, &|| doc.note_markers());
    words.sort_by_key(|w| w.place);
    let said: Vec<_> = words.iter().map(|w| (w.change, &*w.text)).collect();
    let change = words[0].change;
    assert_eq!(said, [(change, "x"), (change, "a/b+cx")]);
    assert!(words.iter().all(|w| w.holds == ["equation"]));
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
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let text_box = Command::InsertTextBox {
        at: None,
        width_emu: 1_828_800,
        height_emu: 914_400,
    };
    for (story, enter) in [
        ("header", band(HeaderFooterArea::Header)),
        ("footer", band(HeaderFooterArea::Footer)),
        ("cell", Command::InsertTableAtCaret { rows: 1, cols: 1 }),
        ("footnote", Command::InsertFootnote { at: None }),
        ("text box", text_box),
    ] {
        let mut e = blank("");
        ok(&mut e, enter);
        e.pending_announcements.clear();
        ok(&mut e, equation(""));
        let said = e.pending_announcements.drain(..).map(|(_, words)| words);
        assert_eq!(said.collect::<Vec<_>>(), ["Equation inserted"], "{story}");
        type_keys(&mut e, "x_1 ");
        caret_is_inside(&mut e);
        assert!(
            says(&e).iter().any(|p| p.ends_with("[x_1]")),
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

/// Words that are deleted in review mode came back in the equation, where the
/// page did not even show them.
#[test]
fn deleted_words_do_not_become_the_equation() {
    let select = |e: &mut Engine, from: u32, to: u32| {
        let range = BridgeLogicalRange {
            start: bpos_top(0, from),
            end: bpos_top(0, to),
        };
        let caret = range.end.clone();
        ok(e, Command::SetSelection { range, caret });
    };
    for recorded in [false, true] {
        let mut e = blank("let a/xb be");
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, 6, 7);
        delete(&mut e, false);
        ok(&mut e, Command::ToggleTrackChanges { enabled: recorded });
        select(&mut e, 4, 8);
        ok(&mut e, equation(""));
        assert!(says(&e)[0].contains("[a/b]"), "{:?}", says(&e));
        ok(&mut e, Command::Undo);

        /* No words are left of these: the equation goes behind them. */
        select(&mut e, 6, 7);
        ok(&mut e, equation(""));
        assert!(says(&e)[0].starts_with("let a/x["), "{:?}", says(&e));
    }
}

#[test]
fn an_equation_stands_where_it_is_put() {
    let mut e = blank("");
    ok(&mut e, equation("x"));
    let put = |display, align| Command::SetEquationLayout { display, align };
    e.pending_announcements.clear();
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
    let said = e.pending_announcements.drain(..).map(|(_, words)| words);
    let said: Vec<String> = said.collect();
    assert_eq!(
        said,
        ["Equation on a line of its own", "Equation in the line"]
    );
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

/// What is no text goes behind the formula.
#[test]
fn a_line_goes_behind_the_formula() {
    let mut e = blank("a");
    caret_at(&mut e, 0, 1);
    ok(&mut e, equation("x"));
    ok(&mut e, Command::InsertHorizontalLine);
    assert!(says(&e)[0].starts_with("a[x]\u{FFFC}"), "{:?}", says(&e));
    ok(&mut e, Command::Undo);
    assert_eq!(says(&e), ["a[x]"]);
    assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 4));
}

#[test]
fn a_replay_gives_the_same_formula_and_the_same_place() {
    let live = session(blank("ab"), |e, key| {
        let types = |c: &str| Command::InsertText {
            at: None,
            text: c.into(),
        };
        let moves = |direction, extend| Command::MoveCaret { direction, extend };
        key(e, equation("⬚/⬚"));
        for c in ["x", "^", "2", " "] {
            key(e, types(c));
        }
        key(e, Command::TabKey { shift: false });
        key(e, types("y"));
        key(e, moves(MoveDirection::Up, false));
        let (forward, by_word) = (false, false);
        key(e, Command::DeleteAtCaret { forward, by_word });
        key(e, Command::Undo);
        key(e, types("z"));
        key(e, moves(MoveDirection::Left, true));
        key(e, moves(MoveDirection::Right, false));
    });
    assert!(live.in_equation());
}

/// Escape asks no page: a recovery that brought everything back spoke of an
/// edit that "depends on the page layout".
#[test]
fn a_replayed_way_out_of_a_formula_is_nothing_to_warn_of() {
    let mut live = blank("ab");
    ok(&mut live, equation("x"));
    assert!(live.in_equation());
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    ok(&mut live, Command::StepOut);
    assert!(!live.in_equation());

    let mut back = blank("stale");
    let recover = Command::Recover {
        snapshot,
        log_tail: vec![Command::StepOut],
        renderer_downgrade: None,
        package: None,
    };
    match ok(&mut back, recover) {
        Event::Recovered {
            applied_commands,
            layout_dependent_commands,
            ..
        } => assert_eq!((applied_commands, layout_dependent_commands), (1, 0)),
        other => panic!("{other:?}"),
    }
    let place = |e: &Engine| e.selection.clone().map(|s| (s.anchor, s.caret, s.kind));
    assert_eq!(place(&back), place(&live));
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

/// Typing goes on in one undo step until the caret is moved, as in the text.
#[test]
fn typing_is_one_step_until_the_caret_moves() {
    let mut e = blank("");
    ok(&mut e, equation(""));
    let steps = e.undo.depth();
    type_keys(&mut e, "abc");
    assert_eq!(e.undo.depth(), steps + 1);
    press(&mut e, MoveDirection::Left);
    type_keys(&mut e, "d");
    assert_eq!(says(&e), ["[abdc]"]);
    assert_eq!(e.undo.depth(), steps + 2);
    ok(&mut e, Command::Undo);
    assert_eq!(says(&e), ["[abc]"]);
    caret_is_inside(&mut e);
}

/// The page sets the space beside an operator: one typed there changes
/// nothing, so it is no step, and the typing goes on in the step it is in.
#[test]
fn a_space_the_page_sets_itself_is_no_step() {
    let mut e = blank("");
    ok(&mut e, equation("a+"));
    let steps = e.undo.depth();
    type_keys(&mut e, " ");
    assert_eq!((says(&e), e.undo.depth()), (vec!["[a+]".into()], steps));

    let live = session(blank(""), |e, key| {
        key(e, equation(""));
        for c in "a + b = c".chars() {
            let text = c.to_string();
            key(e, Command::InsertText { at: None, text });
        }
    });
    assert_eq!(says(&live), ["[a+b=c]"]);
    assert_eq!(live.undo.depth(), steps + 1);
}

/// What the reader does not know stays where it is.
#[test]
fn something_unknown_in_a_formula_stays_in_it() {
    let unknown = format!("{}<m:unheardOf/>{}", omml::run("x"), omml::run("y"));
    let mut e = open(&line(&unknown));
    caret_at(&mut e, 0, 0);
    press(&mut e, MoveDirection::Right);
    type_keys(&mut e, "a");
    assert_eq!(says(&e), ["[axy]"]);
    assert!(bytes(&e, 0).contains("</m:r><m:unheardOf/><m:r>"));
}

/// A formula the tree does not hold whole is shown and never changed.
#[test]
fn a_formula_that_is_not_read_whole_is_not_changed() {
    let stray = format!("{}<m:t>y</m:t>", omml::run("x"));
    let mut e = open(&line(&stray));
    let before = bytes(&e, 0);
    caret_at(&mut e, 0, 0);
    press(&mut e, MoveDirection::Right);
    caret_is_inside(&mut e);
    let place = e.selection.clone().map(|s| s.kind);
    let depth = e.undo.depth();
    let text = "y".to_owned();
    let refused = apply(&mut e, Command::InsertText { at: None, text });
    assert!(
        matches!(
            refused,
            Event::Error {
                kind: Some(ErrorKind::EquationReadOnly),
                ..
            }
        ),
        "{refused:?}"
    );
    assert_eq!((bytes(&e, 0), e.undo.depth()), (before, depth));
    assert_eq!(e.selection.clone().map(|s| s.kind), place);
}

#[test]
fn a_protected_document_keeps_its_formulas() {
    let (mut e, _) = a_fraction();
    let before = bytes(&e, 0);
    let mut doc = e.undo.current().clone();
    doc.settings.protection = Some(engine::DocumentProtection {
        enforcement: true,
        edit: Some(engine::ProtectionEdit::ReadOnly),
        ..Default::default()
    });
    e.undo = UndoStack::new(doc, 100);
    press(&mut e, MoveDirection::Right);
    assert!(e.in_equation(), "one may look");
    let text = "y".to_owned();
    for cmd in [
        Command::InsertText { at: None, text },
        equation("y"),
        Command::SetEquationLayout {
            display: true,
            align: EquationAlign::Center,
        },
        Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        },
    ] {
        let evt = apply(&mut e, cmd);
        assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
        assert_eq!(bytes(&e, 0), before);
    }
}

/// A deleted formula is not gone in review mode, and no place to write in.
#[test]
fn a_deleted_formula_is_passed_over() {
    let (mut e, _) = a_fraction();
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    let range = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 3),
    };
    let caret = range.end.clone();
    ok(&mut e, Command::SetSelection { range, caret });
    delete(&mut e, false);
    assert_eq!(e.undo.current().revision_entries().len(), 1);
    caret_at(&mut e, 0, 0);
    press(&mut e, MoveDirection::Right);
    assert!(!e.in_equation());
    ok(&mut e, Command::RejectAllRevisions);
    caret_at(&mut e, 0, 0);
    press(&mut e, MoveDirection::Right);
    assert!(e.in_equation());
}

/// What was sent, said when the test fails.
#[derive(Default)]
struct Sent(Vec<Command>);

impl Drop for Sent {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("{:#?}", self.0);
        }
    }
}

/// Any keys, clicks and undos in any order, through layout, writer and reader:
/// the caret always has a place on the page, in a formula inside its frame,
/// and what is saved opens as the same text. After a change to any of them let
/// it run longer: `NGE_KEY_ROUNDS=2000`.
#[test]
fn any_keys_end_in_a_document_that_opens_as_it_was() {
    const KEYS: [&str; 48] = [
        "a", "x", "n", "1", "2", " ", " ", " ", "+", "-", "=", "<", ",", ".", "!", "\"", "^", "^",
        "_", "_", "/", "/", "\\", "(", ")", "(", ")", "[", "]", "|", "&", "@", "√", "∑", "∫", "■(",
        "█(", "⬚", "┴", "¯", "\u{302}", "س", "é", "😀", "sin ", "lim", "\\alpha ", "\u{2028}",
    ];
    const WAYS: [MoveDirection; 9] = [
        MoveDirection::Left,
        MoveDirection::Right,
        MoveDirection::Up,
        MoveDirection::Down,
        MoveDirection::LineHome,
        MoveDirection::LineEnd,
        MoveDirection::NextCell,
        MoveDirection::PrevCell,
        MoveDirection::OutOfEquation,
    ];
    let rounds = std::env::var("NGE_KEY_ROUNDS").map_or(12, |n| n.parse().expect("a number"));
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..rounds {
        let mut e = blank("ab");
        let mut sent = Sent::default();
        for _ in 0..40 {
            let (forward, by_word) = (below(2) == 0, below(4) == 0);
            let cmd = match below(20) {
                0..=8 => Command::InsertText {
                    at: None,
                    text: KEYS[below(KEYS.len())].into(),
                },
                9..=11 => Command::InsertEquation {
                    linear: (0..below(7)).map(|_| KEYS[below(KEYS.len())]).collect(),
                    replace: by_word,
                },
                12 | 13 => Command::DeleteAtCaret { forward, by_word },
                14 | 15 => Command::MoveCaret {
                    direction: WAYS[below(WAYS.len())],
                    extend: by_word,
                },
                16 => Command::PlaceCaretAtPoint {
                    page: 0,
                    at: BridgePoint {
                        x: below(600) as f32,
                        y: below(200) as f32,
                    },
                },
                17 => Command::SplitParagraph { at: None },
                18 => Command::Undo,
                _ => Command::Redo,
            };
            sent.0.push(cmd.clone());
            apply(&mut e, cmd);
            let caret = caret_rect(&mut e);
            assert!(caret.x.is_finite() && caret.y.is_finite() && caret.h > 0.0);
            let Some(equation) = state(&mut e).filter(|_| e.in_equation()) else {
                continue;
            };
            let middle = caret.y + caret.h / 2.0;
            assert!(
                equation.rects.iter().any(|r| {
                    let near = |v: f32, lo: f32, size: f32| lo - 1.0 <= v && v <= lo + size + 1.0;
                    near(caret.x, r.x, r.w) && near(middle, r.y, r.h)
                }),
                "{caret:?} in {:?}",
                equation.rects
            );
        }
        assert_eq!(says(&reopened(&e)), says(&e));
    }
}
