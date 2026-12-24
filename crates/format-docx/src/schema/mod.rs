//! Shared OOXML schema constants + element helpers reused across part parsers.
//!
//! The `ct_*` submodules wrap individual `CT_*` complex types from the
//! WordprocessingML schema (ECMA-376 Part 1, §17). They are read-side helpers
//! shared between every `parts::*` parser — writer-side serialization stays
//! local to each part for now.

pub mod anchor_patch;
pub mod block_envelope;
pub(crate) mod breaks;
pub mod change_tag;
pub mod comment_anchors;
pub(crate) mod ct_pbdr;
pub mod ct_ppr;
pub mod ct_rpr;
pub(crate) mod ct_sectpr;
pub(crate) mod ct_shd;
pub(crate) mod ct_tabs;
pub mod ct_tbl;
pub mod drawing;
pub(crate) mod drawing_patch;
#[cfg(test)]
mod drawing_patch_tests;
pub(crate) mod drawing_places;
pub mod effect_extent;
#[cfg(test)]
mod effect_extent_tests;
pub mod family;
#[cfg(test)]
mod fill_rect_tests;
pub mod grab_bag;
pub(crate) mod mce;
pub(crate) mod measure;
pub mod ns_normalize;
pub mod personal_info;
pub(crate) mod picture_swap;
pub mod ruby;
#[cfg(test)]
mod shape_turn_tests;
pub mod source_markup;
pub(crate) mod vml_patch;
#[cfg(test)]
mod vml_patch_tests;
pub mod wp_anchor;

/// WordprocessingML namespace.
pub const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Relationships namespace (used by `*.rels` parts).
pub const NS_R: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Content-types namespace (used by `[Content_Types].xml`).
pub const NS_CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

/// Issue #325 — the Transitional ↔ Strict namespace-family table.
pub use family::{NS_W_STRICT, NsFamily};
