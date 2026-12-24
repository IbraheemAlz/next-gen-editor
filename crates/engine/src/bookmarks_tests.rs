//! Bookmarks (issue #866): the name rule, the list, add / delete, and what
//! typing, Enter and deleting do to one. The words of each edit rule are
//! Word's own documentation ("Troubleshoot bookmarks").

use super::*;
use crate::{Bookmark, MarkerRole, RowDelete, Table, TableCell, TableRow, is_hidden_bookmark};

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into_iter().collect();
    d
}

fn text_doc(lines: &[&str]) -> DocumentTree {
    doc_of(lines.iter().map(|t| para(t)).collect())
}

/// `intro`, a table `A B / C D`, `outro`.
fn table_doc() -> DocumentTree {
    let cell = |t: &str| TableCell {
        blocks: vec![para(t)],
        ..Default::default()
    };
    let row = |a: &str, b: &str| TableRow {
        cells: vec![cell(a), cell(b)],
        ..Default::default()
    };
    let table = Table {
        grid: vec![2000; 2],
        rows: vec![row("A", "B"), row("C", "D")].into(),
        dirty: true,
        ..Default::default()
    };
    doc_of(vec![para("intro"), Block::Table(table), para("outro")])
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn in_cell(row: u32, col: u32, offset: u32) -> LogicalPos {
    let steps = vec![
        PathStep::Block(1),
        PathStep::Cell { row, col },
        PathStep::Block(0),
    ];
    LogicalPos::new(BlockPath { steps }, offset)
}

fn mark(doc: &DocumentTree, name: &str, start: LogicalPos, end: LogicalPos) -> DocumentTree {
    doc.with_bookmark(&StoryRef::body(), name, &start, &end)
        .expect("a bookmark is added")
}

/// `name start..end` of each bookmark, a position as `block:offset`.
fn list(doc: &DocumentTree) -> Vec<String> {
    let place = |at: &LogicalPos| {
        let steps: Vec<String> = at
            .path
            .steps
            .iter()
            .map(|s| match s {
                PathStep::Block(i) => i.to_string(),
                PathStep::Cell { row, col } => format!("r{row}c{col}"),
            })
            .collect();
        format!("{}:{}", steps.join("/"), at.offset)
    };
    doc.bookmarks()
        .iter()
        .map(|b| format!("{} {}..{}", b.name, place(&b.start), place(&b.end)))
        .collect()
}

#[test]
fn a_name_starts_with_a_letter_and_holds_letters_digits_and_underscores() {
    let forty = "a".repeat(40);
    for ok in [
        "Intro",
        "x",
        "part_2",
        "فصل_١",
        "Überblick",
        "第1章",
        &forty,
    ] {
        assert_eq!(check_bookmark_name(ok), Ok(()), "{ok}");
    }
    let forty_one = "a".repeat(41);
    for (name, why) in [
        ("", BookmarkNameError::Empty),
        ("1st", BookmarkNameError::FirstCharacter),
        ("_Ref1", BookmarkNameError::FirstCharacter),
        ("two words", BookmarkNameError::Character(' ')),
        ("a-b", BookmarkNameError::Character('-')),
        ("a.b", BookmarkNameError::Character('.')),
        (&forty_one, BookmarkNameError::TooLong),
    ] {
        assert_eq!(check_bookmark_name(name), Err(why), "{name}");
    }
    assert!(is_hidden_bookmark("_GoBack") && !is_hidden_bookmark("Go_Back"));
}

#[test]
fn a_bookmark_covers_a_selection_or_marks_a_place() {
    let doc = text_doc(&["one two three", "four"]);
    let doc = mark(&doc, "Words", at(0, 4), at(1, 2));
    let doc = mark(&doc, "Here", at(0, 7), at(0, 7));
    assert_eq!(list(&doc), ["Words 0:4..1:2", "Here 0:7..0:7"]);
    /* The ends arrive in either order and never split a character. */
    let doc = mark(&text_doc(&["aé"]), "End", at(0, 2), at(0, 0));
    assert_eq!(list(&doc), ["End 0:0..0:1"]);
    let nowhere = text_doc(&["x"]).with_bookmark(&StoryRef::body(), "Lost", &at(7, 0), &at(7, 0));
    assert!(nowhere.is_none());
}

#[test]
fn a_name_is_unique_and_adding_it_again_moves_it() {
    let doc = mark(&text_doc(&["one", "two"]), "Mark", at(0, 0), at(0, 3));
    /* Exactly there already: nothing to do. */
    let again = doc.with_bookmark(&StoryRef::body(), "Mark", &at(0, 0), &at(0, 3));
    assert!(again.is_none());
    let doc = mark(&doc, "MARK", at(1, 1), at(1, 2));
    assert_eq!(list(&doc), ["MARK 1:1..1:2"]);
}

#[test]
fn deleting_a_bookmark_keeps_its_text_and_the_others() {
    let doc = mark(&text_doc(&["one two"]), "A", at(0, 0), at(0, 7));
    let doc = mark(&doc, "B", at(0, 4), at(0, 7));
    let doc = doc.without_bookmark("a").expect("A is there");
    assert_eq!(list(&doc), ["B 0:4..0:7"]);
    assert_eq!(doc.blocks[0].as_paragraph().unwrap().text, "one two");
    assert!(doc.without_bookmark("A").is_none());
}

#[test]
fn a_table_of_contents_bookmark_is_listed_hidden_and_can_go() {
    let mut doc = text_doc(&["Heading"]);
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        p.bookmarks.push(Bookmark {
            name: "_Toc1".into(),
            id: None,
        });
    }
    assert_eq!(list(&doc), ["_Toc1 0:0..0:7"]);
    let doc = doc.without_bookmark("_Toc1").expect("it is there");
    assert_eq!(list(&doc), Vec::<String>::new());
}

