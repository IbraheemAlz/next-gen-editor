//! Issue #862 — content controls through the real dispatcher: ticking,
//! choosing, dates, placeholders, locks, and what the saved file says.

use super::*;
use bridge::{ControlAppearance, ControlKind as Kind, ControlState, ControlValue, ErrorKind};
use format_docx::test_fixtures::{CONTROL_TEXTS, content_controls_docx, control_line as line};

const FORMS: &str = "<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>";

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

fn open(protection: &str) -> Engine {
    open_docx(content_controls_docx(protection))
}

fn open_docx(bytes: Vec<u8>) -> Engine {
    let mut e = assemble_engine(None, None);
    let face = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), face).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let opened = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("controls.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    e
}

fn text(e: &Engine, i: usize) -> String {
    e.undo
        .current()
        .paragraph_at_path(&to_engine_pos(bpos_top(i as u32, 0)).path)
        .expect("a paragraph")
        .text
        .to_string()
}

fn select(e: &mut Engine, i: usize, from: usize, to: usize) -> Event {
    let (start, end) = (
        bpos_top(i as u32, from as u32),
        bpos_top(i as u32, to as u32),
    );
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    )
}

fn place(e: &mut Engine, i: usize, at: usize) -> Event {
    select(e, i, at, at)
}

fn type_text(e: &mut Engine, s: &str) -> Event {
    apply(
        e,
        Command::InsertText {
            at: None,
            text: s.into(),
        },
    )
}

fn delete(e: &mut Engine, forward: bool) -> Event {
    apply(
        e,
        Command::DeleteAtCaret {
            forward,
            by_word: false,
        },
    )
}

fn set(e: &mut Engine, i: usize, at: usize, value: ControlValue) -> Event {
    apply(
        e,
        Command::SetControlValue {
            at: Some(bpos_top(i as u32, at as u32)),
            value,
        },
    )
}

fn control(evt: &Event) -> ControlState {
    match evt {
        Event::SelectionChanged {
            control: Some(c), ..
        } => c.clone(),
        other => panic!("no control in {other:?}"),
    }
}

fn outside(evt: &Event) -> bool {
    matches!(evt, Event::SelectionChanged { control: None, .. })
}

fn refusal(evt: &Event) -> Option<ErrorKind> {
    match evt {
        Event::Error { kind, .. } => *kind,
        _ => None,
    }
}

/// The selected bytes of its paragraph.
fn selected(e: &Engine) -> (u32, u32) {
    let sel = e.selection.as_ref().expect("a selection");
    let (s, t) = ordered(sel.anchor.clone(), sel.caret.clone());
    (s.offset, t.offset)
}

fn saved(e: &mut Engine) -> String {
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("save");
    };
    format_docx::check_part_xml_well_formed(&bytes, "word/document.xml").expect("well formed");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("word/document.xml").expect("part"),
        &mut out,
    )
    .expect("utf-8");
    out
}

/// The `<w:sdt>` with `id`, from its start to its first end tag.
fn sdt(xml: &str, id: u32) -> &str {
    let at = xml
        .find(&format!("<w:id w:val=\"{id}\"/>"))
        .expect("the control");
    /* One that was pasted binds the prefixes it needs itself. */
    let from = xml[..at].rfind("<w:sdt>").max(xml[..at].rfind("<w:sdt "));
    let from = from.expect("its start");
    let to = at + xml[at..].find("</w:sdt>").expect("its end");
    &xml[from..to]
}

/// The arrow stops on the box, Space ticks it, a second Space clears it;
/// one undo step each, and the file differs in the state and the character
/// alone.
#[test]
fn space_ticks_the_check_box_the_arrow_stopped_on() {
    let mut e = open("");
    let source = saved(&mut e);
    assert!(
        outside(&place(&mut e, line::CHECK, 7)),
        "in front of the box"
    );
    let evt = apply(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::Right,
            extend: false,
        },
    );
    let c = control(&evt);
    assert!(matches!(c.kind, Kind::CheckBox { checked: false }), "{c:?}");
    assert_eq!((c.title.as_str(), c.block), ("Agree", false));
    assert_eq!(selected(&e), (7, 10), "the box is selected whole");

    let depth = e.undo.depth();
    let evt = type_text(&mut e, " ");
    assert!(
        matches!(control(&evt).kind, Kind::CheckBox { checked: true }),
        "{evt:?}"
    );
    assert_eq!(text(&e, line::CHECK), "Agree: \u{2612} yes");
    assert_eq!(selected(&e), (7, 10), "still selected");
    assert_eq!(e.undo.depth(), depth + 1);
    let ticked = saved(&mut e);
    assert_eq!(
        ticked,
        source
            .replacen(
                "<w14:checked w14:val=\"0\"/>",
                "<w14:checked w14:val=\"1\"/>",
                1
            )
            .replacen("<w:t>\u{2610}</w:t>", "<w:t>\u{2612}</w:t>", 1),
        "only the state and the character changed"
    );

    type_text(&mut e, " ");
    assert_eq!(text(&e, line::CHECK), CONTROL_TEXTS[line::CHECK]);
    assert_eq!(saved(&mut e), source, "ticked and cleared: the source");
    /* What it says already is no step. */
    let depth = e.undo.depth();
    set(
        &mut e,
        line::CHECK,
        8,
        ControlValue::Check {
            checked: Some(false),
        },
    );
    assert_eq!(e.undo.depth(), depth);
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, line::CHECK), "Agree: \u{2612} yes");
    /* Another key does not overwrite it; Delete takes it away whole. */
    select(&mut e, line::CHECK, 7, 10);
    assert_eq!(
        refusal(&type_text(&mut e, "x")),
        Some(ErrorKind::ControlNotTypable)
    );
    delete(&mut e, false);
    assert_eq!(text(&e, line::CHECK), "Agree:  yes");
    assert!(!saved(&mut e).contains("<w:id w:val=\"1001\"/>"));
}

/// A state whose font is a symbol font is written as `<w:sym>`, in it.
#[test]
fn a_symbol_font_box_keeps_its_font() {
    let mut e = open("");
    let evt = set(
        &mut e,
        line::WINGDINGS,
        12,
        ControlValue::Check { checked: None },
    );
    assert!(
        matches!(control(&evt).kind, Kind::CheckBox { checked: false }),
        "{evt:?}"
    );
    let xml = saved(&mut e);
    let sdt = sdt(&xml, 1002);
    assert!(
        sdt.contains("<w14:checked w14:val=\"0\"/>") && sdt.contains("w:char=\"F0A8\""),
        "{sdt}"
    );
    assert!(sdt.contains("w:font=\"Wingdings\""), "{sdt}");
}

