//! Per-part parsers (one module per `word/*.xml` member of the OPC archive).
//!
//! Phase 1 ships `document` only. Phase 2+ adds `styles`, `numbering`,
//! `settings`, `theme`, `header`, `footer`, `footnotes`, `endnotes`,
//! `comments`. See `OOXML_ROADMAP.md` §1.1 for the full target layout.

/// Issue #1190 — the parts whose values content controls show.
pub mod bound_data;
pub mod chart;
pub mod comments;
pub mod core_props;
pub mod document;
pub mod embedded_fonts;
pub mod endnotes;
pub(crate) mod external_picture;
pub mod footer;
pub mod footnotes;
pub(crate) mod format_change;
pub mod glossary;
pub mod header;
pub mod numbering;
pub(crate) mod omml;
pub(crate) mod page_vml;
pub(crate) mod picture_border;
pub mod rels;
pub(crate) mod row_exceptions;
pub mod settings;
pub(crate) mod shape;
pub(crate) mod shape_color;
mod shape_text;
pub(crate) mod shape_tree;
pub(crate) mod shape_vml;
pub mod styles;
pub mod table;
pub mod textbox;
pub mod theme;
pub(crate) mod vml_path;
