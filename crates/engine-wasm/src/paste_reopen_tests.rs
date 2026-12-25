//! Issue #629 — what is pasted lies on the page as it will after a save: its
//! paragraphs, in cells the markup does not even write too, get the
//! document's defaults and its default style when they are put in, not when
//! the saved file is read. Real commands on `Engine::new_headless`.

use super::minted_paragraph_tests::{all_props, open};
use super::*;
use format_docx::test_fixtures::{default_char_style_docx, default_style_rtl_docx};

const PASTED: [&str; 4] = [
    "<p>one</p><p></p><h2>a heading</h2><ul><li>an item<ol><li>deeper</li></ol></li></ul><p>two</p>",
    /* A merge over rows and columns, a short row, a row with nothing but
    merged cells. */
    "<table><tr><td>a</td><td rowspan=\"3\" colspan=\"2\">b</td><td rowspan=\"2\">c</td></tr>\
     <tr><td>d</td></tr><tr></tr><tr><td>e</td></tr></table><p>behind</p>",
    /* Merges that reach past the row's last cell, and a table in a cell. */
    "<table><tr><td>a</td><td>b</td><td>c</td><td rowspan=\"2\">d</td></tr><tr><td>e\
     <table><tr><td>f</td></tr></table></td></tr></table>",
    /* A row that leaves columns out between its cells. */
    "<table><tr><td>a</td><td>b</td><td>c</td></tr>\
     <tr><td>d</td><td style=\"border:none;mso-cell-special:placeholder\"></td><td>e</td></tr>\
     </table>",
];

#[test]
fn a_paste_lies_on_the_page_as_the_saved_file_reopens() {
    for (name, fixture) in [
        ("default_style_rtl", default_style_rtl_docx()),
        ("default_char_style", default_char_style_docx()),
    ] {
        for (nth, html) in PASTED.into_iter().enumerate() {
            let what = format!("{name}, paste {nth}");
            let mut e = open(fixture.clone());
            let end = to_bridge_pos(e.undo.current().end_of_document());
            let range = BridgeLogicalRange {
                start: end.clone(),
                end: end.clone(),
            };
            for cmd in [
                Command::SetSelection { range, caret: end },
                Command::SplitParagraph { at: None },
                Command::PasteHtml {
                    html: html.into(),
                    media: Vec::new(),
                },
            ] {
                let evt = e.apply_sync(cmd);
                assert!(!matches!(evt, Event::Error { .. }), "{what}: {evt:?}");
            }
            let doc = e.undo.current().clone();
            let (shown, ..) = e.build_pages(1.0, false, None).expect("layout");
            let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
                panic!("{what}: not saved");
            };
            let reopened = open(bytes);
            let back = all_props(reopened.undo.current());
            assert_eq!(back, all_props(&doc), "{what}");
            let (again, ..) = reopened.build_pages(1.0, false, None).expect("layout");
            assert_eq!(
                layout::geometry_fingerprint(&again),
                layout::geometry_fingerprint(&shown),
                "{what}"
            );
        }
    }
}
