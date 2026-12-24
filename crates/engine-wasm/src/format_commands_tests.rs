//! Issues #847 / #848 — the everyday formatting commands through the real
//! dispatcher: the live selection, a bare caret, a cell rectangle, a header
//! story, undo depth, review mode, and a journal replay without layout.

use super::*;
use bridge::{ClearFormattingScope as Clear, LetterCaseChange as Case, SelectionFormat as F};
use bridge::{FormattingToggle, HeaderFooterArea};

fn block_on<X: std::future::Future>(fut: X) -> X::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// A replaying engine has no layout: it answers `NotReady` for the reply's
/// geometry, after the command took effect.
fn apply(e: &mut Engine, cmd: Command) -> Event {
    let replaying = e.layout_cfg.is_none();
    let evt = block_on(e.apply(cmd));
    let fine = match &evt {
        Event::Error { kind, .. } => replaying && *kind == Some(bridge::ErrorKind::NotReady),
        _ => true,
    };
    assert!(fine, "{evt:?}");
    evt
}

fn engine_with(texts: &[&str]) -> Engine {
    let mut e = assemble_engine(None, None);
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("liberation".to_string(), bytes).expect("parse test font");
    e.fonts.insert("liberation".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig::shell_default());
    let texts = texts.iter().map(|t| (*t).to_string());
    e.undo = UndoStack::new(DocumentTree::from_paragraphs(texts), 100);
    e
}

fn select(e: &mut Engine, start: (u32, u32), end: (u32, u32)) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(start.0, start.1),
                end: bpos_top(end.0, end.1),
            },
            caret: bpos_top(end.0, end.1),
        },
    );
}

fn caret(e: &mut Engine, para: u32, offset: u32) {
    select(e, (para, offset), (para, offset));
}

fn type_text(e: &mut Engine, text: &str) {
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn toggle(e: &mut Engine, attr: FormattingToggle) {
    apply(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style: None,
        },
    );
}

fn format(e: &mut Engine, op: F) {
    apply(e, Command::FormatSelection { op });
}

fn clear(e: &mut Engine, scope: Clear) {
    apply(e, Command::ClearFormatting { scope });
}

fn case(e: &mut Engine, to: Case) {
    apply(e, Command::ChangeCase { to });
}

fn para(e: &Engine, idx: u32) -> engine::Paragraph {
    e.undo.current().nth_paragraph(idx).expect("para").clone()
}

fn bold(e: &Engine, idx: u32, offset: u32) -> bool {
    para(e, idx).style_at(offset).bold == Some(true)
}

fn size_at_caret(e: &mut Engine) -> f32 {
    let Event::SelectionChanged { attrs_at_caret, .. } = e.selection_changed() else {
        panic!("expected SelectionChanged");
    };
    attrs_at_caret.font_size
}

fn depth(e: &Engine) -> u32 {
    e.undo.depth()
}

/// Every command is one undo step, and none when nothing changes.
#[test]
fn each_command_is_one_step_and_a_repeat_is_none() {
    let mut e = engine_with(&["first words here", "second"]);
    select(&mut e, (0, 0), (0, 5));
    toggle(&mut e, FormattingToggle::Bold);
    apply(&mut e, Command::CopyFormatting);
    let steps: Vec<Command> = [F::SpacingDouble, F::SpacingOneAndHalf, F::SpacingSingle]
        .into_iter()
        .map(|op| Command::FormatSelection { op })
        .chain([
            Command::ChangeCase { to: Case::Upper },
            Command::ClearFormatting { scope: Clear::All },
            Command::PasteFormatting,
            Command::ClearFormatting {
                scope: Clear::Character,
            },
        ])
        .collect();
    for cmd in steps {
        let before = depth(&e);
        let seq = e.document_mutation_seq();
        apply(&mut e, cmd.clone());
        assert_eq!(depth(&e), before + 1, "{cmd:?} is one step");
        assert_ne!(
            e.document_mutation_seq(),
            seq,
            "{cmd:?} changed the document"
        );
        let seq = e.document_mutation_seq();
        apply(&mut e, cmd.clone());
        assert_eq!(depth(&e), before + 1, "{cmd:?} again changes nothing");
        assert_eq!(e.document_mutation_seq(), seq, "{cmd:?} again is no edit");
    }
}

