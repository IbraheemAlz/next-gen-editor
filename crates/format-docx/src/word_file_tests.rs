//! Issue #1193 - a template or a macro document saved as a `.docx` is one:
//! Word refuses a `.docx` whose main part says "template" or "macros".

use crate::opc::content_types::parse_content_types;
use crate::opc::relationships::parse_relationships;
use crate::reader::read_docx;
use crate::writer::{save_docx_with_notes, save_word_file_with_notes};
use crate::{WordFile, WriteNote, write_docx};
use engine::{BlockPath, DocumentTree, LogicalPos};

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const VBA: &str = "http://schemas.microsoft.com/office/2006/relationships";

/// A package of the kind `main` says, spelled with the prefix `p` in its two
/// tables; with a macro project when `macros`.
pub(crate) fn word_package(main: &str, macros: bool, p: &str) -> Vec<(String, Vec<u8>)> {
    let bind = |uri: &str| match p.strip_suffix(':') {
        Some(prefix) => format!(" xmlns:{prefix}=\"{uri}\""),
        None => format!(" xmlns=\"{uri}\""),
    };
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
    let (types, rels) = (bind(TYPES), bind(RELS));
    let mut parts = vec![
        (
            "[Content_Types].xml",
            format!(
                "{xml}<{p}Types{types}>\
                 <{p}Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/>\
                 <{p}Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <{p}Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <{p}Override PartName=\"/word/document.xml\"  ContentType='{main}' />\
                 <{p}Override PartName=\"/word/vbaData.xml\" ContentType=\"application/vnd.ms-word.vbaData+xml\"/>\
                 </{p}Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{xml}<{p}Relationships{rels}>\
                 <{p}Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"word/document.xml\"/>\
                 </{p}Relationships>"
            ),
        ),
        (
            "word/document.xml",
            format!(
                "{xml}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                 <w:body><w:p><w:r><w:t>Dear reader</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
            ),
        ),
    ];
    if macros {
        parts.extend([
            (
                "word/_rels/document.xml.rels",
                format!(
                    "{xml}<{p}Relationships{rels}>\
                     <{p}Relationship Id=\"rId7\" Type=\"{VBA}/vbaProject\" Target=\"vbaProject.bin\"/>\
                     <{p}Relationship Id=\"rId8\" Type=\"{OFFICE}/hyperlink\" Target=\"https://example.org/\" TargetMode=\"External\"/>\
                     </{p}Relationships>"
                ),
            ),
            ("word/vbaProject.bin", "a project of nobody".to_string()),
            (
                "word/_rels/vbaProject.bin.rels",
                format!(
                    "{xml}<{p}Relationships{rels}>\
                     <{p}Relationship Id=\"rId1\" Type=\"{VBA}/wordVbaData\" Target=\"vbaData.xml\"/>\
                     </{p}Relationships>"
                ),
            ),
            (
                "word/vbaData.xml",
                "<wne:vbaSuppData xmlns:wne=\"http://schemas.microsoft.com/office/word/2006/wordml\"/>"
                    .to_string(),
            ),
        ]);
    }
    parts
        .into_iter()
        .map(|(name, text)| (name.to_string(), text.into_bytes()))
        .collect()
}

pub(crate) fn zipped(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    crate::opc::zipped(parts).expect("zip")
}

/// Every part of a package, by name.
pub(crate) fn parts(docx: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).expect("entry");
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut data).expect("read");
            (file.name().to_string(), data)
        })
        .collect()
}

pub(crate) fn part<'a>(parts: &'a [(String, Vec<u8>)], name: &str) -> Option<&'a [u8]> {
    let found = parts.iter().find(|(n, _)| n == name)?;
    Some(&found.1)
}

fn opened(parts: &[(String, Vec<u8>)]) -> DocumentTree {
    read_docx(&zipped(parts)).expect("read").document
}

fn main_type(parts: &[(String, Vec<u8>)]) -> String {
    let types = parse_content_types(part(parts, "[Content_Types].xml").expect("types")).unwrap();
    types.lookup("/word/document.xml").expect("a type").into()
}

fn kinds() -> [(WordFile, bool); 4] {
    WordFile::ALL.map(|kind| (kind, kind.keeps_macros()))
}

