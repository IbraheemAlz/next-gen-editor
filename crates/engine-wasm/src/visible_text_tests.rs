//! Issues #861 / #790 / #763 — every character a user types or opens is
//! visible, driven through real `Command`s on a laid-out engine: what the
//! page paints, and that the stored text, the caret, Backspace, the
//! clipboard, the accessibility mirror and a saved file keep the character
//! itself. The composer's own rules are pinned in
//! `layout::glyph_fallback`'s tests.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use render::scene::DisplayCmd;

/// An emoji family: one grapheme cluster, 18 bytes.
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

pub(super) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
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

pub(super) fn engine_typed(text: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    type_text(&mut e, text);
    e
}

fn body_text(e: &Engine) -> String {
    e.undo.current().nth_paragraph(0).unwrap().text.clone()
}

pub(super) fn caret(e: &Engine) -> u32 {
    let s = e.selection.clone().expect("a selection");
    assert_eq!(s.anchor, s.caret, "a collapsed caret");
    s.caret.offset
}

/// Every glyph the page's display list paints: `(font id, glyph id)`.
fn painted(e: &Engine) -> Vec<(String, u16)> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    render::scene::build_document_scene(&pages, 0.0)
        .cmds
        .iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawGlyphRun(run) => Some(
                run.glyphs
                    .iter()
                    .map(|g| (run.font.clone(), g.glyph_id))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

fn glyph_of(e: &Engine, face: &str, ch: char) -> u16 {
    e.fonts
        .get(face)
        .and_then(|f| f.glyph_id(ch))
        .unwrap_or_else(|| panic!("{ch:?} has no glyph in {face}"))
}

/// Acceptance (#861 item 1): with the shipped Latin face alone, a check
/// mark, a Han and a Thai letter and an emoji family each paint ONE visible
/// box — and the document, the clipboard, the a11y mirror and a saved and
/// re-opened file hold what was typed.
#[test]
fn text_no_face_draws_paints_a_box_and_keeps_its_characters() {
    let text = format!("ok \u{2714} \u{4E2D} \u{0E01} {FAMILY} end");
    let mut e = engine_typed(&text);
    let boxed = (
        "test-latin".to_string(),
        glyph_of(&e, "test-latin", engine::run_content::UNKNOWN_SYMBOL),
    );
    let drawn = painted(&e);
    assert_eq!(drawn.iter().filter(|g| **g == boxed).count(), 4);
    assert!(drawn.iter().all(|(_, id)| *id != 0), "never `.notdef`");

    assert_eq!(body_text(&e), text);
    ok(&mut e, Command::SelectAll);
    let Event::ClipboardPayload { plain, html, .. } = ok(
        &mut e,
        Command::GetSelectionAsClipboard { include_docx: None },
    ) else {
        panic!("expected ClipboardPayload");
    };
    assert_eq!(plain, text);
    assert!(html.contains(FAMILY));
    let nodes = e.build_a11y_nodes();
    let A11yNode::Paragraph(p) = &nodes[0] else {
        panic!("{:?}", nodes[0]);
    };
    let read: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(read, text);
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let again = format_docx::read_docx(&saved).expect("re-read");
    assert_eq!(again.document.nth_paragraph(0).unwrap().text, text);
}

/// The caret passes a boxed sequence in one press each way, and one
/// Backspace removes it whole.
#[test]
fn a_boxed_sequence_is_one_caret_stop_and_one_backspace() {
    let mut e = engine_typed(&format!("a{FAMILY}b"));
    let end = 1 + FAMILY.len() as u32;
    let press = |e: &mut Engine, direction| {
        ok(
            e,
            Command::MoveCaret {
                direction,
                extend: false,
            },
        );
        caret(e)
    };
    assert_eq!(press(&mut e, MoveDirection::Left), end);
    assert_eq!(press(&mut e, MoveDirection::Left), 1);
    assert_eq!(press(&mut e, MoveDirection::Right), end);
    ok(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(body_text(&e), "ab");
}

/// A box never changes the line it stands in: the paragraph is as tall as
/// the same text without it. A check mark or a picture has the line of the font
/// Word draws it in, box or not (issue #1288).
#[test]
fn a_box_does_not_change_the_line_height() {
    let height = |text: &str| {
        let e = engine_typed(text);
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].blocks[0].size().height
    };
    assert_eq!(height("ok \u{2388} end"), height("ok end"));
    assert!(height("ok \u{2714} end") > height("ok end"));
    assert_eq!(height(FAMILY), height("x \u{2714}"));
}

/// The nominal path: a document whose text the loaded faces cover is laid
/// out exactly as before the stand-in existed (recorded with it switched
/// off). The 1000-paragraph Arabic / Latin fixture of the geometry pins in
/// `lib.rs`, here with the shell's Arabic face; those pins have no Arabic
/// face and so moved with #861. Issue #108 — `مرحبا` ends the first line: Amiri,
/// which has the digits of this engine, sets the 0 of `Paragraph 00999` closer to
/// the space in front of it, and only the line as a whole tells.
#[test]
fn covered_text_does_not_move() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/long_single_section.docx"
    );
    let bytes = std::fs::read(path).expect("fixture");
    let doc = format_docx::read_docx(&bytes).expect("read").document;
    let mut e = engine_with(tests::with_config_look(doc));
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let amiri = LoadedFont::parse("amiri".into(), amiri).expect("parse");
    e.fonts.insert("amiri".into(), Arc::new(amiri));
    let (pages, _, _, _) = e.build_pages(2.0, false, None).expect("layout");
    assert_eq!(pages.len(), 84);
    let fp = layout::geometry_fingerprint(&pages);
    assert_eq!(fp, 0xa06e_eb27_eff7_7559, "{fp:#x}");
}

