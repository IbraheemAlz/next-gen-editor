//! `word/_rels/document.xml.rels` — minimal read-only model (Phase 6b).
//!
//! Each `<Relationship Id="rId1" Type="..." Target="header1.xml"/>`
//! becomes a `(rid, target)` entry. The paginator resolves
//! `Section::header_ref` / `footer_ref` (the `r:id` from
//! `<w:headerReference>` / `<w:footerReference>`) by looking up the
//! relationship table, then loads the target part from the archive's
//! `other_entries`.

use crate::error::DocxError;
use std::collections::HashMap;

/// `word/_rels/document.xml.rels` (or any part's rels) as an `r:id → target`
/// map, over the ONE rels parser ([`crate::opc::relationships::
/// parse_relationships`]). Targets are returned as they appear in the rels
/// XML — typically relative (`header1.xml`); the resolver concatenates with
/// `word/` to reach the archive entry name.
pub fn parse_rels_xml(xml: &[u8]) -> Result<HashMap<String, String>, DocxError> {
    Ok(crate::opc::relationships::parse_relationships(xml)?
        .items
        .into_iter()
        .map(|r| (r.id, r.target))
        .collect())
}

/// Resolve a target string from `word/_rels/document.xml.rels` to the full
/// archive entry name (rooted at the zip root). The OOXML convention:
/// relative paths are anchored at `word/`. `header1.xml` → `word/header1.xml`.
pub fn resolve_target(target: &str) -> String {
    if target.starts_with('/') {
        target.trim_start_matches('/').to_string()
    } else if target.starts_with("word/") {
        target.to_string()
    } else {
        format!("word/{target}")
    }
}
