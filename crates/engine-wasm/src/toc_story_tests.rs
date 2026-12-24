//! Issue #1147 — a file with a table of contents in a table cell, in the
//! content control Word puts one in, in a text box, a header, a footnote and an
//! endnote: Update Fields with the caret in each of them, saved, and read
//! again.

use super::shared_page_tests::{apply, at_scale_1};
use super::toc_home_tests::{BREAK, cell, list, paragraph};
use super::*;
use engine::{Block, NoteKind, PathStep, StoryRef, StoryRoot};
use format_docx::test_fixtures::docx_of;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn part(root: &str, content: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <{root} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"{REL}\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         {content}</{root}>"
    )
}

/// `blocks` as Word's gallery puts a table of contents in.
fn in_a_control(blocks: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"77\"/><w:docPartObj><w:docPartGallery \
         w:val=\"Table of Contents\"/><w:docPartUnique/></w:docPartObj></w:sdtPr>\
         <w:sdtContent>{blocks}</w:sdtContent></w:sdt>"
    )
}

/// A paragraph with a text box beside it that holds `blocks`.
fn text_box(blocks: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="3" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>2540000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="2540000" cy="1270000"/><wp:wrapNone/><wp:docPr id="5" name="Text Box 5"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{blocks}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r><w:r><w:t>Beside</w:t></w:r></w:p>"#
    )
}

/// A notes part of `kind`: the two separators, and note 1 with an old list.
fn notes(kind: &str) -> String {
    let line = |id: i32, line: &str| {
        format!(
            "<w:{kind} w:type=\"{line}\" w:id=\"{id}\"><w:p><w:r><w:{line}/></w:r></w:p></w:{kind}>"
        )
    };
    let note = format!("<w:{kind} w:id=\"1\">{}</w:{kind}>", list("Old"));
    let separators = line(-1, "separator") + &line(0, "continuationSeparator");
    part(&format!("w:{kind}s"), &(separators + &note))
}

/// An old list everywhere; a heading on page 2 and one on page 3.
fn lists_everywhere() -> Vec<u8> {
    let body = [
        cell(&(in_a_control(&list("Old")) + "<w:p/>")),
        text_box(&list("Old")),
        "<w:p><w:r><w:footnoteReference w:id=\"1\"/></w:r><w:r><w:endnoteReference \
         w:id=\"1\"/></w:r></w:p>"
            .to_owned(),
        BREAK.to_owned(),
        paragraph("Heading1", "First"),
        BREAK.to_owned(),
        paragraph("Heading1", "Second"),
    ];
    let document = part(
        "w:document",
        &format!(
            "<w:body>{}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rIdH\"/>\
             <w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
             w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
             </w:sectPr></w:body>",
            body.concat()
        ),
    );
    let (header, footnotes) = (part("w:hdr", &list("Old")), notes("footnote"));
    let endnotes = notes("endnote");
    docx_of(
        &document,
        &[
            ("word/header1.xml", header.as_bytes()),
            ("word/footnotes.xml", footnotes.as_bytes()),
            ("word/endnotes.xml", endnotes.as_bytes()),
        ],
        &[
            ("rIdH", &format!("{REL}/header"), "header1.xml"),
            ("rIdF", &format!("{REL}/footnotes"), "footnotes.xml"),
            ("rIdE", &format!("{REL}/endnotes"), "endnotes.xml"),
        ],
    )
}

/// Where the lists stand: a story, and the steps to the blocks in it.
fn places() -> Vec<(&'static str, StoryRef, Vec<PathStep>)> {
    let note = |kind| StoryRef::of(StoryRoot::Note(kind, 1));
    let boxed = StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(EngineBlockPath::top(1), 0)],
    };
    let home = vec![PathStep::Block(0), PathStep::Cell { row: 0, col: 0 }];
    let header = StoryRef::of(StoryRoot::Header("rIdH".into()));
    vec![
        ("a cell", StoryRef::body(), home),
        ("a text box", boxed, vec![]),
        ("a header", header, vec![]),
        ("a footnote", note(NoteKind::Footnote), vec![]),
        ("an endnote", note(NoteKind::Endnote), vec![]),
    ]
}

fn in_list(home: &[PathStep], block: u32) -> EngineBlockPath {
    let steps = home.iter().copied().chain([PathStep::Block(block)]);
    EngineBlockPath {
        steps: steps.collect(),
    }
}

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let open = Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: Some("contents.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    let loaded = apply(&mut e, open);
    assert!(
        matches!(&loaded, Event::DocumentLoaded { warnings, .. } if warnings.is_empty()),
        "nothing to tell: {loaded:?}"
    );
    e
}

