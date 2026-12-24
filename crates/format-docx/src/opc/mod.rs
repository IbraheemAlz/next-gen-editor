//! Open Packaging Conventions (ECMA-376 Part 2 / ISO/IEC 29500-2).
//!
//! The OPC layer knows nothing about WordprocessingML. It speaks
//! ZIP-based packages of XML *parts* glued together by `_rels/*.rels`
//! relationship files and a single `[Content_Types].xml` manifest.
//!
//! `archive` is the runtime container (the pass-through `DocxArchive`).
//! `content_types` and `relationships` are read-only typed parsers
//! (Phase 1): we parse them so later phases can navigate the package
//! structurally; the bytes themselves still ride the pass-through. `rows` is
//! the one way a save adds a row to either (issue #636), `row_edit` the one
//! way it takes one out or changes one (issue #1193).

pub mod archive;
#[cfg(test)]
mod attribute_limit_tests;
pub(crate) mod brought;
#[cfg(test)]
mod brought_tests;
pub mod cfb;
pub mod cfb_write;
pub mod content_types;
pub(crate) mod encrypt;
pub mod limits;
pub(crate) mod mend;
pub mod offcrypto;
pub mod old_password;
pub mod part_names;
pub mod protection_password;
pub mod relationships;
pub(crate) mod row_edit;
pub(crate) mod rows;
pub(crate) mod salvage;
#[cfg(test)]
mod salvage_tests;
pub(crate) mod signature;
pub mod splice;
pub(crate) mod well_formed;
pub mod word_file;

use crate::error::DocxError;
use std::io::{Cursor, Write};
use zip::write::{SimpleFileOptions, ZipWriter};

/// How the entry `name` is packed. A photo is packed already: to do it again
/// takes time for every megabyte and saves next to nothing, so it is stored as
/// it is.
pub(crate) fn packing(name: &str) -> SimpleFileOptions {
    let kind = name.rsplit('.').next().unwrap_or_default();
    let packed = ["jpeg", "jpg", "png", "gif", "webp"]
        .iter()
        .any(|packed| kind.eq_ignore_ascii_case(packed));
    SimpleFileOptions::default()
        .compression_method(if packed {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        })
        .unix_permissions(0o644)
}

/// `entries` as a package.
pub(crate) fn zipped(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, DocxError> {
    let mut buf = Vec::with_capacity(entries.iter().map(|(_, data)| data.len() / 2).sum());
    let mut zip = ZipWriter::new(Cursor::new(&mut buf));
    for (name, data) in entries {
        zip.start_file(name, packing(name))?;
        zip.write_all(data)?;
    }
    zip.finish()?;
    Ok(buf)
}
