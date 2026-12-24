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

/// Issue #1340 — each of `notes` as one of the other kind.
fn converted(doc: &DocumentTree, notes: &[(NoteKind, u32)]) -> DocumentTree {
    let notes = notes.iter();
    let notes = notes.map(|&(kind, id)| engine::NoteAnchor { kind, id });
    let made = doc.try_convert_notes(&notes.collect(), None);
    made.expect("nothing is locked").expect("a note").doc
}

/// The parts and addresses the one note of `kind` that says `word` shows.
fn shows(doc: &DocumentTree, kind: NoteKind, word: &str) -> Vec<String> {
    let of = |s: &engine::NoteStory| s.body[0].as_paragraph().cloned();
    let says = |p: &Paragraph| p.text.contains(word);
    let notes = doc.note_stories(kind).values().filter_map(of).filter(says);
    let notes: Vec<Paragraph> = notes.collect();
    let [note] = &notes[..] else {
        panic!("{} notes say {word}", notes.len());
    };
    let picture = |o: &engine::InlineObject| match &o.kind {
        InlineKind::Image { media_key, .. } => media_key.clone(),
        _ => None,
    };
    let mut shown: Vec<String> = note.inline_objects.iter().filter_map(picture).collect();
    shown.extend(note.links().into_iter().map(|link| link.address));
    shown
}

const CHART: &str = "word/charts/secret.xml";
const SECRET_SHOWN: [&str; 3] = [PICTURE, CHART, "https://secret.example/"];
const OWN_SHOWN: [&str; 2] = ["word/media/own.png", "https://own.example/"];
/// Under the ids the rows of the note "secret" have in the other part.
const OWN_ROWS: [(&str, &str, &str); 3] = [
    ("rId1", "hyperlink", "https://own.example/"),
    ("rId2", "image", "media/own.png"),
    ("rId3", "image", "media/nobody.png"),
];

/// [`secret_docx`] with a note "own" of the other kind behind "one".
fn with_an_own_note(kind: NoteKind) -> BTreeMap<String, Vec<u8>> {
    let mut source = secret_docx(kind, "", &[]);
    let (part, other) = (part_of(kind), part_of(kind.other()));
    let utf8 = |name: &str| String::from_utf8(source[name].clone()).expect("utf-8");
    let secret = utf8(&notes_part(kind));
    let root = secret.find(&format!("<w:{part}s ")).expect("a root");
    let root = &secret[root..root + secret[root..].find('>').expect("its end") + 1];
    let own = format!(
        "{}{}<w:{other} w:id=\"1\"><w:p><w:r><w:t>own</w:t></w:r>{}<w:hyperlink r:id=\"rId1\">\
         <w:r><w:t>own</w:t></w:r></w:hyperlink></w:p></w:{other}></w:{other}s>",
        root.replace(&format!("<w:{part}s "), &format!("<w:{other}s ")),
        note_separators(other, ""),
        inline_picture_run("rId2")
    );
    let body = utf8(DOC_XML);
    let one = "<w:t>one</w:t></w:r>";
    assert_eq!(body.matches(one).count(), 1);
    let body = body.replace(one, &format!("{one}{}", note_reference(other, 1)));
    source.extend([
        (DOC_XML.into(), body.into_bytes()),
        (notes_part(kind.other()), own.into_bytes()),
        (notes_rels(kind.other()), rels_part(&OWN_ROWS)),
        (OWN_SHOWN[0].into(), b"own".to_vec()),
        ("word/media/nobody.png".into(), b"nobody".to_vec()),
    ]);
    source
}

/// A package without its (empty) part for the notes of `kind`.
fn without_part(
    mut source: BTreeMap<String, Vec<u8>>,
    kind: NoteKind,
) -> BTreeMap<String, Vec<u8>> {
    source.remove(&notes_part(kind)).expect("the part");
    for (name, says) in [
        (
            CONTENT_TYPES_PART,
            format!("PartName=\"/{}\"", notes_part(kind)),
        ),
        (
            "word/_rels/document.xml.rels",
            format!("Target=\"{}s.xml\"", part_of(kind)),
        ),
    ] {
        let xml = String::from_utf8(source[name].clone()).expect("utf-8");
        let at = xml.find(&says).expect("it is named");
        let from = xml[..at].rfind('<').expect("a tag");
        let to = at + xml[at..].find("/>").expect("its end") + 2;
        source.insert(name.into(), [&xml[..from], &xml[to..]].concat().into());
    }
    source
}