#[test]
fn bookmarks_between_blocks_are_read_moved_and_deleted() {
    let mut doc = text_doc(&["one", "two", "three"]);
    let verbatim = |xml: &str| BodyFragment::Verbatim {
        xml: xml.as_bytes().to_vec(),
    };
    *doc.blocks[1].body_xml_mut() = Some(Box::new(BodyPassthrough {
        before: vec![verbatim(
            "\n  <w:bookmarkStart w:id=\"3\" w:name=\"Two\"/>\n  ",
        )],
        after: vec![verbatim("<w:bookmarkEnd w:id=\"3\"></w:bookmarkEnd>")],
        placeholders: Vec::new(),
    }));
    assert_eq!(list(&doc), ["Two 1:0..2:0"]);
    let gone = doc.without_bookmark("Two").expect("it is there");
    assert_eq!(list(&gone), Vec::<String>::new());
    let left = gone.blocks[1].body_xml().expect("the white space stays");
    assert_eq!(left.before.len(), 1);
    assert!(left.after.is_empty());
    /* Its id is taken. */
    let doc = mark(&doc, "Other", at(0, 0), at(0, 0));
    let p = doc.blocks[0].as_paragraph().unwrap();
    let xml = &p.source_markup.as_ref().unwrap().markers[0].xml;
    assert_eq!(
        String::from_utf8_lossy(xml),
        "<w:bookmarkStart w:id=\"4\" w:name=\"Other\"/>"
    );
}

#[test]
fn text_joins_a_bookmark_at_its_start_and_inside_but_not_at_its_end() {
    let doc = mark(&text_doc(&["one two three"]), "Two", at(0, 4), at(0, 7));
    assert_eq!(list(&doc.insert_text(at(0, 4), "a ")), ["Two 0:4..0:9"]);
    assert_eq!(list(&doc.insert_text(at(0, 5), "a ")), ["Two 0:4..0:9"]);
    assert_eq!(list(&doc.insert_text(at(0, 7), "a ")), ["Two 0:4..0:7"]);
    assert_eq!(list(&doc.insert_text(at(0, 0), "a ")), ["Two 0:6..0:9"]);
    let place = mark(&text_doc(&["one"]), "Here", at(0, 1), at(0, 1));
    assert_eq!(list(&place.insert_text(at(0, 1), "xx")), ["Here 0:1..0:1"]);
}