const SYMBOLS2: &[u8] = include_bytes!("../../../ts/public/fonts/NotoSansSymbols2-Regular.ttf");

fn load_symbols(e: &mut Engine) {
    ok(
        e,
        Command::LoadFont {
            id: "noto-symbols2".into(),
            bytes: SYMBOLS2.to_vec(),
        },
    );
}

/// The characters and the emoji the shell is told of, if any.
fn reported(e: &mut Engine) -> Option<(String, String)> {
    match e.missing_glyphs_event()? {
        Event::MissingGlyphs { text, emoji, .. } => {
            let any = !text.is_empty() || !emoji.is_empty();
            any.then_some((text, emoji))
        }
        other => panic!("{other:?}"),
    }
}

/// Issue #763 — typing a character no loaded face draws names it to the
/// shell once, not on every keystroke after it; the face that has it draws
/// it, and what is still missing is named again after the load.
#[test]
fn a_missing_character_is_reported_once_and_drawn_when_its_face_arrives() {
    let mut e = engine_typed("ok ");
    assert_eq!(reported(&mut e), None, "Latin text needs nothing");
    type_text(&mut e, "\u{2714}\u{4E2D}");
    assert_eq!(
        reported(&mut e),
        Some(("\u{2714}\u{4E2D}".into(), String::new()))
    );
    type_text(&mut e, " more \u{2714}");
    assert_eq!(reported(&mut e), None);

    load_symbols(&mut e);
    ok(
        &mut e,
        Command::RequestPaint {
            viewport: BridgeRect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            },
            dirty: None,
        },
    );
    let check = (
        "noto-symbols2".to_string(),
        glyph_of(&e, "noto-symbols2", '\u{2714}'),
    );
    assert_eq!(painted(&e).iter().filter(|g| **g == check).count(), 2);
    assert_eq!(reported(&mut e), Some(("\u{4E2D}".into(), String::new())));
}