/// Issue #1340 — a converted note is written into the other part with its
/// picture, its chart and its link, whatever the ids stand for there, and
/// nothing of it stays in the part it came from.
#[test]
fn a_converted_note_takes_what_it_shows_along() {
    for kind in KINDS {
        let other = kind.other();
        let bare = secret_docx(kind, "", &[]);
        let sources = [
            without_part(bare.clone(), other),
            bare,
            with_an_own_note(kind),
        ];
        for (n, source) in sources.iter().enumerate() {
            let what = format!("{kind:?} {n}");
            let doc = read(&zipped(source));
            assert_eq!(parts(&save(&doc)), *source, "{what}: only opened");
            assert_eq!(shows(&doc, kind, "secret"), SECRET_SHOWN);
            let own = n == 2;
            let made = converted(&doc, &[(kind, 2)]);
            let saved = save(&made);
            let left = parts(&saved);
            for name in SECRETS {
                assert_eq!(left.get(name), source.get(name), "{what}: {name}");
            }
            let old = text_of(&saved, &notes_part(kind));
            assert!(old.contains("Kept") && !old.contains("secret"), "{old}");
            assert!(
                !left.contains_key(&notes_rels(kind)),
                "{what}: its rows went"
            );
            let again = read(&saved);
            assert_eq!(shows(&again, other, "secret"), SECRET_SHOWN, "{what}");
            assert_eq!(again.media[PICTURE].data, b"secret".to_vec());
            let charts = |doc: &DocumentTree| doc.charts.as_ref().map(|c| c.len());
            assert_eq!(charts(&again), charts(&doc), "{what}");
            if own {
                assert_eq!(shows(&again, other, "own"), OWN_SHOWN);
                assert!(left.contains_key("word/media/nobody.png"));
                let rels = text_of(&saved, &notes_rels(other));
                for (_, _, target) in OWN_ROWS {
                    assert_eq!(rels.matches(target).count(), 1, "{rels}");
                }
            }
            assert_eq!(parts(&save(&again)), left, "{what}: a second save");

            /* And back, in the same session and after the file was opened
            again. */
            for doc in [made, again] {
                let ids = doc.notes_referred_to(other).into_iter();
                let secret = ids.map(|note| note.id).max().expect("a note");
                let back = save(&converted(&doc, &[(other, secret)]));
                let left = parts(&back);
                let names = |parts: &BTreeMap<String, Vec<u8>>| {
                    let names = parts.keys().filter(|name| **name != notes_part(other));
                    names.cloned().collect::<Vec<_>>()
                };
                assert_eq!(names(&left), names(source), "{what}: back");
                assert_eq!(shows(&read(&back), kind, "secret"), SECRET_SHOWN);
                if own {
                    let rels = &left[&notes_rels(other)];
                    let row = |xml: &[u8]| xml.windows(4).filter(|w| w == b"rId3").count();
                    assert_eq!(row(rels), 1, "{what}: its own rows stay");
                    assert_eq!(shows(&read(&back), other, "own"), OWN_SHOWN);
                }
            }
        }
    }
}

/// Both at once: each part gets the rows of the other's notes.
#[test]
fn notes_that_change_places_keep_what_they_show() {
    for kind in KINDS {
        let other = kind.other();
        let doc = read(&zipped(&with_an_own_note(kind)));
        let saved = save(&converted(&doc, &[(kind, 1), (kind, 2), (other, 1)]));
        let again = read(&saved);
        assert_eq!(shows(&again, other, "secret"), SECRET_SHOWN);
        assert_eq!(shows(&again, kind, "own"), OWN_SHOWN);
        assert_eq!(shows(&again, other, "Kept"), [""; 0]);
        for (kind, not) in [(kind, "secret"), (other, "own.")] {
            for name in [notes_part(kind), notes_rels(kind)] {
                let xml = text_of(&saved, &name);
                assert!(!xml.is_empty() && !xml.contains(not), "{name}: {xml}");
            }
        }
        assert_eq!(parts(&save(&again)), parts(&saved), "a second save");
    }
}