/// What `xml` markers of one paragraph `ab` look like after `X` was typed
/// between the letters, where they all stand: `ab` with each marker as its
/// first letters.
fn typed_among(markers: &[(&str, MarkerRole)]) -> String {
    let mut p = Paragraph {
        text: "ab".into(),
        ..Default::default()
    };
    let markers = markers.iter().map(|(xml, role)| SourceMarker {
        role: role.clone(),
        ..SourceMarker::verbatim(1, xml.as_bytes().to_vec())
    });
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: 2,
        markers: markers.collect(),
        ..Default::default()
    }));
    let doc = doc_of(vec![Block::Paragraph(p)]).insert_text(at(0, 1), "X");
    let p = doc.nth_paragraph(0).expect("the paragraph");
    let markers = &p.source_markup.as_deref().expect("its markup").markers;
    let ahead: Vec<&str> = markers
        .iter()
        .filter(|m| m.at == 1)
        .map(|m| std::str::from_utf8(&m.xml).expect("xml"))
        .collect();
    let behind = markers.iter().filter(|m| m.at == 2).count();
    assert_eq!(ahead.len() + behind, markers.len());
    ahead.join("")
}

#[test]
fn typing_goes_behind_a_bookmark_but_in_front_of_what_encloses_it() {
    let v = MarkerRole::Verbatim;
    let (start, end) = (
        r#"<w:bookmarkStart w:id="4" w:name="Here"/>"#,
        r#"<w:bookmarkEnd w:id="4"/>"#,
    );
    let spelling = r#"<w:proofErr w:type="spellEnd"/>"#;
    assert_eq!(
        typed_among(&[(start, v.clone()), (end, v.clone())]),
        [start, end].concat()
    );
    assert_eq!(typed_among(&[(spelling, v.clone()), (end, v.clone())]), end);
    /* A control ends here and the bookmark around it too: the text goes
    into the control, so into the bookmark. */
    let control = ("</w:sdtContent></w:sdt>", MarkerRole::Close { id: 1 });
    assert_eq!(typed_among(&[control, (end, v.clone())]), "");
    let field = (
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
        MarkerRole::Content,
    );
    assert_eq!(typed_among(&[field, (end, v.clone())]), "");
    /* Word's mark of the last edit follows the typing. */
    let last_edit = r#"<w:bookmarkStart w:id="0" w:name="_GoBack"/>"#;
    let last_edit_end = r#"<w:bookmarkEnd w:id="0"/>"#;
    let both = [(end, v.clone()), (last_edit, v.clone()), (last_edit_end, v)];
    assert_eq!(typed_among(&both), end);
}

#[test]
fn deleting_part_keeps_the_bookmark_on_the_rest_and_deleting_all_deletes_it() {
    let doc = mark(&text_doc(&["one two three"]), "Two", at(0, 4), at(0, 7));
    let cut = |s, e| list(&doc.delete_range(at(0, s), at(0, e)));
    assert_eq!(cut(2, 5), ["Two 0:2..0:4"]);
    assert_eq!(cut(5, 9), ["Two 0:4..0:5"]);
    assert_eq!(cut(5, 6), ["Two 0:4..0:6"]);
    assert_eq!(cut(4, 7), Vec::<String>::new());
    assert_eq!(cut(0, 13), Vec::<String>::new());
    let place = mark(&text_doc(&["one"]), "Here", at(0, 1), at(0, 1));
    let cut = |s, e| list(&place.delete_range(at(0, s), at(0, e)));
    assert_eq!(cut(0, 2), Vec::<String>::new());
    assert_eq!(cut(1, 2), ["Here 0:1..0:1"]);
    assert_eq!(cut(0, 1), ["Here 0:0..0:0"]);
}