#[test]
fn a_template_saved_as_a_document_is_a_document() {
    for p in ["", "ct:"] {
        for (kind, macros) in kinds() {
            let source = word_package(kind.content_type(), macros, p);
            let doc = opened(&source);
            let (saved, notes) = save_docx_with_notes(&doc).expect("save");
            let saved = parts(&saved);
            assert_eq!(main_type(&saved), WordFile::Document.content_type());
            let told = notes.contains(&WriteNote::MacrosLeftOut);
            assert_eq!(told, macros, "{kind:?}: {notes:?}");
            let types = parse_content_types(part(&saved, "[Content_Types].xml").unwrap()).unwrap();
            for (name, _) in &saved {
                let of = types.lookup(&format!("/{name}")).unwrap_or_default();
                assert!(!of.contains("vba"), "{kind:?}: {name} is {of}");
            }
            for name in ["word/vbaProject.bin", "word/vbaData.xml"] {
                assert!(part(&saved, name).is_none(), "{name}");
            }
            assert!(part(&saved, "word/_rels/vbaProject.bin.rels").is_none());
            /* The link beside the project keeps its row. */
            if macros {
                let rels = part(&saved, "word/_rels/document.xml.rels").expect("rels");
                let rels = parse_relationships(rels).unwrap();
                let ids: Vec<&str> = rels.items.iter().map(|r| r.id.as_str()).collect();
                assert_eq!(ids, ["rId8"]);
            }
            assert_eq!(
                part(&saved, "word/document.xml"),
                part(&source, "word/document.xml")
            );
            let again = read_docx(&zipped(&saved)).expect("reopen").document;
            assert_eq!(again.to_plain_text(), "Dear reader");
        }
    }
}

/// Word saves such a file as what it is, macros untouched.
#[test]
fn a_file_saved_as_what_it_is_keeps_every_byte() {
    for (kind, macros) in kinds() {
        let source = word_package(kind.content_type(), macros, "");
        let doc = opened(&source);
        let (saved, notes) = save_word_file_with_notes(&doc, kind).expect("save");
        assert!(notes.is_empty(), "{notes:?}");
        let mut saved = parts(&saved);
        let mut source = source;
        engine::sort::by(&mut saved, |a, b| a.0.cmp(&b.0));
        engine::sort::by(&mut source, |a, b| a.0.cmp(&b.0));
        assert!(saved == source, "{kind:?}");
        /* So does the harness's writer, which is told nothing. */
        let archive = read_docx(&zipped(&source)).expect("read");
        let again = write_docx(&archive, &archive.document).expect("write");
        let types = "[Content_Types].xml";
        assert_eq!(part(&parts(&again), types), part(&source, types));
    }
}

/// Every ending can be asked of every file, also of one made here.
#[test]
fn a_file_becomes_what_is_asked_for() {
    let made = DocumentTree::from_text("made here");
    for (from, macros) in kinds() {
        let read = opened(&word_package(from.content_type(), macros, "ct:"));
        for doc in [&read, &made] {
            for (to, _) in kinds() {
                let (saved, notes) = save_word_file_with_notes(doc, to).expect("save");
                let saved = parts(&saved);
                assert_eq!(main_type(&saved), to.content_type(), "{from:?} to {to:?}");
                let has = std::ptr::eq(doc, &read) && macros;
                let kept = part(&saved, "word/vbaProject.bin").is_some();
                assert_eq!(kept, has && to.keeps_macros());
                assert_eq!(notes.len(), usize::from(has && !kept));
            }
        }
    }
}

/// What no Word file calls its main part stays what it is.
#[test]
fn an_unknown_type_is_left_alone() {
    for unknown in ["application/xml", "application/vnd.example.main+xml"] {
        let source = word_package(unknown, false, "");
        let doc = opened(&source);
        let at = LogicalPos::new(BlockPath::top(0), 0);
        let edited = doc.insert_text(at, "My ");
        let (saved, _) = save_docx_with_notes(&edited).expect("save");
        let types = "[Content_Types].xml";
        assert_eq!(part(&parts(&saved), types), part(&source, types));
    }
}