/// Entering a list that shows its placeholder selects it; an item replaces
/// it in the control's own look; the empty entry brings it back; typing is
/// refused with a reason.
#[test]
fn a_list_item_replaces_the_placeholder() {
    let mut e = open("");
    let c = control(&place(&mut e, line::LIST, 12));
    assert!(c.placeholder);
    assert_eq!(selected(&e), (8, 23), "the placeholder is selected whole");
    let Kind::DropDownList { items, selected: s } = &c.kind else {
        panic!("{c:?}");
    };
    assert_eq!(
        (items.len(), items[2].text.as_str(), *s),
        (3, "South", None)
    );

    assert_eq!(
        refusal(&type_text(&mut e, "x")),
        Some(ErrorKind::ControlNotTypable)
    );
    assert_eq!(text(&e, line::LIST), CONTROL_TEXTS[line::LIST]);

    let c = control(&set(&mut e, line::LIST, 8, ControlValue::Item { index: 2 }));
    assert_eq!(text(&e, line::LIST), "Region: South");
    assert_eq!(selected(&e), (8, 13), "the item is selected as one");
    assert_eq!(
        refusal(&type_text(&mut e, "x")),
        Some(ErrorKind::ControlNotTypable)
    );
    assert!(
        matches!(
            c.kind,
            Kind::DropDownList {
                selected: Some(2),
                ..
            }
        ) && !c.placeholder,
        "{c:?}"
    );
    let xml = saved(&mut e);
    let chosen = sdt(&xml, 1003);
    assert!(
        !chosen.contains("showingPlcHdr") && !chosen.contains("PlaceholderText"),
        "{chosen}"
    );
    assert!(!chosen.contains("lastValue"), "Word writes none: {chosen}");

    let c = control(&set(&mut e, line::LIST, 8, ControlValue::Item { index: 0 }));
    assert!(c.placeholder, "{c:?}");
    assert_eq!(text(&e, line::LIST), CONTROL_TEXTS[line::LIST]);
    let xml = saved(&mut e);
    let empty = sdt(&xml, 1003);
    assert!(
        empty.contains("<w:showingPlcHdr/>")
            && empty.contains("<w:rStyle w:val=\"PlaceholderText\"/>"),
        "{empty}"
    );
    assert_eq!(
        refusal(&set(&mut e, line::LIST, 8, ControlValue::Item { index: 9 })),
        Some(ErrorKind::InvalidArgument)
    );
}

/// A combo box takes both: typed text and an item.
#[test]
fn a_combo_box_takes_typing_and_items() {
    let mut e = open("");
    let c = control(&place(&mut e, line::COMBO, 9));
    assert!(
        matches!(
            c.kind,
            Kind::ComboBox {
                selected: Some(1),
                ..
            }
        ),
        "{c:?}"
    );
    let c = control(&type_text(&mut e, "x"));
    assert_eq!(text(&e, line::COMBO), "Size: Medxium");
    assert!(
        matches!(c.kind, Kind::ComboBox { selected: None, .. }),
        "{c:?}"
    );
    set(&mut e, line::COMBO, 8, ControlValue::Item { index: 2 });
    assert_eq!(text(&e, line::COMBO), "Size: Large");
}

/// A chosen day is written in the control's format, language and calendar;
/// a day typed by hand is no stored date any more.
#[test]
fn a_date_speaks_the_controls_format_and_calendar() {
    let mut e = open("");
    let day = |year, month, day| ControlValue::Date { year, month, day };
    let c = control(&set(&mut e, line::DATE, 6, day(2026, 12, 24)));
    assert_eq!(text(&e, line::DATE), "Due: Thursday, 24 December 2026");
    let Kind::Date {
        day: Some(d),
        hijri: false,
        ..
    } = &c.kind
    else {
        panic!("{c:?}");
    };
    assert_eq!((d.year, d.month, d.day), (2026, 12, 24));
    let xml = saved(&mut e);
    let due = sdt(&xml, 1005);
    assert!(
        due.contains("<w:date w:fullDate=\"2026-12-24T00:00:00Z\">")
            && !due.contains("showingPlcHdr"),
        "{due}"
    );

    let hijri = text(&e, line::HIJRI).find("15/07").expect("the date");
    let c = control(&set(&mut e, line::HIJRI, hijri + 1, day(2026, 12, 25)));
    assert!(text(&e, line::HIJRI).ends_with("16/07/1448"));
    assert!(
        c.rtl && matches!(c.kind, Kind::Date { hijri: true, .. }),
        "{c:?}"
    );

    place(&mut e, line::DATE, 13);
    type_text(&mut e, "x");
    assert_eq!(text(&e, line::DATE), "Due: Thursdayx, 24 December 2026");
    let xml = saved(&mut e);
    assert!(sdt(&xml, 1005).contains("<w:date><w:dateFormat"), "{xml}");
    assert_eq!(
        refusal(&set(&mut e, line::DATE, 6, day(2026, 2, 30))),
        Some(ErrorKind::InvalidArgument)
    );
}

/// The placeholder is one object: a click inside selects it, the first
/// character replaces it in the ordinary look, the last one deleted brings
/// it back (the glossary's text), Backspace leaves it, Delete takes the
/// control away.
#[test]
fn a_placeholder_goes_with_the_first_character_and_comes_back() {
    let mut e = open("");
    let source = saved(&mut e);
    let whole = (6, 26);
    assert!(control(&place(&mut e, line::NAME, 10)).placeholder);
    assert_eq!(selected(&e), whole);

    let c = control(&type_text(&mut e, "A"));
    assert_eq!(text(&e, line::NAME), "Name: A (required)");
    assert!(!c.placeholder);
    let style = e
        .undo
        .current()
        .paragraph_at_path(&to_engine_pos(bpos_top(line::NAME as u32, 0)).path)
        .unwrap()
        .style_at(6);
    assert_eq!(
        (style.char_style, style.color),
        (None, None),
        "its own look"
    );
    type_text(&mut e, "l");
    assert_eq!(text(&e, line::NAME), "Name: Al (required)");
    assert!(!sdt(&saved(&mut e), 1007).contains("showingPlcHdr"));

    delete(&mut e, false);
    let c = control(&delete(&mut e, false));
    assert_eq!(text(&e, line::NAME), CONTROL_TEXTS[line::NAME]);
    assert!(c.placeholder);
    assert_eq!(selected(&e), whole, "and selected");
    assert!(sdt(&saved(&mut e), 1007).contains("<w:showingPlcHdr/>"));
    while e.undo.can_undo() {
        apply(&mut e, Command::Undo);
    }
    assert_eq!(saved(&mut e), source);

    /* Backspace: out of the control, the character in front goes. */
    place(&mut e, line::NAME, 10);
    delete(&mut e, false);
    assert_eq!(text(&e, line::NAME), "Name:Enter your full name (required)");
    apply(&mut e, Command::Undo);
    /* Delete: the control goes with its placeholder. */
    place(&mut e, line::NAME, 10);
    delete(&mut e, true);
    assert_eq!(text(&e, line::NAME), "Name:  (required)");
    assert!(!saved(&mut e).contains("<w:id w:val=\"1007\"/>"));
}