/// The alignment keys toggle (Word for the web), over a range and at a bare
/// caret, one step a press. The toolbar's command does not.
#[test]
fn an_alignment_key_pressed_again_takes_it_back() {
    use engine::Alignment::{Center, End, Justify, Start};
    let mut e = engine_with(&["first", "second"]);
    let shown = |e: &Engine| [0, 1].map(|p| para(e, p).props.alignment);
    select(&mut e, (0, 0), (1, 6));
    for (op, align) in [
        (F::AlignCenter, Center),
        (F::AlignCenter, Start),
        (F::AlignRight, End),
        (F::AlignRight, Start),
        (F::AlignJustify, Justify),
        (F::AlignJustify, Start),
        (F::AlignLeft, Justify),
        (F::AlignLeft, Start),
    ] {
        let before = depth(&e);
        format(&mut e, op);
        assert_eq!(depth(&e), before + 1, "{op:?} is one step");
        assert_eq!(shown(&e), [Some(align); 2], "{op:?}");
    }
    caret(&mut e, 0, 2);
    format(&mut e, F::AlignCenter);
    assert_eq!(shown(&e), [Some(Center), Some(Start)]);
    /* One of the two is not centred yet: the key centres both. */
    select(&mut e, (0, 0), (1, 6));
    format(&mut e, F::AlignCenter);
    assert_eq!(shown(&e), [Some(Center); 2]);
    caret(&mut e, 0, 2);
    format(&mut e, F::AlignCenter);
    assert_eq!(shown(&e), [Some(Start), Some(Center)]);

    let before = depth(&e);
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(BridgeLogicalRange {
                start: bpos_top(1, 0),
                end: bpos_top(1, 0),
            }),
            align: BridgeAlignment::Center,
        },
    );
    assert_eq!(depth(&e), before, "the button keeps it centred");
    assert_eq!(shown(&e), [Some(Start), Some(Center)]);
}

/// Bold armed at a caret is off again after Ctrl+Space, and Ctrl+Space in
/// bold text types plain text.
#[test]
fn ctrl_space_at_a_caret_types_plain_text() {
    let mut e = engine_with(&["one two"]);
    select(&mut e, (0, 0), (0, 7));
    toggle(&mut e, FormattingToggle::Bold);
    caret(&mut e, 0, 3);
    let before = depth(&e);
    clear(&mut e, Clear::Character);
    assert_eq!(depth(&e), before, "arming is no edit");
    type_text(&mut e, "X");
    assert_eq!(para(&e, 0).text, "oneX two");
    assert!(bold(&e, 0, 0) && !bold(&e, 0, 3) && bold(&e, 0, 4));

    caret(&mut e, 0, 8);
    clear(&mut e, Clear::Character);
    toggle(&mut e, FormattingToggle::Italic);
    clear(&mut e, Clear::Character);
    type_text(&mut e, "Y");
    let y = para(&e, 0).style_at(8);
    assert_ne!(y.bold, Some(true));
    assert_ne!(y.italic, Some(true));
}

/// The button at a bare caret resets the paragraph it stands in, only.
#[test]
fn clear_all_at_a_caret_takes_the_whole_paragraph() {
    let mut e = engine_with(&["one", "two"]);
    for p in 0..2 {
        select(&mut e, (p, 0), (p, 3));
        toggle(&mut e, FormattingToggle::Bold);
        format(&mut e, F::AlignCenter);
    }
    caret(&mut e, 0, 1);
    clear(&mut e, Clear::All);
    assert!(!bold(&e, 0, 0));
    assert_eq!(para(&e, 0).props.alignment, None);
    assert!(bold(&e, 1, 0));
    assert_eq!(para(&e, 1).props.alignment, Some(engine::Alignment::Center));
}

#[test]
fn the_painter_paints_a_word_from_a_caret_and_a_range_from_a_range() {
    let mut e = engine_with(&["bold plain word", "target"]);
    select(&mut e, (0, 0), (0, 4));
    toggle(&mut e, FormattingToggle::Bold);
    apply(&mut e, Command::CopyFormatting);
    let before = depth(&e);
    caret(&mut e, 0, 12);
    apply(&mut e, Command::PasteFormatting);
    assert_eq!(depth(&e), before + 1);
    assert!(!bold(&e, 0, 5), "the word before stays");
    assert!(bold(&e, 0, 11) && bold(&e, 0, 14), "the clicked word");
    select(&mut e, (1, 0), (1, 3));
    apply(&mut e, Command::PasteFormatting);
    assert!(bold(&e, 1, 0) && !bold(&e, 1, 3));
    assert_eq!(para(&e, 1).props.alignment, None);

    /* From a bare caret the paragraph goes along. */
    caret(&mut e, 0, 2);
    format(&mut e, F::AlignCenter);
    apply(&mut e, Command::CopyFormatting);
    caret(&mut e, 1, 4);
    apply(&mut e, Command::PasteFormatting);
    assert!(bold(&e, 1, 5));
    assert_eq!(para(&e, 1).props.alignment, Some(engine::Alignment::Center));

    /* A new document drops it: its styles are not that document's. */
    assert!(e.copied_format.is_some());
    apply(&mut e, Command::CloseDocument { defaults: None });
    assert!(e.copied_format.is_none());
}

