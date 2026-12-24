//! Issues #1224 / #1222 — numbered headings and "Start at …", driven as the
//! menus and the keys drive them: one step, in a saved file and back, with
//! review mode on, whatever story is open.

use super::review_record_tests::{caret, check, done, open, parts, save, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{
    ErrorKind, HeaderFooterArea as Area, HeadingNumbering, HeadingNumbers, ListFormat,
    ListNumbering, ProtectionMode,
};
use format_docx::test_fixtures as fixtures;

fn numbers(word: &str, arabic_digits: bool) -> HeadingNumbers {
    HeadingNumbers {
        word: word.into(),
        arabic_digits,
    }
}

fn number(e: &mut Engine, numbers: Option<HeadingNumbers>) -> Event {
    apply(e, Command::SetHeadingNumbers { numbers })
}

/// One paragraph per letter, a digit is a heading of that level.
fn headings(levels: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_paragraphs(
        levels.chars().map(|c| format!("line {c}")),
    ));
    for (block, level) in (0..).zip(levels.chars()) {
        if level.is_ascii_digit() {
            style(&mut e, block, &format!("Heading{level}"));
        }
    }
    e
}

fn style(e: &mut Engine, block: u32, id: &str) {
    caret(e, block, 0);
    done(apply(
        e,
        Command::ApplyStyle {
            range: None,
            style_id: Some(id.into()),
        },
    ));
}

/// The markers of the body, `|` for none.
fn markers(e: &Engine) -> String {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(e.undo.stored().blocks.iter(), &mut |_, p| {
        out.push(p.resolved_marker.clone().unwrap_or_else(|| "|".into()));
    });
    out.join(" ")
}

fn style_at(e: &Engine, block: usize) -> String {
    let p = e.undo.stored().blocks[block].as_paragraph().expect("text");
    p.style_id.clone().unwrap_or_default()
}

/// What the headings show, and the number of the item at the caret.
fn shown(e: &mut Engine) -> (HeadingNumbering, Option<i32>) {
    match apply(e, Command::GetNumbering) {
        Event::Numbering {
            headings, number, ..
        } => (headings, number),
        other => panic!("{other:?}"),
    }
}

fn refused(evt: &Event, why: ErrorKind) -> bool {
    matches!(evt, Event::Error { kind: Some(kind), .. } if *kind == why)
}

fn tab(e: &mut Engine, shift: bool) {
    done(apply(e, Command::TabKey { shift }));
}

#[test]
fn numbered_headings_are_one_step_and_shown_as_chosen() {
    let mut e = headings("1t212");
    let depth = e.undo.depth();
    assert_eq!(shown(&mut e).0, HeadingNumbering::Off);
    for (at, (choice, want)) in (1..).zip([
        (numbers("", false), "1 | 1.1 2 2.1"),
        (numbers("Chapter", false), "Chapter 1 | 1.1 Chapter 2 2.1"),
        (numbers("الفصل", true), "الفصل ١ | ١.١ الفصل ٢ ٢.١"),
    ]) {
        done(number(&mut e, Some(choice.clone())));
        assert_eq!(markers(&e), want);
        let numbers = choice.clone();
        assert_eq!(shown(&mut e).0, HeadingNumbering::Own { numbers });
        assert_eq!(e.undo.depth(), depth + at);
        let revision = e.undo.revision();
        done(number(&mut e, Some(choice)));
        assert_eq!(e.undo.revision(), revision, "chosen already: no step");
    }
    /* A heading made now has its number. */
    style(&mut e, 1, "Heading3");
    assert_eq!(markers(&e), "الفصل ١ ١.١.١ ١.٢ الفصل ٢ ٢.١");
    done(apply(&mut e, Command::Undo));
    done(number(&mut e, None));
    assert_eq!(markers(&e), "| | | | |");
    assert_eq!(shown(&mut e).0, HeadingNumbering::Off);
    for before in [
        "الفصل ١ | ١.١ الفصل ٢ ٢.١",
        "Chapter 1 | 1.1 Chapter 2 2.1",
        "1 | 1.1 2 2.1",
        "| | | | |",
    ] {
        done(apply(&mut e, Command::Undo));
        assert_eq!(markers(&e), before);
    }
}

