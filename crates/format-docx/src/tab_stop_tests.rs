//! Issues #639 / #808 — the document's tab grid (`<w:defaultTabStop>`) and
//! its tab stops, read into the model and written back.

use crate::test_fixtures::{
    TAB_GRID_TEXTS, TAB_GRID_TWIPS, WORD_TABS, WORD_TABS_GRID_TWIPS, decimal_tabs_docx,
    default_tab_stop_docx, word_tabs_docx,
};
use crate::{read_docx, write_docx};
use engine::{BlockPath, DocumentTree, LogicalPos, TabKind, TabStopPatch};

/// A part of a written package.
fn part(bytes: &[u8], name: &str) -> String {
    let archive = read_docx(bytes).expect("reopen");
    let (_, part) = archive
        .other_entries
        .iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("{name}"));
    String::from_utf8(part.clone()).expect("utf8")
}

#[test]
fn the_documents_default_tab_stop_reaches_the_model_and_survives_a_save() {
    for (bytes, twips, first) in [
        (default_tab_stop_docx(), TAB_GRID_TWIPS, TAB_GRID_TEXTS[0]),
        (word_tabs_docx(), WORD_TABS_GRID_TWIPS, WORD_TABS[0].1),
    ] {
        let archive = read_docx(&bytes).expect("read");
        let doc = &archive.document;
        assert_eq!(doc.settings.default_tab_stop, Some(twips));
        assert_eq!(doc.settings.default_tab_stop_twips(), twips);
        assert_eq!(doc.nth_paragraph(0).expect("a paragraph").text, first);

        /* The writer never touches it: the part keeps its bytes. */
        let edited = doc.insert_text(LogicalPos::new(BlockPath::top(0), 0), "x");
        let saved = write_docx(&archive, &edited).expect("save");
        let settings = "word/settings.xml";
        assert_eq!(part(&saved, settings), part(&bytes, settings));
        let reopened = read_docx(&saved).expect("reopen").document;
        assert_eq!(reopened.settings.default_tab_stop, Some(twips));
    }
}

/// Issue #881 — the document's decimal sign reaches the model; the part keeps
/// its bytes, and a package that lost it gets the setting back.
#[test]
fn the_documents_decimal_sign_reaches_the_model_and_survives_a_save() {
    for sign in ['.', ','] {
        let bytes = decimal_tabs_docx(sign);
        let archive = read_docx(&bytes).expect("read");
        let doc = &archive.document;
        assert_eq!(doc.settings.decimal_symbol, Some(sign));
        let edited = doc.insert_text(LogicalPos::new(BlockPath::top(0), 0), "x");
        let saved = write_docx(&archive, &edited).expect("save");
        let settings = "word/settings.xml";
        assert_eq!(part(&saved, settings), part(&bytes, settings));

        let mut lost = doc.clone();
        lost.source_package = None;
        let saved = crate::save_docx(&lost).expect("save without a package");
        let reopened = read_docx(&saved).expect("reopen").document;
        assert_eq!(reopened.settings.decimal_symbol, Some(sign));
        let xml = part(&saved, settings);
        let own = format!("<w:decimalSymbol w:val=\"{sign}\"/>");
        assert!(
            xml.find("<w:defaultTabStop") < xml.find(&own),
            "in schema order: {xml}"
        );
    }
}

/// A bar is a rule, not a stop. It used to be read as a left stop and, once
/// the paragraph's stops were written again, saved as one.
#[test]
fn a_bar_tab_is_read_as_a_bar_and_written_back_as_one() {
    let archive = read_docx(&word_tabs_docx()).expect("read");
    let row = WORD_TABS
        .iter()
        .position(|(ppr, _)| ppr.contains("\"bar\""))
        .expect("a paragraph with a bar") as u32;
    let stops = |doc: &DocumentTree| -> Vec<(TabKind, f32)> {
        let p = doc.nth_paragraph(row).expect("the paragraph");
        let stops = p.props.tab_stops.iter();
        stops.map(|s| (s.kind, s.position_pt)).collect()
    };
    assert_eq!(
        stops(&archive.document),
        [(TabKind::Bar, 250.0), (TabKind::Left, 300.0)]
    );

    /* The ruler drags the left stop: the whole list is written again. */
    let moved = [(TabKind::Bar, 250.0), (TabKind::Left, 320.0)];
    let patch = moved.map(|(kind, position_pt)| TabStopPatch {
        position_pt,
        kind,
        leader: None,
    });
    let at = LogicalPos::new(BlockPath::top(row), 0);
    let edited = archive
        .document
        .set_tab_stops(at.clone(), at, patch.to_vec());
    let saved = write_docx(&archive, &edited).expect("save");
    assert_eq!(stops(&read_docx(&saved).expect("reopen").document), moved);
}
