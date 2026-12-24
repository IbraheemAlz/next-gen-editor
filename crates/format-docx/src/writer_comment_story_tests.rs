//! Issue #264 — the comments a file brings into its headers, footers, notes and
//! text boxes: an edit of their text, an answer, a deletion, and a save that
//! changes nothing.

use super::comment_sides_tests::{part, save, state};
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{
    STORY_COMMENTS, package_with_document_xml, story_comments_docx, zip_entries,
};
use engine::{BlockPath, LogicalPos, StoryRef};
use std::io::{Cursor, Read};

/// The parts that hold text, and what they say.
fn stories(bytes: &[u8]) -> Vec<(&'static str, String)> {
    let names = ["document", "header1", "footer1", "footnotes", "endnotes"];
    let read = |name| part(bytes, &format!("word/{name}.xml")).expect("the part");
    names.map(|name| (name, read(name))).into()
}

/// The words comment `id` is on.
fn about(doc: &DocumentTree, id: u32) -> Option<String> {
    let (story, start, end) = doc.comment_place(id)?;
    let tree = match story.is_body() {
        true => doc.clone(),
        false => doc.story_tree(&story)?,
    };
    Some(tree.text_range(start, end))
}

/// How many marks of comment `id` the file has.
fn marks(bytes: &[u8], id: u32) -> usize {
    let of = |kind: &str| format!("<w:comment{kind} w:id=\"{id}\"/>");
    let kinds = ["RangeStart", "RangeEnd", "Reference"].map(of);
    let count = |xml: &String| {
        kinds
            .iter()
            .map(|k| xml.matches(k.as_str()).count())
            .sum::<usize>()
    };
    stories(bytes).iter().map(|(_, xml)| count(xml)).sum()
}

fn typed_in(doc: &DocumentTree, story: &StoryRef, at: LogicalPos) -> DocumentTree {
    if story.is_body() {
        return doc.insert_text(at, "see ");
    }
    let tree = doc.story_tree(story).unwrap().insert_text(at, "see ");
    doc.with_story_edit(story, &tree).unwrap()
}

#[test]
fn every_comment_is_read_where_it_stands_and_a_save_leaves_the_file_as_it_is() {
    let source = story_comments_docx();
    let archive = read_docx(&source).unwrap();
    let doc = &archive.document;
    for (id, words) in STORY_COMMENTS {
        assert_eq!(about(doc, id).as_deref(), Some(words), "comment {id}");
    }
    let of_stories: Vec<u32> = doc.story_comments().iter().map(|c| c.id).collect();
    assert_eq!(
        of_stories,
        [6, 1, 2, 8, 7, 3, 4, 5],
        "in the order of the stories"
    );
    assert_eq!(state(doc, 2), (false, Some(1)), "a thread");
    let saved = save(&archive, doc);
    assert_eq!(stories(&saved), stories(&source));
}

/// Text put in front of a comment writes its paragraph anew.
#[test]
fn an_edit_beside_a_comment_keeps_it_on_its_words() {
    let source = story_comments_docx();
    let archive = read_docx(&source).unwrap();
    for (id, words) in STORY_COMMENTS {
        let (story, start, _) = archive.document.comment_place(id).unwrap();
        let front = LogicalPos::new(start.path.clone(), 0);
        let doc = typed_in(&archive.document, &story, front);
        let saved = save(&archive, &doc);
        let again = read_docx(&saved).unwrap().document;
        assert_eq!(about(&again, id).as_deref(), Some(words), "comment {id}");
        let place = again.comment_place(id).unwrap();
        assert_eq!(
            (&place.0, place.1.offset),
            (&story, start.offset + 4),
            "comment {id}"
        );
        for (other, _) in STORY_COMMENTS {
            let was = marks(&source, other);
            assert_eq!(marks(&saved, other), was, "comment {other} beside {id}");
        }
    }
}