/// Issue #1237 — the file a picture showed before another one took its place
/// goes into neither part, what else that picture's markup names goes along.
#[test]
fn a_converted_note_leaves_a_replaced_file_behind() {
    const LINK: &str = "https://on-the-picture.example/";
    const HOVER: &str = "https://hover.example/";
    for kind in KINDS {
        let mut source = with_an_own_note(kind);
        let mut patch = |name: String, from: &str, to: &str| {
            let xml = String::from_utf8(source[&name].clone()).expect("utf-8");
            assert_eq!(xml.matches(from).count(), 1, "{xml}");
            source.insert(name, xml.replace(from, to).into_bytes());
        };
        let name = "<wp:docPr id=\"1\" name=\"Picture\"";
        let links = "<a:hlinkClick r:id=\"rId2\"/><a:hlinkHover r:id=\"rId4\"/>";
        let linked = format!("{name}>{links}</wp:docPr>");
        patch(notes_part(kind), &format!("{name}/>"), &linked);
        patch(notes_rels(kind), "https://secret.example/", LINK);
        let end = "</Relationships>";
        let hover = format!(
            "<Relationship Id=\"rId4\" Type=\"{REL}/hyperlink\" Target=\"{HOVER}\" \
             TargetMode=\"External\"/>{end}"
        );
        patch(notes_rels(kind), end, &hover);
        let mut doc = read(&zipped(&source));
        let stories = match kind {
            NoteKind::Footnote => &mut doc.footnote_stories,
            NoteKind::Endnote => &mut doc.endnote_stories,
        };
        let body = &mut stories.get_mut(&2).expect("the note").body;
        let alone = DocumentTree {
            blocks: body.iter().cloned().collect(),
            ..Default::default()
        };
        let place = engine::BlockPath::top(0);
        let note = alone.paragraph_at_path(&place).expect("its text");
        let picture = note.inline_objects.iter().find(|o| o.is_picture());
        let new = engine::NewPicture {
            blob: engine::ImageBlob {
                content_type: "image/png".into(),
                data: b"other".to_vec().into(),
            },
            natural_emu: (9, 9),
            page_height_emu: None,
        };
        let alone = alone.try_replace_picture_at(&place, picture.expect("it").at, new);
        let alone = alone.expect("replaced");
        *body = alone.blocks.iter().cloned().collect();
        for (key, blob) in alone.media.iter() {
            doc.media.insert(key.clone(), blob.clone());
        }

        let saved = save(&converted(&doc, &[(kind, 2)]));
        let left = parts(&saved);
        assert!(!left.contains_key(PICTURE), "{kind:?}: {:?}", left.keys());
        let again = read(&saved);
        let shown = shows(&again, kind.other(), "secret");
        assert_eq!(again.media[&shown[0]].data, b"other".to_vec());
        assert_eq!(shown[1..], [CHART, LINK, LINK]);
        let rels = text_of(&saved, &notes_rels(kind.other()));
        let notes = text_of(&saved, &notes_part(kind.other()));
        for (name, address) in [("hlinkClick", LINK), ("hlinkHover", HOVER)] {
            let row = rels.split("<Relationship ").find(|r| r.contains(address));
            let id = row.and_then(|row| row.split('"').nth(1)).expect("a row");
            let link = format!("<a:{name} r:id=\"{id}\"/>");
            assert!(notes.contains(&link), "{link}: {notes}");
        }
    }
}

/// A document made here has a part for its converted note alone, with the
/// styles of its kind.
#[test]
fn a_converted_note_of_a_new_document_has_a_part_of_its_own() {
    for kind in KINDS {
        let other = kind.other();
        let (doc, _) = DocumentTree::from_text("word").insert_note_at(at(4), kind);
        let saved = save(&converted(&doc, &[(kind, 1)]));
        let left = parts(&saved);
        assert!(!left.contains_key(&notes_part(kind)), "{:?}", left.keys());
        let notes = text_of(&saved, &notes_part(other));
        let part = part_of(other);
        for says in [
            format!("<w:{part}Ref/>"),
            format!("w:val=\"{}\"", other.text_style()),
            format!("w:val=\"{}\"", other.mark_style()),
        ] {
            assert!(notes.contains(&says), "{says}: {notes}");
        }
        assert!(!notes.contains(kind.mark_style()), "{notes}");
        let again = read(&saved);
        assert_eq!(again.note_stories(other)[&1].body.len(), 1);
        assert_eq!(save(&again), saved, "a second save changes nothing");
    }
}

/// A picture put into the note since is named by a key of the document, which
/// a row of the file may have for an id.
#[test]
fn a_new_picture_in_a_converted_note_stays_the_new_one() {
    for kind in KINDS {
        let other = kind.other();
        let mut doc = read(&zipped(&with_an_own_note(kind)));
        let blob = ImageBlob {
            content_type: "image/png".into(),
            data: b"new".to_vec().into(),
        };
        doc.media.insert("rId3".into(), blob);
        let mut body = doc.note_stories(kind)[&2].body.clone();
        let p = match &mut body[0] {
            engine::Block::Paragraph(p) => p,
            engine::Block::Table(_) => panic!("text"),
        };
        for object in &mut p.inline_objects {
            if let InlineKind::Image {
                rel_id, media_key, ..
            } = &mut object.kind
                && media_key.as_deref() == Some(PICTURE)
            {
                (*rel_id, *media_key) = ("rId3".into(), None);
                object.source_xml = None;
            }
        }
        (p.dirty, p.source_xml) = (true, None);
        let doc = doc.with_updated_note_story(kind, 2, body);
        let again = read(&save(&converted(&doc, &[(kind, 2)])));
        let shown = shows(&again, other, "secret");
        assert_eq!(&shown[1..], &SECRET_SHOWN[1..]);
        assert_eq!(again.media[&shown[0]].data, b"new".to_vec());
    }
}
