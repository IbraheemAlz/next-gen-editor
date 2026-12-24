//! Issue #1205 — a field that was locked in a `.doc` (Ctrl+F11) is locked here:
//! the table of the field characters says so, a table per part of the document.

use engine::{Block, DocumentTree, FieldSpan};

use crate::describe::assert_survives_a_save;
use crate::test_builder::art::ShapeSpec;
use crate::test_builder::stories::{NoteSpec, note_story};
use crate::test_builder::{DocSpec, Para, Run, build, run, sprm, streams};
use crate::{DocImport, read_doc};

/// The one that is locked, and one that is not.
const DATE: &str = " DATE \\@ \"d MMMM yyyy\" ";
const TIME: &str = " TIME ";

fn special(c: char) -> Run {
    run(&c.to_string(), sprm::special(true))
}

fn plain(text: &str) -> Run {
    run(text, Vec::new())
}

fn field(code: &str, result: &str) -> [Run; 5] {
    [
        special('\u{13}'),
        plain(code),
        special('\u{14}'),
        plain(result),
        special('\u{15}'),
    ]
}

/// `of <place> 1 January 2020 9:05`, the last two fields.
fn dated(front: Option<Run>, place: &str) -> Para {
    let mut runs: Vec<Run> = front.into_iter().collect();
    runs.push(plain(&format!("of {place} ")));
    runs.extend(field(DATE, "1 January 2020"));
    runs.push(plain(" "));
    runs.extend(field(TIME, "9:05"));
    Para::new(runs, Vec::new())
}

/// Every story with both fields: the text and a cell of it, a header, a
/// footnote, an endnote, a text box beside the text and one in the header.
fn everywhere() -> DocSpec {
    let anchor = || Some(special('\u{8}'));
    let mut text = dated(anchor(), "the text");
    let raised = [sprm::special(true), sprm::vert_align(1)].concat();
    let note = run("\u{2}", raised);
    text.runs.extend([note.clone(), note]);
    let mut cell = dated(None, "a cell");
    cell.papx = sprm::in_table(true);
    cell.mark = '\u{7}';
    let end = Para::row_end(sprm::def_table(&[0, 6000], &[]));
    let mut spec = DocSpec::new(vec![text, cell, end, Para::plain("After")]);
    let first = spec.cp_of("\u{2}");
    let note = |cp: u32, place: &str| {
        let mut paragraphs = note_story(&[""]);
        paragraphs.push(dated(None, place));
        NoteSpec {
            cp,
            numbered: true,
            paragraphs,
        }
    };
    spec.footnotes = vec![note(first, "a footnote")];
    spec.endnotes = vec![note(first + 1, "an endnote")];
    spec.headers = vec![Vec::new(); 7];
    spec.headers.push(vec![dated(anchor(), "a header")]);
    let shape = ShapeSpec {
        id: 3,
        form: Some(202),
        rect: [0, 0, 3000, 1500],
        ..ShapeSpec::default()
    };
    spec.drawings.shapes = vec![shape.clone()];
    spec.drawings.header_shapes = vec![shape];
    spec.text_boxes = vec![vec![dated(None, "a box")]];
    spec.header_text_boxes = vec![vec![dated(None, "a box of the header")]];
    spec.box_shapes = vec![3];
    spec.header_box_shapes = vec![3];
    spec.locked_fields = vec![DATE.to_owned()];
    spec
}

/// The places of the locked fields, and how many are not.
fn locks(d: &DocumentTree) -> (Vec<String>, usize) {
    let (mut locked, mut free) = (Vec::new(), 0);
    d.for_each_paragraph_anywhere(&mut |p| {
        for f in &p.fields {
            if !f.is_locked() {
                free += 1;
                continue;
            }
            assert_eq!(f.instruction, DATE.trim());
            assert_eq!(&p.text[f.start as usize..f.end as usize], "1 January 2020");
            let place = p.text.split_once("of ").expect("a place").1;
            locked.push(
                place
                    .replace(" 1 January 2020 9:05", "")
                    .replace('\u{FFFC}', ""),
            );
        }
    });
    locked.sort();
    (locked, free)
}

const PLACES: [&str; 7] = [
    "a box",
    "a box of the header",
    "a cell",
    "a footnote",
    "a header",
    "an endnote",
    "the text",
];

#[test]
fn every_part_says_which_of_its_fields_are_locked() {
    let DocImport {
        document,
        not_imported,
        ..
    } = read_doc(&build(&everywhere())).expect("it opens");
    assert_eq!(not_imported, Vec::new());
    let (locked, free) = locks(&document);
    assert_eq!(locked, PLACES);
    assert_eq!(free, PLACES.len());

    assert_survives_a_save(&document);
    let saved = format_docx::save_docx(&document).expect("it saves");
    let again = format_docx::read_docx(&saved).expect("it opens");
    assert_eq!(locks(&again.document), (locked, free));
}

/// Without the lock nothing says that a field has one.
#[test]
fn a_field_nobody_locked_is_not() {
    let mut spec = everywhere();
    spec.locked_fields = vec![" ANOTHER ".to_owned()];
    let document = read_doc(&build(&spec)).expect("it opens").document;
    assert_eq!(locks(&document), (Vec::new(), 2 * PLACES.len()));
}

#[test]
fn a_locked_table_of_contents_is_locked_as_a_whole() {
    let mut first = vec![special('\u{13}'), plain(" TOC \\o "), special('\u{14}')];
    first.push(plain("One"));
    let last = vec![plain("Two"), special('\u{15}')];
    let mut spec = DocSpec::new(vec![
        Para::new(first, Vec::new()),
        Para::new(last, Vec::new()),
        Para::plain("After"),
    ]);
    spec.locked_fields = vec![" TOC \\o ".to_owned()];
    let document = read_doc(&build(&spec)).expect("it opens").document;
    let head = |b: &Block| b.as_paragraph().expect("text").fields[0].clone();
    let head = head(&document.blocks[0]);
    assert_eq!((head.span, head.is_locked()), (Some(FieldSpan::Head), true));
    assert_survives_a_save(&document);
}

/// A table that is not there locks nothing, and the text does not need it.
#[test]
fn a_damaged_table_costs_only_the_locks() {
    let spec = everywhere();
    let whole = read_doc(&build(&spec)).expect("it opens").document;
    for (fc, lcb) in [(u32::MAX, 8u32), (0x7FFF_FFFF, 0x7FFF_FFFF), (0, 7)] {
        let (mut word, table) = streams(&spec);
        let at = 0x9A + 8 * 16; /* fcPlcfFldMom */
        word[at..at + 4].copy_from_slice(&fc.to_le_bytes());
        word[at + 4..at + 8].copy_from_slice(&lcb.to_le_bytes());
        let bytes = format_docx::opc::cfb::test_writer::build(&[
            ("WordDocument", &word),
            ("1Table", &table),
        ]);
        let got = read_doc(&bytes).expect("it opens").document;
        assert_eq!(got.to_plain_text(), whole.to_plain_text());
        let (locked, free) = locks(&got);
        assert_eq!(
            locked,
            [
                "a box",
                "a box of the header",
                "a footnote",
                "a header",
                "an endnote"
            ]
        );
        assert_eq!(free, PLACES.len() + 2);
    }
}
