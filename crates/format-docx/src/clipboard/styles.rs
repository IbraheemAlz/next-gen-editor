//! Issue #1301 — the styles of a copied text as bytes of their own, and read
//! again for the document it is pasted into (`engine::html_styles` says which
//! ones, and what becomes of them there).
//!
//! The bytes are a small `.docx` package: a main part with nothing in it, a
//! styles part with the definitions as a save writes them, so that what this
//! editor does not know of a style is in them too, and a numbering part with
//! their lists. On both sides the definitions go through the filter of the
//! objects ([`Markup::Styles`]). A style that is pasted keeps its definition
//! ([`engine::ParagraphStyle::source_xml`]), and that is what is saved.

use super::filter::{Markup, Place, filtered};
use super::package;
use super::paste::ObjectPaster;
use crate::opc::archive::{NUMBERING_XML, STYLES_XML};
use crate::opc::brought::{Brought, Row, Source};
use crate::opc::splice::{
    NUMBERING_CONTENT_TYPE, NUMBERING_REL_TYPE, STYLES_CONTENT_TYPE, STYLES_REL_TYPE,
};
use crate::schema::family::{self, NsFamily};
use crate::writer::{numbering, styles_patch};
use engine::DocumentTree;
use std::collections::BTreeSet;

/// Where definitions go.
struct Definitions<'a> {
    /// The document whose lists they may name; `None`: any list there is.
    lists_of: Option<&'a DocumentTree>,
    lists: BTreeSet<u32>,
    family: NsFamily,
}

impl Place for Definitions<'_> {
    fn relationship(&mut self, _: &str) -> Option<String> {
        None
    }

    fn address(&self, _: &str) -> Option<String> {
        None
    }

    /// No definition is itself in a style.
    fn has_style(&self, _: &str) -> bool {
        false
    }

    fn has_list(&mut self, num_id: &str) -> bool {
        let id = num_id.parse::<u32>().ok();
        let is = |id: &u32| {
            let doc = self.lists_of;
            doc.is_none_or(|doc| doc.numbering.num_instances.contains_key(id))
        };
        let id = id.filter(is);
        self.lists.extend(id);
        id.is_some()
    }

    fn takes_hidden(&self) -> bool {
        true
    }

    fn family(&self) -> NsFamily {
        self.family
    }
}

/// A package with these definitions and lists.
pub(super) fn packed(
    styles: Vec<u8>,
    lists: Option<Vec<u8>>,
    family: NsFamily,
) -> (Vec<u8>, Brought) {
    let mut out = Brought::default();
    let mut add = |id: &str, part: &str, bytes: Vec<u8>, content_type: &str, rel_type: &str| {
        out.add(part, bytes, Some(content_type));
        out.rows.push(Row {
            id: id.into(),
            rel_type: rel_type.into(),
            entry: Some(part.into()),
            address: String::new(),
        });
    };
    let types = (STYLES_CONTENT_TYPE, STYLES_REL_TYPE);
    add("nge_styles", STYLES_XML, styles, types.0, types.1);
    if let Some(lists) = lists {
        let types = (NUMBERING_CONTENT_TYPE, NUMBERING_REL_TYPE);
        add("nge_lists", NUMBERING_XML, lists, types.0, types.1);
    }
    let w = family::uri_for_prefix("w", family).unwrap_or_default();
    let main = format!("<w:document xmlns:w=\"{w}\"><w:body><w:p/></w:body></w:document>");
    (main.into_bytes(), out)
}

/// The styles `ids` of `doc`, whose package is `source`.
pub(super) fn copied(
    doc: &DocumentTree,
    source: &Source<'_>,
    ids: &BTreeSet<&str>,
) -> Option<Vec<u8>> {
    let part = source.package.part(&source.names.styles);
    let styles = styles_patch::definitions(part, doc, ids);
    let mut place = Definitions {
        lists_of: Some(doc),
        lists: BTreeSet::new(),
        family: NsFamily::Transitional,
    };
    let styles = filtered(styles.as_bytes(), Markup::Styles, &mut place)?;
    let lists = !place.lists.is_empty();
    let lists = lists.then(|| numbering::part_with(doc, &place.lists));
    let (main, parts) = packed(styles, lists, NsFamily::Transitional);
    package(main, &parts, Vec::new())
}

/// The document with the styles in `bytes`, for the one `paster` is for.
pub(super) fn pasted(
    paster: &ObjectPaster<'_>,
    bytes: &[u8],
    family: NsFamily,
) -> Option<DocumentTree> {
    let mut entries = paster.unpacked(bytes)?;
    let mut part = |name: &str| {
        let at = entries.iter().position(|(n, _)| n == name)?;
        Some(entries.swap_remove(at).1)
    };
    let (styles, lists) = (part(STYLES_XML)?, part(NUMBERING_XML));
    let mut place = Definitions {
        lists_of: None,
        lists: BTreeSet::new(),
        family,
    };
    let styles = filtered(&styles, Markup::Styles, &mut place)?;
    let elements = styles_patch::elements(&styles);
    let (main, parts) = packed(styles, lists, family);
    let mut doc = paster.read(main, parts)?;
    for (id, element) in elements {
        if let Some(style) = doc.styles.get_mut(&id) {
            style.source_xml = Some(element);
        } else if let Some(style) = doc.char_styles.get_mut(&id) {
            style.source_xml = Some(element);
        } else if let Some(style) = doc.table_styles.get_mut(&id) {
            style.source_xml = Some(element);
        }
    }
    Some(doc)
}
