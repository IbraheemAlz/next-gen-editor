//! Issue #801 — character styles through `Engine::apply`: applied to a
//! selection, a rectangle, a story and a caret, cleared, recorded in review
//! mode, read back, and edited. The model's rules are pinned in
//! `engine::char_styles_tests`, the `.docx` side in format-docx.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, CharacterStyle, Paragraph, RevisionKind, StyleRun};

const RED: [u8; 4] = [0xC0, 0, 0, 0xFF];

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

fn style(e: &mut Engine, id: Option<&str>) -> Event {
    ok(
        e,
        Command::ApplyCharacterStyle {
            range: None,
            style_id: id.map(str::to_owned),
        },
    )
}

fn paragraph_style(e: &mut Engine, id: &str) -> Event {
    ok(
        e,
        Command::ApplyStyle {
            range: None,
            style_id: Some(id.into()),
        },
    )
}

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) -> Event {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: from,
                end: to.clone(),
            },
            caret: to,
        },
    )
}

fn select_text(e: &mut Engine, block: u32, from: u32, to: u32) -> Event {
    select(e, bpos_top(block, from), bpos_top(block, to))
}

fn type_text(e: &mut Engine, text: &str) {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn red() -> Command {
    let [r, g, b, a] = RED;
    Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            color: Some(Color { r, g, b, a }),
            ..TextAttrsPatch::default()
        },
    }
}

fn paragraph(e: &Engine, i: usize) -> Paragraph {
    e.undo.current().blocks[i]
        .as_paragraph()
        .expect("a paragraph")
        .clone()
}

/// `(text, character style)` of every run of paragraph `i`, unstyled text
/// between runs included.
fn runs(p: &Paragraph) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for (at, c) in p.text.char_indices() {
        let style = p.style_at(at as u32).char_style;
        match out.last_mut() {
            Some((text, last)) if *last == style => text.push(c),
            _ => out.push((c.to_string(), style)),
        }
    }
    out
}

fn in_styles(parts: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
    parts
        .iter()
        .map(|(text, id)| ((*text).to_owned(), id.map(str::to_owned)))
        .collect()
}

