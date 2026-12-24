//! Issues #1221 / #1223 — choosing the bullet, the number format or the
//! scheme of a list, driven as the menus drive it: over the live selection,
//! in every story, with review mode on, and what a menu shows as chosen.

use super::review_record_tests::{A4, caret, check, done, letter, open, p, parts, save};
use super::story_tab_tests::{apply, engine_with, header_table_engine};
use super::*;
use bridge::{Direction, HeaderFooterArea as Area, ListFormat, ListScheme};
use format_docx::test_fixtures as fixtures;

const DIGITS: &str = engine::ARABIC_DIGITS;

fn number(format: &str, before: &str, after: &str) -> ListFormat {
    let (format, pattern) = match format {
        "digits" => ("custom", Some(DIGITS.to_owned())),
        token => (token, None),
    };
    ListFormat::Number {
        format: format.into(),
        pattern,
        before: before.into(),
        after: after.into(),
    }
}

fn bullet(text: &str) -> ListFormat {
    ListFormat::Bullet { text: text.into() }
}

fn choose(e: &mut Engine, format: ListFormat) -> Event {
    apply(
        e,
        Command::SetListFormat {
            range: None,
            format,
        },
    )
}

fn select(e: &mut Engine, from: u32, to: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(from, 0),
        end: bpos_top(to, 1),
    };
    let caret = range.end.clone();
    done(apply(e, Command::SetSelection { range, caret }));
}

/// The markers of the story the selection is in, `|` for none.
fn markers(e: &Engine) -> String {
    let doc = e.format_doc().expect("the story");
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        out.push(p.resolved_marker.clone().unwrap_or_else(|| "|".into()));
    });
    out.join(" ")
}

fn lines(n: usize) -> Engine {
    engine_with(DocumentTree::from_paragraphs(
        (0..n).map(|i| format!("line {i}")),
    ))
}

/// What the menus show: the marker of the caret's item, its list's scheme.
fn chosen(e: &mut Engine) -> (Option<ListFormat>, Option<ListScheme>) {
    match apply(e, Command::GetNumbering) {
        Event::Numbering { marker, scheme, .. } => (marker, scheme),
        other => panic!("{other:?}"),
    }
}