/// `sdtLocked`: the content can be edited and emptied, the control stays.
/// `contentLocked`: neither typing nor formatting; the whole goes.
#[test]
fn locks_refuse_with_a_reason() {
    let mut e = open("");
    let source = saved(&mut e);
    let fixed = CONTROL_TEXTS[line::FIXED].len();
    /* The control and the text in front of it. */
    select(&mut e, line::FIXED, 0, fixed);
    assert_eq!(
        refusal(&delete(&mut e, true)),
        Some(ErrorKind::ControlLocked)
    );
    assert_eq!(text(&e, line::FIXED), CONTROL_TEXTS[line::FIXED]);
    /* Its content alone. */
    select(&mut e, line::FIXED, 7, fixed);
    let c = control(&delete(&mut e, true));
    assert!(c.placeholder && c.control_locked, "{c:?}");
    assert_eq!(
        refusal(&delete(&mut e, true)),
        Some(ErrorKind::ControlLocked)
    );
    assert!(saved(&mut e).contains("<w:id w:val=\"1008\"/>"));
    apply(&mut e, Command::Undo);

    let c = control(&place(&mut e, line::LOCKED, 9));
    assert!(c.content_locked);
    assert_eq!(
        refusal(&type_text(&mut e, "x")),
        Some(ErrorKind::ControlContentLocked)
    );
    assert_eq!(
        refusal(&delete(&mut e, false)),
        Some(ErrorKind::ControlContentLocked)
    );
    select(&mut e, line::LOCKED, 8, 12);
    for cmd in [
        Command::ChangeCase {
            to: bridge::LetterCaseChange::Upper,
        },
        Command::ClearFormatting {
            scope: bridge::ClearFormattingScope::All,
        },
    ] {
        assert_eq!(
            refusal(&apply(&mut e, cmd)),
            Some(ErrorKind::ControlContentLocked)
        );
    }
    assert_eq!(
        refusal(&apply(
            &mut e,
            Command::ToggleFormatting {
                attr: bridge::FormattingToggle::Bold,
                underline_style: None,
            }
        )),
        Some(ErrorKind::ControlContentLocked)
    );
    assert_eq!(saved(&mut e), source, "nothing was changed");
    select(&mut e, line::LOCKED, 0, CONTROL_TEXTS[line::LOCKED].len());
    delete(&mut e, true);
    assert_eq!(text(&e, line::LOCKED), "");
}

/// Text typed over the beginning of a control's content stays in it, in the
/// body, over a double-clicked word, and as one undo step.
#[test]
fn the_first_word_of_a_control_is_replaced_inside_it() {
    let mut e = open("");
    let source = saved(&mut e);
    let (at, word) = ("Quiet: ".len(), "no ".len());
    let depth = e.undo.depth();
    select(&mut e, line::QUIET, at, at + word);
    e.note_words();
    let c = control(&type_text(&mut e, "a"));
    assert_eq!(c.range.start.offset, at as u32);
    type_text(&mut e, "ny");
    assert_eq!(text(&e, line::QUIET), "Quiet: any frame at all.");
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(
        saved(&mut e),
        source.replacen("no frame at all", "any frame at all", 1)
    );
    /* The whole content, with what is behind it: the control stays. */
    let c = control(&select(&mut e, line::COMBO, 6, 12));
    assert_eq!(c.range.end.offset, 12);
    let c = control(&type_text(&mut e, "Small"));
    assert_eq!((c.range.start.offset, c.range.end.offset), (6, 11));
}

/// A temporary control goes with its first edit; the text stays, ordinary.
#[test]
fn a_temporary_control_goes_with_the_first_character() {
    let mut e = open("");
    assert!(control(&place(&mut e, line::ONCE, 9)).placeholder);
    let evt = type_text(&mut e, "x");
    assert!(outside(&evt), "{evt:?}");
    assert_eq!(text(&e, line::ONCE), "Once: x");
    let xml = saved(&mut e);
    assert!(!xml.contains("<w:id w:val=\"1010\"/>"), "{xml}");
    assert!(
        !sdt(&xml, 1009).contains("Once"),
        "and no other control moved"
    );
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, line::ONCE), CONTROL_TEXTS[line::ONCE]);
    assert!(saved(&mut e).contains("<w:id w:val=\"1010\"/>"));
}

/// What the shell draws: the colour, "hidden", the innermost of nested
/// controls, a frame per line from the text's start to the far margin
/// around whole paragraphs, one hugging the text inside a line.
#[test]
fn the_frame_follows_the_control() {
    let mut e = open("");
    let quiet = control(&place(&mut e, line::QUIET, 9));
    assert!(matches!(quiet.appearance, ControlAppearance::Hidden));
    let red = control(&place(&mut e, line::RED, 8));
    let c = red.color.expect("a colour");
    assert_eq!((c.r, c.g, c.b), (0xC0, 0, 0));
    assert_eq!(red.rects.len(), 1);
    let inner = CONTROL_TEXTS[line::NESTED].find("inner").unwrap();
    assert_eq!(
        control(&place(&mut e, line::NESTED, inner + 1)).title,
        "Inner"
    );
    assert_eq!(
        control(&place(&mut e, line::NESTED, inner - 2)).title,
        "Outer"
    );
    let notes = control(&place(&mut e, line::NOTES, 3));
    assert!(notes.block && notes.rects.len() == 2, "{notes:?}");
    let first = &notes.rects[0];
    assert!((first.x - 96.0).abs() < 1.5 || first.x > 70.0, "{notes:?}");
    assert!(
        first.w > red.rects[0].w * 2.0 && (first.w - notes.rects[1].w).abs() < 0.5,
        "to the margin, not to the text's end: {notes:?}"
    );
    assert!(outside(&place(&mut e, line::END, 2)));
}