#[test]
fn a_deleted_comment_leaves_no_mark_in_any_part() {
    let source = story_comments_docx();
    let archive = read_docx(&source).unwrap();
    let before = stories(&source);
    for (id, _) in STORY_COMMENTS {
        let gone: &[u32] = if id == 1 { &[1, 2] } else { &[id] };
        let doc = archive.document.delete_comment(id);
        assert_eq!(doc.comment_place(id), None);
        let saved = save(&archive, &doc);
        let listed = part(&saved, "word/comments.xml").unwrap();
        for (other, _) in STORY_COMMENTS {
            let kept = !gone.contains(&other);
            let was = if kept { marks(&source, other) } else { 0 };
            assert_eq!(marks(&saved, other), was, "comment {other}, {id} deleted");
            let row = format!("<w:comment w:id=\"{other}\"");
            assert_eq!(listed.contains(&row), kept, "comment {other}, {id} deleted");
        }
        /* The other parts keep their bytes, and this one its text. */
        let after = stories(&saved);
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1, "comment {id}");
        let again = read_docx(&saved).unwrap().document;
        assert_eq!(again.to_plain_text(), archive.document.to_plain_text());
    }
    /* Also when the part is written anew, and the edit is in it. */
    for id in [0, 1, 3, 4, 5] {
        let (story, start, _) = archive.document.comment_place(id).unwrap();
        let edited = typed_in(&archive.document, &story, LogicalPos::new(start.path, 0));
        let saved = save(&archive, &edited.delete_comment(id));
        assert_eq!(marks(&saved, id), 0, "comment {id}");
        assert_eq!(marks(&saved, 8), 3, "comment {id}");
        let parts = stories(&saved);
        let typed = parts.iter().filter(|(_, xml)| xml.contains("see ")).count();
        assert_eq!(typed, 1, "the text typed beside comment {id}");
    }
}

#[test]
fn an_answer_stands_where_its_comment_does() {
    let source = story_comments_docx();
    let archive = read_docx(&source).unwrap();
    for (parent, words) in STORY_COMMENTS.into_iter().filter(|(id, _)| *id != 2) {
        let date = "2026-12-24T10:00:00Z".to_owned();
        let (doc, id) = (archive.document)
            .reply_to_comment(parent, "answer".into(), "B".into(), date)
            .unwrap();
        let saved = save(&archive, &doc);
        let again = read_docx(&saved).unwrap().document;
        assert_eq!(state(&again, id), (false, Some(parent)));
        assert_eq!(
            about(&again, id).as_deref(),
            Some(words),
            "an answer to {parent}"
        );
        assert_eq!(again.comment_place(id), again.comment_place(parent));
        assert_eq!(
            marks(&saved, id),
            marks(&source, parent),
            "an answer to {parent}"
        );
        assert_eq!(marks(&saved, parent), marks(&source, parent));
        /* And it goes with its comment. */
        let archive = read_docx(&saved).unwrap();
        let saved = save(&archive, &archive.document.delete_comment(parent));
        assert_eq!((marks(&saved, parent), marks(&saved, id)), (0, 0));
    }
}

/// `bytes` with `xml` as the part `name`.
fn with_part(bytes: &[u8], name: &str, xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if entry.name() == name {
            content = xml.as_bytes().to_vec();
        }
        entries.push((entry.name().to_owned(), content));
    }
    let entries = entries.iter().map(|(n, b)| (n.as_str(), b.as_slice()));
    zip_entries(entries.collect())
}

/// `doc` without object number `nth` of its paragraph `block`: the mark of a
/// note, a text box.
fn without_object(doc: &DocumentTree, block: u32, nth: usize) -> DocumentTree {
    let place = |offset| LogicalPos::new(BlockPath::top(block), offset);
    let p = doc.paragraph_at_path(&BlockPath::top(block)).unwrap();
    let at = p.inline_objects[nth].at;
    doc.delete_range(place(at), place(at + 3))
}

