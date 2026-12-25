//! Issue #731 — a paragraph's direction is a PROPERTY (`<w:bidi>`), never
//! inferred from its text when it is read or laid out: Word for the web
//! (the behaviour reference) shows a paragraph whose style chain declares
//! no `<w:bidi>` left to right whatever script it holds. Auto-direction is
//! a WRITE-time decision instead (`typed_text_direction`): text typed —
//! or pasted, or committed by an IME — into a paragraph that holds no text
//! and has no direction of its own makes it EXPLICITLY right to left when
//! its first strong character is, in the same undo step, so the saved
//! `.docx` carries `<w:bidi/>` and reopens (in Word too) identically.
//! The typing half is the OWNER's decision (2026-12-23): Google Docs'
//! behaviour for Arabic typists — Word for the web itself would leave the
//! typed paragraph LTR — written as `<w:bidi/>` so Word shows the same
//! thing. Both halves are pinned here: a Word-authored Arabic paragraph
//! without `<w:bidi>` opens LTR; Arabic typed into an empty paragraph is
//! RTL and saves `<w:bidi/>`.
//!
//! Driven through real `Command`s on `Engine::new_headless`, the shell's
//! own boot config (`fuzz-native`).

use super::*;

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath::top(idx)
}

fn pos(path: BridgeBlockPath, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos { path, offset }
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn place(e: &mut Engine, at: BridgeLogicalPos) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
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

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::new());
    let evt = e.apply_sync(Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

/// The shell's fresh document (`RenderPage { text: "" }`), caret in its
/// one empty paragraph.
fn new_document() -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    place(&mut e, pos(top(0), 0));
    e
}

fn own_direction(e: &Engine, path: &BridgeBlockPath) -> Option<engine::TextDirection> {
    e.undo
        .current()
        .paragraph_at_path(&bridge_to_engine_path(path.clone()))
        .expect("paragraph")
        .props
        .direction
}

fn a11y_dirs(e: &Engine) -> Vec<Direction> {
    e.build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            A11yNode::Paragraph(p) => Some(p.resolved_direction),
            _ => None,
        })
        .collect()
}

fn layout_dirs(e: &Engine) -> Vec<ShapingDirection> {
    /* `true`: a live IME composition is spliced in, as painted. */
    let (pages, _, _, _) = e.build_pages(e.scale(), true, None).expect("layout");
    pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .filter_map(|b| b.as_paragraph().map(|p| p.direction))
        .collect()
}

/// The saved main part, straight out of the zip.
fn document_xml(bytes: &[u8]) -> String {
    let reader = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("document.xml");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut part, &mut out).expect("utf-8");
    out
}

/// The `<w:p>` of the issue, verbatim as Word for the web saved it: a
/// `Normal` paragraph (Normal declares no `<w:bidi>`) holding one
/// `<w:rtl/>` Arabic run that ends in digits.
const ISSUE_PARAGRAPH: &str = "<w:p><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr>\
<w:r><w:rPr><w:rtl w:val=\"1\"/></w:rPr><w:t>مرحبا بالعالم هذا نص عربي 123</w:t></w:r></w:p>";

const NORMAL_STYLE: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" \
w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>";

fn issue_docx() -> Vec<u8> {
    format_docx::test_fixtures::package_with_styles(ISSUE_PARAGRAPH, "", NORMAL_STYLE)
}

/// The issue's paragraph opens LEFT TO RIGHT everywhere the editor asks —
/// layout, the caret / toolbar read-back, the a11y mirror — and stays so
/// when the user types into it (it already holds text) and across a
/// save + reopen.
#[test]
fn a_word_paragraph_without_bidi_opens_ltr_whatever_its_script() {
    let mut e = open(issue_docx());
    assert_eq!(own_direction(&e, &top(0)), None, "the file declares none");
    assert_eq!(e.paragraph_direction_at(&top(0)), ShapingDirection::Ltr);
    assert_eq!(layout_dirs(&e), vec![ShapingDirection::Ltr]);
    assert_eq!(a11y_dirs(&e), vec![Direction::Ltr]);
    let Event::SelectionChanged {
        paragraph_direction,
        ..
    } = ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: pos(top(0), 0),
                end: pos(top(0), 0),
            },
            caret: pos(top(0), 0),
        },
    )
    else {
        panic!("SetSelection");
    };
    assert_eq!(paragraph_direction, Some(Direction::Ltr), "the toolbar");

    /* A paragraph that holds text is never flipped by typing into it. */
    type_text(&mut e, "عربي ");
    assert_eq!(own_direction(&e, &top(0)), None);
    assert_eq!(e.paragraph_direction_at(&top(0)), ShapingDirection::Ltr);

    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("SaveDocx");
    };
    assert!(
        !document_xml(&bytes).contains("<w:bidi"),
        "nothing to write: the paragraph stays as Word made it"
    );
    let reopened = open(bytes);
    assert_eq!(layout_dirs(&reopened), vec![ShapingDirection::Ltr]);
}

