//! Issue #1197 — a signature goes with the first change to the file, or Word
//! shows the file as forged; without a change every byte of it stays.

use crate::opc::archive::{DocxArchive, read_docx};
use crate::opc::row_edit::{Fate, edit_rows};
use crate::test_fixtures::{bound::bound_controls_docx, with_signature, word_package};
use crate::word_file_tests::{part, parts, zipped};
use crate::writer::{save_as_signed, save_docx_with_notes, save_word_file_with_notes};
use crate::{DocxWarning, StoryPart, WordFile, WriteNote};
use engine::{BlockPath, DocumentTree, LogicalPos};

type Parts = Vec<(String, Vec<u8>)>;

fn sorted(mut parts: Parts) -> Parts {
    engine::sort::natural(&mut parts);
    parts
}

fn read(parts: &Parts) -> DocxArchive {
    read_docx(&zipped(parts)).expect("read")
}

fn typed(doc: &DocumentTree) -> DocumentTree {
    doc.insert_text(LogicalPos::new(BlockPath::top(0), 0), "x")
}

/// Plain files of every kind a signature is put on.
fn plain() -> Vec<(WordFile, Parts)> {
    let mut all = vec![(WordFile::Document, parts(&bound_controls_docx()))];
    for p in ["", "ct:"] {
        let of = |kind: WordFile| {
            let package = word_package(kind.content_type(), kind.keeps_macros(), p);
            (kind, package)
        };
        all.extend(WordFile::ALL.map(of));
    }
    all
}

fn assert_no_signature(saved: &Parts) {
    for (name, data) in saved {
        assert!(!name.to_lowercase().contains("signature"), "{name}");
        if name.ends_with(".rels") || name == "[Content_Types].xml" {
            let text = String::from_utf8_lossy(data);
            assert!(!text.contains("digital-signature"), "{name}: {text}");
        }
    }
}

#[test]
fn a_change_takes_the_signature_out() {
    for (kind, plain) in plain() {
        let signed = read(&with_signature(plain.clone()));
        assert!(signed.warnings.contains(&DocxWarning::DigitallySigned));
        let edited = typed(&signed.document);
        let (saved, notes) = save_word_file_with_notes(&edited, kind).expect("save");
        assert_eq!(notes, [WriteNote::SignatureRemoved], "{kind:?}");
        let saved = parts(&saved);
        assert_no_signature(&saved);
        /* The rest is what a save of the file without one gives. */
        let plain = typed(&read(&plain).document);
        let (plain, _) = save_word_file_with_notes(&plain, kind).expect("save");
        assert!(sorted(saved) == sorted(parts(&plain)), "{kind:?}");
    }
}

#[test]
fn a_file_nobody_changed_keeps_its_signature() {
    for (kind, plain) in plain() {
        let source = with_signature(plain);
        let signed = read(&source).document;
        let (saved, notes) = save_word_file_with_notes(&signed, kind).expect("save");
        assert_eq!(notes, []);
        assert!(sorted(parts(&saved)) == sorted(source), "{kind:?}");
        let edited = typed(&signed);
        let as_signed = save_as_signed(&edited, kind).expect("save");
        assert!(as_signed.is_none(), "{kind:?}");
    }
}

/// Another kind of file is a change too.
#[test]
fn a_signed_template_saved_as_a_document_has_no_signature() {
    for (kind, plain) in plain() {
        let signed = read(&with_signature(plain)).document;
        let (saved, notes) = save_docx_with_notes(&signed).expect("save");
        let document = kind == WordFile::Document;
        assert_eq!(notes.contains(&WriteNote::SignatureRemoved), !document);
        let saved = parts(&saved);
        assert_eq!(part(&saved, "_xmlsignatures/sig1.xml").is_some(), document);
        if !document {
            assert_no_signature(&saved);
        }
    }
}