/// Issues #1286 / #1431 — a comment on the text of a deleted note, or of a box
/// that went from the body or the header, is not in the saved file, nor is an
/// answer to it. The document keeps both, for Undo. One that the file marks
/// nowhere stays, and so does any of a document that does not say where its
/// comments were: one restored from a snapshot of before.
#[test]
fn a_comment_goes_with_the_note_or_the_box_it_is_on() {
    const PARTS: [&str; 2] = ["word/comments.xml", "word/commentsExtended.xml"];
    let source = story_comments_docx();
    let nowhere = r#"<w:comment w:id="9" w:author="C"><w:p><w:r><w:t>9</w:t></w:r></w:p></w:comment></w:comments>"#;
    let comments = part(&source, PARTS[0]).unwrap();
    let comments = comments.replace("</w:comments>", nowhere);
    let source = with_part(&source, PARTS[0], &comments);
    let archive = read_docx(&source).unwrap();
    let opened = &archive.document;
    assert_eq!(opened.comment_place(9), None);
    let (header, ..) = opened.comment_place(1).unwrap();
    for id in [4, 5, 6, 7] {
        let row = comments.find(&format!("<w:comment w:id=\"{id}\"")).unwrap();
        let (before, rest) = comments.split_at(row);
        let left = format!("{before}{}", rest.split_once("</w:comment>").unwrap().1);

        let date = "2026-12-24T10:00:00Z".to_owned();
        let (answered, answer) = opened
            .reply_to_comment(id, "answer".into(), "B".into(), date)
            .unwrap();
        for doc in [opened, &answered] {
            let less = match id {
                4 => without_object(doc, 0, 0),
                5 => without_object(doc, 0, 1),
                6 => without_object(doc, 1, 0),
                _ => {
                    let tree = without_object(&doc.story_tree(&header).unwrap(), 2, 0);
                    doc.with_story_edit(&header, &tree).unwrap()
                }
            };
            assert_eq!(less.comment_defs.len(), doc.comment_defs.len(), "for Undo");
            let saved = save(&archive, &less);
            assert_eq!((marks(&saved, id), marks(&saved, answer)), (0, 0));
            let [listed, extended] = PARTS.map(|name| part(&saved, name).unwrap());
            assert_eq!(listed, left, "comment {id}");
            assert_eq!(extended, part(&source, PARTS[1]).unwrap(), "comment {id}");

            let mut unsaid = less.clone();
            for def in unsaid.comment_defs.values_mut() {
                def.placed = false;
            }
            let kept = part(&save(&archive, &unsaid), PARTS[0]).unwrap();
            assert!(kept.contains(&format!("<w:comment w:id=\"{id}\"")));
        }
        let undone = part(&save(&archive, &answered), PARTS[0]).unwrap();
        assert!(undone.contains("comment ") && undone.contains("answer"));
        assert!(undone.starts_with(comments.strip_suffix("</w:comments>").unwrap()));
    }
}

/// LibreOffice marks a comment on a place by its reference alone.
#[test]
fn a_comment_with_a_reference_and_no_range_is_one() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let run = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
    let xml = format!(
        "<w:document xmlns:w=\"{w}\"><w:body><w:p>{}<w:r><w:commentReference w:id=\"4\"/></w:r>{}</w:p>\
         <w:sectPr/></w:body></w:document>",
        run("ab"),
        run("cd"),
    );
    let comments = format!(
        "<w:comments xmlns:w=\"{w}\"><w:comment w:id=\"4\" w:author=\"A\"><w:p>{}</w:p></w:comment></w:comments>",
        run("why")
    );
    let package = package_with_document_xml(&xml, &[("word/comments.xml", comments.as_bytes())]);
    let archive = read_docx(&package).unwrap();
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let place = |doc: &DocumentTree| {
        let r = doc.comment_ranges[0].clone();
        assert_eq!((r.id, doc.comment_ranges.len()), (4, 1));
        assert_eq!(r.start, r.end);
        r.start
    };
    assert_eq!(place(&archive.document), at(2));
    let main = |bytes: &[u8]| part(bytes, "word/document.xml").unwrap();
    assert_eq!(main(&save(&archive, &archive.document)), xml);

    let edited = archive.document.insert_text(at(0), "x");
    let saved = save(&archive, &edited);
    assert_eq!(place(&read_docx(&saved).unwrap().document), at(3));
    assert_eq!(
        main(&saved).matches("<w:comment").count(),
        1,
        "nothing is added"
    );

    let answered = edited.reply_to_comment(4, "a".into(), "B".into(), String::new());
    let saved = save(&archive, &answered.unwrap().0);
    let again = read_docx(&saved).unwrap().document;
    assert_eq!(again.comment_ranges.len(), 2);
    let saved = save(&archive, &archive.document.delete_comment(4));
    assert!(!main(&saved).contains("<w:comment"));

    /* Its paragraph gone, it moves to the next one, and is marked there. */
    let two = archive
        .document
        .split_paragraph(at(0))
        .insert_text(at(0), "above");
    assert_eq!(place(&two), LogicalPos::new(BlockPath::top(1), 2));
    let cut = two.delete_range(at(2), LogicalPos::new(BlockPath::top(1), 4));
    let saved = save(&archive, &cut);
    assert_eq!(place(&read_docx(&saved).unwrap().document), at(2));
}
