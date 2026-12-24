//! What a save makes of footnotes and endnotes: the look of their marks
//! (issue #1115).

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{note_separators, notes_docx};
use engine::{BlockPath, LogicalPos, NoteKind};

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

/// `footnote` or `endnote`.
fn part_of(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Footnote => "footnote",
        NoteKind::Endnote => "endnote",
    }
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset,
    }
}

fn read(docx: &[u8]) -> DocumentTree {
    read_docx(docx).expect("read").document
}

fn save(doc: &DocumentTree) -> Vec<u8> {
    save_docx(doc).expect("save")
}

/// The parts of a package by name.
fn parts(docx: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx)).expect("zip");
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).expect("entry");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).expect("part");
        out.insert(file.name().to_string(), bytes);
    }
    out
}

fn text_of(docx: &[u8], name: &str) -> String {
    let part = parts(docx).remove(name).unwrap_or_default();
    String::from_utf8(part).expect("utf-8")
}

/// The number names Word's style in the text and in front of the note, and the
/// file defines it, once: a document made here and one that lacked it.
#[test]
fn an_inserted_mark_is_saved_in_word_s_style() {
    let body = "<w:p><w:r><w:t>word</w:t></w:r></w:p><w:sectPr/>";
    let file = read(&notes_docx(body, "", "", "", ""));
    for kind in KINDS {
        let (part, style) = (part_of(kind), kind.mark_style());
        let run =
            |inner: &str| format!("<w:r><w:rPr><w:rStyle w:val=\"{style}\"/></w:rPr>{inner}</w:r>");
        for doc in [file.clone(), DocumentTree::from_text("word")] {
            let (doc, id) = doc.insert_note_at(at(4), kind);
            let saved = save(&doc);
            let text = text_of(&saved, "word/document.xml");
            let reference = run(&format!("<w:{part}Reference w:id=\"{id}\"/>"));
            assert!(text.contains(&reference), "{text}");
            let notes = text_of(&saved, &format!("word/{part}s.xml"));
            assert!(notes.contains(&run(&format!("<w:{part}Ref/>"))), "{notes}");
            let styles = text_of(&saved, "word/styles.xml");
            let definition = format!("w:styleId=\"{style}\"");
            assert_eq!(styles.matches(&definition).count(), 1, "{styles}");
            let again = read(&saved);
            assert_eq!(again.char_styles[style], doc.char_styles[style]);
            assert_eq!(save(&again), saved, "a second save changes nothing");
        }
    }
}

/// Beside a mark that says nothing about its look, an edit writes nothing new
/// about it either.
#[test]
fn a_plain_mark_stays_plain_in_the_file() {
    for kind in KINDS {
        let part = part_of(kind);
        let reference = format!("<w:r><w:{part}Reference w:id=\"1\"/></w:r>");
        let number = format!("<w:r><w:{part}Ref/></w:r>");
        let body = format!("<w:p><w:r><w:t>word</w:t></w:r>{reference}</w:p><w:sectPr/>");
        let notes = format!(
            "{}<w:{part} w:id=\"1\"><w:p>{number}<w:r><w:t> note</w:t></w:r></w:p></w:{part}>",
            note_separators(part, "")
        );
        let docx = match kind {
            NoteKind::Footnote => notes_docx(&body, &notes, "", "", ""),
            NoteKind::Endnote => notes_docx(&body, "", &notes, "", ""),
        };
        let doc = read(&docx).insert_text(at(2), "!");
        let mut story = doc.note_stories(kind)[&1].body.clone();
        let Some(Block::Paragraph(p)) = story.first_mut() else {
            panic!("{story:?}");
        };
        p.insert_inheriting(5, "?", &doc.char_styles);
        p.dirty = true;
        let saved = save(&doc.with_updated_note_story(kind, 1, story));
        let text = text_of(&saved, "word/document.xml");
        assert!(
            text.contains("wo!rd") && text.contains(&reference),
            "{text}"
        );
        let notes = text_of(&saved, &format!("word/{part}s.xml"));
        assert!(notes.contains(&number) && notes.contains('?'), "{notes}");
    }
}