#[test]
fn a_bookmark_survives_a_deletion_across_paragraphs_by_the_same_rules() {
    let doc = text_doc(&["one", "two", "three"]);
    let cut = |doc: &DocumentTree, s, e| list(&doc.delete_range(s, e));
    /* Its end goes with the middle paragraph: it ends at the join. */
    let tail = mark(&doc, "Tail", at(0, 1), at(1, 2));
    assert_eq!(cut(&tail, at(0, 2), at(2, 1)), ["Tail 0:1..0:2"]);
    /* Its start goes: it starts at the join. */
    let head = mark(&doc, "Head", at(1, 1), at(2, 3));
    assert_eq!(cut(&head, at(0, 2), at(2, 1)), ["Head 0:2..0:4"]);
    /* Around the range: both ends stay where the text is. */
    let around = mark(&doc, "Around", at(0, 0), at(2, 5));
    assert_eq!(cut(&around, at(0, 2), at(2, 1)), ["Around 0:0..0:6"]);
    /* Covered: gone, whether it lies in one paragraph or reaches the ends. */
    let whole = mark(&doc, "Whole", at(1, 0), at(1, 3));
    assert_eq!(cut(&whole, at(0, 2), at(2, 1)), Vec::<String>::new());
    let exact = mark(&doc, "Exact", at(0, 2), at(2, 1));
    assert_eq!(cut(&exact, at(0, 2), at(2, 1)), Vec::<String>::new());
}

#[test]
fn joining_two_paragraphs_keeps_the_bookmarks_at_the_join() {
    let doc = text_doc(&["one", "two"]);
    let doc = mark(&doc, "First", at(0, 0), at(0, 3));
    let doc = mark(&doc, "Second", at(1, 0), at(1, 3));
    let joined = doc.delete_range(at(0, 3), at(1, 0));
    assert_eq!(list(&joined), ["First 0:0..0:3", "Second 0:3..0:6"]);
    let place = mark(&text_doc(&["one", ""]), "Here", at(1, 0), at(1, 0));
    assert_eq!(
        list(&place.delete_range(at(0, 3), at(1, 0))),
        ["Here 0:3..0:3"]
    );
}

#[test]
fn enter_leaves_both_ends_where_they_were() {
    let doc = mark(&text_doc(&["one two three"]), "Two", at(0, 4), at(0, 7));
    let split = |offset| list(&doc.split_paragraph(at(0, offset)));
    assert_eq!(split(5), ["Two 0:4..1:2"]);
    assert_eq!(split(4), ["Two 0:4..1:3"]);
    assert_eq!(split(7), ["Two 0:4..0:7"]);
    assert_eq!(split(2), ["Two 1:2..1:5"]);
}

#[test]
fn a_bookmark_reaches_into_and_over_a_table() {
    let doc = table_doc();
    let cell = mark(&doc, "Cell", in_cell(0, 1, 0), in_cell(0, 1, 1));
    assert_eq!(list(&cell), ["Cell 1/r0c1/0:0..1/r0c1/0:1"]);
    let across = mark(&doc, "Across", at(0, 2), at(2, 3));
    let across = mark(&across, "Inner", in_cell(1, 0, 0), in_cell(1, 0, 1));
    /* Backspace over the first row and the text before it. */
    let (cut, caret) = across.delete_range_at(at(0, 3), in_cell(0, 0, 0), RowDelete::Remove);
    assert_eq!(caret, at(0, 3));
    assert_eq!(
        list(&cut),
        ["Across 0:2..2:3", "Inner 1/r0c0/0:0..1/r0c0/0:1"]
    );
    /* A bookmark that ends in a removed row ends where the range closed. */
    let into = mark(&doc, "Into", at(0, 1), in_cell(0, 1, 1));
    let (cut, _) = into.delete_range_at(at(0, 3), in_cell(0, 0, 0), RowDelete::Remove);
    assert_eq!(list(&cut), ["Into 0:1..0:3"]);
    /* The whole table goes. */
    let table = BlockPath::top(1);
    let (cut, _) = into.delete_whole_table(&table).expect("there is a table");
    assert_eq!(list(&cut), ["Into 0:1..1:0"]);
    let (cut, _) = cell.delete_whole_table(&table).expect("there is a table");
    assert!(list(&cut).is_empty());
}