/// Issue #1029: a mathematical symbol in ordinary text is drawn by the face
/// for formulas, and only what no other face has: the signs the Latin face
/// draws stay its own, the line keeps its height, and a symbols face that
/// arrives later takes over what it has.
#[test]
fn a_mathematical_symbol_in_text_comes_from_the_face_for_formulas() {
    let mut e = engine_typed("x \u{2208} \u{211D}, a \u{2264} b \u{00B1} c \u{2299}");
    let boxed = glyph_of(&e, "test-latin", engine::run_content::UNKNOWN_SYMBOL);
    let boxes = |e: &Engine| painted(e).iter().filter(|(_, g)| *g == boxed).count();
    let height = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].blocks[0].size().height
    };
    assert_eq!(boxes(&e), 3);
    let before = height(&e);
    let named = Some(("\u{211D}\u{2208}\u{2299}".to_string(), String::new()));
    assert_eq!(reported(&mut e), named);

    ok(
        &mut e,
        Command::LoadFont {
            id: "math".into(),
            bytes: include_bytes!("../../../ts/public/fonts/DejaVuMathTeXGyre.ttf").to_vec(),
        },
    );
    let drawn_by = |e: &Engine, face: &str, chars: &str| -> Vec<bool> {
        let drawn = painted(e);
        let has = |c: char| drawn.contains(&(face.to_string(), glyph_of(e, face, c)));
        chars.chars().map(has).collect()
    };
    assert_eq!(drawn_by(&e, "math", "\u{2208}\u{211D}\u{2299}"), [true; 3]);
    assert_eq!(
        drawn_by(&e, "test-latin", "xabc\u{2264}\u{00B1}"),
        [true; 6]
    );
    assert!(painted(&e).iter().all(|(_, g)| *g != 0));
    assert_eq!(height(&e), before);
    /* A face made for text may have them too: the shell looks once more. */
    assert_eq!(reported(&mut e), named);

    load_symbols(&mut e);
    assert_eq!(
        drawn_by(&e, "math", "\u{2208}\u{211D}\u{2299}"),
        [true, true, false]
    );
    assert_eq!(height(&e), before);
}

fn open(e: &mut Engine, bytes: Vec<u8>) {
    ok(
        e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        },
    );
}

/// Issue #763 — an opened document is read whole: a symbol on a page nobody
/// scrolled to is named right away, each time the document is opened.
#[test]
fn an_opened_document_names_what_its_far_pages_need() {
    let text = format!("{}\u{265E}", "line\n".repeat(400));
    let doc = format_docx::save_docx(&DocumentTree::from_text(&text)).expect("save");
    let mut e = engine_with(DocumentTree::from_text(""));
    for _ in 0..2 {
        open(&mut e, doc.clone());
        assert_eq!(reported(&mut e), Some(("\u{265E}".into(), String::new())));
        assert_eq!(reported(&mut e), None);
    }
    /* So is a long paste. */
    ok(
        &mut e,
        Command::PastePlain {
            text: text.replace('\u{265E}', "\u{265E}\u{1F600}"),
        },
    );
    assert_eq!(reported(&mut e), Some((String::new(), "\u{1F600}".into())));
}

/// Acceptance (#763) — Word's check-mark and arrowhead bullets are named
/// when the document opens and paint their own glyphs once the symbols face
/// is there.
#[test]
fn dingbat_bullets_paint_once_the_symbols_face_is_loaded() {
    let mut e = engine_with(DocumentTree::from_text(""));
    open(&mut e, format_docx::test_fixtures::symbol_bullets_docx());
    let (text, _) = reported(&mut e).expect("a report");
    assert!(
        text.contains('\u{2714}') && text.contains('\u{27A2}'),
        "{text:?}"
    );
    /* The emoji face has the check mark too, as a picture: not a bullet in
    the text's colour, so it is still asked for. */
    load_emoji(&mut e);
    assert!(pictures(&e) > 0);
    let (text, _) = reported(&mut e).expect("a report");
    assert!(text.contains('\u{2714}'), "{text:?}");
    load_symbols(&mut e);
    assert_eq!(pictures(&e), 0);
    let drawn = painted(&e);
    for bullet in ['\u{2714}', '\u{27A2}'] {
        let glyph = (
            "noto-symbols2".to_string(),
            glyph_of(&e, "noto-symbols2", bullet),
        );
        assert!(drawn.contains(&glyph), "{bullet}");
    }
    let boxed = glyph_of(&e, "test-latin", engine::run_content::UNKNOWN_SYMBOL);
    assert!(!drawn.contains(&("test-latin".to_string(), boxed)));
}

