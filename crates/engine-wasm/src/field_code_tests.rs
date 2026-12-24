//! Issue #274 — the code of a field changed in the editor: the settings of a
//! form field, the bookmark of its name and the runs of the code stay, one
//! undo step gives the file back.

use super::*;
use format_docx::test_fixtures::{docx_with_body, form_fields_docx};

/// The line of the text form field in the fixture, and its result.
const CITY: usize = 4;
const RESULT: usize = "City: ".len();

fn set_code(e: &mut Engine, line: usize, at: usize, code: &str) -> Event {
    place(e, line, at);
    let evt = apply(
        e,
        Command::SetFieldInstruction {
            at: None,
            instruction: code.into(),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    evt
}

#[test]
fn a_form_field_with_a_new_code_keeps_its_settings() {
    let mut e = open_docx(form_fields_docx(""));
    let before = saved(&mut e);
    assert!(before.contains(" FORMTEXT "));
    let want = before.replacen(" FORMTEXT ", " FORMTEXT \\* Upper ", 1);

    set_code(&mut e, CITY, RESULT + 1, "FORMTEXT \\* Upper");
    assert_eq!(saved(&mut e), want);
    /* The same code again changes nothing. */
    let step = e.undo.current_step();
    set_code(&mut e, CITY, RESULT + 1, "FORMTEXT \\* Upper");
    assert_eq!(e.undo.current_step(), step);
    assert_eq!(saved(&mut e), want);

    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
    apply(&mut e, Command::Redo);
    assert_eq!(saved(&mut e), want);

    /* It opens again, and a second change goes into the same bytes. */
    let mut e = open_docx(package(&mut e));
    assert_eq!(saved(&mut e), want);
    set_code(&mut e, CITY, RESULT + 1, "FORMTEXT");
    assert_eq!(saved(&mut e), before);
}

fn package(e: &mut Engine) -> Vec<u8> {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// A date in right-to-left text: its runs say so once the code is ours
/// (#827), whatever else they say stays.
#[test]
fn a_changed_date_code_is_marked_and_keeps_its_runs() {
    let field = |rtl: &str, code: &str| {
        format!(
            "<w:p><w:pPr><w:bidi/></w:pPr><w:r w:rsidR=\"00AA11BB\"><w:rPr><w:b/>{rtl}</w:rPr>\
             <w:fldChar w:fldCharType=\"begin\" w:fldLock=\"1\"/></w:r>\
             <w:r><w:rPr><w:b/>{rtl}</w:rPr><w:instrText xml:space=\"preserve\"> {code} \
             </w:instrText></w:r><w:r><w:rPr><w:b/>{rtl}</w:rPr><w:fldChar \
             w:fldCharType=\"separate\"/></w:r><w:r><w:rPr><w:rtl/></w:rPr>\
             <w:t>اليوم</w:t></w:r><w:r><w:rPr><w:b/>{rtl}</w:rPr><w:fldChar \
             w:fldCharType=\"end\"/></w:r></w:p>"
        )
    };
    let mut e = open_docx(docx_with_body(&field("", "DATE \\@ &quot;d&quot;")));
    let before = saved(&mut e);
    assert!(
        before.contains(&field("", "DATE \\@ &quot;d&quot;")),
        "{before}"
    );
    set_code(&mut e, 0, 1, "DATE \\@ \"d MMMM\"");
    let xml = saved(&mut e);
    assert!(
        xml.contains(&field("<w:rtl/>", "DATE \\@ &quot;d MMMM&quot;")),
        "{xml}"
    );
    apply(&mut e, Command::Undo);
    assert_eq!(saved(&mut e), before);
}