/// The formats of the document the menus list.
fn used(e: &mut Engine) -> Vec<ListFormat> {
    match apply(e, Command::GetNumbering) {
        Event::Numbering { used, .. } => used.into_iter().map(|own| own.format).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_choice_is_one_step_and_shows_in_the_menu() {
    let mut e = lines(4);
    assert_eq!(chosen(&mut e), (None, None), "no list");
    select(&mut e, 0, 2);
    let depth = e.undo.depth();
    done(choose(&mut e, number("decimal", "", ")")));
    assert_eq!(markers(&e), "1) 2) 3) |");
    assert_eq!(e.undo.depth(), depth + 1);
    /* The caret alone changes the whole list. */
    caret(&mut e, 1, 2);
    for (format, shown) in [
        (number("decimal", "(", ")"), "(1) (2) (3) |"),
        (number("upperLetter", "", "."), "A. B. C. |"),
        (number("digits", "", "."), "١. ٢. ٣. |"),
        (number("arabicAlpha", "", " -"), "أ - ب - ت - |"),
        (number("arabicAbjad", "", "."), "أ. ب. ج. |"),
        (bullet("✓"), "✓ ✓ ✓ |"),
    ] {
        done(choose(&mut e, format.clone()));
        assert_eq!(markers(&e), shown);
        assert_eq!(chosen(&mut e), (Some(format.clone()), None));
        let revision = e.undo.revision();
        done(choose(&mut e, format));
        assert_eq!(e.undo.revision(), revision, "chosen already: no step");
    }
    for (scheme, shown) in [
        (ListScheme::Outline, "1. 2. 3. |"),
        (ListScheme::ArabicOutline, "١. ٢. ٣. |"),
        (ListScheme::Signs, "❖ ❖ ❖ |"),
    ] {
        done(choose(&mut e, ListFormat::Levels { scheme }));
        assert_eq!(markers(&e), shown);
        assert_eq!(chosen(&mut e).1, Some(scheme));
    }
    assert_eq!(e.undo.depth(), depth + 1 + 9);
    for _ in 0..9 {
        done(apply(&mut e, Command::Undo));
    }
    assert_eq!(markers(&e), "1) 2) 3) |");
    /* The next line goes on with the list. */
    caret(&mut e, 3, 0);
    done(choose(&mut e, number("decimal", "", ")")));
    assert_eq!(markers(&e), "1) 2) 3) 4)");
}

/// Word for the web (measured 2026-12-24): a selection, however small, takes
/// its items out into a list of their own; the rest counts on.
#[test]
fn a_selection_changes_its_items_alone() {
    let mut e = lines(4);
    select(&mut e, 0, 3);
    done(choose(&mut e, number("lowerLetter", "", ")")));
    let word = |e: &mut Engine, from: u32, to: u32| {
        let range = BridgeLogicalRange {
            start: bpos_top(from, 1),
            end: bpos_top(to, 3),
        };
        let caret = range.start.clone();
        done(apply(e, Command::SetSelection { range, caret }));
    };
    let roman = || number("upperRoman", "(", ")");
    word(&mut e, 1, 1);
    let depth = e.undo.depth();
    done(choose(&mut e, roman()));
    assert_eq!(markers(&e), "a) (I) b) c)");
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(chosen(&mut e).0, Some(roman()));
    assert_eq!(used(&mut e), [number("lowerLetter", "", ")"), roman()]);
    done(apply(&mut e, Command::Undo));
    assert_eq!(markers(&e), "a) b) c) d)");
    word(&mut e, 1, 2);
    done(choose(&mut e, roman()));
    assert_eq!(markers(&e), "a) (I) (II) b)");
    let mut again = open(&save(&mut e));
    assert_eq!(markers(&again), "a) (I) (II) b)");
    assert_eq!(used(&mut again), [number("lowerLetter", "", ")"), roman()]);
}

#[test]
fn a_format_nobody_can_write_is_refused() {
    let long = "x".repeat(32);
    let custom = |pattern: Option<&str>| ListFormat::Number {
        format: "custom".into(),
        pattern: pattern.map(str::to_owned),
        before: String::new(),
        after: ".".into(),
    };
    let mut e = lines(2);
    let before = e.undo.revision();
    for format in [
        bullet(""),
        bullet(" "),
        bullet(&long),
        number("decimal", "", &long),
        number("decimal", "%1", "."),
        number("decimal", "", ".%2"),
        number("nonsense", "", "."),
        number("bullet", "", "."),
        number("none", "", "."),
        custom(None),
        custom(Some("")),
        custom(Some(&"1".repeat(65))),
        ListFormat::Number {
            format: "decimal".into(),
            pattern: Some("1".into()),
            before: String::new(),
            after: String::new(),
        },
    ] {
        let evt = choose(&mut e, format.clone());
        assert!(
            matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::InvalidArgument),
                    ..
                }
            ),
            "{format:?}: {evt:?}"
        );
    }
    assert_eq!(e.undo.revision(), before);
    /* A percent sign is a sign like any other. */
    done(choose(&mut e, number("decimal", "", " %")));
    assert_eq!(markers(&e), "1 % |");
}

#[test]
fn a_list_in_cells_a_header_and_a_note() {
    let (mut e, _) = header_table_engine();
    let letters = || number("lowerLetter", "", ")");
    done(choose(&mut e, letters()));
    assert!(markers(&e).contains("a)"), "{}", markers(&e));
    done(choose(&mut e, bullet("–")));
    assert!(markers(&e).contains('–'), "{}", markers(&e));
    assert_eq!(chosen(&mut e).0, Some(bullet("–")));
    done(apply(&mut e, Command::Undo));
    assert!(markers(&e).contains("a)"));

    let mut e = open(&letter());
    let at = caret(&mut e, 0, 4);
    done(apply(&mut e, Command::InsertFootnote { at: Some(at) }));
    assert!(e.story_active());
    done(choose(&mut e, letters()));
    assert!(markers(&e).starts_with("a)"), "{}", markers(&e));
    done(apply(&mut e, Command::ExitHeaderFooter));
    assert_eq!(markers(&e), "| | |", "the body has none");
    let mut again = open(&save(&mut e));
    /* The part has the separators too. */
    let marker = {
        let mut notes = again.undo.current().footnote_stories.values();
        notes.find_map(|n| n.body[0].as_paragraph()?.resolved_marker.clone())
    };
    assert_eq!(marker.as_deref(), Some("a)"));
    assert_eq!(chosen(&mut again), (None, None));
}