/// The whole emoji face, every part of it (`emoji_parts_tests` loads them one
/// by one).
fn load_emoji(e: &mut Engine) {
    for (id, bytes) in text_pipeline::test_fonts::emoji_faces() {
        ok(e, Command::LoadFont { id, bytes });
    }
}

/// The colour pictures the page paints.
pub(super) fn pictures(e: &Engine) -> usize {
    painted(e)
        .iter()
        .filter(|(font, id)| e.fonts[font].color_glyph(*id).is_some())
        .count()
}

/// Acceptance (#861 item 3): an emoji is named to the shell as one, and once
/// the colour face is there every sequence is ONE picture, one caret stop
/// each way and one Backspace, on a line as tall as before.
#[test]
fn an_emoji_sequence_is_one_picture_one_stop_and_one_backspace() {
    let height = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        pages[0].blocks[0].size().height
    };
    for emoji in [
        "\u{1F600}",
        "\u{2705}",
        "\u{2764}\u{FE0F}",
        "\u{1F44D}\u{1F3FD}",
        FAMILY,
        "\u{1F1F8}\u{1F1E6}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
    ] {
        let mut e = engine_typed(&format!("a{emoji}b"));
        let line = height(&e);
        let (text, named) = reported(&mut e).expect("a report");
        assert_eq!(text, "", "{emoji}: not asked for as text");
        assert!(!named.is_empty(), "{emoji}");
        load_emoji(&mut e);
        assert_eq!(pictures(&e), 1, "{emoji}");
        assert_eq!(reported(&mut e), None, "{emoji}");
        assert_eq!(height(&e), line, "{emoji}");

        let end = 1 + emoji.len() as u32;
        for (direction, stop) in [
            (MoveDirection::Left, end),
            (MoveDirection::Left, 1),
            (MoveDirection::Right, end),
        ] {
            ok(
                &mut e,
                Command::MoveCaret {
                    direction,
                    extend: false,
                },
            );
            assert_eq!(caret(&e), stop, "{emoji}");
        }
        ok(
            &mut e,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        );
        assert_eq!(body_text(&e), "ab", "{emoji}");
    }
}

/// A text symbol stays text: black, from the symbols face, also with the
/// colour face loaded; U+FE0E keeps an emoji that way. And digits never come
/// from the colour face, which maps them for its keycaps and draws nothing.
#[test]
fn text_symbols_and_digits_do_not_become_pictures() {
    let mut e = engine_typed("12 \u{2714} \u{2600} \u{231A}\u{FE0E} \u{A9}");
    assert_eq!(
        reported(&mut e),
        Some(("\u{231A}\u{2600}\u{2714}".into(), String::new()))
    );
    load_symbols(&mut e);
    load_emoji(&mut e);
    assert_eq!(pictures(&e), 0);
    let colour = |font: &String| e.fonts[font].is_color();
    assert!(!painted(&e).iter().any(|(font, _)| colour(font)));
    assert_eq!(reported(&mut e), None);
    type_text(&mut e, "\u{231A}");
    assert_eq!(pictures(&e), 1, "the same watch, as an emoji");
    ok(&mut e, Command::SelectAll);
    ok(
        &mut e,
        Command::ApplyFormatting {
            range: None,
            attrs: TextAttrsPatch {
                font_family: Some("Noto Color Emoji".into()),
                ..super::mutation_signal_tests::no_attrs()
            },
        },
    );
    let digit = ("test-latin".to_string(), glyph_of(&e, "test-latin", '1'));
    assert!(painted(&e).contains(&digit));

    /* Beside an emoji a plain check mark is a picture only until the symbols
    face it still asks for is there. */
    let mut e = engine_typed("\u{1F600}");
    load_emoji(&mut e);
    assert_eq!(reported(&mut e), None);
    type_text(&mut e, "\u{2714}");
    assert_eq!(pictures(&e), 2);
    assert_eq!(reported(&mut e), Some(("\u{2714}".into(), String::new())));
    load_symbols(&mut e);
    assert_eq!(pictures(&e), 1);
    assert_eq!(reported(&mut e), None);
}