/// The lines of the list there and what follows it.
fn lines(doc: &DocumentTree, story: &StoryRef, home: &[PathStep]) -> Vec<String> {
    let tree = doc.story_tree(story).expect("its story");
    let there = (0..3).map_while(|b| tree.block_at(&in_list(home, b)));
    let texts = there
        .filter_map(Block::as_paragraph)
        .map(|p| p.text.clone());
    texts.take_while(|text| !text.is_empty()).collect()
}

const NEW: [&str; 3] = ["First\t2", "Second\t3", "Behind"];

#[test]
fn one_update_brings_every_list_up_to_date_and_a_save_keeps_them() {
    let bytes = lists_everywhere();
    let mut e = open(bytes.clone());
    let steps = e.undo.depth();
    for (what, story, home) in places() {
        let old = lines(e.undo.current(), &story, &home);
        assert_eq!(old, ["Old", "Behind"], "{what}");
    }
    let Event::DocumentSaved { bytes: same, .. } = e.save_docx_bytes("test") else {
        panic!("saved");
    };
    let part_of = |bytes: &[u8], name: &str| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).expect("a zip");
        let mut text = String::new();
        let mut part = zip.by_name(name).expect("its part");
        std::io::Read::read_to_string(&mut part, &mut text).expect("text");
        text
    };
    for name in ["document", "header1", "footnotes", "endnotes"] {
        let name = format!("word/{name}.xml");
        assert_eq!(part_of(&same, &name), part_of(&bytes, &name), "{name}");
    }

    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "one step");
    for (what, story, home) in places() {
        assert_eq!(lines(e.undo.current(), &story, &home), NEW, "{what}");
    }
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "nothing left to update");

    let Event::DocumentSaved { bytes: saved, .. } = e.save_docx_bytes("test") else {
        panic!("saved");
    };
    for name in ["document", "header1", "footnotes", "endnotes"] {
        let xml = part_of(&saved, &format!("word/{name}.xml"));
        let marks = |kind: &str| xml.matches(&format!("fldCharType=\"{kind}\"")).count();
        assert_eq!(marks("begin"), marks("end"), "{name}: {xml}");
        assert!(!xml.contains(">Old<"), "{name}");
    }
    let xml = part_of(&saved, "word/document.xml");
    let control = xml.find("<w:sdtContent>").expect("the control");
    let end = xml.find("</w:sdtContent>").expect("its end");
    let inside = &xml[control..end];
    for text in ["First", "Second", "Behind"] {
        assert_eq!(inside.matches(&format!(">{text}<")).count(), 1, "{inside}");
    }

    let mut again = open(saved);
    let steps = again.undo.depth();
    for (what, story, home) in places() {
        assert_eq!(lines(again.undo.current(), &story, &home), NEW, "{what}");
    }
    apply(&mut again, Command::UpdateFields);
    assert_eq!(again.undo.depth(), steps, "up to date");

    apply(&mut e, Command::Undo);
    for (what, story, home) in places() {
        let old = lines(e.undo.current(), &story, &home);
        assert_eq!(old, ["Old", "Behind"], "{what}: taken back");
    }
}

/// The caret stays in its story, behind the letters it stood behind.
#[test]
fn the_caret_stays_in_the_story_whose_list_changes() {
    for (what, story, home) in places() {
        let mut e = open(lists_everywhere());
        let entry = e.story_entry(&story).expect("a way in").expect("there");
        e.enter_story(entry);
        assert_eq!(e.story_active(), !story.is_body(), "{what}");
        let at =
            |block: u32, offset: u32| to_bridge_pos(EnginePos::new(in_list(&home, block), offset));
        let caret = at(1, 3);
        let range = bridge::LogicalRange {
            start: caret.clone(),
            end: caret.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret });
        apply(&mut e, Command::UpdateFields);
        assert_eq!(e.story_active(), !story.is_body(), "{what}: still there");
        let now = e.selection.as_ref().expect("a caret").caret.clone();
        assert_eq!(now, at(2, 3), "{what}");

        /* What is typed goes on behind it. */
        let letter = Command::InsertText {
            at: None,
            text: "X".into(),
        };
        apply(&mut e, letter);
        let there = lines(e.undo.current(), &story, &home);
        assert_eq!(there, ["First\t2", "Second\t3", "BehXind"], "{what}");
    }
}