/// Shift+F3 goes round; the selection stays on the same letters when one
/// changes length.
#[test]
fn change_case_cycles_and_keeps_the_selection() {
    let mut e = engine_with(&["die straße hier"]);
    select(&mut e, (0, 4), (0, 11));
    case(&mut e, Case::Upper);
    assert_eq!(para(&e, 0).text, "die STRASSE hier");
    let sel = e.selection.clone().expect("selection");
    assert_eq!((sel.anchor.offset, sel.caret.offset), (4, 11));

    let mut e = engine_with(&["one two"]);
    caret(&mut e, 0, 1);
    let mut seen = Vec::new();
    for _ in 0..3 {
        case(&mut e, Case::Cycle);
        seen.push(para(&e, 0).text.clone());
    }
    assert_eq!(seen, ["One two", "ONE two", "one two"]);
}

#[test]
fn font_keys_step_the_selection_or_arm_the_caret() {
    let mut e = engine_with(&["abc def"]);
    caret(&mut e, 0, 7);
    let size = size_at_caret(&mut e);
    format(&mut e, F::FontPointUp);
    assert_eq!(size_at_caret(&mut e), size + 1.0);
    format(&mut e, F::FontPointUp);
    assert_eq!(size_at_caret(&mut e), size + 2.0);
    type_text(&mut e, "X");
    assert_eq!(para(&e, 0).style_at(7).font_size, Some(size + 2.0));
    select(&mut e, (0, 0), (0, 3));
    format(&mut e, F::FontSmaller);
    assert_eq!(para(&e, 0).style_at(0).font_size, Some(22.0));
}

/// A list key turns the list on, then off; numbers replace bullets.
#[test]
fn a_list_key_toggles() {
    let mut e = engine_with(&["a", "b"]);
    select(&mut e, (0, 0), (1, 1));
    let list = |e: &Engine, i| para(e, i).props.list_item;
    format(&mut e, F::BulletList);
    let bullets = list(&e, 0).expect("a list");
    assert_eq!(list(&e, 1).expect("a list").num_id, bullets.num_id);
    format(&mut e, F::NumberedList);
    assert_ne!(list(&e, 0).expect("a list").num_id, bullets.num_id);
    format(&mut e, F::NumberedList);
    assert_eq!((list(&e, 0), list(&e, 1)), (None, None));
}

/// A cell rectangle takes each command in its own cells only.
#[test]
fn a_cell_rectangle_keeps_to_its_cells() {
    let mut e = engine_with(&["body"]);
    let doc = e.undo.current().insert_table(EngineBlockPath::top(1), 2, 2);
    e.undo = UndoStack::new(doc, 100);
    let cell = |row: u32, col: u32| BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row, col },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    let at = |row, col, offset| BridgeLogicalPos {
        path: cell(row, col),
        offset,
    };
    let span = |e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos| {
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
    };
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        span(&mut e, at(row, col, 0), at(row, col, 0));
        type_text(&mut e, "cell text");
    }
    /* The left column. Its first cell is centred already: the key asks the
    whole rectangle, so it does not go back while the other is centred. */
    span(&mut e, at(0, 0, 0), at(0, 0, 0));
    format(&mut e, F::AlignCenter);
    span(&mut e, at(0, 0, 0), at(1, 0, 9));
    let read = |e: &Engine, row, col| {
        let path = bridge_to_engine_path(cell(row, col));
        let p = e.undo.current().paragraph_at_path(&path).unwrap();
        (
            p.text.clone(),
            p.props.alignment,
            p.style_at(0).font_size,
            p.style_at(0).bold,
        )
    };
    let untouched = read(&e, 0, 1);
    let before = depth(&e);
    toggle(&mut e, FormattingToggle::Bold);
    format(&mut e, F::AlignCenter);
    format(&mut e, F::FontLarger);
    case(&mut e, Case::Upper);
    assert_eq!(depth(&e), before + 4);
    for row in 0..2 {
        let (text, align, size, bold) = read(&e, row, 0);
        assert_eq!(text, "CELL TEXT");
        assert_eq!(align, Some(engine::Alignment::Center));
        assert_eq!(size, Some(26.0));
        assert_eq!(bold, Some(true));
        assert_eq!(read(&e, row, 1), untouched, "the right column stays");
    }
    apply(&mut e, Command::CopyFormatting);
    clear(&mut e, Clear::All);
    assert_eq!(read(&e, 1, 0), ("CELL TEXT".into(), None, None, None));
    /* Out of the table: onto the body word. */
    caret(&mut e, 0, 2);
    apply(&mut e, Command::PasteFormatting);
    assert!(bold(&e, 0, 0));
}