/// What the reply shows: the character style, bold, italic, the colour.
fn shown(evt: &Event) -> (Option<&str>, bool, bool, [u8; 3]) {
    match evt {
        Event::SelectionChanged {
            character_style_id,
            attrs_at_caret: a,
            ..
        } => (
            character_style_id.as_deref(),
            a.bold,
            a.italic,
            [a.color.r, a.color.g, a.color.b],
        ),
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

fn doc(texts: &[&str]) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks = texts
        .iter()
        .map(|t| {
            Block::Paragraph(Paragraph {
                text: (*t).into(),
                ..Paragraph::default()
            })
        })
        .collect();
    doc
}

/// The text names the style and keeps its own formatting; the style's look is
/// read, never copied; one undo step, and none for what is already there;
/// clearing gives the paragraph's look back.
#[test]
fn a_style_is_named_by_the_text_and_leaves_its_own_formatting() {
    let mut e = engine_with(doc(&["one two three"]));
    select_text(&mut e, 0, 4, 7);
    ok(&mut e, red());
    let steps = e.undo.depth();
    let reply = style(&mut e, Some("Emphasis"));
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(shown(&reply), (Some("Emphasis"), false, true, [0xC0, 0, 0]));
    let p = paragraph(&e, 0);
    assert_eq!(
        runs(&p),
        in_styles(&[("one ", None), ("two", Some("Emphasis")), (" three", None)])
    );
    assert_eq!(
        (p.style_at(5).italic, p.style_at(5).color),
        (None, Some(RED))
    );
    let defined = &e.undo.current().char_styles;
    assert!(
        defined["Emphasis"].run.italic == Some(true) && defined["DefaultParagraphFont"].is_default
    );

    style(&mut e, Some("Emphasis"));
    assert_eq!(e.undo.depth(), steps + 1, "it already has the style");

    /* A selection half in the style is in none. */
    let mixed = select_text(&mut e, 0, 0, 6);
    assert_eq!(shown(&mixed).0, None);
    select_text(&mut e, 0, 4, 7);
    let reply = style(&mut e, None);
    assert_eq!(shown(&reply), (None, false, false, [0xC0, 0, 0]));
    assert_eq!(paragraph(&e, 0).style_at(5).char_style, None);
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(
        e.undo.current().char_styles.len(),
        0,
        "the definition came with the step that needed it"
    );
}

/// The style's id as the document has it, Word's own built-in, the default
/// style (which is "none"), and an id nothing knows.
#[test]
fn the_id_names_a_style_of_this_document() {
    let mut d = doc(&["one two"]);
    d.char_styles.insert(
        "Hervorhebung".into(),
        CharacterStyle {
            id: "Hervorhebung".into(),
            name: "Emphasis".into(),
            run: SpanStyle {
                bold: Some(true),
                ..SpanStyle::default()
            },
            ..CharacterStyle::default()
        },
    );
    let mut e = engine_with(d);
    select_text(&mut e, 0, 0, 3);
    let reply = style(&mut e, Some("Emphasis"));
    assert_eq!(shown(&reply).0, Some("Hervorhebung"));
    let reply = style(&mut e, Some("DefaultParagraphFont"));
    assert_eq!(shown(&reply).0, None);

    let (steps, before) = (e.undo.depth(), runs(&paragraph(&e, 0)));
    let reply = apply(
        &mut e,
        Command::ApplyCharacterStyle {
            range: None,
            style_id: Some("Heading1".into()),
        },
    );
    assert!(
        matches!(
            reply,
            Event::Error {
                kind: Some(bridge::ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "a paragraph style is no character style: {reply:?}"
    );
    assert_eq!((e.undo.depth(), runs(&paragraph(&e, 0))), (steps, before));
}

/// A caret arms the style: no edit until text is typed, which then names it
/// and brings the definition along; inside styled text the caret can leave it.
#[test]
fn a_caret_types_in_the_style_and_out_of_it() {
    let mut e = engine_with(doc(&["ab"]));
    select_text(&mut e, 0, 1, 1);
    let steps = e.undo.depth();
    let reply = style(&mut e, Some("Strong"));
    assert_eq!(shown(&reply), (Some("Strong"), true, false, [0, 0, 0]));
    assert_eq!(e.undo.depth(), steps, "nothing is edited yet");
    assert!(e.undo.current().char_styles.is_empty());
    type_text(&mut e, "XY");
    assert_eq!(
        runs(&paragraph(&e, 0)),
        in_styles(&[("a", None), ("XY", Some("Strong")), ("b", None)])
    );
    assert!(e.undo.current().char_styles.contains_key("Strong"));

    select_text(&mut e, 0, 2, 2);
    let reply = style(&mut e, None);
    assert_eq!(shown(&reply), (None, false, false, [0, 0, 0]));
    /* Formatting armed after it does not bring the style back. */
    ok(&mut e, red());
    type_text(&mut e, "-");
    let p = paragraph(&e, 0);
    assert_eq!(
        runs(&p),
        in_styles(&[
            ("a", None),
            ("X", Some("Strong")),
            ("-", None),
            ("Y", Some("Strong")),
            ("b", None)
        ])
    );
    assert_eq!(p.style_at(2).color, Some(RED));
}

/// Every paragraph a range reaches, its marks, a rectangle's cells only, and a
/// header: the targets are the ones of every formatting command, and the
/// definition lands in the document.
#[test]
fn the_same_text_is_reached_as_by_any_formatting() {
    let mut e = engine_with(doc(&["one", "two"]));
    select(&mut e, bpos_top(0, 1), bpos_top(1, 2));
    style(&mut e, Some("Strong"));
    let (first, second) = (paragraph(&e, 0), paragraph(&e, 1));
    assert_eq!(
        runs(&first),
        in_styles(&[("o", None), ("ne", Some("Strong"))])
    );
    assert_eq!(
        runs(&second),
        in_styles(&[("tw", Some("Strong")), ("o", None)])
    );
    assert_eq!(
        first
            .mark_style
            .as_deref()
            .and_then(|m| m.char_style.as_deref()),
        Some("Strong"),
        "the mark the range runs over"
    );

    let mut e = engine_with(doc(&[""]));
    ok(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(0),
            rows: 2,
            cols: 2,
        },
    );
    let cell = |row: u32, col: u32, offset: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 0 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        select(&mut e, cell(row, col, 0), cell(row, col, 0));
        type_text(&mut e, "cell");
    }
    select(&mut e, cell(0, 1, 0), cell(1, 1, 4));
    style(&mut e, Some("SubtleReference"));
    let table = e.undo.current().blocks[0]
        .as_table()
        .expect("a table")
        .clone();
    let styled = |row: usize, col: usize| {
        let p = table.rows[row].cells[col].blocks[0].as_paragraph().unwrap();
        p.style_at(0).char_style
    };
    let reference = Some("SubtleReference".to_owned());
    assert_eq!(
        [styled(0, 0), styled(0, 1), styled(1, 0), styled(1, 1)],
        [None, reference.clone(), None, reference]
    );
}

#[test]
fn a_header_takes_and_types_a_style() {
    let mut e = engine_with(doc(&["body"]));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    style(&mut e, Some("BookTitle"));
    type_text(&mut e, "Title of the book");
    let reply = select_text(&mut e, 0, 9, 17);
    assert_eq!(shown(&reply).0, Some("BookTitle"));
    let reply = style(&mut e, Some("IntenseEmphasis"));
    assert_eq!(
        shown(&reply),
        (Some("IntenseEmphasis"), false, true, [0x0F, 0x47, 0x61])
    );
    let story = e.selection_doc();
    assert_eq!(
        runs(story.blocks[0].as_paragraph().unwrap()),
        in_styles(&[
            ("Title of ", Some("BookTitle")),
            ("the book", Some("IntenseEmphasis"))
        ])
    );
    let real = e.undo.current();
    assert!(real.char_styles.contains_key("BookTitle"));
    assert!(real.char_styles.contains_key("IntenseEmphasis") && real.styles_dirty);
}

/// Review mode records it like every formatting; put back, nothing is left to
/// decide; rejected, the text is out of the style again.
#[test]
fn review_mode_records_the_style() {
    let mut e = engine_with(doc(&["one two"]));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    select_text(&mut e, 0, 0, 3);
    style(&mut e, Some("Strong"));
    let p = paragraph(&e, 0);
    assert_eq!(p.revisions.len(), 1);
    assert_eq!(p.revisions[0].kind, RevisionKind::FormatChange);
    assert_eq!(
        p.revisions[0]
            .prev_attrs
            .as_ref()
            .map(|s| s.char_style.clone()),
        Some(None)
    );
    style(&mut e, None);
    assert!(paragraph(&e, 0).revisions.is_empty());

    style(&mut e, Some("Strong"));
    ok(&mut e, Command::RejectAllRevisions);
    let p = paragraph(&e, 0);
    assert_eq!(
        (runs(&p), p.revisions.len()),
        (in_styles(&[("one two", None)]), 0)
    );

    /* So is a paragraph style that takes words out of a heading's half:
    rejected, they are back in it. */
    ok(&mut e, Command::ToggleTrackChanges { enabled: false });
    select_text(&mut e, 0, 0, 3);
    paragraph_style(&mut e, "Heading1");
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    paragraph_style(&mut e, "Normal");
    let p = paragraph(&e, 0);
    assert_eq!(runs(&p), in_styles(&[("one two", None)]));
    let recorded: Vec<_> = p
        .revisions
        .iter()
        .map(|r| (r.kind, r.start, r.end))
        .collect();
    assert_eq!(recorded, [(RevisionKind::FormatChange, 0, 3)]);
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(
        runs(&paragraph(&e, 0)),
        in_styles(&[("one", Some("Heading1Char")), (" two", None)])
    );
}

/// Word's rule for a linked style: part of a paragraph takes the character
/// half, a caret or the whole text the paragraph style; back in a paragraph of
/// that style, the text needs no half; another paragraph style takes the text
/// out of it.
#[test]
fn a_heading_on_part_of_a_paragraph_formats_that_text() {
    let mut e = engine_with(doc(&["one two three"]));
    select_text(&mut e, 0, 4, 7);
    let steps = e.undo.depth();
    let reply = paragraph_style(&mut e, "Heading1");
    assert_eq!(e.undo.depth(), steps + 1);
    let p = paragraph(&e, 0);
    assert_eq!(p.style_id, None);
    assert_eq!(p.style_at(5).char_style.as_deref(), Some("Heading1Char"));
    let look = e.undo.current().styles["Heading1"].run.clone();
    let [r, g, b, _] = look.color.expect("a heading has a colour");
    assert_eq!(
        shown(&reply),
        (
            Some("Heading1Char"),
            look.bold == Some(true),
            false,
            [r, g, b]
        )
    );

    /* Ctrl+Shift+N on the words brings them back, in one step. */
    let before = e.undo.current_step();
    let reply = paragraph_style(&mut e, "Normal");
    assert_eq!(shown(&reply), (None, false, false, [0, 0, 0]));
    assert_eq!(
        runs(&paragraph(&e, 0)),
        in_styles(&[("one two three", None)])
    );
    ok(&mut e, Command::Undo);
    assert_eq!(e.undo.current_step(), before);

    select_text(&mut e, 0, 0, 13);
    paragraph_style(&mut e, "Heading1");
    let p = paragraph(&e, 0);
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert_eq!(runs(&p), in_styles(&[("one two three", None)]));
    select_text(&mut e, 0, 4, 7);
    paragraph_style(&mut e, "Heading1");
    let p = paragraph(&e, 0);
    assert_eq!(
        (p.style_id.as_deref(), p.style_at(5).char_style),
        (Some("Heading1"), None)
    );

    /* A style without a character half is the paragraph's. */
    paragraph_style(&mut e, "Normal");
    assert_eq!(paragraph(&e, 0).style_id.as_deref(), Some("Normal"));
}

/// `ModifyStyle` on a character style: its runs show the new definition; the
/// other half of a linked style follows.
#[test]
fn an_edited_definition_restyles_its_text() {
    let modify = |id: &str| Command::ModifyStyle {
        style_id: id.into(),
        properties: BridgeStyleProperties {
            run_props: Some(bridge::BridgeSpanStylePatch {
                bold: Some(true),
                italic: Some(false),
                ..bridge::BridgeSpanStylePatch::default()
            }),
            ..BridgeStyleProperties::default()
        },
    };
    let mut e = engine_with(doc(&["one two three"]));
    select_text(&mut e, 0, 4, 7);
    style(&mut e, Some("Emphasis"));
    let reply = ok(&mut e, modify("Emphasis"));
    assert_eq!(shown(&reply), (Some("Emphasis"), true, false, [0, 0, 0]));
    assert_eq!(
        paragraph(&e, 0).style_at(5).bold,
        None,
        "the run holds the name only"
    );
    let steps = e.undo.depth();
    ok(&mut e, modify("Emphasis"));
    assert_eq!(e.undo.depth(), steps, "the definition already says so");

    paragraph_style(&mut e, "Heading2");
    ok(&mut e, modify("Heading2Char"));
    let d = e.undo.current();
    assert_eq!(
        (
            d.styles["Heading2"].run.bold,
            d.char_styles["Heading2Char"].run.bold
        ),
        (Some(true), Some(true))
    );
}

/// A file whose text names a built-in style it does not define shows none
/// (Word); applying the style defines it.
#[test]
fn a_name_without_a_definition_gets_one() {
    let mut d = doc(&["one"]);
    d.blocks[0].as_paragraph_mut().unwrap().spans = vec![StyleRun {
        start: 0,
        end: 3,
        style: SpanStyle::char_style_patch(Some("Emphasis")),
    }];
    let mut e = engine_with(d);
    let reply = select_text(&mut e, 0, 0, 3);
    assert_eq!(shown(&reply), (None, false, false, [0, 0, 0]));
    let reply = style(&mut e, Some("Emphasis"));
    assert_eq!(shown(&reply), (Some("Emphasis"), false, true, [0, 0, 0]));
}

/// Copied text is in its style in another document too: the text names it, a
/// built-in one arrives with its definition, in the paste's one undo step.
/// The `.docx` flavour defines it as well.
#[test]
fn a_copy_takes_its_style_along() {
    let mut e = engine_with(doc(&["take this"]));
    select_text(&mut e, 0, 0, 4);
    style(&mut e, Some("Emphasis"));
    ok(&mut e, red());
    let Event::ClipboardPayload {
        html,
        docx_fragment,
        ..
    } = ok(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    )
    else {
        panic!("expected ClipboardPayload");
    };
    let fragment = format_docx::read_docx(&docx_fragment)
        .expect("the fragment reads back")
        .document;
    assert_eq!(
        fragment.char_styles["Emphasis"].run,
        e.undo.current().char_styles["Emphasis"].run
    );

    let mut other = engine_with(doc(&["into "]));
    select_text(&mut other, 0, 5, 5);
    let steps = other.undo.depth();
    let pasted = ok(&mut other, Command::PasteHtml { html });
    assert_eq!(other.undo.depth(), steps + 1);
    let p = paragraph(&other, 0);
    assert_eq!(
        runs(&p),
        in_styles(&[("into ", None), ("take", Some("Emphasis"))])
    );
    let own = p.style_at(5);
    assert_eq!((own.color, own.italic), (Some(RED), None));
    assert_eq!(
        shown(&pasted),
        (Some("Emphasis"), false, true, [RED[0], RED[1], RED[2]])
    );
    let saved = other.undo.current();
    assert!(saved.styles_dirty && saved.char_styles.contains_key("Emphasis"));
    ok(&mut other, Command::Undo);
    assert!(other.undo.current().char_styles.is_empty());
}

/// Issue #847 beside #801 — Clear Formatting and Ctrl+Space take the character
/// style along (Word), over a selection and for the text a caret types next;
/// the Format Painter carries it by name.
#[test]
fn clearing_and_painting_know_the_style() {
    use bridge::ClearFormattingScope as Clear;
    let clear = |e: &mut Engine, scope| ok(e, Command::ClearFormatting { scope });
    let mut e = engine_with(doc(&["one two", "three"]));
    select_text(&mut e, 0, 0, 3);
    style(&mut e, Some("Strong"));
    ok(&mut e, red());

    /* The painter: from a caret in the styled text onto another word. */
    select_text(&mut e, 0, 1, 1);
    ok(&mut e, Command::CopyFormatting);
    select_text(&mut e, 1, 0, 5);
    let steps = e.undo.depth();
    let reply = ok(&mut e, Command::PasteFormatting);
    let red_strong = (Some("Strong"), true, false, [RED[0], RED[1], RED[2]]);
    assert_eq!(shown(&reply), red_strong);
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(paragraph(&e, 1).style_at(0), paragraph(&e, 0).style_at(0));

    /* Ctrl+Space at a caret inside it: the text typed next is plain, the
    text around it stays. */
    select_text(&mut e, 0, 2, 2);
    let steps = e.undo.depth();
    let plain = (None, false, false, [0, 0, 0]);
    assert_eq!(shown(&clear(&mut e, Clear::Character)), plain);
    assert_eq!(e.undo.depth(), steps, "a caret only arms");
    assert_eq!(
        shown(&clear(&mut e, Clear::Character)),
        plain,
        "again: the same"
    );
    type_text(&mut e, "-");
    assert_eq!(
        runs(&paragraph(&e, 0)),
        in_styles(&[
            ("on", Some("Strong")),
            ("-", None),
            ("e", Some("Strong")),
            (" two", None)
        ])
    );
    /* Out of the style by name: only the text's own colour is taken back. */
    assert_eq!(
        paragraph(&e, 0).style_at(2),
        SpanStyle {
            color: Some([0, 0, 0, 255]),
            ..SpanStyle::default()
        }
    );

    /* Over a selection: every run of it, one step; the definition stays. */
    for scope in [Clear::Character, Clear::All] {
        select_text(&mut e, 0, 0, 8);
        let before = e.undo.current_step();
        assert_eq!(shown(&clear(&mut e, scope)), plain, "{scope:?}");
        let cleared = e.undo.current_step();
        assert_eq!(runs(&paragraph(&e, 0)), in_styles(&[("on-e two", None)]));
        assert!(e.undo.current().char_styles.contains_key("Strong"));
        assert_eq!(shown(&clear(&mut e, scope)), plain, "{scope:?} again");
        assert_eq!(e.undo.current_step(), cleared, "nothing left to clear");
        ok(&mut e, Command::Undo);
        assert_eq!(e.undo.current_step(), before, "{scope:?}: one step");
        assert_eq!(runs(&paragraph(&e, 0)).len(), 4, "{scope:?} undone");
    }
}