#[test]
fn a_word_nobody_can_write_is_refused() {
    let mut e = headings("12");
    let before = e.undo.revision();
    for word in ["x".repeat(29), "Part %1".into()] {
        let evt = number(&mut e, Some(numbers(&word, false)));
        assert!(refused(&evt, ErrorKind::InvalidArgument), "{word}: {evt:?}");
    }
    assert_eq!(e.undo.revision(), before);
    /* The white space around it is none of it. */
    done(number(
        &mut e,
        Some(numbers(&format!(" {} ", "x".repeat(28)), false)),
    ));
    assert_eq!(markers(&e), format!("{} 1 1.1", "x".repeat(28)));
    done(number(&mut e, Some(numbers("  ", false))));
    assert_eq!(markers(&e), "1 1.1");

    let edit = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let mut e = open(&fixtures::protected_docx(
        &super::review_record_tests::p("Text."),
        edit,
    ));
    let evt = number(&mut e, Some(numbers("", false)));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Tab in front of a numbered heading makes it one of the next level (Word
/// for the web, measured 2026-12-24), its first one too; behind its first
/// letter it is a tab.
#[test]
fn the_tab_key_gives_a_heading_the_next_level() {
    let mut e = headings("1121");
    done(number(&mut e, Some(numbers("", false))));
    assert_eq!(markers(&e), "1 2 2.1 3");
    let depth = e.undo.depth();
    caret(&mut e, 1, 0);
    tab(&mut e, false);
    assert_eq!(
        (markers(&e), style_at(&e, 1)),
        ("1 1.1 1.2 2".into(), "Heading2".into())
    );
    tab(&mut e, true);
    assert_eq!(
        (markers(&e), style_at(&e, 1)),
        ("1 2 2.1 3".into(), "Heading1".into())
    );
    assert_eq!(e.undo.depth(), depth + 2);
    caret(&mut e, 0, 0);
    tab(&mut e, false);
    assert_eq!(style_at(&e, 0), "Heading2");
    assert_eq!(style_at(&e, 2), "Heading2", "this one alone");
    caret(&mut e, 3, 2);
    tab(&mut e, false);
    assert_eq!(
        e.undo.stored().blocks[3].as_paragraph().expect("text").text,
        "li\tne 1"
    );
}

#[test]
fn a_saved_file_has_the_numbers_and_the_next_heading_too() {
    for (source, heading) in [
        (fixtures::lists_and_headings_docx(), None),
        (fixtures::styles_patch_docx(), None),
        (fixtures::rich_numbering_docx(), Some(3)),
    ] {
        let mut e = open(&source);
        if let Some(block) = heading {
            style(&mut e, block, "Heading1");
        }
        let before = parts(&save(&mut e));
        done(number(&mut e, Some(numbers("Chapter", false))));
        let numbered = markers(&e);
        assert!(numbered.contains("Chapter 1"), "{numbered}");
        let bytes = save(&mut e);
        let after = parts(&bytes);
        let numbering = &after["word/numbering.xml"];
        assert_eq!(numbering.matches("%1.%2.%3.%4.%5.%6.%7.%8.%9").count(), 1);
        for level in 1..=9 {
            let id = e
                .undo
                .current()
                .with_style_for(&format!("Heading{level}"))
                .1;
            let link = format!("<w:pStyle w:val=\"{id}\"/>");
            assert_eq!(numbering.matches(&link).count(), 1, "{link}");
        }
        for (name, part) in &before {
            let may_change = ["word/numbering.xml", "word/styles.xml", "word/document.xml"];
            let types = ["[Content_Types].xml", "word/_rels/document.xml.rels"];
            if !may_change.contains(&name.as_str()) && !types.contains(&name.as_str()) {
                assert_eq!(after.get(name), Some(part), "{name}");
            }
        }

        let mut again = open(&bytes);
        assert_eq!(markers(&again), numbered);
        let own = numbers("Chapter", false);
        assert_eq!(shown(&mut again).0, HeadingNumbering::Own { numbers: own });
        assert_eq!(parts(&save(&mut again)), after, "saved again");
        done(apply(&mut e, Command::Undo));
        assert_eq!(parts(&save(&mut e)), before, "undone");
    }
}

/// The styles of the document are asked by Word's name: `berschrift1` is a
/// Heading 1.
#[test]
fn a_heading_of_a_german_word_is_one() {
    let mut e = open(&fixtures::lists_and_headings_docx());
    let texts = markers(&e);
    done(number(&mut e, Some(numbers("", false))));
    let first = texts.replacen('|', "1", 1);
    assert_eq!(markers(&e), first, "the lists keep theirs");
    let doc = e.undo.current();
    assert!(!doc.styles.contains_key("Heading1"));
    assert!(doc.styles.contains_key("Heading2"));
}

#[test]
fn a_header_stays_open_and_has_its_headings_numbered() {
    let mut e = open(&fixtures::page_margins_docx(1440, 1440, 2, 2));
    style(&mut e, 0, "Heading1");
    let (page, area, slot) = (0, Area::Header, None);
    done(apply(
        &mut e,
        Command::EnterHeaderFooter { page, area, slot },
    ));
    let at = caret(&mut e, 1, 0);
    done(apply(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id: Some("Heading1".into()),
        },
    ));
    done(number(&mut e, Some(numbers("", false))));
    assert!(e.story_active());
    assert_eq!(e.selection.as_ref().expect("a caret").caret, at);
    let story = e.format_doc().expect("the header");
    let marker = |i: usize| story.blocks[i].as_paragraph()?.resolved_marker.clone();
    assert_eq!((marker(0), marker(1).as_deref()), (None, Some("1")));
    assert_eq!(shown(&mut e).1, Some(1));
    /* Another format for this one is the style's: the body has it too. */
    let format = bridge::ListFormat::Number {
        format: "upperRoman".into(),
        pattern: None,
        before: String::new(),
        after: ".".into(),
    };
    let range = None;
    done(apply(&mut e, Command::SetListFormat { range, format }));
    let of_the_body = markers(&e);
    assert!(of_the_body.starts_with("I. |"), "{of_the_body}");
    let now = parts(&save(&mut e));
    let again = open(&save(&mut e));
    assert_eq!(markers(&again), of_the_body);
    assert_eq!(now["word/header1.xml"].matches("<w:numPr>").count(), 0);
}

/// What a heading itself changes is recorded; its style is not, as when a
/// style is edited.
#[test]
fn a_level_key_is_recorded() {
    let mut e = headings("112");
    done(number(&mut e, Some(numbers("", false))));
    let source = save(&mut e);
    check(&source, &|e| {
        caret(e, 1, 0);
        tab(e, false);
    });
    check(&source, &|e| {
        caret(e, 0, 0);
        done(apply(
            e,
            Command::FormatSelection {
                op: bridge::SelectionFormat::IndentMore,
            },
        ));
    });
    let mut e = open(&source);
    track(&mut e, true);
    done(number(&mut e, None));
    assert!(e.undo.stored().revision_entries().is_empty());
    assert_eq!(markers(&e), "| | |");
}

fn start(e: &mut Engine, mode: ListNumbering) -> Event {
    apply(e, Command::SetListNumbering { at: None, mode })
}

#[test]
fn an_item_starts_at_any_number() {
    let mut e = open(&fixtures::shared_abstract_docx());
    let before = markers(&e);
    caret(&mut e, 2, 0);
    let had = shown(&mut e).1.expect("a number");
    let depth = e.undo.depth();
    done(start(&mut e, ListNumbering::StartAt { value: 40 }));
    assert_eq!(shown(&mut e).1, Some(40));
    let now = markers(&e);
    assert!(now.contains("40"), "{before} -> {now}");
    let first_two = |s: &str| s.split(' ').take(2).collect::<Vec<_>>().join(" ");
    assert_eq!(first_two(&now), first_two(&before));
    assert_eq!(e.undo.depth(), depth + 1);
    let revision = e.undo.revision();
    done(start(&mut e, ListNumbering::StartAt { value: 40 }));
    assert_eq!(e.undo.revision(), revision, "it is so already");
    for value in [32_768, u32::MAX] {
        let evt = start(&mut e, ListNumbering::StartAt { value });
        assert!(refused(&evt, ErrorKind::OutOfRange), "{evt:?}");
    }
    assert_eq!(e.undo.revision(), revision);
    let again = open(&save(&mut e));
    assert_eq!(markers(&again), now);
    done(start(&mut e, ListNumbering::StartAt { value: 0 }));
    assert_eq!(shown(&mut e).1, Some(0));
    done(apply(&mut e, Command::Undo));
    done(apply(&mut e, Command::Undo));
    assert_eq!((markers(&e), shown(&mut e).1), (before, Some(had)));

    check(&fixtures::shared_abstract_docx(), &|e| {
        caret(e, 2, 0);
        done(start(e, ListNumbering::StartAt { value: 7 }));
    });
    /* A bullet has no number, and no first one. */
    let mut e = headings("t");
    done(apply(
        &mut e,
        Command::ToggleList {
            range: None,
            kind: bridge::ListKind::Bullet,
        },
    ));
    assert_eq!(shown(&mut e).1, None);
    let revision = e.undo.revision();
    done(start(&mut e, ListNumbering::StartAt { value: 3 }));
    assert_eq!(e.undo.revision(), revision);
}

/// One numbered heading begins at a number of its own: "Chapter 3" is the
/// first of this file.
#[test]
fn a_numbered_heading_starts_at_any_number() {
    let mut e = headings("1212");
    done(number(&mut e, Some(numbers("Chapter", false))));
    caret(&mut e, 0, 0);
    done(start(&mut e, ListNumbering::StartAt { value: 3 }));
    assert_eq!(markers(&e), "Chapter 3 3.1 Chapter 4 4.1");
    let own = numbers("Chapter", false);
    assert_eq!(shown(&mut e).0, HeadingNumbering::Own { numbers: own });
    let again = open(&save(&mut e));
    assert_eq!(markers(&again), "Chapter 3 3.1 Chapter 4 4.1");
    caret(&mut e, 2, 0);
    tab(&mut e, false);
    assert_eq!(markers(&e), "Chapter 3 3.1 3.2 3.3");
}

/// Issue #1419 — a format chosen for a list the styles make changes the
/// styles, for every heading and on no record: a document that takes recorded
/// changes only keeps them. A list of its own is on the record.
#[test]
fn a_document_for_tracked_changes_keeps_the_numbers_of_its_styles() {
    let mut e = headings("112x");
    done(number(&mut e, Some(numbers("", false))));
    done(apply(
        &mut e,
        Command::ProtectDocument {
            mode: ProtectionMode::TrackedChanges,
            password: None,
            seal: None,
            withheld: false,
        },
    ));
    let roman = |e: &mut Engine, block: u32| {
        caret(e, block, 0);
        let format = ListFormat::Number {
            format: "upperRoman".into(),
            pattern: None,
            before: String::new(),
            after: ".".into(),
        };
        let range = None;
        apply(e, Command::SetListFormat { range, format })
    };
    let before = parts(&save(&mut e));
    assert_eq!(markers(&e), "1 2 2.1 |");
    let evt = roman(&mut e, 0);
    assert!(refused(&evt, ErrorKind::Protected), "{evt:?}");
    assert_eq!(markers(&e), "1 2 2.1 |");
    assert_eq!(before, parts(&save(&mut e)));

    done(roman(&mut e, 3));
    assert_eq!(markers(&e), "1 2 2.1 I.");
    let (password, proven) = (None, false);
    done(apply(&mut e, Command::StopProtection { password, proven }));
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_eq!(markers(&e), "1 2 2.1 |");
}
