//! Issue #1177 — whatever deletes over one end of a list that is a field, the
//! saved file has no half field.

use super::review_record_tests::{parts, save};
use super::shared_page_tests::{apply as ok, at_scale_1};
use super::*;
use format_docx::test_fixtures::settings_docx;

fn paragraph(content: &str) -> String {
    format!("<w:p>{content}</w:p>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn mark(kind: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>")
}

fn begin(code: &str) -> String {
    let code = format!("<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>");
    [mark("begin"), code, mark("separate")].concat()
}

/// `above`, three entries with a link and a page number each, which are one
/// field, `below`.
fn list() -> String {
    let entry = |n: u32| {
        let number = [
            begin(&format!("PAGEREF _Toc{n} \\h")),
            run("1"),
            mark("end"),
        ];
        let text = [run(&format!("Figure {n}")), "<w:r><w:tab/></w:r>".into()];
        let inside = [text.concat(), number.concat()].concat();
        format!("<w:hyperlink w:anchor=\"_Toc{n}\">{inside}</w:hyperlink>")
    };
    let toc = begin("TOC \\h \\z \\c &quot;Figure&quot;");
    [
        paragraph(&run("above")),
        paragraph(&[toc, entry(1)].concat()),
        paragraph(&entry(2)),
        paragraph(&[entry(3), mark("end")].concat()),
        paragraph(&run("below")),
    ]
    .concat()
}

const LIST: [&str; 5] = [
    "above",
    "Figure 1\t1",
    "Figure 2\t1",
    "Figure 3\t1",
    "below",
];

fn open(body: &str) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let bytes = settings_docx(body, "", "", "");
    let open = Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    };
    ok(&mut e, open);
    e
}

/// Rows of one cell each.
fn table(cells: &[String]) -> String {
    let width = "<w:tcPr><w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr>";
    let row = |cell: &String| format!("<w:tr><w:tc>{width}{cell}</w:tc></w:tr>");
    let rows: String = cells.iter().map(row).collect();
    format!("<w:tbl><w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid>{rows}</w:tbl>")
}

/// Where the list stands: in the body, or in a table cell.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Body,
    Cell,
}

impl Place {
    fn open(self) -> Engine {
        match self {
            Place::Body => open(&list()),
            Place::Cell => open(&[table(&[list()]), paragraph(&run("end"))].concat()),
        }
    }

    fn at(self, (block, offset): (u32, u32)) -> BridgeLogicalPos {
        let mut pos = bpos_top(block, offset);
        if self == Place::Cell {
            let cell = bridge::PathStep::Cell { row: 0, col: 0 };
            let table = bridge::BlockPath::top(0).steps;
            pos.path.steps.splice(0..0, table.into_iter().chain([cell]));
        }
        pos
    }

    fn texts(self, e: &Engine) -> Vec<String> {
        let doc = e.undo.current();
        let blocks: Vec<&engine::Block> = match self {
            Place::Body => doc.blocks.iter().collect(),
            Place::Cell => {
                let Some(engine::Block::Table(table)) = doc.blocks.get(0) else {
                    panic!("a table");
                };
                table.rows[0].cells[0].blocks.iter().collect()
            }
        };
        let paragraphs = blocks.into_iter().filter_map(engine::Block::as_paragraph);
        paragraphs.map(|p| p.text.clone()).collect()
    }
}

