//! What a save makes of footnotes and endnotes: the look of their marks
//! (issue #1115), and nothing at all of a deleted one (issue #1117).

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{inline_picture_run, note_reference, note_separators, notes_docx};
use engine::{BlockPath, ImageBlob, LogicalPos, NoteKind};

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

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PICTURE: &str = "word/media/secret.png";
/// What only the note named "secret" holds, but for its relationships.
const SECRETS: [&str; 4] = [
    PICTURE,
    "word/charts/secret.xml",
    "word/charts/_rels/secret.xml.rels",
    "word/embeddings/secret.xlsx",
];

fn zipped(parts: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut buf));
    for (name, bytes) in parts {
        let options = SimpleFileOptions::default();
        zip.start_file(name, options).expect("start");
        zip.write_all(bytes).expect("write");
    }
    zip.finish().expect("finish");
    buf
}

/// A relationships part with these rows: id, type, target.
fn rels_part(rows: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut xml =
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
            .to_string();
    for (id, kind, target) in rows {
        let mode = match *kind {
            "hyperlink" => " TargetMode=\"External\"",
            _ => "",
        };
        let (kind, target) = (format!("{REL}/{kind}"), target.to_string() + "\"" + mode);
        xml += &format!("\n <Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{target}/>");
    }
    (xml + "\n</Relationships>").into_bytes()
}

/// The rows of the note named "secret".
const SECRET_ROWS: [(&str, &str, &str); 3] = [
    ("rId1", "image", "media/secret.png"),
    ("rId2", "hyperlink", "https://secret.example/"),
    ("rId3", "chart", "charts/secret.xml"),
];