/// The parts of a date in right-to-left text stand from right to left, in
/// runs of their own (issue #959): the frame is one all the same.
#[test]
fn the_frame_of_a_right_to_left_date_is_one() {
    let mut e = open("");
    let date = text(&e, line::HIJRI).find("15/07").expect("the date");
    let c = control(&place(&mut e, line::HIJRI, date + 4));
    let all = control(&select(
        &mut e,
        line::HIJRI,
        date,
        date + "15/07/1448".len(),
    ));
    assert_eq!((c.rects.len(), all.rects.len()), (1, 1), "{c:?}");
    let evt = select(&mut e, line::HIJRI, date, date + "15/07/1448".len());
    let Event::SelectionChanged { rects, .. } = evt else {
        panic!("{evt:?}")
    };
    let width: f32 = rects.iter().map(|r| r.w).sum();
    assert!(
        rects.len() > 1 && (width - c.rects[0].w).abs() < 0.1,
        "{rects:?}"
    );
}

/// A click on the box is reported as one (the shell then ticks it) and
/// selects it; a click beside it is not.
#[test]
fn a_click_on_the_box_is_reported() {
    let mut e = open("");
    let c = control(&select(&mut e, line::CHECK, 7, 10));
    assert!(!c.clicked, "no click");
    let r = c.rects[0];
    let click = |e: &mut Engine, x: f32, y: f32| {
        apply(
            e,
            Command::PlaceCaretAtPoint {
                page: 0,
                at: BridgePoint { x, y },
            },
        )
    };
    place(&mut e, line::END, 0);
    let c = control(&click(&mut e, r.x + r.w / 2.0, r.y + r.h / 2.0));
    assert!(
        c.clicked && matches!(c.kind, Kind::CheckBox { checked: false }),
        "{c:?}"
    );
    assert_eq!(selected(&e), (7, 10));
    let evt = click(&mut e, r.x + r.w + 12.0, r.y + r.h / 2.0);
    assert!(outside(&evt), "{evt:?}");
}

/// Filling in a form: the controls work, the text around them does not.
#[test]
fn a_protected_form_is_filled_in() {
    let mut e = open(FORMS);
    set(
        &mut e,
        line::CHECK,
        8,
        ControlValue::Check {
            checked: Some(true),
        },
    );
    assert_eq!(text(&e, line::CHECK), "Agree: \u{2612} yes");
    select(&mut e, line::CHECK, 7, 10);
    type_text(&mut e, " ");
    assert_eq!(text(&e, line::CHECK), "Agree: \u{2610} yes", "Space too");
    set(&mut e, line::LIST, 9, ControlValue::Item { index: 1 });
    assert_eq!(text(&e, line::LIST), "Region: North");
    place(&mut e, line::NAME, 10);
    type_text(&mut e, "Ann");
    assert_eq!(text(&e, line::NAME), "Name: Ann (required)");
    for _ in 0..3 {
        delete(&mut e, false);
    }
    assert_eq!(text(&e, line::NAME), CONTROL_TEXTS[line::NAME]);
    let before = text(&e, line::NAME);
    delete(&mut e, true);
    delete(&mut e, false);
    assert_eq!(text(&e, line::NAME), before, "the control stays");
    place(&mut e, line::END, 3);
    assert_eq!(refusal(&type_text(&mut e, "x")), Some(ErrorKind::Protected));
    select(&mut e, line::CHECK, 7, 10);
    delete(&mut e, true);
    assert_eq!(
        text(&e, line::CHECK),
        "Agree: \u{2610} yes",
        "the box stays"
    );
}

/// Nothing there takes the value: a typed refusal, nothing changed.
#[test]
fn a_value_without_a_control_is_refused() {
    let mut e = open("");
    let depth = e.undo.depth();
    for (i, at, value) in [
        (line::END, 2, ControlValue::Check { checked: None }),
        (line::CHECK, 8, ControlValue::Item { index: 0 }),
        (line::NAME, 8, ControlValue::Check { checked: None }),
    ] {
        assert_eq!(
            refusal(&set(&mut e, i, at, value)),
            Some(ErrorKind::NoSuchTarget)
        );
    }
    assert_eq!(e.undo.depth(), depth);
}

