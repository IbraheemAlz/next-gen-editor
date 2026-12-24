//! Issue #856 — a page of drawings: the shapes of the reference document
//! (`shapes-1.png` / `shapes-2.png` are Word's own rendering of its rows) and
//! below them text in shapes, a freeform, a nested turned group and floating
//! shapes. Its `document.xml` is a text file (`tests/fixtures/
//! shapes_document.xml`), which the `shapes` visual-diff golden and the e2e
//! `shapes.spec.ts` pack too.

use super::{rels, zip_entries};

pub const SHAPES_DOCUMENT_XML: &str = include_str!("../tests/fixtures/shapes_document.xml");

/// [`SHAPES_DOCUMENT_XML`] as a package.
pub fn shapes_docx() -> Vec<u8> {
    docx_of(SHAPES_DOCUMENT_XML, &[], &[])
}

/// A document part with further parts beside it: `(name, bytes)` and
/// `(relationship id, type, target)`.
pub fn docx_of(
    document: &str,
    parts: &[(&str, &[u8])],
    relations: &[(&str, &str, &str)],
) -> Vec<u8> {
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(relations);
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
    ];
    entries.extend(parts.iter().copied());
    zip_entries(entries)
}
