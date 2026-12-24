//! Issue #814 — a document protected for tracked changes lets through what
//! review mode records. The class that says so
//! ([`bridge::ProtectionClass::Recorded`]) is proven command by command: the
//! whole life of the record ([`crate::review_record_tests`]), then the same
//! command in the protected document. A command joins the class together with
//! its row here.

use crate::review_record_tests::{
    A4, assert_reads_the_same, caret, check, check_rejected, done, open, p, parts, save,
};
use crate::review_table_tests::grid;
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{CommandKind, ProtectionClass};
use format_docx::test_fixtures as fixtures;

/// Where the caret stands when the command comes.
#[derive(Clone, Copy)]
enum At {
    Text(u32, u32),
    /// The bytes selected of a block.
    Words(u32, u32, u32),
    /// In the middle cell of the table.
    Cell,
    /// In the first line, with the heading's look on the brush.
    Painted,
    /// The equation, on the last line by itself, is selected.
    Equation,
}

const INTRO: At = At::Text(0, 5);
const HEADING: At = At::Text(1, 3);
const ITEM: At = At::Text(4, 0);
const FIGURE: At = At::Text(7, 7);
const TABLE: &str = r#"{"steps":[{"kind":"BLOCK","idx":5}]}"#;

/// One of every command of the class as the wire spells it, `@` for the
/// table's path.
const SAMPLES: &[(At, &str)] = &[
    (INTRO, r#""SET_PARAGRAPH_ALIGN","align":"Center""#),
    (INTRO, r#""SET_PARAGRAPH_DIRECTION","direction":"Rtl""#),
    (INTRO, r#""SET_PARAGRAPH_INDENT","start_pt":36.0"#),
    (INTRO, r#""SET_PARAGRAPH_SPACING","after_pt":24.0"#),
    (INTRO, r#""SET_LINE_SPACING","multiplier":2.0"#),
    (
        INTRO,
        r#""SET_PARAGRAPH_SHADING","color":{"r":255,"g":242,"b":204,"a":255}"#,
    ),
    (
        INTRO,
        r#""SET_PARAGRAPH_BORDERS","borders":{"bottom":{"style":"Single","size_eighth_pt":8}}"#,
    ),
    (
        INTRO,
        r#""SET_TAB_STOPS","stops":[{"position_pt":72.0,"kind":"Right"}]"#,
    ),
    (INTRO, r#""SUPPRESS_LINE_NUMBERS","suppress":true"#),
    (
        INTRO,
        r#""SET_PARAGRAPH_PROPERTIES","patch":{"set":{"before_pt":18.0,"keep_next":true}}"#,
    ),
    (INTRO, r#""APPLY_STYLE","style_id":"Heading2""#),
    (INTRO, r#""FORMAT_SELECTION","op":"SpacingOneAndHalf""#),
    (HEADING, r#""CLEAR_FORMATTING","scope":"All""#),
    (At::Painted, r#""PASTE_FORMATTING""#),
    (INTRO, r#""TOGGLE_LIST","kind":"Bullet""#),
    (ITEM, r#""CHANGE_LIST_LEVEL","delta":1"#),
    (ITEM, r#""SET_LIST_NUMBERING","mode":"Restart""#),
    (
        ITEM,
        r#""SET_LIST_FORMAT","format":{"type":"NUMBER","format":"upperLetter","before":"",
           "after":")"}"#,
    ),
    (
        INTRO,
        r#""INSERT_IMAGE","fit":"FitWidth","image":{"bytes":[137,80,78,71,13,10,26,10],
           "mime":"image/png","width":40,"height":30}"#,
    ),
    (INTRO, r#""INSERT_PAGE_BREAK""#),
    (INTRO, r#""INSERT_COLUMN_BREAK""#),
    (INTRO, r#""INSERT_TEXT_WRAPPING_BREAK""#),
    (INTRO, r#""INSERT_SECTION_BREAK","kind":"Continuous""#),
    (INTRO, r#""INSERT_FIELD","kind":"Author""#),
    (INTRO, r#""INSERT_FOOTNOTE""#),
    (INTRO, r#""INSERT_ENDNOTE""#),
    (
        INTRO,
        r#""INSERT_TEXT_BOX","width_emu":1828800,"height_emu":914400"#,
    ),
    (
        INTRO,
        r#""INSERT_SHAPE","shape":"rectangle","width_emu":1828800,"height_emu":914400"#,
    ),
    (INTRO, r#""INSERT_HORIZONTAL_LINE""#),
    (
        INTRO,
        r#""INSERT_CHART","data":{"kind":"line","labels":false,"categories":["A","B"],
           "series":[{"name":"Sales","values":[1.0,2.5]}]}"#,
    ),
    (INTRO, r#""INSERT_EQUATION","linear":"a/b""#),
    (At::Equation, r#""SET_EQUATION_LAYOUT","display":false"#),
    (
        INTRO,
        r#""INSERT_TOC","switches":{"outline_min":1,"outline_max":3,"hyperlinks":true,
           "hide_in_web":true,"use_outline_levels":true,"page_numbers":true}"#,
    ),
    (
        INTRO,
        r#""INSERT_TABLE_OF_FIGURES","label":"Figure","with_number":true"#,
    ),
    (
        INTRO,
        r#""INSERT_CAPTION","label":"Figure","text":" A boat","number":"Arabic","above":false,
           "without_label":false"#,
    ),
    (
        INTRO,
        r#""INSERT_REFERENCE","content":"Text","link":true,
           "at":{"path":{"steps":[{"kind":"BLOCK","idx":1}]},"offset":0}"#,
    ),
    (FIGURE, r#""UPDATE_FIELDS""#),
    (
        FIGURE,
        r#""SET_FIELD_INSTRUCTION","instruction":"SEQ Table \\* ARABIC""#,
    ),
    (
        INTRO,
        r#""INSERT_PAGE_NUMBERS","area":"Footer","place":"Center","with_count":false"#,
    ),
    (INTRO, r#""REMOVE_PAGE_NUMBERS""#),
    (INTRO, r#""SET_PAGE_NUMBERING","format":"upperRoman""#),
    (INTRO, r#""SET_TITLE_PAGE","enabled":true"#),
    (INTRO, r#""SET_COLUMNS","count":2,"gutter_pt":36.0"#),
    (
        INTRO,
        r#""SET_PAGE_MARGINS","top_pt":36.0,"right_pt":36.0,"bottom_pt":36.0,"left_pt":36.0"#,
    ),
    (INTRO, r#""SET_PAGE_ORIENTATION","orientation":"Landscape""#),
    (INTRO, r#""SET_SECTION_DIRECTION","direction":"Rtl""#),
    (
        INTRO,
        r#""SET_PAGE_BORDERS","borders":{"style":"Single"},"pages":"WholeDocument""#,
    ),
    (INTRO, r#""SET_LINE_NUMBERING","numbering":{}"#),
    (
        INTRO,
        r#""SET_NOTE_NUMBERING","endnotes":false,"whole_document":false,
           "numbering":{"format":"lowerRoman","start_at":3,"restart":"Continuous"}"#,
    ),
    (INTRO, r#""CONVERT_NOTES","notes":"Footnotes""#),
    (
        INTRO,
        r#""SET_PAGE_SETUP","orientation":"Landscape","vertical_alignment":"Center""#,
    ),
    (
        INTRO,
        r#""INSERT_TABLE","at":{"steps":[{"kind":"BLOCK","idx":1}]},"rows":2,"cols":2"#,
    ),
    (INTRO, r#""INSERT_TABLE_AT_CARET","rows":2,"cols":2"#),
    (At::Cell, r#""DELETE_TABLE","path":@"#),
    (
        At::Cell,
        r#""INSERT_ROW","table_path":@,"row":1,"side":"After""#,
    ),
    (At::Cell, r#""DELETE_ROW","table_path":@,"row":1"#),
    (At::Cell, r#""DELETE_TABLE_SELECTION","axis":"Rows""#),
    (At::Cell, r#""MOVE_PARAGRAPHS","up":true"#),
    (
        At::Words(0, 6, 10),
        r#""DROP_SELECTION","page":0,"at":{"x":0,"y":0},"copy":false,
           "to":{"path":{"steps":[{"kind":"BLOCK","idx":6}]},"offset":6}"#,
    ),
    (
        At::Cell,
        r#""SORT_TABLE","table_path":@,"from":0,"to":2,"header":false,
           "keys":[{"column":0,"descending":true}]"#,
    ),
    (
        At::Cell,
        r#""SET_CELL_SHADING","table_path":@,"row":0,"col":2,
           "color":{"r":21,"g":96,"b":130,"a":255}"#,
    ),
    (
        At::Cell,
        r#""SET_CELL_BORDERS","table_path":@,"row":2,"col":1,
           "borders":{"top":{"style":"Double","size_eighth_pt":12}}"#,
    ),
    (
        At::Cell,
        r#""SET_TABLE_PROPERTIES","table_path":@,"patch":{"alignment":"Center"}"#,
    ),
    (
        At::Cell,
        r#""APPLY_TABLE_STYLE","table_path":@,"style_id":"GridTable4-Accent1""#,
    ),
    (
        At::Cell,
        r#""DISTRIBUTE_TABLE","table_path":@,"axis":"Rows","from":0,"to":2,
           "measured":[400,900,400]"#,
    ),
    (
        At::Cell,
        r#""AUTO_FIT_TABLE","table_path":@,"mode":"Contents","measured":[2000,3000,4000]"#,
    ),
    (
        At::Cell,
        r#""MOVE_TABLE_LINE","table_path":@,"line":{"kind":"BEHIND_COLUMN","col":0},"by":300,
           "measured":[2000,3000,4000]"#,
    ),
];

fn samples() -> Vec<(At, Command)> {
    let read = |row: &str| {
        let json = format!(r#"{{"type":{}}}"#, row.replace('@', TABLE));
        serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"))
    };
    SAMPLES.iter().map(|&(at, row)| (at, read(row))).collect()
}

/// A page with something for each of them: a heading, a list, a table, a
/// footnote, a caption whose number is out of date, an equation, page numbers in
/// the footer.
fn page() -> Vec<u8> {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let figure = [
        "<w:p><w:r><w:t xml:space=\"preserve\">Figure </w:t></w:r>",
        &mark("begin"),
        "<w:r><w:instrText xml:space=\"preserve\"> SEQ Figure \\* ARABIC </w:instrText></w:r>",
        &mark("separate"),
        "<w:r><w:t>7</w:t></w:r>",
        &mark("end"),
        "</w:p>",
    ]
    .concat();
    let lines = ["Intro and more.", "Annual report", "one", "two", "three"];
    /* It names a style the file does not define (#1331). */
    let body = lines.map(p).concat() + &grid() + &p("After the table.") + &figure + "<w:p/>";
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    let mut send = |at: (u32, u32), row: &str| {
        caret(&mut e, at.0, at.1);
        let cmd = serde_json::from_str(row).expect("a command");
        done(apply(&mut e, cmd));
    };
    send((1, 0), r#"{"type":"APPLY_STYLE","style_id":"Heading1"}"#);
    for item in 2..5 {
        send((item, 0), r#"{"type":"TOGGLE_LIST","kind":"Number"}"#);
    }
    send((8, 0), r#"{"type":"INSERT_EQUATION","linear":"x"}"#);
    let footer =
        r#"{"type":"INSERT_PAGE_NUMBERS","area":"Footer","place":"Right","with_count":true}"#;
    send((0, 0), footer);
    send((6, 5), r#"{"type":"INSERT_FOOTNOTE"}"#);
    done(apply(&mut e, Command::ExitHeaderFooter));
    save(&mut e)
}

fn send(e: &mut Engine, at: At, cmd: &Command) -> Event {
    match at {
        At::Text(block, offset) => {
            caret(e, block, offset);
        }
        At::Words(block, from, to) => {
            let (start, caret) = (bpos_top(block, from), bpos_top(block, to));
            let range = BridgeLogicalRange {
                start,
                end: caret.clone(),
            };
            done(apply(e, Command::SetSelection { range, caret }));
        }
        At::Cell => {
            let steps = vec![
                BridgePathStep::Block { idx: 5 },
                BridgePathStep::Cell { row: 1, col: 1 },
                BridgePathStep::Block { idx: 0 },
            ];
            let path = BridgeBlockPath { steps };
            let caret = BridgeLogicalPos { path, offset: 1 };
            let range = BridgeLogicalRange {
                start: caret.clone(),
                end: caret.clone(),
            };
            done(apply(e, Command::SetSelection { range, caret }));
        }
        At::Painted => {
            caret(e, 1, 2);
            done(apply(e, Command::CopyFormatting));
            caret(e, 0, 5);
        }
        At::Equation => {
            let at = |offset| BridgeLogicalPos {
                path: BridgeBlockPath {
                    steps: vec![BridgePathStep::Block { idx: 8 }],
                },
                offset,
            };
            let range = BridgeLogicalRange {
                start: at(0),
                end: at(OBJECT_LEN as u32),
            };
            let caret = range.end.clone();
            done(apply(e, Command::SetSelection { range, caret }));
        }
    }
    apply(e, cmd.clone())
}

/// The page, protected in this way.
fn protected(edit: &str) -> Vec<u8> {
    let mut parts = parts(&page());
    let settings = parts.get_mut("word/settings.xml").expect("the settings");
    let word = format!("<w:documentProtection w:edit=\"{edit}\" w:enforcement=\"1\"/>");
    let at = settings.find("<w:defaultTabStop").expect("a place for it");
    settings.insert_str(at, &word);
    let entries = parts.iter().map(|(n, x)| (n.as_str(), x.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

#[test]
fn every_command_of_the_class_has_its_row() {
    let of_class = |k: &&CommandKind| k.meta().protection == ProtectionClass::Recorded;
    let mut class: Vec<&str> = CommandKind::ALL
        .iter()
        .filter(of_class)
        .map(|k| k.name())
        .collect();
    class.sort_unstable();
    let mut rows: Vec<&str> = samples().iter().map(|(_, c)| c.kind().name()).collect();
    rows.sort_unstable();
    assert_eq!(rows, class);
}

/// Those that are not are named together.
#[test]
fn every_command_of_the_class_is_recorded_whole() {
    let source = page();
    let mut failed = Vec::new();
    for (at, cmd) in samples() {
        let name = cmd.kind().name();
        println!("{name}");
        let edit = |e: &mut Engine| done(send(e, at, &cmd));
        let proof = std::panic::AssertUnwindSafe(|| match cmd {
            /* The mark of what it repeats stays, unseen; that of a list of
            contents where the file was saved in between. */
            Command::InsertReference { .. } | Command::InsertToc { .. } => {
                check_rejected(&source, &edit, assert_reads_the_same);
            }
            _ => check(&source, &edit),
        });
        if std::panic::catch_unwind(proof).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "not recorded whole: {failed:?}");
}

#[test]
fn a_document_for_tracked_changes_records_every_one_of_them() {
    let source = protected("trackedChanges");
    for (at, cmd) in samples() {
        let name = cmd.kind().name();
        let mut e = open(&source);
        let evt = send(&mut e, at, &cmd);
        assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
        assert!(e.undo.stored().has_revisions(), "{name} is recorded");
    }
}

/// The other protections, and the page of the original, take none of them.
#[test]
fn no_other_document_takes_them() {
    for edit in ["readOnly", "comments", "forms"] {
        let source = protected(edit);
        for (at, cmd) in samples() {
            let mut e = open(&source);
            let before = e.undo.revision();
            let evt = send(&mut e, at, &cmd);
            let refused = matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::Protected),
                    ..
                }
            );
            assert!(refused, "{edit}, {}: {evt:?}", cmd.kind().name());
            assert_eq!(e.undo.revision(), before);
        }
    }
}

/// What review mode refuses or leaves unrecorded stays refused, with nothing
/// changed: columns, merged cells, a drop cap, mirrored margins, the size of
/// a picture.
#[test]
fn what_cannot_be_recorded_is_still_refused() {
    let source = protected("trackedChanges");
    let rows: [(At, &str); 9] = [
        (
            At::Cell,
            r#""INSERT_COLUMN","table_path":@,"col":1,"side":"After""#,
        ),
        (At::Cell, r#""DELETE_COLUMN","table_path":@,"col":1"#),
        (At::Cell, r#""DELETE_TABLE_SELECTION","axis":"Columns""#),
        (
            At::Cell,
            r#""MERGE_CELLS","table_path":@,"from_row":0,"from_col":0,"to_row":1,"to_col":0"#,
        ),
        (
            INTRO,
            r#""SET_DROP_CAP","drop_cap":{"kind":"Dropped","lines":3,"distance_pt":0.0}"#,
        ),
        (INTRO, r#""SET_PAGE_SETUP","mirror_margins":true"#),
        (INTRO, r#""SET_EVEN_ODD_HEADERS","enabled":true"#),
        (INTRO, r#""SET_PAGE_COLOR","color":null"#),
        (INTRO, r#""ADD_BOOKMARK","name":"here""#),
    ];
    for (at, row) in rows {
        let json = format!(r#"{{"type":{}}}"#, row.replace('@', TABLE));
        let cmd: Command = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
        let mut e = open(&source);
        let before = e.undo.revision();
        let evt = send(&mut e, at, &cmd);
        assert!(matches!(evt, Event::Error { .. }), "{row}: {evt:?}");
        assert_eq!(e.undo.revision(), before, "{row}");
    }
    /* Page setup without them goes through, and naming the margins as they
    are is no change of them. */
    let mut e = open(&source);
    let row = r#"{"type":"SET_PAGE_SETUP","orientation":"Landscape","mirror_margins":false}"#;
    let cmd: Command = serde_json::from_str(row).expect("a command");
    done(send(&mut e, INTRO, &cmd));
    assert!(e.undo.stored().has_revisions());
}