#[test]
fn a_story_keeps_its_own_bookmarks_in_the_one_namespace() {
    let mut doc = text_doc(&["body"]);
    doc.headers.insert("rId7".into(), vec![para("header text")]);
    let header = doc
        .story_refs()
        .into_iter()
        .find(|s| !s.is_body())
        .expect("the header is a story");
    let doc = doc
        .with_bookmark(&header, "Top", &at(0, 0), &at(0, 6))
        .expect("added");
    assert!(doc.bookmarks().is_empty());
    let (story, found) = doc.bookmark("top").expect("found by any case");
    assert_eq!((story, found.end), (header, at(0, 6)));
    let doc = mark(&doc, "Top", at(0, 0), at(0, 4));
    assert_eq!(doc.all_bookmarks().len(), 1);
    assert_eq!(list(&doc), ["Top 0:0..0:4"]);
}

#[test]
fn a_fresh_name_and_a_fresh_id_meet_none_in_use() {
    let doc = mark(&text_doc(&["one"]), "_Ref100000001", at(0, 0), at(0, 1));
    assert_eq!(doc.fresh_bookmark_name("_Ref"), "_Ref100000002");
    let xml = |doc: &DocumentTree| {
        let p = doc.blocks[0].as_paragraph().unwrap().clone();
        let markers = p.source_markup.unwrap().markers;
        String::from_utf8(markers.into_iter().flat_map(|m| m.xml).collect()).unwrap()
    };
    let doc = mark(&doc, "Next", at(0, 2), at(0, 2));
    assert_eq!(
        xml(&doc),
        "<w:bookmarkStart w:id=\"0\" w:name=\"_Ref100000001\"/><w:bookmarkEnd w:id=\"0\"/>\
         <w:bookmarkStart w:id=\"1\" w:name=\"Next\"/><w:bookmarkEnd w:id=\"1\"/>"
    );
}

/// Issue #1402 — the bookmark of a cross-reference begins with its line. The
/// line is copied by itself, among others, down to the next one, or in part.
#[test]
fn a_bookmark_that_begins_with_a_copied_line_goes_along_whole() {
    let doc = text_doc(&["See it.", "Figure 1 - Sales", "end"]);
    let caption = mark(&doc, "_Ref1", at(1, 0), at(1, 8));
    let heading = mark(&doc, "_Ref1", at(1, 0), at(1, 16));
    let with_its_mark = mark(&doc, "_Ref1", at(1, 0), at(2, 0));
    let (number, line) = (vec![(1, 0), (1, 8)], vec![(1, 0), (1, 16)]);
    for (doc, from, to, end_mark, wanted) in [
        (&caption, at(1, 0), at(1, 16), false, &number),
        (&caption, at(1, 0), at(1, 16), true, &number),
        (&caption, at(0, 0), at(1, 16), false, &number),
        (&caption, at(0, 3), at(2, 0), false, &number),
        (&caption, at(1, 5), at(1, 16), false, &vec![]),
        (&caption, at(0, 0), at(1, 0), false, &vec![]),
        (&heading, at(1, 0), at(1, 16), true, &line),
        (&heading, at(1, 0), at(2, 0), false, &line),
        (&with_its_mark, at(1, 0), at(1, 16), true, &line),
        (&with_its_mark, at(1, 0), at(1, 16), false, &vec![]),
        (&with_its_mark, at(1, 0), at(2, 0), false, &line),
        (
            &with_its_mark,
            at(1, 0),
            at(2, 3),
            false,
            &vec![(1, 0), (2, 0)],
        ),
    ] {
        let targets = doc.range_targets_with_end_mark(&from, &to, end_mark);
        let covered = Covered::by(doc, &targets);
        let ends = covered.ends.iter();
        let ends = ends.map(|(at, _)| (at.path.top_block_index(), at.offset));
        let ends: Vec<_> = ends.collect();
        assert_eq!(ends, *wanted, "{:?}: {from:?} to {to:?}", list(doc));
        assert_eq!(covered.names.len(), wanted.len() / 2);
    }
}