/// The relationship says where a signature is, not the folder; what else its
/// parts name is no part of it.
#[test]
fn a_signature_in_another_place_goes_and_takes_nothing_else() {
    let mut source = with_signature(parts(&bound_controls_docx()));
    for (name, xml) in &mut source {
        *name = name.replace("_xmlsignatures/", "custom/");
        let text = String::from_utf8(std::mem::take(xml)).expect("utf-8");
        *xml = text.replace("_xmlsignatures/", "custom/").into_bytes();
        if name.ends_with("origin.sigs.rels") {
            let more = "<Relationship Id=\"rId2\" Target=\"/word/header1.xml\" \
                 Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\"/>\
                 <Relationship Id=\"rId3\" Target=\"key.cer\" \
                 Type=\"http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/certificate\"/>";
            let text = String::from_utf8(std::mem::take(xml)).expect("utf-8");
            *xml = text
                .replace("</Relationships>", &format!("{more}</Relationships>"))
                .into_bytes();
        }
    }
    source.push(("custom/key.cer".into(), b"nobody's".to_vec()));
    let (saved, notes) = save_docx_with_notes(&typed(&read(&source).document)).expect("save");
    assert_eq!(notes, [WriteNote::SignatureRemoved]);
    let saved = parts(&saved);
    assert!(saved.iter().all(|(name, _)| !name.starts_with("custom/")));
    assert_no_signature(&saved);
    assert!(part(&saved, "word/header1.xml").is_some());
    assert!(part(&saved, "customXml/item7.xml").is_some());
}

/// A part that had to be repaired to be read is written repaired: no longer
/// what was signed.
#[test]
fn a_repaired_part_is_a_change() {
    let mut source = with_signature(parts(&bound_controls_docx()));
    for (name, xml) in &mut source {
        if name == "word/header1.xml" {
            let text = String::from_utf8(std::mem::take(xml)).expect("utf-8");
            *xml = text
                .replace("w:", "word:")
                .replace(":w=", ":word=")
                .into_bytes();
        }
    }
    let (saved, notes) = save_docx_with_notes(&read(&source).document).expect("save");
    assert_eq!(notes, [WriteNote::SignatureRemoved]);
    assert_no_signature(&parts(&saved));
}

#[test]
fn a_fragment_for_the_clipboard_has_no_signature() {
    let signed = read(&with_signature(parts(&bound_controls_docx()))).document;
    let package = signed.source_package.as_deref();
    let cut = DocumentTree::from_text("cut out");
    let fragment = crate::build_clipboard_fragment_docx(&cut, package, &StoryPart::Body);
    assert_no_signature(&parts(&fragment.expect("a fragment")));
}

/// What opens a file is told what it is, once.
#[test]
fn a_file_says_that_it_is_signed_or_has_macros() {
    for (kind, plain) in plain() {
        let mut told = Vec::new();
        told.extend(kind.keeps_macros().then_some(DocxWarning::MacrosNotRun));
        assert_eq!(read(&plain).warnings, told);
        told.insert(0, DocxWarning::DigitallySigned);
        assert_eq!(read(&with_signature(plain)).warnings, told);
    }
    /* A row about a signature that is not there is no signature. */
    let mut source = with_signature(parts(&bound_controls_docx()));
    source.retain(|(name, _)| !name.starts_with("_xmlsignatures/"));
    assert_eq!(read(&source).warnings, []);
}

/// What a snapshot keeps of the package is enough to know the signed file.
#[test]
fn the_package_of_a_snapshot_knows_the_signed_file() {
    let read = read(&with_signature(parts(&bound_controls_docx()))).document;
    let package = read.source_package.as_deref().expect("a package");
    let kept = package.deduplicated_against(&read.media);
    let mut doc = read.clone();
    doc.source_package = kept.rehydrated_from(&read.media).map(Into::into);
    let (_, notes) = save_docx_with_notes(&doc).expect("save");
    assert_eq!(notes, []);
}

/// The tables keep every other row as it was.
#[test]
fn the_rows_beside_the_signatures_keep_their_bytes() {
    let plain = parts(&bound_controls_docx());
    let mut signed = with_signature(plain.clone());
    assert!(crate::opc::signature::leave_out(&mut signed).expect("rows"));
    assert!(sorted(signed.clone()) == sorted(plain));
    assert!(!crate::opc::signature::leave_out(&mut signed).expect("rows"));
    let same = edit_rows("x", b"<a><b/></a>", |_| Fate::Keep).expect("rows");
    assert_eq!(&*same, b"<a><b/></a>");
}