#[test]
fn a_header_story_takes_every_command() {
    let mut e = engine_with(&["body text"]);
    caret(&mut e, 0, 0);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    type_text(&mut e, "running head");
    apply(&mut e, Command::SelectAll);
    let head = |e: &Engine| e.story_doc().unwrap().nth_paragraph(0).unwrap().clone();
    let before = depth(&e);
    toggle(&mut e, FormattingToggle::Bold);
    format(&mut e, F::AlignCenter);
    format(&mut e, F::FontLarger);
    case(&mut e, Case::EachWord);
    apply(&mut e, Command::CopyFormatting);
    assert_eq!(depth(&e), before + 4);
    let p = head(&e);
    assert_eq!(p.text, "Running Head");
    assert_eq!(p.props.alignment, Some(engine::Alignment::Center));
    assert_eq!(p.style_at(3).font_size, Some(26.0));
    clear(&mut e, Clear::All);
    assert_eq!(head(&e).props.alignment, None);
    assert_ne!(head(&e).style_at(3).bold, Some(true));
    assert_eq!(para(&e, 0).text, "body text");
    assert_eq!(para(&e, 0).props.alignment, None);
    /* Out of the story: onto the body. */
    apply(&mut e, Command::ExitHeaderFooter);
    select(&mut e, (0, 0), (0, 4));
    apply(&mut e, Command::PasteFormatting);
    assert!(bold(&e, 0, 0) && !bold(&e, 0, 5));
}

/// Review mode records what each command changed, and Reject All restores
/// the document as it was.
#[test]
fn review_mode_records_each_command() {
    let mut e = engine_with(&["one two three"]);
    select(&mut e, (0, 0), (0, 3));
    toggle(&mut e, FormattingToggle::Bold);
    let original = para(&e, 0);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, (0, 0), (0, 13));
    for cmd in [
        Command::ClearFormatting {
            scope: Clear::Character,
        },
        Command::FormatSelection { op: F::AlignRight },
        Command::FormatSelection { op: F::FontLarger },
        Command::ChangeCase { to: Case::Upper },
    ] {
        apply(&mut e, cmd.clone());
        assert!(!para(&e, 0).revisions.is_empty(), "{cmd:?}");
    }
    assert!(
        para(&e, 0).props_change().is_some(),
        "the alignment is recorded"
    );
    apply(&mut e, Command::RejectAllRevisions);
    let back = para(&e, 0);
    assert_eq!(back.text, original.text);
    assert_eq!(back.style_at(0), original.style_at(0));
    assert_eq!(back.style_at(5), original.style_at(5));
    assert_eq!(back.props.alignment, original.props.alignment);
}

/// `Command::Recover` replays without layout and without fonts: the same
/// document comes back, and the painter still holds what was copied.
#[test]
fn a_replay_rebuilds_the_same_document() {
    let run = |e: &mut Engine| {
        select(e, (0, 0), (0, 3));
        format(e, F::FontLarger);
        toggle(e, FormattingToggle::Bold);
        apply(e, Command::CopyFormatting);
        caret(e, 0, 5);
        apply(e, Command::PasteFormatting);
        case(e, Case::Upper);
        caret(e, 0, 7);
        clear(e, Clear::Character);
        type_text(e, " x");
        caret(e, 1, 0);
        format(e, F::IndentMore);
        clear(e, Clear::Paragraph);
    };
    let mut live = engine_with(&["one two", "three"]);
    run(&mut live);
    let mut replayed = engine_with(&["one two", "three"]);
    replayed.layout_cfg = None;
    replayed.fonts.clear();
    run(&mut replayed);
    for i in 0..2 {
        let shown = |e: &Engine| format!("{:?}", para(e, i));
        assert_eq!(shown(&live), shown(&replayed), "paragraph {i}");
    }
    assert_eq!(live.copied_format, replayed.copied_format);
    assert_eq!(depth(&live), depth(&replayed));

    let bytes = live.snapshot().expect("snapshot");
    let mut restored = engine_with(&["other"]);
    restored.restore(&bytes).expect("restore");
    assert_eq!(restored.copied_format, live.copied_format);
}