/// Typing Arabic into the empty paragraph of a new document makes it an
/// explicitly RTL paragraph — in the same undo step as the text — and the
/// saved package carries `<w:bidi/>`, so it reopens with identical
/// geometry.
#[test]
fn arabic_typed_into_a_new_documents_empty_paragraph_is_rtl_and_saves_bidi() {
    let mut e = new_document();
    assert_eq!(e.paragraph_direction_at(&top(0)), ShapingDirection::Ltr);
    let depth = e.undo.depth();
    type_text(&mut e, "مرحبا بالعالم");
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Rtl));
    let p = e.undo.current().nth_paragraph(0).unwrap();
    assert_eq!(
        p.direct_overrides.direction,
        Some(engine::TextDirection::Rtl),
        "a DIRECT override: ApplyStyle keeps it, the writer emits it"
    );
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    assert_eq!(layout_dirs(&e), vec![ShapingDirection::Rtl]);
    assert_eq!(a11y_dirs(&e), vec![Direction::Rtl]);

    type_text(&mut e, " 2026 Latin");
    let (typed, ..) = e.build_pages(1.0, false, None).expect("layout");

    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("SaveDocx");
    };
    assert!(
        document_xml(&bytes).contains("<w:bidi/>"),
        "{}",
        document_xml(&bytes)
    );
    let reopened = open(bytes);
    assert_eq!(
        own_direction(&reopened, &top(0)),
        Some(engine::TextDirection::Rtl)
    );
    let (again, ..) = reopened.build_pages(1.0, false, None).expect("layout");
    assert_eq!(
        layout::geometry_fingerprint(&again),
        layout::geometry_fingerprint(&typed),
        "typed -> SaveDocx -> reopen changed the geometry"
    );

    /* Undo takes the direction back with the text. */
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(e.undo.current().nth_paragraph(0).unwrap().text, "");
    assert_eq!(own_direction(&e, &top(0)), None);
}

/// Enter after an RTL paragraph keeps RTL (the new paragraph copies the
/// direction), and Latin typed there does not flip it back.
#[test]
fn enter_after_an_rtl_paragraph_keeps_rtl() {
    let mut e = new_document();
    type_text(&mut e, "مرحبا");
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.selection.as_ref().unwrap().caret, pos(top(1), 0));
    assert_eq!(own_direction(&e, &top(1)), Some(engine::TextDirection::Rtl));
    type_text(&mut e, "Latin text");
    assert_eq!(e.paragraph_direction_at(&top(1)), ShapingDirection::Rtl);
    assert_eq!(a11y_dirs(&e), vec![Direction::Rtl, Direction::Rtl]);
}

/// Latin typed first decides nothing (the paragraph keeps the document
/// default); Arabic typed after it lands in a paragraph that holds text,
/// so the paragraph stays LTR — one keystroke at a time or in one insert.
#[test]
fn latin_then_arabic_in_an_empty_paragraph_stays_ltr() {
    let mut e = new_document();
    type_text(&mut e, "Hello ");
    type_text(&mut e, "مرحبا");
    assert_eq!(own_direction(&e, &top(0)), None);
    assert_eq!(e.paragraph_direction_at(&top(0)), ShapingDirection::Ltr);

    let mut e = new_document();
    type_text(&mut e, "Hello مرحبا");
    assert_eq!(own_direction(&e, &top(0)), None);
    assert_eq!(layout_dirs(&e), vec![ShapingDirection::Ltr]);

    /* Neutral characters typed first decide nothing either. */
    let mut e = new_document();
    type_text(&mut e, "123 ");
    assert_eq!(own_direction(&e, &top(0)), None);
}

/// An explicit direction is never overridden: a paragraph made LTR on the
/// toolbar stays LTR when Arabic is typed into it.
#[test]
fn an_explicit_direction_is_never_auto_flipped() {
    let mut e = new_document();
    ok(
        &mut e,
        Command::SetParagraphDirection {
            range: Some(BridgeLogicalRange {
                start: pos(top(0), 0),
                end: pos(top(0), 0),
            }),
            direction: Direction::Ltr,
        },
    );
    type_text(&mut e, "مرحبا");
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Ltr));
    assert_eq!(e.paragraph_direction_at(&top(0)), ShapingDirection::Ltr);
}

