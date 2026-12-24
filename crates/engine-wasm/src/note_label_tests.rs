//! Issue #238 — where the notes are numbered anew on each page, a copy (HTML
//! and plain text) and the HTML export show the numbers of the pages, at the
//! references and in front of the notes that go along (#1086); without a
//! layout, those of document order.

use super::story_tab_tests::apply;
use super::tests::each_page_restart_doc;
use super::*;
use engine::NoteNumRestart as Restart;

/// What the references in `html` show, in document order.
fn labels(html: &str) -> Vec<String> {
    let marks = html.split("<sup").skip(1);
    let marks = marks.filter_map(|s| s.split_once('>')?.1.split_once("</sup>"));
    marks
        .map(|(mark, _)| {
            let text = mark.split('<').filter_map(|s| s.split_once('>'));
            let inner: String = text.map(|(_, t)| t).collect();
            if inner.is_empty() {
                mark.to_owned()
            } else {
                inner
            }
        })
        .collect()
}

fn copied(e: &mut Engine) -> (String, String) {
    match apply(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) {
        Event::ClipboardPayload { plain, html, .. } => (plain, html),
        other => panic!("not copied: {other:?}"),
    }
}

#[test]
fn a_copy_and_an_export_number_the_notes_as_the_pages_do() {
    let pages = [
        (Restart::EachPage, ["1", "2", "1", "2"]),
        (Restart::Continuous, ["1", "2", "3", "4"]),
    ];
    for (restart, shown) in pages {
        let mut e = each_page_restart_doc(restart);
        apply(&mut e, Command::SelectAll);
        let (plain, html) = copied(&mut e);
        /* The references, then in front of each note behind the text. */
        assert_eq!(labels(&html), [shown, shown].concat(), "{html}");
        let [a, b, c, d] = shown;
        let text = plain.replace('\u{000C}', "");
        assert_eq!(
            text,
            format!("Page[{a}] one body[{b}] text.\nPage[{c}] two body[{d}] text.")
        );

        let format = bridge::DocFormat::Html;
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocument { format })
        else {
            panic!("not exported");
        };
        let html = String::from_utf8(bytes).expect("text");
        assert_eq!(labels(&html)[..4], shown, "{html}");

        e.invalidate_layout_snapshot();
        let in_order = [["1", "2", "3", "4"]; 2].concat();
        assert_eq!(labels(&copied(&mut e).1), in_order);
    }
}