/// The journal's replay rebuilds the same document: ticked, chosen, typed.
#[test]
fn the_values_replay_from_the_journal() {
    let mut e = open("");
    let snapshot = e.snapshot_bytes().expect("snapshot");
    let tail = vec![
        Command::SetControlValue {
            at: Some(bpos_top(line::CHECK as u32, 8)),
            value: ControlValue::Check { checked: None },
        },
        Command::SetControlValue {
            at: Some(bpos_top(line::LIST as u32, 9)),
            value: ControlValue::Item { index: 2 },
        },
    ];
    for cmd in tail.clone() {
        apply(&mut e, cmd);
    }
    let want = saved(&mut e);
    let mut back = assemble_engine(None, None);
    let evt = apply(
        &mut back,
        Command::Recover {
            snapshot,
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(saved(&mut back), want);
}

/// Issue #1490 — the end of a click.
#[path = "box_tick_tests.rs"]
mod box_tick;

/// Issues #275 / #448 — the old form fields.
#[path = "form_field_tests.rs"]
mod form_fields;

/// Issue #274 — a field's code changed in the editor.
#[path = "field_code_tests.rs"]
mod field_code;

/// Issue #273 — Enter inside a control.
#[path = "control_split_tests.rs"]
mod split;

/// Issue #1088 — copied, cut and pasted.
#[path = "control_copy_tests.rs"]
mod copied;

/// Issue #1014 — their formatting in the file and their text in a PDF.
#[path = "form_field_look_tests.rs"]
mod form_field_look;

/// Issue #1083 — those of a Word 97-2003 `.doc`.
#[path = "doc_form_tests.rs"]
mod old_doc_forms;

fn query(text: &str) -> bridge::FindQuery {
    bridge::FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

fn found(e: &mut Engine, what: &str) -> u32 {
    let cmd = Command::Find {
        query: query(what),
        first_row: 0,
        rows: 0,
    };
    match apply(e, cmd) {
        Event::FindResults { count, .. } => count,
        other => panic!("{other:?}"),
    }
}

/// `(replaced, skipped)`.
fn replace_all(e: &mut Engine, what: &str, by: &str) -> (u32, u32) {
    let cmd = Command::ReplaceAllMatches {
        query: query(what),
        replacement: by.into(),
    };
    match apply(e, cmd) {
        Event::SelectionChanged {
            replaced: Some(r), ..
        } => (r.replaced, r.skipped),
        other => panic!("{other:?}"),
    }
}

/// A match lies in a control or outside it, and a prompt is no text.
#[test]
fn a_search_stops_at_a_control() {
    let mut e = open("");
    for (what, count) in [
        ("Read: ", 1),
        ("Cannot be", 2),
        ("Read: Cannot", 0),
        ("Medium", 1),
        (" (required)", 1),
        (" yes", 1),
        ("inner", 1),
        ("outer inner", 0),
        ("inner outer", 0),
        ("Choose an item", 0),
        ("Enter your full name", 0),
    ] {
        assert_eq!(found(&mut e, what), count, "{what:?}");
    }
    /* The mark of a letter in front of a control belongs to the letter. */
    let quiet = "Quiet: ".len();
    place(&mut e, line::QUIET, quiet - 1);
    type_text(&mut e, "e");
    assert_eq!(found(&mut e, "e no frame"), 0);
    assert_eq!(found(&mut e, "no frame"), 1);
}

/// Replace All leaves locked and chosen content alone and says how many;
/// Replace says why.
#[test]
fn a_replacement_respects_the_control() {
    let mut e = open("");
    assert_eq!(replace_all(&mut e, "Cannot be", "May be"), (1, 1));
    assert_eq!(text(&e, line::FIXED), "Fixed: May be deleted.");
    assert_eq!(text(&e, line::LOCKED), CONTROL_TEXTS[line::LOCKED]);
    set(&mut e, line::LIST, 9, ControlValue::Item { index: 1 });
    assert_eq!(replace_all(&mut e, "North", "West"), (0, 1));
    assert_eq!(replace_all(&mut e, "Medium", "Huge"), (1, 0));

    let replace = |e: &mut Engine, what: &str, by: &str| {
        let cmd = Command::ReplaceMatch {
            query: query(what),
            replacement: by.into(),
        };
        apply(e, cmd)
    };
    select(&mut e, line::LOCKED, 6, 12);
    assert_eq!(
        refusal(&replace(&mut e, "Cannot", "May")),
        Some(ErrorKind::ControlContentLocked)
    );
    select(&mut e, line::LIST, 8, 13);
    assert_eq!(
        refusal(&replace(&mut e, "North", "West")),
        Some(ErrorKind::ControlNotTypable)
    );
    /* All of a control replaced by nothing: its prompt, selected. */
    let depth = e.undo.depth();
    select(&mut e, line::FIXED, 7, 22);
    let c = control(&replace(&mut e, "May be deleted.", ""));
    assert!(c.placeholder, "{c:?}");
    assert_eq!(selected(&e), (c.range.start.offset, c.range.end.offset));
    assert_eq!(e.undo.depth(), depth + 1);
}

fn link(e: &mut Engine, text: Option<&str>) -> Event {
    apply(
        e,
        Command::SetLink {
            target: Some(bridge::LinkAddress::Url {
                url: "https://example.com/".into(),
            }),
            text: text.map(str::to_owned),
        },
    )
}

/// A link command asks about the text it changes, not about the caret alone.
#[test]
fn a_link_in_a_control_respects_the_lock() {
    let mut e = open("");
    let len = CONTROL_TEXTS[line::LOCKED].len();
    select(&mut e, line::LOCKED, 6, len);
    assert_eq!(
        refusal(&link(&mut e, None)),
        Some(ErrorKind::ControlContentLocked)
    );
    /* A link that fills a control which is locked afterwards: the caret in
    front of the control touches it. */
    select(&mut e, line::QUIET, 7, CONTROL_TEXTS[line::QUIET].len());
    assert_eq!(refusal(&link(&mut e, None)), None);
    let doc = e.undo.current().clone();
    let at = to_engine_pos(bpos_top(line::QUIET as u32, 9));
    let c = doc
        .content_controls_at(&at, &at)
        .pop()
        .expect("the control");
    let locked = doc
        .with_control_bytes(&c, |xml| {
            let xml = String::from_utf8(xml.to_vec()).expect("utf-8");
            let to = "<w:lock w:val=\"contentLocked\"/><w15:appearance";
            Some(xml.replacen("<w15:appearance", to, 1).into_bytes())
        })
        .expect("locked");
    e.undo.push(locked);
    let source = saved(&mut e);
    place(&mut e, line::QUIET, 7);
    for evt in [
        apply(&mut e, Command::RemoveLink),
        link(&mut e, Some("other")),
    ] {
        assert_eq!(refusal(&evt), Some(ErrorKind::ControlContentLocked));
    }
    assert_eq!(saved(&mut e), source);
    /* No link there and nothing selected: nothing to remove. */
    place(&mut e, line::LOCKED, 9);
    assert_eq!(refusal(&apply(&mut e, Command::RemoveLink)), None);
}

/// A link takes the place of a selected prompt.
#[test]
fn a_link_replaces_the_prompt_of_a_control() {
    let mut e = open("");
    place(&mut e, line::NAME, 9);
    match apply(&mut e, Command::GetLinkContext) {
        Event::LinkContext {
            link: None, text, ..
        } => assert_eq!(text.as_deref(), Some("")),
        other => panic!("{other:?}"),
    }
    let depth = e.undo.depth();
    let c = control(&link(&mut e, Some("Site")));
    assert!(!c.placeholder, "{c:?}");
    assert_eq!(text(&e, line::NAME), "Name: Site (required)");
    assert_eq!(e.undo.depth(), depth + 1);
    let xml = saved(&mut e);
    let name = sdt(&xml, 1007);
    assert!(!name.contains("showingPlcHdr"), "{name}");
    assert!(
        name.contains("<w:hyperlink") && name.contains(">Site<"),
        "{name}"
    );
    assert!(!name.contains("PlaceholderText"), "{name}");
    place(&mut e, line::LIST, 9);
    assert_eq!(
        refusal(&link(&mut e, None)),
        Some(ErrorKind::ControlNotTypable)
    );
}

/// A horizontal line is content; the page's look is not the control's.
#[test]
fn a_locked_control_refuses_a_line_and_not_the_page_colour() {
    let mut e = open("");
    place(&mut e, line::LOCKED, 9);
    assert_eq!(
        refusal(&apply(&mut e, Command::InsertHorizontalLine)),
        Some(ErrorKind::ControlContentLocked)
    );
    let landscape = Command::SetPageOrientation {
        at: Some(bpos_top(line::LOCKED as u32, 0)),
        orientation: bridge::PageOrientation::Landscape,
    };
    assert_eq!(refusal(&apply(&mut e, landscape)), None);
}

/// The control around the two paragraphs from `line::NOTES` on, with the lock
/// `val`.
fn lock_notes(e: &mut Engine, val: &str) {
    let doc = e.undo.current().clone();
    let at = to_engine_pos(bpos_top(line::NOTES as u32, 3));
    let c = doc.content_controls_at(&at, &at).pop().expect("a control");
    let lock = format!("<w:lock w:val=\"{val}\"/></w:sdtPr>");
    let locked = doc.with_control_bytes(&c, |xml| {
        let xml = String::from_utf8(xml.to_vec()).expect("utf-8");
        Some(xml.replacen("</w:sdtPr>", &lock, 1).into_bytes())
    });
    e.undo.push(locked.expect("locked"));
}

/// What the control `id` holds in the file, its paragraphs one per line.
fn saved_control(e: &mut Engine, id: &str) -> Option<String> {
    let xml = saved(e);
    let from = xml.find(&format!("<w:id w:val=\"{id}\"/>"))?;
    let start = from + xml[from..].find("<w:sdtContent>")?;
    let content = &xml[start..start + xml[start..].find("</w:sdtContent></w:sdt>")?];
    /* An empty paragraph is one tag. */
    let paragraphs = content.replace("<w:p/>", "</w:p>");
    let paragraphs = paragraphs.split("</w:p>").map(|p| {
        let runs = p.split("<w:t").skip(1);
        let text = runs.filter_map(|r| r.split_once('>')?.1.split('<').next());
        text.collect::<String>()
    });
    Some(paragraphs.collect::<Vec<_>>().join("\n"))
}

/// The keys at the edges of a control around whole paragraphs: what lies on
/// one side never joins the other one, and the control ends where it did.
#[test]
fn deleting_at_the_edge_of_a_block_control_keeps_the_control() {
    use ErrorKind::ControlContentLocked as Fixed;
    use ErrorKind::ControlLocked as Kept;
    let (red, one, two) = (
        CONTROL_TEXTS[line::RED],
        CONTROL_TEXTS[line::NOTES],
        CONTROL_TEXTS[line::NOTES + 1],
    );
    let (r, n) = (line::RED, line::NOTES);
    let both = format!("{one}\n{two}\n");
    let rest = CONTROL_TEXTS.len() - (n + 2);
    for lock in ["", "sdtLocked", "contentLocked"] {
        /* What the key takes, whether it is Delete; the refusal (or none)
        and what the control holds after it. */
        let fixed = |why| (lock == "contentLocked").then_some(why);
        for (from, to, forward, refused, left) in [
            ((n, 0), (n, 0), false, None, both.clone()),
            ((r, red.len()), (r, red.len()), true, None, both.clone()),
            ((n + 2, 0), (n + 2, 0), false, None, both.clone()),
            (
                (n + 1, two.len()),
                (n + 1, two.len()),
                true,
                None,
                both.clone(),
            ),
            ((r, 0), (n, 0), true, None, both.clone()),
            (
                (n + 1, 0),
                (n + 2, 0),
                true,
                fixed(Fixed),
                format!("{one}\n"),
            ),
            (
                (n, 0),
                (n, one.len()),
                true,
                fixed(Fixed),
                format!("\n{two}\n"),
            ),
            (
                (r, 1),
                (n, 2),
                false,
                fixed(Fixed),
                format!("{}\n{two}\n", &one[2..]),
            ),
        ] {
            let mut e = open("");
            if !lock.is_empty() {
                lock_notes(&mut e, lock);
            }
            let untouched = saved(&mut e);
            let [start, end] = [from, to].map(|(i, at)| bpos_top(i as u32, at as u32));
            let range = BridgeLogicalRange {
                start,
                end: end.clone(),
            };
            apply(&mut e, Command::SetSelection { range, caret: end });
            let evt = delete(&mut e, forward);
            let case = format!("{lock:?} {from:?}..{to:?} forward: {forward}");
            assert_eq!(refusal(&evt), refused, "{case}");
            let left = if refused.is_some() { &both } else { &left };
            assert_eq!(saved_control(&mut e, "1013").as_ref(), Some(left), "{case}");
            /* What follows is where it was, outside. */
            let count = e.undo.current().blocks.len();
            assert_eq!(text(&e, count - rest), CONTROL_TEXTS[n + 2], "{case}");
            if from == to || refused.is_some() {
                assert_eq!(saved(&mut e), untouched, "{case}");
            } else {
                apply(&mut e, Command::Undo);
                assert_eq!(saved(&mut e), untouched, "{case}: undone");
            }
        }
        /* All of it and more: it goes, unless it is locked. */
        let mut e = open("");
        if !lock.is_empty() {
            lock_notes(&mut e, lock);
        }
        let (start, end) = (bpos_top(n as u32, 0), bpos_top(n as u32 + 2, 0));
        let range = BridgeLogicalRange {
            start,
            end: end.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret: end });
        let evt = delete(&mut e, true);
        let kept = lock == "sdtLocked";
        assert_eq!(refusal(&evt), kept.then_some(Kept), "{lock:?}");
        assert_eq!(saved_control(&mut e, "1013").is_some(), kept, "{lock:?}");
    }
}

/// Text typed over a paragraph beside a control stays beside it.
#[test]
fn typing_over_the_edge_of_a_block_control_stays_on_its_side() {
    let (red, one, two) = (
        CONTROL_TEXTS[line::RED],
        CONTROL_TEXTS[line::NOTES],
        CONTROL_TEXTS[line::NOTES + 1],
    );
    let mut e = open("");
    let range = BridgeLogicalRange {
        start: bpos_top(line::RED as u32, 0),
        end: bpos_top(line::NOTES as u32, 0),
    };
    let caret = range.end.clone();
    apply(&mut e, Command::SetSelection { range, caret });
    type_text(&mut e, "x");
    assert_eq!(text(&e, line::RED), "x");
    let both = format!("{one}\n{two}\n");
    assert_eq!(saved_control(&mut e, "1013"), Some(both.clone()));
    /* In review mode the old text goes when the deletion is accepted. */
    let mut e = open("");
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let range = BridgeLogicalRange {
        start: bpos_top(line::RED as u32, 0),
        end: bpos_top(line::NOTES as u32, 0),
    };
    let caret = range.end.clone();
    apply(&mut e, Command::SetSelection { range, caret });
    delete(&mut e, true);
    assert_eq!(text(&e, line::RED), red);
    let accepted = e.undo.current().resolve_all_revisions(true);
    e.undo.push(accepted);
    assert_eq!(saved_control(&mut e, "1013"), Some(both));
}

fn bookmark(e: &mut Engine, i: usize, name: &str) {
    select(e, i, 0, 3);
    let evt = apply(e, Command::AddBookmark { name: name.into() });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

fn reference(name: &str) -> Command {
    Command::InsertReference {
        bookmark: Some(name.into()),
        at: None,
        content: bridge::ReferenceContent::Text,
        link: true,
    }
}

fn caption(picture: Option<BridgeLogicalPos>) -> Command {
    Command::InsertCaption {
        label: "Figure".into(),
        text: String::new(),
        number: bridge::CaptionNumber::Arabic,
        above: false,
        without_label: false,
        picture,
        chapter: None,
    }
}

fn drop_cap(i: usize, at: usize) -> Command {
    Command::SetDropCap {
        at: Some(bpos_top(i as u32, at as u32)),
        drop_cap: bridge::BridgeDropCap {
            kind: bridge::DropCapKind::Dropped,
            lines: 3,
            distance_pt: 0.0,
            font_family: None,
        },
        measured: None,
    }
}

fn picture(i: usize, at: usize) -> Command {
    Command::InsertImage {
        at: Some(bpos_top(i as u32, at as u32)),
        image: BridgeImageBlob {
            mime: "image/png".into(),
            bytes: vec![0x89, b'P', b'N', b'G'],
            width: 4,
            height: 4,
        },
        fit: bridge::ImageFit::Original,
        more: Vec::new(),
        pasted: false,
    }
}

/// Issues #865 / #866 — captions, references, tables of contents, drop caps
/// and character styles change locked content as typing does.
#[test]
fn locked_content_refuses_everything_that_is_put_in() {
    let mut e = open("");
    bookmark(&mut e, line::END, "Place");
    lock_notes(&mut e, "contentLocked");
    let source = saved(&mut e);
    let n = line::NOTES;
    for (what, cmd) in [
        ("caption", caption(None)),
        ("reference", reference("Place")),
        ("drop cap", drop_cap(n, 4)),
        ("picture", picture(n, 4)),
        (
            "table of figures",
            Command::InsertTableOfFigures {
                label: "Figure".into(),
                with_number: true,
            },
        ),
        (
            "contents",
            Command::InsertToc {
                at: Some(bpos_top(n as u32, 4)),
                switches: Default::default(),
            },
        ),
    ] {
        place(&mut e, n, 4);
        let evt = apply(&mut e, cmd);
        assert_eq!(
            refusal(&evt),
            Some(ErrorKind::ControlContentLocked),
            "{what}"
        );
    }
    select(&mut e, n, 0, 5);
    let style = Command::ApplyCharacterStyle {
        range: None,
        style_id: Some("Strong".into()),
    };
    assert_eq!(
        refusal(&apply(&mut e, style)),
        Some(ErrorKind::ControlContentLocked)
    );
    assert_eq!(saved(&mut e), source, "nothing was changed");
    /* Beside the control all of it goes. */
    place(&mut e, line::RED, 0);
    for cmd in [
        caption(None),
        reference("Place"),
        picture(line::RED, 0),
        drop_cap(line::END + 1, 4),
    ] {
        let evt = apply(&mut e, cmd);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    }
}

/// What takes the place of the selection cannot take a locked control away
/// with it.
#[test]
fn a_selection_with_a_locked_control_is_not_replaced() {
    let len = CONTROL_TEXTS[line::FIXED].len();
    let mut e = open("");
    bookmark(&mut e, line::END, "Place");
    let source = saved(&mut e);
    for (what, cmd) in [
        ("line", Command::InsertHorizontalLine),
        ("reference", reference("Place")),
        ("picture", picture(line::FIXED, len)),
        ("column break", Command::InsertColumnBreak),
        ("text wrapping break", Command::InsertTextWrappingBreak),
        (
            "page break",
            Command::InsertPageBreak {
                at: Some(bpos_top(line::FIXED as u32, len as u32)),
            },
        ),
    ] {
        select(&mut e, line::FIXED, 0, len);
        let evt = apply(&mut e, cmd);
        assert_eq!(refusal(&evt), Some(ErrorKind::ControlLocked), "{what}");
    }
    assert_eq!(saved(&mut e), source, "nothing was changed");
}

/// A temporary control goes with the first thing put into it, text or not.
#[test]
fn a_temporary_control_goes_with_whatever_is_put_in() {
    for (what, cmd) in [
        ("reference", reference("Place")),
        ("line", Command::InsertHorizontalLine),
        (
            "picture",
            picture(line::ONCE, CONTROL_TEXTS[line::ONCE].len()),
        ),
    ] {
        let mut e = open("");
        bookmark(&mut e, line::END, "Place");
        let c = control(&place(&mut e, line::ONCE, 9));
        assert!(c.placeholder, "{c:?}");
        let evt = apply(&mut e, cmd);
        assert!(outside(&evt), "{what}: {evt:?}");
        let xml = saved(&mut e);
        assert!(!xml.contains("<w:id w:val=\"1010\"/>"), "{what}");
        assert!(!text(&e, line::ONCE).contains("Type here"), "{what}");
    }
}

/// A reference put in over the prompt of a control is its text, without the
/// prompt's look.
#[test]
fn a_reference_replaces_the_prompt_of_a_control() {
    let mut e = open("");
    bookmark(&mut e, line::END, "Place");
    let c = control(&place(&mut e, line::NAME, 9));
    assert!(c.placeholder);
    let depth = e.undo.depth();
    let c = control(&apply(&mut e, reference("Place")));
    assert!(!c.placeholder, "{c:?}");
    assert_eq!(text(&e, line::NAME), "Name: The (required)");
    assert_eq!(e.undo.depth(), depth + 1);
    let xml = saved(&mut e);
    let name = sdt(&xml, 1007);
    assert!(
        name.contains("REF Place") && name.contains(">The<"),
        "{name}"
    );
    assert!(
        !name.contains("showingPlcHdr") && !name.contains("PlaceholderText"),
        "{name}"
    );
}

/// A control inside a line is in one paragraph: no drop cap takes the first
/// letter out of it.
#[test]
fn a_drop_cap_does_not_cut_a_control_apart() {
    let control = "<w:sdt><w:sdtPr><w:id w:val=\"5\"/></w:sdtPr><w:sdtContent>\
                   <w:r><w:t>Once</w:t></w:r></w:sdtContent></w:sdt>";
    let run = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let body = format!(
        "<w:p>{control}{}</w:p><w:p>{}{control}</w:p>",
        run(" upon a time."),
        run("It was "),
    );
    let mut e = open_docx(format_docx::test_fixtures::docx_with_body(&body));
    let source = saved(&mut e);
    let shown = |evt: &Event| match evt {
        Event::SelectionChanged { drop_cap, .. } => drop_cap.is_some(),
        other => panic!("{other:?}"),
    };
    assert!(!shown(&place(&mut e, 0, 6)), "the menu says so");
    let evt = apply(&mut e, drop_cap(0, 6));
    assert_eq!(refusal(&evt), Some(ErrorKind::InvalidArgument));
    assert_eq!(saved(&mut e), source);
    assert!(shown(&place(&mut e, 1, 2)));
    apply(&mut e, drop_cap(1, 2));
    assert_eq!(
        (text(&e, 1), text(&e, 2)),
        ("I".into(), "t was Once".into())
    );
    assert!(sdt(&saved(&mut e), 5).contains(">Once<"));
}

/// Word keeps a table of contents in a control of its own. Built again, it is
/// still in there, whatever the number of its lines and wherever its field
/// ends.
#[test]
fn a_table_of_contents_is_built_again_inside_its_control() {
    let run = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let heading = |t: &str| {
        format!(
            "<w:p><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr>{}</w:p>",
            run(t)
        )
    };
    let fld = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let begin = format!(
        "{}<w:r><w:instrText xml:space=\"preserve\"> TOC \\u </w:instrText></w:r>{}",
        fld("begin"),
        fld("separate"),
    );
    let end = fld("end");
    for (what, lines) in [
        (
            "a line of its own holds the end",
            format!("<w:p>{begin}{}</w:p><w:p>{end}</w:p>", run("old")),
        ),
        (
            "the last entry holds the end",
            format!(
                "<w:p>{begin}{}</w:p><w:p>{}{end}</w:p>",
                run("old"),
                run("older")
            ),
        ),
        ("one line", format!("<w:p>{begin}{}{end}</w:p>", run("old"))),
    ] {
        let body = format!(
            "<w:p>{}</w:p><w:sdt><w:sdtPr><w:id w:val=\"9\"/><w:docPartObj>\
             <w:docPartGallery w:val=\"Table of Contents\"/><w:docPartUnique/></w:docPartObj>\
             </w:sdtPr><w:sdtContent><w:p>{}</w:p>{lines}</w:sdtContent></w:sdt>{}{}{}",
            run("Title"),
            run("Contents"),
            heading("One"),
            heading("Two"),
            heading("Three"),
        );
        let mut e = open_docx(format_docx::test_fixtures::docx_with_body(&body));
        let evt = apply(&mut e, Command::UpdateFields);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        let held = saved_control(&mut e, "9").expect(what);
        let entries: Vec<&str> = held.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(entries, ["Contents", "One1", "Two1", "Three1"], "{what}");
        /* Fewer lines than before. */
        let last = e.undo.current().blocks.len() - 1;
        select(&mut e, last, 0, "Three".len());
        delete(&mut e, true);
        apply(&mut e, Command::UpdateFields);
        let held = saved_control(&mut e, "9").expect(what);
        let entries: Vec<&str> = held.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(entries, ["Contents", "One1", "Two1"], "{what}");
    }
}

/// A table of contents put in inside a control is in it, one put in beside
/// it is not.
#[test]
fn a_new_table_of_contents_goes_where_the_caret_is() {
    let mut e = open("");
    let both = [CONTROL_TEXTS[line::NOTES], CONTROL_TEXTS[line::NOTES + 1]];
    for (i, at, inside) in [
        (line::NOTES, 5, true),
        (line::NOTES + 1, 0, true),
        (line::RED, 0, false),
        (line::NOTES + 2, 0, false),
    ] {
        place(&mut e, i, at);
        let toc = Command::InsertToc {
            at: Some(bpos_top(i as u32, at as u32)),
            switches: Default::default(),
        };
        let evt = apply(&mut e, toc);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        let held = saved_control(&mut e, "1013").expect("the control");
        let case = format!("at {i}, {at}: {held}");
        assert_eq!(held.contains("No table of contents"), inside, "{case}");
        let rest: String = held.lines().filter(|l| !l.contains("No table")).collect();
        assert_eq!(rest, both.concat(), "{case}");
        apply(&mut e, Command::Undo);
    }
}

/// Text composed over a prompt looks like the text it becomes, not like the
/// prompt.
#[test]
fn a_composition_over_a_prompt_looks_like_its_commit() {
    use composition_style_tests::commits_unchanged;
    let mut e = open("");
    place(&mut e, line::NAME, 9);
    commits_unchanged(&mut e, "Sara", "a control in a line");
    assert_eq!(text(&e, line::NAME), "Name: Sara (required)");
    /* The control around a paragraph. */
    let around = "<w:sdt><w:sdtPr><w:rPr><w:b/><w:color w:val=\"C00000\"/></w:rPr>\
                   <w:id w:val=\"5\"/><w:showingPlcHdr/></w:sdtPr><w:sdtContent>\
                   <w:p><w:r><w:rPr><w:color w:val=\"808080\"/></w:rPr>\
                   <w:t>Your name</w:t></w:r></w:p></w:sdtContent></w:sdt><w:p/>";
    let mut e = open_docx(format_docx::test_fixtures::docx_with_body(around));
    let c = control(&place(&mut e, 0, 3));
    assert!(c.placeholder && c.block, "{c:?}");
    commits_unchanged(&mut e, "Sara", "a control around a paragraph");
    let look = e.undo.current().nth_paragraph(0).expect("it").style_at(0);
    assert_eq!(
        (look.bold, look.color),
        (Some(true), Some([192, 0, 0, 255]))
    );
}

/// Issue #47 — a view that hides a deletion in front of the control: the
/// frame, the click and the choice are those of the document's control.
#[test]
fn a_review_view_names_the_control_where_the_document_has_it() {
    let mut e = open("");
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let gone = apply(
        &mut e,
        Command::DeleteRange {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(1, 0),
            },
        },
    );
    assert!(matches!(gone, Event::SelectionChanged { .. }), "{gone:?}");
    apply(&mut e, Command::ToggleTrackChanges { enabled: false });

    let all = control(&place(&mut e, line::LIST, 9));
    let view = bridge::MarkupView::NoMarkup;
    let hidden = control(&apply(&mut e, Command::SetMarkupView { view }));
    assert_eq!(hidden.range, all.range);
    assert!(
        hidden.rects[0].y < all.rects[0].y,
        "the page has one line less above it: {:?} {:?}",
        hidden.rects,
        all.rects
    );
    let before = text(&e, line::LIST);
    let chosen = apply(
        &mut e,
        Command::SetControlValue {
            at: Some(hidden.range.start.clone()),
            value: ControlValue::Item { index: 1 },
        },
    );
    assert_eq!(control(&chosen).range.start, hidden.range.start);
    assert_ne!(text(&e, line::LIST), before);
}
