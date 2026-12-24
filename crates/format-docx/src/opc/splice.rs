//! Issue #213 — additively splice extra OPC parts (`styles.xml`,
//! `numbering.xml`, theme, `fontTable.xml`) from a document's retained
//! source package into an already-built minimal `.docx` package, so a
//! clipboard fragment cut from an opened document still ships the style
//! and numbering definitions its paragraphs reference.
//!
//! `build_minimal_docx` (the clipboard fragment's base builder) only ever
//! emits `word/document.xml` plus the OPC plumbing for inline images; a
//! paragraph carrying `<w:pStyle w:val="Heading1">` still writes that
//! reference (it is a per-paragraph property, unaffected by which parts
//! travel), but with no `styles.xml` in the package the reference
//! resolves to nothing on re-open — Word (or our own reader) falls back
//! to plain defaults, exactly the bug #213 tracks.
//!
//! This module is pure OPC-layer surgery: whole-part byte copies plus
//! `[Content_Types].xml` / `word/_rels/document.xml.rels` splices (issue
//! #801: a document whose styles were edited since it was opened sends its
//! `styles.xml` patched, as a save writes it). It never touches `word/document.xml` or any paragraph serialization —
//! [`writer::build_minimal_docx`](crate::writer::build_minimal_docx) has
//! already produced the fragment's document part before this runs.

use crate::error::DocxError;
use crate::opc::part_names::PartNames;
use crate::opc::relationships::parse_relationships;
use crate::opc::rows::{
    CONTENT_TYPES_PART, NewRel, NewType, RelIds, add_content_types, add_relationships,
};
use crate::writer::fragment_styles_xml;
use engine::{DocumentTree, SourcePackage};
use std::io::{Cursor, Write};
use zip::ZipArchive;
use zip::write::{SimpleFileOptions, ZipWriter};

const STYLES_PART: &str = "word/styles.xml";
pub(crate) const STYLES_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
pub(crate) const STYLES_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
pub(crate) const NUMBERING_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
pub(crate) const NUMBERING_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const FONT_TABLE_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml";
const FONT_TABLE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable";
const THEME_CONTENT_TYPE: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const THEME_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";

/// One extra part this splice knows how to carry over: its exact archive
/// path + bytes, the `[Content_Types].xml` `Override` content type, and
/// the relationship `Type` IRI `word/_rels/document.xml.rels` points at
/// it with.
struct ExtraPart<'a> {
    name: &'a str,
    data: &'a [u8],
    content_type: &'static str,
    rel_type: &'static str,
}

/// The extra parts `package` carries that this splice knows how to
/// re-attach: `word/styles.xml`, `word/numbering.xml`,
/// `word/fontTable.xml` by exact name, and every `word/theme/theme*.xml`
/// by prefix (ECMA-376 only ever wires one theme part, but copying every
/// one found costs nothing and drops nothing).
fn extra_parts(package: &SourcePackage) -> Vec<ExtraPart<'_>> {
    let mut out = Vec::new();
    for (name, content_type, rel_type) in [
        (STYLES_PART, STYLES_CONTENT_TYPE, STYLES_REL_TYPE),
        (
            "word/numbering.xml",
            NUMBERING_CONTENT_TYPE,
            NUMBERING_REL_TYPE,
        ),
        (
            "word/fontTable.xml",
            FONT_TABLE_CONTENT_TYPE,
            FONT_TABLE_REL_TYPE,
        ),
    ] {
        if let Some(data) = package.entry(name) {
            out.push(ExtraPart {
                name,
                data,
                content_type,
                rel_type,
            });
        }
    }
    for entry in &package.entries {
        if entry.name.starts_with("word/theme/") && entry.name.ends_with(".xml") {
            out.push(ExtraPart {
                name: &entry.name,
                data: &entry.data,
                content_type: THEME_CONTENT_TYPE,
                rel_type: THEME_REL_TYPE,
            });
        }
    }
    out
}