/// "one" refers to the note "Kept", "two" to the note "secret" with a
/// picture, a chart with its workbook and a link. `more`: what the note "Kept"
/// and the rows of the notes part hold besides.
fn secret_docx(
    kind: NoteKind,
    kept: &str,
    more: &[(&str, &str, &str)],
) -> BTreeMap<String, Vec<u8>> {
    let part = part_of(kind);
    let body = format!(
        "<w:p><w:r><w:t>one</w:t></w:r>{}</w:p><w:p><w:r><w:t>two</w:t></w:r>{}</w:p><w:sectPr/>",
        note_reference(part, 1),
        note_reference(part, 2)
    );
    let chart = format!(
        "<w:r><w:drawing><wp:inline><wp:extent cx=\"914400\" cy=\"914400\"/>\
         <wp:docPr id=\"3\" name=\"secret\"/><a:graphic><a:graphicData uri=\"{CHART_NS}\">\
         <c:chart r:id=\"rId3\"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    );
    let notes = format!(
        "{}<w:{part} w:id=\"1\"><w:p><w:r><w:t>Kept</w:t></w:r>{kept}</w:p></w:{part}>\
         <w:{part} w:id=\"2\"><w:p><w:r><w:t>secret</w:t></w:r>{}{chart}\
         <w:hyperlink r:id=\"rId2\"><w:r><w:t>secret</w:t></w:r></w:hyperlink></w:p></w:{part}>",
        note_separators(part, ""),
        inline_picture_run("rId1")
    );
    let docx = match kind {
        NoteKind::Footnote => notes_docx(&body, &notes, "", "", ""),
        NoteKind::Endnote => notes_docx(&body, "", &notes, "", ""),
    };
    let mut parts = parts(&docx);
    let mut patch = |name: &str, from: &str, to: &str| {
        let bytes = parts.get_mut(name).expect(name);
        let xml = String::from_utf8(std::mem::take(bytes)).expect("utf-8");
        assert_eq!(xml.matches(from).count(), 1, "{xml}");
        *bytes = xml.replace(from, to).into_bytes();
    };
    let spaces = format!(
        " xmlns:r=\"{REL}\" xmlns:c=\"{CHART_NS}\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" "
    );
    let root = format!("<w:{part}s ");
    patch(
        &notes_part(kind),
        &root,
        &(root.trim().to_string() + &spaces),
    );
    let types = "<Default Extension=\"png\" ContentType=\"image/png\"/>\
                 <Default Extension=\"xlsx\" ContentType=\"application/x-workbook\"/>\
                 <Override PartName=\"/word/charts/secret.xml\" ContentType=\"application/x-chart\"/>";
    patch(CONTENT_TYPES_PART, "</Types>", &format!("{types}</Types>"));
    let rows: Vec<_> = SECRET_ROWS.iter().chain(more).copied().collect();
    let chart = format!("<c:chartSpace xmlns:c=\"{CHART_NS}\"><c:chart/></c:chartSpace>");
    let book = [("rId1", "package", "../embeddings/secret.xlsx")];
    let new = [
        (notes_rels(kind), rels_part(&rows)),
        (SECRETS[0].into(), b"secret".to_vec()),
        (SECRETS[1].into(), chart.into_bytes()),
        (SECRETS[2].into(), rels_part(&book)),
        (SECRETS[3].into(), b"secret".to_vec()),
    ];
    parts.extend(new);
    parts
}

const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

fn notes_part(kind: NoteKind) -> String {
    format!("word/{}s.xml", part_of(kind))
}

fn notes_rels(kind: NoteKind) -> String {
    format!("word/_rels/{}s.xml.rels", part_of(kind))
}

/// The document without the note reference in paragraph `block`.
fn without_mark(doc: &DocumentTree, block: u32) -> DocumentTree {
    let place = |offset| LogicalPos::new(BlockPath::top(block), offset);
    let p = doc.paragraph_at_path(&BlockPath::top(block)).expect("text");
    let mark = p.inline_objects.first().expect("a mark").at;
    doc.delete_range(place(mark), place(mark + 3))
}

/// The names of the parts that say "secret" in their name or their bytes.
fn secrets(parts: &BTreeMap<String, Vec<u8>>) -> Vec<&str> {
    let says = |bytes: &[u8]| bytes.windows(6).any(|w| w == b"secret");
    let found = parts
        .iter()
        .filter(|(name, bytes)| says(name.as_bytes()) || says(bytes));
    found.map(|(name, _)| name.as_str()).collect()
}

/// Nothing of a deleted note is in the file: not its words, not its picture,
/// not its chart with the workbook, not the address of its link, no row that
/// speaks of them. Everything else stays byte for byte, and so does the whole
/// file when nothing was deleted or the deletion was taken back.
#[test]
fn a_deleted_note_leaves_nothing_in_the_file() {
    for kind in KINDS {
        let source = secret_docx(kind, "", &[]);
        assert_eq!(secrets(&source).len(), 7, "{:?}", secrets(&source));
        let doc = read(&zipped(&source));
        assert_eq!(parts(&save(&doc)), source, "only opened");
        let typed = parts(&save(&doc.insert_text(at(1), "!")));
        for (name, bytes) in source.iter().filter(|(n, _)| *n != DOC_XML) {
            assert_eq!(typed.get(name), Some(bytes), "{name}");
        }

        let saved = save(&without_mark(&doc, 1));
        let left = parts(&saved);
        assert_eq!(secrets(&left), [""; 0], "{kind:?}");
        let gone = SECRETS
            .map(str::to_string)
            .into_iter()
            .chain([notes_rels(kind)]);
        let gone: Vec<String> = gone.collect();
        let stay = source.iter().filter(|(name, _)| !gone.contains(name));
        assert!(stay.clone().map(|(n, _)| n).eq(left.keys()), "{kind:?}");
        for (name, bytes) in stay {
            let written = [DOC_XML, CONTENT_TYPES_PART].contains(&name.as_str());
            if !written && *name != notes_part(kind) {
                assert_eq!(&left[name], bytes, "{name}");
            }
        }
        let types = &left[CONTENT_TYPES_PART];
        assert_eq!(
            types,
            &parts(&notes_docx("", "", "", "", ""))[CONTENT_TYPES_PART]
        );
        let notes = text_of(&saved, &notes_part(kind));
        assert!(
            notes.contains("Kept") && notes.contains("<w:separator/>"),
            "{notes}"
        );
        assert_eq!(save(&read(&saved)), saved, "a second save changes nothing");

        /* Without any note left the part keeps its separators. */
        let none = save(&without_mark(&without_mark(&doc, 1), 0));
        let notes = text_of(&none, &notes_part(kind));
        assert!(
            notes.contains("<w:separator/>") && !notes.contains("Kept"),
            "{notes}"
        );
        assert!(read(&none).note_stories(kind).values().all(|n| n.id < 1));
    }
}

/// What something else in the document shows stays, and so do the rows
/// nothing named when the file was read: they are not this note's.
#[test]
fn what_another_text_shows_stays_when_a_note_goes() {
    for kind in KINDS {
        let (kept, more) = (
            inline_picture_run("rId7"),
            [
                ("rId7", "image", "media/kept.png"),
                ("rId8", "image", "media/nobody.png"),
            ],
        );
        let mut source = secret_docx(kind, &kept, &more);
        for (_, _, target) in more {
            source.insert(format!("word/{target}"), target.into());
        }
        /* The body shows the picture of the note as well. */
        let rels = "word/_rels/document.xml.rels";
        let row = format!(
            "<Relationship Id=\"rId99\" Type=\"{REL}/image\" Target=\"media/secret.png\"/></Relationships>"
        );
        let main = String::from_utf8(source[rels].clone()).expect("utf-8");
        source.insert(rels.into(), main.replace("</Relationships>", &row).into());

        let doc = without_mark(&read(&zipped(&source)), 1);
        let left = parts(&save(&doc));
        assert_eq!(left[&notes_rels(kind)], rels_part(&more), "its rows went");
        for name in [PICTURE, "word/media/kept.png", "word/media/nobody.png"] {
            assert_eq!(left[name], source[name], "{name}");
        }
        assert!(SECRETS[1..].iter().all(|gone| !left.contains_key(*gone)));
        let types = String::from_utf8(left[CONTENT_TYPES_PART].clone()).expect("utf-8");
        assert!(types.contains("png") && !types.contains("xlsx"), "{types}");
    }
}

/// A picture that was moved out of a note before the note was deleted is the
/// picture of its new place.
#[test]
fn a_picture_moved_out_of_a_deleted_note_stays() {
    for kind in KINDS {
        let doc = read(&zipped(&secret_docx(kind, "", &[])));
        let note = doc.note_stories(kind)[&2].body[0].as_paragraph();
        let picture = note.expect("text").inline_objects[0].clone();
        assert!(matches!(picture.kind, InlineKind::Image { .. }));
        let mut moved = without_mark(&doc, 1);
        let mut blocks: Vec<Block> = moved.blocks.iter().cloned().collect();
        blocks.push(Block::Paragraph(Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![engine::InlineObject { at: 0, ..picture }],
            dirty: true,
            ..Default::default()
        }));
        moved.blocks = blocks.into_iter().collect();
        let saved = save(&moved);
        let left = parts(&saved);
        assert_eq!(left[PICTURE], b"secret");
        let rels = text_of(&saved, "word/_rels/document.xml.rels");
        assert!(rels.contains("media/secret.png"), "{rels}");
        assert!(SECRETS[1..].iter().all(|gone| !left.contains_key(*gone)));
        assert!(!left.contains_key(&notes_rels(kind)));
        assert_eq!(read(&saved).media[PICTURE].data, b"secret".to_vec());
    }
}