/// The IME door: the composition PREVIEWS in the direction its commit
/// gives the paragraph, and the commit stamps it.
#[test]
fn an_ime_commit_into_an_empty_paragraph_sets_rtl_and_previews_it() {
    let mut e = new_document();
    ok(&mut e, Command::BeginComposition { at: None });
    ok(
        &mut e,
        Command::UpdateComposition {
            text: "مرحبا".into(),
            target_range: None,
        },
    );
    assert_eq!(own_direction(&e, &top(0)), None, "nothing committed yet");
    assert_eq!(
        layout_dirs(&e),
        vec![ShapingDirection::Rtl],
        "the preview lays out as the commit will"
    );
    ok(&mut e, Command::EndComposition { commit: true });
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Rtl));
}

/// Issue #571 x #731 — a composition that REPLACES a selection lands in
/// the paragraph the replacement leaves: composing Arabic over a whole
/// Latin paragraph previews and commits it RTL (the paragraph holds no
/// text once the selection is taken out).
#[test]
fn an_ime_composition_over_a_whole_paragraph_previews_and_commits_rtl() {
    let mut e = new_document();
    type_text(&mut e, "Hello");
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: pos(top(0), 0),
                end: pos(top(0), 5),
            },
            caret: pos(top(0), 5),
        },
    );
    ok(&mut e, Command::BeginComposition { at: None });
    ok(
        &mut e,
        Command::UpdateComposition {
            text: "مرحبا".into(),
            target_range: None,
        },
    );
    assert_eq!(layout_dirs(&e), vec![ShapingDirection::Rtl], "the preview");
    ok(&mut e, Command::EndComposition { commit: true });
    assert_eq!(e.undo.current().nth_paragraph(0).unwrap().text, "مرحبا");
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Rtl));
}

/// The paste doors: a one-line paste is typing; a multi-line one decides
/// each line's paragraph as if typed with Enter between the lines; an
/// HTML paste decides the paragraph it lands in.
#[test]
fn pastes_into_empty_paragraphs_decide_like_typing() {
    let mut e = new_document();
    ok(
        &mut e,
        Command::PastePlain {
            text: "مرحبا".into(),
        },
    );
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Rtl));

    /* "Hello|" then "\nمرحبا\nworld": the Latin paragraph keeps no
    direction; the Arabic line lands in an empty paragraph (RTL), and
    Enter after it keeps RTL for "world". */
    let mut e = new_document();
    type_text(&mut e, "Hello");
    ok(
        &mut e,
        Command::PastePlain {
            text: "\nمرحبا\nworld".into(),
        },
    );
    let doc = e.undo.current();
    let texts: Vec<&str> = (0..3)
        .map(|i| doc.nth_paragraph(i).unwrap().text.as_str())
        .collect();
    assert_eq!(texts, ["Hello", "مرحبا", "world"]);
    assert_eq!(
        (0..3)
            .map(|i| own_direction(&e, &top(i)))
            .collect::<Vec<_>>(),
        vec![
            None,
            Some(engine::TextDirection::Rtl),
            Some(engine::TextDirection::Rtl)
        ]
    );

    /* A paste in the MIDDLE of a paragraph: every line lands in front of
    the paragraph's tail (it holds text), so nothing flips. */
    let mut e = new_document();
    type_text(&mut e, "ab");
    place(&mut e, pos(top(0), 1));
    ok(
        &mut e,
        Command::PastePlain {
            text: "\nمرحبا".into(),
        },
    );
    assert_eq!(own_direction(&e, &top(1)), None);

    let mut e = new_document();
    ok(
        &mut e,
        Command::PasteHtml {
            html: "<p>مرحبا بالعالم</p>".into(),
            media: Vec::new(),
        },
    );
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Rtl));
}

/// Stories take the same rule: Arabic typed into a fresh header's empty
/// paragraph makes it RTL.
#[test]
fn arabic_typed_into_an_empty_header_paragraph_is_rtl() {
    let mut e = new_document();
    type_text(&mut e, "Body");
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    type_text(&mut e, "مرحبا");
    let caret = e.selection.as_ref().unwrap().caret.clone();
    assert_eq!(e.paragraph_direction_at(&caret.path), ShapingDirection::Rtl);
    let own = e
        .story_doc()
        .and_then(|d| {
            d.paragraph_at_path(&bridge_to_engine_path(caret.path.clone()))
                .map(|p| p.props.direction)
        })
        .flatten();
    assert_eq!(own, Some(engine::TextDirection::Rtl));
}