/// Splice `package`'s styles/numbering/theme/fontTable parts into an
/// already-built minimal `.docx` (`docx`), additively: new `[Content_
/// Types].xml` overrides, new `word/_rels/document.xml.rels` rows, and
/// the whole part bytes appended verbatim. Every existing entry —
/// `word/document.xml` included — is copied through byte-identical, and a
/// part `docx` already has keeps its own bytes, but for `styles.xml`: the one
/// built from the fragment `doc` holds only the styles the model mirrors, so
/// the source's stands in for it (issue #801). A package carrying none of the
/// known part names is a no-op that returns `docx` unchanged.
pub fn add_style_parts(
    docx: &[u8],
    package: &SourcePackage,
    doc: &DocumentTree,
) -> Result<Vec<u8>, DocxError> {
    let mut extras = extra_parts(package);
    if extras.is_empty() {
        return Ok(docx.to_vec());
    }

    let mut archive = ZipArchive::new(Cursor::new(docx))?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(archive.len() + extras.len());
    /* Issue #348 — read through the bounded reader, never allocating
    from the declared entry size. */
    let mut total = 0u64;
    let limits = crate::opc::limits::PackageLimits::DEFAULT;
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        let name = file.name().to_string();
        let buf = crate::opc::limits::read_entry_bounded(file, &name, &limits, &mut total)?;
        entries.push((name, buf));
    }
    if let Some(source) = package.entry(STYLES_PART)
        && let Some((_, own)) = entries.iter_mut().find(|(n, _)| n == STYLES_PART)
        && let Some(styles) = fragment_styles_xml(source, doc)
    {
        *own = styles.into_owned();
    }
    /* A part the fragment already wrote from the live model (a list the
    user added) is newer than the source package's. */
    extras.retain(|part| !entries.iter().any(|(n, _)| n == part.name));

    /* Issue #636 — the rows go through the ONE helper (`opc::rows`): ids
    above whatever the minimal package's rels hold. */
    let main_rels = PartNames::default().main_rels;
    let mut ids = RelIds::new(
        entries
            .iter()
            .filter(|(n, _)| *n == main_rels)
            .filter_map(|(_, b)| parse_relationships(b).ok())
            .flat_map(|r| r.items)
            .map(|r| r.id),
    );
    let rel_rows: Vec<NewRel<'_>> = extras
        .iter()
        .map(|part| NewRel {
            id: ids.mint().into(),
            rel_type: part.rel_type.into(),
            target: part
                .name
                .strip_prefix("word/")
                .expect("extra parts are always under word/")
                .into(),
            external: false,
            named: false,
        })
        .collect();
    let type_rows: Vec<NewType<'_>> = extras
        .iter()
        .map(|part| NewType::Override {
            part: part.name.into(),
            content_type: part.content_type,
        })
        .collect();
    for (name, data) in &mut entries {
        if name == CONTENT_TYPES_PART {
            *data = add_content_types(data, &type_rows)?.into_owned();
        } else if *name == main_rels {
            *data = add_relationships(name, data, &rel_rows)?.into_owned();
        }
    }

    for part in &extras {
        entries.push((part.name.to_string(), part.data.to_vec()));
    }

    let extra_bytes: usize = extras.iter().map(|p| p.data.len()).sum();
    let mut buf = Vec::with_capacity(docx.len() + extra_bytes);
    {
        let mut zip = ZipWriter::new(Cursor::new(&mut buf));
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        for (name, data) in &entries {
            zip.start_file(name, opts)?;
            zip.write_all(data)?;
        }
        zip.finish()?;
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::content_types::parse_content_types;
    use crate::writer::build_minimal_docx;
    use engine::{DocumentTree, Paragraph};
    use std::io::Read;

    fn zip_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut a = ZipArchive::new(Cursor::new(bytes)).expect("zip");
        (0..a.len())
            .map(|i| {
                let mut f = a.by_index(i).expect("entry");
                let mut b = Vec::new();
                f.read_to_end(&mut b).expect("read");
                (f.name().to_owned(), b)
            })
            .collect()
    }

    fn entry<'a>(entries: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .1
            .as_slice()
    }

    fn package_with(parts: &[(&str, &[u8])]) -> SourcePackage {
        SourcePackage::from_entries(parts.iter().map(|(n, d)| (n.to_string(), d.to_vec())))
    }

    fn styled_doc() -> DocumentTree {
        let mut doc = DocumentTree::default();
        doc.blocks.push_back(engine::Block::Paragraph(Paragraph {
            text: "Package title".into(),
            style_id: Some("Heading1".into()),
            ..Default::default()
        }));
        doc
    }

    const STYLES_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:rPr><w:b/></w:rPr></w:style></w:styles>"#;
    const NUMBERING_XML: &[u8] =
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;
    const THEME_XML: &[u8] =
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"/>"#;
    const FONT_TABLE_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

    #[test]
    fn no_extra_parts_is_a_byte_identical_no_op() {
        let minimal = build_minimal_docx(&styled_doc()).expect("build");
        let empty = SourcePackage::default();
        let out = add_style_parts(&minimal, &empty, &styled_doc()).expect("splice");
        assert_eq!(out, minimal);
    }

    #[test]
    fn splices_styles_numbering_theme_and_font_table() {
        let minimal = build_minimal_docx(&styled_doc()).expect("build");
        let package = package_with(&[
            ("word/styles.xml", STYLES_XML),
            ("word/numbering.xml", NUMBERING_XML),
            ("word/theme/theme1.xml", THEME_XML),
            ("word/fontTable.xml", FONT_TABLE_XML),
        ]);
        let out = add_style_parts(&minimal, &package, &styled_doc()).expect("splice");
        let entries = zip_entries(&out);

        assert_eq!(entry(&entries, "word/styles.xml"), STYLES_XML);
        assert_eq!(entry(&entries, "word/numbering.xml"), NUMBERING_XML);
        assert_eq!(entry(&entries, "word/theme/theme1.xml"), THEME_XML);
        assert_eq!(entry(&entries, "word/fontTable.xml"), FONT_TABLE_XML);

        /* `[Content_Types].xml` gains one Override per part; the
        original document.xml Override is kept untouched. */
        let ct = parse_content_types(entry(&entries, "[Content_Types].xml")).expect("parse ct");
        assert_eq!(ct.lookup("/word/styles.xml"), Some(STYLES_CONTENT_TYPE));
        assert_eq!(
            ct.lookup("/word/numbering.xml"),
            Some(NUMBERING_CONTENT_TYPE)
        );
        assert_eq!(
            ct.lookup("/word/theme/theme1.xml"),
            Some(THEME_CONTENT_TYPE)
        );
        assert_eq!(
            ct.lookup("/word/fontTable.xml"),
            Some(FONT_TABLE_CONTENT_TYPE)
        );
        assert_eq!(
            ct.lookup("/word/document.xml"),
            Some(
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            )
        );

        /* `word/_rels/document.xml.rels` gains one row per part, each
        with a unique id. */
        let rels =
            parse_relationships(entry(&entries, "word/_rels/document.xml.rels")).expect("rels");
        assert_eq!(rels.items.len(), 4);
        let mut ids: Vec<&str> = rels.items.iter().map(|r| r.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4, "relationship ids are unique");
        assert!(
            rels.by_type(STYLES_REL_TYPE)
                .any(|r| r.target == "styles.xml")
        );
        assert!(
            rels.by_type(NUMBERING_REL_TYPE)
                .any(|r| r.target == "numbering.xml")
        );
        assert!(
            rels.by_type(THEME_REL_TYPE)
                .any(|r| r.target == "theme/theme1.xml")
        );
        assert!(
            rels.by_type(FONT_TABLE_REL_TYPE)
                .any(|r| r.target == "fontTable.xml")
        );

        /* `word/document.xml` is untouched by the splice. */
        assert_eq!(
            entry(&entries, "word/document.xml"),
            entry(&zip_entries(&minimal), "word/document.xml")
        );
    }

    /// Issue #801 — copied text names character styles: the source's
    /// `styles.xml` goes along whole (what the model does not mirror too), as
    /// it is or, once the document holds a style it lacks, patched.
    #[test]
    fn a_fragment_in_a_character_style_carries_the_sources_styles() {
        const CODE: &str = r#"<w:style w:type="character" w:styleId="Code"><w:name w:val="Code"/><w:rPr><w:b/></w:rPr></w:style>"#;
        const GRID: &str =
            r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Table Grid"/></w:style>"#;
        let styles = format!(
            r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{CODE}{GRID}</w:styles>"#
        );
        let package = package_with(&[("word/styles.xml", styles.as_bytes())]);
        let mut doc = DocumentTree::default();
        doc.blocks.push_back(engine::Block::Paragraph(Paragraph {
            text: "main".into(),
            spans: vec![engine::StyleRun {
                start: 0,
                end: 4,
                style: engine::SpanStyle {
                    char_style: Some("Code".into()),
                    ..Default::default()
                },
            }],
            ..Default::default()
        }));
        let opened = add_style_parts(&build_minimal_docx(&doc).expect("build"), &package, &doc)
            .expect("splice");
        let doc = crate::read_docx(&opened).expect("read").document;
        let styles_of = |doc: &DocumentTree| {
            let fragment = doc.clipboard_fragment(doc.blocks.iter().cloned().collect());
            let docx =
                crate::build_clipboard_fragment_docx(&fragment, Some(&package)).expect("build");
            String::from_utf8(entry(&zip_entries(&docx), "word/styles.xml").to_vec()).expect("text")
        };
        assert_eq!(styles_of(&doc), styles);
        let patched = styles_of(&doc.with_char_style_for("Emphasis").0);
        for part in [CODE, GRID, r#"w:styleId="Emphasis""#] {
            assert!(patched.contains(part), "{part} is missing: {patched}");
        }
    }

    #[test]
    fn only_present_parts_are_spliced() {
        let minimal = build_minimal_docx(&styled_doc()).expect("build");
        /* A package that only carries styles.xml (no numbering / theme /
        fontTable) splices exactly that one part. */
        let package = package_with(&[("word/styles.xml", STYLES_XML)]);
        let out = add_style_parts(&minimal, &package, &styled_doc()).expect("splice");
        let entries = zip_entries(&out);
        assert!(entries.iter().any(|(n, _)| n == "word/styles.xml"));
        assert!(!entries.iter().any(|(n, _)| n == "word/numbering.xml"));
        assert!(!entries.iter().any(|(n, _)| n == "word/theme/theme1.xml"));
        assert!(!entries.iter().any(|(n, _)| n == "word/fontTable.xml"));
        let rels =
            parse_relationships(entry(&entries, "word/_rels/document.xml.rels")).expect("rels");
        assert_eq!(rels.items.len(), 1);
    }
}