/// A note the file has without any reference is no reason to write its part.
/// When the part is written anyway, it is left out, as in Word.
#[test]
fn a_note_without_a_reference_stays_until_its_part_is_written() {
    for kind in KINDS {
        let mut source = secret_docx(kind, "", &[]);
        let mark = note_reference(part_of(kind), 2);
        let body = String::from_utf8(source[DOC_XML].clone()).expect("utf-8");
        source.insert(DOC_XML.into(), body.replace(&mark, "").into());
        let doc = read(&zipped(&source));
        assert_eq!(parts(&save(&doc)), source, "only opened");
        let typed = parts(&save(&doc.insert_text(at(1), "!")));
        assert_eq!(typed[&notes_part(kind)], source[&notes_part(kind)]);
        assert_eq!(secrets(&typed), secrets(&source));
        let left = parts(&save(&without_mark(&doc, 0)));
        assert_eq!(secrets(&left), [""; 0], "{kind:?}");
    }
}

/// A document made here has no package to cut from: the note, its picture and
/// everything that speaks of them are not written at all.
#[test]
fn a_deleted_note_of_a_new_document_was_never_there() {
    for kind in KINDS {
        let (mut doc, _) = DocumentTree::from_text("word").insert_note_at(at(4), kind);
        let never: Vec<String> = parts(&save(&without_mark(&doc, 0))).into_keys().collect();
        let picture = ImageBlob {
            content_type: "image/png".into(),
            data: b"secret".to_vec().into(),
        };
        doc.media.insert("nge_img_1".into(), picture);
        let mut story = doc.note_stories(kind)[&1].body.clone();
        story.push(Block::Paragraph(Paragraph {
            text: "secret\u{FFFC}".into(),
            inline_objects: vec![engine::InlineObject {
                at: 6,
                kind: InlineKind::Image {
                    rel_id: "nge_img_1".into(),
                    width_emu: 914_400,
                    height_emu: 914_400,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            dirty: true,
            ..Default::default()
        }));
        let doc = doc.with_updated_note_story(kind, 1, story);
        let with = parts(&save(&doc));
        assert!(with.contains_key(&notes_rels(kind)) && secrets(&with).len() == 2);
        assert!(with.contains_key("word/media/image1.png"));

        let left = parts(&save(&without_mark(&doc, 0)));
        assert_eq!(secrets(&left), [""; 0]);
        assert!(left.keys().eq(&never), "{:?}", left.keys());
        assert!(!never.contains(&notes_part(kind)), "{never:?}");
    }
}
