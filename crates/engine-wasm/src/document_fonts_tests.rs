//! Issue #1306 — the fonts inside a document: there with it, in a recovery
//! too, gone with it, and for the text that names them alone.

use crate::style_faces_tests::{drawn, editor, face, fonts, load, ok, open, run, type_text};
use crate::*;
use bridge::{FontRefusal, FormattingToggle, RefusedFont};
use format_docx::test_fixtures::{docx_with_body, embedded_font_docx, embedded_fonts_docx};
use text_pipeline::test_fonts::{patched, remapped, restyled, widened};

const SANS: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
const REGULAR: &str = "embedRegular";

/// A font nobody has: the letters of a shipped one, wider.
fn house() -> Vec<u8> {
    widened(SANS, 1300)
}

fn told(e: &mut Engine) -> Option<(Vec<String>, Vec<RefusedFont>)> {
    match e.document_fonts_event()? {
        Event::DocumentFonts { families, refused } => Some((families, refused)),
        other => panic!("{other:?}"),
    }
}

/// The families the shell is asked for. Not Calibri, which the fixture's own
/// defaults name.
fn asked(e: &mut Engine) -> Vec<String> {
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs { mut families, .. }) => {
            families.retain(|f| !f.eq_ignore_ascii_case("calibri"));
            families
        }
        Some(other) => panic!("{other:?}"),
        None => Vec::new(),
    }
}

