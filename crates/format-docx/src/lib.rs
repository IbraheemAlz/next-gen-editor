//! `format-docx` — `.docx` reader + writer.
//!
//! ## Module layout (Phase 1 OPC refactor — see `OOXML_ROADMAP.md` §1.1)
//!
//! - [`opc`] — Open Packaging Conventions (ZIP container, content types,
//!   relationships). Knows nothing about WordprocessingML.
//! - [`parts`] — per-XML-part parsers (`document` ships in Phase 1;
//!   `styles`, `numbering`, `settings`, `theme`, `header`, `footer`,
//!   `footnotes`, `endnotes`, `comments` arrive in later phases).
//! - [`schema`] — shared OOXML element helpers (`ct_rpr`, etc.).
//! - [`error`] — the crate-wide [`DocxError`].
//! - [`style_resolver`] — Phase 3 cascade resolver (stub today).
//! - [`reader`] / [`writer`] — top-level orchestration.
//!
//! Public API stays stable across the refactor: [`read_docx`],
//! [`write_docx`], [`DocxArchive`], [`DocxError`], and
//! [`writer::build_minimal_docx`] keep their pre-refactor paths.

/// Issue #1480 - what is chosen in a file without a styles part.
#[cfg(test)]
mod assumed_look_tests;
#[cfg(test)]
mod builtin_table_styles_tests;
#[cfg(test)]
mod chapter_page_tests;
pub mod chart_edit;
mod clipboard;
pub mod error;
/// Issue #191 — crop, rotation and flips through read, save, resize, drag.
#[cfg(test)]
mod external_picture_tests;
mod gone_parts;
/// Issue #1271 — `<w:jc>` `both`, `distribute` and the Kashida values.
#[cfg(test)]
mod justified_ways_tests;
mod media_plan;
mod moved_notes;
pub mod new_shape;
#[cfg(test)]
mod new_shape_tests;
#[cfg(test)]
mod odd_files_tests;
pub mod opc;
mod page_background;
/// Issue #860 — page colour, watermarks and horizontal lines through read,
/// save and edit.
#[cfg(test)]
mod page_marks_tests;
#[cfg(test)]
mod page_said_tests;
#[cfg(test)]
mod page_theme_color_tests;
/// Issue #222 — a picture pasted into another part of the package.
#[cfg(test)]
mod part_scope_tests;
pub mod parts;
#[cfg(test)]
mod picture_framing_tests;
#[cfg(test)]
mod picture_parts_tests;
/// Issue #934 — a picture watermark set here.
#[cfg(test)]
mod picture_watermark_tests;
pub mod reader;
#[cfg(test)]
mod reader_block_marks_tests;
#[cfg(test)]
mod reader_block_placement_tests;
#[cfg(test)]
mod reader_hardening_tests;
#[cfg(test)]
mod reader_well_formed_tests;
mod restored_looks;
mod restored_settings;
pub mod schema;
#[cfg(test)]
mod schema_required_tests;
pub mod shape_look;
#[cfg(test)]
mod shape_look_room_tests;
#[cfg(test)]
mod shape_look_tests;
pub mod style_resolver;
#[cfg(test)]
mod style_tabs_tests;
#[cfg(test)]
mod symbol_marker_tests;
#[cfg(test)]
mod undefined_table_style_tests;
/* Issues #639 / #808 - the document's tab grid and bar stops, read and
written back. */
/// What a reviewer leaves in a saved file.
#[cfg(test)]
mod review_mark_tests;
#[cfg(test)]
mod shading_tests;
/// Issue #1197 - digitally signed files.
#[cfg(test)]
mod signature_tests;
#[cfg(test)]
mod tab_stop_tests;
/// Issue #185 - a table beside which text runs.
#[cfg(test)]
mod table_position_tests;
#[doc(hidden)]
pub mod test_fixtures;
#[cfg(test)]
mod text_color_tests;
#[cfg(test)]
mod text_ground_tests;
/// Issue #1193 - documents, templates and their macro kinds.
#[cfg(test)]
mod word_file_tests;
#[cfg(test)]
mod word_look_tests;
pub mod writer;

pub use clipboard::{ObjectCopier, ObjectPaster};
pub use error::{DamagedPart, DocxError, DocxWarning, WriteNote};
pub use media_plan::{StoryPart, saved_media_bytes};
pub use opc::archive::{
    DOC_XML, DocxArchive, check_document_xml_well_formed, check_part_xml_well_formed,
    first_forbidden_character, read_docx, read_docx_repaired, read_docx_with_limits,
    read_docx_with_password, read_docx_with_settings,
};
pub use opc::cfb::{CompoundFileKind, sniff_compound_file};
pub use opc::encrypt::encrypt_package;
pub use opc::limits::{PackageLimit, PackageLimits};
pub use opc::old_password;
pub use opc::protection_password::{
    MAX_PROTECTION_ROUNDS, Uncheckable, new_protection, opens_protection, with_old_password,
};
pub use opc::word_file::WordFile;
pub use parts::omml::{
    OpenFormula, formula_from, formula_xml, new_formula, open_formula, pasted_formula, read_formula,
};
pub use restored_settings::complete_restored_settings;
pub use writer::{
    build_minimal_docx, run_properties_xml, save_as_signed, save_docx, save_docx_with_notes,
    save_unsigned, save_word_file_with_notes, write_docx, write_docx_with_notes,
};

/// What the drawings of a legacy `.doc` (`format-doc`, issue #581) share with
/// the DrawingML and VML readers: they say the same things in other bytes.
pub mod shapes {
    pub use crate::parts::picture_border::line_of_sides;
    pub use crate::parts::shape::{Space, is_plain_box};
    pub use crate::parts::shape_color::{capped, preset_dash};
    pub use crate::parts::shape_vml::{gradient_along, gradient_around, preset_by_number};
    pub use crate::parts::vml_path::{MAX_FORMULAS, PathSource};
}

/// Issue #213 — build a clipboard `.docx` fragment for `doc`, and — when
/// the source document carries a retained package (`DocumentTree::
/// source_package`, issue #134) — additively splice its `styles.xml` /
/// `numbering.xml` / theme / `fontTable.xml` parts into the fragment
/// (`opc::splice::add_style_parts`), so pasting the fragment into Word or
/// another instance of this editor resolves the style and numbering
/// definitions its paragraphs reference instead of silently falling back
/// to plain defaults. A document with no retained package (never opened
/// from `.docx`, or an in-memory-only tree) falls through byte-identical
/// to [`build_minimal_docx`].
///
/// `from` is the story part the fragment was cut from: the pictures, charts
/// and other parts its objects name by the ids of that part come along (issue
/// #933).
pub fn build_clipboard_fragment_docx(
    doc: &engine::DocumentTree,
    source_package: Option<&engine::SourcePackage>,
    from: &StoryPart,
) -> Result<Vec<u8>, DocxError> {
    let Some(package) = source_package else {
        return writer::build_minimal_docx(doc);
    };
    let along = opc::brought::Source::new(Some(package), from).along(&doc.blocks);
    /* Issues #765 / #801 — the fragment's lists and styles come with
    everything the source parts say of them: patched there when the editor
    changed one, else the parts themselves. */
    let kind = WordFile::Document;
    let fragment = writer::build_fragment_docx(doc, Some((package, &along)), kind)?;
    opc::splice::add_style_parts(&fragment, package)
}