/// Each choice is recorded, given back exactly by a rejection, and one step.
#[test]
fn a_choice_is_recorded_in_review_mode() {
    let source = fixtures::shared_abstract_docx();
    let outline = ListFormat::Levels {
        scheme: ListScheme::Outline,
    };
    for (block, format) in [
        (0, number("upperLetter", "", ")")),
        (4, number("digits", "", ".")),
        (11, bullet("➤")),
        (12, outline.clone()),
        /* The plain paragraph behind the lists. */
        (24, number("arabicAlpha", "", ".")),
    ] {
        check(&source, &|e| {
            caret(e, block, 1);
            done(choose(e, format.clone()));
        });
    }
    for source in [
        fixtures::rich_numbering_docx(),
        fixtures::web_numbering_docx(),
        letter(),
    ] {
        check(&source, &|e| {
            select(e, 0, 2);
            done(choose(e, outline.clone()));
        });
        check(&source, &|e| {
            select(e, 1, 1);
            done(choose(e, number("lowerLetter", "(", ")")));
        });
    }
    let header = fixtures::page_margins_docx(1440, 1440, 2, 2);
    check(&header, &|e| {
        let (page, area, slot) = (0, Area::Header, None);
        done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
        caret(e, 1, 3);
        done(choose(e, number("lowerRoman", "", ".")));
    });
}

/// The lists beside the changed one, and every byte of a part that changed
/// only by going back, stay.
#[test]
fn undoing_a_choice_leaves_the_file_as_it_was() {
    for source in [
        fixtures::rich_numbering_docx(),
        fixtures::web_numbering_docx(),
        fixtures::list_style_link_docx(),
    ] {
        let mut e = open(&source);
        let before = parts(&save(&mut e));
        caret(&mut e, 0, 0);
        done(choose(&mut e, number("decimal", "", " -")));
        assert_ne!(before, parts(&save(&mut e)));
        done(apply(&mut e, Command::Undo));
        assert_eq!(before, parts(&save(&mut e)));
    }
}

/// "Only tracked changes" lets nobody change a list without a record, and a
/// document for reading refuses.
#[test]
fn a_protected_document_refuses() {
    let edit = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let mut e = open(&fixtures::protected_docx(&p("Text."), edit));
    let evt = choose(&mut e, bullet("•"));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(markers(&e), "|");
}

/// An Arabic list: the number at the right of its text, the text indented
/// from the right, in every Arabic format.
#[test]
fn an_arabic_number_stands_right_of_its_text() {
    let text = "\u{0633}\u{0637}\u{0631}";
    for (format, shown) in [
        (number("arabicAlpha", "", "."), "أ."),
        (number("arabicAlpha", "", " -"), "أ -"),
        (number("arabicAbjad", "", "."), "أ."),
        (number("digits", "", "."), "١."),
    ] {
        let mut e = engine_with(DocumentTree::from_paragraphs([text.to_owned()]));
        let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
        let amiri = LoadedFont::parse("amiri".into(), amiri).expect("Amiri");
        e.fonts.insert("amiri".into(), Arc::new(amiri));
        let direction = Direction::Rtl;
        let turn = Command::SetParagraphDirection {
            range: None,
            direction,
        };
        done(apply(&mut e, turn));
        done(choose(&mut e, format));
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
        let marker = p.marker.as_ref().expect("a number");
        assert_eq!(marker.text, shown);
        let line = &p.lines[0];
        let (text_end, number_at) = (line.origin.x + line.width, marker.line.origin.x);
        assert!(number_at >= text_end, "{shown}: {number_at} < {text_end}");
        let start = p.size.width - twips_to_layout_px(720, 1.0);
        assert!(
            (start - text_end).abs() < 0.5,
            "{shown}: {start} {text_end}"
        );
        /* The next item is the next letter or digit. */
        caret(&mut e, 0, text.len() as u32);
        done(apply(&mut e, Command::SplitParagraph { at: None }));
        let second = markers(&e);
        assert!(
            second.ends_with(['.', '-']) && second.starts_with(shown),
            "{second}"
        );
    }
}

/// A session recovered from its journal has the choice, `None` for the live
/// selection included.
#[test]
fn a_recovered_session_has_the_choice() {
    let bytes = fixtures::settings_docx(&(p("One.") + &p("Two.")), A4, "", "");
    let mut live = open(&bytes);
    let at = caret(&mut live, 1, 0);
    let choice = Command::SetListFormat {
        range: None,
        format: number("digits", "", "."),
    };
    let moved = Command::SetSelection {
        range: BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    };
    done(apply(&mut live, choice.clone()));
    assert_eq!(markers(&live), "| ١.");
    let log_tail = vec![
        Command::LoadDocx { bytes },
        live.journal_entry_for(&moved, true),
        live.journal_entry_for(&choice, true),
    ];
    let mut again = lines(1);
    let evt = apply(
        &mut again,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(
        matches!(
            evt,
            Event::Recovered {
                refused_commands: 0,
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(markers(&again), "| ١.");
}