fn own_faces(e: &Engine) -> Vec<&str> {
    let mut ids: Vec<&str> = e.fonts.keys().map(String::as_str).collect();
    ids.retain(|id| id.starts_with("doc:"));
    ids.sort_unstable();
    ids
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn paragraph(runs: &str) -> String {
    format!("<w:p>{runs}</w:p>")
}

#[test]
fn text_that_names_a_font_of_the_document_is_drawn_with_it() {
    let bold = restyled(&house(), 700, false);
    let body = paragraph(
        &(run(&fonts("House &amp; Co"), "Hamburg ") + &run(&fonts("Liberation Sans"), "plain")),
    );
    let mut e = editor(DocumentTree::from_text(""));
    open(
        &mut e,
        embedded_fonts_docx(
            &[
                ("House &amp; Co", REGULAR, &house()),
                ("House &amp; Co", "embedBold", &bold),
            ],
            &body,
        ),
    );
    assert_eq!(told(&mut e), Some((names(&["House & Co"]), vec![])));
    assert_eq!(told(&mut e), None, "once");
    assert_eq!(asked(&mut e), [""; 0]);
    assert_eq!(
        drawn(&e),
        [
            face("doc:House & Co", false, false),
            face("liberation", false, false)
        ]
    );
    ok(&mut e, Command::SelectAll);
    ok(
        &mut e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Bold,
            underline_style: None,
        },
    );
    assert_eq!(
        drawn(&e),
        [
            face("doc:House & Co:bold", false, false),
            face("liberation", true, false)
        ]
    );

    /* What the font box shows is the name, never the id of the file. */
    let caret = bpos_top(0, 2);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    let evt = ok(&mut e, Command::SetSelection { range, caret });
    let Event::SelectionChanged {
        resolved_font_latin,
        attrs_at_caret,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert_eq!(resolved_font_latin, "House & Co");
    assert_eq!(attrs_at_caret.font_family, "house-&-co");
}

/// Such a file often holds only the letters the document used when it was
/// written: the others come from the family's substitute, letter by letter,
/// and the shell hears the family, for it may have the whole font.
#[test]
fn a_letter_the_file_lacks_comes_from_the_substitute() {
    let part = remapped(&house(), &[('b', 'b'), ('c', 'c')]);
    let mut e = editor(DocumentTree::from_text(""));
    open(
        &mut e,
        embedded_font_docx("Times New Roman", &part, "bcabc"),
    );
    let own = || face("doc:Times New Roman", false, false);
    assert_eq!(
        drawn(&e),
        [own(), face("liberation-serif", false, false), own()]
    );
    assert_eq!(asked(&mut e), ["Times New Roman"]);
    /* The whole font, once somebody has it, draws all of it. */
    load(&mut e, "times-new-roman", "LiberationSerif-Regular");
    assert_eq!(drawn(&e), [face("times-new-roman", false, false)]);
}

#[test]
fn the_next_document_does_not_have_them() {
    let mut e = editor(DocumentTree::from_text(""));
    let house_text = docx_with_body(&paragraph(&run(&fonts("House"), "text")));
    open(&mut e, embedded_font_docx("House", &house(), "text"));
    assert_eq!(own_faces(&e), ["doc:House"]);
    open(&mut e, house_text.clone());
    assert_eq!(told(&mut e), Some((vec![], vec![])));
    assert_eq!(own_faces(&e), [""; 0]);
    assert_eq!(drawn(&e), [face("liberation", false, false)]);

    /* Two documents with a font of one name each have their own. */
    let widths = |e: &Engine| {
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        layout::geometry_fingerprint(&pages)
    };
    open(&mut e, embedded_font_docx("House", &house(), "text"));
    let wide = widths(&e);
    open(&mut e, embedded_font_docx("House", SANS, "text"));
    assert_eq!(told(&mut e), Some((names(&["House"]), vec![])));
    assert_ne!(widths(&e), wide);
    open(&mut e, embedded_font_docx("House", &house(), "text"));
    assert_eq!(widths(&e), wide);
    ok(&mut e, Command::CloseDocument { defaults: None });
    assert_eq!(own_faces(&e), [""; 0]);
}

/// The worker that comes after a crash gets the document before the shell has
/// loaded one font: its own are there with it, from a snapshot and from the
/// journal alike.
#[test]
fn a_recovery_has_them_before_the_first_layout() {
    let bytes = embedded_font_docx("House", &house(), "Letters");
    let mut live = editor(DocumentTree::from_text(""));
    open(&mut live, bytes.clone());
    type_text(&mut live, "More ");
    let evt = ok(
        &mut live,
        Command::Snapshot {
            seq: None,
            detach_package: Some(true),
            known_package_hash: None,
            detach_parts: None,
        },
    );
    let Event::Snapshot {
        bytes: kept,
        package,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    assert!(package.is_some());
    let opened = Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    };
    let typed = Command::InsertText {
        at: Some(bpos_top(0, 0)),
        text: "More ".into(),
    };
    for (snapshot, package, log_tail) in [
        (kept, package, vec![]),
        (Vec::new(), None, vec![opened, typed]),
    ] {
        let mut back = editor(DocumentTree::from_text(""));
        ok(
            &mut back,
            Command::Recover {
                snapshot,
                log_tail,
                renderer_downgrade: None,
                package,
            },
        );
        assert_eq!(own_faces(&back), ["doc:House"]);
        assert!(!back.has_faces(), "the editor's own come later");
        assert_eq!(told(&mut back), Some((names(&["House"]), vec![])));
        back.fonts.extend(live.fonts.clone());
        back.layout_cfg = live.layout_cfg.clone();
        assert_eq!(drawn(&back), drawn(&live));
    }
}

#[test]
fn a_font_that_is_damaged_or_may_not_travel_is_told_and_not_used() {
    /* fsType 2: "Restricted licence embedding". */
    let locked = patched(SANS, b"OS/2", 8, &2u16.to_be_bytes());
    let body = paragraph(&(run(&fonts("Locked"), "one ") + &run(&fonts("Broken"), "two")));
    let mut e = editor(DocumentTree::from_text(""));
    open(
        &mut e,
        embedded_fonts_docx(
            &[
                ("Locked", REGULAR, &locked),
                ("Broken", REGULAR, b"this is no font"),
                ("Broken", "embedBold", &SANS[..900]),
                ("House", REGULAR, &house()),
            ],
            &body,
        ),
    );
    let refused = |family: &str, reason| RefusedFont {
        family: family.into(),
        reason,
    };
    assert_eq!(
        told(&mut e),
        Some((
            names(&["House"]),
            vec![
                refused("Locked", FontRefusal::Restricted),
                refused("Broken", FontRefusal::Unreadable),
            ]
        ))
    );
    assert_eq!(drawn(&e), [face("liberation", false, false)]);
    let mut wanted = asked(&mut e);
    wanted.sort_unstable();
    assert_eq!(wanted, ["Broken", "Locked"], "another file may do");
}

/// Issue #907 — the shell offers this computer's fonts for letters whose
/// stand-in has other widths. Not for a paragraph mark or a space, nor for
/// Latin letters in Arial, but for its Arabic ones.
#[test]
fn a_document_names_the_fonts_that_are_drawn_in_other_widths() {
    let mut e = editor(DocumentTree::from_text(""));
    let mut replaced = |runs: &str| {
        open(&mut e, docx_with_body(&paragraph(runs)));
        match e.missing_glyphs_event() {
            Some(Event::MissingGlyphs {
                families, replaced, ..
            }) => {
                assert!(
                    replaced.iter().all(|f| families.contains(f)),
                    "{families:?}"
                );
                replaced
            }
            None => Vec::new(),
            other => panic!("{other:?}"),
        }
    };
    let arabic = "\u{645}\u{633}\u{648}\u{62f}\u{629}";
    for (family, text, want) in [
        ("Nobody Has It", "word", vec!["nobody-has-it"]),
        ("Nobody Has It", " ", vec![]),
        ("Liberation Serif", "word", vec![]),
        ("Arial", "word", vec![]),
        ("Arial", arabic, vec!["arial"]),
    ] {
        assert_eq!(
            replaced(&run(&fonts(family), text)),
            want,
            "{family}: {text}"
        );
    }
}
