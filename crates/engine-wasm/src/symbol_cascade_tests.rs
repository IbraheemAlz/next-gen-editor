//! Issue #766 — a symbol font named by a style alone: the page, the screen
//! reader's copy, what a key says, the clipboard and a text file read the same
//! characters, in every place text can stand.

use super::a11y_review_tests::lines;
use super::insert_over_selection_tests::{HOMES, Home, enter, select, source_of};
use super::review_record_tests::{done, open};
use super::story_tab_tests::apply;
use super::*;
use format_docx::test_fixtures as fixtures;

const SHOWN: &str = "\u{2022}\u{3B1}\u{3B2}";

/// The style `Signs` names Symbol, `Sign` (a character style) too; the runs of
/// the text name nothing.
fn lines_in_symbol() -> String {
    let text = "<w:t>\u{F0B7}ab</w:t></w:r>";
    [
        "<w:p><w:r><w:t>first</w:t></w:r></w:p>".to_owned(),
        format!("<w:p><w:pPr><w:pStyle w:val=\"Signs\"/></w:pPr><w:r>{text}</w:p>"),
        format!("<w:p><w:r><w:rPr><w:rStyle w:val=\"Sign\"/></w:rPr>{text}</w:p>"),
    ]
    .concat()
}

fn source(home: Home) -> Vec<u8> {
    let symbol = "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\"/></w:rPr>";
    let styles = format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Signs\"><w:name w:val=\"Signs\"/>{symbol}</w:style>\
         <w:style w:type=\"character\" w:styleId=\"Sign\"><w:name w:val=\"Sign\"/>{symbol}</w:style></w:styles>"
    );
    let source = source_of(home, &lines_in_symbol());
    let mut parts = super::review_record_tests::parts(&source);
    let sheet = parts.get_mut("word/styles.xml").expect("the styles");
    *sheet = sheet.replacen("</w:styles>", &styles, 1);
    let entries = parts.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

#[test]
fn a_symbol_font_of_a_style_reads_the_same_everywhere() {
    for home in HOMES {
        let mut e = open(&source(home));
        /* The page, as its own PDF says what each glyph is. */
        let profile = format_pdf::PdfProfile::Plain;
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("{home:?}: no PDF");
        };
        let page = format_pdf::test_support::extracted_text(&bytes).concat();
        assert_eq!(page.matches(SHOWN).count(), 2, "{home:?}: {page:?}");
        /* The screen reader's copy. */
        let mirror = lines(&e.build_a11y_nodes());
        let read = mirror.iter().filter(|l| *l == SHOWN).count();
        assert_eq!(read, 2, "{home:?}: {mirror:?}");
        /* The clipboard, and what is said of the words just selected. */
        enter(&mut e, home);
        for line in [1, 2] {
            select(&mut e, home, line, (0, 5));
            let copy = e.do_get_selection_as_clipboard(false);
            let Event::ClipboardPayload { plain, .. } = copy else {
                panic!("{home:?}: {copy:?}");
            };
            assert_eq!(plain, SHOWN, "{home:?}: line {line}");
            select(&mut e, home, line, (0, 0));
            let (on, passed) = (true, false);
            done(apply(&mut e, Command::SetCaretReading { on, passed }));
            e.announcements();
            let (direction, extend) = (bridge::MoveDirection::LineEnd, true);
            done(apply(&mut e, Command::MoveCaret { direction, extend }));
            let said = format!("{:?}", e.announcements());
            assert!(said.contains(SHOWN), "{home:?}: line {line}: {said}");
        }
        /* A text file has no headers. */
        if home != Home::Header {
            let file = e.undo.current().to_plain_text_file();
            assert_eq!(file.matches(SHOWN).count(), 2, "{home:?}: {file:?}");
        }
    }
}
