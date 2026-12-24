//! Issue #1345 — values for Latin text and others for complex scripts in one
//! command are ONE change: one undo step, one record in review mode, one thing
//! to refuse, and what is typed next gets both.

use super::review_record_tests::{assert_same_package, check, open, parts, save};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{FontSlot, TextEffectsPatch};
use format_docx::test_fixtures::docx_with_styles;

const MIXED: &str = "Report تقرير";

fn page() -> Vec<u8> {
    let body = format!("<w:p><w:r><w:t>{MIXED}</w:t></w:r></w:p>");
    let styles = "<w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>\
         <w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults>";
    docx_with_styles(&body, styles)
}

fn patch(slot: FontSlot, family: Option<&str>, size: f32) -> TextAttrsPatch {
    TextAttrsPatch {
        font_family: family.map(str::to_owned),
        font_size: Some(size),
        font_slot: Some(slot),
        ..Default::default()
    }
}

/// What OK of the Font dialog sends.
fn both_sets() -> Command {
    let mut latin = patch(FontSlot::Latin, Some("Georgia"), 20.0);
    latin.effects = Some(TextEffectsPatch {
        spacing_pt: Some(1.0),
        ..Default::default()
    });
    let mut complex = patch(FontSlot::ComplexScript, Some("Amiri"), 22.0);
    complex.bold = Some(true);
    let patches = vec![latin, complex];
    Command::ApplyFormattingPatches { patches }
}

/// The run properties of the saved text that holds `text`.
#[track_caller]
fn format_of(e: &mut Engine, text: &str) -> String {
    let parts = parts(&save(e));
    let xml = &parts["word/document.xml"];
    let at = xml.find(text).expect("the text");
    let run = xml[..at].rfind("<w:r>").expect("its run");
    let (_, props) = xml[run..at].split_once("<w:rPr>").unwrap_or_default();
    props
        .split("</w:rPr>")
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn values_for_two_script_sets_are_one_step_to_undo() {
    let mut e = open(&page());
    let before = parts(&save(&mut e));
    apply(&mut e, Command::SelectAll);
    apply(&mut e, both_sets());
    assert!(e.undo.can_undo());
    let steps = e.undo.depth();
    for text in ["Report", "تقرير"] {
        let says = format_of(&mut e, text);
        for part in [
            "w:ascii=\"Georgia\"",
            "w:cs=\"Amiri\"",
            "<w:bCs/>",
            "<w:spacing w:val=\"20\"/>",
            "<w:sz w:val=\"40\"/>",
            "<w:szCs w:val=\"44\"/>",
        ] {
            assert!(says.contains(part), "{text}: {part} in {says}");
        }
        assert!(!says.contains("<w:b/>"), "{text}: {says}");
    }
    /* The same once more changes nothing. */
    apply(&mut e, both_sets());
    assert_eq!(e.undo.depth(), steps, "no step for no change");
    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo());
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn review_mode_records_it_as_one_change_and_reject_takes_it_back() {
    check(&page(), &|e| {
        apply(e, Command::SelectAll);
        apply(e, both_sets());
    });
}

#[test]
fn what_is_typed_next_has_both() {
    let mut e = open(&page());
    let caret = bpos_top(0, 6);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret });
    apply(&mut e, both_sets());
    assert!(!e.undo.can_undo(), "nothing is changed yet");
    let text = "typed".to_string();
    apply(&mut e, Command::InsertText { at: None, text });
    let says = format_of(&mut e, "typed");
    assert!(says.contains("<w:sz w:val=\"40\"/>"), "{says}");
    assert!(says.contains("<w:szCs w:val=\"44\"/>"), "{says}");
}

/// The later patch lies over the earlier one, and none at all is no change.
#[test]
fn the_later_patch_wins() {
    let mut e = open(&page());
    apply(&mut e, Command::SelectAll);
    let patches = vec![
        patch(FontSlot::Both, None, 10.0),
        patch(FontSlot::Latin, None, 30.0),
    ];
    apply(&mut e, Command::ApplyFormattingPatches { patches });
    let steps = e.undo.depth();
    let says = format_of(&mut e, "Report");
    assert!(says.contains("<w:sz w:val=\"60\"/>"), "{says}");
    assert!(says.contains("<w:szCs w:val=\"20\"/>"), "{says}");
    let patches = Vec::new();
    apply(&mut e, Command::ApplyFormattingPatches { patches });
    assert_eq!(e.undo.depth(), steps);
}

/// One value out of Word's range, in whichever patch, and nothing is applied.
#[test]
fn it_is_refused_as_a_whole() {
    let mut e = open(&page());
    apply(&mut e, Command::SelectAll);
    for (size, kind) in [
        (2000.0, bridge::ErrorKind::OutOfRange),
        (f32::NAN, bridge::ErrorKind::InvalidArgument),
    ] {
        let patches = vec![
            patch(FontSlot::Latin, None, 20.0),
            patch(FontSlot::ComplexScript, None, size),
        ];
        let evt = apply(&mut e, Command::ApplyFormattingPatches { patches });
        let Event::Error {
            kind: said,
            message,
            ..
        } = evt
        else {
            panic!("{evt:?}");
        };
        assert_eq!(said, Some(kind), "{message}");
        assert!(message.contains("font_size"), "{message}");
        assert!(!e.undo.can_undo(), "nothing is applied");
    }
}

/// The journal names the fonts: a replay has none to ask for them.
#[test]
fn the_journal_names_the_fonts() {
    let e = open(&page());
    let family = |named: &str, slot| TextAttrsPatch {
        font_family: Some(named.into()),
        font_slot: slot,
        ..Default::default()
    };
    let cmd = Command::ApplyFormattingPatches {
        patches: vec![
            family("times-new-roman", None),
            family("amiri", Some(FontSlot::ComplexScript)),
        ],
    };
    let Command::ApplyFormattingPatches { patches } = e.journal_entry_for(&cmd, true) else {
        panic!("another command");
    };
    let names: Vec<_> = patches.iter().map(|p| p.font_family.as_deref()).collect();
    assert_eq!(names, [Some("Times New Roman"), Some("Amiri")]);
    assert_eq!(patches[1].font_slot, Some(FontSlot::ComplexScript));
}