/// The rule's emptiness test: what is read in no direction of its own is no
/// text (issue #1245), and so are inline objects (a note body's self-mark, a
/// picture).
#[test]
fn only_a_letter_counts_as_text() {
    for none in [
        "",
        "\u{FFFC} ",
        " \t",
        "1",
        "٢٥ ",
        "24/12/2026",
        "(«\"-",
        "50%",
    ] {
        assert!(holds_no_text(none), "{none:?}");
    }
    for some in ["a", "1a", "(م", "é", "שלום"] {
        assert!(!holds_no_text(some), "{some:?}");
    }
    assert_eq!(
        typed_text_direction(true, None, "  مرحبا"),
        Some(engine::TextDirection::Rtl)
    );
    assert_eq!(typed_text_direction(true, None, "Latin مرحبا"), None);
    assert_eq!(typed_text_direction(false, None, "مرحبا"), None);
    assert_eq!(
        typed_text_direction(true, Some(engine::TextDirection::Ltr), "مرحبا"),
        None
    );
}

/// Issue #1245 — a bracket, a quotation mark, a number or a list's sign in
/// front of the first letter decides nothing: the letter does, and what stood
/// there goes to the right with it.
#[test]
fn a_line_that_begins_with_a_sign_or_a_number_follows_its_first_letter() {
    let paragraph = |e: &Engine| e.undo.current().nth_paragraph(0).unwrap().clone();
    for text in [
        "(ملاحظة) نص",
        "«اقتباس» نص",
        "\"قول\" هنا",
        "1. بند",
        "- نقطة",
        "24/12/2026 تاريخ",
        "٢٥ ريالا",
        "50% من الناس",
    ] {
        let mut whole = new_document();
        type_text(&mut whole, text);
        let mut letters = new_document();
        let depth = letters.undo.depth();
        for c in text.chars() {
            type_text(&mut letters, &c.to_string());
        }
        for e in [&whole, &letters] {
            assert_eq!(
                own_direction(e, &top(0)),
                Some(engine::TextDirection::Rtl),
                "{text}"
            );
            assert_eq!(layout_dirs(e), [ShapingDirection::Rtl], "{text}");
            assert_eq!(a11y_dirs(e), [Direction::Rtl], "{text}");
        }
        /* The same runs too, so the same order on the line. */
        let (a, b) = (paragraph(&whole), paragraph(&letters));
        assert_eq!((&a.text, &a.spans), (&b.text, &b.spans), "{text}");
        assert_eq!(letters.undo.depth(), depth + 1, "one burst of typing");
        ok(&mut letters, Command::Undo);
        assert_eq!(own_direction(&letters, &top(0)), None, "{text}");
    }
    for text in ["(note) نص", "1. item نص", "24/12/2026", "٢٥"] {
        let mut e = new_document();
        for c in text.chars() {
            type_text(&mut e, &c.to_string());
        }
        assert_eq!(own_direction(&e, &top(0)), None, "{text}");
    }
}

/// The same at the other doors: what is composed or pasted behind a number, a
/// line that begins with one, a sign in review mode; a direction somebody chose
/// stays.
#[test]
fn a_number_decides_nothing_at_any_door() {
    let rtl = Some(engine::TextDirection::Rtl);
    let compose = Command::UpdateComposition {
        text: "بند".into(),
        target_range: None,
    };
    let mut e = new_document();
    type_text(&mut e, "1. ");
    ok(&mut e, Command::BeginComposition { at: None });
    ok(&mut e, compose);
    assert_eq!(layout_dirs(&e), [ShapingDirection::Rtl], "the preview");
    ok(&mut e, Command::EndComposition { commit: true });
    assert_eq!(own_direction(&e, &top(0)), rtl);

    let mut e = new_document();
    type_text(&mut e, "1");
    let text = ". بند\n2. item\n(3".into();
    ok(&mut e, Command::PastePlain { text });
    let own: Vec<_> = (0..3).map(|i| own_direction(&e, &top(i))).collect();
    assert_eq!(own, [rtl, rtl, rtl], "as typed with Enter between");

    let mut e = new_document();
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    type_text(&mut e, "(");
    type_text(&mut e, "م");
    assert_eq!(own_direction(&e, &top(0)), rtl);

    let mut e = new_document();
    let direction = Direction::Ltr;
    ok(
        &mut e,
        Command::SetParagraphDirection {
            range: None,
            direction,
        },
    );
    type_text(&mut e, "1. ");
    type_text(&mut e, "بند");
    assert_eq!(own_direction(&e, &top(0)), Some(engine::TextDirection::Ltr));
}
