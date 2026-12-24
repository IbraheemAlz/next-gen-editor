//! Issue #1197 — the digital signatures of a file (ECMA-376 Part 2, 13). One
//! says that the file is still what its owner signed, and Word shows a file
//! that is not as forged. So the signatures go with the first save that
//! changed anything; a save that changed nothing keeps them. They are neither
//! checked nor made here.

use crate::error::DocxError;
use crate::opc::word_file::{named_with, targets, without_parts};
use std::collections::HashSet;
use std::io::{Cursor, Read};

/// What the types of the relationships start with that lead to the signatures
/// (`origin`, `signature`, `certificate`).
const RELATION: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/";
/// The content types of those three parts, in the order they name each other.
const TYPES: [&str; 3] = [
    "application/vnd.openxmlformats-package.digital-signature-origin",
    "application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml",
    "application/vnd.openxmlformats-package.digital-signature-certificate",
];
/// Where every writer puts them.
const FOLDER: &str = "_xmlsignatures/";
const PACKAGE_RELS: &str = "_rels/.rels";

type Entries = [(String, Vec<u8>)];

fn starts_with(text: &str, start: &str) -> bool {
    let head = text.get(..start.len());
    head.is_some_and(|head| head.eq_ignore_ascii_case(start))
}

/// The parts of a package that hold its signatures.
pub(crate) fn parts(entries: &Entries) -> HashSet<String> {
    let of_signature = |rel_type: &str| starts_with(rel_type, RELATION);
    let rels = entries.iter().find(|(name, _)| name == PACKAGE_RELS);
    let mut found = rels.map_or_else(Vec::new, |(name, xml)| {
        targets(entries, name, xml, &of_signature)
    });
    let names = entries.iter().map(|(name, _)| name);
    found.extend(names.filter(|name| starts_with(name, FOLDER)).cloned());
    named_with(entries, found, &of_signature)
}

/// Take the signatures out of a package, with every row about them. Whether
/// there were any.
pub(crate) fn leave_out(entries: &mut Vec<(String, Vec<u8>)>) -> Result<bool, DocxError> {
    let gone = parts(entries);
    without_parts(entries, &gone, &TYPES)?;
    Ok(!gone.is_empty())
}

/// One number for all that a package holds: the names and the bytes of its
/// parts, in whatever order they stand.
pub(crate) fn digest<'e>(parts: impl Iterator<Item = (&'e str, &'e [u8])>) -> Vec<u8> {
    let mut parts: Vec<Vec<u8>> = parts
        .map(|(name, data)| [name.as_bytes(), &[0], &engine::package::sha256(data)].concat())
        .collect();
    engine::sort::natural(&mut parts);
    engine::package::sha256(&parts.concat()).to_vec()
}

/// [`digest`] of a file the writer made.
pub(crate) fn digest_of(docx: &[u8]) -> Result<Vec<u8>, DocxError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx))?;
    let mut parts = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        parts.push((entry.name().to_owned(), data));
    }
    Ok(digest(parts.iter().map(|(name, data)| (&**name, &**data))))
}