/// Issue #857 — hidden text in the selection has no say in what the toolbar
/// shows, in what Ctrl+B does or in what the painter copies; the Font
/// dialog's "Hidden" box still tells it.
#[test]
fn the_tools_read_the_text_that_shows() {
    let read = |e: &mut Engine| match e.selection_changed() {
        Event::SelectionChanged {
            attrs_at_caret,
            attrs_mixed,
            ..
        } => (attrs_at_caret, attrs_mixed),
        evt => panic!("expected SelectionChanged: {evt:?}"),
    };
    let mut e = engine_with(&["note Title", "plain"]);
    select(&mut e, (0, 5), (0, 10));
    toggle(&mut e, FormattingToggle::Bold);
    select(&mut e, (0, 0), (0, 5));
    let hide = bridge::TextEffectsPatch {
        hidden: Some(true),
        ..Default::default()
    };
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: bridge::TextAttrsPatch {
                effects: Some(hide),
                ..Default::default()
            },
        },
    );
    let (at_caret, mixed) = read(&mut e);
    assert!(at_caret.effects.hidden, "nothing but hidden text selected");
    assert_eq!(mixed.hidden, None);

    select(&mut e, (0, 0), (0, 10));
    let (at_caret, mixed) = read(&mut e);
    assert!(at_caret.bold && !at_caret.effects.hidden);
    assert!(!mixed.bold);
    assert_eq!(mixed.hidden, Some(true));

    apply(&mut e, Command::CopyFormatting);
    select(&mut e, (1, 0), (1, 5));
    apply(&mut e, Command::PasteFormatting);
    assert!(bold(&e, 1, 0));
    assert_eq!(para(&e, 1).style_at(0).vanish, None);

    select(&mut e, (0, 0), (0, 10));
    toggle(&mut e, FormattingToggle::Bold);
    assert!(!bold(&e, 0, 6), "all that shows was bold: off");
    assert_eq!(para(&e, 0).style_at(0).vanish, Some(true));
}

/// Issue #1028 — "no colour" in the highlight menu is a transparent black:
/// nothing on the page, and nothing black in the file, the copy, the layout
/// (the canvas and the PDF paint its runs) or the toolbar.
#[test]
fn a_removed_highlight_leaves_no_black_bar() {
    let mut e = engine_with(&["marked word"]);
    let highlight = |e: &mut Engine, [r, g, b, a]: [u8; 4]| {
        let attrs = bridge::TextAttrsPatch {
            bg_color: Some(Color { r, g, b, a }),
            ..Default::default()
        };
        apply(e, Command::ApplyFormatting { range: None, attrs });
        let Event::SelectionChanged { attrs_at_caret, .. } = e.selection_changed() else {
            panic!("expected SelectionChanged");
        };
        let copied = apply(e, Command::GetSelectionAsClipboard { include_docx: None });
        let Event::ClipboardPayload { html, .. } = copied else {
            panic!("expected ClipboardPayload");
        };
        let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
            panic!("expected DocumentSaved");
        };
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut xml = String::new();
        let mut part = zip.by_name("word/document.xml").expect("part");
        std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
        (attrs_at_caret.bg_color, html, xml)
    };
    select(&mut e, (0, 0), (0, 6));
    let (shown, html, xml) = highlight(&mut e, [255, 255, 0, 255]);
    assert!(shown.is_some() && html.contains("background-color"));
    assert!(xml.contains(r#"<w:highlight w:val="yellow"/>"#), "{xml}");
    assert!(!xml.contains("<w:shd"), "{xml}");
    let (shown, html, xml) = highlight(&mut e, [0, 0, 0, 0]);
    assert!(shown.is_none());
    assert!(!html.contains("background-color"), "{html}");
    assert!(!xml.contains(r#"w:fill="000000""#), "{xml}");
    assert!(xml.contains(r#"<w:highlight w:val="none"/>"#), "{xml}");
    assert!(xml.contains(r#"w:fill="auto""#), "{xml}");
    let pages = e.build_pages(1.0, false, None).expect("lays out").0;
    for block in pages.iter().flat_map(|p| &p.blocks) {
        let LayoutBlock::Paragraph(p) = block else {
            continue;
        };
        let mut runs = p.lines.iter().flat_map(|l| &l.runs);
        assert!(runs.all(|r| r.attrs.bg_color.is_none()));
    }
}