/// The text part of the saved file.
fn saved(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

/// How many fields the saved text has. The characters of each pair up.
fn fields(e: &mut Engine) -> usize {
    let xml = saved(e);
    let mut open: Vec<bool> = Vec::new();
    let mut fields = 0;
    for mark in xml.split("w:fldCharType=\"").skip(1) {
        match mark.split('"').next() {
            Some("begin") => open.push(false),
            Some("separate") => {
                let separated = open.last_mut().expect("inside a field");
                assert!(!std::mem::replace(separated, true), "{xml}");
            }
            Some("end") => {
                open.pop().unwrap_or_else(|| panic!("{xml}"));
                fields += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(open.is_empty(), "{xml}");
    let codes = xml.matches("<w:instrText").count() + xml.matches("<w:delInstrText").count();
    assert_eq!(codes, fields, "{xml}");
    fields
}

type Spot = (u32, u32);

/// From the middle of the list into the text below it and from the text above
/// it into the list: what is left of the two lines the selection ends in, and
/// how many page numbers are left.
const OVER_AN_END: [(Spot, Spot, (&str, &str), usize); 2] = [
    ((2, 3), (4, 2), ("Fig", "low"), 1),
    ((0, 2), (2, 3), ("ab", "ure 2\t1"), 2),
];

fn select(e: &mut Engine, place: Place, from: Spot, to: Spot) {
    let range = BridgeLogicalRange {
        start: place.at(from),
        end: place.at(to),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

/// The keys and commands that replace what is selected, and what they put
/// there.
fn replacements() -> Vec<(Vec<Command>, &'static str)> {
    let delete = |forward| Command::DeleteAtCaret {
        forward,
        by_word: false,
    };
    let typed = Command::InsertText {
        at: None,
        text: "x".into(),
    };
    let composed = vec![
        Command::BeginComposition { at: None },
        Command::UpdateComposition {
            text: "x".into(),
            target_range: None,
        },
        Command::EndComposition { commit: true },
    ];
    let html = |html: &str| Command::PasteHtml { html: html.into() };
    vec![
        (vec![delete(true)], ""),
        (vec![delete(false)], ""),
        (vec![typed], "x"),
        (composed, "x"),
        (vec![Command::SplitParagraph { at: None }], "\n"),
        (
            vec![Command::PastePlain {
                text: "x\ny".into(),
            }],
            "x\ny",
        ),
        (vec![html("<p>x</p><p>y</p>")], "x\ny"),
    ]
}

#[test]
fn a_selection_over_one_end_takes_the_field() {
    for place in [Place::Body, Place::Cell] {
        let mut untouched = place.open();
        assert_eq!(place.texts(&untouched), LIST);
        assert_eq!(fields(&mut untouched), 4);
        for (from, to, (before, behind), numbers) in OVER_AN_END {
            for (commands, put) in replacements() {
                let said = format!("{place:?} {from:?} {commands:?}");
                let mut e = place.open();
                select(&mut e, place, from, to);
                let steps = e.undo.depth();
                for command in commands {
                    ok(&mut e, command);
                }
                assert_eq!(e.undo.depth(), steps + 1, "{said}");
                let mut left = LIST.map(str::to_owned).to_vec();
                let joined = format!("{before}{put}{behind}");
                let lines = joined.split('\n').map(str::to_owned);
                left.splice(from.0 as usize..=to.0 as usize, lines);
                assert_eq!(place.texts(&e), left, "{said}");
                assert_eq!(fields(&mut e), numbers, "{said}");

                ok(&mut e, Command::Undo);
                assert_eq!(place.texts(&e), LIST, "{said}");
                assert_eq!(fields(&mut e), 4, "{said}");
                ok(&mut e, Command::Redo);
                assert_eq!(fields(&mut e), numbers, "{said}");
            }
        }
    }
}

#[test]
fn a_deletion_that_is_accepted_takes_the_field() {
    for place in [Place::Body, Place::Cell] {
        for (from, to, _, numbers) in OVER_AN_END {
            let mut e = place.open();
            ok(&mut e, Command::ToggleTrackChanges { enabled: true });
            select(&mut e, place, from, to);
            let delete = Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            };
            ok(&mut e, delete);
            assert_eq!(fields(&mut e), 4, "{place:?}: only marked");
            ok(&mut e, Command::AcceptAllRevisions);
            /* In a cell the ends of the field are markup, which stays at the
            edge of what goes: a shorter list. */
            let whole = usize::from(place == Place::Cell);
            assert_eq!(fields(&mut e), numbers + whole, "{place:?} {from:?}");
            ok(&mut e, Command::Undo);
            ok(&mut e, Command::RejectAllRevisions);
            assert_eq!(place.texts(&e), LIST);
            assert_eq!(fields(&mut e), 4, "{place:?} {from:?}");
        }
    }
}

/// Typing in an entry adds the letter to the file and changes nothing else.
#[test]
fn an_edit_in_an_entry_keeps_every_field_character() {
    for place in [Place::Body, Place::Cell] {
        let source = saved(&mut place.open());
        for entry in 1..=3 {
            let mut e = place.open();
            select(&mut e, place, (entry, 3), (entry, 3));
            let typed = Command::InsertText {
                at: None,
                text: "x".into(),
            };
            ok(&mut e, typed);
            let (was, is) = (format!("Figure {entry}"), format!("Figxure {entry}"));
            assert_eq!(saved(&mut e), source.replace(&was, &is), "{place:?}");
        }
    }
}

/// The whole list, marked as deleted and accepted: its two ends do not stay
/// behind without a text.
#[test]
fn a_list_that_is_gone_leaves_nothing() {
    for place in [Place::Body, Place::Cell] {
        for tracked in [false, true] {
            let mut e = place.open();
            ok(&mut e, Command::ToggleTrackChanges { enabled: tracked });
            select(&mut e, place, (1, 0), (3, LIST[3].len() as u32));
            let delete = Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            };
            ok(&mut e, delete);
            if tracked {
                ok(&mut e, Command::AcceptAllRevisions);
            }
            assert_eq!(place.texts(&e), ["above", "", "below"]);
            assert_eq!(fields(&mut e), 0, "{place:?} {tracked}");
        }
    }
}

/// A field from one row of a table into the next.
#[test]
fn a_row_that_is_removed_takes_its_end_along() {
    let entry = |n: u32| run(&format!("Figure {n}"));
    let rows = [
        paragraph(&[begin("TOC \\o"), entry(1)].concat()),
        paragraph(&[entry(2), mark("end")].concat()),
    ];
    for row in [0, 1] {
        let mut e = open(&[table(&rows), paragraph(&run("end"))].concat());
        assert_eq!(fields(&mut e), 1);
        let table_path = bridge::BlockPath::top(0);
        ok(&mut e, Command::DeleteRow { table_path, row });
        assert_eq!(fields(&mut e), 0, "row {row}");
        ok(&mut e, Command::Undo);
        assert_eq!(fields(&mut e), 1);
    }
}

/// The example of the issue, made with the commands of the editor.
#[test]
fn a_list_made_here_that_lost_an_end_is_text() {
    let none = "No table of figures entries found.";
    for (from, to, left) in [
        ((1, 3), (2, 2), vec!["abc", "No low"]),
        (
            (0, 2),
            (1, 3),
            vec!["abtable of figures entries found.", "below"],
        ),
    ] {
        let mut e = open(&["abc", "below"].map(|t| paragraph(&run(t))).concat());
        select(&mut e, Place::Body, (0, 3), (0, 3));
        let list = Command::InsertTableOfFigures {
            label: "Figure".into(),
            with_number: true,
        };
        ok(&mut e, list);
        assert_eq!(Place::Body.texts(&e), ["abc", none, "below"]);
        assert_eq!(fields(&mut e), 1);
        let range = BridgeLogicalRange {
            start: Place::Body.at(from),
            end: Place::Body.at(to),
        };
        ok(&mut e, Command::DeleteRange { range });
        assert_eq!(Place::Body.texts(&e), left);
        assert_eq!(fields(&mut e), 0);
        ok(&mut e, Command::Undo);
        assert_eq!(fields(&mut e), 1);
    }
}

/// A list that keeps both ends is one, and an update still finds it.
#[test]
fn a_list_that_lost_some_entries_can_be_updated() {
    for (from, to) in [((1, 3), (3, 3)), ((1, 0), (2, 0)), ((2, 0), (3, 10))] {
        let mut e = Place::Body.open();
        select(&mut e, Place::Body, from, to);
        let delete = Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        };
        ok(&mut e, delete);
        assert_eq!(e.undo.current().toc_regions().len(), 1, "{from:?}");
        assert!(e.undo.current().toc_regions()[0].closed, "{from:?}");
        fields(&mut e);
        ok(&mut e, Command::UpdateFields);
        let texts = Place::Body.texts(&e);
        assert_eq!(texts[1], "No table of figures entries found.", "{from:?}");
        let entries = texts.iter().filter(|t| t.starts_with("Fig")).count();
        assert_eq!((entries, fields(&mut e)), (0, 1), "{from:?}");
    }
}
