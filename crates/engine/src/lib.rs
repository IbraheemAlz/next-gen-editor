//! `engine` — document model + undo stack.
//!
//! Phase 1 weeks 15–18: plain-text paragraphs, in-place text insertion,
//! cheap snapshots via [`Vector`] for undo/redo.
//!
//! # Wire-value validation policy (issues #114–#117)
//!
//! Every byte offset, block path and table dimension that reaches this
//! crate ultimately comes off the RPC wire (or from a replayed event log),
//! so nothing here may trust one. The rules, applied at the model
//! boundary so no caller has to remember them:
//!
//! - **Byte offsets snap down** ([`snap_offset`] / [`Paragraph::snap_offset`]).
//!   An offset is first capped at `text.len()`, then floored to the nearest
//!   UTF-8 char boundary at or before it — *an offset strictly inside a
//!   scalar denotes the boundary before that scalar*. Floor (not ceil,
//!   not reject) because it extends the long-standing `min(len)` clamp
//!   the same way for both range ends, is idempotent (so "clamping is a
//!   no-op" is exactly the validity test), and turns a stale-by-a-byte
//!   caret from an async shell into the nearest sensible position
//!   instead of a worker trap. Every `Paragraph` primitive that slices or
//!   stores an offset (`delete_text`, `split_at`, `apply_style`,
//!   `with_spliced_range`, `word_bounds`, …) and every `DocumentTree`
//!   mutation that stores one (`insert_text`, the tracked-change family,
//!   fields, comments, inline objects) goes through it.
//! - **Block paths never index unchecked.** The `*_in_top` / `*_in_vec`
//!   helpers resolve every step with `get` and return `None` for a path
//!   that does not address what the caller expects; an `im::Vector::set`
//!   is always preceded by a bounds check.
//! - **Table dimensions are capped before allocation**
//!   ([`MAX_TABLE_ROWS`], [`MAX_TABLE_COLS`], [`MAX_TABLE_CELLS`]) and
//!   every row / column / cell coordinate is resolved through
//!   [`DocumentTree::resolve_table_target`], which returns a typed
//!   [`TableError`] instead of panicking. The infallible mutation
//!   helpers stay lenient (out-of-range → unchanged tree) for internal
//!   callers; the `engine-wasm` command handlers use the checked
//!   resolver so the shell gets an `Event::Error` it can show.
//! - **Scales are rejected, not silently clamped, when non-finite**
//!   ([`validate_finite_scale`], issue #186). `Command::SetZoom` /
//!   `SetDeviceScale` carry an `f32` that lands in `RenderConfig.scale`
//!   and, from there, every layout + DPR computation. `f32::clamp`
//!   leaves a NaN `self` untouched (`NaN < min` and `NaN > max` are
//!   both `false`), so a NaN wire value used to sail straight through
//!   the existing `.clamp(MIN, MAX)` call. `±∞` already clamped
//!   correctly (an out-of-range comparison against infinity is not
//!   `false`), but is rejected too so the boundary has one rule:
//!   finite in, or a typed `Event::Error`, never NaN/∞ out.
//! - **Calendar fields are range-checked before they're cached**
//!   ([`validate_render_date`], issue #187). `Command::SetRenderDate`
//!   feeds `year`/`month`/`day`/`hour`/`minute` straight into
//!   `render_date_time_picture`'s `format!` calls; nothing there
//!   panics on a garbage value (issue #187's own repro was a fuzzer-
//!   sent `month: 960_639_140`), but a nonsense date silently lands in
//!   DATE/TIME field text on the next F9 or save. Rejected instead:
//!   year `1..=9999`, month `1..=12`, day valid for that month (leap
//!   years included), hour `0..=23`, minute `0..=59`.

/* A table holds rows, which hold cells, which hold tables, each behind a list
type of its own: more levels than the compiler looks through by default when
it asks whether a document may go to another thread. */
#![recursion_limit = "256"]

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Issue #922 — the list of top-level blocks, its elements shared one by one.
mod persistent;
pub use persistent::Vector;
mod shared;
pub use shared::Shared;
/// Issue #1337 — the headers and notes beside the body, each shared by itself.
mod parts;
pub use parts::Parts;
mod block_tally;
pub use block_tally::{BlockTally, ChangeTally};
pub use note_numbers::NotesRead;
/// Issue #776 — a Backspace takes one combining mark, not its letter.
mod backspace;
#[cfg(test)]
mod backspace_tests;
/// Issue #1452 — a story or a cell of a file that ends with a table.
mod behind_tables;
mod block_remap;
#[cfg(test)]
mod block_tally_tests;
pub mod chart;
pub mod content_control;
mod control_copy;
pub mod control_date;
mod control_locks;
mod control_split;
/// Issue #1190 — content controls whose value stands in a data part.
pub mod data_binding;
pub use block_remap::CellMove;
pub use control_locks::{TableTouch, Touch};
/// Issue #801 — character styles (`<w:rStyle>`): the table, the built-in
/// ones, the toggle rule, linked halves.
pub mod char_styles;
#[cfg(test)]
mod char_styles_tests;
pub use char_styles::{COMMENT_MARK_STYLE, CharacterStyle, CharacterStyles};
/// Issue #866 — bookmarks: listed, added, deleted, and kept by an edit.
mod bookmarks;
pub use bookmarks::{
    BookmarkNameError, BookmarkRange, MAX_BOOKMARK_NAME_CHARS, bookmarks_of, check_bookmark_name,
};
/// Issue #1240 — paragraphs and rows past what stands beside them.
mod block_move;
/// Issue #866 — captions and the `SEQ` fields that number them.
mod captions;
/// Issue #1249 — where places stand after an edit that moved blocks or cells.
mod carried_places;
pub use captions::{Caption, CaptionLabel, ChapterSeparator, InChapter, NumberLook};
/// Issue #1077 — the "Text Wrapping" break.
mod clearing_break;
pub use clearing_break::BreakClear;
/// Issue #1220 — which section a new header is made in.
mod band_home;
/// Issue #1277 — the comments on text that is cut or copied, and pasted.
mod comment_copy;
/// Issue #692 — the number of a new comment, and where a comment goes
/// whose paragraph is gone.
#[cfg(test)]
mod comment_place_tests;
/// Issue #264 — comments in headers, footers, notes and text boxes.
mod comment_stories;
#[cfg(test)]
mod comment_stories_tests;
pub use comment_stories::StoryComment;
/// Issue #1180 — the text of a comment.
mod comment_text;
#[cfg(test)]
mod comment_text_tests;
pub use comment_text::{WordChange, comment_paragraphs};
mod references;
pub use references::{ReferenceContent, ReferenceEnv, ReferenceKind, ReferenceTarget};
/// Issue #459 - the 22-inch bound on drawing extents and offsets.
mod emu_bounds;
/// Issue #862 — a control around blocks or rows outlives an edit that removes
/// its first or last one.
mod envelope;
#[cfg(test)]
mod envelope_tests;
pub use emu_bounds::{
    MAX_DRAWING_EMU, clamp_extent_emu, clamp_offset_emu, first_image_beyond_bound,
    fit_extent_within_bound,
};
/// Issue #191 - a picture's crop rectangle, rotation and flips.
mod image_framing;
pub use image_framing::{
    CROP_FULL, CropWindow, FULL_TURN, ImageCrop, ImageFraming, MAX_CROP, MIN_CROP, WASHOUT_BLACK,
    WASHOUT_STRENGTH, washed_out,
};
/// Issue #191 - the HTML of a cropped / turned picture (clipboard, export).
mod image_framing_html;
pub use image_framing_html::FramedImg;
/// Issue #720 - a picture's natural size (declared density) and the
/// scale-down-only fit into the text area it lands in.
mod image_natural;
pub use image_natural::{
    DEFAULT_IMAGE_DPI, EmuPerPixel, TextArea, declared_density, natural_extent_emu, pixel_size,
    shrink_to_fit,
};
/// Issue #1097 - which way up a photo is.
mod image_orientation;
pub use image_orientation::{browser_style, stored_pixels, upright_framing};
/// Issue #853 — crop, turn, mirror, size and place of a picture, in one edit.
mod picture_edit;
mod picture_replace;
/// Issue #299 — a picture that nothing shows any more leaves the document.
mod unshown_pictures;
#[cfg(test)]
mod unshown_pictures_tests;
/* Issue #896 — alternative text, the decorative mark: what an object's own
markup says about it. */
mod object_props;
pub use object_props::{AltText, with_link_row};
pub use picture_edit::{PictureFrameChange, PictureWrap};
pub use picture_replace::NewPicture;
/// Issue #825 — how a counter is spelled (letters, Roman numerals, words), once.
mod counter_format;
/// Issue #1305 — a new object that floats: its place, its number, its mark.
mod object_insert;
pub use counter_format::{MAX_LETTER_COUNTER, PageNumFormat};
/// Issue #503 - Word's bounds for the page / paragraph point fields
/// (margins, indents, gutters, tab stops, line-spacing multiples).
/// Issue #460 — section text columns and THE column-geometry resolution.
mod columns;
pub use columns::{
    ColumnBand, ColumnDef, ColumnLayout, ColumnSpec, DEFAULT_COLUMN_SPACE_PT, MAX_COLUMNS,
    NOTE_COLUMN_SPACE_PT, clamp_column_count, column_count_in_bound,
};
/// Issue #935 — what lies over the page colour.
mod page_fill;
pub use page_fill::PageFill;
/* Issues #920 / #921 — paragraphs as records with fields. */
mod paragraph_run;
/// Issues #1094 / #309 — plain text of several lines, pasted.
mod paste_lines;
/// Issue #1244 — items pasted into another list of the document.
mod paste_list;
/// Issues #1114 / #373 — where pasted text meets the paragraph it goes into.
mod paste_seam;
use paste_seam::Pasted;
#[cfg(test)]
mod paste_seam_tests;
/// Whole lines pasted into a line.
#[cfg(test)]
mod pasted_lines_tests;
pub use paragraph_run::{ParagraphRun, RunRefusal, TextSeparator, text_fields};
/// Issue #815 — setting / reading a paragraph's space before / after.
mod paragraph_settings;
pub use paragraph_settings::{Ask, BODY_TEXT_LEVEL, ParagraphPatch, ParagraphSettings};
mod point_bounds;
/// A paragraph as it lays out, for every paragraph tool.
mod shown_paragraph;
pub use point_bounds::{
    MAX_LINE_SPACING_MULTIPLE, MAX_POINT_FIELD_PT, MAX_POINT_FIELD_TWIPS, MAX_TAB_STOPS,
    MIN_LINE_HEIGHT_PT, MIN_LINE_SPACING_MULTIPLE, MIN_PAGE_SIDE_PT, MIN_TEXT_AREA_PT,
    TextAreaAxis, column_gutter_in_bound, column_width_in_bound, first_point_field_beyond_bound,
    fit_margins_to_text_area, indent_in_bound, line_height_in_bound,
    line_spacing_multiple_in_bound, margin_in_bound, margins_leave_text_area, page_side_in_bound,
    paragraph_spacing_in_bound, tab_position_in_bound,
};
/// Issue #503 (residue) - Word's 2..=96 eighth-point border stroke width.
mod border_bounds;
pub use border_bounds::{
    MAX_BORDER_EIGHTH_PT, MAX_BORDER_SPACE_PT, MIN_BORDER_EIGHTH_PT, border_size_in_bound,
    border_size_range, clamp_border_eighth_pt, first_border_beyond_bound,
};
/// Issue #503 (item 1) - the restore-side clamp of both bounds above
/// (`DocumentTree::repair_bounds`).
mod bounds_repair;
/// Issue #501 - Word's 1638 pt / 1 pt font-size bound.
mod font_size_bounds;
pub use bounds_repair::repair_span_style_sizes;
pub use font_size_bounds::{
    MAX_FONT_SIZE_PT, MIN_FONT_SIZE_PT, clamp_font_size_pt, first_font_size_beyond_bound,
    font_size_in_bound,
};
/// Issue #432 — `SetParagraphBorders` stores DIRECT borders.
mod cell_look;
mod cell_text;
pub use cell_text::{CellTextDirection, CellTextFlow, TextTurn};
#[cfg(test)]
mod cell_look_tests;
/// Issue #847 — Change Case.
mod change_case;
#[cfg(test)]
mod change_case_tests;
mod direct_borders;
/// What one sets by hand, and what stays of it in the document (#1143, #1146,
/// #1199).
mod direct_format;
pub use direct_borders::{BorderEdges, BordersApart, BordersPatch};
/// Issue #1133 — a paragraph mark in the result of a field.
mod cut_fields;
pub use cut_fields::JoinedResult;
#[cfg(test)]
mod direct_borders_tests;
#[cfg(test)]
mod direct_format_tests;
/// Issues #1131 / #1132 — a field's result somebody corrected.
mod field_result;
pub mod fields;
pub mod file_record;
pub use field_result::{ResultEdge, Struck, correcting_part};
/// Issue #845 — THE text matcher and the search over a document.
pub mod find;
#[cfg(test)]
mod find_tests;
pub mod form_field;
pub use change_case::{CaseChange, LetterCase, capital};
/// Issue #415 — the four fonts of a run and which character shows which.
mod font_slots;
/// Issue #847 — the Format Painter's copy and paste of formatting.
mod format_painter;
#[cfg(test)]
mod format_painter_tests;
pub use format_painter::CopiedFormat;
/// Issue #848 — font-size, alignment, indent and spacing steps from where
/// each paragraph and run is.
mod format_steps;
#[cfg(test)]
mod format_steps_tests;
/// Issue #1271 — the ways to justify.
#[cfg(test)]
mod justified_ways_tests;
pub use format_steps::{AlignTo, FONT_SIZE_LIST, FontSizeStep};
mod change_steps;
#[cfg(test)]
mod change_steps_tests;
mod change_words;
#[cfg(test)]
mod change_words_tests;
pub use change_words::{ChangeWords, HELD, LOOKS};
mod changed_places;
#[cfg(test)]
mod changed_places_tests;
pub use changed_places::ALL_CHANGED;
/// Issue #630 — the list a paragraph is in: its own `<w:numPr>`, else
/// its style's.
#[cfg(test)]
mod list_binding_tests;
/// Issue #845 — the matches of a search swapped for other text.
pub mod replace;
#[cfg(test)]
mod replace_tests;
pub use change_steps::Change;
mod revision_refs;
/// Issue #623 — paragraph spacing cascades per gap, explicit zeros included.
#[cfg(test)]
mod spacing_cascade_tests;
/// Issues #637 / #638 — the first / last caret home of a story.
#[cfg(test)]
mod story_end_tests;
pub use revision_refs::{RevisionEntry, RevisionPick, RevisionRef, RevisionSlot};
/// Issue #368 — the document's stories (body, headers, footers, notes, text
/// boxes) and how each is edited as a tree of its own.
mod stories;
pub use stories::{StoryRef, StoryRoot};
pub mod builtin_styles;
#[cfg(test)]
mod builtin_styles_tests;
/// Issue #864 — Word's built-in table styles, materialized on first use.
pub mod builtin_table_styles;
#[cfg(test)]
mod builtin_table_styles_tests;
/// Issue #847 — Clear All Formatting, Ctrl+Space and Ctrl+Q.
mod clear_format;
#[cfg(test)]
mod clear_format_tests;
pub use clear_format::ClearScope;
/// Issue #717 — the counts reach nested tables, text boxes and notes.
#[cfg(test)]
mod count_tests;
/// Issue #697 — the field audit notes (restamp depth, overlapping
/// results, field-code kinds, the instruction tokenizer, `_Toc` names).
#[cfg(test)]
mod field_audit_tests;
/// Issue #1171 — two fields over several paragraphs that meet in one paragraph.
#[cfg(test)]
mod field_meeting_tests;
/// Issue #1123 — `PAGE \* ROMAN`.
#[cfg(test)]
mod field_number_tests;
#[cfg(test)]
mod html_direction_tests;
#[cfg(test)]
mod html_field_tests;
/// Issue #718 — each look of a run through a copy and a paste.
#[cfg(test)]
mod html_look_tests;
/// Issues #781 / #749 — other word processors' clipboard HTML.
#[cfg(test)]
mod html_note_tests;
#[cfg(test)]
mod html_para_look_tests;
#[cfg(test)]
mod html_para_settings_tests;
#[cfg(test)]
mod html_paste_tests;
#[cfg(test)]
mod html_sources_tests;
#[cfg(test)]
mod html_table_tests;
/// Issue #803 — the ONE counting rule of list markers, and the markers
/// (re-exported by [`numbering`]).
mod list_count;
#[cfg(test)]
mod list_count_tests;
/// Issues #752 / #768 / #744 — Backspace at an item's start, Tab on a
/// list's first item, Restart / Continue numbering.
mod list_edit;
/// Issue #689 — which list a list toggle continues or starts.
#[cfg(test)]
mod list_toggle_tests;
/// Issue #1205 — fields that keep the result they have.
#[cfg(test)]
mod locked_field_tests;
mod text_count;
pub use list_edit::INDENT_STOP_TWIPS;
/// Issue #1461 — a list goes on behind one that counts in other signs.
#[cfg(test)]
mod list_continue_tests;
#[cfg(test)]
mod list_edit_tests;
/// Issues #1221 / #1223 — the bullet, the number format or the scheme of a
/// list, chosen.
mod list_format;
pub use list_format::{
    ARABIC_DIGITS, ListFormat, ListMarker, ListMarkerInUse, ListReach, ListScheme,
};
#[cfg(test)]
mod arabic_list_tests;
/// Issue #1224 — headings that number themselves.
mod heading_numbers;
/// Issue #1478 — a list button below the first level of a list.
#[cfg(test)]
mod list_button_level_tests;
#[cfg(test)]
mod list_format_tests;
pub use heading_numbers::{HeadingNumbering, HeadingNumbers};
#[cfg(test)]
mod heading_numbers_tests;
/// Issue #1250 — a level key where the list has no further level.
mod list_levels;
use list_levels::LevelStep;
/// Issues #885 / #886 / #916 — how an item's number looks, where it stands
/// and whether it shows.
mod check_items;
mod list_look;
/// Issue #887 — the levels of a list made with a Word list style.
mod list_style_link;
/// Issues #560 / #558 — engine-minted paragraphs take the style cascade;
/// the default character style formats runs naming none.
#[cfg(test)]
mod minted_paragraph_tests;
mod nesting;
#[cfg(test)]
mod page_decor_command_tests;
mod page_setup;
#[cfg(test)]
mod page_setup_tests;
pub use page_setup::{NoTextArea, PageMargins, PageSetupChange, PaperSize, same_page_length};
mod page_valign;
#[cfg(test)]
mod page_valign_tests;
pub use page_valign::PageVAlign;
#[cfg(test)]
mod indent_sides_tests;
/// Issue #1110 — the look of the one paragraph several lines will be.
mod joined_look;
#[cfg(test)]
mod joined_look_tests;
/// Issue #302 — the marks of a move between two blocks.
mod move_marks;
#[cfg(test)]
mod paper_size_tests;
#[cfg(test)]
mod para_border_cascade_tests;
mod para_change;
#[cfg(test)]
mod para_change_tests;
#[cfg(test)]
mod paragraph_mark_tests;
#[cfg(test)]
mod paragraph_merge_tests;
#[cfg(test)]
mod paragraph_sort_tests;
/// Issue #561 — a range deleted / copied across containers; issue #615 —
/// snapped to whole rows of a table it enters, cleared or removed.
mod range_delete;
#[cfg(test)]
mod revision_twins_tests;
pub use range_delete::RowDelete;
/// Issue #901 — which paragraphs of a selection a paragraph tool acts on.
#[cfg(test)]
mod paragraph_targets_tests;
/// Issues #977 / #1091 — the document as a text file.
mod plain_text;
#[cfg(test)]
mod plain_text_file_tests;
#[cfg(test)]
mod plain_text_tests;
#[cfg(test)]
mod range_delete_tests;
/// Issue #617 — a selection as standalone blocks, over the same targets as
/// its plain text: what the clipboard's rich flavours are written from.
mod range_slice;
#[cfg(test)]
mod range_slice_tests;
#[cfg(test)]
mod range_target_tests;
/// What the recorded changes of properties share.
mod recorded;
mod resolve_map;
#[cfg(test)]
mod revision_tests;
pub use resolve_map::{PlacedAt, Reach, ResolveMap};
#[cfg(test)]
mod resolve_map_tests;
/// Issues #47 / #67 — what the four views of the Review tab show.
mod review_view;
pub use review_view::{ReviewLens, ReviewView};
#[cfg(test)]
mod own_mark_tests;
#[cfg(test)]
mod review_marks_tests;
#[cfg(test)]
mod review_view_tests;
mod revisions;
#[cfg(test)]
mod revisions_since_tests;
/// Issue #852 — which runs are marked right-to-left, and who marks them.
mod run_direction;
/// Issue #279 — the headers and footers of an exported page.
mod section_bands;
#[cfg(test)]
mod toc_section_tests;
pub use section_bands::{Band, BandedSection};
/// Issue #1125 — pictures beside the HTML of a paste.
mod html_brought;
/// Issue #806 — the pictures in an RTF.
pub mod rtf_pictures;
/// Issue #1207 — section breaks in a copy.
mod section_copy;
pub use section_copy::PastedBand;
/// Issue #967 — a tracked change of a section's page setup.
mod section_change;
#[cfg(test)]
mod section_change_tests;
/// Issue #715 — a section re-addressed across one Undo / Redo.
mod section_history;
pub use section_history::section_after_history_step;
/// Issue #1076 — a part of the document made sections of its own.
mod page_part;
#[cfg(test)]
mod page_part_tests;
pub use page_part::{PagePart, PartPages, PartRefusal};
mod section_scope;
#[cfg(test)]
mod section_scope_tests;
pub use section_scope::SectionScope;
/// Issue #163 — the text boxes that are as high as their text.
mod text_box_heights;
/// Issue #787 — a text box re-addressed across one Undo / Redo.
mod text_box_history;
#[cfg(test)]
mod text_box_history_tests;
pub use text_box_history::{text_box_after_history_step, text_box_after_update};
#[cfg(test)]
mod row_snap_tests;
#[cfg(test)]
mod section_mark_tests;
#[cfg(test)]
mod style_cascade_tests;
/// Issue #658 — the paragraph-style gallery a style menu lists.
pub mod style_gallery;
#[cfg(test)]
mod style_gallery_tests;
pub use style_gallery::{GalleryEntry, StyleGallery, style_display_name};
/// Issue #1104 — where a caret goes whose place is gone.
mod nearest_place;
/// Issue #294 — the paragraph that Enter at the end of a heading begins.
mod next_style;
#[cfg(test)]
mod next_style_tests;
/// Issues #1298 / #1299 — a style made from formatted text, or brought to
/// match it.
mod own_styles;
#[cfg(test)]
mod own_styles_tests;
pub use own_styles::{NewStyle, StyleKind, StyleRefusal, is_style_of_word};
/// Issue #1189 — the small text over a word.
pub mod phonetic_guide;
/// What a style says, and a change of it (issue #1348).
mod style_change;
mod style_family;
pub use style_change::StyleChange;
mod style_reset;
#[cfg(test)]
mod style_reset_tests;
#[cfg(test)]
mod style_stories_tests;
/* Issue #846 - links: finding, making, changing, removing; their look. */
#[cfg(test)]
mod followed_links_tests;
mod link_style;
#[cfg(test)]
mod link_tests;
mod link_typed;
mod links;
#[cfg(test)]
mod object_link_tests;
pub use link_style::LINK_COLOR;
pub use links::{
    LinkEdit, LinkScope, ParagraphLink, TOP_OF_DOCUMENT, is_safe_link_code, openable_url,
};
/* Issues #846 / #850 - headings in document order, and bookmarks. */
mod outline;
#[cfg(test)]
mod outline_tests;
pub use outline::{OutlineHeading, is_hidden_bookmark};
mod table_delete;
pub(crate) use table_delete::RowGone;
pub use table_delete::TableLines;
#[cfg(test)]
mod table_bookmark_tests;
/// Issue #920 — text becomes a table and a table becomes text.
mod table_convert;
#[cfg(test)]
mod table_convert_tests;
#[cfg(test)]
mod table_delete_tests;
pub use table_convert::{ConvertRefusal, Converted};
mod table_insert;
pub use table_insert::TableSeed;
mod table_paste;
pub use table_paste::copied_cells;
/// Issue #185 — the place of a table beside which text runs.
mod table_position;
pub use table_position::{TableAnchor, TableOffset, TablePosition, TextDistance};
/// Issue #924 — what the cells say about the widths of the grid columns.
mod table_columns;
/// Issue #986 — the grid columns a row skips.
mod table_gaps;
#[cfg(test)]
mod table_gaps_tests;
#[cfg(test)]
mod table_insert_tests;
#[cfg(test)]
mod table_paste_tests;
pub use table_columns::AskedWidth;
#[cfg(test)]
mod table_columns_tests;
/// Issue #864 — Table Properties: place, widths, rows, columns, cells.
mod table_props;
pub use table_props::{
    AutoFit, CellPropsEdit, ColumnPropsEdit, RowPropsEdit, SharedTableProps, TablePropsEdit,
};
/// Issue #1175 — a line of a table that is dragged.
mod table_lines;
#[cfg(test)]
mod table_lines_tests;
/// Issue #1355 — cells split into columns and rows.
mod table_split_cells;
pub use table_split_cells::CellSplit;
/// What empty cells leave in the cell they are merged into.
#[cfg(test)]
mod table_merge_empty_tests;
#[cfg(test)]
mod table_props_tests;
/// Issue #864 — rows sorted by the text, numbers or dates of columns.
mod table_sort;
/// Issue #1356 — one table made two.
mod table_split;
#[cfg(test)]
mod table_split_cells_tests;
pub use table_sort::{ParagraphSortKey, SortKey, SortKind, SortRefusal};
/// Issue #660 — a tracked change of how a table, a row or a cell is set.
mod table_change;
#[cfg(test)]
mod table_look_tests;
#[cfg(test)]
mod table_sort_tests;
pub use table_change::{PropsChange, TrackedProps};
/// Issue #726 — what a table style says about the table, its rows and cells.
mod table_style_props;
#[cfg(test)]
mod table_style_props_tests;
pub use table_style_props::{RowFormat, StyledRowProps, StyledTableProps};
mod row_exceptions;
pub use row_exceptions::{RowExceptions, RowPlace};
/// Issue #1060 — what a `<w:shd>` paints.
mod shading;
#[cfg(test)]
mod shading_tests;
pub use cell_look::SharedCellLook;
pub use shading::{LineSet, Shade, ShadeLines, ShadingPattern};
/// Issue #356 — table styles and their conditional formatting.
mod table_style;
#[cfg(test)]
mod table_style_tests;
pub use table_style::{
    CellFormat, FoldedTableStyle, RegionSet, TableCellLayer, TableFormat, TableLook, TableRegion,
    TableStyle, TableStylePart, TableStyles, applied_table_style, fold_table_style,
    resolve_cell_borders, resolve_cell_layer, resolve_cell_shading, resolve_row_layers,
    resolve_table_format, resolve_table_layers,
};
/// Issue #1073 — how the tab stops of the styles and the paragraph add up.
pub mod tab_stops;
mod text_language;
mod typography;
pub use typography::{Ligatures, Typography};
mod text_remap;
pub use text_language::{LangSlot, is_language_tag};
mod tracked;
mod tracked_fields;
mod tracked_format;
#[cfg(test)]
mod tracked_format_tests;
#[cfg(test)]
mod tracked_paste_tests;
mod tracked_sort;
#[cfg(test)]
mod tracked_table_tests;
#[cfg(test)]
mod tracked_tests;
mod tracked_toc;
#[cfg(test)]
mod typing_beside_objects_tests;
mod typing_format;
#[cfg(test)]
mod typing_format_tests;
pub use typing_format::TypingFormat;
/// Issue #757 — Backspace over every cell of a table deletes the table.
#[cfg(test)]
mod whole_table_delete_tests;
use control_split::ControlCut;
pub use nesting::{
    MAX_TABLE_NESTING, MAX_TEXT_BOX_NESTING, NestingExcess, NestingKind, blocks_nesting_excess,
    fit_fragment_at, flatten_tables_beyond, for_each_paragraph_nested, max_cell_depth,
    path_cell_depth,
};
pub use para_change::ParaPropsChange;
pub use recorded::ReviewStamp;
pub use section_change::SectionChange;
use text_remap::join_at_seam;
pub use text_remap::{
    TextEdit, check_revision_ranges, hyperlinks_through_edit, revisions_through_edit,
};
pub use tracked::{TrackedDeletion, TrackedEditError};
/// Issues #686 / #687 — the restore-side repair of a paragraph's byte
/// offset tables (spans, inline objects, revisions, hyperlinks, fields)
/// and the tree's comment anchors.
mod offset_repair;
pub use offset_repair::{check_object_marks, check_text_offsets};
/// Issue #579 — the ONE base64 codec (clipboard `data:` URIs, the HTML
/// export, MS-OFFCRYPTO key material).
pub mod base64;
/// Issue #487 — the `ST_Border` line styles, classified once.
pub mod border_line;
pub use border_line::{BorderGap, BorderLine};
/// Issue #855 — character spacing, scale and position.
mod letter_look;
pub use letter_look::{EmphasisMark, LetterEffect, LetterLook, LinePattern, no_border};
mod char_advanced;
pub use char_advanced::{CharAdvanced, MAX_CHAR_OFFSET_PT, MAX_CHAR_SCALE_PCT, said_char_scale};
/// Issue #857 — which text is hidden, and the text a reader sees.
mod hidden_text;
pub use hidden_text::{Gaps, HiddenText, SeamSide, VisibleText, visible_pieces};
/// Issue #782 — the language of DATE / TIME names (tables + resolution).
pub mod date_language;
/* Issue #827 — the Hijri, Umm al-Qura and Saka calendars. */
mod date_calendar;
/// Issue #856 — shapes, groups, lines and SmartArt as they are painted.
pub mod drawing;
/* Issue #881 — which character a document writes in front of its decimals. */
pub mod decimal_sign;
pub use date_calendar::DateCalendar;
pub use date_language::{ArabicMonths, DateLanguage};
/// Issue #865 — a drop cap made, changed and taken away by command.
mod drop_cap;
#[cfg(test)]
mod drop_cap_tests;
/// Issue #898 — a formula put into a document, and one changed in it.
mod formula_doc;
#[cfg(test)]
mod formula_doc_tests;
pub use formula_doc::FORMULA_LEN;
pub mod horizontal_line;
pub mod html;
/// Issue #836 — what a table's style makes of the text in its cells, in HTML.
mod html_bookmark;
mod html_cell_text;
/// Issue #801 — a run's character style across the HTML clipboard.
mod html_char_style;
pub mod html_control;
/// Issue #1042 — the class rules of a page's style sheets.
mod html_css;
/// Issue #1002 — a field across the HTML clipboard.
pub mod html_field;
/// Issue #716 — a pasted table on its grid.
mod html_grid;
mod html_hidden;
/// The one writer of a paragraph's content.
mod html_inline;
/// Issues #970 / #993 — a list across the HTML clipboard.
mod html_list;
mod html_list_level;
pub use html_list::definition as list_mark;
mod html_letters;
mod html_list_read;
/// Issue #858 — a formula across the HTML clipboard.
pub mod html_math;
mod html_note;
pub mod html_object;
/// Issue #1173 — how the paragraphs of an exported page look.
mod html_page;
mod html_para;
mod html_para_look;
/// Issue #1089 — the place and the border of a copied picture.
mod html_picture;
/// The one reader of pasted HTML and `.html` files.
mod html_reader;
mod html_ruby;
#[cfg(test)]
mod html_ruby_tests;
mod html_run;
mod html_styles;
mod html_table;
mod html_tags;
/// Issue #1038 — breaks, tabs and spaces of text in HTML.
mod html_text;
/// Issue #858 — Office Math formulas: the bounded, flat tree an
/// [`InlineKind::Math`] object holds, and its one-line text form.
pub mod math;
/// Issue #898 — a line of text built up into a formula (UnicodeMath).
mod math_build;
pub mod math_class;
/// Issue #898 — changing a formula: what each key does in one.
pub mod math_edit;
pub mod math_letters;
mod math_linear;
mod math_look;
mod math_names;
/// Issue #898 — a formula opened for changing, and the places in one.
pub mod math_tree;
/// Issue #579 — picture blobs across the clipboard boundary (key minting,
/// the size bound, the content fingerprint, the `data:` URI gate).
pub mod media;
mod png_file;
pub use png_file::png_file;
/* The snapshot's MessagePack reader and writer, small in the engine file. */
#[cfg(test)]
mod media_sharing_tests;
mod msgpack;
mod note_convert;
pub use note_convert::ConvertedNotes;
mod note_marks;
#[cfg(test)]
mod note_marks_tests;
mod note_numbers;
#[cfg(test)]
mod note_numbers_tests;
mod note_options;
pub use note_options::{MAX_NOTE_START, NoteNumbering};
#[cfg(test)]
mod note_options_tests;
mod note_orphans;
#[cfg(test)]
mod note_orphans_tests;
mod note_separators;
pub use note_separators::SeparatorSettings;
pub mod numbering;
pub mod package;
mod page_breaks;
#[cfg(test)]
mod page_breaks_tests;
pub mod page_decor;
mod page_labels;
/// Issue #1050 — the page numbers of the headers and footers.
pub mod page_numbers;
pub use drop_cap::{DropCapSettings, DropCapSite, DropCapSize};
pub use page_decor::{
    BorderSides, DropCap, DropCapKind, LineNumberRestart, LineNumbering, LineNumberingPatch,
    PageBorderDisplay, PageBorderOffset, PageBorderScope, PageBorders, PageBordersPatch,
};
/// Issue #345 — `w:documentProtection` model + form-region predicates.
pub mod protection;
pub mod run_content;
pub mod snapshot;
pub mod snapshot_parts;
pub mod sort;
/// Issue #1317 — `STYLEREF`: the chapter a page is in.
pub mod style_ref;
/// Issue #766 — what the text shows where a symbol font draws it.
mod symbol_text;
#[cfg(test)]
mod symbol_text_tests;
/// Issue #398 — the encoding of a text file.
pub mod text_encoding;
#[cfg(test)]
mod text_encoding_tests;
/// Issues #1019 / #1026 — the colours behind text, and that of text without one.
pub mod text_ground;
/// Issue #467 — the input boundary's text normalisation (one table for
/// every door text enters the model by).
pub mod text_input;
pub mod theme;
/// Issue #938 — the theme colours a palette offers.
pub mod theme_palette;

/// Issue #148 — `TC` fields, the entries marked in the text.
mod tc_fields;
pub mod toc;
/// Issue #860 — the text watermark of the headers.
pub mod watermark;
/// Issue #1177 — a field over several paragraphs is whole, or it is text.
mod whole_fields;
/// Issue #932 - what a document that does not say looks like, and a new one.
pub mod word_defaults;
/// Epic #555 rows 20 / 22, issue #598 — the ONE word model (double-click,
/// drag by words, Ctrl+arrows, Ctrl+Backspace / Delete).
pub mod words;
pub use fields::{
    DateOf, FieldCodeRefusal, FieldEnv, FieldInstruction, FieldSite, FieldStory, FieldSwitch,
    FileTimes, PageContext, PageTexts, TocCaptions, TocMarked, TocSwitches, TypedField,
    render_date_time_picture,
};
pub use package::{MediaRef, PackageEntry, SourcePackage};
pub use page_labels::PageLabels;
pub use protection::{DocumentProtection, FormEdit, FormRegion, ProtectionEdit};
pub use theme::{
    ColorScheme, ColorSchemeMapping, DocumentTheme, FontBinding, FontClass, FontScheme,
    ResolvedFont, RunFontBindings, SchemeColor, ThemeColorRef, ThemeFontLang, ThemeFontRef,
    ThemeFonts,
};
pub use toc::{TocEntry, TocHeading, TocPlace};
pub use whole_fields::tocs_in_markup;

/// Top-level document block (Phase 5 PR 1). Tables sit alongside
/// paragraphs in the body; future block variants (Phase 7 floating
/// images, Phase 8 footnotes) extend this enum.
///
/// Sprint 12 (#11) — `Paragraph` grew past clippy's
/// `large_enum_variant` threshold once the shadow direct_overrides
/// field landed (Paragraph now carries a full ParaProperties + a
/// shadow ParaProperties + style_id + everything from prior phases).
/// Boxing `Paragraph` here would touch every `Block::Paragraph(p)`
/// match site across nine crates; the trade-off is not worth the
/// memory savings for the typical 50-page document the engine
/// targets (the persistent [`Vector`] shares structurally between
/// snapshots anyway). Allowing the lint here is the documented
/// pragmatic choice.
#[allow(clippy::large_enum_variant)]
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
}

impl Block {
    pub fn as_paragraph(&self) -> Option<&Paragraph> {
        match self {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        }
    }
    pub fn as_paragraph_mut(&mut self) -> Option<&mut Paragraph> {
        match self {
            Block::Paragraph(p) => Some(p),
            Block::Table(_) => None,
        }
    }
    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Block::Table(t) => Some(t),
            Block::Paragraph(_) => None,
        }
    }
    pub fn as_table_mut(&mut self) -> Option<&mut Table> {
        match self {
            Block::Table(t) => Some(t),
            Block::Paragraph(_) => None,
        }
    }

    /// Issue #120 — the block-level passthrough markup around this block.
    pub fn body_xml(&self) -> Option<&BodyPassthrough> {
        match self {
            Block::Paragraph(p) => p.body_xml.as_deref(),
            Block::Table(t) => t.body_xml.as_deref(),
        }
    }

    /// Issue #120 — mutable slot for the block-level passthrough markup.
    pub fn body_xml_mut(&mut self) -> &mut Option<Box<BodyPassthrough>> {
        match self {
            Block::Paragraph(p) => &mut p.body_xml,
            Block::Table(t) => &mut t.body_xml,
        }
    }
}

/// Normalize a wire-supplied byte `offset` into `text` (issue #115) —
/// the crate's single offset policy, see the module docs: cap at
/// `text.len()`, then floor to the nearest UTF-8 char boundary at or
/// before it. Idempotent; at most three steps back (a scalar is ≤ 4
/// bytes). `text.len()` itself is always a boundary.
pub fn snap_offset(text: &str, offset: u32) -> u32 {
    let mut o = (offset as usize).min(text.len());
    while o > 0 && !text.is_char_boundary(o) {
        o -= 1;
    }
    o as u32
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DocumentTree {
    /// Top-level block sequence. Previously a flat `Vector<Paragraph>`;
    /// Phase 5 PR 1 widened it to `Vector<Block>` so tables can appear at
    /// any document position. A persistent [`Vector`] so undo snapshots
    /// clone in O(1) and share every block an edit did not touch — table
    /// cells use plain `Vec<Block>` instead.
    /// Issue #422 — decoded through [`snapshot::de_bounded_vector`], so a
    /// hostile declared count cannot drive `im`'s uncapped preallocation.
    #[serde(deserialize_with = "crate::snapshot::de_bounded_vector")]
    pub blocks: Vector<Block>,
    /// Phase 3 (#40) — the body-level trailing `<w:sectPr>` governing the
    /// FINAL section. Interior section boundaries live on their closing
    /// paragraphs ([`Paragraph::section_end`]); the derived per-range view
    /// is [`Self::effective_sections`]. Default = a single implicit A4
    /// section over the whole document — a fresh document therefore always
    /// has a mutable trailing section (the pre-Phase-3 empty-`Vec` model
    /// made `set_section_*` silent no-ops on new documents).
    pub body_section: SectionProps,
    /// Phase 6b — parsed header parts keyed by the OOXML relationship id
    /// (`r:id` from `<w:headerReference>`). Issue #72 widened the value
    /// from `Vec<Paragraph>` to `Vec<Block>` so `<w:tbl>` inside a
    /// header part survives — the same body/cell block model, so the
    /// story adapter can run every body mutation against a part. The
    /// paginator looks each `Section`'s refs up here and renders the
    /// blocks in the top margin band. `section_end` markers are
    /// meaningless inside a part and are stripped at every write path.
    pub headers: Shared<Parts<String, Vec<Block>>>,
    /// Mirror of `headers` for `<w:footerReference>`. Carries the full
    /// block model: style spans, inline objects, hyperlinks, revisions,
    /// `Field` overlays and tables. The paginator's per-page field
    /// evaluator stamps PAGE/NUMPAGES on the laid-out copies these
    /// blocks produce.
    pub footers: Shared<Parts<String, Vec<Block>>>,
    /// Phase 7 — image blobs keyed by MEDIA KEY. Issue #188 — the archive
    /// reader keys them by the resolved target entry name
    /// (`word/media/image2.png`), registering the picture rels of every
    /// part it parses (body, headers, footers, notes) — never by the bare
    /// relationship id, which is scoped per part. Engine-inserted blobs
    /// (and pre-#188 snapshots) are keyed by their `rel_id`. Pictures
    /// look up through [`InlineKind::image_media_key`].
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub media: Shared<std::collections::HashMap<String, ImageBlob>>,
    /// Issue #80 — `word/footnotes.xml` note stories keyed by the OOXML
    /// `w:id` (an `i32`: Word's separator sentinels are `-1` / `0`). Every
    /// entry the part carries lands here — the special separator /
    /// continuation notes included — so a regenerated part re-emits them
    /// and the passthrough writer keeps clean notes byte-identical. Note
    /// bodies are the body's own [`Block`] model, so the story adapter
    /// runs every body mutation against a note unchanged.
    ///
    /// Snapshot discipline (issue #85): this REPLACES the Phase-8a
    /// `footnotes: HashMap<u32, Vec<String>>` field. The old key is simply
    /// unread by this build (serde ignores unknown map keys), and a fresh
    /// default here is the correct reading of an older snapshot — the old
    /// plain-text table was a render cache, never authoritative content.
    pub footnote_stories: Shared<Parts<i32, NoteStory>>,
    /// Issue #80 — `word/endnotes.xml` twin of [`Self::footnote_stories`].
    pub endnote_stories: Shared<Parts<i32, NoteStory>>,
    /// Issue #80 — document-level `<w:settings><w:footnotePr>`: numbering
    /// format / start / restart rule + position. Section-level
    /// `<w:sectPr><w:footnotePr>` overrides ride [`SectionProps`].
    pub footnote_props: NoteProps,
    /// Issue #80 — document-level `<w:settings><w:endnotePr>`.
    pub endnote_props: NoteProps,
    /// Issue #80 — which note PARTS the writer must regenerate. Rides the
    /// tree (like `hf_dirty`) so undo reverts it with the content; the
    /// per-note [`NoteStory::dirty`] flag decides passthrough per entry.
    pub notes_dirty: NotesDirty,
    /// Phase 8a — parsed `word/comments.xml` entries keyed by `w:id`.
    /// Plain text + author / date metadata for the sidebar UI.
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub comment_defs: Shared<std::collections::HashMap<u32, CommentDef>>,
    /// Phase 8a — comment range overlays. Each entry is the byte-range
    /// span of one `<w:commentRangeStart>` / `<w:commentRangeEnd>` pair
    /// expressed in `LogicalPos` so a comment can span across paragraph
    /// (and table-cell) boundaries.
    pub comment_ranges: Shared<Vec<CommentRange>>,
    /// Issue #282 — tombstones: the `w:id` of every comment
    /// [`Self::delete_comment`] removed (whole threads), sorted. A
    /// document read from `.docx` keeps untouched paragraphs as their
    /// source bytes, which still carry a deleted comment's anchors (and
    /// `word/comments.xml` still carries its body); the writer strips
    /// exactly these ids from every replayed byte and part, so a dangling
    /// anchor the SOURCE already had (no tombstone) still round-trips
    /// byte-identical. New ids are minted above every tombstone
    /// ([`Self::next_comment_id`]) so a stale source anchor can never be
    /// mistaken for a new comment's. Rides the tree, so undo restores
    /// the comment and drops its tombstone together. Skipped when empty:
    /// a pre-#282 snapshot encodes unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_comments: Vec<u32>,
    /// Issue #383 — the ids of decided changes that have a like which is still
    /// to be decided (the same word put in twice within a second):
    /// [`Self::revision_entries`] gives them to nobody else, so the like keeps
    /// its own. Rides the tree: undo brings a change back with its id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decided_revision_ids: Vec<u32>,
    /// Phase 2 audit — typed `word/settings.xml` flags. Currently only
    /// `even_and_odd_headers`; grows as more settings get modelled.
    pub settings: DocumentSettings,
    /// Sprint 12 (#11) — parsed `word/styles.xml` entries keyed by
    /// `w:styleId`. Sprint 12 ships paragraph styles only; character
    /// styles (`<w:rStyle>`) are deliberately out of scope. The
    /// reader populates this from `<w:style w:type="paragraph">`
    /// entries; the cascade walker
    /// (`DocumentTree::resolve_style_cascade`) folds a `style_id`
    /// chain through `based_on` into a flat `ParaProperties`.
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub styles: Shared<std::collections::HashMap<String, ParagraphStyle>>,
    /// Issue #356 — the `<w:style w:type="table">` entries keyed by
    /// `w:styleId`, mirrored by the reader for the table-style resolver
    /// ([`resolve_table_format`]: conditional formatting, the paragraph /
    /// run layer of [`StyleCascade::in_table_cell`]). Read-only: never
    /// written (`styles.xml` rides the source package verbatim). Skipped
    /// when empty, so a pre-#356 snapshot encodes unchanged.
    #[serde(
        serialize_with = "crate::snapshot::ser_sorted_map",
        skip_serializing_if = "std::collections::HashMap::is_empty"
    )]
    pub table_styles: Shared<std::collections::HashMap<String, TableStyle>>,
    /// Sprint 12 (#11) — document-wide `<w:docDefaults>`. Sits at
    /// the bottom of every paragraph's resolved cascade. The
    /// resolver merges `defaults → style chain → direct_overrides`
    /// in document order.
    pub style_defaults: ParaProperties,
    /// Issue #29 — `<w:docDefaults><w:rPrDefault>` run properties. The
    /// base of the run cascade: `style_run_defaults → pStyle-chain
    /// <w:rPr> → direct span formatting`, folded at span-materialize
    /// time (engine-wasm `build_style_spans`), never baked into spans.
    pub style_run_defaults: SpanStyle,
    /// Issue #21 — flips when `modify_style` mutates the style table so
    /// the `.docx` writer regenerates `word/styles.xml` (mirror of
    /// `NumberingDefinitions.dirty`). Never set by reads.
    pub styles_dirty: bool,
    /// Sprint 13 (#12) — the list definitions (`word/numbering.xml`). Drives
    /// marker resolution and every list command. Its `dirty` flips only when
    /// a command adds or changes a definition; the writer then splices the
    /// difference into the source part (issue #765), otherwise the part
    /// passes through. Shared (issue #803: each numbered list made in the
    /// editor holds nine levels of its own), so that an edit that touches no
    /// list does not copy them; change it through [`Self::numbering_mut`].
    #[serde(with = "numbering::shared")]
    pub numbering: Arc<numbering::NumberingDefinitions>,
    /// Phase 3 (#39) — header/footer parts whose content the engine
    /// mutated (or created) since load; the writer regenerates exactly
    /// these and passthroughs the rest byte-identical.
    pub hf_dirty: HfDirty,
    /// The part each header or footer the editor made as a copy was copied
    /// from ("Link to Previous" off, [`Self::with_copied_part`]), both by
    /// relationship id. The copy's markup still names relationships of that
    /// part (a link, a picture, a chart), so the writer gives the new part a
    /// copy of its rows.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub hf_copied_from: std::collections::BTreeMap<String, String>,
    /// Issues #74/#43 — flips when the engine mutates `settings`
    /// (currently only `even_and_odd_headers`). Never set by reads.
    /// Issue #354 — informational only: the writer no longer gates on it,
    /// it compares every toggle it owns against the SOURCE `settings.xml`
    /// (`writer_settings_patch.rs`), so an unchanged flag keeps the part
    /// byte-identical and a changed one is written whatever changed it.
    pub settings_dirty: bool,
    /// Issue #100 — every attribute of the source part root
    /// (`<w:document>`), `(name, escaped value)` in document order: the
    /// `xmlns:*` bindings (`w14`, `w15`, `mc`, … — Word declares ~30) plus
    /// `mc:Ignorable`. The `.docx` reader fills it; it is empty for an
    /// engine-authored document. Every `.docx` writer synthesizes its own
    /// part roots (`word/document.xml`, regenerated header/footer parts)
    /// and re-declares these on them, so passthrough paragraphs carrying
    /// `w14:paraId` and root-bound grab-bag fragments stay
    /// namespace-well-formed — including on the live editor's save path,
    /// which has only this tree, not the source `DocxArchive`.
    pub document_root_attrs: Shared<Vec<(String, String)>>,
    /// Issue #100 — root attributes of the OTHER parts the writer may
    /// regenerate from the tree alone, keyed by archive entry name
    /// (`word/footnotes.xml`, `word/endnotes.xml`) or, for a header or a
    /// footer whose root says something else than the document's (issue #136),
    /// by its relationship id. A note part's root can
    /// bind prefixes the document root does not (`w14` for a note
    /// paragraph's `w14:paraId`); the UI save path has no archive to read
    /// them from, so the reader records them here. Empty for an
    /// engine-authored document.
    pub part_root_attrs: Shared<std::collections::BTreeMap<String, Vec<(String, String)>>>,
    /// Issue #112 — the source `word/document.xml`'s prolog, root start
    /// tag, `<w:body>` tag and tail, verbatim (see [`DocumentEnvelope`]).
    /// Every writer path re-emits them so a zero-edit resave is
    /// byte-identical; empty (synthesized header) for an engine-authored
    /// document. Rides the tree — like [`Self::document_root_attrs`] —
    /// because the live editor saves without the source archive.
    pub document_envelope: Shared<DocumentEnvelope>,
    /// Issue #134 — every entry of the source `.docx` package except
    /// `word/document.xml`, verbatim (see [`package`]). `Some` for a
    /// document opened from `.docx`: the live editor's save path hands it
    /// to `format_docx::write_docx`, so headers/footers, styles,
    /// numbering, settings, theme, comments and custom XML survive a UI
    /// save byte-identical. `None` for an engine-authored document (saved
    /// through the minimal-package writer). Shared by every undo state via
    /// the `Arc`; never mutated after open.
    #[serde(with = "package::arc_option", skip_serializing_if = "Option::is_none")]
    pub source_package: Option<std::sync::Arc<SourcePackage>>,
    /// Issue #355 — the parsed `word/theme/theme1.xml` (+ the
    /// `<w:themeFontLang>` / `<w:clrSchemeMapping>` settings that select
    /// into it). Read-only: the part itself rides [`Self::source_package`]
    /// verbatim; layout resolves `<w:rFonts>` theme attributes and
    /// `<w:color w:themeColor>` against this model. `None` for an
    /// engine-authored document or a package without a theme part.
    /// Shared by every undo state via the `Arc`; skipped when `None`, so a
    /// theme-less snapshot encodes byte-identically to a pre-#355 one.
    #[serde(with = "theme::arc_option", skip_serializing_if = "Option::is_none")]
    pub theme: Option<std::sync::Arc<DocumentTheme>>,
    /// Issue #859 — the document's charts by part name, parsed once from
    /// the source package (see [`chart`]). Derived: never serialized, a
    /// restored snapshot rebuilds it from the package it re-attaches.
    #[serde(skip)]
    pub charts: Option<std::sync::Arc<chart::ChartTable>>,
    /// Issue #910 — the screen shows hidden text: a word of the view, not of
    /// the document. No file, snapshot, comparison or undo step has it
    /// ([`UndoStack::show_hidden_text`] tells every step), and only who draws
    /// the screen or edits on it asks ([`Self::hidden_on_screen`]): what
    /// leaves the program goes by [`Self::hidden_text`], which does not know.
    #[serde(skip)]
    pub hidden_shown: bool,
    /// Issue #487 — the run formatting of the document's `LineNumber`
    /// CHARACTER style (`<w:style w:type="character">` named
    /// `line number`, id `LineNumber` in Word's own files), its `basedOn`
    /// chain folded root-first, WITHOUT the docDefaults (they stay
    /// [`Self::style_run_defaults`]; the line-number painter folds
    /// `style_run_defaults → this`). Character styles are not mirrored
    /// into [`Self::styles`]; this is the one the page decoration needs.
    /// Read-only: `styles.xml` itself rides the source package verbatim.
    /// `None` when the document defines no such style (the numbers then
    /// take the document defaults); skipped when `None`, so a pre-#487
    /// snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number_style: Option<SpanStyle>,
    /// Issue #558 — the run formatting of the document's DEFAULT
    /// CHARACTER style (`<w:style w:type="character" w:default="1">`,
    /// Word's `DefaultParagraphFont`), its `basedOn` chain folded
    /// root-first, WITHOUT the docDefaults: the character style of every
    /// run that names none (ECMA-376 §17.7.4.17). Folded at
    /// span-materialize time between the paragraph style chain's
    /// `<w:rPr>` and the run's own formatting
    /// ([`StyleCascade::text_style`]), never into a span, so the writer
    /// never spells it as direct formatting. A run naming a character
    /// style (`SpanStyle::char_style`) takes that style's chain instead.
    /// Read-only (`styles.xml` rides the source package verbatim);
    /// `None` when the document defines no default character style or it
    /// formats nothing (Word's own is empty) — skipped when `None`, so a
    /// pre-#558 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_char_style: Option<SpanStyle>,
    /// Issue #801 — the document's CHARACTER styles by `w:styleId`
    /// ([`char_styles`]): what a run's `<w:rStyle>`
    /// ([`SpanStyle::char_style`]) resolves against, what a style menu
    /// lists ([`Self::character_gallery`]) and what the writer adds to /
    /// patches in `styles.xml` when one was applied or edited
    /// (`styles_dirty`). A run holds its direct formatting only, so an
    /// edited definition restyles it. Skipped when empty: a document
    /// without character styles encodes as before the field existed, and an
    /// older snapshot (its runs still hold their style's properties) reads
    /// with an empty table and keeps its look.
    #[serde(
        serialize_with = "crate::snapshot::ser_sorted_map",
        skip_serializing_if = "std::collections::HashMap::is_empty"
    )]
    pub char_styles: Shared<char_styles::CharacterStyles>,
}

/// Sprint 12 (#11) — one `<w:style w:type="paragraph">` entry,
/// modelled in the engine so the live editor can apply / re-resolve
/// styles without the format-docx crate's `StyleTable`. The character
/// styles are [`char_styles`] (issue #801), the table styles
/// [`table_style`] (issue #356).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct ParagraphStyle {
    /// `w:styleId` — what `<w:pStyle w:val>` / `<w:basedOn>` /
    /// `<w:next>` reference (`Heading1`).
    pub id: String,
    /// Human-readable name from `<w:name w:val>` (`heading 1`, a localized
    /// or custom name) — issue #297: read separately from the id and
    /// written back as read, so a regenerated `styles.xml` never renames a
    /// style. Empty when the source style has no `<w:name>` (the writer
    /// then omits the element; a display label falls back to `id`).
    pub name: String,
    /// `<w:basedOn w:val>` — parent style id. The cascade walker
    /// folds the chain root-first.
    pub based_on: Option<String>,
    /// `<w:pPr>` overrides this style contributes (folded onto the
    /// root-most ancestor's already-folded baseline).
    pub para: ParaProperties,
    /// `<w:rPr>` overrides this style contributes — applied to spans
    /// during cascade resolution since issue #29 (closed).
    pub run: SpanStyle,
    /// Issue #277 — `<w:next w:val>`: the style Word gives the NEW
    /// paragraph when Enter is pressed at the very end of a paragraph
    /// in this style (Heading 1 → Normal). `None` ⇒ the same style.
    /// Skipped when `None`, so a pre-#277 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Issue #556 — `w:default="1"`: this is the document's DEFAULT
    /// paragraph style (`Normal`, `a`, `Standard`, …), the one every
    /// paragraph that names no style — or one the document does not
    /// define — is formatted with ([`StyleCascade::applied_style`]). The
    /// reader flags at most one (the part's last claimant, ECMA-376
    /// §17.7.4.17); should several carry it (a hand-made snapshot), the
    /// smallest id wins, so the answer never depends on map order. Not
    /// editable by `ModifyStyle`. Skipped when `false`, so a pre-#556
    /// snapshot encodes unchanged.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
    /// Issue #658 — `<w:uiPriority>` / `<w:qFormat>` / `<w:semiHidden>` /
    /// `<w:unhideWhenUsed>` / `<w:hidden>`: whether and where a style
    /// menu lists this style ([`DocumentTree::style_gallery`]). Skipped when
    /// unset, so a pre-#658 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "StyleGallery::is_unset")]
    pub gallery: StyleGallery,
    /// Issue #801 — `<w:link w:val>`: the character style that is this
    /// style's character half (`Heading1` → `Heading1Char`), through which it
    /// acts on part of a paragraph ([`DocumentTree::with_character_half`]).
    /// Skipped when `None`, so an older snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Issue #1301 — the element of a style a paste brought: a save writes it
    /// with what was changed since. `None` for a style of the file, whose
    /// element is in the file's part, and for one made here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_xml: Option<String>,
}

/// Phase 8a — author, date and text of one entry of `word/comments.xml`.
/// The text is plain, one string per `<w:p>` (`comment_text`); the
/// formatting a file's comment has stays in the part it came with.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct CommentDef {
    pub author: String,
    pub date: String,
    pub paragraphs: Vec<String>,
    /// The comment is resolved: `w15:done` of its row in
    /// `word/commentsExtended.xml`.
    pub resolved: bool,
    /// Issue #27 — threaded replies. `Some(id)` marks this comment as
    /// a reply to the comment with that `w:id`; `None` marks a
    /// top-level comment (`w15:paraIdParent` of its row).
    pub parent_id: Option<u32>,
    /// Issue #1180 — the text was changed here, so a save writes it into
    /// the comment the file has. Unset, the file's comment stays as it is,
    /// byte for byte.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    /// Issue #1431 — the opened file has a text with this comment
    /// ([`DocumentTree::note_placed_comments`]). A save leaves such a comment
    /// out once no text has it any more; without this, never for that.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub placed: bool,
}

/// Phase 8a — one `<w:commentRangeStart>` / `<w:commentRangeEnd>` overlay
/// on a logical position range. `id` matches a key in
/// [`DocumentTree::comment_defs`].
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CommentRange {
    pub id: u32,
    pub start: LogicalPos,
    pub end: LogicalPos,
}

/// Page geometry for a [`Section`]. Dimensions are layout pixels at 1 pt/unit
/// (matching `layout::A4Page`). The reader converts twips → pt (× 1/20) and
/// the renderer / paginator consume these values directly.
///
/// **OOXML reference values.** A page size landed verbatim from a Word
/// `<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>` is ISO 216 A4
/// (210 × 297 mm). The canonical twips → pt math:
///
/// - `11906 twips / 20 = 595.3 pt`  ← page width
/// - `16838 twips / 20 = 841.9 pt`  ← page height
/// - `1440 twips / 20 = 72.0 pt`    ← Word default 1-inch margins
///
/// Aspect ratio 841.9 / 595.3 = 1.4143, matching ISO 216's `1 : √2`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct PageGeometry {
    pub width: f32,
    pub height: f32,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    /// Distance from the top edge of the page to the top edge of the header
    /// content area. Optional in OOXML; defaults to half the top margin.
    pub header_offset: f32,
    /// Distance from the bottom edge of the page to the bottom edge of the
    /// footer content area.
    pub footer_offset: f32,
    /// Issue #610 — `<w:pgMar w:gutter>`: the room kept for the binding, on
    /// top of the margin it widens. The margins above are what the document
    /// says; the text area is [`Self::with_gutter_on`]'s (THE place the
    /// gutter becomes margin, [`Section::page_geometry`]).
    #[serde(skip_serializing_if = "is_zero_pt")]
    pub gutter: f32,
    /// Issue #610 — `<w:rtlGutter/>`: the document is bound on the RIGHT of
    /// its (odd) pages, so the gutter widens the right margin.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rtl_gutter: bool,
}

/// Skips an unset [`PageGeometry::gutter`] on the wire, so a snapshot of a
/// document without one encodes as before.
fn is_zero_pt(v: &f32) -> bool {
    v.to_bits() == 0.0_f32.to_bits()
}

/// Issue #872 — the page edges whose margin is EXACT: `<w:pgMar w:top>` /
/// `w:bottom` below zero, what Word's Page Setup writes for "Exactly". The
/// margin is the magnitude, and the body keeps that distance from the edge
/// of the page whatever the header or the footer needs: a taller band prints
/// over the text instead of moving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExactMargins {
    pub top: bool,
    pub bottom: bool,
}

/// Issue #610 — the margin a section's binding gutter widens, on an ODD
/// page. Under `<w:mirrorMargins/>` an even page swaps its left and right
/// margins (`layout::Margins::for_page`) and the gutter with them: a left
/// gutter is on the inside of every page, a right one on the outside, as
/// measured in Word's own page rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GutterSide {
    Left,
    /// `<w:rtlGutter/>`.
    Right,
    /// `settings.xml` `<w:gutterAtTop/>`.
    Top,
}

impl PageGeometry {
    /// ISO 216 A4 with 1-inch (72 pt) margins.
    ///
    /// Dimensions land exactly on the OOXML canonical twips:
    /// `<w:pgSz w:w="11906" w:h="16838"/>` and
    /// `<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"
    /// w:header="720" w:footer="720"/>` — what `Word.exe` itself stamps
    /// on a freshly-created `Document1.docx`. Header / footer offsets
    /// default to 0.5 inch (720 twips / 36 pt), Word's stock value.
    pub const fn a4() -> Self {
        Self::from_twips(11906, 16838, 1440, 1440, 1440, 1440, 720, 720)
    }

    /// US Letter (8.5 × 11 in) with the same 1-inch margins / 0.5-inch
    /// header-footer offsets `a4()` uses — `Word.exe` stamps identical
    /// margins regardless of `pgSz`. Issue #109 — the second preset a host
    /// can select via [`DefaultPageSize::Letter`] for the `<w:sectPr>`
    /// fallback.
    ///
    /// - `12240 twips / 20 = 612.0 pt` ← page width
    /// - `15840 twips / 20 = 792.0 pt` ← page height
    pub const fn letter() -> Self {
        Self::from_twips(12240, 15840, 1440, 1440, 1440, 1440, 720, 720)
    }

    /// Build a `PageGeometry` from OOXML twips directly. 1 twip = 1/20 pt.
    /// Used by the `<w:pgSz>` / `<w:pgMar>` parser to preserve exact
    /// integer round-trip; in-code default constructors call this with
    /// canonical Word values so the model never drifts off-spec by
    /// floating-point rounding.
    #[allow(clippy::too_many_arguments)]
    pub const fn from_twips(
        w_twips: i32,
        h_twips: i32,
        top_twips: i32,
        right_twips: i32,
        bottom_twips: i32,
        left_twips: i32,
        header_twips: i32,
        footer_twips: i32,
    ) -> Self {
        Self {
            width: (w_twips as f32) / 20.0,
            height: (h_twips as f32) / 20.0,
            margin_top: (top_twips as f32) / 20.0,
            margin_right: (right_twips as f32) / 20.0,
            margin_bottom: (bottom_twips as f32) / 20.0,
            margin_left: (left_twips as f32) / 20.0,
            header_offset: (header_twips as f32) / 20.0,
            footer_offset: (footer_twips as f32) / 20.0,
            gutter: 0.0,
            rtl_gutter: false,
        }
    }

    /// Issue #872 — the exact margins among these.
    pub fn exact_margins(&self) -> ExactMargins {
        ExactMargins {
            top: self.margin_top < 0.0,
            bottom: self.margin_bottom < 0.0,
        }
    }

    /// Issue #872 — this geometry with an exact margin as the distance it
    /// is ([`Self::exact_margins`] says which are): what page setup shows
    /// and the page lays out with. The sign stays in the document.
    pub fn with_margin_distances(mut self) -> Self {
        self.margin_top = self.margin_top.abs();
        self.margin_bottom = self.margin_bottom.abs();
        self
    }

    /// Width between the left and right margins. Of a section's text area
    /// only once its gutter is part of them: [`Section::page_geometry`].
    pub fn content_width(&self) -> f32 {
        self.width - self.margin_left - self.margin_right
    }

    /// Height between the top and bottom margins (see
    /// [`Self::content_width`]).
    pub fn content_height(&self) -> f32 {
        self.height - self.margin_top - self.margin_bottom
    }

    /// Issue #610 — this geometry with the binding gutter spent: added to
    /// the margin on `side`, [`Self::gutter`] 0. Word adds the gutter to
    /// the margin and never lets it swallow the page: it takes at most what
    /// leaves the least text area a page may have
    /// ([`MIN_TEXT_AREA_PT`]). A geometry without a gutter comes back bit
    /// for bit.
    pub fn with_gutter_on(mut self, side: GutterSide) -> Self {
        let gutter = self.gutter;
        self.gutter = 0.0;
        self.rtl_gutter = false;
        if !(gutter.is_finite() && gutter > 0.0) {
            return self;
        }
        let (room, margin) = match side {
            GutterSide::Left => (self.content_width(), &mut self.margin_left),
            GutterSide::Right => (self.content_width(), &mut self.margin_right),
            GutterSide::Top => (self.content_height(), &mut self.margin_top),
        };
        *margin += gutter.min((room - MIN_TEXT_AREA_PT).max(0.0));
        self
    }
}

impl Default for PageGeometry {
    fn default() -> Self {
        Self::a4()
    }
}

/// Issue #109 — the fallback page-size preset a `.docx` reader falls back
/// to when a `<w:sectPr>` omits `<w:pgSz>` (ECMA-376 requires it, but the
/// Apache POI / docx4j "wild document" corpus ships files that skip it).
/// This used to be a hard-coded `PageGeometry::a4()` inside
/// `format-docx`'s `SectPrAccum::into_geometry`; it now rides
/// [`DocumentSettings::default_page_size`] so an embedding host can
/// request `Letter` (via `format_docx::read_docx_with_settings`) instead
/// of patching the parser. `#[default]` stays `A4` — every pinned
/// `layout::geometry_fingerprint` fixture assumes it, and `read_docx`
/// (the A4 convenience wrapper) is unchanged.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefaultPageSize {
    #[default]
    A4,
    Letter,
}

impl DefaultPageSize {
    pub const fn geometry(self) -> PageGeometry {
        match self {
            DefaultPageSize::A4 => PageGeometry::a4(),
            DefaultPageSize::Letter => PageGeometry::letter(),
        }
    }
}

/// `<w:headerReference>` / `<w:footerReference>` discriminator — the
/// `w:type` attribute. `Default` is what every page uses unless a more
/// specific variant is requested and selected by the paginator.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HeaderFooterRole {
    #[default]
    Default,
    /// `w:type="first"` — only used when `Section.title_pg` is `true`.
    First,
    /// `w:type="even"` — only used when
    /// `DocumentSettings.even_and_odd_headers` is `true` and the page
    /// number is even.
    Even,
}

/// Per-role header / footer references. The reader fills the slots based
/// on each `<w:headerReference w:type="…" r:id="…"/>` in a section; a
/// `None` slot means "inherit from the previous section" (§17.10.3) —
/// resolved by [`resolve_hf_inheritance`], NOT by a same-section
/// default-fallback.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct HeaderFooterRefs {
    pub default: Option<String>,
    pub first: Option<String>,
    pub even: Option<String>,
}

impl HeaderFooterRefs {
    pub fn is_empty(&self) -> bool {
        self.default.is_none() && self.first.is_none() && self.even.is_none()
    }

    /// Set the slot for `role`; replaces any existing value.
    pub fn set(&mut self, role: HeaderFooterRole, rid: String) {
        match role {
            HeaderFooterRole::Default => self.default = Some(rid),
            HeaderFooterRole::First => self.first = Some(rid),
            HeaderFooterRole::Even => self.even = Some(rid),
        }
    }

    /// The slot for `role`, exactly. Issue #70 REMOVED the old
    /// role→Default same-section fallback: per §17.10.3 each role
    /// inherits independently ACROSS sections ([`resolve_hf_inheritance`])
    /// and an exhausted chain means a BLANK band — Word observably shows
    /// an empty first-page header when titlePg is on with no first ref,
    /// not the Default content bleeding through.
    pub fn resolve(&self, role: HeaderFooterRole) -> Option<&str> {
        match role {
            HeaderFooterRole::Default => self.default.as_deref(),
            HeaderFooterRole::First => self.first.as_deref(),
            HeaderFooterRole::Even => self.even.as_deref(),
        }
    }

    /// Backfill every `None` slot from `from` — the §17.10.3 forward
    /// fold's single step.
    fn inherit_missing_from(&mut self, from: &HeaderFooterRefs) {
        if self.default.is_none() {
            self.default = from.default.clone();
        }
        if self.first.is_none() {
            self.first = from.first.clone();
        }
        if self.even.is_none() {
            self.even = from.even.clone();
        }
    }
}

/// Issue #70 — §17.10.3 Link-to-Previous inheritance, derived at
/// consumption time (storage stays absence-based so the writer
/// round-trips Word's linked sections faithfully). Returns one
/// fully-resolved `(header_refs, footer_refs)` pair per section: a
/// section's own slot wins; a `None` slot carries the nearest earlier
/// section's resolved slot; still-`None` after section 0 = blank band.
///
/// Deliberately NOT stored on [`Section`]/[`SectionProps`]:
/// `insert_section_break_at` copies `SectionProps::from(&Section)` into
/// storage, and resolved refs riding that copy would silently
/// denormalize the linked state.
pub fn resolve_hf_inheritance(sections: &[Section]) -> Vec<(HeaderFooterRefs, HeaderFooterRefs)> {
    let mut out = Vec::with_capacity(sections.len());
    let mut carried_h = HeaderFooterRefs::default();
    let mut carried_f = HeaderFooterRefs::default();
    for section in sections {
        let mut h = section.header_refs.clone();
        let mut f = section.footer_refs.clone();
        h.inherit_missing_from(&carried_h);
        f.inherit_missing_from(&carried_f);
        carried_h = h.clone();
        carried_f = f.clone();
        out.push((h, f));
    }
    out
}

/// One OOXML `<w:sectPr>` worth of state. A section spans a contiguous
/// half-open block range `[start, end)`; the page geometry is applied to
/// every page the paginator emits while flowing those blocks. The
/// reference structs carry the relationship ids the reader captured —
/// the header / footer XML parts live in the archive's `other_entries`
/// for the passthrough writer.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Section {
    pub geometry: PageGeometry,
    /// First top-level block (inclusive) covered by this section.
    pub start_block: u32,
    /// One past the last top-level block (exclusive).
    pub end_block: u32,
    /// `<w:headerReference>` table, keyed by `w:type`.
    pub header_refs: HeaderFooterRefs,
    /// `<w:footerReference>` table, keyed by `w:type`.
    pub footer_refs: HeaderFooterRefs,
    /// `<w:titlePg/>` — when `true`, the first page of this section uses
    /// the `First` header / footer slot instead of `Default`.
    pub title_pg: bool,
    /// Audit gap A.H2 — `<w:cols>` descriptor. `Default` is the implicit
    /// single-column body; multi-column sections snake-flow inside the
    /// section's page geometry.
    pub columns: ColumnSpec,
    /// Issue #460 — `<w:sectPr><w:bidi/>`: a right-to-left section (its
    /// columns run right to left, §17.6.1).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bidi: bool,
    /// Audit gap A.M11 — `<w:pgNumType>` descriptor. Controls section-
    /// relative `PAGE` field rendering (start value + number format).
    /// `Default` keeps the doc-wide absolute page count.
    pub page_num: PageNumType,
    /// Audit gap A.M12 — `<w:sectPr><w:type w:val>`. Default `NextPage`
    /// forces a page break at section start; `Continuous` flows the
    /// new section directly below the previous one on the SAME page.
    /// `EvenPage` / `OddPage` round-trip but degrade to `NextPage`
    /// (parity routing is paginator work deferred to a later sprint).
    pub section_type: SectionType,
    /// Issue #80 — `<w:sectPr><w:footnotePr>` overrides for this section
    /// (unset fields inherit the document-level `settings.xml` props).
    pub footnote_props: NoteProps,
    /// Issue #80 — `<w:sectPr><w:endnotePr>` overrides.
    pub endnote_props: NoteProps,
    /// Issue #328 — `<w:pgBorders>`; `None` = no page border.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_borders: Option<PageBorders>,
    /// Issue #328 — `<w:lnNumType>`; `None` = no line numbering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_numbering: Option<LineNumbering>,
    /// Issue #1080 — `<w:vAlign>`.
    #[serde(skip_serializing_if = "PageVAlign::is_top")]
    pub v_align: PageVAlign,
    /// Issue #929 — see [`SectionProps::note_columns`].
    #[serde(skip_serializing_if = "columns::is_none")]
    pub note_columns: u8,
    /// Issue #967 — see [`SectionProps::change`].
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<SectionChange>>,
    /// Issue #112 — the raw `<w:sectPr>…</w:sectPr>` bytes this section
    /// was read from (see [`SectionProps::source_xml`]).
    #[serde(default, with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
    /// Issue #610 — derived like the block range, from the DOCUMENT's
    /// settings ([`DocumentSettings::gutter_on_top`]): this section's
    /// gutter widens its top margin. Never stored on [`SectionProps`].
    #[serde(skip)]
    pub gutter_at_top: bool,
}

/// Audit gap A.M11 — `<w:pgNumType>` descriptor.
///
/// `start: Some(n)` restarts the section's page numbering at `n`; the
/// paginator's PAGE-field evaluator uses `(current_doc_page -
/// section_first_page + n)` instead of the absolute count. `None`
/// keeps doc-wide numbering. `format` is how the number is written
/// ([`PageNumFormat`]; a `w:fmt` that is no format reads as decimal).
/// `chapter` puts the number of the page's chapter in front of it (issue
/// #1194, `w:chapStyle` / `w:chapSep`); which one that is only the layout
/// knows ([`PageTexts::chapter`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct PageNumType {
    pub start: Option<u32>,
    pub format: PageNumFormat,
    pub chapter: Option<InChapter>,
}

impl PageNumType {
    /// The number page `doc_page` (1-based in the document) of a section
    /// that opens on `section_start` displays — the ONE rule the page's
    /// stamp (`PageBox::page_number`: band and margin parity) and its PAGE
    /// fields share. Issue #732 — `w:start` is any `u32` the source spells,
    /// so the count saturates: past `u32::MAX` every page shows that.
    pub fn number(self, doc_page: u32, section_start: u32) -> u32 {
        match self.start {
            Some(n) => n.saturating_add(doc_page.saturating_sub(section_start)),
            None => doc_page,
        }
    }
}

/// Audit gap A.M12 — `<w:sectPr><w:type>` discriminator.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SectionType {
    /// Section starts on a fresh page (the default when `<w:type>` is
    /// absent).
    #[default]
    NextPage,
    /// New section flows in-line on the same page — the paginator does
    /// NOT flush before swapping geometry. Used for layouts like
    /// "1-column title, then 2-column body on the same page".
    Continuous,
    /// Round-trips through reader / writer but degrades to `NextPage`
    /// in the paginator until parity-aware page routing lands.
    EvenPage,
    OddPage,
}

impl SectionType {
    /// The value of `<w:type>` for it.
    pub fn token(self) -> &'static str {
        match self {
            SectionType::NextPage => "nextPage",
            SectionType::Continuous => "continuous",
            SectionType::EvenPage => "evenPage",
            SectionType::OddPage => "oddPage",
        }
    }

    /// The kind with this [`Self::token`]; the default for any other word.
    pub(crate) fn named(token: &str) -> Self {
        let all = [Self::Continuous, Self::EvenPage, Self::OddPage];
        all.into_iter()
            .find(|kind| kind.token() == token)
            .unwrap_or_default()
    }
}

impl Section {
    /// Issue #610 — the margin this section's gutter widens (on an odd
    /// page, see [`GutterSide`]).
    pub fn gutter_side(&self) -> GutterSide {
        if self.gutter_at_top {
            GutterSide::Top
        } else if self.geometry.rtl_gutter {
            GutterSide::Right
        } else {
            GutterSide::Left
        }
    }

    /// Issue #610 — the geometry this section's pages lay out with, on an
    /// odd page: its own with the binding gutter folded into the margin it
    /// widens. THE section geometry of every layout consumer (text width,
    /// columns, header / footer and note bands, page margins); the raw
    /// [`Self::geometry`] is what the document says and what page setup
    /// shows. An even page of a mirrored document swaps the left and right
    /// margins of this (`layout::Margins::for_page`), so the gutter follows
    /// the binding edge without a second rule. An exact top / bottom margin
    /// is its distance here; [`Self::exact_margins`] is the other half of it.
    pub fn page_geometry(&self) -> PageGeometry {
        self.geometry
            .with_margin_distances()
            .with_gutter_on(self.gutter_side())
    }

    /// Issue #872 — the edges at which the body does not make room for a
    /// header or footer taller than the margin.
    pub fn exact_margins(&self) -> ExactMargins {
        self.geometry.exact_margins()
    }

    /// Issue #460 — this section's columns resolved against its own text
    /// area, in points (THE resolution, [`ColumnLayout::resolve`]).
    pub fn column_layout_pt(&self) -> ColumnLayout {
        ColumnLayout::resolve(
            &self.columns,
            self.page_geometry().content_width(),
            1.0,
            self.bidi,
        )
    }

    /// Width of the FIRST column (the one text flows into first), in
    /// points. For a single-column section that's just `content_width`.
    pub fn column_width_pt(&self) -> f32 {
        self.column_layout_pt().column(0).width
    }

    /// Distance (in points) from the text area's left edge to the left
    /// edge of logical column `idx`.
    pub fn column_x_offset_pt(&self, idx: u8) -> f32 {
        self.column_layout_pt().column(usize::from(idx)).x
    }
}

/// Phase 3 (#40) — the range-free payload of one `<w:sectPr>`: everything
/// a [`Section`] carries except the derived `[start_block, end_block)`
/// coverage. Two homes:
///
/// - [`Paragraph::section_end`] — a paragraph whose mark terminates a
///   mid-document section stores that section's properties here
///   (OOXML-faithful: an interior `<w:sectPr>` IS a `<w:pPr>` child of
///   the section's last paragraph).
/// - [`DocumentTree::body_section`] — the body-level trailing
///   `<w:sectPr>` governing the final section.
///
/// Block ranges are NEVER stored — [`DocumentTree::effective_sections`]
/// derives them by walking the block list, so section boundaries ride
/// their paragraphs through every insert/delete/split/merge and cannot
/// desync (the pre-Phase-3 `Vec<Section>` range-stamping never
/// re-indexed on block-count changes, corrupting multi-section docs on
/// the first edit).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct SectionProps {
    pub geometry: PageGeometry,
    /// `<w:headerReference>` table, keyed by `w:type`.
    pub header_refs: HeaderFooterRefs,
    /// `<w:footerReference>` table, keyed by `w:type`.
    pub footer_refs: HeaderFooterRefs,
    /// `<w:titlePg/>`.
    pub title_pg: bool,
    /// `<w:cols>` descriptor.
    pub columns: ColumnSpec,
    /// Issue #460 — `<w:bidi/>`: a right-to-left section.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bidi: bool,
    /// `<w:pgNumType>` descriptor.
    pub page_num: PageNumType,
    /// `<w:type w:val>` — how this section BEGINS relative to the
    /// previous one (§17.6.22: the kind of break that precedes this
    /// section's content).
    pub section_type: SectionType,
    /// Issue #80 — `<w:footnotePr>` overrides.
    pub footnote_props: NoteProps,
    /// Issue #80 — `<w:endnotePr>` overrides.
    pub endnote_props: NoteProps,
    /// Issue #328 — `<w:pgBorders>`; `None` = no page border.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_borders: Option<PageBorders>,
    /// Issue #328 — `<w:lnNumType>`; `None` = no line numbering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_numbering: Option<LineNumbering>,
    /// Issue #1080 — `<w:vAlign>`: where the text stands between the top and
    /// the bottom margin of the section's pages.
    #[serde(skip_serializing_if = "PageVAlign::is_top")]
    pub v_align: PageVAlign,
    /// Issue #929 — `<w15:footnoteColumns>` ([MS-DOCX]): how many columns the
    /// footnotes of the section stand in, `0`: as many as its text
    /// ([`Section::footnote_columns`]).
    #[serde(skip_serializing_if = "columns::is_none")]
    pub note_columns: u8,
    /// Issue #967 — `<w:sectPrChange>`: what these properties were before a
    /// reviewer changed them ([`section_change`]). One level deep, like
    /// [`ParaProperties::change`].
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<SectionChange>>,
    /// Issue #112 — the raw `<w:sectPr>…</w:sectPr>` bytes these
    /// properties were read from. The `.docx` writer re-emits them
    /// verbatim as long as a re-parse of the bytes still yields these
    /// exact properties (a *verified* passthrough), and else writes the
    /// children that say something else now into them (issue #102), so
    /// `<w:docGrid>`, `w:rsidSect` and every other unmodeled child stay with
    /// the section whatever is edited. `None` for an engine-authored section.
    /// Ignored by equality-of-properties checks.
    #[serde(default, with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
}

impl SectionProps {
    /// Materialize a derived [`Section`] covering `[start_block, end_block)`.
    pub fn into_section(self, start_block: u32, end_block: u32) -> Section {
        Section {
            geometry: self.geometry,
            start_block,
            end_block,
            header_refs: self.header_refs,
            footer_refs: self.footer_refs,
            title_pg: self.title_pg,
            columns: self.columns,
            bidi: self.bidi,
            page_num: self.page_num,
            section_type: self.section_type,
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            page_borders: self.page_borders,
            line_numbering: self.line_numbering,
            v_align: self.v_align,
            note_columns: self.note_columns,
            change: self.change,
            source_xml: self.source_xml,
            gutter_at_top: false,
        }
    }

    /// Issue #112 — the typed properties only, `source_xml` cleared: what
    /// the writer compares a re-parse of the source bytes against.
    pub fn without_source(&self) -> Self {
        Self {
            source_xml: None,
            ..self.clone()
        }
    }
}

impl From<&Section> for SectionProps {
    fn from(s: &Section) -> Self {
        /* `start_block` / `end_block` / `gutter_at_top` are derived. */
        Self {
            geometry: s.geometry,
            header_refs: s.header_refs.clone(),
            footer_refs: s.footer_refs.clone(),
            title_pg: s.title_pg,
            columns: s.columns.clone(),
            bidi: s.bidi,
            page_num: s.page_num,
            section_type: s.section_type,
            footnote_props: s.footnote_props.clone(),
            endnote_props: s.endnote_props.clone(),
            page_borders: s.page_borders.clone(),
            line_numbering: s.line_numbering,
            v_align: s.v_align,
            note_columns: s.note_columns,
            change: s.change.clone(),
            source_xml: s.source_xml.clone(),
        }
    }
}

/// Phase 3 (#39) — per-part dirty tracking for header/footer stories,
/// keyed by relationship id. Lives IN the tree (mirroring `styles_dirty`
/// and `numbering.dirty`) so undo reverts the flag together with the
/// content: an edit-then-undo leaves the writer on the byte-identical
/// passthrough path for that part.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct HfDirty {
    pub headers: std::collections::BTreeSet<String>,
    pub footers: std::collections::BTreeSet<String>,
}

impl HfDirty {
    pub fn is_empty(&self) -> bool {
        self.headers.is_empty() && self.footers.is_empty()
    }
}

/// Document-wide flags pulled from `word/settings.xml`. Phase 2 — only
/// the header/footer parity toggle is modelled; later phases grow the
/// struct as more setting elements get typed support.
///
/// `Default` is hand-written (not derived) because [`Self::
/// widow_control_default`] must default to `true` — a derived
/// `#[serde(default)]` struct-level attribute fills missing fields from
/// `DocumentSettings::default()`, so the manual impl IS what `read_docx`
/// (unversioned) and any `#[serde(default)]` deserialize of a partial
/// settings blob fall back to.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct DocumentSettings {
    /// `<w:evenAndOddHeaders/>` — when `true`, even-numbered pages render
    /// the `Even` header / footer instead of the `Default` slot.
    pub even_and_odd_headers: bool,
    /// Issue #77 — `docProps/core.xml` `<dc:creator>`, the value the
    /// `AUTHOR` field resolves to. Read-only ingest: the writer never
    /// regenerates the core-properties part (it rides the OPC
    /// passthrough), so `None` on documents without one.
    pub author: Option<String>,
    /// Issue #109 — the [`DefaultPageSize`] a `.docx` reader was asked to
    /// fall back to for any `<w:sectPr>` that omits `<w:pgSz>`. This is
    /// never read FROM the archive (OOXML has no such setting — Word
    /// always stamps `pgSz` explicitly); it records what the *host*
    /// requested via `format_docx::read_docx_with_settings` so the value
    /// stays inspectable after parsing. `read_docx` (unchanged) always
    /// leaves this at the `#[default]` `A4`.
    pub default_page_size: DefaultPageSize,
    /// Issue #179 — the effective `<w:widowControl>` when a paragraph's
    /// resolved [`ParaProperties::widow_control`] is `None` (never
    /// specified anywhere in the cascade). ECMA-376 says an absent
    /// element means the constraint is NOT applied; #95 chose `true`
    /// instead — Word's actual application default, and what every
    /// pinned fingerprint assumes. This is a per-host override of that
    /// choice (like [`Self::default_page_size`]), never read FROM the
    /// archive: `read_docx` always leaves it at the `#[default]` `true`,
    /// and only a host calling `format_docx::read_docx_with_settings`
    /// with the strict ECMA-376 reading sets it `false`.
    pub widow_control_default: bool,
    /// Issue #326 — `<w:autoHyphenation/>` (ECMA-376 §17.15.1.10): break
    /// overflowing words at their language's hyphenation points.
    /// READ-ONLY like every field below: `word/settings.xml` rides the
    /// package passthrough, the writer never regenerates these elements.
    /// Absent from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_hyphenation: bool,
    /// Issue #326 — `<w:hyphenationZone w:val>` (§17.15.1.53), twips: the
    /// widest gap a line may leave at its end before the next word is
    /// hyphenated instead. `None` = Word's default, 360 twips (¼ inch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyphenation_zone: Option<u32>,
    /// Issue #326 — `<w:consecutiveHyphenLimit w:val>` (§17.15.1.21): the
    /// most consecutive lines that may end in a hyphen. `None` / `0` = no
    /// limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consecutive_hyphen_limit: Option<u32>,
    /// Issue #326 — `<w:doNotHyphenateCaps/>` (§17.15.1.37): words in all
    /// capitals are never hyphenated.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub do_not_hyphenate_caps: bool,
    /// Issue #345 — `<w:documentProtection>` as read (`None` when the
    /// part has none). Read-only ingest: `settings.xml` passes through
    /// byte-identical, hash and salt included. The engine enforces
    /// [`DocumentProtection::enforced_mode`]. Skipped when `None`, so an
    /// unprotected document's snapshot encodes exactly as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protection: Option<DocumentProtection>,
    /// Issue #354 — `<w:trackRevisions/>` (ECMA-376 §17.15.1.89) as the
    /// document was READ: a document Word saved with Track Changes on
    /// opens with the engine's review mode on. The live mode is the
    /// engine's own flag (toggling it is no document edit and never an
    /// undo step); a save stamps it here, and the writer patches
    /// `settings.xml` only where the value differs from the source part.
    /// Absent from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub track_revisions: bool,
    /// Issue #354 — `<w:mirrorMargins/>` (§17.15.1.57): every section's
    /// left / right margins are its INSIDE / OUTSIDE margins, so an
    /// even-numbered page lays out with them swapped
    /// (`layout::page_margins`). Page Setup sets it (issue #610,
    /// [`DocumentTree::try_with_mirror_margins`]); absent from snapshots
    /// while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirror_margins: bool,
    /// Issue #1483 — `<w:compat><w:ulTrailSpace/>` (Word's "Draw underline on
    /// trailing spaces"): an underline goes on under the blank a line was broken
    /// at. Read-only ingest; absent from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ul_trail_space: bool,
    /// Issue #603 — `<w:compat><w:doNotExpandShiftReturn/>` (§17.15.3.4): a
    /// justified line that Shift+Enter ends keeps its natural width. Off,
    /// Word stretches it like a line that wrapped. Read-only ingest; absent
    /// from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub do_not_expand_shift_return: bool,
    /// Issue #826 — `<w:compat><w:doNotUseHTMLParagraphAutoSpacing/>`
    /// (§17.15.3.21; Word's "Don't use HTML paragraph auto spacing"): the
    /// space after a paragraph and the space before the next one ADD UP
    /// instead of the larger winning, and an automatic gap is the number
    /// written beside its switch (both measured on Word's own page).
    /// Read-only ingest; absent from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_html_auto_spacing: bool,
    /// Issue #639 — `<w:defaultTabStop w:val>` (ECMA-376 §17.15.1.25),
    /// twips: the distance between the automatic tab stops, the ones a tab
    /// goes to once it is past every custom stop of its paragraph. `None`
    /// = the element is absent. Read it through
    /// [`Self::default_tab_stop_twips`], never raw. Read-only ingest (the
    /// part passes through); absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_tab_stop: Option<u32>,
    /// Issue #881 — `<w:decimalSymbol w:val>` (§17.15.1.23): the character
    /// in front of the document's decimals, which a decimal tab stop aligns.
    /// `None` = the element is absent (or names no single mark). Read it
    /// through [`Self::decimal_sign`], never raw. Read-only ingest (the part
    /// passes through); absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal_symbol: Option<char>,
    /// Issue #610 — `<w:gutterAtTop/>` (§17.15.1.49): the sections' gutter
    /// is at the top of the page. Read-only ingest;
    /// [`Self::gutter_on_top`] is the rule.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gutter_at_top: bool,
    /// Issue #860 — `<w:displayBackgroundShape/>` (§17.15.1.25): the page
    /// colour is shown. Absent from snapshots while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub display_background: bool,
    /// Issue #860 — the page colour, `<w:background w:color>` of
    /// `document.xml` (§17.2.1; it stands before `<w:body>`, and like the
    /// settings it belongs to no paragraph). `None` for an absent or
    /// `auto` colour. What the pages show is
    /// [`Self::shown_page_color`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_color: Option<[u8; 3]>,
    /// Issue #938 — the theme colour [`Self::page_color`] is the value of
    /// (`w:themeColor` / `w:themeTint` / `w:themeShade` of the same
    /// element). Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_color_theme: Option<ThemeColorRef>,
    /// Issue #935 — the gradient or picture of the same element, over the
    /// colour. Read-only ingest, but a colour chosen for the page takes it
    /// away. What the pages show is [`Self::shown_page_fill`]. Absent from
    /// snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_fill: Option<Box<PageFill>>,
    /// Issue #879 — `<w:compatSetting w:name="compatibilityMode">`
    /// ([MS-DOCX] 2.4.1): the Word version whose layout the document asks
    /// for (15 = Word 2013 and later). `None` = the element is absent. Read
    /// it through [`Self::compatibility_mode`]. What a file says stays; a
    /// document made here asks for 15 (issue #1001). Absent from snapshots
    /// while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility_mode: Option<u32>,
    /// Issues #1263 / #1269 — the separators over the footnotes; read them
    /// through [`Self::separators`]. No command sets them. Absent from
    /// snapshots while they say nothing.
    #[serde(skip_serializing_if = "SeparatorSettings::says_nothing")]
    pub footnote_separators: SeparatorSettings,
    /// The same over the endnotes.
    #[serde(skip_serializing_if = "SeparatorSettings::says_nothing")]
    pub endnote_separators: SeparatorSettings,
    /// Issue #1190 — what editing did to the data parts behind the content
    /// controls: no setting, but undone, recovered and handed to a story's
    /// tree like one. Nothing of it is on a page. Absent from snapshots of a
    /// document without bound controls.
    #[serde(skip_serializing_if = "has_no_bound_data")]
    pub bound: Shared<data_binding::BoundData>,
}

fn has_no_bound_data(bound: &Shared<data_binding::BoundData>) -> bool {
    bound.is_empty()
}

impl DocumentSettings {
    /// Issue #879 — the compatibility mode Word opens the document in; 12
    /// (Word 2007) when it names none.
    pub fn compatibility_mode(&self) -> u32 {
        self.compatibility_mode.unwrap_or(12)
    }

    /// Issue #879 — a `<w:pageBreakBefore/>` paragraph keeps its
    /// space-before on top of the page it opens, as Word laid it out before
    /// its 2013 mode (measured in the modes 15, 14 and 12).
    pub fn page_break_before_keeps_space(&self) -> bool {
        self.compatibility_mode() < 15
    }

    /// Issue #1241 — a justified line squeezes its spaces to take one more
    /// word, as Word does since its 2013 mode (measured in the modes 15 and
    /// 14).
    pub fn squeezes_justified_lines(&self) -> bool {
        self.compatibility_mode() >= 15
    }

    /// Issue #610 — the document's gutters widen the TOP margin. A mirrored
    /// document is bound on its inside edge, so `<w:gutterAtTop/>` says
    /// nothing there (Word greys "Gutter position" out under "Mirror
    /// margins").
    pub fn gutter_on_top(&self) -> bool {
        self.gutter_at_top && !self.mirror_margins
    }

    /// Issue #326 — Word's default hyphenation zone: 360 twips (¼ inch).
    pub const DEFAULT_HYPHENATION_ZONE: u32 = 360;

    /// Issue #860 — the colour every page is painted in, `None` for white
    /// paper: Word shows the background only with
    /// `<w:displayBackgroundShape/>`.
    pub fn shown_page_color(&self) -> Option<[u8; 3]> {
        self.page_color.filter(|_| self.display_background)
    }

    /// Issue #935 — what lies over that colour, under the same condition.
    pub fn shown_page_fill(&self) -> Option<&PageFill> {
        self.page_fill
            .as_deref()
            .filter(|_| self.display_background)
    }

    /// Issue #326 — the effective hyphenation zone, in twips.
    pub fn hyphenation_zone_twips(&self) -> u32 {
        self.hyphenation_zone
            .unwrap_or(Self::DEFAULT_HYPHENATION_ZONE)
    }

    /// Issue #639 — the automatic tab stops of a document whose settings
    /// name no `<w:defaultTabStop>`: every 720 twips (½ inch), ECMA-376
    /// §17.15.1.25.
    pub const DEFAULT_TAB_STOP: u32 = 720;

    /// Issue #639 — THE distance between automatic tab stops, in twips:
    /// the document's own when it is a usable grid, else Word's default.
    /// A zero-wide grid holds no stop at all, so it reads as unset; the
    /// upper bound is Word's own for a tab position, 22 in
    /// ([`point_bounds::MAX_POINT_FIELD_TWIPS`]). Always in
    /// `1..=31_680`: a caller may divide by it.
    pub fn default_tab_stop_twips(&self) -> u32 {
        self.default_tab_stop
            .filter(|&t| t > 0)
            .unwrap_or(Self::DEFAULT_TAB_STOP)
            .min(point_bounds::MAX_POINT_FIELD_TWIPS as u32)
    }
}

impl Default for DocumentSettings {
    fn default() -> Self {
        Self {
            even_and_odd_headers: false,
            author: None,
            default_page_size: DefaultPageSize::default(),
            widow_control_default: true,
            auto_hyphenation: false,
            hyphenation_zone: None,
            consecutive_hyphen_limit: None,
            do_not_hyphenate_caps: false,
            protection: None,
            track_revisions: false,
            mirror_margins: false,
            ul_trail_space: false,
            do_not_expand_shift_return: false,
            no_html_auto_spacing: false,
            default_tab_stop: None,
            decimal_symbol: None,
            gutter_at_top: false,
            display_background: false,
            page_color: None,
            page_color_theme: None,
            page_fill: None,
            compatibility_mode: None,
            footnote_separators: SeparatorSettings::default(),
            endnote_separators: SeparatorSettings::default(),
            bound: Shared::default(),
        }
    }
}

/* ============================================================
Issue #80 — footnotes & endnotes model.
============================================================ */

/// Issue #80 — which note family a story or a reference belongs to.
/// Footnotes negotiate page-bottom space with the body flow; endnotes
/// collect as a trailing story at section / document end.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NoteKind {
    #[default]
    Footnote,
    Endnote,
}

/// Issue #80 — `w:type` of a `<w:footnote>` / `<w:endnote>` entry
/// (ECMA-376 §17.11.17 / §17.11.9). The three special kinds are the
/// document's separator stories: Word always ships a
/// `continuationSeparator` (`w:id="-1"`) and a `separator` (`w:id="0"`);
/// a `continuationNotice` is authored on demand. None of them is ever
/// referenced from body text.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteType {
    #[default]
    Normal,
    Separator,
    ContinuationSeparator,
    ContinuationNotice,
}

/// Issue #80 — one note story: the body of a `<w:footnote>` /
/// `<w:endnote>` entry. `body` is the body's own block model (paragraphs
/// carry the `<w:footnoteRef/>` self-mark as an
/// [`InlineKind::NoteSelfRef`] anchor), so the story adapter, the
/// paginator and the writer reuse every body code path. `source_xml`
/// is the raw `<w:footnote …>…</w:footnote>` element for the passthrough
/// writer; `dirty` flips on the first engine mutation and forces a
/// regenerate of THIS entry only.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct NoteStory {
    pub id: i32,
    pub kind: NoteKind,
    pub note_type: NoteType,
    pub body: Vec<Block>,
    #[serde(with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
    pub dirty: bool,
}

/// Issue #80 — `<w:footnotePr><w:pos>` / `<w:endnotePr><w:pos>`
/// (§17.11.21 / §17.11.13). Footnotes: `pageBottom` (default) or
/// `beneathText`; the section / document-end values are meaningless for
/// footnotes in Word and behave as `beneathText`. Endnotes: `sectEnd` or
/// `docEnd` (default).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotePosition {
    #[default]
    PageBottom,
    BeneathText,
    SectEnd,
    DocEnd,
}

/// Issue #80 — `<w:numRestart w:val>` (§17.11.19). `EachPage` is
/// footnote-only per the schema. The document-order derivation
/// ([`DocumentTree::note_markers`]) numbers it as `Continuous` — the page
/// a reference lands on is only known after pagination — and the layout
/// post-pass (issue #129) relabels the footnotes of every
/// [`DocumentTree::each_page_note_numbering`] section per page.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteNumRestart {
    #[default]
    Continuous,
    EachSect,
    EachPage,
}

/// Issue #80 — the payload of one `<w:footnotePr>` / `<w:endnotePr>`.
/// Every field is optional so a section-level element can override a
/// single property and inherit the rest from the document level
/// (`settings.xml`); [`DocumentTree::resolved_note_props`] folds the two
/// with the schema defaults.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct NoteProps {
    pub position: Option<NotePosition>,
    /// `<w:numFmt w:val>` — how the marks are written, like page numbers.
    pub num_format: Option<PageNumFormat>,
    /// Issue #1339 — the pattern of `<w:numFmt w:val="custom" w:format>`
    /// ([`counter_format::spell_pattern`]): the marks are written by it, and
    /// `num_format` is what a reader that knows no patterns falls back to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_pattern: Option<String>,
    /// `<w:numStart w:val>` — first number of the sequence.
    pub num_start: Option<u32>,
    pub num_restart: Option<NoteNumRestart>,
}

impl NoteProps {
    /// `true` when nothing is set — the writer omits the element.
    pub fn is_empty(&self) -> bool {
        self.position.is_none()
            && self.num_format.is_none()
            && self.num_pattern.is_none()
            && self.num_start.is_none()
            && self.num_restart.is_none()
    }

    /// `self` with every unset field taken from `base`. A format and its
    /// pattern are one field.
    pub fn inherit_from(&self, base: &NoteProps) -> NoteProps {
        let says_format = self.num_format.is_some() || self.num_pattern.is_some();
        let format = if says_format { self } else { base };
        NoteProps {
            position: self.position.or(base.position),
            num_format: format.num_format,
            num_pattern: format.num_pattern.clone(),
            num_start: self.num_start.or(base.num_start),
            num_restart: self.num_restart.or(base.num_restart),
        }
    }
}

/// Issue #80 — fully-resolved note properties for one kind in one
/// section (schema defaults applied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNoteProps {
    pub position: NotePosition,
    pub num_format: PageNumFormat,
    /// Wins over `num_format` ([`NoteProps::num_pattern`]).
    pub num_pattern: Option<String>,
    pub num_start: u32,
    pub num_restart: NoteNumRestart,
}

/// Issue #80 — which note parts the writer regenerates. Flips when a
/// story is added, edited or removed; mirrors [`HfDirty`].
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct NotesDirty {
    pub footnotes: bool,
    pub endnotes: bool,
    /// Issue #1117 — the notes nothing referred to when the file was read.
    /// Any other note without a reference was deleted in the editor.
    #[serde(skip_serializing_if = "note_orphans::none")]
    pub orphans: Shared<std::collections::HashSet<NoteAnchor>>,
    /// Issue #1340 — the notes whose markup names rows of the other kind's
    /// part: they were read there and converted since
    /// ([`DocumentTree::note_rows`]).
    #[serde(skip_serializing_if = "note_orphans::none")]
    pub moved: Shared<std::collections::HashSet<NoteAnchor>>,
}

impl NotesDirty {
    pub(crate) fn mark(&mut self, kind: NoteKind) {
        match kind {
            NoteKind::Footnote => self.footnotes = true,
            NoteKind::Endnote => self.endnotes = true,
        }
    }
}

/// Issue #80 — the key every numbering / layout table uses for one
/// referenced note: `(kind, w:id)`. Shared with the layout crate so a
/// glyph anchor and a laid-out note body agree by construction.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoteAnchor {
    pub kind: NoteKind,
    pub id: u32,
}

/// What the references to the notes show: the numbers of document order
/// ([`DocumentTree::note_markers`]) or the ones on the pages (issue #238). A
/// walk over the document, so asked only once a reference is written.
pub type NoteLabels<'a> = &'a dyn Fn() -> std::collections::HashMap<NoteAnchor, String>;

/// Issue #278 — the story container a note reference sits in. The
/// numbering walk visits every container that paints; consumers that
/// care (the a11y mirror, tests) key on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NoteContainer {
    /// A top-level body paragraph.
    #[default]
    Body,
    /// A paragraph inside a body table cell (any nesting depth).
    TableCell,
    /// A paragraph inside a text-box story (any nesting depth, cells of
    /// a table inside the story included) anchored in the body.
    TextBox,
    /// A header part (its cells and text boxes included).
    Header,
    /// A footer part (its cells and text boxes included).
    Footer,
}

/// Issue #80 — one document-order note reference: the top-level block
/// that carries it, the anchor, and whether the author supplied a
/// custom mark (`w:customMarkFollows` — the sequence skips it).
///
/// Issue #278 — `container` says where the reference sits. For a
/// reference in a table cell or a text box, `top_block` is the
/// top-level block hosting the cell / the box's anchor paragraph; for a
/// header / footer reference it is the `start_block` of the first
/// section whose pages paint that part (the band opens that section's
/// first page, so it numbers ahead of the section's body references).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteReference {
    pub top_block: u32,
    pub anchor: NoteAnchor,
    pub custom_mark: bool,
    pub container: NoteContainer,
}

/// Address of a `Block` inside a `DocumentTree`. Walks from the root
/// `blocks: Vector<Block>` down through table cells. Phase 5 PR 3.
///
/// Examples:
/// - `BlockPath { steps: vec![PathStep::Block(2)] }` — the 3rd top-level
///   block.
/// - `BlockPath { steps: vec![PathStep::Block(2), PathStep::Cell{row:1,
///   col:0}, PathStep::Block(0)] }` — the first paragraph in the
///   top-left cell of row 1 of the 3rd top-level block (which must be
///   `Block::Table`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct BlockPath {
    pub steps: Vec<PathStep>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathStep {
    /// Index into the current `&[Block]` / `&Vector<Block>`.
    Block(u32),
    /// Step from a `Block::Table` into one of its cells.
    Cell { row: u32, col: u32 },
}

impl BlockPath {
    /// Empty path — addresses the root `blocks` container itself.
    pub fn root() -> Self {
        Self::default()
    }
    /// Path to the Nth top-level block.
    pub fn top(idx: u32) -> Self {
        Self {
            steps: vec![PathStep::Block(idx)],
        }
    }
    pub fn push(mut self, step: PathStep) -> Self {
        self.steps.push(step);
        self
    }

    /// Parent container path (every step except the last).
    pub fn parent(&self) -> Self {
        let mut steps = self.steps.clone();
        steps.pop();
        Self { steps }
    }

    /// The top-level block the path is in; `u32::MAX` for no path at all.
    pub fn top_block_index(&self) -> u32 {
        match self.steps.first() {
            Some(PathStep::Block(n)) => *n,
            _ => u32::MAX,
        }
    }

    /// The path's final `Block`-step index, when one terminates the
    /// path. `None` when the path is empty or its last step is `Cell`.
    pub fn last_block_index(&self) -> Option<u32> {
        match self.steps.last()? {
            PathStep::Block(n) => Some(*n),
            PathStep::Cell { .. } => None,
        }
    }

    /// `true` when this path is a prefix of `descendant` (or equal).
    pub fn is_ancestor_of(&self, descendant: &Self) -> bool {
        if self.steps.len() > descendant.steps.len() {
            return false;
        }
        self.steps
            .iter()
            .zip(descendant.steps.iter())
            .all(|(a, b)| a == b)
    }

    /// Compare two paths in document order (depth-first walk). Used to
    /// canonicalize selection endpoints before edit/range operations.
    pub fn cmp_doc_order(&self, other: &Self) -> core::cmp::Ordering {
        cmp_steps_doc_order(&self.steps, &other.steps)
    }
}

/// [`BlockPath::cmp_doc_order`] over bare step slices, so a walker that
/// keeps its path in one reused `Vec<PathStep>` can order every paragraph
/// it visits against a range's ends without allocating a `BlockPath` per
/// visit (issue #509).
fn cmp_steps_doc_order(a: &[PathStep], b: &[PathStep]) -> core::cmp::Ordering {
    use core::cmp::Ordering;
    let n = a.len().min(b.len());
    for i in 0..n {
        let ord = match (&a[i], &b[i]) {
            (PathStep::Block(a), PathStep::Block(b)) => a.cmp(b),
            (PathStep::Cell { row: r1, col: c1 }, PathStep::Cell { row: r2, col: c2 }) => {
                r1.cmp(r2).then_with(|| c1.cmp(c2))
            }
            /* Shape mismatch in well-formed paths is unreachable
            (a Cell step always follows a Block step that descends
            into a table). Compare by surface index when it
            happens — keeps doc-order stable. */
            (PathStep::Block(a), PathStep::Cell { row: b, .. }) => a.cmp(b),
            (PathStep::Cell { row: a, .. }, PathStep::Block(b)) => a.cmp(b),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

/// A selectable font family (Backlog #9 / core-engine issue #23). `engine-wasm`
/// resolves it to a loaded font face when building layout style spans; the pure
/// document model just stores the choice.
///
/// The three named variants are the engine's seed faces and keep their
/// canonical asymmetric id ↔ display mappings ("liberation" ↔ "Liberation
/// Sans"). [`Custom`](FontFamily::Custom) is the dynamic, string-backed slot:
/// `id` is the FontStack resolution id + toolbar id (e.g. `"cairo"`), `display`
/// is the verbatim `.docx`/CSS family name. Carrying both makes a document
/// round-trip byte-identically while still letting the layout engine resolve
/// the loaded face. `Custom` holds owned `String`s, so the enum is `Clone` but
/// **not** `Copy` — pass it by reference.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub enum FontFamily {
    Amiri,
    LiberationSans,
    NotoNaskhArabic,
    Custom { id: String, display: String },
}

impl FontFamily {
    /// The FontStack resolution id + toolbar id. Named faces keep their
    /// canonical lowercase-hyphenated id; a [`Custom`](FontFamily::Custom)
    /// face returns its stored id verbatim.
    pub fn id(&self) -> &str {
        match self {
            FontFamily::Amiri => "amiri",
            FontFamily::LiberationSans => "liberation",
            FontFamily::NotoNaskhArabic => "noto-naskh",
            FontFamily::Custom { id, .. } => id,
        }
    }

    /// Human-facing family name for `.docx` `<w:rFonts>` and CSS
    /// `font-family`. A custom face returns the verbatim display string so a
    /// document round-trips byte-identically.
    pub fn display_name(&self) -> &str {
        match self {
            FontFamily::Amiri => "Amiri",
            FontFamily::LiberationSans => "Liberation Sans",
            FontFamily::NotoNaskhArabic => "Noto Naskh Arabic",
            FontFamily::Custom { display, .. } => display,
        }
    }

    /// Parse what a command names a font by: a toolbar / resolution id
    /// (`"amiri"`, `"cairo"`) or, issue #430, the family's name
    /// (`"HP Simplified"`). Either way the family is the one the `.docx`
    /// reader makes of the name a save writes ([`Self::from_display_name`]),
    /// so it has the same id after a save and reopen. The name of a bare id
    /// is spelled as the font spells it where that is known, else guessed
    /// from the id; the caller that has the font asks it for its name first.
    /// Empty input yields `None`.
    pub fn from_id(id: &str) -> Option<FontFamily> {
        let id = id.trim();
        match id {
            "amiri" => return Some(FontFamily::Amiri),
            "liberation" => return Some(FontFamily::LiberationSans),
            "noto-naskh" => return Some(FontFamily::NotoNaskhArabic),
            _ => {}
        }
        if slugify_font_name(id) != id {
            return Self::from_display_name(id);
        }
        Self::from_display_name(
            &text_pipeline::known_spelling(id).map_or_else(|| humanize_font_id(id), str::to_string),
        )
    }

    /// Parse a display / `.docx` / CSS family name (e.g. `"Amiri"`,
    /// `"Liberation Sans"`, `"Cairo"`) into a family. Unknown names become a
    /// [`Custom`](FontFamily::Custom) face that preserves the **verbatim**
    /// display string and derives a resolution id by slugifying it. Empty
    /// input yields `None`.
    ///
    /// The trimmed, unquoted form is used **only** to match a seed face and to
    /// derive the Custom id — the stored `display` is the caller's untouched
    /// input. This is load-bearing for `.docx` byte-identity: the docx reader
    /// (`format-docx`'s `family_from_docx`) passes the raw `<w:rFonts>`
    /// attribute value, which must round-trip byte-for-byte (surrounding
    /// whitespace and any literal quote characters included). The CSS parser,
    /// where quoting/padding are syntax rather than data, pre-cleans the token
    /// before calling (see `engine::html`'s `family_from_name`).
    pub fn from_display_name(name: &str) -> Option<FontFamily> {
        let key = name.trim().trim_matches(['"', '\'']).trim();
        if key.is_empty() {
            return None;
        }
        Some(match key.to_ascii_lowercase().as_str() {
            "amiri" => FontFamily::Amiri,
            "liberation sans" | "liberation" => FontFamily::LiberationSans,
            "noto naskh arabic" | "noto-naskh" => FontFamily::NotoNaskhArabic,
            _ => FontFamily::Custom {
                id: slugify_font_name(key),
                display: name.to_string(),
            },
        })
    }
}

/// Humanize a font id into a display name: split on `-`, upper-case the first
/// letter of each word. `"cairo"` → `"Cairo"`, `"noto-naskh-arabic"` →
/// `"Noto Naskh Arabic"`.
fn humanize_font_id(id: &str) -> String {
    id.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Slugify a display name into a resolution id: lowercase, collapse whitespace
/// runs to a single `-`. `"Cairo"` → `"cairo"`, `"Times New Roman"` →
/// `"times-new-roman"`.
fn slugify_font_name(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// The line under text, `<w:u w:val>`: every kind the file format has. What
/// each is called and what it draws is in `letter_look`'s one table.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Dotted,
    Dashed,
    Wavy,
    /// A single line under the words, none under the spaces between them.
    Words,
    Thick,
    DottedHeavy,
    DashedHeavy,
    DashLong,
    DashLongHeavy,
    DotDash,
    DotDashHeavy,
    DotDotDash,
    DotDotDashHeavy,
    WavyHeavy,
    WavyDouble,
}

impl UnderlineStyle {
    /// `true` when the variant should paint any stroke at all. `None`
    /// is the only variant that suppresses painting.
    pub fn is_visible(self) -> bool {
        !matches!(self, UnderlineStyle::None)
    }
}

/// Audit gap A.M1 — `<w:vertAlign>` super/subscript positioning. The
/// renderer shrinks the run's font and shifts the baseline up
/// (`Superscript`) or down (`Subscript`); `Baseline` is the implicit
/// default and a no-op.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VertAlign {
    #[default]
    Baseline,
    Superscript,
    Subscript,
}

impl VertAlign {
    /// `true` when the variant alters baseline / font size at paint time.
    pub fn is_shifted(self) -> bool {
        !matches!(self, VertAlign::Baseline)
    }
}

/// Issue #84 — an in-part OOXML **grab bag**: the raw XML fragments of
/// every child element the `.docx` reader saw inside a property container
/// (`<w:rPr>`, `<w:pPr>`, `<w:tblPr>`, `<w:trPr>`, `<w:tcPr>`) but does
/// not model. A dirty paragraph / table regenerates from the typed model,
/// so anything the model cannot express would otherwise vanish on the
/// first edit (the `[HIDDEN GAP - UNHANDLED]` class of the ECMA-376
/// audit). The bag converts that whole long tail to "preserved verbatim":
/// the writer re-emits each fragment byte-for-byte, interleaved with the
/// modeled children in schema order.
///
/// Semantics — the bag is an opaque attachment, **not** a formatting
/// property:
///
/// - fragments are complete elements (`<w:framePr …/>`,
///   `<w:rPrChange>…</w:rPrChange>`), namespace prefixes intact, in source
///   document order;
/// - layout / render never read it;
/// - on span split (`Paragraph::split_at`, `apply_style` re-derivation)
///   both halves clone it; adjacent spans coalesce only when their whole
///   `SpanStyle` — bag included — is byte-equal;
/// - the cascade never inherits it: a merge keeps the *patch's* bag when
///   the patch carries one, else the receiver's, so a style definition's
///   bag can never leak into a run as direct formatting (style sources
///   simply never carry one).
///
/// Boxed behind an `Option` on every host struct so the common no-bag case
/// costs one pointer-width and `SpanStyle::default()` stays cheap to
/// compare.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct GrabBag {
    /// Raw child-element fragments (UTF-8 XML bytes), document order.
    pub fragments: Vec<Vec<u8>>,
}

impl GrabBag {
    /// Append `fragment` to the bag behind `slot`, allocating the box on
    /// first use. The reader's one-liner for every unmodeled child.
    pub fn push_into(slot: &mut Option<Box<GrabBag>>, fragment: Vec<u8>) {
        slot.get_or_insert_with(Default::default)
            .fragments
            .push(fragment);
    }

    /// Fragments of `slot`, or an empty slice when there is no bag.
    pub fn fragments_of(slot: &Option<Box<GrabBag>>) -> &[Vec<u8>] {
        slot.as_deref().map_or(&[], |b| b.fragments.as_slice())
    }

    pub fn is_empty(&self) -> bool {
        self.fragments.is_empty()
    }
}

/// Issue #359 — `true` when `fragment` is an OOXML on/off toggle element
/// named `qname` that is ON: bare `<w:rtl/>`, or a `w:val` other than
/// `false` / `0` / `off` (ECMA-376 Part 1 §17.17.4, `ST_OnOff`). A
/// different element, including one whose name merely starts with
/// `qname` (`<w:rtlGutter/>`), is `false`.
pub fn toggle_fragment_on(fragment: &[u8], qname: &[u8]) -> bool {
    let Some(rest) = fragment
        .strip_prefix(b"<")
        .and_then(|f| f.strip_prefix(qname))
    else {
        return false;
    };
    match rest.first() {
        Some(b'/' | b'>') => true,
        Some(c) if c.is_ascii_whitespace() => {
            let Some(at) = rest.windows(6).position(|w| w == b"w:val=") else {
                return true;
            };
            let value = &rest[at + 6..];
            let Some((&quote, value)) = value.split_first() else {
                return true;
            };
            let end = value
                .iter()
                .position(|&b| b == quote)
                .unwrap_or(value.len());
            !matches!(
                value[..end].to_ascii_lowercase().as_slice(),
                b"false" | b"0" | b"off"
            )
        }
        _ => false,
    }
}

/// Issues #199 / #106 — one raw XML attribute captured from a source
/// element the model reads only partially (`<w:p w:rsidR="…">`,
/// `<w:r w:rsidRPr="…">`, `<w:t xml:space="preserve">`). `name` is the
/// qualified name as written; `value` is the **escaped** source form, pasted
/// back verbatim into a double-quoted attribute position by the writer.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SourceAttr {
    pub name: String,
    pub value: String,
    /// Issue #248 — the whitespace written before the attribute when it
    /// is not a single space (a pretty-printed start tag that breaks its
    /// attributes over several lines). `None` = one space. Skipped when
    /// `None`, so a pre-#248 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ws: Option<String>,
    /// Issue #290 — what the source wrote behind the name, when that is not
    /// `="value"`: white space around the `=`, single quotes, and behind the
    /// last attribute the white space at the end of the tag (a tag that has
    /// only that holds one attribute without a name).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spelled: Option<String>,
}

/// Issues #199 / #106 — the paragraph's own `<w:pPr>` as read, plus the
/// model state it produced. The writer re-emits `xml` verbatim only while
/// the paragraph's `props` / `style_id` / `list_item` still equal the
/// recorded ones and it carries no section marker (a *verified*
/// passthrough — any formatting edit falls back to regeneration). `xml`
/// also carries the whitespace between the `<w:p>` start tag and the
/// `<w:pPr>` of a pretty-printed part; it is empty for a source paragraph
/// without a `<w:pPr>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SourcePPr {
    #[serde(with = "serde_bytes")]
    pub xml: Vec<u8>,
    /// What `xml` gives under the styles the paragraph has NOW: the reader's
    /// `props`, cascaded again whenever the paragraph's own are
    /// ([`StyleCascade::recompute`], issue #841), so the two differ only by
    /// what the PARAGRAPH changed, never by an edit of its style.
    pub props: ParaProperties,
    /// Issue #841 — what `xml` says itself (`Paragraph::direct_overrides` as
    /// read). `None` in a snapshot from before it was recorded: `props` then
    /// stays as read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct: Option<Box<ParaProperties>>,
    pub style_id: Option<String>,
    pub list_item: Option<NumPr>,
    /// Issues #262 / #303 — the paragraph-mark revisions `xml` spells
    /// (its `<w:rPr><w:ins/><w:del/>`), in source order: the bytes are
    /// re-emitted only while the paragraph still carries exactly these.
    /// Encoded like [`Paragraph::mark_revisions`] (key `mark_revision`,
    /// skipped when empty).
    #[serde(
        rename = "mark_revision",
        with = "mark_revisions_serde",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub mark_revisions: Vec<Revision>,
}

/// Issues #199 / #106 — one source `<w:r>` covering the text bytes
/// `[start, end)` of its paragraph.
///
/// - `attrs` — the `<w:r>` attributes (`w:rsidR`, `w:rsidRPr`, `w:rsidDel`,
///   …), re-emitted on every regenerated run inside the range.
/// - `rpr` — the raw `<w:rPr>…</w:rPr>`, re-emitted verbatim while the
///   paragraph's style at the run still equals `style` (verified).
/// - `lead` — unmodeled leading run content (`<w:lastRenderedPageBreak/>`),
///   re-emitted in the range's first regenerated run.
/// - `t_attrs` — the first `<w:t>`'s attributes (`None`: the run had no
///   `<w:t>`), so a run Word wrote as a bare `<w:t>` does not grow an
///   `xml:space="preserve"` unless its text now needs one.
///
/// Travel rule: the range follows the text like a style span, except that
/// an insertion exactly at the run's END also extends it (typing at the end
/// of a run continues that run, as in Word). A run split by an insertion or
/// a style change therefore keeps its attributes on *every* regenerated
/// piece — the inserted text included; the engine does not mint rsids.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SourceRun {
    pub start: u32,
    pub end: u32,
    pub attrs: Vec<SourceAttr>,
    #[serde(with = "serde_bytes")]
    pub rpr: Option<Vec<u8>>,
    pub style: SpanStyle,
    #[serde(with = "serde_bytes")]
    pub lead: Vec<u8>,
    pub t_attrs: Option<Vec<SourceAttr>>,
    /// Issue #245 — the pretty-print whitespace inside the source `<w:r>`
    /// (`None` for a compact part). Skipped when `None`, so a pre-#245
    /// snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad: Option<Box<RunPad>>,
    /// Issue #245 — the source wrote this run's text with edge whitespace
    /// in a bare `<w:t>` (no `xml:space`); the reader kept the whitespace,
    /// so the writer keeps the source spelling instead of adding
    /// `xml:space="preserve"` to text it did not change the meaning of.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bare_edge_ws: bool,
    /// Issue #335 — the source spelled U+00AD / U+2011 of this run as
    /// literal characters inside its `<w:t>` (not as `<w:softHyphen/>` /
    /// `<w:noBreakHyphen/>` elements, which the reader maps onto the same
    /// characters): a regenerated piece of the run keeps them as text, so
    /// an edit elsewhere does not respell them. In a run that has both, the
    /// elements are the ones a [`MarkerRole::Break`] names (issue #458).
    /// So is one that is typed into the run
    /// (`Paragraph::splice_text`). Skipped when `false`, so a pre-#335
    /// snapshot encodes unchanged.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub literal_hyphens: bool,
}

/// Issue #245 — whitespace between the children of a pretty-printed
/// source `<w:r>`: after the start tag (`open`), after the `<w:rPr>`
/// (`after_rpr`) and before the end tag (`close`). Re-emitted on every
/// regenerated piece of the run, so an edit inside a pretty-printed part
/// rewrites only the bytes it changed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct RunPad {
    #[serde(with = "serde_bytes")]
    pub open: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub after_rpr: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub close: Vec<u8>,
    /// Issue #384 — the whitespace between two content children of the
    /// run (`<w:br/>`, the text that follows it), re-emitted between the
    /// regenerated pieces that share the run. Skipped when empty, so a
    /// pre-#384 snapshot encodes unchanged.
    #[serde(with = "serde_bytes", skip_serializing_if = "Vec::is_empty")]
    pub inner: Vec<u8>,
}

/// Issues #199 / #106 — unmodeled in-paragraph markup at text offset `at`:
/// `<w:proofErr/>`, a non-TOC `<w:bookmarkStart/>` / `<w:bookmarkEnd/>`,
/// `<w:permStart/>`, a text-less run holding only unmodeled content, the
/// whitespace of a pretty-printed part. Re-emitted verbatim between the
/// regenerated runs at its offset.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SourceMarker {
    pub at: u32,
    #[serde(with = "serde_bytes")]
    pub xml: Vec<u8>,
    /// What the bytes are to the writer (issue #244). Skipped when
    /// [`MarkerRole::Verbatim`], so a pre-#244 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "MarkerRole::is_verbatim")]
    pub role: MarkerRole,
    /// Issue #243 — `Some` when the marker is a comment anchor: a
    /// `<w:commentRangeStart/>` / `<w:commentRangeEnd/>` or the run holding
    /// a `<w:commentReference/>`. Unlike every other marker it is NOT
    /// replayed blindly: the writer checks it against the tree-level
    /// [`DocumentTree::comment_ranges`] / [`DocumentTree::comment_defs`]
    /// (a deleted comment's anchor is dropped, a moved one is re-emitted
    /// where the tree says).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<CommentAnchor>,
    /// Issue #384 — where the marker sat among the wrapper boundaries the
    /// source wrote at its offset (the ends and starts of hyperlinks,
    /// tracked changes, `<w:fldSimple>` and complex fields — everything
    /// the writer regenerates around runs). `closes_after` = how many
    /// wrapper ENDS followed it there (a `<w:proofErr/>` right before a
    /// `</w:hyperlink>` is inside the link: it belongs to the run before
    /// it); `opens_before` = how many wrapper STARTS preceded it there
    /// (a bookmark right after `<w:hyperlink>` belongs to the run after
    /// it). Both 0 (the pre-#384 default) = between the ends and the
    /// starts. The writer re-emits the marker at the same slot among the
    /// boundaries it writes at that offset, clamped to what is there —
    /// so an edit that moved the marker or a wrapper can never make it
    /// cross one. The two ends of a source wrapper ([`MarkerRole::Open`] /
    /// [`MarkerRole::Close`]) have theirs too (issue #272): their ranges say
    /// what is around what, and the slot decides between two that cover the
    /// same text. Skipped when 0, so a pre-#384 snapshot encodes unchanged.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub closes_after: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub opens_before: u8,
    /// Issue #384 — `Some(name)` when the marker is the
    /// `<w:bookmarkStart/>` / `<w:bookmarkEnd/>` of a paragraph-scoped
    /// `_Toc*` bookmark the model owns ([`Paragraph::bookmarks`]). Like a
    /// comment anchor it is *verified*: replayed at its source position
    /// only while the paragraph still holds a bookmark of that name (the
    /// writer then does not wrap the content with it); otherwise dropped
    /// (a split's right half), and a bookmark with no carried end is
    /// closed at the paragraph end as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toc_bookmark: Option<String>,
    /// Issue #862 — on a content control's opener: the text the control
    /// showed as its placeholder before it was filled. Brought back when
    /// the control is emptied and the document names no placeholder part.
    /// Skipped when `None`, so an older snapshot encodes unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

/// Issue #384 — serde skip helper for [`SourceMarker`]'s slot counters.
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

impl SourceMarker {
    /// A [`MarkerRole::Verbatim`] marker.
    pub fn verbatim(at: u32, xml: Vec<u8>) -> Self {
        Self {
            at,
            xml,
            role: MarkerRole::Verbatim,
            comment: None,
            closes_after: 0,
            opens_before: 0,
            toc_bookmark: None,
            placeholder: None,
        }
    }

    /// Whether this is one whole `<w:r>`, or several.
    pub fn is_run(&self) -> bool {
        matches!(self.role, MarkerRole::Verbatim | MarkerRole::Content)
            && self.xml.starts_with(b"<w:r")
            && self
                .xml
                .get(4)
                .is_some_and(|c| *c == b'>' || c.is_ascii_whitespace())
    }

    /// Issue #1189 — whether a phonetic guide begins here.
    pub(crate) fn begins_a_guide(&self) -> bool {
        matches!(self.role, MarkerRole::Open { .. })
            && content_control::is_phonetic_guide(&self.xml)
    }

    /// Issue #450 — whether this [`MarkerRole::Inside`] is the start tag of a
    /// text element, not a whole element.
    pub fn starts_text(&self) -> bool {
        self.role == MarkerRole::Inside
            && self.xml.first() == Some(&b'<')
            && !self.xml[1..].contains(&b'<')
            && !self.xml.ends_with(b"/>")
    }
}

/// Issue #244 — how the writer treats a [`SourceMarker`].
///
/// - [`Self::Verbatim`]: positioned formatting-neutral markup (`proofErr`,
///   bookmarks, pretty-print whitespace). Written only while the
///   paragraph's offsets are in sync — a stale marker is dropped rather
///   than misplaced.
/// - [`Self::Content`]: unmodeled paragraph *content* kept whole, e.g. a
///   zero-result legacy form field (`FORMCHECKBOX` / `FORMDROPDOWN` — the
///   `fldChar begin … end` byte range, `<w:ffData>` included). PRD Tier 3:
///   never dropped — when the offsets go stale it is still written, at its
///   offset clamped to the text (a best-effort position beats losing the
///   control).
/// - [`Self::Open`] / [`Self::Close`] (issue #245): the two ends of an
///   unmodeled run-level WRAPPER around a text range — a `<w:sdt>` content
///   control. `xml` of the opener is `<w:sdt>…<w:sdtPr>…</w:sdtPr>
///   <w:sdtContent>`, of the closer `</w:sdtContent></w:sdt>`; `id` pairs
///   them. They travel with the text like any marker (an insertion at the
///   closer's offset lands INSIDE the control, as typing at the end of a
///   run continues it). The writer pairs them with a stack and keeps the
///   part well-formed whatever an edit did: an opener that lost its
///   closer (a split) closes with `close_xml` at the paragraph end, a
///   closer without an opener is skipped, and a range that would cross a
///   regenerated wrapper (hyperlink, revision, field) is widened to
///   enclose it. Tier 3 like [`Self::Content`].
/// - [`Self::Break`] (issue #871): the element the character AT the offset
///   was read from, kept when a save would spell it another way: a
///   `<w:br …/>` that says more than its kind (`w:clear`), a hyphen element
///   in a run that has literal hyphens too (issue #458). It belongs to that
///   character: it goes where the character goes, and with it.
/// - [`Self::Inside`] (issue #450): what a run holds behind its text up to
///   the offset. Either the start tag of a further `<w:t>`
///   ([`SourceMarker::starts_text`]: the text from here on is an element of
///   its own, with these attributes), or a child the model reads nothing
///   from (`<w:pgNum/>`, a `<w:lastRenderedPageBreak/>` in the middle of a
///   run). It belongs to the run that has text in front of it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub enum MarkerRole {
    #[default]
    Verbatim,
    Content,
    Break,
    Open {
        id: u32,
        #[serde(with = "serde_bytes")]
        close_xml: Vec<u8>,
    },
    Close {
        id: u32,
    },
    Inside,
}

impl MarkerRole {
    pub fn is_verbatim(&self) -> bool {
        matches!(self, Self::Verbatim)
    }

    /// `true` for markup that stands beside the runs, `false` for what
    /// belongs into one.
    pub fn stands_between_runs(&self) -> bool {
        !matches!(self, Self::Break | Self::Inside)
    }

    /// `true` for markup that must survive stale offsets.
    pub fn must_survive(&self) -> bool {
        match self {
            Self::Content | Self::Open { .. } | Self::Close { .. } => true,
            Self::Verbatim | Self::Break | Self::Inside => false,
        }
    }
}

/// Issue #243 — what a comment-anchor [`SourceMarker`] is.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommentAnchor {
    pub kind: CommentAnchorKind,
    /// The comment's `w:id`.
    pub id: u32,
}

/// Issue #243 — the three in-paragraph pieces of a comment's anchoring.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommentAnchorKind {
    /// `<w:commentRangeStart/>`.
    RangeStart,
    /// `<w:commentRangeEnd/>`.
    RangeEnd,
    /// The run holding `<w:commentReference/>`.
    Reference,
}

/// Issues #199 / #106 — attribute-level grab bag + in-paragraph source
/// markup of a paragraph read from a `.docx`. The element-level grab bags
/// of #84 ([`GrabBag`]) keep unmodeled `<w:pPr>` / `<w:rPr>` *children*;
/// this keeps what they cannot: the attributes of `<w:p>` / `<w:r>` /
/// `<w:t>`, the source `<w:pPr>` / `<w:rPr>` bytes (verified against the
/// model before reuse, which also keeps the unread attributes of modeled
/// children), the source run boundaries, and the in-paragraph markers.
/// A clean paragraph never consults it (its `source_xml` passthrough
/// wins); a regenerated one uses it to stay close to the source bytes.
///
/// `runs` / `markers` are byte-offset anchored and are remapped by the
/// paragraph edit primitives (`insert_text`, `delete_text`, `split_at`,
/// `concat`, inline-object splices). `text_len` is the paragraph text
/// length they were last synced to: an edit path that does not remap them
/// leaves it stale and the writer then ignores both (never misplaces them).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SourceMarkup {
    pub text_len: u32,
    /// `<w:p>` attributes, source order (`w14:paraId`, `w:rsidR`, …).
    pub attrs: Vec<SourceAttr>,
    pub ppr: Option<SourcePPr>,
    pub runs: Vec<SourceRun>,
    pub markers: Vec<SourceMarker>,
    /// Issue #306 — the start tags of its tracked changes that say more than
    /// the model holds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<SourceChange>,
}

/// Issue #306 — the start tag of a tracked change as the file spells it, for
/// what the model does not hold (`w16du:dateUtc`, `w:userId`, another order of
/// its attributes). Found by what the model does hold, so it goes only with
/// the change it was read from and with the pieces an edit cuts off that.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceChange {
    pub kind: RevisionKind,
    pub id: Option<u32>,
    pub author: String,
    pub date: String,
    /// `<w:ins w:id="7" …` without the `>` or `/>` that ends it.
    pub tag: String,
}

/// `<w:p>` attributes that identify ONE paragraph (unique per part). The
/// second half of a split never inherits them.
/// What the relationship id of a header or footer made here begins with: no id
/// of Word's does.
const OWN_HF_RID: &str = "ngeHf";

const PARAGRAPH_IDENTITY_ATTRS: [&str; 2] = ["w14:paraId", "w14:textId"];

/// `text_len` of a [`SourceMarkup`] whose offsets can no longer be trusted.
const STALE_TEXT_LEN: u32 = u32::MAX;

impl SourceMarkup {
    /// `true` while `runs` / `markers` are in sync with a paragraph text of
    /// `len` bytes.
    pub fn offsets_valid(&self, len: usize) -> bool {
        self.text_len as usize == len
    }

    /// `len` bytes were inserted at `off` into a text that was `old_len`
    /// bytes long. See [`SourceRun`] for the travel rule; markers at or
    /// after `off` slide right, but for a bookmark's end or start there
    /// (issue #866, [`bookmarks::make_room`]).
    pub fn note_insert(slot: &mut Option<Box<Self>>, old_len: u32, off: u32, len: u32) {
        let Some(m) = slot.as_deref_mut() else {
            return;
        };
        if len == 0 {
            return;
        }
        text_remap::debug_assert_in_step(m, old_len);
        if m.text_len != old_len {
            m.text_len = STALE_TEXT_LEN;
            return;
        }
        /* The run the insertion extends: the one ending at (or strictly
        containing) `off`; at the paragraph start, the first run. */
        let grow = m
            .runs
            .iter()
            .position(|r| r.start < off && off <= r.end)
            .or_else(|| {
                (off == 0)
                    .then(|| m.runs.iter().position(|r| r.start == 0))
                    .flatten()
            });
        for (i, r) in m.runs.iter_mut().enumerate() {
            if Some(i) == grow {
                r.end += len;
            } else if r.start >= off {
                r.start += len;
                r.end += len;
            }
        }
        /* Issue #862 — an empty content control takes the text in, one that
        cannot be typed into at its end stays in front of it. */
        let stay = content_control::markers_before_insertion(&m.markers, off);
        bookmarks::make_room(&mut m.markers, stay, off, len);
        m.text_len += len;
    }

    /// Bytes `[s, e)` were removed from a text that was `old_len` bytes
    /// long. Runs clip (a fully deleted one disappears); markers inside the
    /// gap collapse to `s`; a bookmark the gap covers whole goes with its
    /// text (issue #866).
    pub fn note_delete(slot: &mut Option<Box<Self>>, old_len: u32, s: u32, e: u32) {
        let Some(m) = slot.as_deref_mut() else {
            return;
        };
        if s >= e {
            return;
        }
        text_remap::debug_assert_in_step(m, old_len);
        if m.text_len != old_len {
            m.text_len = STALE_TEXT_LEN;
            return;
        }
        let gap = e - s;
        let map = |p: u32| -> u32 {
            if p <= s {
                p
            } else if p >= e {
                p - gap
            } else {
                s
            }
        };
        for r in &mut m.runs {
            r.start = map(r.start);
            r.end = map(r.end);
        }
        m.runs.retain(|r| r.start < r.end);
        m.drop_run_content(s, e);
        bookmarks::drop_emptied(&mut m.markers, s, e);
        /* Issue #862 — a content control removed with its surroundings. */
        content_control::drop_covered_wrappers(&mut m.markers, s, e);
        for mk in &mut m.markers {
            mk.at = map(mk.at);
        }
        m.text_len -= gap;
    }

    /// The characters `[s, e)` leave the text, and what their runs said
    /// about them goes too: the elements of breaks and hyphens (issue #871)
    /// and unread content between two of them (issue #450). Where a text
    /// element began, the text that is left still begins one.
    pub(crate) fn drop_run_content(&mut self, s: u32, e: u32) {
        self.markers.retain(|mk| match mk.role {
            MarkerRole::Break => mk.at < s || mk.at >= e,
            MarkerRole::Inside => mk.at <= s || mk.at >= e || mk.starts_text(),
            _ => true,
        });
    }

    /// Split for [`Paragraph::split_at`] at byte `at` of a text `old_len`
    /// bytes long. The left half keeps the paragraph identity
    /// (`w14:paraId` / `w14:textId`) unless all the text is in the right one;
    /// the other gets the remaining attributes (rsids) only. Where the
    /// markers go, and what becomes of a content control that is cut, is
    /// [`control_split::part`]'s to say.
    pub(crate) fn split_at(
        slot: &Option<Box<Self>>,
        old_len: u32,
        at: u32,
        cut: ControlCut,
    ) -> (Option<Box<Self>>, Option<Box<Self>>) {
        let Some(m) = slot.as_deref() else {
            return (None, None);
        };
        text_remap::debug_assert_in_step(m, old_len);
        let valid = m.text_len == old_len;
        let half = |text_len, keeps_identity: bool| Self {
            text_len,
            attrs: m
                .attrs
                .iter()
                .filter(|a| keeps_identity || !PARAGRAPH_IDENTITY_ATTRS.contains(&a.name.as_str()))
                .cloned()
                .collect(),
            ppr: m.ppr.clone(),
            changes: m.changes.clone(),
            ..Self::default()
        };
        let moves_down = at == 0 && old_len > 0;
        let mut left = half(at, !moves_down);
        let mut right = half(old_len - at, moves_down);
        if valid {
            for r in &m.runs {
                if r.start < at {
                    left.runs.push(SourceRun {
                        end: r.end.min(at),
                        ..r.clone()
                    });
                }
                if r.end > at {
                    right.runs.push(SourceRun {
                        start: r.start.max(at) - at,
                        end: r.end - at,
                        ..r.clone()
                    });
                }
            }
            (left.markers, right.markers) = control_split::part(&m.markers, at, cut);
        } else {
            /* Stale offsets: nothing offset-anchored can travel. */
            left.text_len = STALE_TEXT_LEN;
            right.text_len = STALE_TEXT_LEN;
        }
        (Some(Box::new(left)), Some(Box::new(right)))
    }

    /// Issue #865 — the text in front of `at` reads like the text behind it:
    /// it belongs to that text's source run rather than to runs of its own
    /// (unless one holds unmodeled content the other does not).
    pub(crate) fn join_run_at(&mut self, at: u32) {
        let Some(i) = self.runs.iter().position(|r| r.start == at) else {
            return;
        };
        let lead = &self.runs[i].lead;
        if self.runs[..i]
            .iter()
            .all(|r| r.lead.is_empty() || r.lead == *lead)
        {
            self.runs.drain(..i);
            self.runs[0].start = 0;
        }
    }

    /// Merge for [`Paragraph::concat`]: the head's attributes and `<w:pPr>`
    /// record survive (the head keeps its paragraph identity); the tail's
    /// runs and markers shift right by `head_len`. The two halves of a run a
    /// split cut are one again.
    pub fn concat(
        head: &Option<Box<Self>>,
        head_len: u32,
        tail: &Option<Box<Self>>,
        tail_len: u32,
    ) -> Option<Box<Self>> {
        if head.is_none() && tail.is_none() {
            return None;
        }
        let empty = Self::default();
        let h = head.as_deref().unwrap_or(&empty);
        let t = tail.as_deref().unwrap_or(&empty);
        if head.is_some() {
            text_remap::debug_assert_in_step(h, head_len);
        }
        if tail.is_some() {
            text_remap::debug_assert_in_step(t, tail_len);
        }
        let h_ok = head.is_none() || h.text_len == head_len;
        let t_ok = tail.is_none() || t.text_len == tail_len;
        let mut out = Self {
            text_len: head_len + tail_len,
            attrs: h.attrs.clone(),
            ppr: h.ppr.clone(),
            changes: h.changes.clone(),
            ..Self::default()
        };
        /* The halves of a paragraph that was split hold the same ones. */
        let known: std::collections::HashSet<&SourceChange> = h.changes.iter().collect();
        let new = t.changes.iter().filter(|c| !known.contains(c));
        out.changes.extend(new.cloned());
        if !(h_ok && t_ok) {
            out.text_len = STALE_TEXT_LEN;
            return Some(Box::new(out));
        }
        out.runs.extend(h.runs.iter().cloned());
        out.markers.extend(h.markers.iter().cloned());
        out.markers.extend(t.markers.iter().map(|mk| SourceMarker {
            at: mk.at + head_len,
            ..mk.clone()
        }));
        control_split::rejoin(&mut out.markers, h.markers.len(), head_len);
        let mut between = out
            .markers
            .iter()
            .filter(|mk| mk.role.stands_between_runs());
        let nothing_between = between.all(|mk| mk.at != head_len);
        for r in &t.runs {
            let r = SourceRun {
                start: r.start + head_len,
                end: r.end + head_len,
                ..r.clone()
            };
            let halved = |h: &&mut SourceRun| {
                nothing_between
                    && h.end == head_len
                    && r.start == head_len
                    && SourceRun {
                        start: h.start,
                        end: h.end,
                        ..r.clone()
                    } == **h
            };
            match out.runs.last_mut().filter(halved) {
                Some(h) => h.end = r.end,
                None => out.runs.push(r),
            }
        }
        Some(Box::new(out))
    }
}

/// Issue #120 — one piece of block-level (`<w:body>` / `<w:tc>` child)
/// markup that is not a paragraph or a table and that the typed model does
/// not represent: a `<w:bookmarkStart/>` between two paragraphs, a
/// `<w:sdt>` content-control envelope around a run of blocks, the
/// whitespace of a pretty-printed part. The reader attaches these to the
/// neighbouring block ([`BodyPassthrough`]) and the `.docx` writer
/// re-emits them verbatim around that block, clean or regenerated.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum BodyFragment {
    /// Self-contained markup emitted as-is (`<w:bookmarkStart …/>`, a
    /// `<w:sdt>` whose content holds no block, inter-block whitespace).
    Verbatim {
        #[serde(with = "serde_bytes")]
        xml: Vec<u8>,
    },
    /// Opens an envelope around this block and the ones that follow it
    /// up to the matching [`Self::Close`]: `open_xml` is everything from
    /// the container's start tag through the last byte before its first
    /// inner block (`<w:sdt><w:sdtPr>…</w:sdtPr><w:sdtContent>`),
    /// `close_xml` everything after its last inner block through its end
    /// tag (`</w:sdtContent></w:sdt>`). The writer keeps a stack, so an
    /// envelope whose other end was lost to an edit still closes
    /// (well-formedness is never at the mercy of an edit) and a closer
    /// without an opener is skipped.
    Open {
        id: u32,
        #[serde(with = "serde_bytes")]
        open_xml: Vec<u8>,
        #[serde(with = "serde_bytes")]
        close_xml: Vec<u8>,
    },
    /// Closes envelope `id` after this block.
    Close { id: u32 },
}

/// Issue #120 — the block-level passthrough markup that surrounds one
/// block: `before` is emitted ahead of the block's own XML, `after`
/// behind it, both in source order. Boxed behind an `Option` on
/// [`Paragraph`] / [`Table`] so the common case costs a pointer.
///
/// Travel rules mirror the paragraph mark: a split keeps `before` on the
/// left half and `after` on the right (the envelope keeps wrapping both),
/// a merge keeps the head's `before` and the tail's `after`, and of a
/// clipboard fragment only the content controls it holds whole go along
/// ([`control_copy`]).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct BodyPassthrough {
    pub before: Vec<BodyFragment>,
    pub after: Vec<BodyFragment>,
    /// Issue #862 — per content control opened in `before` (by envelope
    /// id): the placeholder text it showed before it was filled, see
    /// [`SourceMarker::placeholder`]. Skipped when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<(u32, String)>,
}

impl BodyPassthrough {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }

    /// Issue #862 — the kept placeholder text of envelope `id`.
    pub fn placeholder_of(&self, id: u32) -> Option<&str> {
        self.placeholders
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, t)| t.as_str())
    }

    /// Issue #862 — keep (or, `None`, forget) envelope `id`'s placeholder.
    pub fn set_placeholder(&mut self, id: u32, text: Option<String>) {
        self.placeholders.retain(|(i, _)| *i != id);
        if let Some(text) = text {
            self.placeholders.push((id, text));
        }
    }

    /// The `before` half only (for the left side of a split).
    pub fn before_only(this: &Option<Box<Self>>) -> Option<Box<Self>> {
        this.as_deref().filter(|b| !b.before.is_empty()).map(|b| {
            Box::new(Self {
                before: b.before.clone(),
                after: Vec::new(),
                placeholders: b.placeholders.clone(),
            })
        })
    }

    /// The `after` half only (for the right side of a split).
    pub fn after_only(this: &Option<Box<Self>>) -> Option<Box<Self>> {
        this.as_deref().filter(|b| !b.after.is_empty()).map(|b| {
            Box::new(Self {
                before: Vec::new(),
                after: b.after.clone(),
                placeholders: Vec::new(),
            })
        })
    }

    /// Both blocks' markup, for a merge: `before` = head's then tail's,
    /// `after` = head's then tail's. Markup that sat BETWEEN the two
    /// (a bookmark, an empty content control, a closer / opener pair)
    /// has no boundary to sit on any more and moves to the merged
    /// block's edges instead of being dropped — an envelope grows to
    /// cover the merge, it never loses its content control.
    pub fn merged(head: &Option<Box<Self>>, tail: &Option<Box<Self>>) -> Option<Box<Self>> {
        let mut before = head
            .as_deref()
            .map(|b| b.before.clone())
            .unwrap_or_default();
        before.extend(
            tail.as_deref()
                .map(|b| b.before.clone())
                .unwrap_or_default(),
        );
        let mut after = head.as_deref().map(|b| b.after.clone()).unwrap_or_default();
        after.extend(tail.as_deref().map(|b| b.after.clone()).unwrap_or_default());
        let placeholders = [head, tail]
            .into_iter()
            .filter_map(|b| b.as_deref())
            .flat_map(|b| b.placeholders.iter().cloned())
            .collect();
        (!before.is_empty() || !after.is_empty()).then(|| {
            Box::new(Self {
                before,
                after,
                placeholders,
            })
        })
    }
}

/// Issue #112 — the bytes of a source `word/document.xml` that surround
/// the block list: everything the writer used to synthesize and that
/// therefore drifted on every zero-edit resave (Word ends its XML
/// declaration with `\r\n`, declares `xmlns:wpc` before `xmlns:w`, …).
/// Captured by the `.docx` reader, re-emitted verbatim by every writer
/// path (the live editor saves from the tree alone); empty for an
/// engine-authored document, in which case the writer synthesizes the
/// stock header and footer exactly as before.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct DocumentEnvelope {
    /// Everything before the root start tag: BOM, XML declaration, the
    /// newline after it, comments.
    #[serde(with = "serde_bytes")]
    pub prolog: Vec<u8>,
    /// The root start tag itself (`<w:document …>`), attribute order and
    /// spelling intact. The writer adds any binding a regenerated element
    /// needs that the source root lacks (a picture pasted into a document
    /// whose root never declared `wp:`).
    #[serde(with = "serde_bytes")]
    pub root_tag: Vec<u8>,
    /// Bytes between the root start tag and the `<w:body>` start tag
    /// (whitespace in a pretty-printed part).
    #[serde(with = "serde_bytes")]
    pub root_to_body: Vec<u8>,
    /// The `<w:body …>` start tag.
    #[serde(with = "serde_bytes")]
    pub body_tag: Vec<u8>,
    /// Everything after the trailing body-level `<w:sectPr>` (or the last
    /// block when there is none): `</w:body>`, `</w:document>` and any
    /// whitespace around them, to EOF.
    #[serde(with = "serde_bytes")]
    pub tail: Vec<u8>,
}

impl DocumentEnvelope {
    /// `true` when the reader captured a usable envelope (root + body
    /// tags + tail); an engine-authored document has none.
    pub fn is_captured(&self) -> bool {
        !self.root_tag.is_empty() && !self.body_tag.is_empty() && !self.tail.is_empty()
    }
}

/// Inline style for a run of characters: font size, colour, the
/// bold / italic / underline / strikethrough flags, a background (highlight)
/// colour, and a font family. All are carried through layout and render.
///
/// Issues #359 / #104 / #249 / #852 — a run is formatted with ONE of two
/// property sets: the Latin slots (`font_size` = `<w:sz>`, …), or their
/// complex-script twins (`font_size_cs` = `<w:szCs>`, …) when it is marked
/// `<w:rtl/>` or `<w:cs/>` ([`Self::forces_complex_script`]). The twins
/// cascade independently, exactly like Word: under `<w:sz w:val="22"/>
/// <w:szCs w:val="28"/>` an unmarked run is 11 pt and a marked one 14 pt,
/// whatever script their letters are in.
/// Engine-authored formatting writes both slots
/// ([`Self::with_cs_twins`]) unless the caller names one.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SpanStyle {
    pub font_size: Option<f32>,
    /// Issue #359 — `<w:szCs>`: the complex-script twin of
    /// [`Self::font_size`], in points. Absent from snapshots while unset,
    /// so a document without complex-script sizes snapshots byte-for-byte
    /// as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size_cs: Option<f32>,
    /// `<w:color w:val>`; `auto` is [`text_ground::AUTOMATIC`]. What text is
    /// painted in is [`Self::resolve_color`]'s to say.
    pub color: Option<[u8; 4]>,
    pub bold: Option<bool>,
    /// Issue #104 — `<w:bCs>`: the complex-script twin of [`Self::bold`].
    /// Word bolds Arabic text by `bCs`, so un-bolding through the UI must
    /// clear it too. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold_cs: Option<bool>,
    pub italic: Option<bool>,
    /// Issue #104 — `<w:iCs>`: the complex-script twin of [`Self::italic`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic_cs: Option<bool>,
    pub underline: Option<UnderlineStyle>,
    pub strike: Option<bool>,
    /// `<w:shd>` of the run (`crate::text_ground`).
    pub bg_color: Option<[u8; 4]>,
    /// Issue #1060 — the rest of that `<w:shd>`; travels with the fill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_pattern: Option<Box<ShadingPattern>>,
    /// Issue #1026 — `<w:highlight>`, on top of [`Self::bg_color`]
    /// (`crate::text_ground`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<[u8; 4]>,
    pub font_family: Option<FontFamily>,
    /// Issue #249 — `<w:rFonts w:cs>`: the complex-script twin of
    /// [`Self::font_family`] (which holds `w:ascii` / `w:hAnsi`). Arabic
    /// documents name a Latin face and an Arabic face on the same run;
    /// folding them into one slot shaped the Arabic with the Latin face.
    /// The slot's theme binding (`w:cstheme`) rides
    /// [`Self::font_bindings`]`.cs` (issue #355).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family_cs: Option<FontFamily>,
    /// Issues #104 / #801 — the run's `<w:rStyle>` character-style id. The
    /// span holds the run's DIRECT formatting only: what the style gives the
    /// text is read from the document's table at every use
    /// ([`StyleCascade::text_style`], [`char_styles`]), so an edited style
    /// restyles its runs and a regenerated run writes `<w:rStyle>` instead of
    /// flattening the character style into direct formatting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub char_style: Option<String>,
    /// `<w:caps/>` — display every character of the run as its uppercase
    /// equivalent. Applied as a `to_uppercase` transform at shape time so
    /// glyph metrics + BiDi + line breaking all see the visible string.
    /// `caps` wins over `small_caps` when both are set (OOXML §17.3.2.7).
    pub caps: Option<bool>,
    /// `<w:smallCaps/>` — display lowercase characters as reduced-height
    /// uppercase glyphs while leaving originally-uppercase characters at
    /// full size. The engine's best-effort approximation uppercases the
    /// originally-lowercase substrings and shrinks their font_size to
    /// ~80% of the run's nominal size.
    pub small_caps: Option<bool>,
    /// Audit gap A.M1 — `<w:vertAlign w:val="superscript|subscript"/>`.
    /// `None` ⇒ baseline (the no-op default); explicit `Some(Baseline)`
    /// is preserved so a run-style override can defeat an inherited
    /// super/subscript from the style cascade.
    pub vert_align: Option<VertAlign>,
    /// Issue #857 — `<w:vanish/>`: hidden text. Folds like [`Self::bold`]
    /// (a style can hide text, an explicit OFF shows it again); what it
    /// hides, and from whom, is [`hidden_text`]'s business. Absent from
    /// snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vanish: Option<bool>,
    /// Issue #855 — character spacing, scale and position. Absent from
    /// snapshots while unset.
    #[serde(skip_serializing_if = "CharAdvanced::is_unset")]
    pub advanced: CharAdvanced,
    /// Issues #1208 / #912 — what is drawn at the letters: the colour of the
    /// line under them, a double line through them, a box, emphasis marks, the
    /// four old effects. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "LetterLook::is_unset")]
    pub letters: LetterLook,
    /// Issue #912 — kerning and ligatures, READ-ONLY like [`Self::lang`]
    /// (the elements ride the grab bag). Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Typography::is_unset")]
    pub typography: Typography,
    /// Issue #852 — `<w:rtl/>`: the run's text reads from right to left. It
    /// picks the property set the text is formatted with
    /// ([`Self::forces_complex_script`]) and the order it stands in on a
    /// mixed line (`text_pipeline::RunOrder`). Folds like [`Self::bold`],
    /// but for a CHARACTER style: Word ignores the element there
    /// ([`StyleCascade::text_style`]). What typed and pasted text says is
    /// decided by [`run_direction`]. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtl: Option<bool>,
    /// Audit gap A.M2 — verbatim font family name from `<w:rFonts w:ascii>`
    /// when the engine cannot resolve it to a loaded face. Round-tripped
    /// back into the writer so a save preserves the author's
    /// "Cambria" / "Times New Roman" / etc. even though we render with
    /// the fallback. `None` when the engine successfully resolves the
    /// name into [`font_family`].
    pub raw_font_family: Option<String>,
    /// Audit gap A.M2 — `<w:rFonts w:asciiTheme="…"/>` (and the
    /// per-script `hAnsiTheme` / `cstheme`). Round-tripped verbatim. Lost
    /// theme bindings break Word's "Update Style" — preserve at all
    /// costs even though our font picker ignores them.
    pub font_theme: Option<String>,
    /// Issue #84 — unmodeled `<w:rPr>` children captured verbatim by the
    /// `.docx` reader (see [`GrabBag`]). `None` for every engine-authored
    /// style and for runs whose `<w:rPr>` the model fully expresses.
    pub grab_bag: Option<Box<GrabBag>>,
    /// Issue #355 — this level's `<w:rFonts>` slot bindings (name vs
    /// theme reference per ascii / hAnsi / eastAsia / cs slot), what
    /// layout resolves theme fonts from ([`SpanStyle::resolve_font`]) and
    /// the writer re-emits the theme attributes from. Supersedes the
    /// single-slot [`Self::font_theme`] wherever it is set (`font_theme`
    /// is still read so older snapshots keep writing their binding).
    /// `None` for engine-authored styles; skipped when `None`, so their
    /// snapshot bytes are unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_bindings: Option<Box<RunFontBindings>>,
    /// Issue #355 — `<w:color w:themeColor w:themeTint w:themeShade>`:
    /// the theme colour layout paints with ([`SpanStyle::resolve_color`])
    /// in place of [`Self::color`] (the `w:val` producers cache), and the
    /// writer re-emits. Travels with `color`: a level that sets a colour
    /// replaces both. Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<Box<ThemeColorRef>>,
    /// Issue #326 — `<w:lang w:val w:eastAsia w:bidi>`: the language of the
    /// run's Latin text (which hyphenation patterns apply), its East Asian
    /// and its complex-script text.
    /// READ-ONLY, like `ParaProperties::outline_level`: the element rides
    /// the grab bag verbatim (`rpr_child_is_modeled` stays false) and the
    /// writer never regenerates it; this typed copy cascades docDefaults →
    /// styles → run attribute by attribute. Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<Box<Lang>>,
}

/// Issue #326 — the languages one `<w:lang>` names. Each attribute
/// cascades on its own ([`Lang::merged_with`]): a run naming only `w:val`
/// keeps the inherited `w:bidi`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct Lang {
    /// `w:val` — the language of Latin text (`en-US`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub val: Option<String>,
    /// `w:bidi` — the language of complex-script text (`ar-SA`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bidi: Option<String>,
    /// Issue #415 — `w:eastAsia`, the language of Chinese, Japanese and
    /// Korean text (`ja-JP`): which of a theme's fonts it shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub east_asia: Option<String>,
}

impl Lang {
    /// Issue #852 — complex-script text of this language is in Hebrew
    /// letters (Hebrew under its two codes, Yiddish).
    pub fn is_hebrew(&self) -> bool {
        self.bidi.as_deref().is_some_and(|tag| {
            let language = tag.split(['-', '_']).next().unwrap_or("");
            ["he", "iw", "yi"]
                .iter()
                .any(|code| language.eq_ignore_ascii_case(code))
        })
    }

    /// `patch`'s set attributes over `base`'s (`None` when neither names
    /// anything).
    pub fn merged_with(base: Option<Box<Lang>>, patch: Option<Box<Lang>>) -> Option<Box<Lang>> {
        let (base, patch) = (base.unwrap_or_default(), patch.unwrap_or_default());
        let out = Lang {
            val: patch.val.or(base.val),
            bidi: patch.bidi.or(base.bidi),
            east_asia: patch.east_asia.or(base.east_asia),
        };
        (out != Lang::default()).then(|| Box::new(out))
    }
}

impl SpanStyle {
    /// Issue #276 — this run's formatting as continued by text typed
    /// next to it: everything except revision records. A grab-bag
    /// `<w:rPrChange>` (a tracked formatting change) belongs to the text
    /// it was recorded on; copying it onto new text would forge a
    /// revision and duplicate its `w:id`. Of a paragraph mark's (issue #372)
    /// also not what makes that one mark a style separator.
    pub fn for_typing(&self) -> SpanStyle {
        let Some(bag) = self.grab_bag.as_deref() else {
            return self.clone();
        };
        let kept: Vec<Vec<u8>> = bag
            .fragments
            .iter()
            .filter(|f| !f.starts_with(b"<w:rPrChange") && !f.starts_with(b"<w:specVanish"))
            .cloned()
            .collect();
        if kept.len() == bag.fragments.len() {
            return self.clone();
        }
        SpanStyle {
            grab_bag: (!kept.is_empty()).then(|| Box::new(GrabBag { fragments: kept })),
            ..self.clone()
        }
    }

    /// Issue #359 — mirror every set Latin slot onto its unset
    /// complex-script twin: the "both slots" rule of engine-authored
    /// formatting (Word's ribbon size / bold / italic / font apply to both
    /// script classes). A twin the caller already set is kept.
    ///
    /// Issue #424 — the Latin family slot is `font_family` OR an
    /// unresolved `raw_font_family` ([`Self::names_latin_family`]): a raw
    /// name the engine could not model is still the family the caller
    /// picked, so the complex-script slot takes it too (written `w:cs`,
    /// laid out — substituted — per slot) instead of silently keeping
    /// its inherited theme face.
    pub fn with_cs_twins(mut self) -> SpanStyle {
        if self.font_size_cs.is_none() {
            self.font_size_cs = self.font_size;
        }
        if self.bold_cs.is_none() {
            self.bold_cs = self.bold;
        }
        if self.italic_cs.is_none() {
            self.italic_cs = self.italic;
        }
        if self.font_family_cs.is_none() {
            self.font_family_cs = self.font_family.clone().or_else(|| self.raw_family());
        }
        self
    }

    /// Issue #359 — the `cs_only` form of a formatting patch: every Latin
    /// slot moves onto its complex-script twin and the Latin slot is left
    /// unset, so applying the patch touches only complex-script text.
    ///
    /// Issue #424 — an unresolved `raw_font_family` is a Latin-slot name
    /// (`w:ascii` / `w:hAnsi`) like `font_family`: it moves to `w:cs`
    /// (as the verbatim-display [`FontFamily::Custom`] the reader would
    /// have built from `w:cs`), never stays behind to rename the Latin
    /// text.
    pub fn into_cs_only(mut self) -> SpanStyle {
        if let Some(size) = self.font_size.take() {
            self.font_size_cs = Some(size);
        }
        if let Some(bold) = self.bold.take() {
            self.bold_cs = Some(bold);
        }
        if let Some(italic) = self.italic.take() {
            self.italic_cs = Some(italic);
        }
        let raw = self.raw_family();
        self.raw_font_family = None;
        if let Some(family) = self.font_family.take().or(raw) {
            self.font_family_cs = Some(family);
        }
        self
    }

    /// Issue #424 — `true` when this level names the Latin family slot
    /// (`w:ascii` / `w:hAnsi`): a modeled `font_family` or a non-blank
    /// unresolved `raw_font_family`. The two fields are ONE slot — see
    /// [`Self::merged_with`].
    pub fn names_latin_family(&self) -> bool {
        self.font_family.is_some() || self.raw_family().is_some()
    }

    /// Issue #424 — `raw_font_family` as a family (verbatim display name);
    /// `None` when unset or blank.
    fn raw_family(&self) -> Option<FontFamily> {
        self.raw_font_family
            .as_deref()
            .and_then(FontFamily::from_display_name)
    }

    /// Issue #359 — `self` as complex-script text sees it: every Latin
    /// slot replaced by its complex-script twin (unset twin ⇒ unset, the
    /// caller's default applies — the twins never fall back on each
    /// other). The toolbar read-back uses it so a caret in Arabic text
    /// reports the size Word shows there. Issue #355 — the `cs` slot
    /// binding moves onto the Latin slots too, so resolving the view's
    /// Latin family ([`SpanStyle::resolve_font`]) answers what Arabic
    /// text resolves.
    pub fn complex_script_view(&self) -> SpanStyle {
        let font_bindings = self.font_bindings.as_deref().and_then(|b| {
            let view = RunFontBindings {
                ascii: b.cs.clone(),
                h_ansi: b.cs.clone(),
                east_asia: b.cs.clone(),
                cs: b.cs.clone(),
                hints_east_asia: false,
            };
            (!view.is_empty()).then(|| Box::new(view))
        });
        SpanStyle {
            font_size: self.font_size_cs,
            bold: self.bold_cs,
            italic: self.italic_cs,
            font_family: self.font_family_cs.clone(),
            raw_font_family: None,
            font_theme: None,
            font_bindings,
            ..self.clone()
        }
    }

    /// Issues #359 / #852 — whether the run's text is formatted with the
    /// complex-script twins: `<w:rtl/>` or `<w:cs/>` (which rides the grab
    /// bag) says so for EVERY character of the run, Latin digits and
    /// punctuation included (ECMA-376 Part 1 §17.3.2.7 / §17.3.2.30). And
    /// nothing else does: Word formats Arabic, Hebrew or Thai text in a run
    /// without either with the LATIN set (measured on its pages,
    /// 2026-12-24).
    pub fn forces_complex_script(&self) -> bool {
        self.rtl == Some(true)
            || GrabBag::fragments_of(&self.grab_bag)
                .iter()
                .any(|f| toggle_fragment_on(f, b"w:cs"))
    }

    /// Issue #852 — this style with the set its text shows in the Latin
    /// slots, where a reader looks: [`Self::complex_script_view`] of a run
    /// marked so ([`Self::forces_complex_script`]), itself otherwise.
    pub fn shown_set(self) -> SpanStyle {
        match self.forces_complex_script() {
            true => self.complex_script_view(),
            false => self,
        }
    }

    /// Issue #852 — how the run's text is ordered on a mixed line.
    pub fn run_order(&self) -> text_pipeline::RunOrder {
        use text_pipeline::RunOrder;
        match self.rtl {
            Some(true) if self.lang.as_deref().is_some_and(Lang::is_hebrew) => {
                RunOrder::RightToLeftHebrew
            }
            Some(true) => RunOrder::RightToLeft,
            _ => RunOrder::LeftToRight,
        }
    }

    /// Issue #852 — `<w:rtl/>` out of the grab bag and onto [`Self::rtl`]:
    /// where a snapshot from before the field holds it.
    pub fn lift_rtl(&mut self) {
        let Some(bag) = self.grab_bag.as_deref_mut() else {
            return;
        };
        let is_rtl = |f: &[u8]| {
            f.strip_prefix(b"<w:rtl")
                .and_then(|rest| rest.first())
                .is_some_and(|c| matches!(c, b'/' | b'>') || c.is_ascii_whitespace())
        };
        bag.fragments.retain(|f| {
            if is_rtl(f) {
                self.rtl = Some(toggle_fragment_on(f, b"w:rtl"));
            }
            !is_rtl(f)
        });
        if bag.is_empty() {
            self.grab_bag = None;
        }
    }

    /// Overlay `patch`'s set fields onto `self`.
    pub fn merged_with(self, patch: SpanStyle) -> SpanStyle {
        let recolors = patch.says_color();
        let bare_family = patch.font_bindings.is_none() && patch.names_latin_family();
        let font_theme = if bare_family && patch.font_theme.is_none() {
            None
        } else {
            patch.font_theme.or(self.font_theme)
        };
        /* Issues #355 / #249 / #424 / #415 — the families and what the
        slots say, slot by slot. */
        let fonts = font_slots::merge(
            font_slots::LevelFonts {
                family: self.font_family,
                raw: self.raw_font_family,
                bindings: self.font_bindings,
            },
            font_slots::LevelFonts {
                family: patch.font_family,
                raw: patch.raw_font_family,
                bindings: patch.font_bindings,
            },
            patch.font_family_cs.is_some(),
        );
        /* Issue #355 — a level that sets a colour (`<w:color>`, the colour
        picker) replaces the theme binding with its own (or none). */
        let color_theme = if recolors {
            patch.color_theme
        } else {
            self.color_theme
        };
        let (bg_color, bg_pattern) = shading::merged(
            (self.bg_color, self.bg_pattern),
            (patch.bg_color, patch.bg_pattern),
        );
        SpanStyle {
            font_size: patch.font_size.or(self.font_size),
            font_size_cs: patch.font_size_cs.or(self.font_size_cs),
            color: patch.color.or(self.color),
            bold: patch.bold.or(self.bold),
            bold_cs: patch.bold_cs.or(self.bold_cs),
            italic: patch.italic.or(self.italic),
            italic_cs: patch.italic_cs.or(self.italic_cs),
            underline: patch.underline.or(self.underline),
            strike: patch.strike.or(self.strike),
            bg_color,
            bg_pattern,
            highlight: patch.highlight.or(self.highlight),
            font_family: fonts.family,
            font_family_cs: patch.font_family_cs.or(self.font_family_cs),
            /* Issue #801 — an empty id in a patch says "in none". */
            char_style: SpanStyle::patched_char_style(self.char_style, patch.char_style),
            caps: patch.caps.or(self.caps),
            small_caps: patch.small_caps.or(self.small_caps),
            vert_align: patch.vert_align.or(self.vert_align),
            vanish: patch.vanish.or(self.vanish),
            advanced: self.advanced.merged_with(patch.advanced),
            letters: self.letters.merged_with(patch.letters),
            typography: self.typography.merged_with(patch.typography),
            rtl: patch.rtl.or(self.rtl),
            raw_font_family: fonts.raw,
            font_theme,
            /* Issue #84 — same "set field wins" rule as every slot above:
            a formatting patch (no bag) keeps the run's bag; a direct
            `<w:rPr>` folded onto a cascade baseline contributes its own. (A
            style carries one only when it comes from a `.doc`, for the
            writer: issue #1365.) */
            grab_bag: patch.grab_bag.or(self.grab_bag),
            font_bindings: fonts.bindings,
            color_theme,
            /* Issue #326 — attribute by attribute. */
            lang: Lang::merged_with(self.lang, patch.lang),
        }
    }
}

/// A styled byte range `[start, end)` within a paragraph.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct StyleRun {
    pub start: u32,
    pub end: u32,
    pub style: SpanStyle,
}

/// Phase 7 — one EMU is **1/914400 of an inch**. 914400 EMU = 1 in = 72 pt;
/// dividing by 12700 converts straight to PostScript points, which is the
/// layout unit at scale=1. The paginator then multiplies by `scale` for the
/// device-pixel canvas.
pub const EMU_PER_PT: i64 = 12700;

/// Convert EMUs to layout points (the engine's 1 pt/unit space).
pub fn emu_to_pt(emu: i64) -> f32 {
    (emu as f32) / (EMU_PER_PT as f32)
}

/// Kind of inline object anchored in a paragraph's text. Phase 7 ships
/// inline images; Phase 8a adds footnote references.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum InlineKind {
    /// `<w:drawing><wp:inline><a:graphic><pic:pic>` — a DrawingML picture.
    /// `rel_id` is the OOXML relationship id from the `<a:blip r:embed=...>`
    /// pointing to the `word/media/*` archive entry. `width_emu` /
    /// `height_emu` come from `<wp:extent cx="..." cy="..."/>`.
    ///
    /// Issue #188 — `rel_id` is scoped to the OPC part the picture lives
    /// in (`word/_rels/header1.xml.rels` and `document.xml.rels` may both
    /// declare `rId5` for different targets), so it is kept only as the
    /// part-local serialization id the writer re-emits as `r:embed`.
    /// `media_key` is the [`DocumentTree::media`] key the picture paints
    /// from: the reader resolves the rel against its own part's rels and
    /// stores the target part name (`word/media/image2.png`), so equal
    /// targets share one blob. `None` ⇒ `rel_id` doubles as the media key
    /// (engine-inserted pictures, pre-#188 snapshots). Read it through
    /// [`InlineKind::image_media_key`].
    ///
    /// Issue #191 — `framing` is the picture's crop, rotation and flips
    /// inside its frame. `width_emu` / `height_emu` stay the size of the
    /// UNROTATED frame; layout reserves [`ImageFraming::bounds`]. A resize
    /// changes the frame only, so crop and rotation survive it.
    Image {
        rel_id: String,
        width_emu: i64,
        height_emu: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media_key: Option<String>,
        #[serde(default, skip_serializing_if = "ImageFraming::is_identity")]
        framing: ImageFraming,
    },
    /// `<w:footnoteReference w:id="N"/>` — Phase 8a / issue #80. `id` is
    /// the OOXML footnote id (a key into
    /// [`DocumentTree::footnote_stories`]). The displayed number is NOT
    /// stored: [`DocumentTree::note_markers`] derives it in document
    /// order at layout time, so an inserted or deleted note renumbers
    /// every later reference for free. `custom_mark_follows` mirrors
    /// `w:customMarkFollows` — the author's own mark text follows in the
    /// next run and the auto-sequence skips this reference.
    FootnoteRef {
        id: u32,
        #[serde(default)]
        custom_mark_follows: bool,
    },
    /// `<w:endnoteReference w:id="N"/>` — issue #80 twin of
    /// [`Self::FootnoteRef`] keyed into [`DocumentTree::endnote_stories`].
    EndnoteRef {
        id: u32,
        #[serde(default)]
        custom_mark_follows: bool,
    },
    /// `<w:footnoteRef/>` / `<w:endnoteRef/>` — issue #80. The self-mark
    /// at the head of a note body: paints the note's own number and
    /// round-trips the element on a regenerated body. Only meaningful
    /// inside a [`NoteStory`]; body paragraphs never carry one.
    NoteSelfRef { kind: NoteKind },
    /// Issue #83 — a text box: a `<wps:wsp>` shape carrying a
    /// `<wps:txbx><w:txbxContent>` story (or its VML twin, a `<v:shape>`
    /// with a `<v:textbox>`). The shape extent is `width_emu` ×
    /// `height_emu` (`<wp:extent>`); placement rides the owning
    /// [`InlineObject::anchor`] exactly like a floating picture (`None` ⇒
    /// an in-line `<wp:inline>` box). The story is the body's own block
    /// model, so the story adapter, layout and the writer reuse every body
    /// code path — see [`TextBoxStory`].
    TextBox {
        width_emu: i64,
        height_emu: i64,
        story: Box<TextBoxStory>,
    },
    /// Issue #357 — `<w:sym w:font="Wingdings" w:char="F0FC"/>`: one glyph
    /// of a symbol font. `font` / `char` are the source attribute values,
    /// verbatim (the writer re-emits them); layout draws the character
    /// through its Unicode equivalent ([`run_content::symbol_char`]).
    Symbol { font: String, char: String },
    /// Issue #357 — `<w:ptab/>`: an absolute-position tab. The text that
    /// follows is aligned at a fixed position of the margins (or indents)
    /// whatever the paragraph's tab stops — Word's header / footer
    /// "left · centre · right" layout.
    PositionalTab {
        alignment: run_content::PTabAlignment,
        relative_to: run_content::PTabRelativeTo,
        leader: run_content::PTabLeader,
    },
    /// Issue #275 — a legacy form field with no text of its own: a check
    /// box or a drop-down list. The field's runs are
    /// [`InlineObject::source_xml`].
    FormField { field: form_field::FormField },
    /// Issue #858 — an Office Math formula (`<m:oMath>` /
    /// `<m:oMathPara>`): what layout typesets and a screen reader reads.
    /// The object's `source_xml` is the formula as the file spells it, and
    /// the only thing a save writes (see [`math`]). Shared, so a paragraph
    /// clone never copies the tree.
    Math {
        #[serde(with = "math::shared")]
        formula: std::sync::Arc<math::MathFormula>,
    },
    /// Issue #860 — a text watermark; it stands in a header and floats
    /// ([`InlineObject::anchor`]), behind the text of every page.
    Watermark(Box<watermark::Watermark>),
    /// Issue #860 — Word's horizontal line, as wide as its text line.
    HorizontalLine(horizontal_line::HorizontalLine),
}

impl InlineKind {
    /// Issue #188 — the [`DocumentTree::media`] key a picture paints
    /// from: its resolved `media_key`, else its `rel_id`. `None` for every
    /// non-picture kind.
    pub fn image_media_key(&self) -> Option<&str> {
        match self {
            InlineKind::Image {
                rel_id, media_key, ..
            } => Some(media_key.as_deref().unwrap_or(rel_id)),
            _ => None,
        }
    }
}

impl InlineObject {
    /// Every story the object holds: a text box's own, and the texts of the
    /// shapes a drawing paints (#856). A walk over text goes through here,
    /// never over the kind alone.
    pub fn stories(&self) -> impl Iterator<Item = &TextBoxStory> {
        let own = match &self.kind {
            InlineKind::TextBox { story, .. } => Some(story.as_ref()),
            _ => None,
        };
        let drawn = self.drawing.as_deref().into_iter();
        own.into_iter().chain(drawn.flat_map(|d| d.stories()))
    }

    /// [`Self::stories`], to change. A shared drawing is cloned first — only
    /// when one of its shapes carries text.
    pub fn stories_mut(&mut self) -> impl Iterator<Item = &mut TextBoxStory> {
        let own = match &mut self.kind {
            InlineKind::TextBox { story, .. } => Some(story.as_mut()),
            _ => None,
        };
        let drawn = self
            .drawing
            .as_mut()
            .filter(|d| d.stories().next().is_some())
            .map(std::sync::Arc::make_mut);
        own.into_iter()
            .chain(drawn.into_iter().flat_map(|d| d.stories_mut()))
    }
}

/// Issue #188 — visit every picture ([`InlineKind::Image`]) in `blocks`,
/// recursing into table cells (any depth) and text-box stories. The
/// callback gets the whole kind so it can read or rewrite `rel_id` /
/// `media_key` together.
pub fn for_each_image_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut InlineKind)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &mut p.inline_objects {
                    if let k @ InlineKind::Image { .. } = &mut io.kind {
                        f(k);
                    }
                    for story in io.stories_mut() {
                        for_each_image_mut(&mut story.body, f);
                    }
                }
            }
            Block::Table(t) => {
                for row in &mut t.rows {
                    for cell in &mut row.cells {
                        for_each_image_mut(&mut cell.blocks, f);
                    }
                }
            }
        }
    }
}

/// Issue #83 — vertical anchoring of a text box story inside the shape's
/// inset rect (`<wps:bodyPr anchor="t|ctr|b">`, VML `v-text-anchor`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextBoxVAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// Issue #83 — a shape outline (`<a:ln w="…"><a:solidFill>`): RGBA colour
/// plus stroke width in EMU.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct ShapeOutline {
    pub color: [u8; 4],
    pub width_emu: i64,
}

/// Issue #83 — the story + shape of one text box.
///
/// **Round-trip contract.** `source_xml` is the verbatim container the
/// shape was read from — `<mc:AlternateContent>` (DrawingML choice + VML
/// fallback), `<w:drawing>` or a bare VML `<w:pict>` — so everything this
/// model does not type (geometry presets, effects, `docPr`, the VML
/// duplicate) survives. `story_ranges` locate every `<w:txbxContent>`
/// element inside it (the choice AND the fallback: both carry the same
/// story). A clean box re-emits `source_xml` as-is; a `dirty` one splices
/// the regenerated story into each range. `host_range` locates the
/// container inside the HOST paragraph's `source_xml`, so an edit that
/// only touched the story keeps the host paragraph on its passthrough
/// bytes with just the container swapped (bounded drift). An
/// engine-authored box (`source_xml == None`) is synthesized from the
/// typed fields.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct TextBoxStory {
    /// The story blocks (`<w:txbxContent>` children).
    pub body: Vec<Block>,
    /// `<wps:bodyPr lIns tIns rIns bIns>` (EMU). Word's defaults are
    /// 0.1" left/right and 0.05" top/bottom.
    pub inset_left_emu: i64,
    pub inset_top_emu: i64,
    pub inset_right_emu: i64,
    pub inset_bottom_emu: i64,
    pub v_align: TextBoxVAlign,
    /// `<wps:spPr><a:solidFill>` — `None` ⇒ no fill (transparent).
    pub fill: Option<[u8; 4]>,
    /// `<wps:spPr><a:ln>` — `None` ⇒ no outline.
    pub outline: Option<ShapeOutline>,
    /// `<a:spAutoFit/>` — the shape is as high as its text (issue #163,
    /// [`InlineObject::fits_its_text`]). The height beside it in the model
    /// is the file's; the shown one is the layout's.
    pub auto_fit: bool,
    /// Verbatim source container (see the type docs).
    pub source_xml: Option<String>,
    /// Byte ranges `[start, end)` of every `<w:txbxContent>` element
    /// inside `source_xml`, in document order.
    pub story_ranges: Vec<(u32, u32)>,
    /// Byte range of the container inside the host paragraph's
    /// `source_xml`, when the host was read from a `.docx`.
    pub host_range: Option<(u32, u32)>,
    /// `true` once the engine mutated the story: the writer regenerates
    /// the `<w:txbxContent>` elements.
    pub dirty: bool,
    /// DrawingML text (`<a:p>`: SmartArt, a locked canvas): the paragraph
    /// styles and defaults of the document are not for it, so nothing
    /// cascades it again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unstyled: bool,
}

impl Default for TextBoxStory {
    fn default() -> Self {
        Self {
            body: vec![Block::Paragraph(Paragraph::default())],
            inset_left_emu: 91_440,
            inset_top_emu: 45_720,
            inset_right_emu: 91_440,
            inset_bottom_emu: 45_720,
            v_align: TextBoxVAlign::Top,
            fill: None,
            outline: None,
            auto_fit: false,
            source_xml: None,
            story_ranges: Vec::new(),
            host_range: None,
            dirty: false,
            unstyled: false,
        }
    }
}

/// Structural equality through the snapshot encoding: the block model
/// carries `f32` geometry and no `PartialEq` derive of its own, so two
/// stories compare equal exactly when they serialize identically (the
/// snapshot codec sorts maps, so equal states are byte-identical).
impl PartialEq for TextBoxStory {
    fn eq(&self, other: &Self) -> bool {
        match (msgpack::positional(self), msgpack::positional(other)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for TextBoxStory {}

impl TextBoxStory {
    /// A content hash over the snapshot encoding (deterministic: maps
    /// serialize sorted) — the layout cache key for the story.
    pub fn content_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        msgpack::positional(self).unwrap_or_default().hash(&mut h);
        h.finish()
    }
}

/// A non-text inline node anchored at a single byte offset in a paragraph.
/// The paragraph text carries one U+FFFC (OBJECT REPLACEMENT CHARACTER) at
/// `at`; layout looks the object up here when it sees the sentinel and
/// reserves the right physical size in the line.
///
/// Issue #69 — `anchor` distinguishes the two DrawingML placements: `None`
/// is `<wp:inline>` (the object flows with the text and reserves its own
/// width in the line); `Some` is `<wp:anchor>` (the object *floats*: it is
/// positioned on the page relative to a reference frame and reserves NO
/// width — the sentinel byte only records where in the run stream the
/// anchor lives, exactly as OOXML does). Keeping the anchor on the same
/// byte-anchored object means every offset-shifting edit path (insert,
/// delete, split, concat, clipboard) already carries floats correctly.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct InlineObject {
    pub at: u32,
    pub kind: InlineKind,
    /// Issue #69 — `Some` ⇒ the object is a floating (`<wp:anchor>`)
    /// object; `None` ⇒ in-line (`<wp:inline>`). Boxed — floats are rare
    /// and `Paragraph` clones constantly. `#[serde(default)]` keeps the
    /// pre-#69 snapshot envelope (format version 1) readable.
    #[serde(default)]
    pub anchor: Option<Box<FloatAnchor>>,
    /// Issue #119 — the run-level source element this object was read
    /// from, verbatim: the whole `<w:drawing>`, `<mc:AlternateContent>`
    /// (DrawingML choice + VML fallback), `<w:pict>` or `<w:object>`.
    /// The `.docx` writer re-emits it byte-for-byte while it still
    /// describes the object (same picture, extent, framing and anchor —
    /// verified against a re-scan at write time). Issue #191 — of a resized
    /// or dragged picture only the numbers that changed are re-written in it;
    /// an edit that cannot be expressed that way (another wrap mode)
    /// regenerates the element from the typed fields. It is the ONLY
    /// representation of a text box, shape, chart, SmartArt or OLE object
    /// (`InlineKind::Image` with an empty `rel_id`): the extent is
    /// modeled so layout reserves the box, the content is not (text
    /// boxes are issue #83), and such an object is always written from
    /// these bytes. `None` for engine-authored objects.
    #[serde(default, with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
    /// Issue #856 — what the object LOOKS like when it is no picture: the
    /// shapes read from [`Self::source_xml`] (`drawing`'s module docs).
    /// `None` for a picture, a note mark, a plain rectangular text box
    /// (its story's fill and outline say it all) and an object from before
    /// the shapes were read. Shared: a paragraph clones on every edit.
    #[serde(
        default,
        with = "drawing::arc_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub drawing: Option<std::sync::Arc<drawing::Drawing>>,
    /// Issue #1338 — how a PICTURE is shown, read from its `<pic:spPr>`: the
    /// outline it is cut to, what lies behind it, its border and its shadow. Its
    /// frame says nothing: size, crop and turn are the picture's own
    /// ([`InlineKind::Image`]). `None` for a plain picture and for every other
    /// object. A read-only view like [`Self::drawing`]: a save writes
    /// [`Self::source_xml`].
    #[serde(
        default,
        with = "drawing::arc_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub look: Option<std::sync::Arc<drawing::Shape>>,
}

impl InlineObject {
    /// `true` for a `<wp:anchor>`-placed (floating) object.
    pub fn is_floating(&self) -> bool {
        self.anchor.is_some()
    }

    /// Issue #225 — what stands for a picture that is only linked, in words:
    /// "Linked picture: photo.png". `None` for any other object.
    pub fn external_picture(&self) -> Option<String> {
        let drawing = self.drawing.as_deref()?;
        let linked = drawing.unsupported == Some(drawing::UnsupportedDrawing::LinkedPicture);
        linked.then(|| drawing.label()).flatten()
    }
}

/// Issue #165 — the unescaped value of attribute `key` in a start tag
/// (`"` or `'` quoted); `None` when absent or blank.
fn xml_attr(tag: &str, key: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut from = 0;
    while let Some(rel) = tag[from..].find(key) {
        let at = from + rel;
        from = at + key.len();
        let preceded = at > 0 && bytes[at - 1].is_ascii_whitespace();
        let rest = tag[from..].trim_start();
        if !preceded || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let body = &rest[1..];
        let value = &body[..body.find(quote)?];
        let value = xml_unescape(value);
        let value = value.trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

/// The five predefined XML entities plus numeric character references.
fn xml_unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let ent = &tail[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Issue #69 — horizontal reference frame of a floating object
/// (`<wp:positionH relativeFrom="…">`, ECMA-376 §20.4.3.4 `ST_RelFromH`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HRelativeFrom {
    /// The anchor character's left edge.
    Character,
    /// The text column the anchor paragraph flows in (the whole content
    /// area in single-column sections). Word's default.
    #[default]
    Column,
    /// The inside margin (left on odd pages, right on even).
    InsideMargin,
    LeftMargin,
    /// The content area between the left and right margins.
    Margin,
    /// The outside margin (right on odd pages, left on even).
    OutsideMargin,
    /// The physical page edge.
    Page,
    RightMargin,
}

/// Issue #69 — vertical reference frame of a floating object
/// (`<wp:positionV relativeFrom="…">`, ECMA-376 §20.4.3.5 `ST_RelFromV`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VRelativeFrom {
    BottomMargin,
    InsideMargin,
    /// The line the anchor character sits on.
    Line,
    /// The content area between the top and bottom margins.
    Margin,
    OutsideMargin,
    Page,
    /// The top of the anchor paragraph. Word's default.
    #[default]
    Paragraph,
    TopMargin,
}

/// Issue #69 — `<wp:align>` values. `Left` / `Right` are horizontal-only,
/// `Top` / `Bottom` vertical-only; `Center` / `Inside` / `Outside` apply
/// to both axes (ECMA-376 `ST_AlignH` / `ST_AlignV`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatAlign {
    Left,
    Right,
    Center,
    Inside,
    Outside,
    Top,
    Bottom,
}

/// Issue #69 — how a floating object is placed along one axis inside its
/// reference frame: a fixed EMU offset (`<wp:posOffset>`), an alignment
/// keyword (`<wp:align>`), or a percentage of the frame's extent
/// (`<wp14:pctPosHOffset>` / `<wp14:pctPosVOffset>`, thousandths of a
/// percent — `50000` ⇒ 50 %).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatOffset {
    Emu(i64),
    Align(FloatAlign),
    PercentMilli(i32),
}

impl Default for FloatOffset {
    fn default() -> Self {
        FloatOffset::Emu(0)
    }
}

/// Issue #69 — one positioning axis (`<wp:positionH>` / `<wp:positionV>`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct HPosition {
    pub relative_from: HRelativeFrom,
    pub offset: FloatOffset,
}

/// Issue #69 — the vertical twin of [`HPosition`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(default)]
pub struct VPosition {
    pub relative_from: VRelativeFrom,
    pub offset: FloatOffset,
}

/// Issue #69 / #82 — the text-wrap mode a floating object declares
/// (`<wp:wrapNone>`, `<wp:wrapSquare>`, `<wp:wrapTight>`,
/// `<wp:wrapThrough>`, `<wp:wrapTopAndBottom>`). `None` is "behind text"
/// or "in front of text" depending on [`FloatAnchor::behind_doc`]; every
/// other mode cuts the lines it overlaps (layout `crate::wrap`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WrapKind {
    #[default]
    None,
    Square,
    Tight,
    Through,
    TopAndBottom,
}

/// Issue #82 — which side(s) of a square / tight / through object text
/// may flow on (`wrapText`, ECMA-376 §20.4.3.7 `ST_WrapText`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WrapText {
    #[default]
    BothSides,
    Left,
    Right,
    Largest,
}

/// Issue #69 — the `<wp:anchor>` placement of a floating object. Mirrors
/// ECMA-376 §20.4.2.3 `CT_Anchor`: the two positioning axes, the
/// `simplePos` escape hatch, the z-order + layering flags, the wrap
/// distances, and the declared wrap mode. Unmodeled children that the
/// writer cannot regenerate from the typed fields (`<wp:docPr>` and the
/// wrap element, which may carry a `<wp:wrapPolygon>`) ride verbatim so a
/// regenerated paragraph stays byte-faithful to the source.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct FloatAnchor {
    pub position_h: HPosition,
    pub position_v: VPosition,
    /// `simplePos="1"` — ignore both axes and place the object at
    /// `simple_pos_{x,y}_emu` from the page's top-left corner.
    pub simple_pos: bool,
    pub simple_pos_x_emu: i64,
    pub simple_pos_y_emu: i64,
    /// `relativeHeight` — z-order among floating objects (higher paints
    /// later, i.e. on top).
    pub relative_height: u32,
    /// `behindDoc="1"` — paint under the text instead of over it.
    pub behind_doc: bool,
    /// `locked="1"` — the anchor may not move to another paragraph.
    pub locked: bool,
    /// `layoutInCell="1"` — inside a table cell, position relative to the
    /// cell rather than the page.
    pub layout_in_cell: bool,
    /// `allowOverlap="1"` — may overlap other floating objects.
    pub allow_overlap: bool,
    /// `hidden="1"` — not painted.
    pub hidden: bool,
    /// `distT` / `distB` / `distL` / `distR` — wrap distances (EMU).
    pub dist_top_emu: i64,
    pub dist_bottom_emu: i64,
    pub dist_left_emu: i64,
    pub dist_right_emu: i64,
    /// Declared wrap mode (issue #82 — layout cuts text around it).
    pub wrap: WrapKind,
    /// Issue #82 — `wrapText` of a square / tight / through wrap element.
    pub wrap_text: WrapText,
    /// Issue #82 — the `<wp:wrapPolygon>` of a tight / through wrap, in
    /// Word's 21600-unit shape space (`(21600, 21600)` is the object's
    /// bottom-right corner), `<wp:start>` first. `None` when the element
    /// carried no polygon (layout falls back to the bounding box).
    pub wrap_polygon: Option<Vec<(i64, i64)>>,
    /// Verbatim source bytes of the wrap element (`<wp:wrapSquare …/>`,
    /// `<wp:wrapTight>…<wp:wrapPolygon>…</wp:wrapTight>`) for
    /// byte-faithful regeneration. `None` for engine-authored anchors —
    /// the writer synthesizes the element from `wrap`.
    pub wrap_xml: Option<String>,
    /// Verbatim `<wp:docPr …/>` (id / name / descr / hyperlink children).
    /// `None` ⇒ the writer synthesizes a stock one.
    pub doc_pr_xml: Option<String>,
}

impl Default for FloatAnchor {
    /// Word's stock "In Front of Text" anchor: column-relative X, paragraph-
    /// relative Y, zero offsets, topmost z-order, overlap allowed.
    fn default() -> Self {
        Self {
            position_h: HPosition::default(),
            position_v: VPosition::default(),
            simple_pos: false,
            simple_pos_x_emu: 0,
            simple_pos_y_emu: 0,
            relative_height: 251_658_240,
            behind_doc: false,
            locked: false,
            layout_in_cell: true,
            allow_overlap: true,
            hidden: false,
            dist_top_emu: 0,
            dist_bottom_emu: 0,
            dist_left_emu: 0,
            dist_right_emu: 0,
            wrap: WrapKind::None,
            wrap_text: WrapText::BothSides,
            wrap_polygon: None,
            wrap_xml: None,
            doc_pr_xml: None,
        }
    }
}

/// A hyperlink overlay on a contiguous byte range of a paragraph. Display
/// styling (blue + underline if no explicit `<w:rPr>`) is applied at layout
/// time; clicks are out of scope for Phase 7 (the model is read-only).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Hyperlink {
    pub start: u32,
    pub end: u32,
    /// External URL (`Target` from the `r:id`'s rel entry), or `#name`
    /// for an internal bookmark anchor (`<w:hyperlink w:anchor>`, issue
    /// #81).
    pub target: String,
    /// Issue #242 — the source `<w:hyperlink>` attributes, source order
    /// (`r:id`, `w:history`, `w:tooltip`, `w:anchor`, `w:tgtFrame`, …),
    /// re-emitted when the paragraph regenerates. The writer keeps the
    /// source `r:id` only while the package's rels part still maps it to
    /// `target` (a *verified* id — two links to one URL keep their own
    /// rows) and re-resolves it otherwise; an internal `target` re-derives
    /// `w:anchor`. Empty for an engine-authored link.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<SourceAttr>,
    /// Issue #894 — the link of the picture, shape or chart whose sentinel
    /// this range is, written inside the drawing (`<a:hlinkClick>` of its
    /// `<wp:docPr>`, whose attributes `attrs` holds) and not as an element
    /// around its run. The object's own bytes hold it too
    /// ([`InlineObject::own_link`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_drawing: bool,
}

/// Phase 2 audit (gap D.1) — complex field overlay on a paragraph byte
/// range. The cached display text lives in the paragraph's `text` field
/// at `[start, end)`; `instruction` is the OOXML field code (`PAGE`,
/// `NUMPAGES`, `DATE`, `TIME`, etc.) lifted verbatim from the
/// `<w:instrText>` element(s) between the field's `begin` and
/// `separate` fldChars.
///
/// Evaluation lives at paginate / paint time, not parse time: a `PAGE`
/// field's actual page number is not knowable until the containing
/// paragraph has been placed on a page. The reader preserves whatever
/// cached value the source `.docx` shipped (Word stamps the
/// last-rendered value as the cached text); the paginator overrides it
/// with the live value before flushing each page via [`Field::evaluate`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Byte offset where the cached display text starts (inclusive).
    pub start: u32,
    /// One past the end of the cached display text.
    pub end: u32,
    /// Field code — the unparsed `<w:instrText>` content. Trimmed of
    /// surrounding whitespace; switches like `\* MERGEFORMAT` are
    /// preserved (the evaluator parses the leading keyword).
    pub instruction: String,
    /// Issue #81 — `Some` when this overlay is one END of a field whose
    /// result runs across several paragraphs (a TOC). See [`FieldSpan`].
    /// `None` = the ordinary paragraph-local field (#43 / #77).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<FieldSpan>,
    /// Issue #246 — the field's source markup, for a field read from
    /// `.docx`; `None` for an engine-authored one. Skipped when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Box<FieldSource>>,
}

/// Issue #246 — how a field read from `.docx` was spelled, so a
/// regenerated paragraph writes it back in the SAME form: a
/// `<w:fldSimple>` stays simple (instead of growing into a
/// `fldChar begin / instrText / separate … end` complex field), and a
/// complex field keeps its source prologue — the begin run with its
/// `<w:ffData>` (a `FORMTEXT` with a result), rsids, the instruction runs
/// with their spacing — and its end run.
///
/// `instruction` is what the bytes say, the field's own one what they have to
/// say: the writer puts the letters that differ into them (issue #274). The
/// result runs in between always regenerate from the text.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct FieldSource {
    /// The (trimmed) instruction the bytes produced.
    pub instruction: String,
    /// `<w:fldSimple …>` start tag, or the complex field's runs from the
    /// begin `fldChar` through the `separate` one.
    #[serde(with = "serde_bytes")]
    pub open: Vec<u8>,
    /// `</w:fldSimple>`, or the complex field's end-`fldChar` run.
    #[serde(with = "serde_bytes")]
    pub close: Vec<u8>,
    /// Issue #1205 — `w:fldLock`: [`Field::is_locked`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Issue #1132 — [`Field::is_by_hand`]. No file says it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
}

impl FieldSource {
    /// What a field without a source form keeps of its file: that it is
    /// `locked`, if it is.
    pub fn of_lock(locked: bool) -> Option<Box<Self>> {
        locked.then(|| {
            Box::new(Self {
                locked,
                ..Self::default()
            })
        })
    }

    /// The source bytes still spell `instruction`.
    pub fn is_current(&self, instruction: &str) -> bool {
        self.instruction == instruction
    }
}

/// Issue #81 — the multi-paragraph field representation. OOXML lets a
/// complex field's result run across paragraphs (Word writes a TOC as
/// `begin` + instruction + `separate` in the FIRST entry paragraph and
/// `end` in the LAST); the engine models it as a matched pair of
/// overlays on sibling top-level body paragraphs:
///
/// - [`FieldSpan::Head`] on the first paragraph: `start` is the `begin`
///   offset, `end` is that paragraph's text length, `instruction` is
///   the field code.
/// - [`FieldSpan::Tail`] on the last paragraph: `start` is 0, `end` is
///   the `end` offset (may be 0 — Word often closes a TOC in an empty
///   paragraph), `instruction` is empty.
///
/// Every paragraph between them belongs to the result. The pair is
/// matched by document order (a Head claims the NEXT Tail among the
/// following siblings), so structural edits inside the result (Enter,
/// merges) keep the region intact without any index side table; an
/// orphan end degrades to a one-paragraph region, never to data loss.
/// Span overlays are NOT caret-atomic (Word lets you edit TOC text).
/// Several ends at one place stand in [`Paragraph::fields`] in the order they
/// are read ([`Paragraph::field_ends`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldSpan {
    Head,
    Tail,
}

impl Field {
    /// `true` for a paragraph-local field (the caret-atomic kind).
    pub fn is_local(&self) -> bool {
        self.span.is_none()
    }

    /// Issue #1205 — somebody locked it (Ctrl+F11 in Word): it goes on
    /// showing the result it has, on the page, in the file and after F9
    /// (ECMA-376 §17.16.18). Who works out a value asks
    /// [`Paragraph::live_fields`].
    pub fn is_locked(&self) -> bool {
        self.source.as_deref().is_some_and(|s| s.locked)
    }

    /// Extract the leading keyword from `instruction` — the part Word
    /// uses to dispatch field types. `"PAGE \* MERGEFORMAT"` → `"PAGE"`;
    /// `"DATE"` → `"DATE"`. Returns an uppercase owned `String` so
    /// callers can `match` on it without re-allocating.
    pub fn keyword(&self) -> String {
        self.instruction
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase()
    }

    /// Compute the live display string for this field given the page
    /// context. Returns `None` for instructions the engine does not
    /// evaluate (the renderer keeps the cached text in that case).
    /// `current_page` and `total_pages` are 1-based.
    pub fn evaluate(&self, current_page: u32, total_pages: u32) -> Option<String> {
        /* Issue #77 — page-only shim over the environment evaluator in
        `fields.rs`; every kind resolves through `evaluate_in`. */
        let current = (current_page, current_page.to_string());
        let env = FieldEnv::default().with_page(Some(current), Some(total_pages));
        match self.typed() {
            TypedField::Page { .. } | TypedField::NumPages { .. } => self.evaluate_in(&env),
            _ => None,
        }
    }

    /// Issue #43 — the `\@ "…"` date-picture switch, or `None` when the
    /// instruction carries none (the evaluator then uses the Word
    /// en-default `M/d/yyyy`).
    pub fn date_picture(&self) -> Option<String> {
        let ins = &self.instruction;
        let at = ins.find("\\@")?;
        let rest = ins[at + 2..].trim_start();
        if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"')?;
            Some(stripped[..end].to_string())
        } else {
            /* Unquoted picture — runs to the next switch or the end. */
            let tok = rest.split_whitespace().next()?;
            (!tok.starts_with('\\')).then(|| tok.to_string())
        }
    }
}

/// Phase 8b — kind of tracked-change revision.
///
/// - `Insert` — `<w:ins>` wraps text that a reviewer added.
/// - `Delete` — `<w:del>` wraps text that the original document carried
///   but a reviewer marked for removal. The deleted text rides in the
///   paragraph's `text` field alongside live content; the renderer
///   applies markup styling.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RevisionKind {
    Insert,
    Delete,
    /// Sprint 14 (#14) — `<w:rPrChange>` tracked formatting change.
    /// The original `SpanStyle` (pre-mutation) lives on
    /// [`Revision::prev_attrs`] so accept/reject can restore it.
    /// Payload-free here to keep `RevisionKind: Copy`, which a dozen
    /// existing match sites rely on.
    FormatChange,
    /// Issue #247 — `<w:moveFrom>`: the SOURCE side of a tracked move.
    /// Text semantics are a deletion's (accept drops it, reject keeps
    /// it); the reviewer sees it as moved-away text. The source spells
    /// it with `<w:t>` (not `<w:delText>`). The pairing with its
    /// destination rides [`Revision::move_name`].
    MoveFrom,
    /// Issue #247 — `<w:moveTo>`: the DESTINATION side of a tracked
    /// move. Text semantics are an insertion's (accept keeps it, reject
    /// drops it).
    MoveTo,
}

impl RevisionKind {
    /// Issue #247 — `true` when ACCEPTING this revision removes its
    /// text (`Delete`, `MoveFrom`).
    pub fn removes_on_accept(self) -> bool {
        matches!(self, Self::Delete | Self::MoveFrom)
    }

    /// Issue #247 — `true` when REJECTING this revision removes its
    /// text (`Insert`, `MoveTo`).
    pub fn removes_on_reject(self) -> bool {
        matches!(self, Self::Insert | Self::MoveTo)
    }

    /// Issue #247 — `true` for the kinds that wrap runs in the source
    /// (`<w:ins>` / `<w:del>` / `<w:moveFrom>` / `<w:moveTo>`);
    /// `FormatChange` rides the run's `<w:rPr>` instead.
    pub fn wraps_text(self) -> bool {
        !matches!(self, Self::FormatChange)
    }

    /// Issue #247 — the text is removed by exactly one of accept /
    /// reject: `accept == true` asks for the accept outcome.
    pub fn removes_text(self, accept: bool) -> bool {
        if accept {
            self.removes_on_accept()
        } else {
            self.removes_on_reject()
        }
    }
}

/// Phase 8b — one `<w:ins>` / `<w:del>` / `<w:rPrChange>` overlay on a
/// paragraph's byte range. `author` + `date` carry the OOXML
/// `w:author` / `w:date` attributes so the TS shell can surface them
/// on hover. `id` carries the `w:id` attribute Word's accept/reject
/// UI uses to address an individual change; `None` for revisions the
/// engine synthesised (writer assigns a fresh sequential id at
/// emission time) or for source files that omit the attribute.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Revision {
    pub start: u32,
    pub end: u32,
    pub kind: RevisionKind,
    pub author: String,
    pub date: String,
    pub id: Option<u32>,
    /// Sprint 14 (#14) — pre-mutation `SpanStyle` snapshot for a
    /// `RevisionKind::FormatChange` so reject can restore the
    /// original look. `None` for `Insert` / `Delete` revisions where
    /// the attribute is irrelevant.
    pub prev_attrs: Option<SpanStyle>,
    /// Issue #247 — for a `MoveFrom` / `MoveTo` revision, the `w:name`
    /// of the enclosing `<w:moveFromRangeStart>` / `<w:moveToRangeStart>`
    /// (the pair's shared name links a move's two halves). `None` for
    /// every other kind and for a move read outside a named range. The
    /// range markers themselves ride the paragraph's source markup as
    /// positioned verbatim markers. Skipped when `None`, so a pre-#247
    /// snapshot encodes unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_name: Option<String>,
}

/// Phase 7 — a media blob stashed for the renderer to decode.
///
/// `content_type` is the MIME type the OOXML rels claimed (`image/png`,
/// `image/jpeg`, ...). The bytes are the raw archive entry contents — no
/// re-encoding, so format round-trips byte-identical through the writer
/// (writer-side media emission is a follow-up sprint).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ImageBlob {
    pub content_type: String,
    pub data: media::SharedBytes,
}

/// Paragraph text alignment (Backlog #9). `Start` / `End` are
/// writing-direction-relative — they resolve against the base direction at
/// layout time; the others are absolute. Mirrors
/// `text_pipeline::Alignment`; kept here so the pure document model carries no
/// dependency on the text-shaping crate.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Start,
    End,
    Center,
    /// `w:jc="both"`: from margin to margin, by the spaces.
    Justify,
    /// Issue #1271 — `distribute`: the last line as well.
    Distribute,
    /// Issue #1271 — `lowKashida`, `mediumKashida`, `highKashida`: from margin
    /// to margin, by drawing Arabic letters out.
    LowKashida,
    MediumKashida,
    HighKashida,
}

/// Paragraph indentation. OOXML carries these as twips (1/1440 inch); the
/// engine stores them in the same unit and converts to layout pixels at
/// `engine-wasm` boundary so the pure document model has no float-DPI
/// dependency. `first_line` and `hanging` are mutually exclusive in OOXML;
/// the reader sets the matching field and zeroes the other.
///
/// Issue #819 — the attributes cascade one by one (§17.3.1.12: an omitted
/// one keeps what the level below set; `firstLine` / `hanging` are ONE, the
/// first line's offset), and an explicit zero is a value: set them through
/// [`Self::set_start`] / [`Self::set_end`] / [`Self::set_first_line`] /
/// [`Self::set_hanging`], ask [`Self::names_start`] & co., fold with
/// [`Self::over`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Indent {
    pub start_twips: i32,
    pub end_twips: i32,
    pub first_line_twips: i32,
    pub hanging_twips: i32,
    /// The parts set to ZERO on purpose (see [`IndentZero`]). Not
    /// serialized when default.
    #[serde(skip_serializing_if = "IndentZero::is_default")]
    pub zero: IndentZero,
}

/// Issue #819 — which parts of an [`Indent`] its level sets to zero
/// explicitly (`<w:ind w:left="0"/>`), as [`SpacingZero`] does for the
/// paragraph spacing: a flat `0` also means "this level says nothing".
/// Read only where the value beside it is 0.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct IndentZero {
    pub start: bool,
    pub end: bool,
    /// `w:firstLine="0"` / `w:hanging="0"`: no first-line offset.
    pub first_line: bool,
}

impl IndentZero {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The sides an indent command sets, in points; `None` leaves that side of
/// every paragraph as it is. `first_line_pt < 0` is a hanging indent.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IndentPatch {
    pub start_pt: Option<f32>,
    pub end_pt: Option<f32>,
    pub first_line_pt: Option<f32>,
}

impl Indent {
    pub fn set_start(&mut self, twips: i32) {
        self.start_twips = twips;
        self.zero.start = twips == 0;
    }

    pub fn set_end(&mut self, twips: i32) {
        self.end_twips = twips;
        self.zero.end = twips == 0;
    }

    /// The first line starts `twips` further in (clears a hanging indent).
    pub fn set_first_line(&mut self, twips: i32) {
        self.first_line_twips = twips;
        self.hanging_twips = 0;
        self.zero.first_line = twips == 0;
    }

    /// The first line starts `twips` further out (clears a first-line
    /// indent).
    pub fn set_hanging(&mut self, twips: i32) {
        self.hanging_twips = twips;
        self.first_line_twips = 0;
        self.zero.first_line = twips == 0;
    }

    /// How much further in the first line starts than the others; below 0,
    /// further out.
    pub fn first_line(&self) -> i32 {
        self.first_line_twips.saturating_sub(self.hanging_twips)
    }

    /// Start the first line `twips` further in, or (below 0) out.
    pub fn set_first_line_to(&mut self, twips: i32) {
        if twips < 0 {
            self.set_hanging(twips.saturating_neg());
        } else {
            self.set_first_line(twips);
        }
    }

    /// This level says something about the leading indent (a value, or an
    /// explicit zero).
    pub fn names_start(&self) -> bool {
        self.start_twips != 0 || self.zero.start
    }

    /// [`Self::names_start`] for the trailing indent.
    pub fn names_end(&self) -> bool {
        self.end_twips != 0 || self.zero.end
    }

    /// [`Self::names_start`] for the first line's offset.
    pub fn names_first_line(&self) -> bool {
        self.first_line_twips != 0 || self.hanging_twips != 0 || self.zero.first_line
    }

    /// `self` over `base`: each part from `self` where it names it, else
    /// `base`'s.
    pub fn over(self, base: Indent) -> Indent {
        let mut out = base;
        if self.names_start() {
            out.start_twips = self.start_twips;
            out.zero.start = self.zero.start;
        }
        if self.names_end() {
            out.end_twips = self.end_twips;
            out.zero.end = self.zero.end;
        }
        if self.names_first_line() {
            out.first_line_twips = self.first_line_twips;
            out.hanging_twips = self.hanging_twips;
            out.zero.first_line = self.zero.first_line;
        }
        out
    }

    /// `self` with its explicit zeros kept only where `beneath` indents or the
    /// paragraph had one before (`was`, its own indent): a new zero over
    /// nothing would only be written as a needless `w:left="0"`.
    pub fn zeros_over(self, beneath: &Indent, was: &Indent) -> Indent {
        let mut out = self;
        out.zero.start &= was.zero.start || beneath.start_twips != 0;
        out.zero.end &= was.zero.end || beneath.end_twips != 0;
        out.zero.first_line &=
            was.zero.first_line || beneath.first_line_twips != 0 || beneath.hanging_twips != 0;
        out
    }

    /// `self` with every part left out that it only repeats from `base` and
    /// `own` does not name (what the writer leaves to the cascade).
    pub fn without_inherited(self, base: &Indent, own: &Indent) -> Indent {
        let mut out = self;
        if !own.names_start() && self.start_twips == base.start_twips {
            out.start_twips = 0;
            out.zero.start = false;
        }
        if !own.names_end() && self.end_twips == base.end_twips {
            out.end_twips = 0;
            out.zero.end = false;
        }
        if !own.names_first_line()
            && (self.first_line_twips, self.hanging_twips)
                == (base.first_line_twips, base.hanging_twips)
        {
            (out.first_line_twips, out.hanging_twips) = (0, 0);
            out.zero.first_line = false;
        }
        out
    }
}

/// Per-paragraph vertical spacing. Twips, matching `<w:spacing>`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Spacing {
    pub before_twips: i32,
    pub after_twips: i32,
}

/// Explicit paragraph base direction (`<w:bidi/>` for RTL). `None` takes
/// the DOCUMENT default (`<w:docDefaults>` + the default paragraph style,
/// else the editor's LTR) — never the paragraph's text: Word does not
/// infer a paragraph's direction from its content (issue #731). The
/// editor decides it once, when text is first typed into an empty
/// paragraph (engine-wasm `typed_text_direction`), and stores the answer
/// here.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

/// Issue #623 — which gaps of a level's [`ParaProperties::spacing`] it
/// sets to ZERO on purpose (`<w:spacing w:after="0"/>`). A flat `0` also
/// means "this level says nothing", and a cascade has to tell the two
/// apart: Word's "Table Grid" (after = 0 over the template's 8 pt), "No
/// Spacing" and every built-in heading depend on it. Read only where the
/// value beside it is 0 ([`ParaProperties::names_space_before`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SpacingZero {
    pub before: bool,
    pub after: bool,
}

impl SpacingZero {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Issue #818 — a level's automatic gaps (`<w:spacing w:beforeAutospacing>`
/// / `w:afterAutospacing`, §17.3.1.33): while on, the gap is the
/// application's ("as an HTML `<p>` has it"), and the `w:before` /
/// `w:after` beside it is ignored. Each cascades on its own; an explicit
/// `"0"` switches an inherited one off.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct AutoSpacing {
    pub before: Option<bool>,
    pub after: Option<bool>,
}

impl AutoSpacing {
    /// Word's automatic gap: 14 pt.
    pub const TWIPS: i32 = 280;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn before_on(self) -> bool {
        self.before == Some(true)
    }

    pub fn after_on(self) -> bool {
        self.after == Some(true)
    }
}

/// Per-paragraph line-height override (`<w:spacing w:line>` /
/// `w:lineRule>`). `None` inherits the renderer's default line height.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    /// `w:lineRule="auto"` — `w:line` is a 240-ths multiple of single line
    /// height; we store the integer twips for round-trip, layout converts.
    Auto { twips: i32 },
    /// `w:lineRule="exact"` — fixed twip height; overflow clips.
    Exact { twips: i32 },
    /// `w:lineRule="atLeast"` — minimum; grows for tall glyphs.
    AtLeast { twips: i32 },
}

impl LineHeight {
    /// What a paragraph has that says nothing.
    pub const SINGLE: Self = Self::Auto { twips: 240 };
}

/// Paragraph-level properties parsed from `<w:pPr>`. Holds every field the
/// engine needs to round-trip a Word paragraph; layout consumes the
/// Audit gap A.M3 — one `<w:pPr><w:tabs><w:tab/>` entry. `position`
/// is layout pt at scale=1 (twip → pt at parse); `kind` controls the
/// alignment of content at the stop. Phase-5 line builder honours
/// `Left` precisely; `Center` / `Right` / `Decimal` round-trip
/// faithfully on the writer but render as `Left` for now (proper
/// alignment requires a measure-then-place pass deferred to a later
/// sprint).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct TabStop {
    pub position_pt: f32,
    pub kind: TabKind,
    /// Issue #81 — `<w:tab w:leader>` fill character drawn across the
    /// tab's advance (TOC dot leaders). `None` for the default.
    #[serde(skip_serializing_if = "TabLeader::is_none")]
    pub leader: TabLeader,
}

/// Issue #81 — `<w:tab w:leader>` (ST_TabTlc). The layout records the
/// advance a leadered tab covers; the renderer fills it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum TabLeader {
    #[default]
    None,
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
}

impl TabLeader {
    pub fn is_none(&self) -> bool {
        matches!(self, TabLeader::None)
    }

    /// OOXML `w:leader` token (`None` → `"none"`).
    pub fn as_ooxml(self) -> &'static str {
        match self {
            TabLeader::None => "none",
            TabLeader::Dot => "dot",
            TabLeader::Hyphen => "hyphen",
            TabLeader::Underscore => "underscore",
            TabLeader::Heavy => "heavy",
            TabLeader::MiddleDot => "middleDot",
        }
    }

    /// Parse an OOXML `w:leader` token; unknown → `None`.
    pub fn from_ooxml(v: &str) -> Self {
        match v.trim() {
            "dot" => TabLeader::Dot,
            "hyphen" => TabLeader::Hyphen,
            "underscore" => TabLeader::Underscore,
            "heavy" => TabLeader::Heavy,
            "middleDot" => TabLeader::MiddleDot,
            _ => TabLeader::None,
        }
    }
}

/// Issue #145 — one incoming `<w:pPr><w:tabs><w:tab>` entry for
/// [`DocumentTree::set_tab_stops`]. `leader: None` means "keep this
/// stop's existing leader" — the Ruler (and any other caller) that
/// does not itself track leaders must not silently clear one every
/// time it writes a position; `Some(TabLeader::None)` is the explicit
/// clear. Which stop is "this" one: `tab_stops::with_leaders`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabStopPatch {
    pub position_pt: f32,
    pub kind: TabKind,
    pub leader: Option<TabLeader>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabKind {
    /// Tab cursor jumps to `position_pt`; content lands right of it.
    /// Word's default and what the line builder honours.
    #[default]
    Left,
    Center,
    Right,
    Decimal,
    /// `<w:clear>` — explicit "no tab at this position", used to defeat
    /// an inherited tab stop from the style cascade.
    Clear,
    /// Issue #808 — `bar`: no stop at all but a vertical rule at this
    /// position (ECMA-376 §17.18.84). A tab never goes to it.
    Bar,
}

/// alignment / indent / spacing / direction / line-height subset.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct ParaProperties {
    pub alignment: Option<Alignment>,
    pub indent: Indent,
    pub spacing: Spacing,
    /// Issue #623 — the gaps of `spacing` set to zero explicitly (see
    /// [`SpacingZero`]). Not serialized when default.
    #[serde(skip_serializing_if = "SpacingZero::is_default")]
    pub spacing_zero: SpacingZero,
    /// Issue #818 — the automatic gaps ([`AutoSpacing`]); read through
    /// [`Self::gaps_twips`]. Not serialized when default.
    #[serde(skip_serializing_if = "AutoSpacing::is_default")]
    pub auto_spacing: AutoSpacing,
    /// Issue #818 — `<w:contextualSpacing>` (§17.3.1.9, Word's "Don't add
    /// space between paragraphs of the same style", part of its built-in
    /// "List Paragraph"): the paragraph drops its own gap towards a
    /// neighbour of the SAME style. Tri-state like [`Self::widow_control`],
    /// and written like it. Layout reads it where it knows the neighbours
    /// (engine-wasm `paragraph_gap`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contextual_spacing: Option<bool>,
    pub direction: Option<TextDirection>,
    pub line_height: Option<LineHeight>,
    /// Issue #178 — `<w:keepNext>` resolved through the style cascade.
    /// `Option`, like [`Self::widow_control`], so a paragraph's explicit
    /// `w:val="0"` can switch an inherited style's ON back off (a plain
    /// bool merged with OR could never do that). `None` means never
    /// specified (OOXML default: off). Unlike `widow_control`, the
    /// direct element is fully modeled (not grab-bagged) — it round-trips
    /// through this field on both styles and direct paragraphs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_next: Option<bool>,
    /// Issue #178 — `<w:keepLines>`, same contract as [`Self::keep_next`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_lines: Option<bool>,
    /// `<w:pageBreakBefore>`, same contract as [`Self::keep_next`] (issue
    /// #1143).
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::snapshot::late_toggle"
    )]
    pub page_break_before: Option<bool>,
    /// Audit gap A.M4 — `<w:pPr><w:pBdr>` border strokes painted around
    /// the paragraph bounding rectangle. Mirror of the table-cell
    /// border model (top/left/bottom/right edges plus the unused
    /// inside_h/inside_v slots `CellBorders` ships with). `None` ⇒ no
    /// border (the implicit default). Renderer reuses the cell-border
    /// drawing primitive at paragraph-rect bounds.
    pub borders: Option<CellBorders>,
    /// Issue #352 — which `borders` edges the source spelled `<w:start>` /
    /// `<w:end>` (see [`BorderSpelling`]). Not serialized when default.
    #[serde(skip_serializing_if = "BorderSpelling::is_default")]
    pub border_spelling: BorderSpelling,
    /// Audit gap A.M3 — `<w:pPr><w:tabs>` custom tab stops in
    /// document order. Empty list ⇒ fall back to the 0.5-inch default
    /// grid the line builder uses. Position is layout pt at scale=1
    /// (1 twip = 1/20 pt; reader converts at parse time). On a level what
    /// it says itself, on a resolved `props` the sum of them, `Clear`
    /// entries included either way ([`tab_stops`], issue #1073).
    pub tab_stops: Vec<TabStop>,
    /// Audit gap A.M17 — `<w:pPr><w:numPr>` numbering binding. On a style
    /// definition / the docDefaults: the binding that level spells. On a
    /// paragraph's `direct_overrides`: the paragraph's OWN `<w:numPr>`
    /// (issue #630; `num_id` 0 is Word's explicit "no list", removing an
    /// inherited one). On the resolved `props`: the cascade's answer
    /// (direct wins over the style chain, half by half — issue #651),
    /// which [`Paragraph::list_item`] mirrors through
    /// [`Self::list_binding`].
    pub list_item: Option<NumPr>,
    /// Sprint 6 (UI Edition) — `<w:pPr><w:shd w:fill>` paragraph
    /// background fill, painted behind the text and under the `<w:pBdr>`
    /// strokes. `None`: nothing said, a style's shows;
    /// [`text_ground::NO_COLOR`]: none, whatever a style gives (issue
    /// #1146). Read it through [`Self::fill`].
    pub shading: Option<[u8; 4]>,
    /// Issue #419 — the pattern half of the paragraph's `<w:shd>`
    /// (`w:val` + `w:color`), when it is not the plain `clear` / `auto`
    /// fill [`Self::shading`] describes alone. Travels with `shading`
    /// through the cascade. Skipped when `None`, so a pre-#419 snapshot
    /// encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shading_pattern: Option<ShadingPattern>,
    /// Issue #84 — unmodeled direct `<w:pPr>` children (and the whole
    /// paragraph-mark `<w:pPr>/<w:rPr>`, which the writer never
    /// regenerates) captured verbatim by the `.docx` reader. See
    /// [`GrabBag`]. Rides `Paragraph::direct_overrides` as well as the
    /// resolved `props` so a style re-cascade keeps it.
    pub grab_bag: Option<Box<GrabBag>>,
    /// Issue #81 — `<w:outlineLvl w:val>` (0-based; 9 = body text),
    /// read from styles.xml and from the direct `<w:pPr>`. The element a
    /// file spells rides the grab bag verbatim; the writer spells a direct
    /// value only where no bag does (a pasted paragraph, issue #1103). The
    /// TOC heading collector reads the resolved value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_level: Option<u8>,
    /// Issue #95 — `<w:widowControl>` resolved through the style
    /// cascade: `Some(false)` is an explicit `w:val="0"` (which must be
    /// able to switch an inherited ON off, hence `Option`), `None` means
    /// never specified. Layout reads `None` through
    /// [`Self::widow_control_on`] against the host-configurable
    /// [`DocumentSettings::widow_control_default`] (issue #179) — Word's
    /// application default is ON, which diverges from the spec's "not
    /// applied"; a host that wants the strict ECMA-376 reading sets the
    /// document setting off instead of patching every paragraph.
    /// Written like [`Self::outline_level`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widow_control: Option<bool>,
    /// Issue #326 — `<w:suppressAutoHyphens>` resolved through the style
    /// cascade (tri-state like [`Self::widow_control`]: an explicit
    /// `w:val="0"` switches an inherited ON off). READ-ONLY on the model:
    /// the direct element rides the grab bag verbatim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppress_auto_hyphens: Option<bool>,
    /// Issue #487 — `<w:suppressLineNumbers>` resolved through the style
    /// cascade (tri-state like [`Self::widow_control`]: an explicit
    /// `w:val="0"` switches an inherited ON off). READ-ONLY on the model:
    /// the direct element rides the grab bag verbatim, a style definition
    /// emits it. Line numbering reads it through
    /// [`page_decor::paragraph_suppresses_line_numbers`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppress_line_numbers: Option<bool>,
    /// Issue #382 — the tracked change of these DIRECT properties
    /// (`<w:pPrChange>`): what they were before a reviewer changed them
    /// ([`ParaPropsChange`], `para_change`). Read from `.docx` on the
    /// paragraph's direct `<w:pPr>`; the element itself still rides
    /// [`Self::grab_bag`]. An attachment like the bag: the resolved
    /// `props` carry the direct level's, style definitions never have
    /// one. Layout-inert. Skipped when `None`, so an older snapshot
    /// encodes unchanged. Issue #378 — one level deep by the model's own
    /// rule (a recorded `<w:pPr>` holds no change record): the reader
    /// reads none inside a recorded one, and a snapshot's decode drops one
    /// ([`recorded::de_change`]), so the type's recursion never nests.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<ParaPropsChange>>,
}

impl ParaProperties {
    /// Issue #630 — the list a paragraph with these RESOLVED properties is
    /// in: the cascade's `<w:numPr>` binding, `None` for none or for Word's
    /// explicit removal (`num_id` 0, ECMA-376 §17.9.18). The ONE rule the
    /// reader (`parts::document`) and every engine cascade
    /// ([`StyleCascade::recompute`], [`StyleCascade::bind_list`]) derive
    /// [`Paragraph::list_item`] with.
    pub fn list_binding(&self) -> Option<ListItem> {
        self.list_item?.item()
    }

    /// Issue #95 / #179 — the effective widow / orphan control. `default_on`
    /// is [`DocumentSettings::widow_control_default`] (Word's own default:
    /// on) — read from the *document* the paragraph belongs to, since
    /// OOXML has no such element to read from the paragraph itself.
    pub fn widow_control_on(&self, default_on: bool) -> bool {
        self.widow_control.unwrap_or(default_on)
    }

    /// Issue #178 — the effective `<w:keepNext>` (OOXML default: off).
    pub fn keep_next_on(&self) -> bool {
        self.keep_next.unwrap_or(false)
    }

    /// Issue #178 — the effective `<w:keepLines>` (OOXML default: off).
    pub fn keep_lines_on(&self) -> bool {
        self.keep_lines.unwrap_or(false)
    }

    /// Issue #1143 — the effective `<w:pageBreakBefore>` (OOXML default: off).
    pub fn page_break_before_on(&self) -> bool {
        self.page_break_before.unwrap_or(false)
    }

    /// Issue #623 — set the space above the paragraph (`<w:spacing
    /// w:before>`) at this level, an explicit zero included.
    pub fn set_space_before(&mut self, twips: i32) {
        self.spacing.before_twips = twips;
        self.spacing_zero.before = twips == 0;
    }

    /// Issue #623 — [`Self::set_space_before`] for the space below
    /// (`<w:spacing w:after>`).
    pub fn set_space_after(&mut self, twips: i32) {
        self.spacing.after_twips = twips;
        self.spacing_zero.after = twips == 0;
    }

    /// Issue #818 — the space above / below the paragraph, automatic gaps
    /// resolved ([`AutoSpacing`]); under `no_html_auto`
    /// ([`DocumentSettings::no_html_auto_spacing`]) there are none, the
    /// numbers count. What a neighbour makes of it (contextual spacing, the
    /// larger gap winning) is layout's.
    pub fn gaps_twips(&self, no_html_auto: bool) -> Spacing {
        let gap = |automatic: bool, twips: i32| {
            if automatic && !no_html_auto {
                AutoSpacing::TWIPS
            } else {
                twips
            }
        };
        Spacing {
            before_twips: gap(self.auto_spacing.before_on(), self.spacing.before_twips),
            after_twips: gap(self.auto_spacing.after_on(), self.spacing.after_twips),
        }
    }

    /// Issue #623 — this level says something about the space above the
    /// paragraph (a value, or an explicit zero).
    pub fn names_space_before(&self) -> bool {
        self.spacing.before_twips != 0 || self.spacing_zero.before
    }

    /// Issue #623 — [`Self::names_space_before`] for the space below.
    pub fn names_space_after(&self) -> bool {
        self.spacing.after_twips != 0 || self.spacing_zero.after
    }

    /// Overlay `patch` onto `self` using OOXML cascade semantics: a child
    /// style with a *set* (non-default) field overrides the parent. Used by
    /// the Phase 3 `format_docx::style_resolver` to fold a basedOn chain
    /// root → leaf and then drop direct `<w:pPr>` on top.
    ///
    /// Issues #623 / #819 — `<w:spacing>` and `<w:ind>` cascade per
    /// ATTRIBUTE (ECMA-376 §17.3.1.33 / §17.3.1.12: an omitted one keeps
    /// what the level below set), and an explicit zero counts as set.
    pub fn merged_with(self, patch: ParaProperties) -> ParaProperties {
        /* Issue #395 — borders cascade PER EDGE (evaluated first: the
        struct literal below moves both sides' borders). */
        let rtl = patch.direction.or(self.direction) == Some(TextDirection::Rtl);
        let border_spelling = merged_border_spelling(
            (&self.borders, self.border_spelling),
            (&patch.borders, patch.border_spelling),
            rtl,
        );
        /* Issue #623 — each gap from the last level that names it. */
        let (before_twips, zero_before) = {
            let from = if patch.names_space_before() {
                &patch
            } else {
                &self
            };
            (from.spacing.before_twips, from.spacing_zero.before)
        };
        let (after_twips, zero_after) = {
            let from = if patch.names_space_after() {
                &patch
            } else {
                &self
            };
            (from.spacing.after_twips, from.spacing_zero.after)
        };
        let (shading, shading_pattern) = shading::merged(
            (self.shading, self.shading_pattern),
            (patch.shading, patch.shading_pattern),
        );
        ParaProperties {
            shading,
            shading_pattern,
            alignment: patch.alignment.or(self.alignment),
            indent: patch.indent.over(self.indent),
            spacing: Spacing {
                before_twips,
                after_twips,
            },
            spacing_zero: SpacingZero {
                before: zero_before,
                after: zero_after,
            },
            auto_spacing: AutoSpacing {
                before: patch.auto_spacing.before.or(self.auto_spacing.before),
                after: patch.auto_spacing.after.or(self.auto_spacing.after),
            },
            contextual_spacing: patch.contextual_spacing.or(self.contextual_spacing),
            direction: patch.direction.or(self.direction),
            line_height: patch.line_height.or(self.line_height),
            /* Issue #178 — last explicit wins: the direct override
            (`patch`) always beats the inherited style when it set the
            field at all, `Some(false)` included. */
            keep_next: patch.keep_next.or(self.keep_next),
            keep_lines: patch.keep_lines.or(self.keep_lines),
            page_break_before: patch.page_break_before.or(self.page_break_before),
            /* Audit gap A.M4 / issue #395 — `<w:pBdr>` overlay, per edge:
            each edge the patch sets wins (an explicit `w:val="nil"` /
            `"none"` is a set edge — a `BorderStyle::None` stroke — so it
            REMOVES the inherited one); the others inherit. Issue #352 —
            the logical spelling travels with the edge it describes. */
            border_spelling,
            borders: merged_borders(self.borders, patch.borders),
            /* Issue #1073 — `<w:tabs>` ADDS, position by position; a `clear`
            entry takes the stop below it away. */
            tab_stops: tab_stops::over(self.tab_stops, patch.tab_stops),
            /* Audit gap A.M17 / issue #651 — the two halves of
            `<w:numPr>` cascade apart: a level alone (`<w:ilvl>`) moves
            within the inherited list. */
            list_item: NumPr::merged(self.list_item, patch.list_item),
            /* Issue #84 — the bag is an attachment, not a cascading
            property: the direct `<w:pPr>` (patch) contributes its own;
            style sources never carry one, so nothing leaks downward. */
            grab_bag: patch.grab_bag.or(self.grab_bag),
            outline_level: patch.outline_level.or(self.outline_level),
            widow_control: patch.widow_control.or(self.widow_control),
            suppress_auto_hyphens: patch.suppress_auto_hyphens.or(self.suppress_auto_hyphens),
            suppress_line_numbers: patch.suppress_line_numbers.or(self.suppress_line_numbers),
            /* Issue #382 — an attachment like the bag (only the direct
            level has one). */
            change: patch.change.or(self.change),
        }
    }

    /// Issue #395 — `self` with its logically spelled border edges
    /// (`border_spelling`, issue #352) re-oriented from its OWN direction
    /// to a paragraph whose resolved direction is `rtl`.
    ///
    /// Convention: a `ParaProperties` stores a `<w:start>` / `<w:end>`
    /// edge in the physical slot its own `direction` names (start = left
    /// unless it is right-to-left). That holds for a paragraph's resolved
    /// `props` (own = resolved direction), its `direct_overrides` (own =
    /// the direct `<w:bidi>`, if any), a style definition and the
    /// docDefaults (own = their `<w:bidi>`). A cascade re-orients every
    /// level to the paragraph's final direction before folding it
    /// ([`Self::cascade`]): a style's `<w:start>` is the start of the
    /// paragraph it formats, not of the style. Physical edges never move;
    /// on a collision (`<w:start>` and `<w:right>` naming one side) the
    /// logical edge wins, as in the reader.
    pub fn oriented_borders(mut self, rtl: bool) -> ParaProperties {
        let own_rtl = self.direction == Some(TextDirection::Rtl);
        let sp = self.border_spelling;
        if own_rtl == rtl || !(sp.start || sp.end) {
            return self;
        }
        let Some(b) = self.borders.as_mut() else {
            return self;
        };
        /* Under the own orientation the start edge sits in `lead`, the
        end edge in `trail`; the target orientation mirrors both sides.
        A logical edge follows its name to the mirrored slot. A physical
        edge stays on its side — which is the slot the OTHER logical edge
        moves into, so it yields to it; the side the logical edge left
        held nothing else. */
        let (lead, trail) = if own_rtl {
            (b.right.take(), b.left.take())
        } else {
            (b.left.take(), b.right.take())
        };
        let (to_lead, to_trail) = match (sp.start, sp.end) {
            (true, true) => (lead, trail),
            (true, false) => (lead, None),
            _ => (None, trail),
        };
        if rtl {
            (b.right, b.left) = (to_lead, to_trail);
        } else {
            (b.left, b.right) = (to_lead, to_trail);
        }
        self
    }

    /// Issue #395 — fold a paragraph's property cascade, `levels` root
    /// first (docDefaults, the `<w:basedOn>` chain root → leaf, then the
    /// direct `<w:pPr>`): [`Self::merged_with`] level by level, except
    /// that the borders are folded per edge AFTER every level's logical
    /// edges were re-oriented to the FINAL direction
    /// ([`Self::oriented_borders`]), which is only known once every level
    /// has been seen (a direct `<w:bidi>` turns a style's `<w:start>`
    /// edge around).
    pub fn cascade<'a>(levels: impl IntoIterator<Item = &'a ParaProperties>) -> ParaProperties {
        let levels: Vec<&ParaProperties> = levels.into_iter().collect();
        let mut out = ParaProperties::default();
        for level in &levels {
            out = out.merged_with((*level).clone());
        }
        let rtl = out.direction == Some(TextDirection::Rtl);
        let mut borders: Option<CellBorders> = None;
        let mut spelling = BorderSpelling::default();
        for level in &levels {
            if level.borders.is_none() {
                continue;
            }
            let oriented = (*level).clone().oriented_borders(rtl);
            spelling = merged_border_spelling(
                (&borders, spelling),
                (&oriented.borders, oriented.border_spelling),
                rtl,
            );
            borders = merged_borders(borders, oriented.borders);
        }
        out.borders = borders;
        out.border_spelling = spelling;
        out
    }

    /// Issue #356 — `self` (a paragraph's resolved `props`) with what a
    /// table-style layer changes: every field where `layered` (its
    /// cascade WITH the layer) differs from `plain` (the same cascade
    /// without it) takes the layered value, every other field keeps
    /// `self`'s — so a value an engine command set on `props` alone
    /// stays wherever the layer does not reach. Exhaustive (no `..`): a
    /// new field must be classified here. Pairs that travel together
    /// (borders + their spelling, shading + its pattern, spacing + its
    /// explicit zeros) move together.
    pub fn with_layer_delta(
        self,
        plain: &ParaProperties,
        layered: ParaProperties,
    ) -> ParaProperties {
        let ParaProperties {
            alignment,
            indent,
            spacing,
            spacing_zero,
            auto_spacing,
            contextual_spacing,
            direction,
            line_height,
            keep_next,
            keep_lines,
            page_break_before,
            borders,
            border_spelling,
            tab_stops,
            list_item,
            shading,
            shading_pattern,
            // Style levels carry no grab bag and no tracked change (#382,
            // an attachment of the direct level): always the paragraph's own.
            grab_bag: _,
            outline_level,
            widow_control,
            suppress_auto_hyphens,
            suppress_line_numbers,
            change: _,
        } = layered;
        let own = self;
        macro_rules! pick {
            ($f:ident) => {
                if $f != plain.$f { $f } else { own.$f }
            };
        }
        let (borders, border_spelling) =
            if borders != plain.borders || border_spelling != plain.border_spelling {
                (borders, border_spelling)
            } else {
                (own.borders, own.border_spelling)
            };
        let (spacing, spacing_zero) =
            if spacing != plain.spacing || spacing_zero != plain.spacing_zero {
                (spacing, spacing_zero)
            } else {
                (own.spacing, own.spacing_zero)
            };
        let (shading, shading_pattern) =
            if shading != plain.shading || shading_pattern != plain.shading_pattern {
                (shading, shading_pattern)
            } else {
                (own.shading, own.shading_pattern)
            };
        ParaProperties {
            alignment: pick!(alignment),
            indent: pick!(indent),
            spacing,
            spacing_zero,
            auto_spacing: pick!(auto_spacing),
            contextual_spacing: pick!(contextual_spacing),
            direction: pick!(direction),
            line_height: pick!(line_height),
            keep_next: pick!(keep_next),
            keep_lines: pick!(keep_lines),
            page_break_before: pick!(page_break_before),
            borders,
            border_spelling,
            tab_stops: pick!(tab_stops),
            list_item: pick!(list_item),
            shading,
            shading_pattern,
            grab_bag: own.grab_bag,
            change: own.change,
            outline_level: pick!(outline_level),
            widow_control: pick!(widow_control),
            suppress_auto_hyphens: pick!(suppress_auto_hyphens),
            suppress_line_numbers: pick!(suppress_line_numbers),
        }
    }
}

/// Issue #395 — per-edge overlay of `patch` onto `base` (see
/// [`ParaProperties::merged_with`]).
pub(crate) fn merged_borders(
    base: Option<CellBorders>,
    patch: Option<CellBorders>,
) -> Option<CellBorders> {
    match (base, patch) {
        (Some(b), Some(p)) => Some(CellBorders {
            top: p.top.or(b.top),
            left: p.left.or(b.left),
            bottom: p.bottom.or(b.bottom),
            right: p.right.or(b.right),
            inside_h: p.inside_h.or(b.inside_h),
            inside_v: p.inside_v.or(b.inside_v),
            tl2br: p.tl2br.or(b.tl2br),
            tr2bl: p.tr2bl.or(b.tr2bl),
        }),
        (b, None) => b,
        (None, p) => p,
    }
}

/// Issues #352 / #395 — the logical spelling of [`merged_borders`]: each
/// flag comes from whichever side supplied the edge it describes (start =
/// the leading slot: left, or right when `rtl`).
fn merged_border_spelling(
    base: (&Option<CellBorders>, BorderSpelling),
    patch: (&Option<CellBorders>, BorderSpelling),
    rtl: bool,
) -> BorderSpelling {
    match (base.0, patch.0) {
        (_, None) => base.1,
        (None, Some(_)) => patch.1,
        (Some(_), Some(p)) => {
            let (lead, trail) = if rtl {
                (&p.right, &p.left)
            } else {
                (&p.left, &p.right)
            };
            BorderSpelling {
                start: if lead.is_some() {
                    patch.1.start
                } else {
                    base.1.start
                },
                end: if trail.is_some() {
                    patch.1.end
                } else {
                    base.1.end
                },
            }
        }
    }
}

/// `<w:numPr>` reference — a paragraph's binding to a numbering definition.
/// `num_id` keys into `word/numbering.xml`'s `<w:num>` entries; `ilvl`
/// (0-indexed) selects the level inside the bound `<w:abstractNum>`. The
/// resolved marker text lives in [`Paragraph::resolved_marker`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListItem {
    pub num_id: u32,
    pub ilvl: u8,
}

/// Issue #651 — a `<w:numPr>` as ONE level of the cascade (a style, the
/// docDefaults, a paragraph) spells it. Its children are two properties,
/// inherited apart (ECMA-376 §17.3.1.19 / §17.9.3): Word writes a paragraph
/// or a style that only moves within its style's list as `<w:ilvl>` alone,
/// the list still coming from below. Resolved to the [`ListItem`] a paragraph
/// is in by [`ParaProperties::list_binding`]. Encoded like a [`ListItem`]
/// when both halves are set, so older snapshots decode as they are.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct NumPr {
    /// `<w:numId>`; 0 is Word's explicit "no list".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_id: Option<u32>,
    /// `<w:ilvl>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ilvl: Option<u8>,
}

impl From<ListItem> for NumPr {
    fn from(ListItem { num_id, ilvl }: ListItem) -> Self {
        Self {
            num_id: Some(num_id),
            ilvl: Some(ilvl),
        }
    }
}

impl NumPr {
    /// The removal Word writes: `<w:ilvl w:val="0"/><w:numId w:val="0"/>`.
    pub const NO_LIST: Self = Self {
        num_id: Some(0),
        ilvl: Some(0),
    };

    /// The item it makes of its paragraph; none for `numId` 0.
    fn item(self) -> Option<ListItem> {
        let num_id = self.num_id.filter(|&id| id != 0)?;
        let ilvl = self.ilvl.unwrap_or(0);
        Some(ListItem { num_id, ilvl })
    }

    /// `patch` over `base`, each half on its own.
    fn merged(base: Option<Self>, patch: Option<Self>) -> Option<Self> {
        match (base, patch) {
            (Some(b), Some(p)) => Some(Self {
                num_id: p.num_id.or(b.num_id),
                ilvl: p.ilvl.or(b.ilvl),
            }),
            (b, p) => p.or(b),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Paragraph {
    pub text: String,
    /// Non-overlapping styled ranges, sorted by `start`; default-styled ranges
    /// are omitted. An empty list is plain text.
    pub spans: Vec<StyleRun>,
    /// Paragraph-level properties (`<w:pPr>`). Default = inherit everything
    /// from the render config / document defaults.
    pub props: ParaProperties,
    /// Phase 4 list membership: the list the paragraph is IN, whether its
    /// own `<w:numPr>` or its style's binds it (issue #630) — always
    /// `props.list_binding()` ([`ParaProperties::list_binding`]); the
    /// paragraph's own binding is `direct_overrides.list_item`
    /// ([`Self::direct_list_binding`]). Resolved marker is in
    /// [`Self::resolved_marker`].
    pub list_item: Option<ListItem>,
    /// Phase 4 cached list marker (`"1."`, `"a)"`, `"•"`, `"1.1.2."`).
    /// Populated by the numbering resolver after `parse_document_xml` returns,
    /// once the full paragraph sequence is known. `None` for non-list
    /// paragraphs and for list paragraphs whose `num_id` resolves to no
    /// definition (defensive — Word tolerates dangling numIds).
    pub resolved_marker: Option<String>,
    /// Issue #50 — the numbering level's `<w:ind>` (`LvlDef.indent`),
    /// stamped by the marker resolver alongside [`Self::resolved_marker`].
    /// Transient render geometry: the layout boundary falls back to it when
    /// the paragraph carries no direct indent, so interactively-toggled
    /// lists indent without mutating `props`. The `.docx` writer never
    /// serializes it — level indents already live in `numbering.xml`.
    pub resolved_list_indent: Option<Indent>,
    /// Phase 3 passthrough optimisation. `false` on load; flips to `true` the
    /// first time any engine mutation produces a derived paragraph. The writer
    /// emits `source_xml` verbatim when this is `false` and ignores it
    /// otherwise — so unmutated stylesheet-driven paragraphs round-trip
    /// byte-identical.
    pub dirty: bool,
    /// Raw `<w:p>...</w:p>` source bytes captured by the reader (Phase 3).
    /// `None` for paragraphs the engine synthesised (`from_text`, splits,
    /// pastes); `Some` for any paragraph parsed from a real `.docx`.
    #[serde(with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
    /// Phase 7 — non-text inline objects anchored in the paragraph's text.
    /// Each one corresponds to a U+FFFC OBJECT REPLACEMENT CHARACTER in
    /// `text` at `inline_objects[i].at`. Sorted by `at`.
    pub inline_objects: Vec<InlineObject>,
    /// Phase 7 — hyperlink overlays on the paragraph's text. Multiple
    /// hyperlinks may exist; they do not overlap.
    pub hyperlinks: Vec<Hyperlink>,
    /// Phase 8b — tracked-change overlays. Each `<w:ins>` / `<w:del>`
    /// in the source paragraph produces one entry. The paragraph's
    /// `text` retains deleted text alongside live content so the
    /// renderer can show markup; the passthrough writer round-trips
    /// the wrappers byte-identical from `source_xml`.
    pub revisions: Vec<Revision>,
    /// Phase 2 audit (gap D.1) — complex-field overlays. Each
    /// `<w:fldChar fldCharType="begin">`/`separate`/`end` triplet the
    /// reader sees produces one entry covering the cached display
    /// text's byte range. The paginator overrides the rendered string
    /// at flush time for `PAGE` / `NUMPAGES`; other instructions
    /// (`DATE`, `TIME`, …) render their cached value.
    pub fields: Vec<Field>,
    /// Sprint 12 (#11) — `<w:pPr><w:pStyle w:val>` paragraph-style id.
    /// `Some` when the paragraph references an entry in
    /// `DocumentTree.styles`; the cascade walker
    /// (`DocumentTree::resolve_style_cascade`) folds the style's
    /// properties into the bottom of the resolved `props`, with
    /// [`Self::direct_overrides`] layered on top.
    pub style_id: Option<String>,
    /// Sprint 12 (#11) — shadow holding ONLY fields the user
    /// explicitly set on this paragraph (or a `<w:pPr>` that the
    /// reader saw directly on the `<w:p>` element). Resolved `props`
    /// = `style_cascade(style_id) ∪ direct_overrides`. On a style
    /// change, `direct_overrides` is preserved verbatim — that is the
    /// whole point of the shadow approach (a user's manual bold
    /// survives a style switch).
    pub direct_overrides: ParaProperties,
    /// Phase 3 (#40) — `Some` when this paragraph's MARK terminates a
    /// mid-document section: the terminated section's `<w:sectPr>`
    /// payload (OOXML: an interior sectPr is a `<w:pPr>` child of the
    /// section's last paragraph). Boxed — markers are rare and
    /// `Paragraph` clones constantly.
    ///
    /// Travel rules (each has a dedicated regression test):
    /// - `split_at`: the ORIGINAL paragraph mark ends the RIGHT half,
    ///   so the marker moves right; the left half gets a fresh mark
    ///   (`None`).
    /// - `concat`: the TAIL's marker survives — the head's mark (and
    ///   any marker on it) is the one being deleted. This is the
    ///   OPPOSITE precedence from every other field in `concat`
    ///   (head-wins) and matches Word: deleting a section break makes
    ///   the preceding text adopt the FOLLOWING section's properties.
    /// - clipboard fragments (`slice_targets`) always CLEAR
    ///   it — pasting must never transplant a section break.
    pub section_end: Option<Box<SectionProps>>,
    /// Issue #81 — paragraph-scoped bookmarks (`<w:bookmarkStart>` …
    /// `<w:bookmarkEnd>` around the paragraph content). Modelled only
    /// for the TOC's `_Toc*` heading anchors (the target of a `\h`
    /// entry's `<w:hyperlink w:anchor>`); other bookmarks keep riding
    /// `source_xml` untouched.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Bookmark>,
    /// Issue #120 — block-level passthrough markup surrounding this
    /// paragraph in its source part (a `<w:sdt>` content-control envelope,
    /// `<w:bookmarkStart/>` between paragraphs, inter-block whitespace).
    /// See [`BodyPassthrough`] for the travel rules; the `.docx` writer
    /// emits it around the paragraph whether the paragraph is clean or
    /// regenerated.
    pub body_xml: Option<Box<BodyPassthrough>>,
    /// Issues #199 / #106 — attribute-level grab bag and in-paragraph
    /// source markup (see [`SourceMarkup`]); `None` for engine-synthesized
    /// paragraphs. Boxed: `Paragraph` clones constantly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_markup: Option<Box<SourceMarkup>>,
    /// Issue #262 — the tracked changes on the paragraph MARK
    /// (`<w:pPr><w:rPr><w:ins/>` / `<w:del/>` / `<w:moveFrom/>` /
    /// `<w:moveTo/>`), in source order: an inserted mark is a tracked
    /// paragraph SPLIT, a deleted one a tracked MERGE with the following
    /// paragraph. Only `kind` / `author` / `date` / `id` / `move_name`
    /// are meaningful — `start` / `end` are unused (0). Accepting a
    /// deleted (or moved-away) mark, or rejecting an inserted (or
    /// moved-in) one, merges this paragraph with the next
    /// ([`DocumentTree::resolve_all_revisions`]).
    ///
    /// Issue #303 — a mark can carry more than one change (Word writes
    /// `<w:ins/><w:del/>` for a mark one reviewer inserted and another
    /// deleted). They resolve IN ORDER: the first one whose decision
    /// removes the mark merges the paragraphs and the later ones go with
    /// it. [`Paragraph::mark_revision`] is the single-change accessor
    /// (the first one).
    ///
    /// Travel rules: the mark belongs to the paragraph END, so
    /// `split_at` gives it to the RIGHT half (the left half gets a fresh
    /// mark) and `concat` keeps the TAIL's (like `section_end`);
    /// clipboard fragments clear it. Skipped when empty; one change
    /// encodes exactly as the pre-#303 `mark_revision: Option<Revision>`
    /// field did (two or more as a sequence under the same key), so a
    /// pre-#262 / pre-#303 snapshot decodes and re-encodes unchanged.
    #[serde(
        rename = "mark_revision",
        with = "mark_revisions_serde",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub mark_revisions: Vec<Revision>,
    /// Issue #293 — the paragraph MARK's own run properties
    /// (`<w:pPr><w:rPr>`): the formatting of the pilcrow, which Word
    /// gives to text typed into the paragraph while it is EMPTY. As whole as
    /// a run's (issue #372): what has no field of its own is in the grab bag.
    /// The source `<w:rPr>` rides the pPr grab bag too, and the writer
    /// re-emits it verbatim while it still spells this style, else
    /// regenerates it from this style. `None` = not modeled — no mark rPr was
    /// read, the paragraph is engine-synthesized, or the tree predates
    /// #293 — and the bag is the truth.
    ///
    /// Travel rules: `split_at` gives an EMPTY half the insertion
    /// formatting at the split point (Enter at the end of a bold run →
    /// the new empty paragraph types bold; Enter at a paragraph start →
    /// the empty paragraph above takes the first character's format) —
    /// except superscript / subscript, which Enter at a paragraph's end
    /// drops (issue #777, Word for the web) — a non-empty half keeps the
    /// original; `concat` keeps the surviving
    /// paragraph's (the head's, the tail's when the head is empty);
    /// typing into an empty paragraph inherits it. Skipped when `None`,
    /// so a pre-#293 snapshot encodes unchanged. Boxed: `Paragraph`
    /// clones constantly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark_style: Option<Box<SpanStyle>>,
    /// Issue #47 — only in a document a review view shows: the places (bytes
    /// of `text`) a change was, now that the view shows it as decided. The
    /// stored document has none ([`Self::changed_places`] reads its tracked
    /// changes); derived, never saved.
    #[serde(skip)]
    pub changed: Vec<(u32, u32)>,
}

/// Issue #303 — snapshot encoding of a paragraph mark's tracked changes
/// ([`Paragraph::mark_revisions`], [`SourcePPr::mark_revisions`]) under
/// the pre-#303 key `mark_revision`: ONE change is written as the bare
/// [`Revision`] (byte-identical to the old `Option<Revision>` field), two
/// or more as a sequence. Reading accepts either shape, and a nil.
mod mark_revisions_serde {
    use super::Revision;
    use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
    use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
    use serde::{Deserialize, Serialize, Serializer};

    pub fn serialize<S: Serializer>(revs: &[Revision], s: S) -> Result<S::Ok, S::Error> {
        match revs {
            [one] => one.serialize(s),
            many => many.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Revision>, D::Error> {
        d.deserialize_any(OneOrMany)
    }

    struct OneOrMany;

    impl<'de> Visitor<'de> for OneOrMany {
        type Value = Vec<Revision>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a paragraph-mark revision or a sequence of them")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            Revision::deserialize(MapAccessDeserializer::new(map)).map(|r| vec![r])
        }

        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            Vec::<Revision>::deserialize(SeqAccessDeserializer::new(seq))
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(OneOrMany)
        }
    }
}

/// Issue #81 — one paragraph-scoped bookmark. `id` is the source
/// `w:id` when the bookmark was read from a file (kept so a dirty
/// re-serialization does not renumber it); engine-stamped bookmarks
/// carry `None` and the writer derives a stable id from the name.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Bookmark {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
}

impl Paragraph {
    /// Issue #630 — the `<w:numPr>` this paragraph spells ITSELF (what
    /// the `.docx` writer emits; a binding only its style gives stays on
    /// `styles.xml`): its recorded direct binding
    /// (`direct_overrides.list_item`, `num_id` 0 = "no list" over an
    /// inherited one), else whatever its list membership says beyond
    /// what the cascade gives it — a paragraph built with a `list_item`
    /// and no direct record (a hand-built tree, a pre-#630 snapshot) still
    /// writes its binding, and one taken out of an inherited list writes
    /// the removal.
    pub fn direct_list_binding(&self) -> Option<NumPr> {
        if self.direct_overrides.list_item.is_some() {
            return self.direct_overrides.list_item;
        }
        match (self.list_item, self.props.list_binding()) {
            (own, inherited) if own == inherited => None,
            (Some(own), _) => Some(own.into()),
            (None, Some(_)) => Some(NumPr::NO_LIST),
            (None, None) => None,
        }
    }

    /// The indent this paragraph SHOWS (values in twips): THE resolution of
    /// its own `<w:ind>`, its style's and its list level's
    /// (`resolved_list_indent`, stamped with the marker), for layout, the
    /// ruler's read-back (issue #58: the two used to differ) and the list
    /// commands. Part by part, an explicit zero being a value (issue #819:
    /// `<w:ind w:left="0" w:firstLine="0"/>` puts a list item flush at the
    /// margin; a part nobody names comes from below, issue #50).
    ///
    /// Word applies a numbering level between the paragraph STYLE and the
    /// paragraph's own formatting when the paragraph carries the `<w:numPr>`
    /// itself (one that spells only a level within the style's list too,
    /// issue #651): "List Paragraph" indents every item by 0.5 in, and it is
    /// the level's indent that sets the second level of a list further in. A
    /// list the style binds keeps the style's own indent over the level's.
    ///
    /// Issue #778 — every part is LOGICAL (ECMA-376 §17.3.1.12: `start` is
    /// the leading edge, the right one in a `w:bidi` paragraph), and so are
    /// the layout slots: nothing is swapped for an RTL paragraph.
    pub fn shown_indent(&self) -> Indent {
        self.direct_overrides
            .indent
            .over(self.indent_beneath(self.props.indent))
    }

    /// The indent that shows where the paragraph's own `<w:ind>` says
    /// nothing: `style`'s (the cascade below the paragraph) and the list
    /// level's, ranked as [`Self::shown_indent`] does.
    fn indent_beneath(&self, style: Indent) -> Indent {
        match self.resolved_list_indent {
            None => style,
            Some(level) if self.direct_overrides.list_item.is_some() => level.over(style),
            Some(level) => style.over(level),
        }
    }

    /// Issue #262 — the (first) tracked change on the paragraph mark; see
    /// [`Self::mark_revisions`] for a mark carrying several (issue #303).
    pub fn mark_revision(&self) -> Option<&Revision> {
        self.mark_revisions.first()
    }

    /// Resolved style at byte offset `at` (default if no span covers it).
    pub fn style_at(&self, at: u32) -> SpanStyle {
        self.spans
            .iter()
            .find(|s| at >= s.start && at < s.end)
            .map_or(SpanStyle::default(), |s| s.style.clone())
    }

    /// Return a copy with `patch` overlaid on the byte range `[start, end)`.
    /// Existing spans are split at the boundaries; every covered sub-range
    /// merges the patch's set fields. Adjacent equal spans are coalesced and
    /// default-only spans dropped, so the representation stays minimal.
    pub fn apply_style(&self, start: u32, end: u32, patch: SpanStyle) -> Paragraph {
        self.restyle_with(start, end, |style| style.formatted_with(patch.clone()))
    }

    /// Issue #276 — the style typing at byte `at` produces (before any
    /// sticky formatting): that of [`Self::typing_donor`], without one the
    /// paragraph mark's.
    pub fn typing_style_at(&self, at: u32) -> SpanStyle {
        /* Issue #293 — an empty paragraph has no neighbouring character:
        Word types with the paragraph MARK's run properties. */
        let Some(donor) = self.typing_donor(self.snap_offset(at)) else {
            return self
                .mark_style
                .as_deref()
                .map_or_else(SpanStyle::default, SpanStyle::for_typing);
        };
        self.span_to_continue(donor)
            .map_or_else(SpanStyle::default, |i| self.spans[i].style.for_typing())
    }

    /// The formatting the mark of this empty paragraph takes from the first
    /// text put into it ([`DocumentTree::mark_follows_text`]): that text's
    /// (`typed`), but for being hidden.
    pub fn mark_of_first_text(&self, typed: SpanStyle) -> SpanStyle {
        let vanish = match typed.vanish {
            Some(true) => self.mark_style.as_deref().and_then(|m| m.vanish),
            shown => shown,
        };
        SpanStyle {
            vanish,
            ..typed.for_typing()
        }
    }

    /// Issue #777 — the mark of the NEW paragraph Enter at the end of this
    /// one creates: [`Self::insertion_mark`] without superscript /
    /// subscript. Word for the web carries bold, italic, size, colour… of
    /// the last character into the new paragraph, but resets `vertAlign`
    /// (`small mc` + superscript `2z`, Enter, `q` → `q` is plain).
    fn enter_mark(&self, typed: SpanStyle) -> Option<Box<SpanStyle>> {
        self.insertion_mark(SpanStyle {
            vert_align: None,
            ..typed
        })
    }

    /// Issue #293 — the mark a NEW paragraph mark gets where typing
    /// produces `typed`: that formatting, all of it (issue #372: its language
    /// and kerning too). A change recorded on the text is none of the mark's.
    fn insertion_mark(&self, typed: SpanStyle) -> Option<Box<SpanStyle>> {
        self.mark_from(typed.for_typing())
    }

    /// `style` as a mark: the current mark as is when equal (`None` stays
    /// `None` for unformatted text, so an unformatted split adds no
    /// `<w:rPr>`), else a new one.
    fn mark_from(&self, style: SpanStyle) -> Option<Box<SpanStyle>> {
        if style == self.mark_style.as_deref().cloned().unwrap_or_default() {
            self.mark_style.clone()
        } else {
            Some(Box::new(style))
        }
    }

    /// The character whose formatting text put at byte `off` goes on (issue
    /// #276): the one in front of it, at the start of the paragraph the one
    /// behind it.
    ///
    /// Issue #1238 — an object (picture, note reference, text box, formula —
    /// its U+FFFC sentinel) is passed over: the text goes on behind it as in
    /// front of it, and never takes the object's own look. What is typed
    /// behind a footnote's number is not raised, and behind a picture it has
    /// no `noProof`. `None` when there are only objects, or nothing: the
    /// paragraph mark says how text looks here.
    pub(crate) fn typing_donor(&self, off: u32) -> Option<u32> {
        let (before, behind) = self.text.split_at(off as usize);
        let before = before.char_indices().rev().map(|(i, _)| i as u32);
        let behind = behind.char_indices().map(|(i, _)| off + i as u32);
        before.chain(behind).find(|&at| !self.is_object(at))
    }

    /// Is the character at byte `at` an object, not text?
    pub fn is_object(&self, at: u32) -> bool {
        self.inline_objects
            .binary_search_by_key(&at, |o| o.at)
            .is_ok()
    }

    /// Issue #276 — index of the style span text continues whose donor
    /// ([`Self::typing_donor`]) is the character at byte `donor`. `None` ⇒
    /// that character is unstyled, so the inserted text is too.
    fn span_to_continue(&self, donor: u32) -> Option<usize> {
        self.spans
            .iter()
            .position(|s| s.start <= donor && donor < s.end)
    }

    /// Issue #845 — insert `text` at byte `off` of this paragraph as typing
    /// does ([`DocumentTree::insert_text`], which this is the paragraph half
    /// of): the text continues the formatting before it, and every overlay
    /// moves by its own rule. The caller marks the paragraph dirty.
    pub fn insert_inheriting(
        &mut self,
        off: u32,
        text: &str,
        styles: &char_styles::CharacterStyles,
    ) -> TextEdit {
        /* Issue #276 — pick the span to continue on the PRE-edit
        paragraph, at the offset `splice_text` snaps to. */
        let at = self.snap_offset(off.min(self.text.len() as u32));
        let donor = self
            .typing_donor(at)
            .filter(|&donor| self.is_beside(donor, at));
        let grow = donor.and_then(|donor| self.span_to_continue(donor));
        /* Issue #293 — an empty paragraph has no character to continue:
        the typed text takes the paragraph mark's run properties. Issues
        #898 / #1238 — nor can a span grow over the object it is typed behind. */
        let given = donor
            .is_none()
            .then(|| self.typing_style_at(at))
            .filter(|s| *s != SpanStyle::default());
        /* Issue #846 — text typed at either end of a link is not part of
        it (`map_range`), so it does not look like it either. */
        let beside_link = self
            .link_left_behind(off)
            .map(|_| self.typing_style_beside_links(off, styles));
        /* Issues #199 / #106 / #252 — ONE splice drives the source
        markup here and the comment anchors below. */
        let e = self.splice_text(off, 0, text);
        /* Issue #276 — the inserted text continues the formatting of
        the character BEFORE the insertion point (at the paragraph
        start: the character after it), as in Word: the span holding
        that character grows over the insertion, every span at/after
        the point slides right. This is exactly the source run
        `SourceMarkup::note_insert` extends, so a save continues the
        source `<w:r>` (rsids included, #199) instead of minting a
        fresh unformatted one. Sticky (pending) formatting is layered
        on top by the interactive caller. */
        let off = e.at;
        let len = text.len() as u32;
        let donor = grow.map(|i| self.spans[i].style.clone());
        /* Issues #477 / #481 — a span that STRADDLES the insertion
        point without continuing over it (it begins with the object in
        front, which never passes its formatting on, see `typing_donor`)
        splits around the new text.
        Leaving it alone kept its old `end`: the span then ended
        inside the inserted text (possibly mid-character, which
        panicked the layout's span slicing) and the text after the
        insertion lost its formatting. */
        let mut tail = None;
        for (i, s) in self.spans.iter_mut().enumerate() {
            if Some(i) == grow {
                s.end += len;
            } else if s.start >= off {
                s.start += len;
                s.end += len;
            } else if s.end > off {
                tail = Some((
                    i + 1,
                    StyleRun {
                        start: off + len,
                        end: s.end + len,
                        style: s.style.clone(),
                    },
                ));
                s.end = off;
            }
        }
        if let Some((at, run)) = tail {
            self.spans.insert(at, run);
        }
        /* ... minus revision records: a donor run's tracked
        formatting change (`<w:rPrChange>`, grab bag) describes an
        edit of THAT text, not of the new text — and re-emitting it
        would duplicate its `w:id`. */
        if let Some(donor) = donor {
            let typed = donor.for_typing();
            if typed != donor {
                *self = self.set_style(off, off + len, typed);
            }
        }
        if let Some(style) = beside_link.or(given) {
            *self = self.set_style(off, off + len, style);
        }
        /* Issue #43 — FIELD anchors shift too (they render live now;
        a stale range would repaint the wrong bytes). Typing at a
        field's start boundary stays outside (shift); strictly inside
        grows the field: its result is by hand from now on (#1132). */
        self.make_room_in_fields(off, len);
        /* Issue #242 — hyperlinks follow their text the same way
        (typing at either boundary stays outside the link); a stale
        range re-anchored every link of an edited paragraph onto the
        wrong bytes on save. Issues #247 / #283 — so do the
        tracked-change overlays (a move, an ins / del read from the
        file, a formatting change): typing at a revision's start
        stays outside it (shift), strictly inside grows it, at its
        end stays outside — the ONE range rule
        (`Paragraph::shift_revisions`, through the same `TextEdit`
        the source markup and the comment anchors see).
        `tracked_insert_text` builds on this shift (a Delete it lands
        in grows and is split back around the new insertion there). */
        self.remap_range_overlays(e);
        /* Issue #69 / #80 — inline-object anchors (images, note
        references) slide right with their sentinel byte. Typing
        exactly AT the anchor inserts before it (the sentinel keeps its
        object; the typed text lands to its left), so `>=`. */
        for io in &mut self.inline_objects {
            if io.at >= off {
                io.at += len;
            }
        }
        e
    }

    /// Issue #276 — return a copy whose bytes `[start, end)` carry
    /// exactly `style` (replacing, not merging, whatever they had).
    /// Typing over a selection gives the new text the formatting of the
    /// first replaced character, as Word does.
    pub fn set_style(&self, start: u32, end: u32, style: SpanStyle) -> Paragraph {
        self.restyle_with(start, end, |_| style.clone())
    }

    /// Shared body of [`Self::apply_style`] / [`Self::set_style`]: every
    /// sub-range of `[start, end)` gets `f(current style)`.
    fn restyle_with(&self, start: u32, end: u32, f: impl Fn(SpanStyle) -> SpanStyle) -> Paragraph {
        self.restyle_pieces(start, end, &[], |_, style| f(style))
    }

    /// [`Self::restyle_with`] for a rule that also depends on WHERE the
    /// text is (issue #847): the range is cut at every offset of `edges`
    /// (char boundaries) too, and `f` gets each piece's first byte.
    fn restyle_pieces(
        &self,
        start: u32,
        end: u32,
        edges: &[u32],
        f: impl Fn(u32, SpanStyle) -> SpanStyle,
    ) -> Paragraph {
        let text_len = self.text.len() as u32;
        let start = self.snap_offset(start);
        let end = self.snap_offset(end);
        if start >= end {
            return self.clone();
        }

        /* Every boundary: text extent, the patch range, existing span edges. */
        let mut bounds: Vec<u32> = vec![0, text_len, start, end];
        bounds.extend_from_slice(edges);
        for s in &self.spans {
            bounds.push(s.start);
            bounds.push(s.end);
        }
        bounds.retain(|&b| b <= text_len);
        bounds.sort_unstable();
        bounds.dedup();

        /* Re-derive each interval's style, merging the patch where covered. */
        let mut spans: Vec<StyleRun> = Vec::new();
        for win in bounds.windows(2) {
            let (a, b) = (win[0], win[1]);
            let mut style = self.style_at(a);
            if a >= start && b <= end {
                style = f(a, style);
            }
            if style == SpanStyle::default() {
                continue;
            }
            match spans.last_mut() {
                Some(prev) if prev.end == a && prev.style == style => prev.end = b,
                _ => spans.push(StyleRun {
                    start: a,
                    end: b,
                    style,
                }),
            }
        }

        Paragraph {
            text: self.text.clone(),
            spans,
            props: self.props.clone(),
            list_item: self.list_item,
            resolved_marker: self.resolved_marker.clone(),
            resolved_list_indent: self.resolved_list_indent,
            dirty: true,
            source_xml: None,
            /* Issue #56 — `apply_style` never touches `text`, so every byte
            offset these overlays anchor to (hyperlink spans, tracked-change
            revisions, field ranges, inline objects) stays valid, and
            `style_id` / `direct_overrides` aren't offset-anchored at all.
            Clearing them here silently stripped a paragraph's hyperlinks,
            revisions, and `<w:pStyle>` binding the moment ANY character
            formatting was applied. Contrast `delete_text` / `split_at` /
            `concat` below, which clear because the offsets genuinely shift. */
            inline_objects: self.inline_objects.clone(),
            hyperlinks: self.hyperlinks.clone(),
            revisions: self.revisions.clone(),
            fields: self.fields.clone(),
            style_id: self.style_id.clone(),
            direct_overrides: self.direct_overrides.clone(),
            /* Phase 3 (#40) — not offset-anchored; formatting a marker
            paragraph must never dissolve its section break. */
            section_end: self.section_end.clone(),
            bookmarks: self.bookmarks.clone(),
            body_xml: self.body_xml.clone(),
            /* Issues #199 / #106 — no offset moves; the writer verifies
            each run's recorded `<w:rPr>` against the new style. */
            source_markup: self.source_markup.clone(),
            mark_revisions: self.mark_revisions.clone(),
            changed: Vec::new(),
            mark_style: self.mark_style.clone(),
        }
    }

    /// Normalize a wire byte offset into this paragraph's text — the
    /// crate-wide snap-down policy ([`snap_offset`], module docs).
    pub fn snap_offset(&self, offset: u32) -> u32 {
        snap_offset(&self.text, offset)
    }

    /// Byte range `[start, end)` of the word holding caret position
    /// `offset` — issue #598, the ONE word model ([`words`]): a text,
    /// punctuation or object unit plus the separators after it, so a
    /// double-click on `word` in `word, next` selects `word`, on `,` the
    /// `, `, and on a space the word that space trails. At the end of the
    /// text, the last word. `offset` is clamped to a char boundary.
    pub fn word_bounds(&self, offset: u32) -> (u32, u32) {
        let off = self.snap_offset(offset) as usize;
        let (start, end) = words::word_at(&self.text, off);
        (start as u32, end as u32)
    }

    /// Return a copy with bytes `[s, e)` removed. Style spans are clipped and
    /// shifted across the deletion.
    pub fn delete_text(&self, s: u32, e: u32) -> Paragraph {
        let s = self.snap_offset(s);
        let e = self.snap_offset(e);
        if s >= e {
            return self.clone();
        }
        let mut text = self.text.clone();
        text.replace_range(s as usize..e as usize, "");
        let gap = e - s;
        let mut markup = self.source_markup.clone();
        SourceMarkup::note_delete(&mut markup, self.text.len() as u32, s, e);
        /* Map a pre-delete offset to its post-delete position. */
        let map = |p: u32| -> u32 {
            if p <= s {
                p
            } else if p >= e {
                p - gap
            } else {
                s
            }
        };
        let mut spans = Vec::new();
        for run in &self.spans {
            let (ns, ne) = (map(run.start), map(run.end));
            if ns < ne {
                spans.push(StyleRun {
                    start: ns,
                    end: ne,
                    style: run.style.clone(),
                });
            }
        }
        /* Issue #43 (field engine) — FIELD overlays are remapped, not
        dropped: a PAGE field in a footer must survive the user editing
        around it. Rules: strictly before the gap → unchanged; strictly
        after → shift left; fully CONTAINING the gap → shrink (Word
        keeps a field whose cached result you edit); anything crossing
        a gap boundary → drop (the atom is broken). Hyperlink/revision/
        inline-object remapping stays out of scope (issue #56). */
        let mut fields = Vec::new();
        for f in &self.fields {
            if !f.is_local() {
                /* Issue #81 — a multi-paragraph field end is a POINT
                (Head: its `begin` at `start`; Tail: its `end` at `end`),
                not an atom: it survives every edit, clamped into the
                gap's start when the gap swallowed it. */
                let map = |o: u32| {
                    if o >= e {
                        o - gap
                    } else if o > s {
                        s
                    } else {
                        o
                    }
                };
                let (ns, ne) = (map(f.start), map(f.end));
                fields.push(Field {
                    start: ns,
                    end: ne.max(ns),
                    ..f.clone()
                });
            } else if f.end <= s {
                fields.push(f.clone());
            } else if f.start >= e {
                fields.push(Field {
                    start: f.start - gap,
                    end: f.end - gap,
                    ..f.clone()
                });
            } else if f.start <= s && f.end >= e {
                let mut nf = Field {
                    start: f.start,
                    end: f.end - gap,
                    ..f.clone()
                };
                nf.note_by_hand();
                if nf.start < nf.end {
                    fields.push(nf);
                }
            }
        }
        /* Issue #69 — INLINE OBJECTS are remapped like fields: an anchor
        strictly before the gap is unchanged, one at/after the gap's end
        shifts left, and one whose sentinel byte lies inside the gap is
        dropped together with its sentinel (deleting the anchor deletes
        the object — Word semantics; for a floating image the object
        leaves the page with it). Before #69 this rebuild cleared the
        whole list, orphaning the surviving U+FFFC sentinels as tofu. */
        let inline_objects: Vec<InlineObject> = self
            .inline_objects
            .iter()
            .filter_map(|o| {
                if o.at < s {
                    Some(o.clone())
                } else if o.at >= e {
                    Some(InlineObject {
                        at: o.at - gap,
                        kind: o.kind.clone(),
                        anchor: o.anchor.clone(),
                        source_xml: o.source_xml.clone(),
                        drawing: o.drawing.clone(),
                        look: o.look.clone(),
                    })
                } else {
                    None
                }
            })
            .collect();
        let mut out = Paragraph {
            text,
            spans,
            props: self.props.clone(),
            list_item: self.list_item,
            resolved_marker: self.resolved_marker.clone(),
            resolved_list_indent: self.resolved_list_indent,
            dirty: true,
            source_xml: None,
            /* Inline objects are remapped above (issue #69) — an anchor is
            a single sentinel byte, so the remap is exact (issue #80: a
            footnote reference survives editing the words around it).
            Issue #292 — hyperlinks and revisions are remapped below,
            through the same edit record (they used to be cleared: the
            old #56 limitation). */
            inline_objects,
            hyperlinks: self.hyperlinks.clone(),
            revisions: self.revisions.clone(),
            fields,
            /* Issue #277 — the paragraph style binding and the direct
            paragraph formatting are not offset-anchored (same class as
            `apply_style`, issue #56): deleting characters inside a
            Heading must not demote it to an unstyled paragraph. */
            style_id: self.style_id.clone(),
            direct_overrides: self.direct_overrides.clone(),
            /* Phase 3 (#40) — NOT cleared with the overlays above: the
            marker has no byte offsets and the paragraph mark survives
            an in-paragraph character deletion. */
            section_end: self.section_end.clone(),
            bookmarks: self.bookmarks.clone(),
            body_xml: self.body_xml.clone(),
            source_markup: markup,
            /* Issue #262 — the paragraph mark is untouched. */
            mark_revisions: self.mark_revisions.clone(),
            changed: Vec::new(),
            mark_style: self.mark_style.clone(),
        };
        out.remap_range_overlays(TextEdit {
            at: s,
            removed: gap,
            inserted: 0,
        });
        out
    }

    /// Split into `[0, at)` and `[at, len)`. Spans straddling `at` are split.
    pub fn split_at(&self, at: u32) -> (Paragraph, Paragraph) {
        self.split_controls_too(at, ControlCut::Open)
    }

    /// [`Self::split_at`] with `cut` for the content controls it goes through.
    pub(crate) fn split_controls_too(&self, at: u32, cut: ControlCut) -> (Paragraph, Paragraph) {
        self.split_typing(at, self.typing_style_at(at), cut)
    }

    /// [`Self::split_at`] where typing at `at` produces `typed`: the
    /// formatting an empty half's mark takes. Enter passes the document's
    /// answer ([`Self::typing_style_beside_links`]), which knows links.
    pub(crate) fn split_typing(
        &self,
        at: u32,
        typed: SpanStyle,
        cut: ControlCut,
    ) -> (Paragraph, Paragraph) {
        let at = self.snap_offset(at);
        self.split_in_slot(at, self.slot_for_text(at), typed, cut)
    }

    /// [`Self::split_at`] beside an end of a field over several paragraphs: of
    /// the ends at `at`, those in front of `fields[slot]` go left.
    pub(crate) fn split_beside_end(&self, at: u32, slot: usize) -> (Paragraph, Paragraph) {
        let typed = self.typing_style_at(at);
        self.split_in_slot(self.snap_offset(at), slot, typed, ControlCut::Open)
    }

    fn split_in_slot(
        &self,
        at: u32,
        slot: usize,
        typed: SpanStyle,
        cut: ControlCut,
    ) -> (Paragraph, Paragraph) {
        let (markup_left, markup_right) =
            SourceMarkup::split_at(&self.source_markup, self.text.len() as u32, at, cut);
        let mut left = Vec::new();
        let mut right = Vec::new();
        for run in &self.spans {
            if run.start < at {
                left.push(StyleRun {
                    start: run.start,
                    end: run.end.min(at),
                    style: run.style.clone(),
                });
            }
            if run.end > at {
                right.push(StyleRun {
                    start: run.start.max(at) - at,
                    end: run.end - at,
                    style: run.style.clone(),
                });
            }
        }
        /* Splitting shifts every offset in the right half to be relative to
        `at` — the same "offsets genuinely shift" class as `delete_text`
        (see its comment). Hyperlinks and revisions remap through the
        edit each half is (issue #292, below): a link or a tracked change
        straddling the split point continues on both halves. FIELDS remap
        (issue #43): whole-side fields survive, one straddling the split
        point has its beginning left and its end right (#1133). */
        let mut fields_left = Vec::new();
        let mut fields_right = Vec::new();
        for (i, f) in self.fields.iter().enumerate() {
            /* Issue #81 — a Head's `begin` stays left when it sits before the
            split (its region now continues through the new right paragraph),
            otherwise it moves right; a Tail's `end` stays left when it sits
            at/before the split, unless its own `begin` moves (#1171). */
            let left = match f.place() {
                Some(place) => place < at || place == at && i < slot,
                None => f.end <= at,
            };
            match f.span {
                Some(FieldSpan::Head) if left => fields_left.push(Field {
                    end: at,
                    ..f.clone()
                }),
                Some(FieldSpan::Head) => fields_right.push(Field {
                    start: f.start - at,
                    end: (f.end.max(f.start)) - at,
                    ..f.clone()
                }),
                Some(FieldSpan::Tail) if left => fields_left.push(Field {
                    start: 0,
                    ..f.clone()
                }),
                Some(FieldSpan::Tail) => fields_right.push(Field {
                    start: 0,
                    end: f.end - at,
                    ..f.clone()
                }),
                None if left => fields_left.push(f.clone()),
                None if f.start >= at => fields_right.push(Field {
                    start: f.start - at,
                    end: f.end - at,
                    ..f.clone()
                }),
                /* Issue #1133 — the field goes on over the new mark. Of two
                that end at one place the inner one ends first. */
                None => {
                    let (head, tail) = f.cut_at(at);
                    fields_left.push(head);
                    fields_right.insert(0, tail);
                }
            }
        }
        /* Issue #80 — inline objects travel with the half that holds
        their sentinel (an anchor is one byte, so nothing straddles). */
        let mut objects_left = Vec::new();
        let mut objects_right = Vec::new();
        for o in &self.inline_objects {
            if o.at < at {
                objects_left.push(o.clone());
            } else {
                objects_right.push(InlineObject {
                    at: o.at - at,
                    kind: o.kind.clone(),
                    anchor: o.anchor.clone(),
                    source_xml: o.source_xml.clone(),
                    drawing: o.drawing.clone(),
                    look: o.look.clone(),
                });
            }
        }
        /* Issue #293 — an EMPTY half is where the caret lands to type: its
        mark takes the insertion formatting at the split point (Word: Enter
        at the end of a bold run types bold in the new paragraph; Enter at
        a paragraph start gives the empty paragraph above the first
        character's format). A non-empty half keeps the original mark.
        Issue #777 — the new paragraph after Enter at the END drops
        superscript / subscript ([`Self::enter_mark`]). */
        let len = self.text.len() as u32;
        let (left_mark, right_mark) = (
            if at == 0 && len > 0 {
                self.insertion_mark(typed.clone())
            } else {
                self.mark_style.clone()
            },
            if at == len {
                self.enter_mark(typed)
            } else {
                self.mark_style.clone()
            },
        );
        let mut halves = (
            Paragraph {
                text: self.text[..at as usize].to_owned(),
                spans: left,
                props: self.props.clone(),
                list_item: self.list_item,
                resolved_marker: self.resolved_marker.clone(),
                resolved_list_indent: self.resolved_list_indent,
                dirty: true,
                source_xml: None,
                inline_objects: objects_left,
                hyperlinks: self.hyperlinks.clone(),
                revisions: self.revisions.clone(),
                fields: fields_left,
                /* Issue #277 — both halves keep the paragraph style and
                the direct paragraph formatting (Word: a mid-paragraph
                split leaves two paragraphs in the same style). The
                next-style rule for Enter at the paragraph END is
                `DocumentTree::split_paragraph`'s business, not this
                primitive's (a clipboard slice must keep the style). */
                style_id: self.style_id.clone(),
                direct_overrides: self.direct_overrides.clone(),
                /* Phase 3 (#40) — the LEFT half receives a brand-new
                paragraph mark; the original mark (and any section
                marker riding it) belongs to the right half. */
                section_end: None,
                /* Issue #81 — paragraph-scoped bookmarks anchor at the
                paragraph START, which the left half keeps. */
                bookmarks: self.bookmarks.clone(),
                /* Issue #120 — the leading envelope markup stays with the
                left half, the trailing markup moves right with the mark:
                a content control wrapping the paragraph wraps both halves. */
                body_xml: BodyPassthrough::before_only(&self.body_xml),
                source_markup: markup_left,
                /* Issue #262 — a fresh mark for the left half. */
                mark_revisions: Vec::new(),
                changed: Vec::new(),
                mark_style: left_mark,
            },
            Paragraph {
                text: self.text[at as usize..].to_owned(),
                spans: right,
                props: self.props.clone(),
                list_item: self.list_item,
                resolved_marker: self.resolved_marker.clone(),
                resolved_list_indent: self.resolved_list_indent,
                dirty: true,
                source_xml: None,
                /* Issue #506 — the right half's objects (computed above)
                used to be dropped here: Enter, a paste or a cross-paragraph
                delete left of a picture lost it (an orphan U+FFFC stayed in
                the text), and a clipboard slice starting at a picture
                carried no `<img>`. */
                inline_objects: objects_right,
                hyperlinks: self.hyperlinks.clone(),
                revisions: self.revisions.clone(),
                fields: fields_right,
                style_id: self.style_id.clone(),
                direct_overrides: self.direct_overrides.clone(),
                /* Phase 3 (#40) — the ORIGINAL paragraph mark terminates
                the right half, so a section marker travels with it. */
                section_end: self.section_end.clone(),
                bookmarks: Vec::new(),
                body_xml: BodyPassthrough::after_only(&self.body_xml),
                source_markup: markup_right,
                /* Issue #262 — the original mark ends the right half. */
                mark_revisions: self.mark_revisions.clone(),
                changed: Vec::new(),
                mark_style: right_mark,
            },
        );
        /* Issue #292 — each half is the original minus the other one:
        the hyperlinks remap through that edit record. Issues #301 / #292
        — the text revisions are cut ONCE, here, by
        `tracked::split_revisions` (the right piece of a straddling change
        gives up its source `w:id`: two wrappers must not share one), so
        every split — Enter, tracked Enter, a cross-paragraph delete's
        halves, a clipboard slice — carries them the same way. */
        halves.0.remap_range_overlays(TextEdit {
            at,
            removed: len - at,
            inserted: 0,
        });
        halves.1.remap_range_overlays(TextEdit {
            at: 0,
            removed: at,
            inserted: 0,
        });
        (halves.0.revisions, halves.1.revisions) = tracked::split_revisions(&self.revisions, at);
        halves
    }

    /// Append `other` to a copy of `self`, shifting `other`'s offsets
    /// right — the paragraph merge behind Backspace at a paragraph start,
    /// Delete at a paragraph end, a cross-paragraph deletion and the
    /// edges of a multi-paragraph paste.
    ///
    /// Issue #292 — Word semantics for the PARAGRAPH formatting: the
    /// merged paragraph keeps `self`'s (the head's) paragraph style,
    /// direct paragraph formatting, resolved properties (alignment,
    /// direction, …) and list binding, and the source paragraph identity
    /// (`w14:paraId`, rsids and the recorded `<w:pPr>`, issue #199: the
    /// left ids win). One exception, as in Word: an EMPTY head merges
    /// away without imposing anything — the result is the tail's
    /// paragraph (Backspace at the start of a heading that follows an
    /// empty paragraph leaves the heading a heading). Both sides'
    /// hyperlinks, revisions, fields and inline objects survive, the
    /// tail's shifted through one [`TextEdit`] (`remap_range_overlays`).
    ///
    /// The paragraph MARK is the tail's: `section_end` and `mark_revision`
    /// travel with it (the head's mark is the one deleted).
    pub fn concat(&self, other: &Paragraph) -> Paragraph {
        let shift = self.text.len() as u32;
        let mut text = self.text.clone();
        text.push_str(&other.text);
        let mut spans = self.spans.clone();
        for run in &other.spans {
            let (start, end) = (run.start + shift, run.end + shift);
            let halved = |h: &&mut StyleRun| {
                start == shift && h.end == shift && h.start < shift && h.style == run.style
            };
            /* The two halves of a span a split cut are one again. */
            match spans.last_mut().filter(halved) {
                Some(h) => h.end = end,
                None => spans.push(StyleRun {
                    start,
                    end,
                    style: run.style.clone(),
                }),
            }
        }
        /* FIELDS remap (issue #43): both sides' fields survive, tail's
        shifted right. */
        let mut fields = self.fields.clone();
        /* Issue #81 — a multi-paragraph Head runs to the paragraph end,
        which the merge just moved. */
        for f in fields.iter_mut() {
            if f.span == Some(FieldSpan::Head) {
                f.end = text.len() as u32;
            }
        }
        for f in &other.fields {
            fields.push(Field {
                start: f.start + shift,
                end: f.end + shift,
                ..f.clone()
            });
        }
        cut_fields::join_cut_fields(&mut fields, self.fields.len());
        let mut bookmarks = self.bookmarks.clone();
        bookmarks.extend(other.bookmarks.iter().cloned());
        /* Issue #80 — both sides' inline objects survive; the tail's
        anchors shift right with its text. */
        let mut inline_objects = self.inline_objects.clone();
        for o in &other.inline_objects {
            inline_objects.push(InlineObject {
                at: o.at + shift,
                kind: o.kind.clone(),
                anchor: o.anchor.clone(),
                source_xml: o.source_xml.clone(),
                drawing: o.drawing.clone(),
                look: o.look.clone(),
            });
        }
        /* Issue #292 — the tail's range overlays through the edit the merge
        is for them: the head's bytes inserted in front. */
        let mut tail_overlays = Paragraph {
            hyperlinks: other.hyperlinks.clone(),
            revisions: other.revisions.clone(),
            ..Paragraph::default()
        };
        tail_overlays.remap_range_overlays(TextEdit {
            at: 0,
            removed: 0,
            inserted: shift,
        });
        let mut hyperlinks = self.hyperlinks.clone();
        join_at_seam(&mut hyperlinks, tail_overlays.hyperlinks, shift, |h, t| {
            /* Issue #894 — two objects are never one link. */
            !h.in_drawing && !t.in_drawing && h.target == t.target && h.attrs == t.attrs
        });
        let mut revisions = self.revisions.clone();
        join_at_seam(&mut revisions, tail_overlays.revisions, shift, |h, t| {
            h.kind == t.kind
                && h.author == t.author
                && h.date == t.date
                && h.prev_attrs == t.prev_attrs
                && h.move_name == t.move_name
                && (t.id.is_none() || t.id == h.id)
        });
        /* Issue #292 — whose paragraph formatting survives: the head's,
        unless the head is empty (it merges away). */
        let fmt = if self.text.is_empty() { other } else { self };
        let mut source_markup = SourceMarkup::concat(
            &self.source_markup,
            self.text.len() as u32,
            &other.source_markup,
            other.text.len() as u32,
        );
        if self.text.is_empty()
            && let Some(m) = source_markup.as_deref_mut()
        {
            /* The surviving paragraph is the tail's: its identity and its
            recorded `<w:pPr>` (verified against its props on write). */
            let t = other.source_markup.as_deref();
            m.attrs = t.map(|t| t.attrs.clone()).unwrap_or_default();
            m.ppr = t.and_then(|t| t.ppr.clone());
        }
        Paragraph {
            text,
            spans,
            props: fmt.props.clone(),
            list_item: fmt.list_item,
            resolved_marker: fmt.resolved_marker.clone(),
            resolved_list_indent: fmt.resolved_list_indent,
            dirty: true,
            source_xml: None,
            inline_objects,
            hyperlinks,
            revisions,
            fields,
            style_id: fmt.style_id.clone(),
            direct_overrides: fmt.direct_overrides.clone(),
            /* Phase 3 (#40) — DELIBERATELY the tail's, whatever `fmt` is:
            the surviving paragraph mark for `section_end` purposes is the
            TAIL's. A merge deletes the HEAD's mark, and with it any
            section break riding that mark — Word-exact (deleting a
            section break makes the preceding text adopt the FOLLOWING
            section's properties). Do not "fix" this to self.*. */
            section_end: other.section_end.clone(),
            bookmarks,
            /* Issue #120 — the merged block sits where both did: it keeps
            the HEAD's leading envelope markup and the TAIL's trailing
            markup, so a content control wrapping both still wraps the
            merge. */
            body_xml: BodyPassthrough::merged(&self.body_xml, &other.body_xml),
            source_markup,
            /* Issue #262 — the head's mark is the one deleted: the
            surviving mark (and its tracked change) is the tail's. */
            mark_revisions: other.mark_revisions.clone(),
            changed: Vec::new(),
            mark_style: fmt.mark_style.clone(),
        }
    }

    /// Issue #43 (design review M5) — replace byte range `[start, end)`
    /// with `replacement`, remapping EVERY overlay with the full
    /// clamp-and-drop-degenerate discipline:
    ///
    /// - offsets ≤ `start` are unchanged; offsets ≥ `end` shift by the
    ///   length delta;
    /// - a START boundary strictly inside the range clamps to `start`,
    ///   an END boundary strictly inside clamps to `start + rep_len`
    ///   (a span reaching into the replaced text stretches over the
    ///   whole replacement — visually closest for bold-over-a-field);
    /// - degenerate results (`start >= end`) are dropped;
    /// - an inline-object anchor strictly inside the range is dropped
    ///   (its sentinel byte no longer exists).
    ///
    /// This is the field-resolution splice primitive: the per-page
    /// reshape and the body substitution pass both run it on CLONES
    /// destined for layout — it deliberately does NOT set `dirty` or
    /// clear `source_xml` (the model text is not being edited). The source
    /// markup goes along ([`SourceMarkup::note_replace`]): what is laid out
    /// is read like any other text.
    pub fn with_spliced_range(&self, start: u32, end: u32, replacement: &str) -> Paragraph {
        let start = self.snap_offset(start);
        let end = self.snap_offset(end).max(start);
        let rep_len = replacement.len() as u32;
        let old_len = end - start;
        let mut text = self.text.clone();
        text.replace_range(start as usize..end as usize, replacement);
        let map_start = |o: u32| -> u32 {
            if o <= start {
                o
            } else if o >= end {
                o - old_len + rep_len
            } else {
                start
            }
        };
        let map_end = |o: u32| -> u32 {
            if o <= start {
                o
            } else if o >= end {
                o - old_len + rep_len
            } else {
                start + rep_len
            }
        };
        let mut out = self.clone();
        out.text = text;
        SourceMarkup::note_replace(
            &mut out.source_markup,
            self.text.len() as u32,
            start,
            end,
            rep_len,
        );
        /* Of the looks that meet inside the range, the first has the whole
        replacement: two over the same text would say it twice. */
        let mut taken = 0;
        out.spans = self
            .spans
            .iter()
            .filter_map(|s| {
                let (ns, ne) = (map_start(s.start).max(taken), map_end(s.end));
                (ns < ne).then(|| {
                    taken = ne;
                    StyleRun {
                        start: ns,
                        end: ne,
                        style: s.style.clone(),
                    }
                })
            })
            .collect();
        out.hyperlinks = self
            .hyperlinks
            .iter()
            /* Issue #894 — an object takes its own link with it. */
            .filter(|h| !(h.in_drawing && start <= h.start && h.end <= end))
            .filter_map(|h| {
                let (ns, ne) = (map_start(h.start), map_end(h.end));
                (ns < ne).then(|| Hyperlink {
                    start: ns,
                    end: ne,
                    ..h.clone()
                })
            })
            .collect();
        /* Issue #283 — revisions through the one range rule. */
        out.revisions = revisions_through_edit(
            &self.revisions,
            TextEdit {
                at: start,
                removed: old_len,
                inserted: rep_len,
            },
        );
        out.fields = self
            .fields
            .iter()
            .filter_map(|f| {
                let (ns, ne) = (map_start(f.start), map_end(f.end));
                /* Issue #81 — multi-paragraph ends are points: keep. */
                (ns < ne || !f.is_local()).then(|| Field {
                    start: ns,
                    end: ne.max(ns),
                    ..f.clone()
                })
            })
            .collect();
        out.inline_objects = self
            .inline_objects
            .iter()
            .filter(|o| o.at <= start || o.at >= end)
            .map(|o| InlineObject {
                at: map_start(o.at),
                kind: o.kind.clone(),
                anchor: o.anchor.clone(),
                source_xml: o.source_xml.clone(),
                drawing: o.drawing.clone(),
                look: o.look.clone(),
            })
            .collect();
        out
    }

    /// Byte offset of the UAX-#29 extended grapheme cluster boundary
    /// immediately before `o` (clamped to 0). Audit gap B.H1 — stepping
    /// by Unicode scalar (`char`) bisects Arabic harakat, Devanagari
    /// conjuncts, emoji ZWJ sequences; grapheme stepping keeps each
    /// user-perceived character atomic, so the caret never rests between a
    /// letter and its marks. A Backspace is finer:
    /// [`Self::backspace_offset`].
    pub fn prev_offset(&self, o: u32) -> u32 {
        use unicode_segmentation::UnicodeSegmentation;
        let o = self.snap_offset(o) as usize;
        self.text[..o]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i as u32)
    }

    /// Issue #776 — the byte offset ONE Backspace at `o` deletes back to:
    /// the start of the combining mark right before `o` (a haraka, a Hebrew
    /// point, a combining accent goes alone, its letter stays; issue #811 —
    /// so does a ZWNJ / ZWJ), else the start of the grapheme cluster, like
    /// [`Self::prev_offset`]. The rule and what stays whole (emoji,
    /// objects, …): the `backspace` module.
    pub fn backspace_offset(&self, o: u32) -> u32 {
        let o = self.snap_offset(o);
        let start = self.prev_offset(o);
        let (cluster, rest) = (
            &self.text[start as usize..o as usize],
            &self.text[o as usize..],
        );
        start + backspace::backspace_start(cluster, rest.chars().next()) as u32
    }

    /// Byte offset of the UAX-#29 extended grapheme cluster boundary
    /// immediately after `o` (clamped to len). See [`Self::prev_offset`]
    /// for the symmetric rationale.
    pub fn next_offset(&self, o: u32) -> u32 {
        use unicode_segmentation::UnicodeSegmentation;
        let o = self.snap_offset(o) as usize;
        self.text[o..]
            .grapheme_indices(true)
            .nth(1)
            .map_or(self.text.len() as u32, |(rel_i, _)| (o + rel_i) as u32)
    }
}

/* ===================================================================
Phase 5 PR 1 — Table model
==================================================================== */

/// Border line style (`<w:val>` on `<w:left>` / `<w:top>` / …).
/// Phase 5 PR 1 ships the common subset; `Other` preserves the
/// original token for round-trip.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    Single,
    Double,
    Dotted,
    Dashed,
    None,
    Other(String),
}

/// One border edge stroke. `size_eighth_pt` is `<w:sz>` (eighths of a
/// point — the OOXML unit); divide by 8 to get points, by 6 to get px
/// at 96 DPI.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct BorderStroke {
    pub style: BorderStyle,
    pub size_eighth_pt: u16,
    pub color: Option<[u8; 4]>,
    /// Issue #419 — `w:space`: the gap between the border and the text,
    /// in points. `None` = not written. Skipped when `None` (and the two
    /// flags below when off), so a pre-#419 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_pt: Option<u16>,
    /// Issue #419 — `w:shadow`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
    /// Issue #419 — `w:frame`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frame: bool,
    /// Issue #1060 — `w:themeColor` / `w:themeTint` / `w:themeShade`: stands
    /// over [`Self::color`], which producers cache beside it. Whoever draws the
    /// line asks [`Self::in_theme`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<Box<ThemeColorRef>>,
}

/// Issue #352 — which paragraph-border edges the source spelled with the
/// logical `<w:start>` / `<w:end>` (ISO 29500) instead of the physical
/// `<w:left>` / `<w:right>`. The reader maps a logical edge to the
/// physical side by the paragraph's direction (start = left in LTR, right
/// in RTL); the writer re-emits the leading / trailing edge under the
/// logical name while the flag is set, so a regenerated paragraph keeps
/// the source spelling. Default (both `false`) is invisible to snapshots.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct BorderSpelling {
    pub start: bool,
    pub end: bool,
}

impl BorderSpelling {
    pub fn is_default(&self) -> bool {
        !self.start && !self.end
    }
}

/// Per-edge border strokes for a `<w:tcBorders>` or `<w:tblBorders>`.
/// `inside_h` / `inside_v` only apply when carried at the table level
/// (`<w:tblBorders>`); cell-level borders ignore them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CellBorders {
    pub top: Option<BorderStroke>,
    pub left: Option<BorderStroke>,
    pub bottom: Option<BorderStroke>,
    pub right: Option<BorderStroke>,
    pub inside_h: Option<BorderStroke>,
    pub inside_v: Option<BorderStroke>,
    /// Issue #988 — the lines across a cell (`<w:tl2br>`, `<w:tr2bl>`, only
    /// in `<w:tcBorders>`), from its top left and its top right corner. They
    /// say left and right of the page, in a right-to-left table too: MS-DOC's
    /// `TableBrcOperand` calls the side borders "logical" and these not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tl2br: Option<BorderStroke>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tr2bl: Option<BorderStroke>,
}

/// `<w:tblCellMar>` (table default) or `<w:tcMar>` (per-cell override)
/// cell padding. Per-edge `Option<i32>` because OOXML lets each edge
/// override independently — a `<w:tcMar>` carrying only `<w:left>` and
/// `<w:right>` inherits top/bottom from the table default, which itself
/// can also leave edges unset: [`CellMargins::over`] folds the levels
/// ([`resolve_table_format`]), [`CellMargins::resolved`] says what an edge
/// nobody named is.
///
/// `default()` is all-`None` — meaning every edge inherits.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(default)]
pub struct CellMargins {
    pub top_twips: Option<i32>,
    pub left_twips: Option<i32>,
    pub bottom_twips: Option<i32>,
    pub right_twips: Option<i32>,
}

/// Fully-resolved per-edge padding the layout solver consumes
/// ([`CellMargins::resolved`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResolvedCellMargins {
    pub top_twips: i32,
    pub left_twips: i32,
    pub bottom_twips: i32,
    pub right_twips: i32,
}

/// `<w:tcW>` / `<w:tblW>` width — twips, percent (50-thousandths per
/// OOXML), auto (content-driven), or nil (no width).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellWidth {
    Dxa(i32),
    Pct(u16),
    Auto,
    Nil,
}

/// `<w:vMerge>` — vertical merge role.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VMergeRole {
    /// Independent cell.
    #[default]
    None,
    /// Top of a vertical span; renders its content, spans down through
    /// every `Continue` cell directly below.
    Restart,
    /// Placeholder; content is ignored at render time (the `Restart`
    /// cell visually owns the merged block).
    Continue,
}

/// `<w:vAlign>` — vertical alignment of a cell's blocks within the
/// cell bounding box.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// `<w:trHeight>` row height. `hRule` decides whether the value is a
/// minimum, exact, or auto-fit.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHeight {
    Auto,
    AtLeast { twips: i32 },
    Exact { twips: i32 },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct RowProperties {
    pub height: Option<RowHeight>,
    /// `<w:cantSplit/>` — row cannot break across pages. Phase 5a
    /// treats this as implicit-on for every row (no mid-row pagination
    /// yet). Carried verbatim for round-trip. Issue #735 — `CT_OnOff`:
    /// `w:val="0"` / `"false"` / `"off"` reads `false`, exactly like an
    /// absent element (the writer re-spells a source's explicit OFF).
    /// Whether the row HAS it is [`RowFormat`]'s, over its table's style.
    pub cant_split: bool,
    /// `<w:tblHeader/>` — row repeats at the top of every page after
    /// a break. Phase 5a captures but does not honour. Issue #735 — read
    /// like [`Self::cant_split`].
    pub header: bool,
    /// Issue #84 — unmodeled `<w:trPr>` children, verbatim. See
    /// [`GrabBag`].
    pub grab_bag: Option<Box<GrabBag>>,
    /// Issue #365 — the row's tracked changes: `<w:trPr><w:ins/>` (a
    /// tracked row insertion) / `<w:del/>` (a tracked row deletion), in
    /// source order — a row one reviewer inserted and another deleted
    /// carries both (the #303 rule for paragraph marks). `start` / `end`
    /// are unused. They are `CT_TrPr` children, so they live with the
    /// row properties: the verified `<w:trPr>` passthrough (issue #248)
    /// re-emits the source bytes only while they are unchanged. Accepting
    /// a deletion / rejecting an insertion removes the row
    /// ([`DocumentTree::resolve_revisions`]). Skipped when empty, so a
    /// pre-#365 snapshot encodes unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<Revision>,
    /// Issue #986 — `<w:gridBefore>`: how many grid columns the row skips
    /// before its first cell ([`TableRow::grid_extents`] counts them).
    /// Skipped when 0, so an older snapshot encodes unchanged.
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub grid_before: u8,
    /// Issue #986 — `<w:gridAfter>`: how many it skips behind its last one.
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub grid_after: u8,
    /// Issue #986 — `<w:wBefore>`: the preferred width of the columns
    /// skipped in front. Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_before: Option<CellWidth>,
    /// Issue #986 — `<w:wAfter>`: of those skipped behind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_after: Option<CellWidth>,
    /// Issue #726 — the row spells [`Self::cant_split`] / [`Self::header`]
    /// OFF itself: the override of a table style that turns it on, like
    /// [`TableProperties::bidi_visual_off`]. Skipped when `false`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cant_split_off: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub header_off: bool,
    /// Issue #877 — `<w:tblCellSpacing>` of the row: over the table's
    /// ([`TableProperties::cell_spacing`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_spacing: Option<CellWidth>,
    /// Issue #660 — how the row was set before a tracked change
    /// ([`crate::PropsChange`]).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<PropsChange<Self>>>,
    /// Issue #1062 — `<w:tblPrEx>`: what the row says over its table.
    /// Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exceptions: Option<Box<RowExceptions>>,
    /// Issue #1062 — `<w:jc>`: a typed view of the element in
    /// [`Self::grab_bag`], like [`TableProperties::look`]. Skipped when
    /// `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
}

impl TableRow {
    /// Issue #365 — the row's first tracked change (see
    /// [`RowProperties::revisions`] for a row carrying several).
    pub fn revision(&self) -> Option<&Revision> {
        self.props.revisions.first()
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct CellProperties {
    pub grid_span: u8,
    pub v_merge: VMergeRole,
    pub width: Option<CellWidth>,
    pub borders: Option<CellBorders>,
    /// `<w:shd w:fill>`; [`text_ground::NO_COLOR`] is Word's "no fill" (issue
    /// #955). What the cell shows: [`resolve_cell_shading`].
    pub shading: Option<[u8; 4]>,
    /// Issue #1060 — the rest of the `<w:shd>`: its pattern and the colours
    /// of the theme it names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shading_pattern: Option<Box<ShadingPattern>>,
    pub v_align: VerticalAlign,
    /// Phase 2 audit (gap B.1) — `<w:tcMar>` per-cell padding override.
    /// `None` ⇒ inherit from the table's `<w:tblCellMar>`; an explicit
    /// `Some` value wins per edge ([`CellMargins::over`]).
    pub cell_margins: Option<CellMargins>,
    /// Issue #726 — the cell spells `<w:vAlign w:val="top"/>` itself: the
    /// override of a table style that aligns it otherwise. Skipped when
    /// `false`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub v_align_top: bool,
    /// Issue #1061 — how its text runs.
    #[serde(skip_serializing_if = "CellTextFlow::is_silent")]
    pub text: CellTextFlow,
    /// Issue #84 — unmodeled `<w:tcPr>` children, verbatim. See
    /// [`GrabBag`].
    pub grab_bag: Option<Box<GrabBag>>,
    /// Issue #660 — how the cell was set before a tracked change
    /// ([`crate::PropsChange`]).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<PropsChange<Self>>>,
}

/// Audit gap A.M8 — `<w:tblLayout w:type>`. `Autofit` (Word's
/// default) measures cell content and distributes column widths to
/// fit the available band; `Fixed` honours `<w:tblGrid>` verbatim
/// regardless of content.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableLayout {
    #[default]
    Autofit,
    Fixed,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TableProperties {
    pub width: Option<CellWidth>,
    pub alignment: Option<Alignment>,
    pub indent_twips: i32,
    /// Issue #726 — the table spells a `<w:tblInd>` of 0 / an autofit
    /// `<w:tblLayout>` itself, which overrides its style's
    /// ([`Self::own_indent`], [`Self::own_layout`]). Skipped when `false`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub indent_stated: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub autofit_stated: bool,
    pub borders: Option<CellBorders>,
    pub cell_margins: CellMargins,
    pub table_style_id: Option<String>,
    /// Audit gap A.M8 — `<w:tblLayout w:type="autofit|fixed"/>`.
    /// Default `Autofit` matches Word's behaviour when the element
    /// is absent.
    pub layout: TableLayout,
    /// Issue #79 — `<w:tblPr><w:bidiVisual/>` (ECMA-376 §17.4.1): the
    /// table is presented right-to-left — grid column 1 is the visually
    /// rightmost column, and the start/end (`left`/`right`) cell edges
    /// (borders, margins) resolve to the right/left visual edges. Purely
    /// visual: the grid, spans, the logical cell order in `rows` (and so
    /// Tab order) are unchanged. `true` = the table spells the flag ON
    /// itself. Whether the table IS right-to-left is
    /// [`Self::is_bidi_visual`] over its table style (issue #786), never
    /// this field alone.
    pub bidi_visual: bool,
    /// Issue #786 — the table spells the flag OFF itself
    /// (`<w:bidiVisual w:val="0"/>`): the override of a table style that
    /// turns it on. Meaningless beside [`Self::bidi_visual`] (ON wins).
    /// Skipped when `false`, so a pre-#786 snapshot encodes unchanged.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bidi_visual_off: bool,
    /// Issue #84 — unmodeled `<w:tblPr>` children (`<w:tblLook>`,
    /// `<w:tblpPr>`, …), verbatim. See [`GrabBag`].
    pub grab_bag: Option<Box<GrabBag>>,
    /// Issue #356 — `<w:tblLook>`: which conditional parts of the table
    /// style apply (`None`: no element, every flag off). READ-ONLY like
    /// `ParaProperties::widow_control`: the element rides [`Self::grab_bag`]
    /// verbatim and the writer never spells it from here, so the field is
    /// a typed view of those bytes for the table-style resolver
    /// ([`resolve_table_format`]). Skipped when `None`, so a pre-#356
    /// snapshot encodes unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<TableLook>,
    /// Issue #356 — the table's own `<w:tblStyleRowBandSize>` /
    /// `<w:tblStyleColBandSize>` (over the style's). Read-only like
    /// [`Self::look`] (grab-bag bytes); skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_band_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub col_band_size: Option<u32>,
    /// Issue #185 — `<w:tblpPr>` with `<w:tblOverlap>`: the table stands
    /// beside the text. Read-only like [`Self::look`]: the elements ride the
    /// grab bag. `None`: it stands in the flow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<TablePosition>,
    /// Issue #877 — `<w:tblCellSpacing>`: the space every cell keeps around
    /// its own box (its fill and its four lines), so two cells stand twice
    /// that apart. A row may say otherwise ([`RowProperties::cell_spacing`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_spacing: Option<CellWidth>,
    /// Issue #660 — how the table and the widths of its columns were set before a tracked change
    /// ([`crate::PropsChange`]).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recorded::de_change"
    )]
    pub change: Option<Box<PropsChange<Self>>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TableCell {
    pub props: CellProperties,
    /// Nested block sequence. `Vec`, not `im::Vector`: cells average
    /// 1-2 paragraphs, so persistent-vector overhead is not worth the
    /// structural-sharing win at that size (RFC §1.4).
    pub blocks: Vec<Block>,
    /// Issue #248 — the source `<w:tc>` markup (see
    /// [`CellSourceMarkup`]). Rides the cell object, so it follows the
    /// cell through every table restructuring. Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_markup: Option<Box<CellSourceMarkup>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct TableRow {
    pub props: RowProperties,
    pub cells: Vec<TableCell>,
    /// Issue #248 — the source `<w:tr>` markup (see [`RowSourceMarkup`]).
    /// Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_markup: Option<Box<RowSourceMarkup>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Table {
    /// `<w:tblGrid>` — column template widths in twips. Length is the
    /// logical column count; cells with `grid_span > 1` consume
    /// multiple template columns.
    pub grid: Vec<i32>,
    pub props: TableProperties,
    /// Issue #1071 — every row behind an `Arc` of its own: an edit copies the
    /// row it changes, and the rest of the table is the very same one, for the
    /// undo history as for whoever asks which rows changed. Change a row
    /// through `get_mut`, never by building the list anew.
    pub rows: Vector<TableRow>,
    /// Phase 3 passthrough mirror: `false` on load, `true` after any
    /// mutation. Writer emits `source_xml` verbatim when clean.
    pub dirty: bool,
    /// Raw `<w:tbl>...</w:tbl>` source bytes captured by the reader.
    /// `None` for engine-synthesised tables.
    #[serde(with = "serde_bytes")]
    pub source_xml: Option<Vec<u8>>,
    /// Issue #120 — block-level passthrough markup surrounding this table
    /// (see [`Paragraph::body_xml`]).
    pub body_xml: Option<Box<BodyPassthrough>>,
    /// Issue #248 — the source `<w:tbl>` markup (see
    /// [`TableSourceMarkup`]). Skipped when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_markup: Option<Box<TableSourceMarkup>>,
}

/// Issue #248 — one source property element of a table (`<w:tblPr>`,
/// `<w:tblGrid>`, `<w:tblPrEx>`, `<w:trPr>`, `<w:tcPr>`) as read, with
/// the model state it produced. `lead` is what the source wrote between
/// the previous sibling (or the parent's start tag) and the element — the
/// whitespace of a pretty-printed part — and is re-emitted whenever the
/// element is written. `xml` is re-emitted verbatim only while the
/// owner's live model still equals `model` (a *verified* passthrough, the
/// `<w:pPr>` rule of #199); otherwise the element regenerates, adopting
/// the source spelling of every unchanged empty child.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SourceElement<T> {
    #[serde(with = "serde_bytes")]
    pub lead: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub xml: Vec<u8>,
    pub model: T,
}

/// Issue #248 — attribute-level + whitespace source markup of a
/// `<w:tbl>` read from a `.docx`, the table counterpart of
/// [`SourceMarkup`]. A clean table never consults it (its `source_xml`
/// passthrough wins); a regenerated one (any cell edit or table command)
/// uses it to stay byte-close to the source: the `<w:tbl>` attributes,
/// the verified `<w:tblPr>` bytes and the verified `<w:tblGrid>` bytes
/// (`<w:tblGridChange>` included). What sits between rows (whitespace,
/// bookmarks, a row-level `<w:sdt>` wrapper) rides each row's
/// [`RowSourceMarkup::body_xml`].
///
/// Nothing here is offset-anchored: the row / cell markup lives ON the
/// row / cell objects, so a row or column insert / delete, a merge or a
/// split carries it with the content it describes (a fresh row or cell
/// has none and is written plainly), and the property bytes are
/// re-verified against the model at every write — so the markup can
/// never land on the wrong element.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct TableSourceMarkup {
    /// `<w:tbl>` attributes, source order.
    pub attrs: Vec<SourceAttr>,
    pub tbl_pr: Option<SourceElement<TableProperties>>,
    pub grid: Option<SourceElement<Vec<i32>>>,
}

/// Issue #248 — source markup of one `<w:tr>` (see [`TableSourceMarkup`]).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct RowSourceMarkup {
    /// `<w:tr>` attributes (`w:rsidR`, `w14:paraId`, …), source order.
    pub attrs: Vec<SourceAttr>,
    /// Row-level passthrough between the rows of the table: whitespace
    /// and range markers before the `<w:tr>` (`before`), a `<w:sdt>` /
    /// `<w:customXml>` wrapper around one or more rows as an
    /// `Open` / `Close` pair (issue #245's `Bug66263-table.docx`), the
    /// whitespace before `</w:tbl>` (`after` of the last row). Same
    /// fragments and writer stack as the block level (issue #120).
    pub body_xml: Option<Box<BodyPassthrough>>,
    /// Issue #103 — the row's `<w:tblPrEx>` (table property exceptions):
    /// re-emitted verbatim while [`RowProperties::exceptions`] has its
    /// children (`model` unused).
    pub tbl_pr_ex: Option<SourceElement<()>>,
    pub tr_pr: Option<SourceElement<RowProperties>>,
}

/// Issue #248 — source markup of one `<w:tc>` (see [`TableSourceMarkup`]).
/// The whitespace inside the cell around its blocks rides the blocks'
/// own `body_xml` (issue #120).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CellSourceMarkup {
    /// `<w:tc>` attributes, source order.
    pub attrs: Vec<SourceAttr>,
    /// Cell-level passthrough between the cells of a row (whitespace,
    /// markers, a cell-level `<w:sdt>` / `<w:customXml>` wrapper; the
    /// whitespace before `</w:tr>` is the last cell's `after`).
    pub body_xml: Option<Box<BodyPassthrough>>,
    pub tc_pr: Option<SourceElement<CellProperties>>,
}

/* ===================================================================
Issues #114 / #116 — table bounds + typed table errors.
Every table dimension and coordinate off the wire is validated here,
BEFORE any allocation or index. See the module docs.
==================================================================== */

/// Word's hard limit on table columns (`Insert Table` dialog, OOXML
/// interoperability ceiling).
pub const MAX_TABLE_COLS: u32 = 63;
/// Word's hard limit on table rows.
pub const MAX_TABLE_ROWS: u32 = 32_767;
/// Engine-side cap on `rows × cols` for one table. Cells are eager
/// (`TableCell` carries a real `Paragraph`), so a Word-legal 32 767 × 63
/// request would still be ~2 M paragraphs — far past the 256 MiB
/// per-worker soft budget. 65 535 cells ≈ a 1 000-row × 63-column grid,
/// or a 32 767-row × 2-column one.
pub const MAX_TABLE_CELLS: u64 = 65_535;

/// Why a table command was rejected (issue #116). Every variant maps to
/// a typed `Event::Error` in `engine-wasm`; none of them is ever a panic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableError {
    /// The path does not address a `Block::Table`.
    NotATable {
        path: BlockPath,
    },
    /// Issue #563 — an insert position (`InsertTable.at`) whose last step
    /// indexes no block list: it ends in a `Cell` step, or its earlier
    /// steps address no table cell.
    NoInsertPosition {
        path: BlockPath,
    },
    RowOutOfRange {
        row: u32,
        rows: usize,
    },
    /// Issue #484 - `col` is a GRID column: past the table's grid width,
    /// or (for a command that addresses one cell) past the end of a short
    /// row that has no cell covering it. `cols` is how many grid columns
    /// exist there.
    ColOutOfRange {
        col: u32,
        cols: usize,
    },
    /// A zero row or column count.
    ZeroDimension,
    TooManyRows {
        requested: u64,
        max: u32,
    },
    TooManyCols {
        requested: u64,
        max: u32,
    },
    TooManyCells {
        requested: u64,
        max: u64,
    },
    /// Issue #471 - a `MergeCells` rectangle that only PARTLY covers an
    /// existing merged region (a `gridSpan` cell, a `vMerge` run, or both).
    /// Word refuses it; applying it would leave a row whose span sum no
    /// longer matches the grid. The fields are the conflicting region in
    /// logical-grid coordinates, all inclusive and 0-based.
    CrossesMerge {
        top: u32,
        left: u32,
        bottom: u32,
        right: u32,
    },
    /// Issue #1355 — a merged cell over `over` rows was to be split into `rows`
    /// rows, which is no divisor of them: the parts share its rows.
    RowsNotShared {
        rows: u32,
        over: u32,
    },
}

impl std::fmt::Display for TableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TableError::NotATable { path } => {
                write!(f, "path {:?} does not address a table", path.steps)
            }
            TableError::NoInsertPosition { path } => write!(
                f,
                "path {:?} is no block position in the body or in a table cell",
                path.steps
            ),
            TableError::RowOutOfRange { row, rows } => {
                write!(f, "row {row} is out of range (table has {rows} rows)")
            }
            TableError::ColOutOfRange { col, cols } => {
                write!(
                    f,
                    "grid column {col} is out of range (only {cols} grid columns there)"
                )
            }
            TableError::ZeroDimension => write!(f, "a table needs at least one row and one column"),
            TableError::TooManyRows { requested, max } => {
                write!(f, "{requested} rows exceeds the {max}-row limit")
            }
            TableError::TooManyCols { requested, max } => {
                write!(f, "{requested} columns exceeds the {max}-column limit")
            }
            TableError::TooManyCells { requested, max } => {
                write!(f, "{requested} cells exceeds the {max}-cell limit")
            }
            TableError::CrossesMerge {
                top,
                left,
                bottom,
                right,
            } => write!(
                f,
                "the cells overlap a merged region (rows {top}-{bottom}, columns {left}-{right}) \
                 that is only partly inside them; select the whole merged region to merge it"
            ),
            TableError::RowsNotShared { rows, over } => write!(
                f,
                "a merged cell over {over} rows cannot be split into {rows} rows (only into a \
                 divisor of {over})"
            ),
        }
    }
}

impl std::error::Error for TableError {}

/// Validate a `rows × cols` request against the caps — pure arithmetic,
/// no allocation. Issue #114.
pub fn check_table_dims(rows: u32, cols: u32) -> Result<(), TableError> {
    if rows == 0 || cols == 0 {
        return Err(TableError::ZeroDimension);
    }
    if rows > MAX_TABLE_ROWS {
        return Err(TableError::TooManyRows {
            requested: rows as u64,
            max: MAX_TABLE_ROWS,
        });
    }
    if cols > MAX_TABLE_COLS {
        return Err(TableError::TooManyCols {
            requested: cols as u64,
            max: MAX_TABLE_COLS,
        });
    }
    let cells = rows as u64 * cols as u64;
    if cells > MAX_TABLE_CELLS {
        return Err(TableError::TooManyCells {
            requested: cells,
            max: MAX_TABLE_CELLS,
        });
    }
    Ok(())
}

/// Why a `SetZoom` / `SetDeviceScale` scale was rejected (issue #186).
/// Maps to a typed `Event::Error` in `engine-wasm`; never a panic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScaleError {
    /// NaN or ±infinity — `f32::clamp` would otherwise pass a NaN
    /// straight through untouched (both clamp comparisons are `false`
    /// for NaN), landing an unusable scale in the layout config.
    NotFinite { value: f32 },
}

impl std::fmt::Display for ScaleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScaleError::NotFinite { value } => {
                write!(f, "scale {value} is not finite (NaN or ±infinity)")
            }
        }
    }
}

impl std::error::Error for ScaleError {}

/// Reject a non-finite `SetZoom` / `SetDeviceScale` scale before it
/// reaches `.clamp()`. A finite value (including one outside the
/// documented `[0.25, 4.0]` / `[0.5, 8.0]` bounds) is `Ok` — the
/// existing `.clamp()` call in `do_set_zoom` / `do_set_device_scale`
/// still handles range clamping; this only guards finiteness. Issue #186.
pub fn validate_finite_scale(value: f32) -> Result<(), ScaleError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(ScaleError::NotFinite { value })
    }
}

/// Why a `SetRenderDate` payload was rejected (issue #187). Maps to a
/// typed `Event::Error` in `engine-wasm`; never a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateError {
    YearOutOfRange {
        year: i32,
    },
    MonthOutOfRange {
        month: u32,
    },
    /// `day` is out of range for `(year, month)` — leap years widen
    /// February to 29 days.
    DayOutOfRange {
        year: i32,
        month: u32,
        day: u32,
    },
    HourOutOfRange {
        hour: u32,
    },
    MinuteOutOfRange {
        minute: u32,
    },
    /// Issue #695 — the clock's seconds.
    SecondOutOfRange {
        second: u32,
    },
}

impl std::fmt::Display for DateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DateError::YearOutOfRange { year } => {
                write!(f, "year {year} is out of range (must be 1..=9999)")
            }
            DateError::MonthOutOfRange { month } => {
                write!(f, "month {month} is out of range (must be 1..=12)")
            }
            DateError::DayOutOfRange { year, month, day } => write!(
                f,
                "day {day} is out of range for {year}-{month:02} \
                 (has {} days)",
                days_in_month(*year, *month)
            ),
            DateError::HourOutOfRange { hour } => {
                write!(f, "hour {hour} is out of range (must be 0..=23)")
            }
            DateError::MinuteOutOfRange { minute } => {
                write!(f, "minute {minute} is out of range (must be 0..=59)")
            }
            DateError::SecondOutOfRange { second } => {
                write!(f, "second {second} is out of range (must be 0..=59)")
            }
        }
    }
}

impl std::error::Error for DateError {}

/// Proleptic Gregorian leap-year rule — divisible by 4, except
/// centuries, except every 4th century.
fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in `month` of `year` (1-based month); `0` for an out-of-range
/// month — callers validate `month` first, so this is only reached with
/// `1..=12` in practice, but stays total rather than panicking.
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Issue #862 — a real calendar day in `1..=9999`.
pub fn is_valid_date(year: i32, month: u32, day: u32) -> bool {
    (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
}

/// Validate a `Command::SetRenderDate` payload — issue #187. `hour` /
/// `minute` (and, issue #695, `second`) are the optional TIME half
/// (`SetRenderDate`'s "both or neither" contract is enforced by the
/// caller, not here); when present each is range-checked independently. Order matches the
/// field order a fuzzer / UI is most likely to get wrong first (year,
/// then month, since `day` validity depends on both).
pub fn validate_render_date(
    year: i32,
    month: u32,
    day: u32,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
) -> Result<(), DateError> {
    if !(1..=9999).contains(&year) {
        return Err(DateError::YearOutOfRange { year });
    }
    if !(1..=12).contains(&month) {
        return Err(DateError::MonthOutOfRange { month });
    }
    if day < 1 || day > days_in_month(year, month) {
        return Err(DateError::DayOutOfRange { year, month, day });
    }
    if let Some(h) = hour
        && h > 23
    {
        return Err(DateError::HourOutOfRange { hour: h });
    }
    if let Some(m) = minute
        && m > 59
    {
        return Err(DateError::MinuteOutOfRange { minute: m });
    }
    if let Some(sec) = second
        && sec > 59
    {
        return Err(DateError::SecondOutOfRange { second: sec });
    }
    Ok(())
}

impl Table {
    /// Logical column count — the grid width, falling back to the first
    /// row's cell count for a grid-less (reader-synthesised) table.
    pub fn column_count(&self) -> usize {
        if self.grid.is_empty() {
            self.rows.first().map_or(0, |r| r.cells.len())
        } else {
            self.grid.len()
        }
    }

    /// Issue #716 — the rows each cell spans, indexed like
    /// `rows[r].cells[c]`: the ONE reading of a vertical merge for every
    /// consumer that writes a table as rows of spanning cells (the HTML
    /// clipboard and export, the accessibility mirror, PDF tagging). A
    /// `Continue` cell whose cell above — the one STARTING at the same
    /// grid column, not the one at the same index (a `gridSpan` before it
    /// shifts the index) — is part of a merge (`Restart` or `Continue`)
    /// is covered: `0`, and its merge's first cell spans one row more.
    /// Every other cell spans `1` plus the cells it covers — a `Continue`
    /// with nothing above to continue reads as the start of its own merge.
    pub fn row_spans(&self) -> Vec<Vec<u32>> {
        let owners = self.merge_owners();
        let mut spans: Vec<Vec<u32>> = owners.iter().map(|row| vec![0; row.len()]).collect();
        for &(row, cell) in owners.iter().flatten() {
            spans[row as usize][cell] += 1;
        }
        spans
    }

    /// Issue #1145 — for every cell, indexed like `rows[r].cells[c]`, the
    /// first cell of the vertical merge it is in, as `(row, cell index)`; a
    /// cell in none is its own. The run rule of [`Self::cell_region`] for a
    /// whole table in one pass over it: asked cell by cell, a merge of 30,000
    /// rows is walked 30,000 times.
    pub(crate) fn merge_owners(&self) -> Vec<Vec<(u32, usize)>> {
        let mut owners: Vec<Vec<(u32, usize)>> = Vec::with_capacity(self.rows.len());
        /* The merges the row above is in, by the grid column they start at. */
        let mut above: Vec<(usize, (u32, usize))> = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let mut open = Vec::with_capacity(above.len());
            let mut upper = above.iter().peekable();
            let of_row = row_extents(row).map(|(i, start, _)| {
                let own = (r as u32, i);
                let role = row.cells[i].props.v_merge;
                if role == VMergeRole::None {
                    return own;
                }
                while upper.next_if(|(col, _)| *col < start).is_some() {}
                let goes_on = upper.peek().filter(|(col, _)| *col == start);
                let first = match goes_on {
                    Some((_, first)) if role == VMergeRole::Continue => *first,
                    _ => own,
                };
                open.push((start, first));
                first
            });
            owners.push(of_row.collect());
            above = open;
        }
        owners
    }

    /// Would adding `add_rows` rows and `add_cols` columns keep this table
    /// inside the caps? Checked by `InsertRow` / `InsertColumn` before
    /// they allocate (issue #114 sibling audit).
    pub fn check_growth(&self, add_rows: u32, add_cols: u32) -> Result<(), TableError> {
        let rows = self.rows.len() as u64 + add_rows as u64;
        let cols = self.column_count() as u64 + add_cols as u64;
        if rows > MAX_TABLE_ROWS as u64 {
            return Err(TableError::TooManyRows {
                requested: rows,
                max: MAX_TABLE_ROWS,
            });
        }
        if cols > MAX_TABLE_COLS as u64 {
            return Err(TableError::TooManyCols {
                requested: cols,
                max: MAX_TABLE_COLS,
            });
        }
        if rows * cols > MAX_TABLE_CELLS {
            return Err(TableError::TooManyCells {
                requested: rows * cols,
                max: MAX_TABLE_CELLS,
            });
        }
        Ok(())
    }

    /// Issue #471 - the width of the logical grid, in columns: the
    /// `<w:tblGrid>` length, or - for a grid-less (reader-synthesised)
    /// table - the widest row's span sum. A row is "square" when its
    /// cells' spans sum to exactly this.
    pub fn grid_width(&self) -> usize {
        if self.grid.is_empty() {
            self.rows
                .iter()
                .map(TableRow::grid_columns)
                .max()
                .unwrap_or(0)
        } else {
            self.grid.len()
        }
    }

    /// Issue #471 - how many rows' span sums - the columns they skip
    /// counted (issue #986) - differ from [`Self::grid_width`]. Every table
    /// the engine builds is square, and a merge / split keeps it so; a short
    /// `.docx` row can legitimately be ragged, so this is a count (the fuzz
    /// invariant compares before and after), not a flag.
    pub fn ragged_row_count(&self) -> usize {
        let width = self.grid_width();
        self.rows
            .iter()
            .filter(|r| r.grid_columns() != width)
            .count()
    }

    /// Issue #471 - may the rectangle of rows `from_row..=to_row` by grid
    /// columns `from_col..=to_col` (either corner order) be merged? Every
    /// corner must exist ([`TableError::RowOutOfRange`] /
    /// [`TableError::ColOutOfRange`] - the grid width for a column), and
    /// every merged region (a `gridSpan` cell, a `vMerge` run, or both) the
    /// rectangle TOUCHES must lie ENTIRELY inside it - such a region is
    /// absorbed by the merge. A region that only partly overlaps it is
    /// refused with [`TableError::CrossesMerge`] naming that region: Word
    /// refuses the same merge, and applying it would leave a row whose
    /// span sum no longer matches the grid. Issue #986 - so is a rectangle
    /// over a row without any cell in it (the row skips those columns) and
    /// one below it that has some: there would be nothing between them to
    /// hold the merged cell together.
    ///
    /// Cost: one pass over the rectangle's cells; a `vMerge` run is walked
    /// once, from its first cell inside the rectangle (the interior of a
    /// run is vouched for by its predecessor), so a tall merged column is
    /// linear, not quadratic.
    pub fn check_merge_rect(
        &self,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
    ) -> Result<(), TableError> {
        let (r0, r1) = (from_row.min(to_row) as usize, from_row.max(to_row) as usize);
        let (g0, g1) = (from_col.min(to_col) as usize, from_col.max(to_col) as usize);
        if r1 >= self.rows.len() {
            return Err(TableError::RowOutOfRange {
                row: r1 as u32,
                rows: self.rows.len(),
            });
        }
        let width = self.grid_width();
        if g1 >= width {
            return Err(TableError::ColOutOfRange {
                col: g1 as u32,
                cols: width,
            });
        }
        /* The vMerge role of the cell that STARTS at grid column `start`
        in row `r`, if any cell does. */
        let role_at = |r: usize, start: usize| -> Option<VMergeRole> {
            let row = self.rows.get(r)?;
            cell_starting_at(row, start).map(|i| row.cells[i].props.v_merge)
        };
        let in_run = |role: Option<VMergeRole>| {
            matches!(role, Some(VMergeRole::Restart | VMergeRole::Continue))
        };
        let mut without_cell: Option<usize> = None;
        for r in r0..=r1 {
            let row = &self.rows[r];
            let mut reached = false;
            for (i, start, span) in row_extents(row) {
                if start > g1 {
                    break;
                }
                let end = start + span - 1;
                if end < g0 {
                    continue;
                }
                reached = true;
                if let Some(gap) = without_cell {
                    return Err(TableError::ColOutOfRange {
                        col: g0 as u32,
                        cols: self.rows[gap].cells.iter().map(cell_span).sum(),
                    });
                }
                let role = row.cells[i].props.v_merge;
                let (mut top, mut bottom) = (r, r);
                /* The interior of a run that began inside the rectangle was
                already walked from its first cell. */
                let interior =
                    role == VMergeRole::Continue && r > r0 && in_run(role_at(r - 1, start));
                if role != VMergeRole::None && !interior {
                    while top > 0
                        && role_at(top, start) == Some(VMergeRole::Continue)
                        && in_run(role_at(top - 1, start))
                    {
                        top -= 1;
                    }
                    while role_at(bottom + 1, start) == Some(VMergeRole::Continue) {
                        bottom += 1;
                    }
                }
                if start < g0 || end > g1 || top < r0 || bottom > r1 {
                    return Err(TableError::CrossesMerge {
                        top: top as u32,
                        left: start as u32,
                        bottom: bottom as u32,
                        right: end as u32,
                    });
                }
            }
            if !reached {
                without_cell.get_or_insert(r);
            }
        }
        Ok(())
    }

    /* ---------------------------------------------------------------
    Issue #484 - the ONE translation between a table command's GRID
    column and the per-row CELL index a `PathStep::Cell` counts. Every
    table command (`InsertColumn`, `DeleteColumn`, `MergeCells`,
    `SplitCell`, `SetCellShading`, `SetCellBorders`) and the
    `TABLE_CELLS` selection rectangle address grid columns; a `Cell`
    path step (the address of a cell's CONTENT, the caret's path) keeps
    the cell index. On a table with no `gridSpan` the two coincide.
    --------------------------------------------------------------- */

    /// Issue #484 - the index (in `rows[row].cells`) of the cell of row
    /// `row` that covers GRID column `grid_col` - the cell a grid address
    /// lands in, wherever inside its span. `None` for a row past the end,
    /// or a short (ragged) row with no cell there.
    pub fn cell_at_grid(&self, row: u32, grid_col: u32) -> Option<usize> {
        let g = grid_col as usize;
        row_extents(self.rows.get(row as usize)?)
            .take_while(|&(_, start, _)| start <= g)
            .find(|&(_, start, span)| g < start + span)
            .map(|(i, ..)| i)
    }

    /// Issue #484 - the inverse of [`Self::cell_at_grid`]: the first grid
    /// column of the cell at index `cell` (a `Cell` path step's `col`) of
    /// row `row`.
    pub fn grid_col_of(&self, row: u32, cell: u32) -> Option<u32> {
        row_extents(self.rows.get(row as usize)?)
            .nth(cell as usize)
            .map(|(_, start, _)| start as u32)
    }

    /// Issue #484 - the rows `(top, bottom)` of the vertical merge the
    /// cell starting at grid column `start` of row `r` belongs to: the
    /// `vMerge` restart above a continuation, through every continuation
    /// below; `(r, r)` for a cell that is not vertically merged. The same
    /// run rule [`Self::check_merge_rect`] applies (a continuation whose
    /// row above holds no run cell at that column starts its own run).
    fn vmerge_run_rows(&self, r: usize, start: usize) -> (usize, usize) {
        let role_at = |r: usize, start: usize| -> Option<VMergeRole> {
            let row = self.rows.get(r)?;
            cell_starting_at(row, start).map(|i| row.cells[i].props.v_merge)
        };
        let in_run = |role: Option<VMergeRole>| {
            matches!(role, Some(VMergeRole::Restart | VMergeRole::Continue))
        };
        if !in_run(role_at(r, start)) {
            return (r, r);
        }
        let mut top = r;
        while top > 0
            && role_at(top, start) == Some(VMergeRole::Continue)
            && in_run(role_at(top - 1, start))
        {
            top -= 1;
        }
        let mut bottom = r;
        while role_at(bottom + 1, start) == Some(VMergeRole::Continue) {
            bottom += 1;
        }
        (top, bottom)
    }

    /// Issue #484 - the grid rectangle the cell at index `cell` of row
    /// `row` visually covers: its `gridSpan` columns by its `vMerge` run's
    /// rows. `None` when the cell does not exist.
    pub fn cell_region(&self, row: u32, cell: u32) -> Option<GridRect> {
        let (_, start, span) = row_extents(self.rows.get(row as usize)?).nth(cell as usize)?;
        let (top, bottom) = self.vmerge_run_rows(row as usize, start);
        Some(GridRect {
            top: top as u32,
            left: start as u32,
            bottom: bottom as u32,
            right: (start + span - 1) as u32,
        })
    }

    /// Issue #484 - the cell that VISUALLY owns grid position `(row,
    /// grid_col)`, as `(row, cell index)`: the cell covering it, or - when
    /// that is a `vMerge` continuation (which holds no visible content) -
    /// the restart cell at the top of its run. What `SplitCell`,
    /// `SetCellShading` and `SetCellBorders` act on.
    pub fn owner_at_grid(&self, row: u32, grid_col: u32) -> Option<(u32, usize)> {
        let i = self.cell_at_grid(row, grid_col)?;
        let start = self.grid_col_of(row, i as u32)? as usize;
        let (top, _) = self.vmerge_run_rows(row as usize, start);
        if top == row as usize {
            return Some((row, i));
        }
        let owner = cell_starting_at(&self.rows[top], start)?;
        Some((top as u32, owner))
    }

    /// Issue #634 - is the cell of row `r` starting at grid column `start`
    /// part of a vertical merge (a `vMerge` restart or continuation)?
    fn in_vmerge_run_at(&self, r: usize, start: usize) -> bool {
        self.rows.get(r).is_some_and(|row| {
            cell_starting_at(row, start)
                .is_some_and(|i| row.cells[i].props.v_merge != VMergeRole::None)
        })
    }

    /// Issue #634 - the row inserted at index `at` (between rows `at - 1`
    /// and `at`): unmerged - one `fresh` cell per grid column - except
    /// where a vertical merge runs ACROSS the new row's boundary (the cell
    /// of row `at` is a `vMerge` continuation whose run started above).
    /// There the new row continues the merge with a continuation cell of
    /// the same `gridSpan` (the properties of the continuation below it,
    /// holding `placeholder`): Word extends a merged cell a row is inserted
    /// into, it never cuts it in two. Issue #986 - it begins and ends where
    /// the row it is made from does. `doc` is the document the table is in
    /// (its link styles, #846).
    fn inserted_row(
        &self,
        doc: &DocumentTree,
        at: usize,
        fresh: &TableCell,
        placeholder: &Paragraph,
    ) -> TableRow {
        let width = self.grid_width().max(1);
        let below = at.checked_sub(1).and_then(|_| self.rows.get(at));
        /* Issue #725 — the row the new cells are formatted like: the one
        above the insert point (the row Insert Below was issued from), the
        first row for an insert at the top. */
        let donor_row = at
            .checked_sub(1)
            .and_then(|r| self.rows.get(r))
            .or_else(|| self.rows.get(at));
        let props = donor_row
            .filter(|row| !row.cells.is_empty())
            .map_or_else(RowProperties::default, |row| row.props.of_new_row());
        let mut cells = Vec::with_capacity(width);
        let mut g = usize::from(props.grid_before);
        /* The skipped columns behind are skipped only where the grid has
        them; a row always gets a cell. */
        let width = width
            .saturating_sub(usize::from(props.grid_after))
            .max(g + 1);
        while g < width {
            let through = below.and_then(|row| {
                let cell = &row.cells[cell_starting_at(row, g)?];
                (cell.props.v_merge == VMergeRole::Continue && self.in_vmerge_run_at(at - 1, g))
                    .then_some(cell)
            });
            match through {
                Some(cont) => {
                    cells.push(TableCell {
                        props: cont.props.to_record(),
                        blocks: vec![Block::Paragraph(placeholder.clone())],
                        source_markup: None,
                    });
                    g += cell_span(cont);
                }
                None => {
                    cells.push(cell_formatted_like(
                        doc,
                        fresh,
                        donor_row.and_then(|row| cell_covering(row, g)),
                    ));
                    g += 1;
                }
            }
        }
        TableRow {
            props,
            cells,
            source_markup: None,
        }
    }

    /// Issue #634 - the vertical merges that START in row `r` and run on
    /// into row `r + 1`, as `(cell index in row r, cell index of the
    /// continuation in row r + 1)`: what removing row `r` hands down.
    fn merges_starting_in_row(&self, r: usize) -> Vec<(usize, usize)> {
        let (Some(row), Some(next)) = (self.rows.get(r), self.rows.get(r + 1)) else {
            return Vec::new();
        };
        row_extents(row)
            .filter(|&(_, start, _)| {
                let (top, bottom) = self.vmerge_run_rows(r, start);
                top == r && bottom > r
            })
            .filter_map(|(i, start, _)| Some((i, cell_starting_at(next, start)?)))
            .collect()
    }

    /// Issue #634 - remove row `r`, keeping every vertical merge whole: a
    /// merged cell whose first row goes is re-rooted in the next row (Word
    /// shrinks the merged cell by a row; it never orphans the
    /// continuations). That continuation takes the merged cell's
    /// properties (its own `gridSpan` kept) and content - followed by its
    /// own, unless it is a content-free placeholder - and becomes the
    /// restart, or a plain cell when the run is down to one row. A content
    /// control around the merged cell alone goes along (issue #1385).
    /// [`DocumentTree::delete_row`] mirrors the content move for comment
    /// anchors.
    pub fn remove_row_keeping_merges(&mut self, r: usize) {
        if r >= self.rows.len() {
            return;
        }
        let handed = self.merges_starting_in_row(r);
        let Some(mut gone) = envelope::remove_handing_over(&mut self.rows, r) else {
            return;
        };
        for (i, j) in handed {
            let merged = std::mem::take(&mut gone.cells[i]);
            let start = self
                .grid_col_of(r as u32, j as u32)
                .map_or(usize::MAX, |g| g as usize);
            let runs_on = self.rows.get(r + 1).is_some_and(|row| {
                cell_starting_at(row, start)
                    .is_some_and(|k| row.cells[k].props.v_merge == VMergeRole::Continue)
            });
            let cell = &mut self.rows[r].cells[j];
            envelope::hand_on(&merged, cell);
            let free = is_content_free_placeholder(cell);
            let own = std::mem::take(&mut cell.blocks);
            let mut props = merged.props;
            props.grid_span = cell.props.grid_span;
            props.v_merge = if runs_on {
                VMergeRole::Restart
            } else {
                VMergeRole::None
            };
            cell.props = props;
            cell.blocks = merged.blocks;
            if !free {
                cell.blocks.extend(own);
            }
        }
    }

    /// Issue #634 - a `vMerge` continuation with no merged cell starting
    /// at its grid column in the row above (or in the first row) is an
    /// ORPHAN: it holds no visible content and no restart owns it (the
    /// writer would save a `<w:vMerge/>` that continues nothing).
    fn is_orphan_continuation(&self, r: usize, start: usize, role: VMergeRole) -> bool {
        role == VMergeRole::Continue && (r == 0 || !self.in_vmerge_run_at(r - 1, start))
    }

    /// Issue #634 - turn every orphan continuation
    /// ([`Self::is_orphan_continuation`]) into the restart of its run, top
    /// row first (a healed cell is a run cell for the row below). The
    /// repair after a row removal that does not carry content down (a
    /// range delete, an accepted tracked row deletion).
    pub fn heal_orphan_continuations(&mut self) {
        for r in 0..self.rows.len() {
            let orphans: Vec<usize> = row_extents(&self.rows[r])
                .filter(|&(i, start, _)| {
                    self.is_orphan_continuation(r, start, self.rows[r].cells[i].props.v_merge)
                })
                .map(|(i, ..)| i)
                .collect();
            for i in orphans {
                self.rows[r].cells[i].props.v_merge = VMergeRole::Restart;
            }
        }
    }

    /// Issues #471 / #634 / #635 - how far the table is from a shape Word
    /// writes: rows whose spans miss the grid width
    /// ([`Self::ragged_row_count`]), orphan `vMerge` continuations, rows
    /// without a cell, and one for a table without a row. 0 for every
    /// table the engine builds; a count (not a flag) so the fuzz invariant
    /// can compare before and after a command on an opened `.docx`.
    pub fn shape_defect_count(&self) -> usize {
        let orphans: usize = self
            .rows
            .iter()
            .enumerate()
            .map(|(r, row)| {
                row_extents(row)
                    .filter(|&(i, start, _)| {
                        self.is_orphan_continuation(r, start, row.cells[i].props.v_merge)
                    })
                    .count()
            })
            .sum();
        let empty_rows = self.rows.iter().filter(|r| r.cells.is_empty()).count();
        self.ragged_row_count() + orphans + empty_rows + usize::from(self.rows.is_empty())
    }

    /// Issue #484 - grow `rect` until it holds WHOLE every merged region
    /// (`gridSpan` cell, `vMerge` run) it touches: the rectangle a cell
    /// selection over merged cells covers (Word extends a cell selection
    /// to whole merged cells), and so one that always passes
    /// [`Self::check_merge_rect`]. Terminates: each round only grows the
    /// rectangle, and every region lies inside the table. Rows past the
    /// end are clipped from the scan, not from the result.
    pub fn enclose_merged_regions(&self, rect: GridRect) -> GridRect {
        let mut r = rect.normalized();
        let Some(last_row) = self.rows.len().checked_sub(1) else {
            return r;
        };
        loop {
            let mut grown = r;
            for row in (r.top as usize)..=(r.bottom as usize).min(last_row) {
                for (_, start, span) in row_extents(&self.rows[row]) {
                    let end = start + span - 1;
                    if start > r.right as usize {
                        break;
                    }
                    if end < r.left as usize {
                        continue;
                    }
                    let (top, bottom) = self.vmerge_run_rows(row, start);
                    grown = grown.union(GridRect {
                        top: top as u32,
                        left: start as u32,
                        bottom: bottom as u32,
                        right: end as u32,
                    });
                }
            }
            if grown == r {
                return r;
            }
            r = grown;
        }
    }
}

/// Issue #484 - an inclusive rectangle of a table's logical grid: rows
/// `top..=bottom` by grid columns `left..=right` (0-based).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GridRect {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl GridRect {
    /// The same rectangle with its corners in order (either corner order
    /// in, `top <= bottom` and `left <= right` out).
    pub fn normalized(self) -> Self {
        Self {
            top: self.top.min(self.bottom),
            left: self.left.min(self.right),
            bottom: self.top.max(self.bottom),
            right: self.left.max(self.right),
        }
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: Self) -> Self {
        Self {
            top: self.top.min(other.top),
            left: self.left.min(other.left),
            bottom: self.bottom.max(other.bottom),
            right: self.right.max(other.right),
        }
    }
}

/// Issue #471 - how many grid columns `cell` spans (`gridSpan` 0 / unset
/// reads as 1, like every other consumer).
fn cell_span(cell: &TableCell) -> usize {
    cell.props.grid_span.max(1) as usize
}

/// Issue #471 - [`TableRow::grid_extents`] as a function.
fn row_extents(row: &TableRow) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    row.grid_extents()
}

/// Index of the cell of `row` that starts at grid column `grid_col`.
fn cell_starting_at(row: &TableRow, grid_col: usize) -> Option<usize> {
    row_extents(row)
        .take_while(|&(_, start, _)| start <= grid_col)
        .find(|&(_, start, _)| start == grid_col)
        .map(|(i, ..)| i)
}

/// Issue #725 — the cell of `row` covering grid column `grid_col`.
fn cell_covering(row: &TableRow, grid_col: usize) -> Option<&TableCell> {
    row_extents(row)
        .find(|&(_, start, span)| start <= grid_col && grid_col < start + span)
        .map(|(i, ..)| &row.cells[i])
}

/// Issue #725 — a cell minted into an EXISTING table (a new row or
/// column, the cells a split restores) is formatted like `donor`, the
/// cell beside it, as Word copies the neighbour's cell formatting: its
/// borders, shading, vertical alignment and margins are the donor's —
/// none where the donor has none, so a table STYLE keeps formatting the
/// new cell (#356) instead of the black `default_word_borders` a fresh
/// table's cells get. Its span, merge role, width and content stay
/// `fresh`'s (the document's cascade, #560). Issue #771 — its paragraph
/// takes the formatting at the end of the donor's text and its direction
/// ([`TableSeed::like_cell_end`]), so a Tab-added row of a 28 pt table
/// types at 28 pt. Without a donor: `fresh`.
fn cell_formatted_like(
    doc: &DocumentTree,
    fresh: &TableCell,
    donor: Option<&TableCell>,
) -> TableCell {
    let mut cell = fresh.clone();
    if let Some(donor) = donor {
        let CellProperties {
            // The new cell's own geometry, never the neighbour's.
            grid_span: _,
            v_merge: _,
            width: _,
            borders,
            shading,
            shading_pattern,
            v_align,
            v_align_top,
            text,
            cell_margins,
            // Unmodelled `<w:tcPr>` children (`<w:cnfStyle>`, `<w:hideMark>`,
            // …) stay with the cell they were read on.
            grab_bag: _,
            // What the neighbour was before is no change of the new cell.
            change: _,
        } = &donor.props;
        cell.props.borders = borders.clone();
        cell.props.shading = *shading;
        cell.props.shading_pattern = shading_pattern.clone();
        cell.props.v_align = *v_align;
        cell.props.v_align_top = *v_align_top;
        cell.props.text = *text;
        cell.props.cell_margins = *cell_margins;
        if let Some(Block::Paragraph(p)) = cell.blocks.first_mut() {
            TableSeed::like_cell_end(doc, donor).format(p);
        }
    }
    cell
}

/// Issue #484 - what inserting a grid column at `boundary` does to one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColumnInsert {
    /// A fresh cell lands at this cell index.
    Insert(usize),
    /// The cell at this index straddles the boundary: it widens by one.
    Widen(usize),
    /// Issue #986 - the row skips the new column too.
    Skip(table_gaps::Gap),
    /// A short row that does not reach the boundary: left alone.
    Untouched,
}

/// Issue #484 - [`ColumnInsert`] for `row` and a new grid column at
/// `boundary` (a cell starting there, or the row's end, takes the fresh
/// cell; a cell spanning across it widens). Issue #986 - inserted beside
/// grid column `donor`: where the row skips that one, it skips the new one.
fn column_insert_in_row(row: &TableRow, boundary: usize, donor: usize) -> ColumnInsert {
    if let Some(gap) = row.gap_at(donor) {
        return ColumnInsert::Skip(gap);
    }
    let mut end = usize::from(row.props.grid_before);
    for (i, start, span) in row_extents(row) {
        if start == boundary {
            return ColumnInsert::Insert(i);
        }
        if start < boundary && boundary < start + span {
            return ColumnInsert::Widen(i);
        }
        end = start + span;
    }
    if end == boundary {
        ColumnInsert::Insert(row.cells.len())
    } else {
        ColumnInsert::Untouched
    }
}

/// Issue #641 - after a fresh cell landed at index `fresh` of `row`, move
/// the donor column's `share` of `<w:tcW>` (when it is in twips) from the
/// cell covering grid column `donor_at` to the fresh cell, so the cells'
/// preferred widths stay in step with the grid Word reads them against.
fn give_column_share(row: &mut TableRow, fresh: usize, donor_at: usize, share: i32) {
    let Some(donor) = row_extents(row)
        .find(|&(i, start, span)| i != fresh && start <= donor_at && donor_at < start + span)
        .map(|(i, ..)| i)
    else {
        return;
    };
    if let Some(CellWidth::Dxa(w)) = row.cells[donor].props.width {
        row.cells[donor].props.width = Some(CellWidth::Dxa((w - share).max(0)));
        row.cells[fresh].props.width = Some(CellWidth::Dxa(share));
    }
}

/// Issue #484 - what deleting grid column `col` does to one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColumnDelete {
    /// The one-column cell at this index is removed.
    Remove(usize),
    /// The cell at this index spans the column and others: it narrows.
    Narrow(usize),
    /// Issue #986 - the row skips the column: it skips one less.
    Skip(table_gaps::Gap),
    /// A short row with no cell at that column: left alone.
    Untouched,
}

/// Issue #484 - [`ColumnDelete`] for `row` and grid column `col`.
fn column_delete_in_row(row: &TableRow, col: usize) -> ColumnDelete {
    if let Some(gap) = row.gap_at(col) {
        return ColumnDelete::Skip(gap);
    }
    for (i, start, span) in row_extents(row) {
        if start <= col && col < start + span {
            return if span > 1 {
                ColumnDelete::Narrow(i)
            } else {
                ColumnDelete::Remove(i)
            };
        }
    }
    ColumnDelete::Untouched
}

/// Issue #471 - the cells a merge of rows `r0..=r1` by grid columns
/// `g0..=g1` touches, per row: `(row, first cell index, last cell index)`.
/// The cells overlapping a grid range are contiguous, and a row the range
/// does not reach (a short / ragged row) is simply absent - the merge
/// leaves it alone, and rows past the end of the table are clipped.
fn merge_plan(t: &Table, r0: u32, r1: u32, g0: u32, g1: u32) -> Vec<(u32, usize, usize)> {
    let (g0, g1) = (g0 as usize, g1 as usize);
    let mut plan = Vec::new();
    for r in r0..=r1.min(t.rows.len().saturating_sub(1) as u32) {
        let Some(row) = t.rows.get(r as usize) else {
            break;
        };
        let mut touched: Option<(usize, usize)> = None;
        for (i, start, span) in row_extents(row) {
            if start > g1 {
                break;
            }
            if start + span > g0 {
                touched = Some(touched.map_or((i, i), |(lo, _)| (lo, i)));
            }
        }
        if let Some((lo, hi)) = touched {
            plan.push((r, lo, hi));
        }
    }
    plan
}

impl Table {
    /// Issue #263 - physically restructure the table AND carry every
    /// merged-away cell's blocks into the owner, row-major (owner row's
    /// horizontal partners, left to right, then each continuation row's
    /// own cell followed by ITS horizontal partners) -
    /// [`DocumentTree::merge_cells`]'s `absorbed` list mirrors this exact
    /// order so a comment anchor lands on the same paragraph its text moved
    /// to. Issue #471 - rows are addressed through [`merge_plan`] (grid
    /// columns), and a survivor's span is the sum of the spans it absorbed.
    /// `false`, nothing changed, when there is nothing to merge.
    pub(crate) fn merge_rect(
        &mut self,
        r0: u32,
        r1: u32,
        g0: u32,
        g1: u32,
        placeholder: &Paragraph,
    ) -> bool {
        let plan = merge_plan(self, r0, r1, g0, g1);
        let Some(&(first_row, owner_col, _)) = plan.first() else {
            return false;
        };
        if first_row != r0 {
            return false;
        }
        /* Issue #642 — one cell that already is the whole rectangle
        (a one-row merge leaves it unmerged vertically). */
        if let [(_, lo, hi)] = plan[..]
            && lo == hi
            && r0 == r1
            && self.rows[r0 as usize].cells[lo].props.v_merge == VMergeRole::None
        {
            return false;
        }
        let mut appended: Vec<Block> = Vec::new();
        for &(r, lo, hi) in &plan {
            let row = &mut self.rows[r as usize];
            let span: usize = row.cells[lo..=hi].iter().map(cell_span).sum();
            let span = u8::try_from(span).unwrap_or(u8::MAX);
            if r != r0 {
                /* The continuation row's own cell stays as the
                `vMerge` placeholder; its content moves to the owner. */
                let free = brings_nothing(&row.cells[lo]);
                let own = std::mem::replace(
                    &mut row.cells[lo].blocks,
                    vec![Block::Paragraph(placeholder.clone())],
                );
                if !free {
                    appended.extend(own);
                }
            }
            for _ in lo..hi {
                let gone = row.cells.remove(lo + 1);
                if !brings_nothing(&gone) {
                    appended.extend(gone.blocks);
                }
            }
            let survivor = &mut row.cells[lo];
            survivor.props.grid_span = span;
            /* Issue #986 — skipped columns inside the rectangle become
            the merged cell's: it is one cell in every row. */
            row.absorb_gaps(lo, g0 as usize, g1 as usize);
            let survivor = &mut row.cells[lo];
            let states_width = matches!(survivor.props.width, Some(CellWidth::Dxa(_)));
            survivor.props.v_merge = if r != r0 {
                VMergeRole::Continue
            } else if r0 == r1 {
                VMergeRole::None
            } else {
                VMergeRole::Restart
            };
            if states_width {
                table_props::restate_cell_width(&self.grid, row, lo);
            }
        }
        self.rows[r0 as usize].cells[owner_col]
            .blocks
            .extend(appended);
        true
    }
}

/// Issue #471 - a `vMerge` continue cell holding nothing but one empty
/// paragraph: pure placeholder (Word never gives it content). Merging it
/// away must not pile an empty paragraph onto the owner.
fn is_content_free_placeholder(cell: &TableCell) -> bool {
    cell.props.v_merge == VMergeRole::Continue
        && matches!(
            cell.blocks.as_slice(),
            [Block::Paragraph(p)] if p.text.is_empty() && p.inline_objects.is_empty()
        )
}

/// One empty paragraph and nothing else: joined with others, an empty cell
/// adds no empty line to them, so that a heading put over the four columns of
/// a new table is one line high. A bookmark or a content control of the file
/// that stands there stays.
fn is_blank_cell(cell: &TableCell) -> bool {
    let [Block::Paragraph(p)] = cell.blocks.as_slice() else {
        return false;
    };
    let says = |f: &BodyFragment| match f {
        BodyFragment::Verbatim { xml } => !xml.iter().all(u8::is_ascii_whitespace),
        BodyFragment::Open { .. } | BodyFragment::Close { .. } => true,
    };
    let markers = p.source_markup.as_ref().map_or(0, |m| m.markers.len());
    let around = p
        .body_xml
        .iter()
        .flat_map(|b| b.before.iter().chain(&b.after));
    p.text.is_empty()
        && p.inline_objects.is_empty()
        && p.bookmarks.is_empty()
        && markers == 0
        && !around.into_iter().any(says)
}

/// Whether a cell that is merged into another one leaves nothing behind.
fn brings_nothing(cell: &TableCell) -> bool {
    is_content_free_placeholder(cell) || is_blank_cell(cell)
}

impl DocumentTree {
    /// Issue #471 - [`Table::ragged_row_count`] summed over every table
    /// the document holds (body, headers, footers, notes; nested tables
    /// included).
    pub fn ragged_table_rows(&self) -> usize {
        self.sum_over_tables(Table::ragged_row_count)
    }

    /// Issues #471 / #634 / #635 - [`Table::shape_defect_count`] summed
    /// over every table the document holds. The `rpc_command` fuzz target
    /// asserts a table command never raises it: no ragged row, orphan
    /// `vMerge` continuation, cell-less row or row-less table.
    pub fn table_shape_defects(&self) -> usize {
        self.sum_over_tables(Table::shape_defect_count)
    }

    /// `f` summed over every table of the document (body, headers,
    /// footers, notes; nested tables included).
    fn sum_over_tables(&self, f: impl Fn(&Table) -> usize + Copy) -> usize {
        fn count<'a>(
            blocks: impl Iterator<Item = &'a Block>,
            f: impl Fn(&Table) -> usize + Copy,
        ) -> usize {
            blocks
                .filter_map(Block::as_table)
                .map(|t| {
                    f(t) + t
                        .rows
                        .iter()
                        .flat_map(|r| r.cells.iter())
                        .map(|c| count(c.blocks.iter(), f))
                        .sum::<usize>()
                })
                .sum()
        }
        count(self.blocks.iter(), f)
            + self
                .headers
                .values()
                .map(|b| count(b.iter(), f))
                .sum::<usize>()
            + self
                .footers
                .values()
                .map(|b| count(b.iter(), f))
                .sum::<usize>()
            + self
                .footnote_stories
                .values()
                .chain(self.endnote_stories.values())
                .map(|s| count(s.body.iter(), f))
                .sum::<usize>()
    }
}

/* ===================================================================
LogicalPos — BlockPath addressing (Phase 5 PR 4).
`path` walks the block tree to a `Block::Paragraph`; `offset` is the
caret's byte offset inside that paragraph's UTF-8 text. Cross-cell
ranges work as long as the endpoints share a parent container; full
cross-container linear semantics ship with Phase 5c (the engine
currently clamps to the deeper endpoint's container).
==================================================================== */

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogicalPos {
    pub path: BlockPath,
    /// Byte offset within the paragraph (UTF-8).
    pub offset: u32,
}

impl LogicalPos {
    pub fn new(path: BlockPath, offset: u32) -> Self {
        Self { path, offset }
    }

    /// Path to the Nth top-level paragraph, skipping tables — the
    /// canonical compat shim for callers that still address the doc
    /// paragraph-flat (RFC §4: `BlockPath::root_paragraph(n)`).
    pub fn at_top_paragraph(doc: &DocumentTree, n: u32, offset: u32) -> Option<Self> {
        let path = doc.path_to_top_paragraph(n)?;
        Some(Self { path, offset })
    }
}

impl DocumentTree {
    pub fn new() -> Self {
        Self {
            blocks: Vector::new(),
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Build a single-paragraph document from a plain string.
    pub fn from_text(text: &str) -> Self {
        let mut blocks = Vector::new();
        blocks.push_back(Block::Paragraph(Paragraph {
            text: text.to_owned(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        }));
        Self {
            blocks,
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Build a document from a list of paragraph plain-text bodies.
    pub fn from_paragraphs<I: IntoIterator<Item = String>>(texts: I) -> Self {
        let mut blocks = Vector::new();
        for t in texts {
            blocks.push_back(Block::Paragraph(Paragraph {
                text: t,
                spans: Vec::new(),
                props: ParaProperties::default(),
                list_item: None,
                resolved_marker: None,
                resolved_list_indent: None,
                dirty: false,
                source_xml: None,
                inline_objects: Vec::new(),
                hyperlinks: Vec::new(),
                revisions: Vec::new(),
                fields: Vec::new(),
                style_id: None,
                direct_overrides: ParaProperties::default(),
                section_end: None,
                bookmarks: Vec::new(),
                body_xml: None,
                source_markup: None,
                mark_revisions: Vec::new(),
                changed: Vec::new(),
                mark_style: None,
            }));
        }
        Self {
            blocks,
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Build a document from pre-styled paragraphs — the `.docx` reader (run
    /// properties → spans) and the HTML paste path both produce these.
    pub fn from_rich_paragraphs<I: IntoIterator<Item = Paragraph>>(paras: I) -> Self {
        let mut blocks = Vector::new();
        for p in paras {
            blocks.push_back(Block::Paragraph(p));
        }
        Self {
            blocks,
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Build a document from a pre-mixed block sequence — the `.docx` reader
    /// (with tables) produces these. Phase 5 PR 1 entry point.
    pub fn from_blocks<I: IntoIterator<Item = Block>>(blocks_in: I) -> Self {
        let mut blocks = Vector::new();
        for b in blocks_in {
            blocks.push_back(b);
        }
        Self {
            blocks,
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Phase 6 — build a document from a pre-mixed block sequence plus the
    /// section table the `.docx` reader collected from `<w:sectPr>` elements.
    /// Trims sections that fall outside the block range so the paginator
    /// never indexes off the end.
    ///
    /// Phase 3 (#40) — ranges are converted to the paragraph-anchored
    /// marker model at this boundary: every non-final section stamps its
    /// props onto the paragraph closing its range (`end_block - 1` — by
    /// reader construction always a `Block::Paragraph`, since an interior
    /// `<w:sectPr>` is itself a paragraph property); the final section
    /// becomes [`Self::body_section`]. Stamping does NOT dirty the
    /// paragraph — its `source_xml` already carries the sectPr verbatim,
    /// so the writer's passthrough stays byte-stable.
    pub fn from_blocks_with_sections<I: IntoIterator<Item = Block>>(
        blocks_in: I,
        sections_in: Vec<Section>,
    ) -> Self {
        let mut blocks = Vector::new();
        for b in blocks_in {
            blocks.push_back(b);
        }
        let len = blocks.len() as u32;
        let sections: Vec<Section> = sections_in
            .into_iter()
            .filter_map(|mut s| {
                s.start_block = s.start_block.min(len);
                s.end_block = s.end_block.min(len);
                if s.end_block <= s.start_block {
                    return None;
                }
                Some(s)
            })
            .collect();
        let mut body_section = SectionProps::default();
        if let Some((last, interior)) = sections.split_last() {
            body_section = SectionProps::from(last);
            for s in interior {
                let marker_idx = s.end_block.saturating_sub(1) as usize;
                /* Defensive: a range whose closing block is a table has
                no legal marker home (cannot happen via the reader —
                interior sectPr rides a paragraph). Walk back to the
                nearest paragraph inside the range; if none exists the
                boundary dissolves into the following section. */
                let start = s.start_block as usize;
                let mut target: Option<usize> = None;
                for idx in (start..=marker_idx.min(blocks.len().saturating_sub(1))).rev() {
                    if matches!(blocks.get(idx), Some(Block::Paragraph(_))) {
                        target = Some(idx);
                        break;
                    }
                }
                if let Some(idx) = target
                    && let Some(Block::Paragraph(p)) = blocks.get(idx)
                {
                    let mut p = p.clone();
                    p.section_end = Some(Box::new(SectionProps::from(s)));
                    blocks.set(idx, Block::Paragraph(p));
                }
            }
        }
        Self {
            blocks,
            body_section,
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        }
    }

    /// Phase 6b — attach the parsed header / footer parts collected from
    /// `word/header*.xml` / `word/footer*.xml`, keyed by their relationship
    /// id (`r:id`). Consumed by the paginator when a section's
    /// `header_ref` / `footer_ref` resolves.
    pub fn with_header_footer_parts(
        mut self,
        headers: std::collections::HashMap<String, Vec<Block>>,
        footers: std::collections::HashMap<String, Vec<Block>>,
    ) -> Self {
        self.headers = headers.into();
        self.footers = footers.into();
        self
    }

    /// Phase 3 (#39) — replace (or create) the header part keyed by
    /// `rid` and mark it dirty for the writer. The only mutation path
    /// into [`Self::headers`] — story editing routes every content
    /// change through here so `hf_dirty` can never desync from the map.
    /// `section_end` markers are stripped: a part is not the body, and a
    /// stray marker would corrupt `effective_sections` if the blocks ever
    /// round-tripped through a body-shaped story tree.
    pub fn with_updated_header_part(&self, rid: &str, blocks: Vec<Block>) -> Self {
        let mut next = self.clone();
        next.headers
            .insert(rid.to_string(), strip_section_markers(blocks));
        next.hf_dirty.headers.insert(rid.to_string());
        next
    }

    /// Phase 3 (#39) — [`Self::with_updated_header_part`]'s footer twin.
    pub fn with_updated_footer_part(&self, rid: &str, blocks: Vec<Block>) -> Self {
        let mut next = self.clone();
        next.footers
            .insert(rid.to_string(), strip_section_markers(blocks));
        next.hf_dirty.footers.insert(rid.to_string());
        next
    }

    /// Phase 3 (#39) — mint a relationship id for an engine-created
    /// header/footer part. The `ngeHf` prefix is collision-proof against
    /// Word's `rIdN` ids by construction; the counter walks past any
    /// engine-minted key already present in EITHER map (parts and their
    /// ids may be shared or forked over the document's lifetime).
    pub fn fresh_hf_rid(&self) -> String {
        self.fresh_hf_rid_beside(|_| false)
    }

    /// [`Self::fresh_hf_rid`], and none that is `taken` by a part that is not
    /// in the document yet.
    pub(crate) fn fresh_hf_rid_beside(&self, taken: impl Fn(&str) -> bool) -> String {
        let mut counter = 1u32;
        loop {
            let candidate = format!("{OWN_HF_RID}{counter}");
            if !self.headers.contains_key(&candidate)
                && !self.footers.contains_key(&candidate)
                && !taken(&candidate)
            {
                return candidate;
            }
            counter = counter.saturating_add(1);
        }
    }

    /* ============================================================
    Issue #80 — note stories (footnotes / endnotes).
    ============================================================ */

    /// The story map for `kind`.
    pub fn note_stories(&self, kind: NoteKind) -> &Parts<i32, NoteStory> {
        match kind {
            NoteKind::Footnote => &self.footnote_stories,
            NoteKind::Endnote => &self.endnote_stories,
        }
    }

    fn note_stories_mut(&mut self, kind: NoteKind) -> &mut Parts<i32, NoteStory> {
        match kind {
            NoteKind::Footnote => &mut self.footnote_stories,
            NoteKind::Endnote => &mut self.endnote_stories,
        }
    }

    /// The story a body reference addresses (`None` for a dangling id —
    /// Word tolerates those; the paginator simply paints no note).
    pub fn note_story(&self, anchor: NoteAnchor) -> Option<&NoteStory> {
        self.note_stories(anchor.kind).get(&(anchor.id as i32))
    }

    /// Every note reference in document order — the single walk the
    /// numbering, the paginator's note-body table, the a11y mirror and
    /// the HTML export all key on.
    ///
    /// Issue #278 — every story container that paints is walked, not
    /// just top-level body paragraphs: top-level blocks in sequence,
    /// table cells depth-first (nested tables included), each text-box
    /// story at its anchor's position in the host paragraph (nested
    /// boxes recursively), and the header / footer parts the sections
    /// paint. A part is walked ONCE, ahead of the body of the first
    /// section that shows it, in the order its pages show the roles
    /// (`first` under `titlePg`, then `default` / `even` by page parity;
    /// the header before the footer of the same role) — Word numbers a
    /// header note with the first page it appears on. A role the section
    /// never paints (`first` without `titlePg`, `even` without
    /// `evenAndOddHeaders`) and a part no section references contribute
    /// nothing here; the writer's keep-list is
    /// [`Self::all_note_reference_anchors`]. Issue #857 — neither does a
    /// hidden reference: its note is neither shown nor numbered.
    pub fn note_references(&self) -> Vec<NoteReference> {
        self.note_references_under(self.hidden_text())
    }

    /// [`Self::note_references`] under an explicit view of the hidden text.
    pub fn note_references_under(&self, hidden: HiddenText<'_>) -> Vec<NoteReference> {
        let hidden = Some(hidden);
        let mut out = Vec::new();
        if self.headers.is_empty() && self.footers.is_empty() {
            for (idx, b) in self.blocks.iter().enumerate() {
                walk_block_note_refs(b, idx as u32, NoteContainer::Body, hidden, &mut out);
            }
            return out;
        }
        let parts = self.painted_hf_parts();
        let mut next = 0usize;
        let mut emit_parts_up_to = |block: u32, out: &mut Vec<NoteReference>| {
            while let Some(p) = parts.get(next).filter(|p| p.at <= block) {
                let container = if p.header {
                    NoteContainer::Header
                } else {
                    NoteContainer::Footer
                };
                for b in p.blocks {
                    walk_block_note_refs(b, p.at, container, hidden, out);
                }
                next += 1;
            }
        };
        for (idx, b) in self.blocks.iter().enumerate() {
            emit_parts_up_to(idx as u32, &mut out);
            walk_block_note_refs(b, idx as u32, NoteContainer::Body, hidden, &mut out);
        }
        emit_parts_up_to(u32::MAX, &mut out);
        out
    }

    /// The notes body block `block` refers to on the screen, as
    /// [`Self::note_references_under`] lists them (`top_block` is 0).
    pub fn note_references_in(&self, block: &Block) -> Vec<NoteReference> {
        let mut out = Vec::new();
        let hidden = Some(self.hidden_on_screen());
        walk_block_note_refs(block, 0, NoteContainer::Body, hidden, &mut out);
        out
    }

    /// Issues #278 / #845 — the header and footer parts some page shows,
    /// each ONCE, in the order the pages first show them: by section, within
    /// a section by role ([`painted_hf_roles`]), the header before the
    /// footer of the same role. A role the section never paints and a part
    /// no section references are not among them. The one walk note
    /// numbering and find go by.
    pub(crate) fn painted_hf_parts(&self) -> Vec<PaintedPart<'_>> {
        let mut out: Vec<PaintedPart<'_>> = Vec::new();
        if self.headers.is_empty() && self.footers.is_empty() {
            return out;
        }
        let sections = self.effective_sections();
        let resolved = resolve_hf_inheritance(&sections);
        let n_blocks = self.blocks.len() as u32;
        for (section, (h, f)) in sections.iter().zip(&resolved) {
            for role in painted_hf_roles(section.title_pg, self.settings.even_and_odd_headers) {
                for (header, refs, parts) in [(true, h, &self.headers), (false, f, &self.footers)] {
                    let Some((rid, blocks)) =
                        refs.resolve(role).and_then(|rid| parts.get_key_value(rid))
                    else {
                        continue;
                    };
                    if out.iter().any(|p| p.header == header && p.rid == rid) {
                        continue;
                    }
                    out.push(PaintedPart {
                        header,
                        rid,
                        at: section.start_block.min(n_blocks),
                        blocks,
                    });
                }
            }
        }
        out
    }

    /// Resolved `<w:footnotePr>` / `<w:endnotePr>` for `kind`: the
    /// section's own overrides over the document-level `settings.xml`
    /// props over Word's defaults (footnotes: page bottom, `1`; endnotes:
    /// document end, `i`; start 1, continuous). A bullet counts in decimal
    /// (MS-OI29500 §17.11.17, §17.11.18).
    pub fn resolved_note_props(
        &self,
        kind: NoteKind,
        section: Option<&Section>,
    ) -> ResolvedNoteProps {
        let doc_level = match kind {
            NoteKind::Footnote => &self.footnote_props,
            NoteKind::Endnote => &self.endnote_props,
        };
        match section {
            Some(s) => match kind {
                NoteKind::Footnote => s.footnote_props.inherit_from(doc_level),
                NoteKind::Endnote => s.endnote_props.inherit_from(doc_level),
            }
            .resolved(kind),
            None => doc_level.resolved(kind),
        }
    }

    /// Display marker per note a reader sees, in document order
    /// ([`Self::number_notes`]). `eachPage` numbers as `continuous` HERE (see
    /// [`NoteNumRestart`]); the layout relabels those footnotes per page after
    /// pagination (issue #129, driven by [`Self::each_page_note_numbering`]),
    /// and numbers a document whose headers or footers refer to notes off its
    /// pages (issue #319).
    pub fn note_markers(&self) -> std::collections::HashMap<NoteAnchor, String> {
        self.note_markers_under(self.hidden_text())
    }

    /// [`Self::note_markers`] under an explicit view of the hidden text.
    pub fn note_markers_under(
        &self,
        hidden: HiddenText<'_>,
    ) -> std::collections::HashMap<NoteAnchor, String> {
        self.number_notes(&self.notes_in_order(hidden, &[]))
    }

    /// Issue #129 — the restart rule layout needs for per-page footnote
    /// numbering: every numbered (not custom-marked) footnote reference
    /// whose section resolves `<w:numRestart w:val="eachPage"/>`, with
    /// its section's `numStart` and `numFmt`. Empty — the default, and
    /// every continuous / per-section document — means layout runs no
    /// relabelling pass at all.
    pub fn each_page_note_numbering(
        &self,
    ) -> std::collections::HashMap<NoteAnchor, Arc<ResolvedNoteProps>> {
        self.each_page_note_numbering_under(self.hidden_text())
    }

    /// [`Self::each_page_note_numbering`] under an explicit view of the
    /// hidden text.
    pub fn each_page_note_numbering_under(
        &self,
        hidden: HiddenText<'_>,
    ) -> std::collections::HashMap<NoteAnchor, Arc<ResolvedNoteProps>> {
        let mut out = std::collections::HashMap::new();
        if self.footnote_stories.is_empty() {
            return out;
        }
        let sections = self.effective_sections();
        let each_page: Vec<Option<Arc<ResolvedNoteProps>>> = sections
            .iter()
            .map(|s| {
                let props = self.resolved_note_props(NoteKind::Footnote, Some(s));
                (props.num_restart == NoteNumRestart::EachPage).then(|| Arc::new(props))
            })
            .collect();
        if each_page.iter().all(Option::is_none) {
            return out;
        }
        for r in self.note_references_under(hidden) {
            if r.anchor.kind != NoteKind::Footnote || r.custom_mark {
                continue;
            }
            let si = sections
                .iter()
                .position(|s| r.top_block >= s.start_block && r.top_block < s.end_block)
                .unwrap_or(sections.len().saturating_sub(1));
            if let Some(Some(rule)) = each_page.get(si) {
                out.entry(r.anchor).or_insert_with(|| rule.clone());
            }
        }
        out
    }

    /// Replace (or create) the body of note `id` of `kind` and mark the
    /// entry + its part dirty for the writer.
    /// Section markers are stripped: a note body is not the body.
    pub fn with_updated_note_story(&self, kind: NoteKind, id: i32, body: Vec<Block>) -> Self {
        let mut next = self.clone();
        next.set_note_story(kind, id, body);
        next
    }

    pub(crate) fn set_note_story(&mut self, kind: NoteKind, id: i32, body: Vec<Block>) {
        let body = strip_section_markers(body);
        let map = self.note_stories_mut(kind);
        match map.get_mut(&id) {
            Some(story) => {
                story.body = body;
                story.dirty = true;
                story.source_xml = None;
            }
            None => {
                map.insert(
                    id,
                    NoteStory {
                        id,
                        kind,
                        note_type: NoteType::Normal,
                        body,
                        source_xml: None,
                        dirty: true,
                    },
                );
            }
        }
        self.notes_dirty.mark(kind);
    }

    /// Smallest positive id not used by any story of `kind` — Word's own
    /// ids are small positive integers, so a fresh note simply extends
    /// the sequence.
    pub fn fresh_note_id(&self, kind: NoteKind) -> u32 {
        let max = self
            .note_stories(kind)
            .keys()
            .copied()
            .filter(|id| *id > 0)
            .max()
            .unwrap_or(0);
        (max as u32).saturating_add(1)
    }

    /// Author a new note of `kind` referenced at `pos`: a reference anchor
    /// (U+FFFC + [`InlineKind::FootnoteRef`] / [`InlineKind::EndnoteRef`])
    /// is spliced into the paragraph at `pos` and a fresh story — one
    /// paragraph opening with the self-mark and a space, Word's empty-note
    /// shape — is created. Both marks are text in the style of their kind
    /// ([`NoteKind::mark_style`]), the reference over the formatting it stands
    /// in. Returns the new tree and the minted id. `pos` must address a
    /// paragraph, in a table cell too.
    pub fn insert_note_at(&self, pos: LogicalPos, kind: NoteKind) -> (Self, u32) {
        let id = self.fresh_note_id(kind);
        let (mut next, mark) = self.with_char_style_for(kind.mark_style());
        let mut blocks = self.blocks.clone();
        let target = if self.paragraph_at_path(&pos.path).is_some() {
            pos.path.clone()
        } else {
            self.path_to_last_top_paragraph()
                .unwrap_or(BlockPath::top(0))
        };
        let reference = match kind {
            NoteKind::Footnote => InlineKind::FootnoteRef {
                id,
                custom_mark_follows: false,
            },
            NoteKind::Endnote => InlineKind::EndnoteRef {
                id,
                custom_mark_follows: false,
            },
        };
        let mut edit = None;
        let _ = mutate_paragraph_in_top(&mut blocks, &target, |para| {
            let e = splice_inline_object(para, pos.offset, reference);
            let style = SpanStyle {
                char_style: Some(mark.clone()),
                vert_align: None,
                ..para.style_at(e.at).for_typing()
            };
            *para = para.set_style(e.at, e.at + e.inserted, style);
            edit = Some(e);
        });
        next.blocks = blocks;
        if let Some(e) = edit {
            next.remap_text_edit_record(&target, e);
        }
        /* Issue #560 — through the cascade: the body lays out with the
        style's paragraph properties now, not only after save + reopen. */
        let (next, empty) = next.with_paragraph_styled(kind.text_style());
        let mut body_para = Paragraph {
            text: format!("{}{}", '\u{FFFC}', ' '),
            spans: vec![StyleRun {
                start: 0,
                end: '\u{FFFC}'.len_utf8() as u32,
                style: SpanStyle::char_style_patch(Some(&mark)),
            }],
            dirty: true,
            ..empty
        };
        body_para.inline_objects.push(InlineObject {
            at: 0,
            kind: InlineKind::NoteSelfRef { kind },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        let next = next.with_updated_note_story(kind, id as i32, vec![Block::Paragraph(body_para)]);
        (next, id)
    }

    /// Resolved section coverage, DERIVED by walking the top-level block
    /// list: every paragraph carrying a [`Paragraph::section_end`] marker
    /// closes a section at its own index; [`Self::body_section`] closes
    /// the final one. Ranges are therefore correct by construction under
    /// any block insertion/deletion — nothing to re-index (Phase 3, #40).
    ///
    /// Always returns at least one section. A marker on the very last
    /// block suppresses the would-be-empty trailing body section (an
    /// edit can strand a marker there; the writer + paginator both want
    /// non-empty ranges).
    ///
    /// O(top-level blocks) per call — hot callers (the per-keystroke
    /// `SelectionChanged` builder in engine-wasm) go through a
    /// revision-keyed memo rather than calling this directly.
    pub fn effective_sections(&self) -> Vec<Section> {
        let len = self.blocks.len() as u32;
        let mut out: Vec<Section> = Vec::new();
        let mut start = 0u32;
        for (i, b) in self.blocks.iter().enumerate() {
            if let Block::Paragraph(p) = b
                && let Some(props) = &p.section_end
            {
                out.push(self.derive_section(props, start, i as u32 + 1));
                start = i as u32 + 1;
            }
        }
        if start < len || out.is_empty() {
            out.push(self.derive_section(&self.body_section, start, len));
        }
        out
    }

    /// The [`Section`] `props` are over `[start, end)`, with what the
    /// document's settings add to it (issue #610).
    fn derive_section(&self, props: &SectionProps, start: u32, end: u32) -> Section {
        Section {
            gutter_at_top: self.settings.gutter_on_top(),
            ..props.clone().into_section(start, end)
        }
    }

    /* ============================================================
    Phase 5 PR 4 — `BlockPath` walk helpers
    The paragraph-flat shim (`nth_paragraph` / `paragraph_count` /
    `paragraph_text`) is kept as a compatibility surface for tests
    and round-trip callers; the canonical position type is now
    `LogicalPos { path, offset }`, addressed through the helpers
    below.
    ============================================================ */

    /// Resolve a `BlockPath` to its terminal `Block`. The path's first
    /// step is a top-level `Block(n)`; subsequent `Cell` / `Block`
    /// pairs descend into table cells.
    pub fn block_at(&self, path: &BlockPath) -> Option<&Block> {
        let first = path.steps.first()?;
        let PathStep::Block(n) = first else {
            return None;
        };
        let block = self.blocks.get(*n as usize)?;
        block_at_descend(block, &path.steps[1..])
    }

    /// Resolve a `BlockPath` to its terminal `Paragraph`; `None` when
    /// the path is empty or terminates at a `Table`.
    pub fn paragraph_at_path(&self, path: &BlockPath) -> Option<&Paragraph> {
        self.block_at(path)?.as_paragraph()
    }

    /// Normalize a wire position's offset against the paragraph its path
    /// addresses (issue #115, crate offset policy). The path is left
    /// untouched; a path that does not resolve to a paragraph returns the
    /// position unchanged — path fallback is the caller's decision.
    pub fn snap_pos(&self, pos: LogicalPos) -> LogicalPos {
        match self.paragraph_at_path(&pos.path) {
            Some(p) => LogicalPos {
                offset: p.snap_offset(pos.offset),
                path: pos.path,
            },
            None => pos,
        }
    }

    /// Resolve a `BlockPath` to a borrowed reference to its terminal
    /// `Table`; `None` when the path does not terminate at one.
    pub fn table_at_path(&self, path: &BlockPath) -> Option<&Table> {
        self.block_at(path)?.as_table()
    }

    /// Issue #116 — resolve a wire `table_path` to the table every table
    /// mutation operates on. Issue #175 — at ANY depth: a table nested in
    /// a cell (of a nested table, …) is addressed by its own path
    /// (`[Block(t), Cell { r, c }, Block(n)]`, …) and edited in place
    /// (`mutate_table`, #562). Typed errors, never a panic: a path that
    /// addresses a paragraph or nothing is [`TableError::NotATable`].
    pub fn resolve_table(&self, path: &BlockPath) -> Result<&Table, TableError> {
        self.table_at_path(path)
            .ok_or_else(|| TableError::NotATable { path: path.clone() })
    }

    /// Issue #116 — the single validated boundary for every table
    /// command: `table_path` must resolve ([`Self::resolve_table`]),
    /// `row` (when given) must index an existing row, and `col` (when
    /// given) must be a GRID column of the table (issue #484 — every table
    /// command addresses grid columns, never a row's cell index); with a
    /// `row` too, that row must have a cell covering the column (a short
    /// row may not). Returns the table so callers can run further shape
    /// checks without a second lookup.
    pub fn resolve_table_target(
        &self,
        path: &BlockPath,
        row: Option<u32>,
        col: Option<u32>,
    ) -> Result<&Table, TableError> {
        let t = self.resolve_table(path)?;
        if let Some(r) = row
            && r as usize >= t.rows.len()
        {
            return Err(TableError::RowOutOfRange {
                row: r,
                rows: t.rows.len(),
            });
        }
        if let Some(c) = col {
            let width = t.grid_width();
            if c as usize >= width {
                return Err(TableError::ColOutOfRange {
                    col: c,
                    cols: width,
                });
            }
            if let Some(r) = row
                && t.cell_at_grid(r, c).is_none()
            {
                return Err(TableError::ColOutOfRange {
                    col: c,
                    cols: t.rows[r as usize].cells.iter().map(cell_span).sum(),
                });
            }
        }
        Ok(t)
    }

    /// Sprint 10 — walk `path` and return a borrowed reference to the
    /// **innermost** `CellProperties` the caret is sitting inside, or
    /// `None` when the path never enters a table cell. Backs the
    /// `Event::SelectionChanged.cell_properties` field that drives
    /// `CellPropertiesDialog` prefill.
    pub fn innermost_cell_props_at(&self, path: &BlockPath) -> Option<&CellProperties> {
        let mut last: Option<&CellProperties> = None;
        let mut i = 0usize;
        let first = path.steps.first()?;
        let PathStep::Block(n) = first else {
            return None;
        };
        let mut current: &Block = self.blocks.get(*n as usize)?;
        i += 1;
        while i < path.steps.len() {
            let Block::Table(t) = current else {
                return last;
            };
            let PathStep::Cell { row, col } = path.steps[i] else {
                return last;
            };
            let cell = t.rows.get(row as usize)?.cells.get(col as usize)?;
            last = Some(&cell.props);
            i += 1;
            let Some(PathStep::Block(b_idx)) = path.steps.get(i) else {
                return last;
            };
            current = cell.blocks.get(*b_idx as usize)?;
            i += 1;
        }
        last
    }

    /// Sprint 10 — locate the `Section` covering top-level block
    /// `block_idx`. Phase 3 (#40): derived from the paragraph markers —
    /// the covering section is closed by the FIRST marker at index
    /// `>= block_idx`, or by [`Self::body_section`] when no such marker
    /// exists. The caller can read the returned section's geometry
    /// directly into the `SelectionChanged` event's `section_geometry`
    /// field.
    pub fn section_for_block(&self, block_idx: u32) -> Section {
        let mut start = 0u32;
        for (i, b) in self.blocks.iter().enumerate() {
            let i = i as u32;
            if let Block::Paragraph(p) = b
                && let Some(props) = &p.section_end
            {
                if block_idx <= i {
                    return self.derive_section(props, start, i + 1);
                }
                start = i + 1;
            }
        }
        self.derive_section(&self.body_section, start, self.blocks.len() as u32)
    }

    /// Path to the Nth top-level paragraph (skipping tables). Compat
    /// shim for callers that still index paragraph-flat — RFC §4
    /// `BlockPath::root_paragraph(n)`.
    pub fn path_to_top_paragraph(&self, n: u32) -> Option<BlockPath> {
        let mut seen = 0u32;
        for (i, b) in self.blocks.iter().enumerate() {
            if matches!(b, Block::Paragraph(_)) {
                if seen == n {
                    return Some(BlockPath::top(i as u32));
                }
                seen += 1;
            }
        }
        None
    }

    /// Path to the document's last top-level paragraph (skipping
    /// tables). `None` for empty / tables-only documents.
    pub fn path_to_last_top_paragraph(&self) -> Option<BlockPath> {
        let mut last: Option<u32> = None;
        for (i, b) in self.blocks.iter().enumerate() {
            if matches!(b, Block::Paragraph(_)) {
                last = Some(i as u32);
            }
        }
        last.map(BlockPath::top)
    }

    /// Issue #72 (design review B6) — block-tree-aware FIRST caret
    /// home: the first top-level paragraph's path, or — when the
    /// document/story is table-led — a descent into the first table's
    /// first cell's first paragraph. A table-only header part must
    /// never park the caret on a bare `Block(table)` path (no text
    /// consumer can resolve it).
    pub fn path_to_first_paragraph_deep(&self) -> Option<BlockPath> {
        first_paragraph_in_blocks(&self.blocks, &BlockPath::root())
    }

    /// Issue #72 (design review B6) — block-tree-aware LAST caret
    /// home; [`Self::path_to_first_paragraph_deep`]'s tail twin, used
    /// by clamp fallbacks after structural edits.
    pub fn path_to_last_paragraph_deep(&self) -> Option<BlockPath> {
        last_paragraph_in_blocks(&self.blocks, &BlockPath::root())
    }

    /// Issue #551 — the first and the last paragraph, in document order,
    /// inside the table cell `cell` addresses (a path ending in a `Cell`
    /// step), through the same descent as
    /// [`Self::path_to_first_paragraph_deep`] /
    /// [`Self::path_to_last_paragraph_deep`]: a cell that starts (or ends)
    /// with a nested table resolves into that table's first (last) cell,
    /// so a cell whose only content is a nested table spans that table's
    /// content. `None` when `cell` addresses no cell or the cell holds no
    /// paragraph at any depth — never a `Block` path that ends at a table.
    pub fn cell_paragraph_bounds(&self, cell: &BlockPath) -> Option<(BlockPath, BlockPath)> {
        let blocks = &self.cell_at_path(cell)?.blocks;
        Some((
            first_paragraph_in_blocks(blocks, cell)?,
            last_paragraph_in_blocks(blocks, cell)?,
        ))
    }

    /* ============================================================
    Phase 5 PR 1 — paragraph-flat shim
    Treats `Block::Table` as inert. Kept as a compatibility helper;
    every interactive path now uses the `BlockPath` helpers above.
    ============================================================ */

    /// Number of `Block::Paragraph`s in the doc, skipping tables.
    pub fn paragraph_count(&self) -> u32 {
        self.blocks
            .iter()
            .filter(|b| matches!(b, Block::Paragraph(_)))
            .count() as u32
    }

    /// Total block count (paragraphs + tables).
    pub fn block_count(&self) -> u32 {
        self.blocks.len() as u32
    }

    /// Issue #44 — count of the objects with handles
    /// ([`InlineKind::has_frame`]) across the whole document (body + table
    /// cells). Lets the shell skip its `GetImageRects` refresh for a
    /// document without one. Cheap O(paragraphs) walk.
    ///
    /// Issue #206 — those inside text-box stories (and boxes nested in
    /// them) count too: the image-geometry query lists them, so a document
    /// whose only pictures live in a box must still trigger the refresh.
    /// The walk is bounded by the tree's own (finite) story nesting.
    ///
    /// Issue #717 — every rendered paragraph is walked, nested tables
    /// included ([`walk_paragraphs`]).
    pub fn count_framed_objects(&self) -> u32 {
        let counts = self.blocks.iter().map(framed_objects_in);
        counts.fold(0, u32::saturating_add)
    }

    /// Issue #73 — every header/footer part REFERENCED by some
    /// section's own ref slots, visited once per rid (shared parts
    /// dedup), headers then footers, rid-sorted for determinism.
    /// Orphaned parts (relinked-away, imported-but-unreferenced) are
    /// NOT visited — they don't render, so they don't count.
    pub fn for_each_referenced_story<'a>(&'a self, f: &mut impl FnMut(bool, &str, &'a [Block])) {
        let sections = self.effective_sections();
        let mut header_rids: Vec<String> = Vec::new();
        let mut footer_rids: Vec<String> = Vec::new();
        for s in &sections {
            for rid in [
                &s.header_refs.default,
                &s.header_refs.first,
                &s.header_refs.even,
            ]
            .into_iter()
            .flatten()
            {
                if !header_rids.contains(rid) {
                    header_rids.push(rid.clone());
                }
            }
            for rid in [
                &s.footer_refs.default,
                &s.footer_refs.first,
                &s.footer_refs.even,
            ]
            .into_iter()
            .flatten()
            {
                if !footer_rids.contains(rid) {
                    footer_rids.push(rid.clone());
                }
            }
        }
        header_rids.sort_unstable();
        footer_rids.sort_unstable();
        for rid in &header_rids {
            if let Some(blocks) = self.headers.get(rid) {
                f(true, rid, blocks);
            }
        }
        for rid in &footer_rids {
            if let Some(blocks) = self.footers.get(rid) {
                f(false, rid, blocks);
            }
        }
    }

    /// The Nth `Block::Paragraph`, skipping tables. Phase 5 PR 1 shim
    /// that keeps Phase 1-4 callers working unchanged. Phase 5 PR 3
    /// widens callers to `BlockPath`.
    pub fn nth_paragraph(&self, n: u32) -> Option<&Paragraph> {
        self.blocks
            .iter()
            .filter_map(Block::as_paragraph)
            .nth(n as usize)
    }

    pub fn paragraph_text(&self, idx: u32) -> Option<&str> {
        self.nth_paragraph(idx).map(|p| p.text.as_str())
    }

    /// The end of the document's last paragraph — inside a trailing table's
    /// last cell when the document ends in one (issue #637).
    pub fn end_of_document(&self) -> LogicalPos {
        let Some(path) = self.path_to_last_paragraph_deep() else {
            return LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            };
        };
        let offset = self
            .paragraph_at_path(&path)
            .map(|p| p.text.len() as u32)
            .unwrap_or(0);
        LogicalPos { path, offset }
    }

    /// Insert `text` at `at`. Out-of-range positions are clamped to end of
    /// document. Returns the new tree (the old one is structurally shared via
    /// [`Vector`]).
    /// Sprint 14 (#14) — track-changes-aware text insertion.
    ///
    /// Boundary math:
    /// - **Inside an existing Insert by same author** → existing
    ///   Insert grows via the offset shift; NO new revision added
    ///   (prevents per-keystroke fragmentation).
    /// - **Inside an existing Delete** → split the Delete around the
    ///   insertion point and stamp a fresh Insert in the gap (typing
    ///   inside a `<w:del>` logically replaces deleted text).
    /// - **Adjacent to an Insert by same author** (cursor at its
    ///   right edge) → extend the existing Insert end (merge
    ///   keystrokes).
    /// - Otherwise → add a fresh `Insert` revision over `[at,
    ///   at+len)`.
    ///
    /// (`tracked::record_insertion`, shared with
    /// [`Self::tracked_insert_inline_image_at`].)
    pub fn tracked_insert_text(
        &self,
        at: LogicalPos,
        text: &str,
        author: String,
        date: String,
    ) -> Self {
        if text.is_empty() {
            return self.clone();
        }
        /* Empty doc: fall through to plain insert_text + stamp the
        Insert revision on paragraph 0. */
        /* Issue #115 — resolve the landing offset against the PRE-insert
        text: `insert_text` snaps a mid-scalar offset down to a char
        boundary, and the same snap against the post-insert text could
        land inside the freshly inserted run instead. */
        let off_input = self
            .paragraph_at_path(&at.path)
            .map_or(at.offset, |p| p.snap_offset(at.offset));
        let mut doc = self.insert_text(at.clone(), text);
        let len = text.len() as u32;
        /* Resolve the path the insert actually landed on (insert_text
        clamps to the document end when the original path is stale). */
        let target_path = if doc.paragraph_at_path(&at.path).is_some() {
            at.path
        } else {
            doc.path_to_last_paragraph_deep()
                .unwrap_or(BlockPath::top(0))
        };
        let pre = self.paragraph_at_path(&target_path);
        let (pre, fields) = pre.map_or((&[][..], &[][..]), |p| (&p.revisions[..], &p.fields[..]));
        let mut blocks = doc.blocks.clone();
        let _ = mutate_paragraph_in_top(&mut blocks, &target_path, |para| {
            /* `insert_text` clamps `at.offset` to `para.text.len()`
            BEFORE inserting; mirror that clamp so revision math
            uses the same byte position the insertion actually
            landed at. */
            let pre_text_len = (para.text.len() as u32).saturating_sub(len);
            let off = off_input.min(pre_text_len);
            tracked::record_insertion(para, pre, off, len, &author, &date);
            para.corrected_in_review(fields);
        });
        doc.blocks = blocks;
        doc
    }

    /// Sprint 14 (#14) — track-changes-aware delete: the reviewer's own
    /// pending insertions inside the range are removed, everything else
    /// is marked deleted — text and, across paragraphs (issue #298), the
    /// swallowed paragraph marks. See [`Self::try_tracked_delete_range`],
    /// which this wraps; a range it refuses (crossing a cell boundary,
    /// spanning a table) leaves the tree unchanged here — interactive
    /// callers use the `try_` form and report the refusal.
    pub fn tracked_delete_range(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        author: String,
        date: String,
    ) -> Self {
        self.try_tracked_delete_range(start, end, &author, &date)
            .map_or_else(|_| self.clone(), |t| t.doc)
    }

    /// Issue #381 — [`Self::apply_style`] with review mode on, over the
    /// logical range `[start, end)`: the range form of
    /// [`Self::tracked_apply_style_targets`] (each stretch of uniformly
    /// formatted text records ITS own previous formatting — issue #667 —
    /// and text a pending change already covers records nothing — issue
    /// #670). The single-`prev_attrs` stamp this replaced restyled a
    /// whole mixed range with its start's formatting on reject.
    pub fn tracked_apply_style(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        patch: SpanStyle,
        author: &str,
        date: &str,
    ) -> Self {
        if start == end {
            return self.clone();
        }
        let targets = self.range_targets(&start, &end);
        self.tracked_apply_style_targets(&targets, patch, author, date)
    }

    pub fn insert_text(&self, at: LogicalPos, text: &str) -> Self {
        if text.is_empty() {
            return self.clone();
        }
        let mut blocks = self.blocks.clone();
        /* Design review B6 — `paragraph_count()` is a TOP-LEVEL shim:
        a table-only tree (letterhead header story) reports 0 but has
        real cell paragraphs; the append fast-path must not fire for
        it or typing lands in a phantom trailing paragraph. */
        let count = self.paragraph_count();
        if count == 0 && self.path_to_first_paragraph_deep().is_none() {
            /* Issue #560 — the minted paragraph takes the cascade (#630:
            its style's list too, stamped below). */
            let minted = self.new_paragraph();
            blocks.push_back(Block::Paragraph(Paragraph {
                text: text.to_owned(),
                dirty: true,
                ..minted.clone()
            }));
            let out = Self {
                blocks,
                body_section: self.body_section.clone(),
                headers: self.headers.clone(),
                footers: self.footers.clone(),
                media: self.media.clone(),
                footnote_stories: self.footnote_stories.clone(),
                endnote_stories: self.endnote_stories.clone(),
                footnote_props: self.footnote_props.clone(),
                endnote_props: self.endnote_props.clone(),
                notes_dirty: self.notes_dirty.clone(),
                comment_defs: self.comment_defs.clone(),
                comment_ranges: self.comment_ranges.clone(),
                deleted_comments: self.deleted_comments.clone(),
                decided_revision_ids: self.decided_revision_ids.clone(),
                settings: self.settings.clone(),
                styles: self.styles.clone(),
                table_styles: self.table_styles.clone(),
                style_defaults: self.style_defaults.clone(),
                style_run_defaults: self.style_run_defaults.clone(),
                line_number_style: self.line_number_style.clone(),
                default_char_style: self.default_char_style.clone(),
                char_styles: self.char_styles.clone(),
                styles_dirty: self.styles_dirty,
                numbering: self.numbering.clone(),
                hf_dirty: self.hf_dirty.clone(),
                hf_copied_from: self.hf_copied_from.clone(),
                settings_dirty: self.settings_dirty,
                document_root_attrs: self.document_root_attrs.clone(),
                part_root_attrs: self.part_root_attrs.clone(),
                document_envelope: self.document_envelope.clone(),
                source_package: self.source_package.clone(),
                theme: self.theme.clone(),
                charts: self.charts.clone(),
                hidden_shown: self.hidden_shown,
            };
            return out.with_minted_list_markers(Some(&minted));
        }
        let target = if self.paragraph_at_path(&at.path).is_some() {
            at.path.clone()
        } else {
            /* Path no longer addresses a paragraph (clamped after a
            structural edit). Fall back to the document end — deep:
            a table-only tree's last paragraph lives inside a cell. */
            self.path_to_last_paragraph_deep()
                .unwrap_or(BlockPath::top(0))
        };
        let mut edit = None;
        let mutated = mutate_paragraph_in_top(&mut blocks, &target, |para| {
            edit = Some(para.insert_inheriting(at.offset, text, &self.char_styles));
        });
        if mutated.is_none() {
            return self.clone();
        }
        let mut out = Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        if let Some(e) = edit {
            out.remap_text_edit_record(&target, e);
        }
        out
    }

    /// Issue #293 — Word applies formatting typed into an EMPTY paragraph to
    /// its mark as well (sticky formatting armed in an empty paragraph IS
    /// the mark's formatting). The interactive typing paths call this after
    /// overlaying pending formatting onto text typed into a paragraph that
    /// was empty: the mark takes the typed text's look, so the
    /// paragraph saves with a mark that agrees with its text. A no-op when
    /// they already agree (plain typing inherits the mark). Of a link
    /// inserted there the mark takes the formatting without the link's look
    /// (issue #846): the next text is no link. Issue #857 — hidden text
    /// typed there does not hide the mark: the paragraph (and the caret in
    /// it) would lose its line. `review` records the change of the mark; one
    /// that gives it the look it had at first is none (issue #1199).
    pub fn mark_follows_text(&self, para: &BlockPath, review: Option<ReviewStamp<'_>>) -> Self {
        let was = self.paragraph_at_path(para).filter(|p| !p.text.is_empty());
        let Some(was) = was else {
            return self.clone();
        };
        let style = was.mark_of_first_text(was.unlinked_style_at(0, &self.char_styles));
        if style == was.mark_style.as_deref().cloned().unwrap_or_default() {
            return self.clone();
        }
        let mut now = was.clone();
        now.mark_style = Some(Box::new(style));
        now.dirty = true;
        let mut looks = tracked_format::Looks::of(self);
        let look = looks.at(para, was.style_id.as_deref());
        now.settle_mark_change(was, review, &look);
        let mut out = self.clone();
        let _ = mutate_paragraph_in_top(&mut out.blocks, para, |p| *p = now);
        out
    }

    /// Apply a style `patch` over the logical range `[start, end)`. Splits and
    /// merges spans on every covered paragraph; unaffected paragraphs are
    /// structurally shared.
    ///
    /// Issue #509 — the range may cross anything: siblings, table cells,
    /// rows, a body -> table boundary, nested tables. Every paragraph it
    /// reaches ([`Self::range_targets`]) is styled — the first from
    /// `start.offset`, the last up to `end.offset`, the ones between
    /// whole — and every paragraph mark the range runs past gets the
    /// patch too ([`Self::apply_style_targets`], issue #489). Before,
    /// ranges whose ends had different parents styled the first paragraph
    /// only.
    pub fn apply_style(&self, start: LogicalPos, end: LogicalPos, patch: SpanStyle) -> Self {
        let targets = self.range_targets(&start, &end);
        self.apply_style_targets(&targets, patch)
    }

    /// Issue #509 — [`Self::apply_style`] over resolved
    /// [`RangeTarget`]s (a linear range's, or a `TABLE_CELLS`
    /// rectangle's: [`Self::cell_rect_targets`]). A target with no
    /// covered bytes and no mark to style is skipped (the paragraph is not
    /// even marked dirty); a covered mark ([`RangeTarget::mark`]) takes the
    /// patch on `Paragraph::mark_style` — an empty paragraph's, so typing
    /// there continues it (#293), and since issue #489 a paragraph's with
    /// text too, so a whole paragraph set to 8 pt has an 8 pt last line
    /// (the mark's face sizes it) and an 8 pt mark when emptied (Word).
    pub fn apply_style_targets(&self, targets: &[RangeTarget], patch: SpanStyle) -> Self {
        self.try_apply_style_targets(targets, patch)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::apply_style_targets`], `None` when the patch
    /// changes no character and no mark of the targets (every covered
    /// byte already shows what it sets, `direct_format`): no undo step,
    /// nothing dirtied.
    pub fn try_apply_style_targets(
        &self,
        targets: &[RangeTarget],
        patch: SpanStyle,
    ) -> Option<Self> {
        let live: Vec<&RangeTarget> = targets.iter().filter(|t| t.lo < t.hi || t.mark).collect();
        if live.is_empty() {
            return None;
        }
        let paths: Vec<BlockPath> = live.iter().map(|t| t.path.clone()).collect();
        let mut blocks = self.blocks.clone();
        let mut looks = tracked_format::Looks::of(self);
        let changed = mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let target = live[k];
            /* Issues #381 / #372 — text (and a mark) formatted back to
            what a tracked change recorded for it is no longer changed. */
            let look = looks.at(&target.path, para.style_id.as_deref());
            if target.lo < target.hi {
                *para = para.set_by_hand((target.lo, target.hi), &look, &patch);
                let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
                para.drop_restored_format_changes(lo, hi, &look);
            }
            if target.mark {
                para.patch_mark(&look, &patch);
                para.drop_restored_mark_change(&look);
            }
        });
        changed.then(|| self.with_blocks(blocks))
    }

    /// Issue #276 — give bytes `[at.offset, end)` of the paragraph at
    /// `at.path` exactly `style` ([`Paragraph::set_style`]). Used to
    /// restyle text just typed over a selection; a no-op when the path
    /// does not address a paragraph.
    pub fn set_span_style(&self, at: LogicalPos, end: u32, style: SpanStyle) -> Self {
        let mut out = self.clone();
        let _ = mutate_paragraph_in_top(&mut out.blocks, &at.path, |para| {
            *para = para.set_style(at.offset, end, style);
        });
        out
    }

    /// Set `align` on every paragraph the logical range `[start, end)` spans
    /// (Backlog #9). Paragraphs outside the range are structurally shared.
    /// `start`/`end` are expected in document order. PR 4: same-parent
    /// ranges spread across siblings; cross-container ranges align only
    /// `start`'s paragraph.
    pub fn set_alignment(&self, start: LogicalPos, end: LogicalPos, align: Alignment) -> Self {
        self.try_set_alignment(start, end, align)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_alignment`], `None` when every paragraph
    /// of the range shows `align` already (nothing to undo).
    pub fn try_set_alignment(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        align: Alignment,
    ) -> Option<Self> {
        self.try_align_to(start, end, AlignTo::logical(align))
    }

    /// Set paragraph base direction (`<w:bidi>`) on every paragraph the
    /// range spans. Mirrors [`Self::set_alignment`] but writes
    /// `props.direction` instead. The direction defines logical text
    /// flow + punctuation placement; alignment is a separate concern
    /// (visual anchoring). Word ties them with the
    /// writing-direction-relative `Start` / `End` alignment tokens —
    /// flipping direction automatically swaps which visual edge those
    /// resolve to, no alignment rewrite needed.
    pub fn set_direction(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        direction: TextDirection,
    ) -> Self {
        self.try_set_direction(start, end, direction)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_direction`], `None` when every paragraph
    /// of the range reads that way already.
    pub fn try_set_direction(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        direction: TextDirection,
    ) -> Option<Self> {
        let patch = ParagraphPatch {
            direction: Ask::Is(direction),
            ..ParagraphPatch::default()
        };
        self.try_set_paragraph_settings(start, end, &patch)
    }

    /// Index of the marker paragraph that closes the section covering
    /// `pos` (`None`: the body's terminal section covers it). The covering
    /// section is closed by the FIRST marker paragraph at index >= the
    /// position's top-level block; markers before it close earlier
    /// sections.
    fn covering_section_marker(&self, pos: &LogicalPos) -> Option<u32> {
        let block_idx = pos
            .path
            .steps
            .iter()
            .find_map(|s| match s {
                PathStep::Block(n) => Some(*n),
                PathStep::Cell { .. } => None,
            })
            .unwrap_or(0);
        self.blocks
            .iter()
            .enumerate()
            .skip(block_idx as usize)
            .find_map(|(i, b)| match b {
                Block::Paragraph(p) if p.section_end.is_some() => Some(i as u32),
                _ => None,
            })
    }

    /// Issue #503 - the page geometry of the section covering `pos`: the
    /// one a command for that position changes ([`SectionScope::At`]).
    pub fn section_geometry_at(&self, pos: &LogicalPos) -> PageGeometry {
        self.section_props_at(pos).1.geometry
    }

    /// Issue #610 — the width of the text area `geometry` gives a section of
    /// this document: between its margins, the binding gutter taken off
    /// ([`Section::page_geometry`]).
    pub fn text_width_of(&self, geometry: PageGeometry) -> f32 {
        self.settings.text_width_of(geometry)
    }

    /// The properties of the section covering `pos`, in their STORAGE home:
    /// the paragraph mark that closes it (its top-level block index), or
    /// the body's trailing section.
    fn section_props_at(&self, pos: &LogicalPos) -> (Option<u32>, &SectionProps) {
        let interior =
            self.covering_section_marker(pos)
                .and_then(|idx| match self.blocks.get(idx as usize) {
                    Some(Block::Paragraph(p)) => p.section_end.as_deref().map(|s| (idx, s)),
                    _ => None,
                });
        match interior {
            Some((idx, props)) => (Some(idx), props),
            None => (None, &self.body_section),
        }
    }

    /// Issue #43 — author a dynamic field at `at`: splice `cached`
    /// (the placeholder display text — resolved live at layout time)
    /// into the paragraph and stamp the `Field` overlay over it.
    /// `insert_text` shifts pre-existing span/field anchors; the new
    /// overlay is inserted in start order (fields stay disjoint —
    /// authoring inside another field's range is the caller's error,
    /// tolerated as overlapping overlays the renderer resolves
    /// last-wins). Callers reject table-cell paths (the cell reader
    /// cannot round-trip fields yet).
    pub fn insert_field_at(&self, at: LogicalPos, instruction: &str, cached: &str) -> Self {
        if cached.is_empty() || self.paragraph_at_path(&at.path).is_none() {
            return self.clone();
        }
        /* Issue #115 — the field anchors where `insert_text` actually
        landed: the offset snapped against the PRE-insert text (a
        post-insert snap could land inside `cached` itself). */
        let start = self
            .paragraph_at_path(&at.path)
            .map_or(0, |p| p.snap_offset(at.offset));
        let doc = self.insert_text(at.clone(), cached);
        let mut blocks = doc.blocks.clone();
        let ok = mutate_paragraph_in_top(&mut blocks, &at.path, |para| {
            para.fields.push(Field {
                start,
                end: start + cached.len() as u32,
                instruction: instruction.to_string(),
                span: None,
                source: None,
            });
            fields::sort_fields(&mut para.fields);
        });
        if ok.is_none() {
            return doc;
        }
        let mut next = doc;
        next.blocks = blocks;
        let made = next.paragraph_at_path(&at.path).and_then(|p| {
            let new = |f: &Field| f.is_local() && f.start == start;
            p.fields.iter().position(new)
        });
        match made {
            Some(index) => next.with_field_code_spelled(&at.path, index),
            None => next,
        }
    }

    /// Issue #782 — the value a field with `instruction` inserted at `at`
    /// ([`Self::insert_field_at`]) shows under `env`, its names in the
    /// language of the run it lands in, which has the formatting `look` when
    /// it takes the place of other text. `None` when `env` does not resolve
    /// the kind (a page number) or `at` addresses no paragraph.
    pub fn inserted_field_value(
        &self,
        at: &LogicalPos,
        instruction: &str,
        look: Option<&SpanStyle>,
        env: &FieldEnv,
    ) -> Option<String> {
        /* A digit says nothing about the script, so the text beside the
        insertion point decides it ([`StyleCascade::field_language`]). */
        let mut probe = self.insert_field_at(at.clone(), instruction, "0");
        let start = self.paragraph_at_path(&at.path)?.snap_offset(at.offset);
        if let Some(look) = look {
            let first = LogicalPos::new(at.path.clone(), start);
            probe = probe.set_span_style(first, start + 1, look.clone());
        }
        let para = probe.paragraph_at_path(&at.path)?;
        let field = para
            .fields
            .iter()
            .find(|f| f.start == start && f.end == start + 1)?;
        field
            .evaluate_in(&env.with_language(probe.field_language(para, field)))
            .filter(|v| !v.is_empty())
    }

    /// Phase 3 (#40) — insert a section break at `at`, Word-exact: the
    /// paragraph is split there (a break it ends a section with rides the
    /// right half, with its mark), and the left half ends a section like the
    /// one it was in the middle of ([`Self::end_section_on`]). Both begin
    /// with the same pages. Returns `self` unchanged when `at` addresses a
    /// table cell (an interior sectPr is a property of a body-level
    /// paragraph); the caller surfaces the rejection.
    pub fn insert_section_break_at(&self, at: LogicalPos, kind: SectionType) -> Self {
        let [PathStep::Block(block)] = at.path.steps[..] else {
            return self.clone();
        };
        if self.paragraph_at_path(&at.path).is_none() {
            return self.clone();
        }
        let covering = SectionProps::from(&self.section_for_block(block));
        let mut out = self.split_paragraph(at);
        out.end_section_on(block, covering, kind);
        out
    }

    /// Phase 3 (#39) — point the covering section's DEFAULT
    /// header/footer reference at `rid`. Backs materialize-on-enter and
    /// fork-on-enter: the caller has already installed the part under
    /// `rid` via [`Self::with_updated_header_part`] /
    /// [`Self::with_updated_footer_part`].
    pub fn set_section_hf_default_ref_at(&self, pos: LogicalPos, header: bool, rid: &str) -> Self {
        self.set_section_hf_ref_at(pos, header, HeaderFooterRole::Default, Some(rid))
    }

    /// Issues #70/#74 — the generalized ref setter: write (or CLEAR,
    /// with `rid: None`) any of the covering section's six
    /// (header/footer × default/first/even) reference slots.
    /// `None` is the Link-to-Previous storage state — inheritance is
    /// the ABSENCE of a slot (§17.10.3), so "relink" is a clear.
    pub fn set_section_hf_ref_at(
        &self,
        pos: LogicalPos,
        header: bool,
        role: HeaderFooterRole,
        rid: Option<&str>,
    ) -> Self {
        self.try_set_section_hf_ref_at(pos, header, role, rid)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::set_section_hf_ref_at`], `None` when the slot
    /// already holds exactly `rid` (a linked band linked again).
    pub fn try_set_section_hf_ref_at(
        &self,
        pos: LogicalPos,
        header: bool,
        role: HeaderFooterRole,
        rid: Option<&str>,
    ) -> Option<Self> {
        self.try_update_sections_in(&pos.into(), |props| {
            let rid = rid.map(str::to_string);
            let refs = if header {
                &mut props.header_refs
            } else {
                &mut props.footer_refs
            };
            match role {
                HeaderFooterRole::Default => refs.default = rid,
                HeaderFooterRole::First => refs.first = rid,
                HeaderFooterRole::Even => refs.even = rid,
            }
        })
    }

    /// Issue #74 — toggle `<w:titlePg/>` ("different first page") on
    /// the covering section.
    pub fn set_section_title_pg_at(&self, pos: LogicalPos, enabled: bool) -> Self {
        self.try_set_section_title_pg_at(pos, enabled)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::set_section_title_pg_at`], `None` when the
    /// section already says so.
    pub fn try_set_section_title_pg_at(&self, pos: LogicalPos, enabled: bool) -> Option<Self> {
        self.try_update_sections_in(&pos.into(), |props| props.title_pg = enabled)
    }

    /// Issue #74 — document-wide `<w:evenAndOddHeaders/>` toggle
    /// (settings.xml, NOT sectPr — even/odd is a document setting).
    /// Flips `settings_dirty` so the writer patches settings.xml.
    pub fn with_even_odd_headers(&self, enabled: bool) -> Self {
        self.try_with_even_odd_headers(enabled)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::with_even_odd_headers`], `None` when the
    /// document already says so.
    pub fn try_with_even_odd_headers(&self, enabled: bool) -> Option<Self> {
        if self.settings.even_and_odd_headers == enabled {
            return None;
        }
        let mut next = self.clone();
        next.settings.even_and_odd_headers = enabled;
        next.settings_dirty = true;
        Some(next)
    }

    /// Issue #860 — set (or clear) the page colour. Word turns
    /// `<w:displayBackgroundShape/>` on with the colour, and white paper
    /// needs neither. Issue #938 — `theme` is the theme colour it is the
    /// value of. Issue #935 — a gradient or picture goes with it. `None` when
    /// the pages already look like that.
    pub fn try_set_page_color(
        &self,
        color: Option<[u8; 3]>,
        theme: Option<ThemeColorRef>,
    ) -> Option<Self> {
        if self.settings.page_fill.is_none()
            && self.settings.shown_page_color() == color
            && (color.is_some() || self.settings.page_color.is_none())
            && (theme.is_none() || self.settings.page_color_theme == theme)
        {
            return None;
        }
        let mut next = self.clone();
        next.settings.page_color = color;
        next.settings.page_color_theme = theme.filter(|_| color.is_some());
        next.settings.page_fill = None;
        next.settings.display_background = color.is_some();
        next.settings_dirty = true;
        Some(next)
    }

    /// Sprint 2 (UI Edition) — `count` equal columns `gutter_pt` apart for
    /// the section containing the top-level block step at `pos`, the line
    /// between them kept ([`Self::try_set_section_columns_at`]).
    pub fn set_section_columns_at(&self, pos: LogicalPos, count: u8, gutter_pt: f32) -> Self {
        self.try_set_section_columns_at(pos, ColumnSpec::equal(count, gutter_pt), None)
            .unwrap_or_else(|| self.clone())
    }

    /// Issues #705 / #812 / #998 — give the sections of `at` the columns
    /// `spec` describes (equal ones, or explicit widths stored so that they
    /// fill each section's own text area, [`ColumnSpec::fit_to`]).
    /// `separator` sets the line between them, `None` leaves it as it is;
    /// `spec`'s own flag is not read. The paginator picks the new geometry up
    /// on the next reflow. `None` when their columns already lay out like
    /// that ([`ColumnSpec::lays_out_like`]) — nothing to undo.
    pub fn try_set_section_columns_at(
        &self,
        at: impl Into<SectionScope>,
        spec: ColumnSpec,
        separator: Option<bool>,
    ) -> Option<Self> {
        self.try_update_sections_in(&at.into(), |props| {
            let width = self.text_width_of(props.geometry);
            let mut next = ColumnSpec {
                separator: separator.unwrap_or(props.columns.separator),
                ..spec.clone()
            };
            next.fit_to(width);
            if !next.lays_out_like(&props.columns, width) {
                props.columns = next;
            }
        })
    }

    /// Issue #705 — `<w:sectPr><w:bidi/>`: the reading direction of the
    /// sections of `at` (their columns run right to left; no paragraph
    /// changes direction). `None` when they already have it.
    pub fn try_set_section_direction_at(
        &self,
        at: impl Into<SectionScope>,
        rtl: bool,
    ) -> Option<Self> {
        self.with_page_setup_at(
            &at.into(),
            &PageSetupChange {
                rtl: Some(rtl),
                ..PageSetupChange::default()
            },
        )
    }

    /* ===========================================================
    Sprint 7 (UI Edition) — review mutators.
    Track changes RECORDING (gating new edits as `<w:ins>`/`<w:del>`)
    is a separate Core Engine task and is NOT implemented here; the
    bridge `ToggleTrackChanges` surfaces an Error. The mutators
    below operate on revisions and comments already present in the
    `DocumentTree`.
    =========================================================== */

    /* Issue #305 — the single-revision accept / reject
    (`accept_revision_at` / `reject_revision_at`) lives in
    `revision_refs` and runs through the same resolver as accept-all
    (`revisions::DocumentTree::resolve_revisions`). */

    /// Issue #282 — the `w:id` the next new comment / reply gets: one
    /// above every id the document knows — `comment_defs`, every range
    /// (an anchor whose body is missing still owns its id) and every
    /// [`Self::deleted_comments`] tombstone (a deleted comment's source
    /// anchors may still sit in replayed bytes until the writer strips
    /// them; a reused id would let them stand in for the new comment's).
    ///
    /// Issue #692 — never one that is taken, and never above what a signed
    /// 32-bit number holds, as other programs read an id: when a file has
    /// used the numbers up to there, the lowest free one.
    pub fn next_comment_id(&self) -> u32 {
        const HIGHEST: u32 = i32::MAX as u32;
        let known = || {
            let ranges = self.comment_ranges.iter().map(|r| r.id);
            let defs = self.comment_defs.keys().copied();
            defs.chain(ranges)
                .chain(self.deleted_comments.iter().copied())
        };
        let next = known().filter(|id| *id <= HIGHEST).max().unwrap_or(0) + 1;
        if next <= HIGHEST {
            return next;
        }
        let taken: std::collections::BTreeSet<u32> = known().collect();
        (1..).find(|id| !taken.contains(id)).unwrap_or(next)
    }

    /// Sprint 7 (UI Edition) — append a new comment anchored to a
    /// logical range. Picks a fresh `id` ([`Self::next_comment_id`]) and
    /// installs both a `CommentDef` (a paragraph per line of `text`)
    /// and a matching `CommentRange`. Returns `(new_doc, id)`.
    pub fn insert_comment(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        text: String,
        author: String,
        date: String,
    ) -> (Self, u32) {
        let (start, end) = order_positions(self.snap_pos(start), self.snap_pos(end));
        let new_id = self.next_comment_id();
        let mut comment_defs = self.comment_defs.clone();
        comment_defs.insert(
            new_id,
            CommentDef {
                author,
                date,
                paragraphs: comment_text::comment_paragraphs(&text),
                resolved: false,
                /* Engine-minted comments have no paraId yet — their
                resolved state survives only in-memory until the
                comments.xml writer learns to mint paraIds. */
                parent_id: None,
                edited: false,
                placed: false,
            },
        );
        let mut comment_ranges = self.comment_ranges.clone();
        comment_ranges.push(CommentRange {
            id: new_id,
            start,
            end,
        });
        /* The mark in the text names a style, so the document has it. */
        let (marked, _) = self.with_char_style_for(COMMENT_MARK_STYLE);
        let doc = Self {
            comment_defs,
            comment_ranges,
            ..marked
        };
        (doc, new_id)
    }

    /// Issue #27 — append a threaded reply to an existing comment.
    /// Mints the next `w:id` ([`Self::next_comment_id`], same discipline
    /// as [`Self::insert_comment`]) and installs a `CommentDef` with
    /// `parent_id = Some(parent_id)`. The reply's `CommentRange` is
    /// CLONED from the parent's range (same `start` / `end`) — Word
    /// anchors replies on the parent's span, and the snapshot loop
    /// (which iterates `comment_ranges`) then surfaces the reply
    /// without any special-casing. A parent outside the body has marks
    /// instead of a range, and so has the reply (issue #264); one that is
    /// marked nowhere still accepts it.
    ///
    /// Returns `None` when `parent_id` names no existing comment —
    /// the wasm layer maps that to `Event::Error`.
    pub fn reply_to_comment(
        &self,
        parent_id: u32,
        text: String,
        author: String,
        date: String,
    ) -> Option<(Self, u32)> {
        if !self.comment_defs.contains_key(&parent_id) {
            return None;
        }
        let new_id = self.next_comment_id();
        /* The mark in the text names a style, so the document has it. */
        let (mut doc, _) = self.with_char_style_for(COMMENT_MARK_STYLE);
        doc.comment_defs.insert(
            new_id,
            CommentDef {
                author,
                date,
                paragraphs: comment_text::comment_paragraphs(&text),
                resolved: false,
                /* Engine-minted replies have no paraId yet — the
                comments.xml writer mints one at save time. */
                parent_id: Some(parent_id),
                edited: false,
                placed: false,
            },
        );
        match self.comment_ranges.iter().find(|r| r.id == parent_id) {
            Some(parent) => doc.comment_ranges.push(CommentRange {
                id: new_id,
                start: parent.start.clone(),
                end: parent.end.clone(),
            }),
            None => {
                if let Some(marked) = doc.with_story_reply(parent_id, new_id) {
                    doc = marked;
                }
            }
        }
        Some((doc, new_id))
    }

    /// Issue #690 — whether `id` names a comment of this document (a
    /// comment body or an anchored range). A deleted comment is
    /// tombstoned, never live again.
    pub fn has_comment(&self, id: u32) -> bool {
        self.comment_defs.contains_key(&id) || self.comment_ranges.iter().any(|r| r.id == id)
    }

    /// Sprint 7 (UI Edition) — remove a comment by id from both
    /// `comment_defs` and `comment_ranges`.
    ///
    /// Issue #27 — deletion CASCADES through the reply thread: every
    /// comment whose `parent_id` chain (walked transitively) reaches
    /// the deleted id is removed too, along with its ranges. Deleting
    /// a reply leaves its parent untouched.
    ///
    /// Issue #282 — every removed id is tombstoned in
    /// [`Self::deleted_comments`] (the writer strips its anchors from
    /// replayed source bytes and its body from `comments.xml`).
    /// Issue #690 — an id [`Self::has_comment`] does not know leaves the
    /// tree as it is; the engine answers it with a typed error instead.
    pub fn delete_comment(&self, id: u32) -> Self {
        self.delete_comments(&[id])
    }

    /// [`Self::delete_comment`] for each of `ids`.
    pub(crate) fn delete_comments(&self, ids: &[u32]) -> Self {
        /* Transitive closure of the threads rooted at `ids`. Fixpoint
        loop — reply chains are short (Word nests one level, but a
        chain of replies-to-replies still terminates because each
        pass only ever adds ids). */
        let mut doomed: std::collections::HashSet<u32> = ids.iter().copied().collect();
        loop {
            let before = doomed.len();
            for (cid, def) in &self.comment_defs {
                if let Some(pid) = def.parent_id
                    && doomed.contains(&pid)
                {
                    doomed.insert(*cid);
                }
            }
            if doomed.len() == before {
                break;
            }
        }
        /* Issue #282 — tombstone every id that existed (a def or a
        range), so the writer strips its anchors from replayed source
        bytes and its body from `comments.xml`. */
        let mut deleted_comments = self.deleted_comments.clone();
        deleted_comments.extend(doomed.iter().copied().filter(|cid| {
            self.comment_defs.contains_key(cid) || self.comment_ranges.iter().any(|r| r.id == *cid)
        }));
        deleted_comments.sort_unstable();
        deleted_comments.dedup();
        let mut comment_defs = self.comment_defs.clone();
        comment_defs.retain(|cid, _| !doomed.contains(cid));
        let mut comment_ranges = self.comment_ranges.clone();
        comment_ranges.retain(|r| !doomed.contains(&r.id));
        Self {
            blocks: self.blocks.clone(),
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs,
            comment_ranges,
            deleted_comments,
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        }
    }

    /// Sprint 7 (UI Edition) — set the in-memory `resolved` flag on
    /// the comment with the given id. No `commentsExtended.xml`
    /// round-trip yet — see Core Engine backlog.
    pub fn set_comment_resolved(&self, id: u32, resolved: bool) -> Self {
        let mut comment_defs = self.comment_defs.clone();
        if let Some(cd) = comment_defs.get_mut(&id) {
            cd.resolved = resolved;
        }
        Self {
            blocks: self.blocks.clone(),
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs,
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        }
    }

    /// Sprint 6 (UI Edition) — set `<w:pPr><w:ind>` (paragraph
    /// indentation) on every paragraph the range spans. Values in pt
    /// (1 pt = 20 twips). `first_line_pt > 0` populates
    /// `first_line_twips`; `first_line_pt < 0` populates
    /// `hanging_twips` with `|first_line_pt| * 20` (Word's mutually-
    /// exclusive `<w:firstLine>` vs `<w:hanging>` semantics).
    ///
    /// `start_pt` / `end_pt` may be **negative** — a negative `<w:start>` /
    /// `<w:end>` is a Word/Google-Docs *outdent* that pulls the leading /
    /// trailing edge into the page margin. ECMA-376 defines `w:start` /
    /// `w:end` as `ST_SignedTwipsMeasure`, so negative twips round-trip
    /// faithfully through the `.docx` writer. `first_line_pt` stays signed
    /// only through the `firstLine` / `hanging` split — both of those are
    /// `ST_TwipsMeasure` (unsigned), so the magnitude is always stored
    /// non-negative.
    pub fn set_paragraph_indent(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        start_pt: f32,
        end_pt: f32,
        first_line_pt: f32,
    ) -> Self {
        let sides = IndentPatch {
            start_pt: Some(start_pt),
            end_pt: Some(end_pt),
            first_line_pt: Some(first_line_pt),
        };
        self.try_set_paragraph_indent(start, end, sides)
            .unwrap_or_else(|| self.clone())
    }

    /// [`Self::set_paragraph_indent`] for the sides `patch` names: every
    /// paragraph keeps its own of the others (issue #863). `None` when all of
    /// them show it already (issue #783).
    pub fn try_set_paragraph_indent(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        patch: IndentPatch,
    ) -> Option<Self> {
        /* No `.max(0.0)` floor: negative start/end are first-class outdents
        (Bug B — "the grey area"). The Ruler clamps the drag to the page
        edge so the model never receives an outdent larger than the margin. */
        let ask = |pt: Option<f32>| pt.map(|pt| (pt * 20.0).round() as i32).into();
        let patch = ParagraphPatch {
            start: ask(patch.start_pt),
            end: ask(patch.end_pt),
            first_line: ask(patch.first_line_pt),
            ..ParagraphPatch::default()
        };
        self.try_set_paragraph_settings(start, end, &patch)
    }

    /// Issue #277 — the style a paragraph created by Enter at the end
    /// of a `style_id` paragraph takes: the style's `<w:next>` when it
    /// names a DIFFERENT style this document defines, else `None`
    /// (keep the same style).
    pub fn next_style_after(&self, style_id: Option<&str>) -> Option<String> {
        let id = style_id?;
        let next = self.styles.get(id)?.next.as_deref()?;
        (next != id && self.styles.contains_key(next)).then(|| next.to_owned())
    }

    /// Sprint 12 (#11) — resolve the paragraph cascade for `style_id`
    /// into a flat `ParaProperties`. Cycle-safe (visited set) +
    /// depth-capped at [`MAX_STYLE_CHAIN`] entries, matching ECMA-376
    /// §17.7.4.5 implementation guidance. Used both by
    /// [`Self::recompute_paragraph_props`] (on every style mutation)
    /// and by the reader's first-pass cascade. Issue #556 — a paragraph
    /// naming no (defined) style resolves through the DEFAULT paragraph
    /// style ([`StyleCascade::applied_style`]).
    pub fn resolve_style_cascade(&self, style_id: Option<&str>) -> ParaProperties {
        StyleCascade::new(&self.styles).para(&self.style_defaults, style_id)
    }

    /// Issue #29 — the RUN half of the cascade: fold
    /// `style_run_defaults → pStyle chain <w:rPr>` (root → leaf) into
    /// the `SpanStyle` a run inherits before its direct formatting.
    /// Same cycle / depth guards as [`Self::resolve_style_cascade`].
    pub fn resolve_style_run_cascade(&self, style_id: Option<&str>) -> SpanStyle {
        resolve_run_cascade(&self.styles, &self.style_run_defaults, style_id)
    }

    /// Issue #556 — this document's paragraph-style cascade
    /// ([`StyleCascade`]), the default paragraph style looked up once —
    /// and, issue #558, its default character style.
    pub fn style_cascade(&self) -> StyleCascade<'_> {
        StyleCascade::new(&self.styles)
            .with_default_character(self.default_char_style.as_ref())
            .with_character_styles(&self.char_styles, &self.style_run_defaults)
            .with_paragraph_defaults(&self.style_defaults)
    }

    /// Issue #558 — the effective formatting of text whose own run
    /// formatting is `own` (`None`: no span covers it) in a `style_id`
    /// paragraph: `docDefaults → pStyle chain → its character style (the
    /// default one when `own` names none) → own`
    /// ([`StyleCascade::text_style`]).
    pub fn resolve_text_style(&self, style_id: Option<&str>, own: Option<&SpanStyle>) -> SpanStyle {
        let cascade = self.style_cascade();
        cascade.text_style(&cascade.run(&self.style_run_defaults, style_id), own)
    }

    /// Issue #560 — a paragraph the engine mints, formatted with the
    /// default paragraph style through the document's ONE cascade
    /// ([`StyleCascade::new_paragraph`]). Every structural insert takes
    /// its new paragraphs here, never from `Paragraph::default()`.
    pub fn new_paragraph(&self) -> Paragraph {
        self.new_paragraph_in_style(None)
    }

    /// Issue #560 — [`Self::new_paragraph`] formatted with `style_id`
    /// (a note body's `FootnoteText`).
    pub fn new_paragraph_in_style(&self, style_id: Option<String>) -> Paragraph {
        self.style_cascade()
            .new_paragraph(&self.style_defaults, style_id)
    }

    /// Issue #560 — a fresh table cell (Word's default borders) holding
    /// one [`Self::new_paragraph`].
    pub fn new_table_cell(&self) -> TableCell {
        table_cell_holding(self.new_paragraph())
    }

    /// Issue #630 — `self` after a structural edit that minted `minted`
    /// ([`Self::new_paragraph`]): when the cascade made it a list item
    /// (a default paragraph style carrying a `<w:numPr>`), the markers are
    /// re-stamped so it shows its marker at once, numbered in document
    /// order with the rest — as it will after save + reopen. A minted
    /// paragraph in no list moves no counter: nothing to do.
    fn with_minted_list_markers(self, minted: Option<&Paragraph>) -> Self {
        if minted.is_some_and(|p| p.list_item.is_some()) {
            self.with_list_markers_refreshed()
        } else {
            self
        }
    }

    /// The paragraph a [`Self::new_table_cell`] holds.
    fn minted_in_cell(cell: &TableCell) -> Option<&Paragraph> {
        cell.blocks.first().and_then(Block::as_paragraph)
    }

    /// Sprint 12 (#11) — apply `style_id` to every paragraph the range
    /// spans. The user's pre-existing `direct_overrides` are
    /// preserved; only `props` (the resolved view) is recomputed so
    /// downstream rendering picks up the cascade. Empty `style_id`
    /// detaches the paragraph from any style (resolved view falls
    /// back to `style_defaults ∪ direct_overrides`). Issue #630 — the
    /// list membership follows the new cascade too (a paragraph's own
    /// `<w:numPr>` stays; a binding only the old style gave goes), and
    /// the markers are re-stamped. Issue #747 — the paragraph's text
    /// takes the style: direct CHARACTER formatting covering most of it
    /// is removed, emphasis on part of it stays
    /// ([`Paragraph::reset_direct_formatting_for_style`]). Issue #801 — text
    /// of the range in the character half of a linked style ("Heading 1" on
    /// a few words) is in that paragraph style: the new one takes its place.
    /// A character style of its own (`Emphasis`) stays.
    pub fn set_paragraph_style(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        style_id: Option<String>,
    ) -> Self {
        self.try_set_paragraph_style(start, end, style_id)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_paragraph_style`], `None` when every
    /// paragraph of the range already is in `style_id` with the
    /// properties, list binding and text formatting its cascade gives
    /// (re-applying the style changes nothing).
    pub fn try_set_paragraph_style(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        style_id: Option<String>,
    ) -> Option<Self> {
        /* Issue #785 — a Word built-in id the table lacks (every style of
        an engine-authored document) resolves to the document's style of
        that built-in name, else Word's definition is materialized, so the
        paragraph shows it and Enter follows its `<w:next>`. */
        if let Some(id) = style_id.as_deref()
            && !self.styles.contains_key(id)
        {
            let (with_def, resolved) = self.with_style_for(id);
            if with_def.styles.contains_key(&resolved) {
                let minted = !self.styles.contains_key(&resolved);
                let styled = with_def.try_set_paragraph_style(start, end, Some(resolved));
                /* A definition added to the table is a change by itself. */
                return if minted {
                    Some(styled.unwrap_or(with_def))
                } else {
                    styled
                };
            }
        }
        let cascade = self.style_cascade();
        let (start, end) = order_positions(start, end);
        let targets = self.range_targets(&start, &end);
        let paths: Vec<BlockPath> = targets.iter().map(|t| t.path.clone()).collect();
        let mut blocks = self.blocks.clone();
        mutate_format_in_top(&mut blocks, &paths, |k, para| {
            self.put_in_style(&cascade, para, &targets[k], style_id.as_deref());
        })
        /* Issue #630 — a style that binds a list (`List Bullet`, a
        numbered heading) makes its paragraphs list items now: their
        markers are stamped with the rest of the document's. */
        .then(|| self.with_blocks(blocks).with_list_markers_refreshed())
    }

    /// `para`, of which `target` is chosen, in the paragraph style `style_id`.
    /// No name at all takes the paragraph's own away, also the default
    /// style's; else a paragraph in that style already keeps how it says so.
    fn put_in_style(
        &self,
        cascade: &StyleCascade,
        para: &mut Paragraph,
        target: &RangeTarget,
        style_id: Option<&str>,
    ) {
        self.take_out_of_linked_halves(para, target);
        /* Issue #747 — the text takes the style: direct character
        formatting covering most of the paragraph goes (Word). */
        *para = para.reset_direct_formatting_for_style();
        let named = cascade.named_style(style_id.map(str::to_owned));
        if style_id.is_none() || cascade.named_style(para.style_id.clone()) != named {
            para.style_id = named;
        }
        cascade.recompute(para, &self.style_defaults);
    }

    /// Issue #21 — mutate an existing style definition in-place and
    /// re-cascade every styled paragraph (body + table cells). Patch
    /// semantics: `None` leaves a half untouched; `Some(patch)` folds
    /// over the current definition via `merged_with`. `based_on` is the
    /// three-state knob (leave / clear / re-parent). Direct overrides
    /// survive verbatim — the #11 re-application discipline. Flips
    /// `styles_dirty` so the writer regenerates `word/styles.xml`.
    /// Unknown `style_id` is a no-op clone.
    pub fn modify_style(
        &self,
        style_id: &str,
        para_patch: Option<ParaProperties>,
        run_patch: Option<SpanStyle>,
        based_on: Option<Option<String>>,
        display_name: Option<String>,
    ) -> Self {
        self.try_modify_style(style_id, para_patch, run_patch, based_on, display_name)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::modify_style`], `None` when the patch leaves
    /// the DEFINITION as it is (or no style has that id): what the command
    /// touches is the definition, everything else follows from it.
    pub fn try_modify_style(
        &self,
        style_id: &str,
        para_patch: Option<ParaProperties>,
        run_patch: Option<SpanStyle>,
        based_on: Option<Option<String>>,
        display_name: Option<String>,
    ) -> Option<Self> {
        let change = StyleChange {
            para: para_patch,
            run: run_patch,
            based_on,
            name: display_name,
            ..StyleChange::default()
        };
        self.try_change_style(style_id, change).ok().flatten()
    }

    /// Every paragraph of every story (issue #1073: the notes and the text
    /// boxes too) resolved again against the style table and the document
    /// defaults (the run half folds at span-materialize time, so it
    /// re-cascades for free). Recomputing unstyled paragraphs too is a
    /// harmless idempotent fold — cheaper than chain-membership bookkeeping
    /// and immune to basedOn re-parenting edge cases. A block nothing changed
    /// in stays the one it was, shared with the other states of the document.
    pub(crate) fn with_styles_applied(mut self) -> Self {
        /* Issue #556 — the default paragraph style looked up once for
        the whole sweep (unstyled paragraphs re-cascade through it). */
        let cascade = StyleCascade::new(&self.styles);
        for i in 0..self.blocks.len() {
            let mut b = self.blocks[i].clone();
            if cascade.recompute_block(&mut b, &self.style_defaults) {
                self.blocks.set(i, b);
            }
        }
        /* Design review B5 — header/footer paragraphs carry the SAME
        baked cascade; skipping them left band paragraphs styled with
        the pre-mutation look until an unrelated part edit. Recompute
        every part; dirty tracking is untouched (a pure cascade
        recompute does not change the part's serialized styling —
        `pStyle` stays; the writer re-resolves at emission). */
        for part in self.headers.values_mut().chain(self.footers.values_mut()) {
            for b in part.iter_mut() {
                cascade.recompute_block(b, &self.style_defaults);
            }
        }
        for notes in [&mut self.footnote_stories, &mut self.endnote_stories] {
            if !notes.is_empty() {
                for b in notes.values_mut().flat_map(|note| &mut note.body) {
                    cascade.recompute_block(b, &self.style_defaults);
                }
            }
        }
        /* Issue #630 — a re-cascade can bind / unbind lists (a style's
        `<w:numPr>`): re-stamp the markers. */
        let mut out = self.with_list_markers_refreshed();
        out.restamp_other_stories();
        out
    }

    /// Sprint 6 (UI Edition) — set `<w:pPr><w:spacing w:line>` as an
    /// `Auto` (multiplier) line height. 240 twips = single (1.0×).
    /// `multiplier <= 0.0`: the paragraph has none of its own any more, its
    /// style's shows.
    pub fn set_line_spacing(&self, start: LogicalPos, end: LogicalPos, multiplier: f32) -> Self {
        self.try_set_line_spacing(start, end, multiplier)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_line_spacing`], `None` when every
    /// paragraph of the range shows it already.
    pub fn try_set_line_spacing(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        multiplier: f32,
    ) -> Option<Self> {
        let twips = (multiplier * 240.0).round() as i32;
        let line = match multiplier > 0.0 {
            true => Ask::Is(LineHeight::Auto { twips }),
            false => Ask::Beneath,
        };
        let patch = ParagraphPatch {
            line,
            ..ParagraphPatch::default()
        };
        self.try_set_paragraph_settings(start, end, &patch)
    }

    /// [`Self::try_set_paragraph_shading`], this document when nothing changes.
    pub fn set_paragraph_shading(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        color: Option<[u8; 4]>,
    ) -> Self {
        self.try_set_paragraph_shading(start, end, color)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #50 — re-stamp `resolved_marker` / `resolved_list_indent`
    /// across the document's paragraphs after a structural mutation
    /// (split / merge / splice). `Paragraph::split_at` / `concat` clone
    /// the stamped fields onto both outputs, so without a refresh an
    /// Enter inside a numbered list shows the head's marker twice
    /// instead of renumbering the tail. Cheap early-out when the
    /// document carries no list paragraphs.
    ///
    /// Issue #509 — the walk is document-order DEEP (table cells and
    /// nested tables, [`visit_rendered_paragraphs`]): a list item in a
    /// cell is numbered in sequence with the body's and keeps a marker
    /// through every edit. It used to see top-level paragraphs only, so a
    /// Bullet applied to a cell paragraph set `list_item` and never got a
    /// marker to paint.
    pub fn with_list_markers_refreshed(mut self) -> Self {
        /* The hot path (Enter / paste / merge in a document with no list):
        a non-allocating scan that stops at the first list paragraph. */
        if !has_rendered_list_paragraph(self.blocks.iter(), 0) {
            return self;
        }
        let mut paragraphs: Vec<&Paragraph> = Vec::new();
        let mut steps = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut steps, 0, &mut |_, p| {
            paragraphs.push(p);
        });
        /* Two passes so the blocks stay shared on the hot edit path:
        compute the expected stamps immutably, then copy ONLY the
        paragraphs whose stamps actually changed. An Enter inside
        a bullet list changes nothing ("•" stays "•"); a numbered-list
        edit touches only the renumbered tail — a blanket `iter_mut()`
        would copy every block of the document on each split/merge/paste. */
        let expected =
            numbering::compute_markers(paragraphs, &self.numbering, |p| self.marker_language(p));
        let mut stale: Vec<(BlockPath, Option<String>, Option<Indent>)> = Vec::new();
        let mut k = 0;
        visit_rendered_paragraphs(self.blocks.iter(), &mut steps, 0, &mut |steps, p| {
            if let Some((marker, indent)) = expected.get(k)
                && (p.resolved_marker != *marker || p.resolved_list_indent != *indent)
            {
                stale.push((
                    BlockPath {
                        steps: steps.to_vec(),
                    },
                    marker.clone(),
                    *indent,
                ));
            }
            k += 1;
        });
        for (path, marker, indent) in stale {
            let Some(PathStep::Block(n)) = path.steps.first().copied() else {
                continue;
            };
            let Some(block) = self.blocks.get_mut(n as usize) else {
                continue;
            };
            /* A stamp is derived state: it must not dirty the table it
            sits in (the writer regenerates dirty tables). */
            if let Some(p) = paragraph_in_block_mut(block, &path.steps[1..], false) {
                p.resolved_marker = marker;
                p.resolved_list_indent = indent;
            }
        }
        self
    }

    /// Sprint 13 (#12) — make every paragraph the range spans an item
    /// of a `kind` list at level 0, then re-resolve markers for the whole
    /// document. Issue #689 — WHICH list is Word's rule
    /// ([`Self::list_to_join`]): the list of the paragraph just before the
    /// range (in numbering order) when it is a `kind` list, else one a
    /// paragraph of the range already belongs to, else the list of the
    /// paragraph just after it;
    /// with none of those the range starts a NEW list
    /// ([`numbering::NumberingDefinitions::start_new_list`]: a fresh
    /// `<w:num>` over the stock abstract definition), so it counts from 1
    /// instead of continuing whichever numbered list the document had. In
    /// Arabic text it counts in its digits ([`Self::button_marker`]).
    pub fn toggle_list_on_range(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        kind: numbering::ListSynthesisKind,
    ) -> Self {
        self.toggle_list_on_range_joining(start, end, kind, None)
            .0
            .unwrap_or_else(|| self.clone())
    }

    /// [`Self::toggle_list_on_range`] that reports what it did: the new
    /// tree, `None` when every targeted paragraph already is an item of
    /// the chosen list (issue #690 — the command then changes nothing
    /// and must not take an undo step), and the list it bound the range
    /// to (`None` when the range addresses no paragraph). `join` binds
    /// the range to that list instead of choosing one (when it is a
    /// `kind` list of this tree): a caller folding one toggle over the
    /// pieces of a cell rectangle passes the first piece's list on, so
    /// the whole selection is ONE list, as Word numbers a column of
    /// cells.
    ///
    /// The numbering store is cloned; only a toggle that starts a new list
    /// appends to it (and flips its `dirty`), so a toggle that joins an
    /// existing list keeps `numbering.xml` byte-identical.
    pub fn toggle_list_on_range_joining(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        kind: numbering::ListSynthesisKind,
        join: Option<u32>,
    ) -> (Option<Self>, Option<u32>) {
        let (start, end) = order_positions(start, end);
        let paths = self.range_paragraph_paths(&start, &end);
        if paths.is_empty() {
            return (None, None);
        }
        let mut next_numbering = self.numbering.clone();
        let is_kind = |n: u32| self.numbering.list_kind_of(n) == Some(kind);
        let num_id = join
            .filter(|n| is_kind(*n))
            .or_else(|| self.list_to_join(&paths, is_kind))
            .unwrap_or_else(|| {
                let levels = self.button_marker(&paths, kind).levels();
                Arc::make_mut(&mut next_numbering).start_list_of(levels)
            });
        (
            self.bound_to_list(&paths, num_id, next_numbering),
            Some(num_id),
        )
    }

    /// The paragraphs `paths` as items of the list `num_id` of
    /// `next_numbering`, the document's lists from now on, with every marker
    /// stamped again. `None` when all of them are already.
    pub(crate) fn bound_to_list(
        &self,
        paths: &[BlockPath],
        num_id: u32,
        next_numbering: Arc<numbering::NumberingDefinitions>,
    ) -> Option<Self> {
        let mut blocks = self.blocks.clone();
        /* Issue #630 — the binding is the paragraph's own (direct)
        `<w:numPr>`, so a later restyle keeps it. A paragraph already in
        the list (through its own `<w:numPr>` or its style's) is left as
        it is (#690). */
        let target_of = |para: &Paragraph| ListItem {
            /* Issue #1004 — an item keeps its level, so a nested list stays
            nested when its kind changes. */
            num_id,
            ilvl: para.list_item.map_or(0, |item| item.ilvl),
        };
        let (styled, list_style) =
            self.with_list_paragraph_style(paths, |para| para.list_item != Some(target_of(para)));
        let cascade = styled.style_cascade();
        let changed = mutate_changed_paragraphs_in_top(&mut blocks, paths, |_, para| {
            let target = target_of(para);
            if para.list_item == Some(target) {
                return false;
            }
            if self.is_unstyled(para) {
                para.style_id.clone_from(&list_style);
                cascade.recompute(para, &self.style_defaults);
            }
            cascade.bind_list(para, &self.style_defaults, Some(target));
            /* resolved_marker is re-stamped by the document-wide
            resolver below — clearing now keeps it consistent if the
            resolver bails on a malformed cascade. */
            para.resolved_marker = None;
            true
        });
        if !changed {
            return None;
        }
        /* Document-wide marker refresh — counters reset at the top
        because the toggled range might appear in the middle. */
        let mut paragraph_refs = rendered_paragraphs_mut(blocks.iter_mut());
        numbering::resolve_markers_in_place(&mut paragraph_refs, &next_numbering, |p| {
            self.marker_language(p)
        });
        Some(Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: styled.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: styled.char_styles.clone(),
            styles_dirty: styled.styles_dirty,
            numbering: next_numbering,
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        })
    }

    /// Issue #42 — demote (`delta > 0`) or promote (`delta < 0`) the
    /// outline level of every list paragraph the range spans. Clamped to
    /// `0..=8`, Word's nine outline levels; where the list has fewer, the key
    /// leads elsewhere ([`Self::level_step`]). Paragraphs with no
    /// `list_item` (not in a list) are left untouched — this is a no-op
    /// on plain body text, matching the Tab-key contract in the shell.
    pub fn change_list_level_on_range(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        delta: i8,
    ) -> Self {
        self.try_change_list_level_on_range(start, end, delta)
            .unwrap_or_else(|| self.clone())
    }

    /// [`Self::change_list_level_on_range`], `None` when no targeted
    /// paragraph's level moves (issue #672: Shift+Tab on a top-level item,
    /// Tab at level 8, a range with no list item) — the command then
    /// changes nothing and must not take an undo step.
    pub fn try_change_list_level_on_range(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        delta: i8,
    ) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        /* Issue #1250 — an item on the last level of its list moves itself. */
        let indented =
            self.try_change_settings(start.clone(), end.clone(), &mut |para, _| ParagraphPatch {
                start: match self.level_step(para, delta) {
                    LevelStep::Indent(start) => Ask::Is(start),
                    _ => Ask::Leave,
                },
                ..ParagraphPatch::default()
            });
        let mut blocks = indented.as_ref().unwrap_or(self).blocks.clone();
        /* Issue #630 — a level change is direct formatting (Word writes
        the paragraph's own `<w:numPr>` for it), whether the list came
        from the paragraph or from its style. */
        let cascade = self.style_cascade();
        let paths = self.range_paragraph_paths(&start, &end);
        let changed = mutate_changed_paragraphs_in_top(&mut blocks, &paths, |k, para| {
            let Some(item) = para.list_item else {
                return false;
            };
            /* One step a key: the item as it was says which, not the one that
            has just moved. */
            let was = self.paragraph_at_path(&paths[k]);
            let ilvl = match was.map_or(LevelStep::Stays, |p| self.level_step(p, delta)) {
                LevelStep::Stays | LevelStep::Indent(_) => return false,
                LevelStep::Style(id) => {
                    para.style_id = Some(id.to_owned());
                    para.direct_overrides.list_item = None;
                    cascade.recompute(para, &self.style_defaults);
                    para.resolved_marker = None;
                    return true;
                }
                LevelStep::Level(ilvl) => ilvl,
            };
            /* Issue #1224 — a heading's level is its style's: a Heading 1 one
            level deeper is a Heading 2 (Word for the web). */
            if let Some(style) = self.style_of_level(para, ilvl) {
                let whole = RangeTarget {
                    path: paths[k].clone(),
                    lo: 0,
                    hi: para.text.len() as u32,
                    mark: true,
                };
                para.direct_overrides.list_item = None;
                self.put_in_style(&cascade, para, &whole, Some(style));
                para.resolved_marker = None;
                return true;
            }
            cascade.bind_list(para, &self.style_defaults, Some(ListItem { ilvl, ..item }));
            /* resolved_marker is re-stamped by the document-wide
            resolver below — clearing now keeps it consistent if the
            resolver bails on a malformed cascade. */
            para.resolved_marker = None;
            true
        });
        if !changed {
            return indented;
        }
        /* Document-wide marker refresh — counters reset at the top
        because the changed range might appear in the middle. */
        let mut paragraph_refs = rendered_paragraphs_mut(blocks.iter_mut());
        numbering::resolve_markers_in_place(&mut paragraph_refs, &self.numbering, |p| {
            self.marker_language(p)
        });
        Some(Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        })
    }

    /// Sprint 5 (UI Edition) — clear `list_item` on every paragraph
    /// the range spans (removing list membership cannot introduce a
    /// dangling `num_id`).
    pub fn clear_list_item_on_range(&self, start: LogicalPos, end: LogicalPos) -> Self {
        self.try_clear_list_item_on_range(start, end)
            .unwrap_or_else(|| self.clone())
    }

    /// [`Self::clear_list_item_on_range`], `None` when no paragraph of the
    /// range is a list item (issue #690: `ToggleList Off` on plain text
    /// changes nothing and must not take an undo step).
    pub fn try_clear_list_item_on_range(&self, start: LogicalPos, end: LogicalPos) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        let mut blocks = self.blocks.clone();
        let paths = self.range_paragraph_paths(&start, &end);
        /* Issue #630 — out of the list for good: a binding the
        paragraph's style gives it is removed with a direct `numId` 0
        (`StyleCascade::bind_list`), or it comes back on the next restyle
        and on save + reopen. A paragraph in no list is left as it is
        (#690). */
        let cascade = self.style_cascade();
        let changed = mutate_changed_paragraphs_in_top(&mut blocks, &paths, |_, para| {
            if para.list_item.is_none() {
                return false;
            }
            if self.is_list_paragraph(para) {
                para.style_id = None;
                cascade.recompute(para, &self.style_defaults);
            }
            cascade.bind_list(para, &self.style_defaults, None);
            para.resolved_marker = None;
            para.resolved_list_indent = None;
            true
        });
        if !changed {
            return None;
        }
        let cleared = Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        Some(cleared.with_list_markers_refreshed())
    }

    /// Issue #689 — the list a toggle over the paragraphs `paths`
    /// (document order) joins, Word's way: the paragraph just BEFORE the
    /// first one when it is an item of a list that is `of_that_kind` — the
    /// toggle continues that list; else the first paragraph of the range that
    /// already is (re-toggling a list's own items keeps their list); else
    /// the paragraph just AFTER the last one. `None` = start a new list.
    /// "Before" / "after" are taken in the order list numbering counts in
    /// ([`visit_rendered_paragraphs`]: cells row by row, into and out of
    /// tables), so a paragraph right below a table continues a list that
    /// ends in the table's last cell, as the counters would.
    pub(crate) fn list_to_join(
        &self,
        paths: &[BlockPath],
        of_that_kind: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        /* Issue #972 — the numbers of the headings are no list a text
        paragraph continues: it would be the next heading, and every later
        heading would move on. */
        let headings = toc::HeadingLevels::of(self);
        let of_headings = self
            .paragraph_at_path(paths.first()?)
            .is_some_and(|p| headings.level(p).is_some());
        let list_of = |p: &Paragraph| {
            p.list_item
                .map(|item| item.num_id)
                .filter(|n| of_that_kind(*n))
                .filter(|_| headings.level(p).is_some() == of_headings)
        };
        let first = paths.first()?.steps.as_slice();
        let last = paths.last()?.steps.as_slice();
        let (mut prev, mut before, mut after) = (None, None, None);
        let (mut seen_first, mut seen_last) = (false, false);
        let mut steps = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut steps, 0, &mut |path, p| {
            if seen_last {
                after = after.or(Some(p));
                return;
            }
            if !seen_first && path == first {
                before = prev;
                seen_first = true;
            }
            if seen_first && path == last {
                seen_last = true;
            }
            prev = Some(p);
        });
        before
            .and_then(list_of)
            .or_else(|| {
                paths
                    .iter()
                    .find_map(|path| self.paragraph_at_path(path).and_then(list_of))
            })
            .or_else(|| after.and_then(list_of))
    }

    /// Sprint 4 (UI Edition) — set `<w:pgMar>` (top/right/bottom/left
    /// in points) on the section containing the top-level block step
    /// at `pos`. Header/footer offsets and the gutter are preserved.
    pub fn set_section_margins_at(
        &self,
        pos: LogicalPos,
        top_pt: f32,
        right_pt: f32,
        bottom_pt: f32,
        left_pt: f32,
    ) -> Self {
        self.try_set_section_margins_at(pos, top_pt, right_pt, bottom_pt, left_pt)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::set_section_margins_at`], `None` when the
    /// section already has these margins.
    pub fn try_set_section_margins_at(
        &self,
        pos: LogicalPos,
        top_pt: f32,
        right_pt: f32,
        bottom_pt: f32,
        left_pt: f32,
    ) -> Option<Self> {
        self.with_page_setup_at(
            &pos.into(),
            &PageSetupChange {
                margins: PageMargins::all(top_pt, right_pt, bottom_pt, left_pt),
                ..PageSetupChange::default()
            },
        )
    }

    /// Sprint 4 (UI Edition) — force the orientation of the section
    /// containing `pos`. Its margins turn with the page (issue #974,
    /// [`PageSetupChange::landscape`]).
    pub fn set_section_orientation_at(&self, pos: LogicalPos, landscape: bool) -> Self {
        self.try_set_section_orientation_at(pos, landscape)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::set_section_orientation_at`], `None` when the
    /// page already lies that way.
    pub fn try_set_section_orientation_at(&self, pos: LogicalPos, landscape: bool) -> Option<Self> {
        self.with_page_setup_at(
            &pos.into(),
            &PageSetupChange {
                landscape: Some(landscape),
                ..PageSetupChange::default()
            },
        )
    }

    /// Sprint 3 (UI Edition) — insert a brand-new inline image at
    /// `pos`. Picks a fresh `rel_id` (collision-free against
    /// `media`), inserts a U+FFFC sentinel in the paragraph text at
    /// the byte offset, shifts existing styled spans + inline
    /// objects + hyperlinks + revisions + fields rightward by the
    /// sentinel's UTF-8 length, and appends a new
    /// [`InlineKind::Image`] entry pointing at the registered blob.
    ///
    /// Width/height are passed in EMU (English Metric Units —
    /// 914_400 per inch) so the model unit matches what `.docx`
    /// readers and the renderer already expect. They are those of the
    /// picture's frame: a photo that its file says was held upright is
    /// turned in it ([`upright_framing`], issue #1097).
    pub fn insert_inline_image_at(
        &self,
        pos: LogicalPos,
        blob: ImageBlob,
        width_emu: i64,
        height_emu: i64,
    ) -> Self {
        let mut media = self.media.clone();
        /* A rel_id not already in the media map (issue #579: the ONE
        minting rule, shared with the rich paste). */
        let rel_id = media::mint_media_key(media.len(), |k| media.contains_key(k));
        let framing = upright_framing(&blob.data);
        media.insert(rel_id.clone(), blob);

        let mut blocks = self.blocks.clone();
        let target = if self.paragraph_at_path(&pos.path).is_some() {
            pos.path.clone()
        } else {
            self.path_to_last_top_paragraph()
                .unwrap_or(BlockPath::top(0))
        };
        let off = pos.offset;
        let rel_id_for_inline = rel_id.clone();
        let mut edit = None;
        let _ = mutate_paragraph_in_top(&mut blocks, &target, |para| {
            edit = Some(splice_inline_object(
                para,
                off,
                InlineKind::Image {
                    rel_id: rel_id_for_inline.clone(),
                    width_emu,
                    height_emu,
                    media_key: None,
                    framing,
                },
            ));
        });

        let mut out = Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media,
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        if let Some(e) = edit {
            out.remap_text_edit_record(&target, e);
        }
        out
    }

    /// Issue #44 — overwrite the display extent of the inline image
    /// anchored at `(path, at)`. `at` is the `U+FFFC` sentinel byte
    /// offset the image was inserted at (its `InlineObject.at`), which is
    /// the true anchor even when the same blob is inserted more than once.
    /// Dimensions are EMU (the model's native `<wp:extent>` unit), so the
    /// `.docx` writer threads them straight through with no px round-trip.
    /// A no-op (returns a structural clone) when the offset holds no image.
    pub fn resize_inline_image_at(
        &self,
        path: &BlockPath,
        at: u32,
        width_emu: i64,
        height_emu: i64,
    ) -> Self {
        self.try_resize_inline_image_at(path, at, width_emu, height_emu)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::resize_inline_image_at`], `None` when the
    /// picture already has that extent (or the offset holds none).
    pub fn try_resize_inline_image_at(
        &self,
        path: &BlockPath,
        at: u32,
        width_emu: i64,
        height_emu: i64,
    ) -> Option<Self> {
        self.try_edit_picture_at(path, at, |io| {
            picture_edit::resize(io, width_emu, height_emu)
        })
    }

    /// Issue #812 — run `f` on the picture anchored at `(path, at)`; `f`
    /// answers whether it changed it. `None` when it did not (or there is
    /// no picture): the paragraph keeps its source bytes and the caller
    /// pushes no undo step.
    pub fn try_edit_picture_at(
        &self,
        path: &BlockPath,
        at: u32,
        f: impl Fn(&mut InlineObject) -> bool,
    ) -> Option<Self> {
        let mut blocks = self.blocks.clone();
        mutate_changed_paragraphs_in_top(&mut blocks, std::slice::from_ref(path), |_, para| {
            let mut changed = false;
            for io in &mut para.inline_objects {
                if io.at == at && io.kind.has_frame() {
                    changed |= f(io);
                }
            }
            changed
        })
        .then(|| self.with_blocks(blocks))
    }

    /// Issue #69 — reposition the FLOATING image anchored at `(path, at)`
    /// to fixed offsets inside its reference frames: both axes become
    /// `FloatOffset::Emu` (an `<wp:align>` / percentage placement is
    /// replaced, exactly as Word converts an aligned object to an absolute
    /// offset the moment it is dragged) and `simplePos` is switched off so
    /// the axes are what the layout reads. The reference frames
    /// (`relative_from`) are preserved — EXCEPT for a `simplePos` object,
    /// whose only frame was the page corner: the layout reports its frame
    /// origin as the page's top-left, the shell hands back page-relative
    /// offsets, so both axes are re-based onto `Page` to keep the object
    /// where it was dropped. A no-op (structural clone) when the offset
    /// holds no floating image.
    pub fn move_floating_image_at(
        &self,
        path: &BlockPath,
        at: u32,
        offset_h_emu: i64,
        offset_v_emu: i64,
    ) -> Self {
        self.try_move_floating_image_at(path, at, offset_h_emu, offset_v_emu)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #812 — [`Self::move_floating_image_at`], `None` when the
    /// picture already sits at exactly these offsets (dropped where it was
    /// picked up).
    pub fn try_move_floating_image_at(
        &self,
        path: &BlockPath,
        at: u32,
        offset_h_emu: i64,
        offset_v_emu: i64,
    ) -> Option<Self> {
        self.try_edit_picture_at(path, at, |io| {
            edit_anchor(io, |anchor| {
                picture_edit::place_anchor(anchor, Some(offset_h_emu), Some(offset_v_emu));
            })
        })
    }

    /// Issue #82 — set the wrap mode of the FLOATING image anchored at
    /// `(path, at)`: `wrap` is the declared mode, `behind_doc` picks
    /// "behind text" vs "in front of text" (only meaningful with
    /// `WrapKind::None`; any other mode paints in front, as Word does).
    /// The verbatim wrap element is dropped when the mode changes — the
    /// writer then synthesizes it from the typed fields (a tight / through
    /// switch gets Word's default full-rectangle polygon unless the
    /// object already carried one). Side rule and distances are kept. A
    /// no-op (structural clone) when the offset holds no floating image.
    pub fn set_floating_image_wrap_at(
        &self,
        path: &BlockPath,
        at: u32,
        wrap: WrapKind,
        behind_doc: bool,
    ) -> Self {
        let floats = self.paragraph_at_path(path).is_some_and(|p| {
            let mut objects = p.inline_objects.iter();
            objects.any(|io| io.at == at && io.is_floating())
        });
        let wrap = PictureWrap::Floating { wrap, behind_doc };
        floats
            .then(|| self.try_set_picture_wrap_at(path, at, wrap, (0, 0)))
            .flatten()
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #83 — the text box anchored at byte `at` of the paragraph
    /// at `host` (body-rooted, cells included).
    pub fn text_box_at(&self, host: &BlockPath, at: u32) -> Option<&TextBoxStory> {
        self.paragraph_at_path(host)?
            .inline_objects
            .iter()
            .find_map(|io| match &io.kind {
                InlineKind::TextBox { story, .. } if io.at == at => Some(story.as_ref()),
                _ => None,
            })
    }

    /// Issue #206 — the story tree a chain of text-box hops addresses:
    /// each `(host, at)` names the box anchored at byte `at` of the
    /// paragraph `host`, rooted in the previous hop's story (the first in
    /// this tree). An empty chain is this tree itself. `None` when a hop
    /// holds no text box. The chain is walked once per hop, so its length
    /// bounds the descent.
    pub fn text_box_story_tree(&self, hops: &[(BlockPath, u32)]) -> Option<Self> {
        match hops.split_first() {
            None => Some(self.clone()),
            Some(((host, at), rest)) => {
                let story = self.text_box_at(host, *at)?;
                DocumentTree::from_blocks(story.body.clone()).text_box_story_tree(rest)
            }
        }
    }

    /// Issue #206 — run the model edit `f` inside the story a chain of
    /// text-box hops addresses ([`Self::text_box_story_tree`]) and write
    /// the edited story back up the chain through
    /// [`Self::with_updated_text_box`] (each box on the chain goes dirty;
    /// a top-level host keeps its passthrough bytes). An empty chain runs
    /// `f` on this tree. `None` when a hop holds no text box.
    pub fn with_text_box_story_edit(
        &self,
        hops: &[(BlockPath, u32)],
        f: impl FnOnce(&DocumentTree) -> DocumentTree,
    ) -> Option<Self> {
        match hops.split_first() {
            None => Some(f(self)),
            Some(((host, at), rest)) => {
                let story = DocumentTree::from_blocks(self.text_box_at(host, *at)?.body.clone());
                let edited = story.with_text_box_story_edit(rest, f)?;
                Some(self.with_updated_text_box(host, *at, edited.blocks.iter().cloned().collect()))
            }
        }
    }

    /// Issue #83 — replace the story of the text box at `(host, at)` and
    /// mark it dirty for the writer. The HOST paragraph keeps its
    /// passthrough bytes, and the table it stands in too (issue #162): the
    /// writer splices the regenerated container in through
    /// [`TextBoxStory::host_range`], so a story edit never regenerates
    /// what is around the box. Section markers are stripped —
    /// a story is not the body. A no-op clone when nothing is there.
    pub fn with_updated_text_box(&self, host: &BlockPath, at: u32, body: Vec<Block>) -> Self {
        let body = strip_section_markers(body);
        let mut blocks = self.blocks.clone();
        let update = |para: &mut Paragraph| {
            for io in &mut para.inline_objects {
                if io.at == at
                    && let InlineKind::TextBox { story, .. } = &mut io.kind
                {
                    story.body = body.clone();
                    story.dirty = true;
                }
            }
        };
        let _ = mutate_paragraph_keep_source(&mut blocks, host, update);
        Self {
            blocks,
            ..self.clone()
        }
    }

    /// Issue #83 — insert an engine-authored floating text box at `pos`:
    /// a U+FFFC anchor carrying an [`InlineKind::TextBox`] with one empty
    /// paragraph, `width_emu` × `height_emu`, a black 0.75 pt outline,
    /// white fill, square wrap, positioned column-relative at the anchor
    /// paragraph's top (Word's "Draw Text Box" defaults). Returns the new
    /// tree plus the `(host, at)` address of the box.
    pub fn insert_text_box_at(
        &self,
        pos: LogicalPos,
        width_emu: i64,
        height_emu: i64,
    ) -> (Self, BlockPath, u32) {
        let target = if self.paragraph_at_path(&pos.path).is_some() {
            pos.path.clone()
        } else {
            self.path_to_last_top_paragraph()
                .unwrap_or(BlockPath::top(0))
        };
        let mut blocks = self.blocks.clone();
        let mut placed_at = 0u32;
        let mut edit = None;
        /* Issue #560 — the box's first paragraph takes the cascade. */
        let seed = self.new_paragraph();
        let _ = mutate_paragraph_in_top(&mut blocks, &target, |para| {
            let mut off = (pos.offset as usize).min(para.text.len());
            while !para.text.is_char_boundary(off) {
                off -= 1;
            }
            placed_at = off as u32;
            edit = Some(splice_inline_object(
                para,
                off as u32,
                InlineKind::TextBox {
                    width_emu: width_emu.max(1),
                    height_emu: height_emu.max(1),
                    story: Box::new(TextBoxStory {
                        body: vec![Block::Paragraph(seed)],
                        fill: Some([255, 255, 255, 255]),
                        outline: Some(ShapeOutline {
                            color: [0, 0, 0, 255],
                            width_emu: 9_525,
                        }),
                        dirty: true,
                        ..TextBoxStory::default()
                    }),
                },
            ));
            if let Some(io) = para
                .inline_objects
                .iter_mut()
                .find(|io| io.at == placed_at && matches!(io.kind, InlineKind::TextBox { .. }))
            {
                io.anchor = Some(Box::new(FloatAnchor {
                    wrap: WrapKind::Square,
                    dist_left_emu: 114_300,
                    dist_right_emu: 114_300,
                    ..FloatAnchor::default()
                }));
            }
        });
        let mut out = Self {
            blocks,
            ..self.clone()
        };
        if let Some(e) = edit {
            out.remap_text_edit_record(&target, e);
        }
        (out, target, placed_at)
    }

    /// Issue #83 — every text box in the body (cells included), as
    /// `(host path, anchor byte)` in document order.
    pub fn text_box_addresses(&self) -> Vec<(BlockPath, u32)> {
        fn walk(blocks: &[Block], prefix: &BlockPath, out: &mut Vec<(BlockPath, u32)>) {
            for (i, b) in blocks.iter().enumerate() {
                let path = prefix.clone().push(PathStep::Block(i as u32));
                match b {
                    Block::Paragraph(p) => {
                        for io in &p.inline_objects {
                            if matches!(io.kind, InlineKind::TextBox { .. }) {
                                out.push((path.clone(), io.at));
                            }
                        }
                    }
                    Block::Table(t) => {
                        for (r, row) in t.rows.iter().enumerate() {
                            for (c, cell) in row.cells.iter().enumerate() {
                                let cp = path.clone().push(PathStep::Cell {
                                    row: r as u32,
                                    col: c as u32,
                                });
                                walk(&cell.blocks, &cp, out);
                            }
                        }
                    }
                }
            }
        }
        let top: Vec<Block> = self.blocks.iter().cloned().collect();
        let mut out = Vec::new();
        walk(&top, &BlockPath::root(), &mut out);
        out
    }

    /// Issue #69 — count the floating (`<wp:anchor>`) images in the body.
    pub fn count_floating_images(&self) -> u32 {
        let mut n = 0u32;
        walk_paragraphs(&self.blocks, &mut |p| {
            for io in &p.inline_objects {
                if io.is_floating() && matches!(io.kind, InlineKind::Image { .. }) {
                    n = n.saturating_add(1);
                }
            }
        });
        n
    }

    /// Sprint 2 (UI Edition) — set `<w:pPr><w:pBdr>` on every
    /// paragraph the range spans: `borders` is what each paragraph shows
    /// afterwards on its four outer sides (`None` = no border). Issue
    /// #432 — stored as the paragraph's DIRECT borders
    /// ([`StyleCascade::set_direct_borders`]), like
    /// [`Self::set_alignment`] stores its value, so an `ApplyStyle` /
    /// `ModifyStyle` re-cascade keeps them and a save writes them.
    pub fn set_paragraph_borders(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        borders: Option<CellBorders>,
    ) -> Self {
        self.try_set_paragraph_borders(start, end, borders)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::set_paragraph_borders`], `None` when every
    /// paragraph of the range already shows (and stores) these borders.
    pub fn try_set_paragraph_borders(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        borders: Option<CellBorders>,
    ) -> Option<Self> {
        let borders = borders.unwrap_or_default();
        let none = BorderEdges::default();
        self.try_set_paragraph_border_edges(start, end, &borders, BorderEdges::SIDES, none)
    }

    /// Issue #657 — [`Self::try_set_paragraph_borders`] for some of the
    /// edges, `<w:between>` (`inside_h`) included: `edges` look like
    /// `borders` afterwards, the others stay every paragraph's own. Issue
    /// #1170 — `shadows`: the edges whose `shadow` is said too, and no 3-D
    /// line with it; the others keep both.
    pub fn try_set_paragraph_border_edges(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        borders: &CellBorders,
        edges: BorderEdges,
        shadows: BorderEdges,
    ) -> Option<Self> {
        let cascade = self.style_cascade();
        let theme = self.theme.as_deref();
        self.try_format_range_paragraphs(start, end, |para| {
            cascade.set_direct_borders(para, &self.style_defaults, borders, edges, shadows, theme);
        })
    }

    /// Delete the logical range `[start, end)`. A range spanning paragraphs
    /// of one container merges the partial first and last paragraphs and
    /// drops the blocks between. Issue #561 — a range whose ends sit in
    /// different containers (body ↔ cell, two cells, a cell ↔ a nested
    /// table) deletes across them without ever merging two containers'
    /// paragraphs (`range_delete.rs`); [`Self::delete_range_at`] also says
    /// where the caret goes. Issue #615 — such a range snaps to whole rows
    /// of a table it enters, and those rows go (Backspace's
    /// [`RowDelete::Remove`]; Delete's clear is `delete_range_at`'s).
    pub fn delete_range(&self, start: LogicalPos, end: LogicalPos) -> Self {
        let (start, end) = order_positions(start, end);
        if start.path != end.path && same_parent(&start.path, &end.path) {
            /* Issue #866 — a bookmark the range covers goes with it; an end
            of any other one that lies in it closes up with the range. */
            let snap = |at: &LogicalPos| {
                let p = self.paragraph_at_path(&at.path);
                let offset = p.map_or(at.offset, |p| p.snap_offset(at.offset));
                LogicalPos::new(at.path.clone(), offset)
            };
            let at = snap(&start);
            if let Some((doc, ends)) = self.lift_bookmarks(&at, &snap(&end), true) {
                return doc
                    .delete_range_content(start, end)
                    .set_down_bookmarks(&at, ends);
            }
        }
        self.delete_range_content(start, end)
    }

    /// [`Self::delete_range`] of an ordered range, bookmarks settled.
    fn delete_range_content(&self, start: LogicalPos, end: LogicalPos) -> Self {
        if self.paragraph_count() == 0 {
            return self.clone();
        }
        if start.path == end.path {
            let mut blocks = self.blocks.clone();
            let mut edit = None;
            let _ = mutate_paragraph_in_top(&mut blocks, &start.path, |para| {
                /* Issue #252 — the same snapped gap `delete_text` removes
                (and remaps the source markup over) drives the anchors. */
                let (s, e) = (para.snap_offset(start.offset), para.snap_offset(end.offset));
                if s < e {
                    edit = Some(TextEdit {
                        at: s,
                        removed: e - s,
                        inserted: 0,
                    });
                }
                *para = para.delete_text(start.offset, end.offset);
            });
            let mut out = Self {
                blocks,
                body_section: self.body_section.clone(),
                headers: self.headers.clone(),
                footers: self.footers.clone(),
                media: self.media.clone(),
                footnote_stories: self.footnote_stories.clone(),
                endnote_stories: self.endnote_stories.clone(),
                footnote_props: self.footnote_props.clone(),
                endnote_props: self.endnote_props.clone(),
                notes_dirty: self.notes_dirty.clone(),
                comment_defs: self.comment_defs.clone(),
                comment_ranges: self.comment_ranges.clone(),
                deleted_comments: self.deleted_comments.clone(),
                decided_revision_ids: self.decided_revision_ids.clone(),
                settings: self.settings.clone(),
                styles: self.styles.clone(),
                table_styles: self.table_styles.clone(),
                style_defaults: self.style_defaults.clone(),
                style_run_defaults: self.style_run_defaults.clone(),
                line_number_style: self.line_number_style.clone(),
                default_char_style: self.default_char_style.clone(),
                char_styles: self.char_styles.clone(),
                styles_dirty: self.styles_dirty,
                numbering: self.numbering.clone(),
                hf_dirty: self.hf_dirty.clone(),
                hf_copied_from: self.hf_copied_from.clone(),
                settings_dirty: self.settings_dirty,
                document_root_attrs: self.document_root_attrs.clone(),
                part_root_attrs: self.part_root_attrs.clone(),
                document_envelope: self.document_envelope.clone(),
                source_package: self.source_package.clone(),
                theme: self.theme.clone(),
                charts: self.charts.clone(),
                hidden_shown: self.hidden_shown,
            };
            if let Some(e) = edit {
                out.remap_text_edit_record(&start.path, e);
            }
            return out;
        }
        if !same_parent(&start.path, &end.path) {
            /* Issue #561 — the cross-container rule. */
            return self
                .delete_across_containers(&start, &end, RowDelete::Remove)
                .map_or_else(|| self.clone(), |(doc, _)| doc);
        }
        let Some(sp_idx) = start.path.last_block_index() else {
            return self.clone();
        };
        let Some(ep_idx) = end.path.last_block_index() else {
            return self.clone();
        };
        let Some(container) = parent_container_snapshot(self, &start.path) else {
            return self.clone();
        };
        /* Issue #252 — the snapped merge point, for the anchor remap. */
        let snap_in = |idx: u32, off: u32| {
            container
                .get(idx as usize)
                .and_then(|b| b.as_paragraph())
                .map_or(0, |p| p.snap_offset(off))
        };
        let (s_snap, e_snap) = (snap_in(sp_idx, start.offset), snap_in(ep_idx, end.offset));
        let nothing = Paragraph::default();
        let at = |idx: u32| container.get(idx as usize).and_then(|b| b.as_paragraph());
        let (first, last) = (at(sp_idx), at(ep_idx));
        let (head, tail) = whole_fields::beside_gap(
            (first.unwrap_or(&nothing), start.offset),
            (last.unwrap_or(&nothing), end.offset),
        );
        /* Issue #862 — text does not cross the edge of a content control, and
        a control outlives its first and last paragraph. */
        let len = |k: u32| {
            let p = container.get(k as usize).and_then(Block::as_paragraph);
            p.map_or(0, |p| p.text.len() as u32)
        };
        let cut = envelope::Cut::new((s_snap, len(sp_idx)), (e_snap, len(ep_idx)));
        let siblings = envelope::Blocks::Body(&container);
        let joined = match envelope::seam(siblings, sp_idx as usize, ep_idx as usize, cut) {
            Some(envelope::Seam::Two { a, b }) => {
                return self.delete_beside_edge(&start.path, ep_idx, (s_snap, e_snap), (a, b));
            }
            Some(envelope::Seam::One(joined)) => Some(joined),
            None => None,
        };
        let last_went = joined.as_ref().is_some_and(|j| j.last_went);
        /* Issue #70 (design review B1) — this branch DROPS section
        markers: `sp`'s own marker (its paragraph mark is the one being
        deleted; `tail`-wins concat discards it) and any marker on the
        wholesale-removed middle blocks `sp+1..ep`. `ep`'s marker
        survives on `merged`. A dropped marker may be the ONLY owner of
        header/footer parts that later sections (and the merged section
        itself) resolve through inheritance — losing it would silently
        blank bands document-wide on save. Fold the dropped markers'
        ref slots in document order (later provider wins — exactly what
        the forward fold saw just before the next terminal)… */
        let top_level = start.path.steps.len() == 1;
        let (dropped_h, dropped_f) = if top_level {
            let from = sp_idx + u32::from(last_went);
            let gone = existing_siblings(container.len(), from, u64::from(ep_idx));
            dropped_section_refs(gone.filter_map(|idx| container.get(idx as usize)))
        } else {
            Default::default()
        };
        let first = container
            .get(sp_idx as usize)
            .and_then(Block::as_paragraph)
            .filter(|_| last_went);
        let mut merged = match first {
            Some(first) => {
                let mut first = first.delete_text(s_snap, first.text.len() as u32);
                first.fields = head.fields;
                first.with_line_behind(&tail)
            }
            None => head.concat(&tail),
        };
        if let Some(joined) = &joined {
            merged.body_xml = joined.body_xml.clone();
        }
        merged.back_into_line();
        let mut blocks = self.blocks.clone();
        let parent = start.path.parent();
        /* Drop every block strictly after sp up to and including ep,
        then replace sp with the merged paragraph. */
        let dropped = existing_siblings(
            container.len(),
            sp_idx.saturating_add(1),
            u64::from(ep_idx) + 1,
        );
        for idx in dropped.rev() {
            let child = parent.clone().push(PathStep::Block(idx));
            delete_block_at_path(&mut blocks, &child);
        }
        let sp_path = parent.clone().push(PathStep::Block(sp_idx));
        replace_block_in_top(&mut blocks, &sp_path, Block::Paragraph(merged));
        if let Some(joined) = &joined {
            joined.hand_over(&mut blocks, &parent.steps, sp_idx as usize);
        }
        /* …then backfill them into the covering section's NEW terminal
        (the first marker at/after the merge point — possibly `merged`
        itself — else `body_section`) wherever that terminal's slot is
        None. Downstream resolution is preserved by construction; a
        terminal that OWNS a slot keeps it (Word: the following
        section's own header wins when you delete a break). */
        let mut body_section = self.body_section.clone();
        if top_level && !(dropped_h.is_empty() && dropped_f.is_empty()) {
            let next_terminal =
                blocks
                    .iter()
                    .enumerate()
                    .skip(sp_idx as usize)
                    .find_map(|(i, b)| match b {
                        Block::Paragraph(p) if p.section_end.is_some() => Some(i as u32),
                        _ => None,
                    });
            if let Some(mi) = next_terminal {
                let _ = mutate_paragraph_in_top(&mut blocks, &BlockPath::top(mi), |para| {
                    if let Some(props) = &mut para.section_end {
                        props.header_refs.inherit_missing_from(&dropped_h);
                        props.footer_refs.inherit_missing_from(&dropped_f);
                    }
                });
            } else {
                body_section.header_refs.inherit_missing_from(&dropped_h);
                body_section.footer_refs.inherit_missing_from(&dropped_f);
            }
        }
        let mut merged_doc = Self {
            blocks,
            body_section,
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        /* Issue #252 — the merge removed blocks `sp+1..=ep` and spliced
        `ep`'s tail onto `sp`: anchors follow their text. */
        merged_doc.remap_paragraph_merge(&sp_path, s_snap, ep_idx, e_snap);
        merged_doc.with_list_markers_refreshed()
    }

    /// Epic #555 row 28 — the first paragraph of the table right after the
    /// paragraph at `para` (its next sibling block; the first cell's first
    /// paragraph in document order), or `None` when that block is not a
    /// table or the table holds no paragraph. Delete at the end of a
    /// non-empty paragraph before a table moves the caret there (Word for
    /// the web, 2026-12-23).
    pub fn next_table_first_paragraph(&self, para: &BlockPath) -> Option<BlockPath> {
        self.paragraph_at_path(para)?;
        let (PathStep::Block(idx), container) = para.steps.split_last()? else {
            return None;
        };
        let table_path = BlockPath {
            steps: container.to_vec(),
        }
        .push(PathStep::Block(idx.checked_add(1)?));
        let Block::Table(table) = self.block_at(&table_path)? else {
            return None;
        };
        first_cell_paragraph_path(table, &table_path)
    }

    /// Epic #555 row 28 (clean-room cursor memo §7) — Delete at the END of
    /// the paragraph at `para` whose next sibling block is a table: the
    /// paragraph leaves its container and joins the table's FIRST paragraph
    /// (the first cell's first paragraph in document order) as its head,
    /// through the one paragraph-merge rule, [`Paragraph::concat`] (the
    /// head's paragraph formatting wins unless it is empty). The table
    /// moves up into the paragraph's slot.
    ///
    /// Returns the new tree and the caret at the join, or `None` when the
    /// block after `para` is not a table, the table holds no paragraph, or
    /// the paragraph's mark ends a section (joining would drop the section
    /// break) — the caller then deletes nothing.
    ///
    /// Word for the web (2026-12-23) joins nothing: Delete at the end of a
    /// non-empty paragraph before a table only moves the caret into the
    /// first cell ([`Self::next_table_first_paragraph`]). The engine joins
    /// only an EMPTY paragraph, which removes it (its empty head takes the
    /// cell paragraph's formatting) — the one keyboard way to remove a
    /// blank line above a table that starts its story. Where the caret goes
    /// then is [`Self::remove_empty_paragraph_above_table`]'s rule (#756).
    pub fn join_paragraph_into_next_table(&self, para: &BlockPath) -> Option<(Self, LogicalPos)> {
        let head = self.paragraph_at_path(para)?;
        if head.section_end.is_some() {
            return None;
        }
        let (PathStep::Block(idx), container) = para.steps.split_last()? else {
            return None;
        };
        let target = self.next_table_first_paragraph(para)?;
        let tail = self.paragraph_at_path(&target)?;
        let shift = head.text.len() as u32;
        /* The envelopes around it are its container's, not the cell's. */
        let head = Paragraph {
            body_xml: None,
            ..head.clone()
        };
        let merged = head.concat(tail);
        let mut blocks = self.blocks.clone();
        replace_block_in_top(&mut blocks, &target, Block::Paragraph(merged))?;
        envelope::remove_block(&mut blocks, para)?;
        /* The table now sits at the paragraph's index. */
        let mut joined = target;
        joined.steps[container.len()] = PathStep::Block(*idx);
        let mut out = self.with_blocks(blocks);
        out.remap_paragraph_into_table(para, &joined, shift);
        Some((
            out.with_list_markers_refreshed(),
            LogicalPos::new(joined, shift),
        ))
    }

    /// Split the paragraph at `at`, the break falling between the two halves.
    pub fn split_paragraph(&self, at: LogicalPos) -> Self {
        let count = self.paragraph_count();
        let mut blocks = self.blocks.clone();
        /* Design review B6 — see `insert_text`: a table-only tree has
        cell paragraphs the deep path reaches. */
        if count == 0 && self.path_to_first_paragraph_deep().is_none() {
            blocks.push_back(Block::Paragraph(self.new_paragraph()));
            blocks.push_back(Block::Paragraph(self.new_paragraph()));
            return Self {
                blocks,
                body_section: self.body_section.clone(),
                headers: self.headers.clone(),
                footers: self.footers.clone(),
                media: self.media.clone(),
                footnote_stories: self.footnote_stories.clone(),
                endnote_stories: self.endnote_stories.clone(),
                footnote_props: self.footnote_props.clone(),
                endnote_props: self.endnote_props.clone(),
                notes_dirty: self.notes_dirty.clone(),
                comment_defs: self.comment_defs.clone(),
                comment_ranges: self.comment_ranges.clone(),
                deleted_comments: self.deleted_comments.clone(),
                decided_revision_ids: self.decided_revision_ids.clone(),
                settings: self.settings.clone(),
                styles: self.styles.clone(),
                table_styles: self.table_styles.clone(),
                style_defaults: self.style_defaults.clone(),
                style_run_defaults: self.style_run_defaults.clone(),
                line_number_style: self.line_number_style.clone(),
                default_char_style: self.default_char_style.clone(),
                char_styles: self.char_styles.clone(),
                styles_dirty: self.styles_dirty,
                numbering: self.numbering.clone(),
                hf_dirty: self.hf_dirty.clone(),
                hf_copied_from: self.hf_copied_from.clone(),
                settings_dirty: self.settings_dirty,
                document_root_attrs: self.document_root_attrs.clone(),
                part_root_attrs: self.part_root_attrs.clone(),
                document_envelope: self.document_envelope.clone(),
                source_package: self.source_package.clone(),
                theme: self.theme.clone(),
                charts: self.charts.clone(),
                hidden_shown: self.hidden_shown,
            };
        }
        let Some(p) = self.paragraph_at_path(&at.path) else {
            return self.clone();
        };
        /* Issue #301 — the text's tracked changes travel with it (cut
        once, by `split_at`, issue #292): Enter inside a reviewer's
        pending insertion used to turn the typed text into plain,
        unreviewable text. */
        let layer = self.table_layer_at(&at.path);
        let hidden = self.hidden_on_screen();
        let hidden = hidden.in_table_cell(layer.as_ref());
        let ((mut left, right), offset) = self.enter_halves(p, at.offset, &hidden);
        /* Issue #372 — the new mark looks like the one it was made from:
        what is pending about that look is pending on both. */
        if offset > 0 || p.text.is_empty() {
            left.mark_revisions.extend(p.pending_mark_look());
        }
        let at = LogicalPos { offset, ..at };
        replace_block_in_top(&mut blocks, &at.path, Block::Paragraph(left));
        insert_block_after_path_in_top(&mut blocks, &at.path, Block::Paragraph(right));
        let mut split = Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        /* Issue #152 — the right half is a new block: comment anchors
        behind the split point (and in every later block) follow it. */
        split.remap_paragraph_split(&at.path, p.snap_offset(at.offset));
        split.with_list_markers_refreshed()
    }

    /// Insert `text` at `at`, a paragraph for each of its lines, each looking
    /// like the text typed there ([`Self::paste_lines`]). A `text` with no
    /// line end behaves exactly like [`DocumentTree::insert_text`]. Returns
    /// the new tree and the caret at the end of the last line.
    pub fn insert_multiline(&self, at: LogicalPos, text: &str) -> (Self, LogicalPos) {
        self.paste_lines(at, text, None, None)
    }

    /// Insert pre-styled `paras` at `at`; returns the new tree and the caret
    /// at the end of the inserted content. The caller deletes any active
    /// selection first. Drives HTML paste (Backlog #12).
    ///
    /// Section breaks stay behind ([`Self::paste_fragment`] brings them).
    pub fn insert_rich(&self, at: LogicalPos, paras: &[Paragraph]) -> (Self, LogicalPos) {
        let blocks: Vec<Block> = paras.iter().cloned().map(Block::Paragraph).collect();
        self.insert_rich_blocks(at, &blocks)
    }

    /// Issue #252 — the paragraph a rich paste at `at` lands in and the
    /// snapped paste offset; `None` when no paragraph is addressable.
    fn rich_paste_target(&self, at: &LogicalPos) -> Option<(BlockPath, u32)> {
        let target = if self.paragraph_at_path(&at.path).is_some() {
            at.path.clone()
        } else {
            self.path_to_last_top_paragraph()?
        };
        let p = self.paragraph_at_path(&target)?;
        Some((target.clone(), p.snap_offset(at.offset)))
    }

    /// Like [`Self::insert_rich`] but accepts pre-styled blocks — the
    /// rich clipboard's table-and-paragraph payload. Splits the target
    /// paragraph at `at`, splices the head + first input block, then
    /// inserts the middle blocks (tables and paragraphs alike), then
    /// the last input block + the target's tail. Returns the new tree
    /// and the caret at the end of the inserted content.
    ///
    /// Issue #617 — content that opens with a table, pasted at the start
    /// of a paragraph, goes ABOVE that paragraph ([`Self::
    /// paste_goes_above`]): no empty head is left in front of the table.
    ///
    /// Section breaks stay behind; [`Self::paste_fragment`] brings them.
    pub fn insert_rich_blocks(&self, at: LogicalPos, blocks_in: &[Block]) -> (Self, LogicalPos) {
        self.paste_blocks(at, blocks_in, None)
    }

    /// [`Self::insert_rich_blocks`], with `review` as `review`'s insertion
    /// ([`Self::tracked_insert_rich_blocks`]).
    pub(crate) fn paste_blocks(
        &self,
        at: LogicalPos,
        blocks_in: &[Block],
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        self.paste_parted(at, blocks_in, review, false)
    }

    /// [`Self::paste_blocks`]; `with_breaks`: the sections that end in
    /// `blocks_in` end where they go, as `blocks_in` has them.
    pub(crate) fn paste_parted(
        &self,
        at: LogicalPos,
        blocks_in: &[Block],
        review: Option<ReviewStamp<'_>>,
        with_breaks: bool,
    ) -> (Self, LogicalPos) {
        if blocks_in.is_empty() {
            return (self.clone(), at);
        }
        let Some((target, offset)) = self.rich_paste_target(&at) else {
            /* No paragraph to go into: the paste gets one. */
            let mut base = self.clone();
            let at = LogicalPos::new(BlockPath::top(base.blocks.len() as u32), 0);
            base.blocks
                .push_back(Block::Paragraph(self.new_paragraph()));
            return base.paste_parted(at, blocks_in, review, with_breaks);
        };
        /* Issue #378 — the paste door of the nesting bound: a fragment
        whose tables would nest past `MAX_TABLE_NESTING` cells at `at` is
        flattened to the room left there (the caret's cells count). */
        let roomy = control_copy::around_some(blocks_in)
            .then(|| self.with_room_for_controls((&target, offset), blocks_in));
        let blocks_in = roomy.as_deref().unwrap_or(blocks_in);
        let fitted = crate::nesting::fit_fragment_at(blocks_in, &target);
        let new_text = |b: &Block| match b {
            Block::Paragraph(p) => {
                let ended = p.section_end.clone().filter(|_| with_breaks);
                let mut p = p.clone().pasted();
                p.section_end = ended;
                Block::Paragraph(p)
            }
            table => table.clone(),
        };
        let pasted = fitted.iter().map(new_text).collect();
        self.put_in(&target, offset, pasted, review)
    }

    /// `pasted`, blocks that are this document's, put in at byte `offset` of
    /// the paragraph at `target`: the step all pastes share. Answers the new
    /// tree and the caret behind them.
    pub(crate) fn put_in(
        &self,
        target: &BlockPath,
        offset: u32,
        mut pasted: Vec<Block>,
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        let Some(into) = self.paragraph_at_path(target) else {
            return (self.clone(), LogicalPos::new(target.clone(), offset));
        };
        if let Some(r) = review {
            for block in &mut pasted {
                *block = tracked::stamp_inserted(block, r.author, r.date);
            }
        }
        let above = self.paste_goes_above(target, offset, &pasted);
        /* Issue #1110 — struck text is no text: what the paste makes of the
        one paragraph the lines around it will be. */
        let like = review.and_then(|stamp| {
            let at = LogicalPos::new(target.clone(), offset);
            let (one, at) = self.paragraph_when_accepted(&at)?;
            let parts = self.pasted_into(&one, at, &pasted, above, None).blocks;
            Some((parts, stamp))
        });
        let Pasted { blocks, caret, cut } = self.pasted_into(into, offset, &pasted, above, review);
        let like = like.filter(|(parts, _)| parts.len() == blocks.len());
        let (container, idx) = split_block_path(target);
        let last = idx + blocks.len() as u32 - 1;
        let caret = LogicalPos::new(block_path_in(&container, last), caret);
        let mut out = self.clone();
        if splice_block_in_top(&mut out.blocks, target, blocks).is_none() {
            return (self.clone(), LogicalPos::new(target.clone(), offset));
        }
        if let Some((parts, stamp)) = &like {
            let parts = parts.iter().map(Block::as_paragraph);
            out = out.with_parts_set_like(target, parts, *stamp);
        }
        let mut out = out.with_list_markers_refreshed();
        /* Issue #252 — comment anchors follow the text around the paste:
        the target splits at the paste point, the blocks between its halves
        are inserted, and a first / last pasted paragraph is spliced onto
        the head / tail. */
        let len = |b: Option<&Block>| {
            let p = b.and_then(Block::as_paragraph);
            p.map_or(0, |p| p.text.len() as u32)
        };
        if let [Block::Paragraph(only)] = &pasted[..] {
            out.remap_text_edit(target, offset, 0, only.text.len() as u32);
            return (out, caret);
        }
        /* Issue #617 — with no head left, the whole target slides down. */
        if above {
            out.remap_block_splice(&container, idx, 0, last - idx);
        } else {
            out.remap_paragraph_split(target, cut);
            out.remap_block_splice(&container, idx + 1, 0, last - idx - 1);
        }
        if pasted.len() >= 2 {
            out.remap_text_edit(&caret.path, 0, 0, len(pasted.last()));
        }
        if !above {
            out.remap_text_edit(target, offset, 0, len(pasted.first()));
        }
        (out, caret)
    }

    /// Issue #617 — does a rich paste of `blocks_in` at byte `at` of the
    /// paragraph at `target` go above that paragraph, leaving no head? It
    /// does when the content opens with a table and nothing precedes the
    /// caret in the paragraph (Word: a table pasted at the start of a
    /// paragraph takes its place and pushes it down — so a table cut and
    /// pasted back is where it was). Not right behind another table: the
    /// empty head keeps the two apart.
    pub(crate) fn paste_goes_above(
        &self,
        target: &BlockPath,
        at: u32,
        blocks_in: &[Block],
    ) -> bool {
        let (container, idx) = split_block_path(target);
        at == 0
            && matches!(blocks_in.first(), Some(Block::Table(_)))
            && idx.checked_sub(1).is_none_or(|before| {
                !matches!(
                    self.block_at(&block_path_in(&container, before)),
                    Some(Block::Table(_))
                )
            })
    }

    /// Extract the text of the logical range `[start, end)` — every
    /// paragraph [`Self::range_targets`] reaches, tables and nested tables
    /// included, serialised by [`Self::targets_plain_text`] (paragraphs
    /// joined by `\n`, a row's cells by `\t`, issue #561). Every inline
    /// object's U+FFFC sentinel is part of the text — the clipboard's
    /// `text/plain` ([`Self::targets_plain_text`]) leaves pictures out.
    pub fn text_range(&self, start: LogicalPos, end: LogicalPos) -> String {
        if self.paragraph_at_path(&start.path).is_none()
            || self.paragraph_at_path(&end.path).is_none()
        {
            return String::new();
        }
        self.targets_text(&self.range_targets(&start, &end), None)
    }

    /* ============================================================
    Phase 5 PR 3 — table mutation commands.
    Every command flips `Table.dirty = true` + drops
    `source_xml`, so the writer regenerates the table from rows
    instead of emitting the captured passthrough bytes.
    ============================================================ */

    /// Insert an empty `rows × cols` table at the *block position* given
    /// by `at`, at any depth (issue #563): `at`'s last `Block` step indexes
    /// into the body (a one-step path) or into the table cell its earlier
    /// steps address — a cell of a nested table included — and the block
    /// at that index slides down by one. An empty path appends to the body;
    /// the index is clamped to the container's length. A path whose
    /// container is no cell is refused ([`Self::resolve_block_insert`]).
    pub fn try_insert_table(
        &self,
        at: BlockPath,
        rows: u32,
        cols: u32,
    ) -> Result<Self, TableError> {
        check_table_dims(rows, cols)?;
        self.resolve_block_insert(&at)?;
        Ok(self.insert_table(at, rows, cols))
    }

    /// Issue #563 — where a block inserted at `at` lands: `(container,
    /// index)`, `container` being the steps that lead INTO the block list
    /// `at`'s last `Block` step indexes (empty = the body / story root,
    /// `[..., Cell { r, c }]` = a table cell at any depth) and `index` that
    /// step clamped to the list's length. An empty `at` appends to the root.
    /// The ONE resolution `InsertTable` (untracked and tracked) and its
    /// caret go through, so a cell caret's insert nests in that cell —
    /// never a top-level-only index.
    pub fn resolve_block_insert(
        &self,
        at: &BlockPath,
    ) -> Result<(Vec<PathStep>, usize), TableError> {
        let refuse = || TableError::NoInsertPosition { path: at.clone() };
        match at.steps.split_last() {
            None => Ok((Vec::new(), self.blocks.len())),
            Some((PathStep::Block(i), container)) => {
                let len = if container.is_empty() {
                    self.blocks.len()
                } else {
                    let cell = BlockPath {
                        steps: container.to_vec(),
                    };
                    self.cell_at_path(&cell).ok_or_else(refuse)?.blocks.len()
                };
                Ok((container.to_vec(), (*i as usize).min(len)))
            }
            Some((PathStep::Cell { .. }, _)) => Err(refuse()),
        }
    }

    /// Infallible sibling of [`Self::try_insert_table`] for internal
    /// callers (fixtures, writer tests). Issue #114 — the dimensions are
    /// clamped into the caps, so this can never allocate from an
    /// unbounded wire value either; the command boundary uses the
    /// checked variant so the shell sees a typed error instead of a
    /// silently smaller table. A position that does not resolve is a
    /// no-op.
    pub fn insert_table(&self, at: BlockPath, rows: u32, cols: u32) -> Self {
        self.insert_table_seeded(at, rows, cols, &TableSeed::default())
    }

    /// [`Self::insert_table`] whose new paragraphs (every cell's and the
    /// escape paragraph) take `seed` — issues #771 / #779: the insertion
    /// point's character formatting on their marks, and a right-to-left
    /// table (`<w:bidiVisual/>`, `<w:bidi/>` paragraphs) from a
    /// right-to-left paragraph ([`Self::insert_table_at_caret`]).
    pub fn insert_table_seeded(
        &self,
        at: BlockPath,
        rows: u32,
        cols: u32,
        seed: &TableSeed,
    ) -> Self {
        let Ok((container, idx)) = self.resolve_block_insert(&at) else {
            return self.clone();
        };
        let cols = cols.clamp(1, MAX_TABLE_COLS);
        let rows = rows
            .clamp(1, MAX_TABLE_ROWS)
            .min((MAX_TABLE_CELLS / cols as u64) as u32)
            .max(1);
        let (styled, mut table, escape) = self.fresh_table(&at, cols, seed);
        table.rows = vec![table.rows.remove(0); rows as usize].into();
        /* OOXML mandates a `<w:p>` after every `<w:tbl>` boundary
        (the body's last child must be a paragraph, and so must a cell's).
        Beyond spec compliance, the trailing paragraph is the caret's
        escape hatch — without one, pressing Down at the bottom row has
        nowhere to go and traps the caret inside the table. Splice
        one in unless the next block is already a Paragraph. The same
        rule in a cell as in the body (issue #563). */
        let splice = |blocks: &mut dyn BlockList, table: Table| -> (usize, bool) {
            let insert_at = idx.min(blocks.block_count());
            blocks.insert_block(insert_at, Block::Table(table));
            let needs_trailing = blocks
                .block(insert_at + 1)
                .is_none_or(|b| !matches!(b, Block::Paragraph(_)));
            if needs_trailing {
                blocks.insert_block(insert_at + 1, Block::Paragraph(escape.clone()));
            }
            (insert_at, needs_trailing)
        };
        let mut blocks = styled.blocks.clone();
        let spliced = if container.is_empty() {
            Some(splice(&mut blocks, table))
        } else {
            mutate_cell_blocks_in_top(&mut blocks, &container, |cell| splice(cell, table))
        };
        let Some((insert_at, needs_trailing)) = spliced else {
            return self.clone();
        };
        let mut out = styled.with_blocks(blocks);
        /* Issue #152 — the table (+ its escape paragraph) slid every
        later block of its container down: keep comment anchors on their
        paragraphs. */
        out.remap_block_splice(
            &container,
            insert_at as u32,
            0,
            1 + u32::from(needs_trailing),
        );
        out.with_minted_list_markers(Some(&escape))
    }

    /// The table Insert Table makes at `at`, with ONE row of `cols` empty
    /// cells ([`Self::insert_table_seeded`], and issue #920: text that
    /// becomes a table); the paragraph that goes behind it where none
    /// follows; and `self` with the style the table names.
    pub(crate) fn fresh_table(
        &self,
        at: &BlockPath,
        cols: u32,
        seed: &TableSeed,
    ) -> (Self, Table, Paragraph) {
        let cols = cols as usize;
        /* Issue #864 — a Word table: the Table Grid style draws its lines
        (so another style can replace them), the cells carry no borders of
        their own, and each states its column's width (#625). */
        let styled = self
            .with_table_style(builtin_table_styles::TABLE_GRID)
            .unwrap_or_else(|| self.clone());
        let table_grid = styled
            .table_style_for(builtin_table_styles::TABLE_GRID)
            .map(str::to_owned);
        /* Issue #560 — the cells and the escape paragraph take the
        document's cascade (a nested table's too: a cell paragraph naming
        no style reads back through `Normal` like a body one), then the
        insertion point's mark and direction (#771 / #779). */
        let mut fresh_cell = self.new_table_cell();
        fresh_cell.props.borders = None;
        if let Some(Block::Paragraph(p)) = fresh_cell.blocks.first_mut() {
            seed.format(p);
        }
        let mut escape = self.new_paragraph();
        seed.format(&mut escape);
        let fresh_row = TableRow {
            props: RowProperties::default(),
            cells: vec![fresh_cell; cols],
            source_markup: None,
        };
        let mut props = TableProperties {
            table_style_id: table_grid,
            width: Some(CellWidth::Auto),
            /* Issue #779 — a table inserted from a right-to-left
            paragraph is right-to-left: first cell on the right. */
            bidi_visual: seed.rtl,
            ..TableProperties::default()
        };
        props.set_look(TableLook::INSERTED);
        table_style_props::state_cell_margins(&mut props, &styled.table_styles);
        let mut table = Table {
            grid: Vec::new(),
            props,
            rows: vec![fresh_row].into(),
            /* Engine-synthesised — no source bytes, fully regenerated on
            save. */
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        };
        /* Issue #754 — the grid divides the text area the table lands in
        evenly, so the table spans it exactly as Word's does: the column
        of the section covering the position (page width less margins,
        split by the section's columns) or, issue #563, the content width
        of the cell a nested table goes in (an A4-wide grid would make
        Word widen the outer cell to hold it). ONE resolution with a
        picture's room ([`Self::text_area_at`], #720). Issue #679 — a
        grid column is never wider than 22 in (`point_bounds`). */
        let band = self
            .text_area_at(at)
            .width_twips()
            .unwrap_or(DEFAULT_A4_CONTENT_TWIPS);
        let width = styled.filling_grid(&table, band, at.steps.len() > 1);
        table.grid = table_props::even_columns(width, cols);
        for (cell, &column) in table.rows[0].cells.iter_mut().zip(&table.grid) {
            cell.props.width = Some(CellWidth::Dxa(column));
        }
        (styled, table, escape)
    }

    /// Issue #563 — the cell `cell` addresses (a path ending in its `Cell`
    /// step, at any depth). `None` when it addresses no cell.
    pub fn cell_at_path(&self, cell: &BlockPath) -> Option<&TableCell> {
        let PathStep::Cell { row, col } = *cell.steps.last()? else {
            return None;
        };
        self.table_at_path(&cell.parent())?
            .rows
            .get(row as usize)?
            .cells
            .get(col as usize)
    }

    /// Issue #563 — the content width, in twips, of the cell the container
    /// steps `container` lead into (its spanned grid columns minus its
    /// resolved left / right margins — the width the layout gives the
    /// cell's blocks). `None` for the root container, a cell that does not
    /// exist, or a table without a usable grid.
    fn cell_content_twips(&self, container: &[PathStep]) -> Option<i32> {
        let (PathStep::Cell { row, col }, table_steps) = container.split_last()? else {
            return None;
        };
        let table_path = BlockPath {
            steps: table_steps.to_vec(),
        };
        let table = self.table_at_path(&table_path)?;
        let (row, col) = (*row as usize, *col as usize);
        let (_, first, span) = row_extents(table.rows.get(row)?).nth(col)?;
        let width: i32 = match table.props.layout_in(&self.table_styles) {
            TableLayout::Autofit => table.grid.iter().skip(first).take(span).sum(),
            /* Issue #924 — as it is laid out. */
            TableLayout::Fixed => {
                let columns = table.fixed_columns(self.table_room(&table_path));
                table_props::grid_sum(&columns, first, span)
            }
        };
        let margins = self.cell_margins_of(table, row, col);
        let content = width - margins.left_twips - margins.right_twips;
        (content > 0).then_some(content)
    }

    /// Delete the table `at` addresses. Issue #175 — at any depth: a
    /// table nested in a cell leaves that cell (an emptied cell gets one
    /// empty paragraph back, the content every `<w:tc>` must hold) and
    /// every table around it is dirtied. A path that addresses no table is
    /// a no-op. Issue #741 — list items after it renumber at once
    /// ([`Self::with_list_markers_refreshed`]).
    pub fn delete_table(&self, at: BlockPath) -> Self {
        if self.table_at_path(&at).is_none() {
            return self.clone();
        }
        let gone = self.without_table(&at, |doc| Some(doc.remove_table(at.clone())));
        gone.map_or_else(
            || self.clone(),
            |(doc, _)| doc.with_list_markers_refreshed(),
        )
    }

    /// [`Self::delete_table`] without the marker re-stamp.
    fn remove_table(&self, at: BlockPath) -> Self {
        if at.steps.len() > 1 {
            return self.delete_nested_table(&at);
        }
        let idx = match top_level_block_index(&at) {
            Some(i) => i as usize,
            None => return self.clone(),
        };
        let mut blocks = self.blocks.clone();
        let removed = idx < blocks.len() && matches!(blocks[idx], Block::Table(_));
        if removed {
            envelope::remove_handing_over(&mut blocks, idx);
        }
        let mut out = Self {
            blocks,
            body_section: self.body_section.clone(),
            headers: self.headers.clone(),
            footers: self.footers.clone(),
            media: self.media.clone(),
            footnote_stories: self.footnote_stories.clone(),
            endnote_stories: self.endnote_stories.clone(),
            footnote_props: self.footnote_props.clone(),
            endnote_props: self.endnote_props.clone(),
            notes_dirty: self.notes_dirty.clone(),
            comment_defs: self.comment_defs.clone(),
            comment_ranges: self.comment_ranges.clone(),
            deleted_comments: self.deleted_comments.clone(),
            decided_revision_ids: self.decided_revision_ids.clone(),
            settings: self.settings.clone(),
            styles: self.styles.clone(),
            table_styles: self.table_styles.clone(),
            style_defaults: self.style_defaults.clone(),
            style_run_defaults: self.style_run_defaults.clone(),
            line_number_style: self.line_number_style.clone(),
            default_char_style: self.default_char_style.clone(),
            char_styles: self.char_styles.clone(),
            styles_dirty: self.styles_dirty,
            numbering: self.numbering.clone(),
            hf_dirty: self.hf_dirty.clone(),
            hf_copied_from: self.hf_copied_from.clone(),
            settings_dirty: self.settings_dirty,
            document_root_attrs: self.document_root_attrs.clone(),
            part_root_attrs: self.part_root_attrs.clone(),
            document_envelope: self.document_envelope.clone(),
            source_package: self.source_package.clone(),
            theme: self.theme.clone(),
            charts: self.charts.clone(),
            hidden_shown: self.hidden_shown,
        };
        /* Issue #152 — later blocks slid up by one. */
        if removed {
            out.remap_block_indices(idx as u32, -1);
        }
        out
    }

    /// Issue #175 — [`Self::delete_table`] for a table inside a cell.
    fn delete_nested_table(&self, at: &BlockPath) -> Self {
        let Some((PathStep::Block(idx), container)) = at.steps.split_last() else {
            return self.clone();
        };
        if self.table_at_path(at).is_none() {
            return self.clone();
        }
        let idx = *idx as usize;
        /* Issue #560 — an emptied cell's refill takes the cascade. */
        let refill_paragraph = self.new_paragraph();
        let mut blocks = self.blocks.clone();
        let refilled = mutate_cell_blocks_in_top(&mut blocks, container, |cell| {
            let gone = envelope::remove_handing_over(cell, idx);
            let refill = cell.is_empty();
            if let (true, Some(gone)) = (refill, gone) {
                let fresh = Block::Paragraph(refill_paragraph.clone());
                cell.push(envelope::in_place_of(&gone, fresh));
            }
            refill
        });
        let Some(refilled) = refilled else {
            return self.clone();
        };
        let mut out = self.with_blocks(blocks);
        /* Issue #152 — later blocks of the cell slid up by one. */
        out.remap_block_splice(container, idx as u32, 1, u32::from(refilled));
        out
    }

    /// Insert a fresh row at `at` (`at` is the index the new row will
    /// occupy; existing rows at that index and below shift down). When
    /// `at >= row_count` the row is appended. Cell count matches the
    /// existing rows' cell count.
    ///
    /// Sprint 2 (UI Edition) hotfix: caller chooses Before vs After
    /// at the bridge boundary (see [`bridge::InsertSide`]); the engine
    /// receives a single resolved insert position in `usize` and
    /// performs no signed arithmetic of its own.
    pub fn insert_row(&self, table_path: BlockPath, at: usize) -> Self {
        self.insert_rows(table_path, at, 1)
    }

    /// `count` rows like the one [`Self::insert_row`] puts in, in one copy
    /// of the table.
    pub(crate) fn insert_rows(&self, table_path: BlockPath, at: usize, count: u32) -> Self {
        /* Issue #253 — rows at/after the insert point move down. */
        let remap = self.mutated_table_shape(&table_path).map(|(tp, t)| {
            let insert_at = at.min(t.rows.len()) as u32;
            (tp, insert_at)
        });
        let mut out = self.insert_rows_unmapped(table_path, at, count);
        if let Some((tp, insert_at)) = remap {
            out.remap_table_cells(&tp, |row, col| {
                if row >= insert_at {
                    CellMove::To {
                        row: row + count,
                        col,
                    }
                } else {
                    CellMove::Keep
                }
            });
        }
        out
    }

    fn insert_rows_unmapped(&self, table_path: BlockPath, at: usize, count: u32) -> Self {
        /* Issue #560 — the new cells take the document's cascade. */
        let fresh_cell = self.new_table_cell();
        let placeholder = self.new_paragraph();
        self.mutate_table(table_path, |t| {
            let insert_at = at.min(t.rows.len());
            let mut new_row = t.inserted_row(self, insert_at, &fresh_cell, &placeholder);
            /* Issue #864 — its cells state their columns' widths where the
            table's cells do. */
            if t.rows.iter().any(table_props::row_states_widths) {
                for i in 0..new_row.cells.len() {
                    table_props::restate_cell_width(&t.grid, &mut new_row, i);
                }
            }
            let rows = std::iter::repeat_n(new_row, count as usize);
            t.rows.splice(insert_at..insert_at, rows);
            true
        })
        .with_minted_list_markers(Self::minted_in_cell(&fresh_cell))
    }

    /// Delete row `row` of the table at `table_path`
    /// ([`Self::delete_rows`]).
    pub fn delete_row(&self, table_path: BlockPath, row: u32) -> Self {
        self.delete_rows(table_path, (row, row))
    }

    /// Delete rows `from ..= to` of the table at `table_path` at once (issue
    /// #1064). Issue #634 — a vertical merge that starts in them and runs on
    /// below is handed down to the next row with its content
    /// ([`Table::remove_row_keeping_merges`]), never left as orphaned
    /// continuations. Issue #635 — every row of the table: the whole table
    /// goes ([`Self::delete_table`]; Word never leaves a table without rows).
    /// Rows past the table's end are ignored.
    pub fn delete_rows(&self, table_path: BlockPath, (from, to): (u32, u32)) -> Self {
        let Some(t) = self
            .table_at_path(&table_path)
            .filter(|t| (from.min(to) as usize) < t.rows.len())
        else {
            return self.clone();
        };
        let rows = t.rows.len() as u32;
        let (from, to) = (from.min(to), from.max(to).min(rows - 1));
        if from == 0 && to + 1 == rows {
            return self.delete_table(table_path);
        }
        let cells = table_delete::cells_of_rows(t, (from as usize, to as usize));
        self.around_cells_left(&table_path, &cells, |doc| {
            /* From the last to the first, so what a row hands down lands in a
            row that stays. The table is cloned once, whatever the count. */
            let mut gone: Vec<RowGone> = Vec::new();
            let mut out = doc.mutate_table(table_path.clone(), |t| {
                for r in (from..=to).rev() {
                    gone.push(RowGone::of(t, r));
                    t.remove_row_keeping_merges(r as usize);
                }
                true
            });
            /* Issue #253 — anchors follow, row by row. */
            for row in &gone {
                out.remap_table_cells(&table_path, |r, col| row.moves(r, col));
            }
            /* Issue #741 — list items in the rows (or after them, through
            cells) renumber at once. */
            out.with_list_markers_refreshed()
        })
    }

    /// Issue #253 — the table `mutate_table` would restructure for
    /// `table_path`, with its path. Issue #562 — `table_path` addresses
    /// the table at any depth (a nested table is ITS table, never the
    /// top-level table around it). `None` when the command is a no-op.
    fn mutated_table_shape(&self, table_path: &BlockPath) -> Option<(BlockPath, &Table)> {
        let t = self.table_at_path(table_path)?;
        Some((table_path.clone(), t))
    }

    /// Insert a GRID column at `at` (the new column occupies grid index
    /// `at`; columns to its right shift). When `at >= grid width` the
    /// column is appended. Sprint 2 (UI Edition) hotfix — same rationale
    /// as [`Self::insert_row`].
    ///
    /// Issue #484 — grid-aware, row by row ([`column_insert_in_row`]): a
    /// cell whose `gridSpan` straddles the new boundary widens by one (Word
    /// widens a merged cell a column is inserted through); otherwise a
    /// fresh cell lands at the boundary. Every square row stays square. A
    /// grid-less (reader-synthesised) table first gets a real grid as wide
    /// as its widest row, so the result is never a one-column grid against
    /// multi-cell rows.
    ///
    /// Issue #641 — the new column's width comes out of the column to its
    /// LEFT (the first column when it lands first); see
    /// [`Self::insert_column_beside`] to name that column.
    pub fn insert_column(&self, table_path: BlockPath, at: usize) -> Self {
        match at.checked_sub(1) {
            Some(left) => self.insert_column_beside(table_path, left, true),
            None => self.insert_column_beside(table_path, 0, false),
        }
    }

    /// Insert a GRID column beside grid column `col` — right of it when
    /// `after`, else left of it (`InsertColumn`'s `side`). Row by row like
    /// [`Self::insert_column`].
    ///
    /// Issue #641 — every existing column keeps its width; the new column
    /// takes half of `col`'s (the column the user inserted beside, which
    /// keeps the rest), so the table keeps its total width: it neither
    /// grows past the margin or the cell a nested table sits in, nor
    /// re-divides columns the document sized. A cell whose `<w:tcW>` is in
    /// twips follows its column's share.
    pub fn insert_column_beside(&self, table_path: BlockPath, col: usize, after: bool) -> Self {
        let at = if after { col.saturating_add(1) } else { col };
        /* Issue #253 — per row, the cell index a fresh cell lands at
        (computed on the PRE-mutation shape, like the mutation below):
        anchors in cells at/after it move right one. A widened row moves
        nothing. */
        let remap = self.mutated_table_shape(&table_path).map(|(tp, t)| {
            let boundary = at.min(t.grid_width());
            let donor = col.min(t.grid_width().saturating_sub(1));
            let per_row: Vec<Option<u32>> = t
                .rows
                .iter()
                .map(|r| match column_insert_in_row(r, boundary, donor) {
                    ColumnInsert::Insert(i) => Some(i as u32),
                    ColumnInsert::Widen(_) | ColumnInsert::Skip(_) | ColumnInsert::Untouched => {
                        None
                    }
                })
                .collect();
            (tp, per_row)
        });
        let mut out = self.insert_column_unmapped(table_path, at, col);
        if let Some((tp, per_row)) = remap {
            out.remap_table_cells(&tp, |row, col| match per_row.get(row as usize) {
                Some(&Some(cell_at)) if col >= cell_at => CellMove::To { row, col: col + 1 },
                _ => CellMove::Keep,
            });
        }
        out
    }

    fn insert_column_unmapped(&self, table_path: BlockPath, at: usize, donor: usize) -> Self {
        /* Issue #560 — the new cells take the document's cascade. */
        let fresh_cell = self.new_table_cell();
        /* A grid-less table's width: the text area it sits in (the cell a
        nested table sits in, else its section's column) — what
        `insert_table` sizes a fresh table to (#754). */
        let fallback_total = self
            .text_area_at(&table_path)
            .width_twips()
            .unwrap_or(DEFAULT_A4_CONTENT_TWIPS);
        self.mutate_table(table_path, |t| {
            let width = t.grid_width();
            let boundary = at.min(width);
            let donor = donor.min(width.saturating_sub(1));
            /* A grid-less (reader-synthesised) table first gets a real grid:
            its width shared evenly. */
            if t.grid.is_empty() && width > 0 {
                t.grid = vec![(fallback_total / width as i32).max(1); width];
            }
            /* Issue #641 — the new column's width comes out of its donor's;
            no other column moves. */
            let share = match t.grid.get_mut(donor) {
                Some(w) => {
                    let share = (*w).max(0) / 2;
                    *w -= share;
                    share
                }
                None => fallback_total,
            };
            t.grid.insert(boundary.min(t.grid.len()), share);
            /* The donor column's NEW grid index. */
            let donor_at = if donor < boundary { donor } else { donor + 1 };
            for row in &mut t.rows {
                match column_insert_in_row(row, boundary, donor) {
                    ColumnInsert::Insert(i) => {
                        /* Issue #725 — formatted like the cell of the
                        column it was inserted beside. */
                        let cell =
                            cell_formatted_like(self, &fresh_cell, cell_covering(row, donor));
                        row.cells.insert(i, cell);
                        give_column_share(row, i, donor_at, share);
                    }
                    /* A cell straddling the boundary spans the donor column
                    too: its total width does not change. */
                    ColumnInsert::Widen(i) => {
                        let cell = &mut row.cells[i];
                        cell.props.grid_span = cell.props.grid_span.max(1).saturating_add(1);
                    }
                    /* The donor column is skipped too: together they are as
                    wide as it was. */
                    ColumnInsert::Skip(gap) => row.widen_gap(gap),
                    ColumnInsert::Untouched => {}
                }
            }
            true
        })
        .with_minted_list_markers(Self::minted_in_cell(&fresh_cell))
    }

    /// Delete GRID column `col` of the table at `table_path`. Issue #484 —
    /// grid-aware, row by row ([`column_delete_in_row`]): a cell whose
    /// `gridSpan` covers the column narrows by one; a one-column cell
    /// there is removed. Every square row stays square (a merged cell is
    /// never deleted whole for one of its columns).
    ///
    /// Issue #635 — a row left without a cell goes too, and when that is
    /// every row (the table's only column) the whole table goes
    /// ([`Self::delete_table`]; Word never leaves a row or a table empty).
    pub fn delete_column(&self, table_path: BlockPath, col: u32) -> Self {
        self.delete_columns(table_path, (col, col))
    }

    /// [`Self::delete_column`], the bookmarks in the column settled.
    fn delete_one_column(&self, table_path: BlockPath, col: u32) -> Self {
        let Some(emptied) = self.table_at_path(&table_path).map(|t| {
            t.rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.cells.len() == 1
                        && matches!(
                            column_delete_in_row(r, col as usize),
                            ColumnDelete::Remove(_)
                        )
                })
                .map(|(i, _)| i as u32)
                .collect::<Vec<u32>>()
        }) else {
            return self.clone();
        };
        if self.table_at_path(&table_path).is_some_and(|t| {
            !t.rows.is_empty()
                && t.rows
                    .iter()
                    .enumerate()
                    .all(|(i, r)| r.cells.is_empty() || emptied.contains(&(i as u32)))
        }) {
            return self.delete_table(table_path);
        }
        /* Issue #741 — list items in the column (or after it, through
        cells) renumber at once (a row deletion below re-stamps too). */
        let mut out = self
            .delete_column_cells(table_path.clone(), col)
            .with_list_markers_refreshed();
        for &r in emptied.iter().rev() {
            out = out.delete_row(table_path.clone(), r);
        }
        out
    }

    /// Issue #1064 — delete GRID columns `from ..= to` of the table at
    /// `table_path`, each by the rule of [`Self::delete_column`]; with no
    /// cell left outside them the whole table goes. Columns past the grid
    /// are ignored.
    pub fn delete_columns(&self, table_path: BlockPath, (from, to): (u32, u32)) -> Self {
        let Some(t) = self.table_at_path(&table_path) else {
            return self.clone();
        };
        let (from, to) = (from.min(to) as usize, from.max(to) as usize);
        let width = t.grid_width();
        if from >= width {
            return self.clone();
        }
        let goes = |_, start, span| start >= from && start + span <= to + 1;
        let cells = table_delete::cells_that_go(t, goes);
        if cells.iter().flatten().all(Option::is_some) {
            return self.delete_table(table_path);
        }
        self.around_cells_left(&table_path, &cells, |doc| {
            let columns = (from..=to.min(width - 1)).rev();
            columns.fold(doc.clone(), |doc, col| {
                doc.delete_one_column(table_path.clone(), col as u32)
            })
        })
    }

    /// [`Self::delete_column`]'s per-row cell removal, anchors following.
    fn delete_column_cells(&self, table_path: BlockPath, col: u32) -> Self {
        /* Issue #253 — per row: anchors in the removed cell move to the
        start of the cell that slides into its place (else the end of the
        cell to its left); cells to the right shift left. A narrowed cell
        keeps its anchors. */
        let remap = self.mutated_table_shape(&table_path).map(|(tp, t)| {
            let per_row: Vec<Option<(u32, u32)>> = t
                .rows
                .iter()
                .map(|r| match column_delete_in_row(r, col as usize) {
                    ColumnDelete::Remove(i) => Some((i as u32, r.cells.len() as u32)),
                    ColumnDelete::Narrow(_) | ColumnDelete::Skip(_) | ColumnDelete::Untouched => {
                        None
                    }
                })
                .collect();
            (tp, per_row)
        });
        let mut out = self.delete_column_unmapped(table_path, col);
        if let Some((tp, per_row)) = remap {
            out.remap_table_cells(&tp, |row, c| {
                let Some(&Some((gone, len))) = per_row.get(row as usize) else {
                    return CellMove::Keep;
                };
                if c < gone {
                    CellMove::Keep
                } else if c > gone {
                    CellMove::To { row, col: c - 1 }
                } else if gone + 1 < len {
                    CellMove::Collapse {
                        row,
                        col: gone,
                        at_end: false,
                    }
                } else {
                    CellMove::Collapse {
                        row,
                        col: gone.saturating_sub(1),
                        at_end: true,
                    }
                }
            });
        }
        out
    }

    fn delete_column_unmapped(&self, table_path: BlockPath, col: u32) -> Self {
        self.mutate_table(table_path, |t| {
            let c = col as usize;
            let mut changed = false;
            if c < t.grid.len() {
                let gone = t.grid.remove(c).max(0);
                changed = true;
                /* Issue #864 — a table as wide as its columns gets
                narrower with them; the others keep their widths. */
                if let Some(CellWidth::Dxa(w)) = &mut t.props.width {
                    *w = (*w - gone).max(0);
                }
            }
            for row in &mut t.rows {
                match column_delete_in_row(row, c) {
                    ColumnDelete::Remove(i) => {
                        row.cells.remove(i);
                        changed = true;
                    }
                    ColumnDelete::Narrow(i) => {
                        let cell = &mut row.cells[i];
                        cell.props.grid_span = cell.props.grid_span.max(1) - 1;
                        if matches!(cell.props.width, Some(CellWidth::Dxa(_))) {
                            table_props::restate_cell_width(&t.grid, row, i);
                        }
                        changed = true;
                    }
                    ColumnDelete::Skip(gap) => {
                        row.narrow_gap(gap, &t.grid);
                        changed = true;
                    }
                    ColumnDelete::Untouched => {}
                }
            }
            changed
        })
    }

    /// Merge the rectangle `(from_row, from_col)..=(to_row, to_col)` of the
    /// table at `table_path`. Issue #471 - the columns are LOGICAL GRID
    /// columns (the `<w:tblGrid>` index a cell starts at), not indices into
    /// a row's cell list: once a row holds a `gridSpan` cell its cell index
    /// and its grid column part ways, and a rectangle has to mean the same
    /// columns in every row. On a table with no merges the two coincide.
    ///
    /// The first cell the rectangle reaches in its top row becomes the
    /// visual owner: its `grid_span` widens to the SUM of the spans of the
    /// cells it absorbs, and (for a rectangle of several rows) it becomes a
    /// `vMerge` restart. Every other cell the rectangle reaches in the top
    /// row is *removed*; in each row below, the cells collapse the same way
    /// into one `vMerge` continuation cell and its blocks move to the
    /// owner. Because every collapsed cell lends its span to the survivor
    /// the row's span sum - and so its width on the grid - never changes.
    ///
    /// Issue #263 - none of the content is dropped: every merged-away
    /// cell's blocks are appended into the owner, in row-major order
    /// (Word's behaviour), by [`Self::merge_cells_unmapped`]. An empty cell
    /// (a `vMerge` placeholder too) adds no empty line to them; the owner
    /// keeps its own paragraph, empty or not (Word for the web, 2026-12-25).
    ///
    /// The rectangle is expected to have passed [`Table::check_merge_rect`]
    /// (the engine-wasm boundary does that): a merged region that is only
    /// partly inside it makes the result a region Word would never write.
    pub fn merge_cells(
        &self,
        table_path: BlockPath,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
    ) -> Self {
        self.try_merge_cells(table_path, from_row, from_col, to_row, to_col)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::merge_cells`], `None` when the merge changes
    /// nothing: the rectangle holds one cell that is already all of it
    /// (or the path addresses no table).
    pub fn try_merge_cells(
        &self,
        table_path: BlockPath,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
    ) -> Option<Self> {
        let (r0, r1) = (from_row.min(to_row), from_row.max(to_row));
        let (g0, g1) = (from_col.min(to_col), from_col.max(to_col));
        /* Issue #253 / #263 - mirror the merge on the PRE-mutation shape:
        per affected row, the cells `lo + 1 ..= hi` are removed and a
        continuation row's own `lo` cell is also emptied - every one of
        those cells' blocks lands, whole, inside the owner `(r0, lo)`.
        `absorbed` records exactly where: `cursor` walks the SAME row-major
        order `merge_cells_unmapped` appends in (the owner row's partners,
        then each continuation row's own cell followed by its partners), so
        an anchor at block `k` of an absorbed cell lands on block
        `cursor + k` of the owner (a content-free placeholder collapses
        onto the owner's end instead). Cells past the merged range shift
        left by the number dropped from their row. */
        let remap = self.mutated_table_shape(&table_path).and_then(|(tp, t)| {
            let plan = merge_plan(t, r0, r1, g0, g1);
            let &(first_row, owner_col, _) = plan.first()?;
            if first_row != r0 {
                return None;
            }
            let mut cursor = t.rows[r0 as usize].cells[owner_col].blocks.len() as u32;
            /* (row, col, block offset in the owner, content kept). */
            let mut absorbed: Vec<(u32, usize, u32, bool)> = Vec::new();
            for &(r, lo, hi) in &plan {
                let row = &t.rows[r as usize];
                let from = if r == r0 { lo + 1 } else { lo };
                for c in from..=hi {
                    let cell = &row.cells[c];
                    let kept = !brings_nothing(cell);
                    absorbed.push((r, c, cursor, kept));
                    if kept {
                        cursor += cell.blocks.len() as u32;
                    }
                }
            }
            Some((tp, plan, absorbed, owner_col as u32))
        });
        let mut out = self.merge_cells_unmapped(table_path, r0, r1, g0, g1)?;
        if let Some((tp, plan, absorbed, owner_col)) = remap {
            out.remap_table_cells(&tp, |row, col| {
                let Some(&(_, lo, hi)) = plan.iter().find(|(r, _, _)| *r == row) else {
                    return CellMove::Keep;
                };
                let col = col as usize;
                let is_owner = row == r0 && col == lo;
                if col < lo || is_owner {
                    CellMove::Keep
                } else if col <= hi {
                    match absorbed.iter().find(|(r, c, _, _)| *r == row && *c == col) {
                        Some(&(_, _, block_offset, true)) => CellMove::Absorbed {
                            row: r0,
                            col: owner_col,
                            block_offset,
                        },
                        /* A placeholder carried nothing (or, defensively,
                        a cell the plan does not list): collapse. */
                        _ => CellMove::Collapse {
                            row: r0,
                            col: owner_col,
                            at_end: true,
                        },
                    }
                } else {
                    CellMove::To {
                        row,
                        col: (col - (hi - lo)) as u32,
                    }
                }
            });
        }
        /* Issue #741 — absorbed content moves in document order (ahead
        of the cells right of the rectangle): list items renumber at once. */
        Some(out.with_list_markers_refreshed())
    }

    /// [`Table::merge_rect`] on the table at `table_path`.
    fn merge_cells_unmapped(
        &self,
        table_path: BlockPath,
        r0: u32,
        r1: u32,
        g0: u32,
        g1: u32,
    ) -> Option<Self> {
        /* Issue #560 — a continuation placeholder's paragraph takes the
        document's cascade, as it reads back. */
        let placeholder = self.new_paragraph();
        self.try_mutate_table(table_path, |t| t.merge_rect(r0, r1, g0, g1, &placeholder))
    }

    /// Inverse of [`merge_cells`]: reset the owner's spans and physically
    /// restore the horizontally-merged-away partner cells (fresh default
    /// cells — Word keeps the merged content in the first cell), then walk
    /// the vertical continuation run below the owner and restore each of
    /// those rows the same way. Continuation cells are matched by their
    /// starting *grid column* (cursor walk over per-row `grid_span`s), not
    /// by cell index — preceding cells in a row may themselves span.
    ///
    /// Issue #484 — `(row, col)` is a GRID position: the merged cell that
    /// visually owns it is split ([`Table::owner_at_grid`] — any column of
    /// its span, any row of its `vMerge` run).
    pub fn split_cell(&self, table_path: BlockPath, row: u32, col: u32) -> Self {
        self.try_split_cell(table_path, row, col)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::split_cell`], `None` when there is nothing to
    /// split: the cell owning the position is neither horizontally nor
    /// vertically merged (or no cell covers it).
    pub fn try_split_cell(&self, table_path: BlockPath, row: u32, col: u32) -> Option<Self> {
        let (row, cell) = self
            .table_at_path(&table_path)
            .and_then(|t| t.owner_at_grid(row, col))?;
        self.split_cell_at_index(table_path, row, cell as u32)
    }

    /// [`Self::try_split_cell`] for the cell at index `col` of row `row`.
    fn split_cell_at_index(&self, table_path: BlockPath, row: u32, col: u32) -> Option<Self> {
        let restore_row =
            |row: &mut TableRow, idx: usize, span: usize, fresh: &TableCell, grid: &[i32]| {
                row.cells[idx].props.grid_span = 1;
                row.cells[idx].props.v_merge = VMergeRole::None;
                /* Issue #725 — the restored cells are formatted like the cell
                they were split from. */
                let restored = cell_formatted_like(self, fresh, Some(&row.cells[idx]));
                for k in 0..span.saturating_sub(1) {
                    row.cells.insert(idx + 1 + k, restored.clone());
                }
                /* Issue #864 — each states its own column again. */
                if matches!(row.cells[idx].props.width, Some(CellWidth::Dxa(_))) {
                    for i in idx..idx + span {
                        table_props::restate_cell_width(grid, row, i);
                    }
                }
            };
        /* Issue #560 — the restored cells take the document's cascade. */
        let fresh_cell = self.new_table_cell();
        /* Issue #253 — the rows `restore_row` will widen and the cell index
        it widens at, computed on the PRE-mutation shape exactly like the
        walk below (restoring a row never changes a later row's cells):
        anchors in cells past that index shift right by `span - 1`. */
        let remap = self.mutated_table_shape(&table_path).and_then(|(tp, t)| {
            let owner_row = t.rows.get(row as usize)?;
            let (i, owner_grid_col, span) = row_extents(owner_row).nth(col as usize)?;
            let owner = &owner_row.cells[i];
            let span = span as u32;
            let mut widened = vec![(row, col)];
            if matches!(owner.props.v_merge, VMergeRole::Restart) {
                for r in (row as usize + 1)..t.rows.len() {
                    let Some(i) = cell_starting_at(&t.rows[r], owner_grid_col) else {
                        break;
                    };
                    if !matches!(t.rows[r].cells[i].props.v_merge, VMergeRole::Continue) {
                        break;
                    }
                    widened.push((r as u32, i as u32));
                }
            }
            Some((tp, span, widened))
        });
        let mut out = self.try_mutate_table(table_path, |t| {
            let Some(owner_row) = t.rows.get(row as usize) else {
                return false;
            };
            let Some((i, owner_grid_col, span)) = row_extents(owner_row).nth(col as usize) else {
                return false;
            };
            let owner = &owner_row.cells[i];
            let was_restart = matches!(owner.props.v_merge, VMergeRole::Restart);
            /* Issue #642 — an unmerged cell has nothing to split. */
            if span <= 1 && owner.props.v_merge == VMergeRole::None {
                return false;
            }
            restore_row(
                &mut t.rows[row as usize],
                col as usize,
                span,
                &fresh_cell,
                &t.grid,
            );
            if was_restart {
                for r in (row as usize + 1)..t.rows.len() {
                    let Some(i) = cell_starting_at(&t.rows[r], owner_grid_col) else {
                        break;
                    };
                    if !matches!(t.rows[r].cells[i].props.v_merge, VMergeRole::Continue) {
                        break;
                    }
                    restore_row(&mut t.rows[r], i, span, &fresh_cell, &t.grid);
                }
            }
            true
        })?;
        if let Some((tp, span, widened)) = remap
            && span > 1
        {
            out.remap_table_cells(&tp, |r, c| match widened.iter().find(|(wr, _)| *wr == r) {
                Some(&(_, idx)) if c > idx => CellMove::To {
                    row: r,
                    col: c + span - 1,
                },
                _ => CellMove::Keep,
            });
        }
        /* A restored continuation cell shows its (minted) placeholder
        paragraph again: the same cascade as `fresh_cell`'s. */
        Some(out.with_minted_list_markers(Self::minted_in_cell(&fresh_cell)))
    }

    /// Set the shading of the cell that visually owns GRID position
    /// `(row, col)` (issue #484, [`Table::owner_at_grid`]).
    pub fn set_cell_shading(
        &self,
        table_path: BlockPath,
        row: u32,
        col: u32,
        color: Option<[u8; 4]>,
    ) -> Self {
        self.try_set_cell_shading(table_path, row, col, color)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::set_cell_shading`], `None` when the cell
    /// already has that shading (or no cell covers the position).
    pub fn try_set_cell_shading(
        &self,
        table_path: BlockPath,
        row: u32,
        col: u32,
        color: Option<[u8; 4]>,
    ) -> Option<Self> {
        self.try_edit_cell(&table_path, (row, col), |edit| edit.fill = Some(color))
    }

    /// Set the per-edge borders of the cell that visually owns GRID
    /// position `(row, col)` (issue #484, [`Table::owner_at_grid`]): the
    /// cell shows exactly these edges, whatever its table and table style
    /// draw (issue #864), and so do the cells beside a side that changes
    /// (issue #954). A diagonal `borders` does not name stays as it is; a
    /// stroke of style `BorderStyle::None` takes it away (issue #1067).
    pub fn set_cell_borders(
        &self,
        table_path: BlockPath,
        row: u32,
        col: u32,
        borders: CellBorders,
    ) -> Self {
        self.try_set_cell_borders(table_path, row, col, borders)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::set_cell_borders`], `None` when the cell
    /// already shows those borders (or no cell covers the position).
    pub fn try_set_cell_borders(
        &self,
        table_path: BlockPath,
        row: u32,
        col: u32,
        borders: CellBorders,
    ) -> Option<Self> {
        self.try_set_cell_border_edges(table_path, row, col, borders, BorderEdges::SIDES)
    }

    /// Issue #657 — [`Self::try_set_cell_borders`] for the sides `edges`; the
    /// others stay the cell's own.
    pub fn try_set_cell_border_edges(
        &self,
        table_path: BlockPath,
        row: u32,
        col: u32,
        borders: CellBorders,
        edges: BorderEdges,
    ) -> Option<Self> {
        let table = self.table_at_path(&table_path)?;
        let (r, i) = table.owner_at_grid(row, col)?;
        let cell = (r as usize, i);
        let asked = cell_look::changed_lines(self, table, cell, (&borders, edges))?;
        self.try_edit_cell(&table_path, (row, col), |edit| edit.borders = Some(asked))
    }

    /// One change of the cell that visually owns GRID position `(row, col)`.
    fn try_edit_cell(
        &self,
        table_path: &BlockPath,
        (row, col): (u32, u32),
        change: impl FnOnce(&mut CellPropsEdit),
    ) -> Option<Self> {
        let mut cells = CellPropsEdit {
            rect: GridRect {
                top: row,
                left: col,
                bottom: row,
                right: col,
            },
            ..CellPropsEdit::default()
        };
        change(&mut cells);
        let edit = TablePropsEdit {
            cells: Some(cells),
            ..TablePropsEdit::default()
        };
        self.try_edit_table_props(table_path, &edit)
    }

    /// Issue #79 — set the table's `<w:bidiVisual>` flag (visual
    /// right-to-left column order). Flips `dirty` like every table edit
    /// so the writer regenerates `<w:tblPr>` with the flag. Issue #786 —
    /// turning it off a table whose STYLE turns it on is an explicit OFF.
    pub fn set_table_bidi_visual(&self, table_path: BlockPath, bidi_visual: bool) -> Self {
        self.try_set_table_bidi_visual(table_path, bidi_visual)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::set_table_bidi_visual`], `None` when the table
    /// already is presented that way (or the path addresses no table).
    pub fn try_set_table_bidi_visual(
        &self,
        table_path: BlockPath,
        bidi_visual: bool,
    ) -> Option<Self> {
        self.try_mutate_table(table_path, |t| self.set_bidi_visual_of(t, bidi_visual))
    }

    /// Helper — open `table_path`'s `Block::Table`, run `f`, flip dirty,
    /// drop source bytes, write back. Issue #562 — `path` addresses the
    /// table at any depth: a nested table is mutated in place and every
    /// table around it is dirtied too (the writer regenerates the whole
    /// chain). A path that addresses no table is a no-op.
    ///
    /// Issue #642 — `f` answers whether it CHANGED the table; a closure
    /// that changed nothing must answer `false` (and leave the table as it
    /// found it). Then nothing is written back: no dirty flag, the source
    /// bytes kept for the verbatim passthrough, the document returned
    /// unchanged ([`Self::try_mutate_table`] says so with `None`).
    fn mutate_table<F>(&self, path: BlockPath, f: F) -> Self
    where
        F: FnOnce(&mut Table) -> bool,
    {
        self.try_mutate_table(path, f)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #642 — [`Self::mutate_table`], `None` when the path addresses
    /// no table or `f` changed nothing.
    fn try_mutate_table<F>(&self, path: BlockPath, f: F) -> Option<Self>
    where
        F: FnOnce(&mut Table) -> bool,
    {
        let mut blocks = self.blocks.clone();
        mutate_block_in_top(&mut blocks, &path, |block| {
            let table = block.as_table_mut()?;
            if table.props.layout_in(&self.table_styles) == TableLayout::Fixed {
                table.adopt_fixed_columns();
            }
            if !f(table) {
                return None;
            }
            /* Phase 5 PR 3 invariant: every table mutation drops the
            passthrough — the writer must regenerate from rows. */
            table.dirty = true;
            table.source_xml = None;
            Some(())
        })?;
        Some(self.with_blocks(blocks))
    }
}

/// Issue #252 — `(container steps, last block index)` of a paragraph path
/// (`(root, 0)` for a path that does not end in a block step).
fn split_block_path(path: &BlockPath) -> (Vec<PathStep>, u32) {
    match path.steps.split_last() {
        Some((PathStep::Block(i), container)) => (container.to_vec(), *i),
        _ => (Vec::new(), 0),
    }
}

/// Issue #252 — the path of block `idx` inside `container`.
fn block_path_in(container: &[PathStep], idx: u32) -> BlockPath {
    let mut steps = container.to_vec();
    steps.push(PathStep::Block(idx));
    BlockPath { steps }
}

/// Extract the top-level block index from a `BlockPath` (first step
/// must be `PathStep::Block(N)`; nested-cell paths return `None`
/// at PR 3 — full nested-table mutation is PR 3b).
fn top_level_block_index(path: &BlockPath) -> Option<u32> {
    match path.steps.first()? {
        PathStep::Block(n) => Some(*n),
        PathStep::Cell { .. } => None,
    }
}

/// Default `<w:sz>` for a synthesised cell border — 4 eighths of a
/// point ≈ 0.5 pt single black line. Word's out-of-the-box border
/// weight; matches what `<w:tblBorders>` emits on `Normal.dotx`.
const DEFAULT_BORDER_SIZE_EIGHTH_PT: u16 = 4;

/// The text column of the default section in twips: A4's 11 906 twips
/// less Word's 1 in (1 440 twip) left and right margins = 9 026 twips
/// (451.3 pt, [`PageGeometry::a4`]). Issue #754 — a table the editor
/// inserts spans the text area at its position
/// ([`DocumentTree::text_area_at`]); this is only the fallback when that
/// geometry leaves no positive width, and the even grid of a pasted HTML
/// table with no `<col>` widths (whose position the importer does not
/// know). It used to be 6 765 twips, derived from a stale "15 twips per
/// layout px" (a layout px is a point, 20 twips), so a fresh table was
/// three quarters of the column.
const DEFAULT_A4_CONTENT_TWIPS: i32 = 9026;

/// Issue #835 — what stands in a text for an object that is not one of its
/// characters.
#[derive(Clone, Copy)]
pub enum ObjectText<'a> {
    /// Its U+FFFC, as the model has it.
    Stored,
    /// Nothing: a sentinel without its object says nothing to anyone.
    Left,
    /// Nothing, but for a note's reference the number the page shows, in
    /// brackets, as Word writes it into plain text.
    Notes(&'a std::collections::HashMap<NoteAnchor, String>),
}

impl ObjectText<'_> {
    /// `None`: what is stored.
    fn of(self, kind: &InlineKind) -> Option<String> {
        if let ObjectText::Stored = self {
            return None;
        }
        let note = |kind, id| {
            let ObjectText::Notes(markers) = self else {
                return None;
            };
            let marker = markers.get(&NoteAnchor { kind, id })?;
            /* A mark of the author's own is text behind the reference. */
            (!marker.is_empty()).then(|| format!("[{marker}]"))
        };
        let shown = match kind {
            InlineKind::FootnoteRef { id, .. } => note(NoteKind::Footnote, *id),
            InlineKind::EndnoteRef { id, .. } => note(NoteKind::Endnote, *id),
            InlineKind::PositionalTab { .. } => Some("\t".to_owned()),
            _ => None,
        };
        Some(shown.unwrap_or_default())
    }

    /// `text` without the characters no object stands behind.
    fn without_orphans(self, text: std::borrow::Cow<'_, str>) -> std::borrow::Cow<'_, str> {
        if matches!(self, ObjectText::Stored) || !text.contains(text_input::OBJECT_SENTINEL) {
            return text;
        }
        text.replace(text_input::OBJECT_SENTINEL, "").into()
    }
}

/// Sprint 12 (#11) — depth cap on `<w:basedOn>` style chains, matching
/// ECMA-376 §17.7.4.5 implementation guidance. Anything beyond is
/// almost certainly a malformed stylesheet; we silently clamp.
pub const MAX_STYLE_CHAIN: usize = 10;

/// Issue #556 — the paragraph-style cascade of one document's style
/// table: the ONE place that decides which style a paragraph is
/// formatted with ([`Self::applied_style`]) and walks its `<w:basedOn>`
/// chain ([`Self::chain`]). Every paragraph-property fold
/// ([`DocumentTree::resolve_style_cascade`], [`recompute_paragraph_props`])
/// and every run-property fold ([`resolve_run_cascade`], engine-wasm's
/// span materialization) goes through it, so a paragraph that names no
/// style takes the DEFAULT paragraph style (`Normal`) everywhere — the
/// reader's `format_docx::StyleResolver` applies the same rule
/// (`StyleTable::applied_paragraph_style`). The default style is looked
/// up once per value (build one per sweep, not per paragraph).
///
/// Issue #356 — inside a table cell the cascade carries the cell's
/// table-style layer ([`Self::in_table_cell`], [`TableCellLayer`] from
/// [`resolve_table_format`]): `defaults → table style → paragraph style
/// chain → direct`, ECMA-376 §17.7.2's order, in [`Self::para`],
/// [`Self::run`] and [`Self::cell_props`]. [`Self::recompute`] never
/// includes it: the model holds no inherited conditional formatting.
#[derive(Clone, Copy)]
pub struct StyleCascade<'a> {
    styles: &'a std::collections::HashMap<String, ParagraphStyle>,
    default_style: Option<&'a ParagraphStyle>,
    /// Issue #558 — the default CHARACTER style's folded run formatting
    /// ([`DocumentTree::default_char_style`]); `None` from [`Self::new`],
    /// set by [`DocumentTree::style_cascade`].
    default_char: Option<&'a SpanStyle>,
    /// Issue #356 — the table-style layer of the cell the paragraph sits
    /// in ([`Self::in_table_cell`]); `None` outside a styled cell.
    table_layer: Option<&'a TableCellLayer>,
    /// Issue #731 — the document's `<w:pPrDefault>`
    /// ([`DocumentTree::style_defaults`]) for [`Self::direction`]; `None`
    /// from [`Self::new`], set by [`DocumentTree::style_cascade`].
    para_defaults: Option<&'a ParaProperties>,
    /// Issue #801 — the document's character styles
    /// ([`DocumentTree::char_styles`]) and its `<w:rPrDefault>` (a toggle
    /// property it turns on no style turns off) for [`Self::text_style`];
    /// `None` from [`Self::new`], set by [`DocumentTree::style_cascade`].
    char_styles: Option<(&'a char_styles::CharacterStyles, &'a SpanStyle)>,
}

impl<'a> StyleCascade<'a> {
    pub fn new(styles: &'a std::collections::HashMap<String, ParagraphStyle>) -> Self {
        /* At most one style is flagged by the reader; a snapshot holding
        several resolves to the smallest id (map order never decides). */
        let default_style = styles
            .values()
            .filter(|s| s.is_default)
            .min_by(|a, b| a.id.cmp(&b.id));
        Self {
            styles,
            default_style,
            default_char: None,
            table_layer: None,
            para_defaults: None,
            char_styles: None,
        }
    }

    /// Issue #801 — this cascade with the document's character styles and
    /// its run defaults ([`DocumentTree::char_styles`],
    /// [`DocumentTree::style_run_defaults`]).
    pub fn with_character_styles(
        mut self,
        styles: &'a char_styles::CharacterStyles,
        run_defaults: &'a SpanStyle,
    ) -> Self {
        self.char_styles = Some((styles, run_defaults));
        self
    }

    /// Issue #731 — this cascade with the document's paragraph defaults
    /// ([`DocumentTree::style_defaults`], `<w:pPrDefault>`).
    pub fn with_paragraph_defaults(mut self, defaults: &'a ParaProperties) -> Self {
        self.para_defaults = Some(defaults);
        self
    }

    /// Issue #731 — the paragraph direction (`<w:bidi>`) the cascade gives
    /// a `style_id` paragraph: the nearest level of its APPLIED style's
    /// chain that declares one (leaf first — the [`ParaProperties::cascade`]
    /// fold's answer), else — issue #356 — the table-style layer's this
    /// cascade carries ([`Self::in_table_cell`]), else the paragraph
    /// defaults'. `None` when nothing
    /// declares one: Word's LTR. A paragraph naming no style (or an
    /// undefined one) takes `Normal`'s chain; one in a style outside
    /// `Normal`'s family never sees `Normal`. Allocation-free (no fold):
    /// the paragraph direction resolution asks it per paragraph.
    pub fn direction(&self, style_id: Option<&str>) -> Option<TextDirection> {
        let mut current = self.applied_style(style_id);
        /* Depth-capped like `chain` (a cycle only repeats levels already
        asked, so the answer is the visited-set walk's). */
        for _ in 0..MAX_STYLE_CHAIN {
            let Some(def) = current else {
                break;
            };
            if let Some(d) = def.para.direction {
                return Some(d);
            }
            current = def.based_on.as_deref().and_then(|id| self.styles.get(id));
        }
        /* Issue #356 — a table cell's style layer sits between the chain
        and the paragraph defaults (§17.7.2, [`Self::in_table_cell`]). */
        self.table_layer
            .and_then(|l| l.para.direction)
            .or_else(|| self.para_defaults.and_then(|d| d.direction))
    }

    /// Issue #558 — this cascade with the document's default character
    /// style ([`DocumentTree::default_char_style`]).
    pub fn with_default_character(mut self, style: Option<&'a SpanStyle>) -> Self {
        self.default_char = style;
        self
    }

    /// Issue #356 — this cascade for a paragraph in a table cell whose
    /// table style gives its paragraphs `layer` (`None` / an empty layer:
    /// no table level). The layer sits between the document defaults and
    /// the paragraph style chain (§17.7.2).
    pub fn in_table_cell(mut self, layer: Option<&'a TableCellLayer>) -> Self {
        self.table_layer = layer.filter(|l| !l.is_empty());
        self
    }

    /// Issue #356 — the table-style layer this cascade carries.
    pub fn table_layer(&self) -> Option<&'a TableCellLayer> {
        self.table_layer
    }

    /// The document's default paragraph style (`w:default="1"`), if any.
    pub fn default_style(&self) -> Option<&'a ParagraphStyle> {
        self.default_style
    }

    /// Issue #558 — the folded run formatting of the document's default
    /// character style, when it formats anything.
    pub fn default_character(&self) -> Option<&'a SpanStyle> {
        self.default_char
    }

    /// Issue #801 — the document's character styles, where this cascade is
    /// a document's ([`Self::with_character_styles`]).
    pub fn character_styles(&self) -> Option<&'a char_styles::CharacterStyles> {
        self.char_styles.map(|(styles, _)| styles)
    }

    /// The style a paragraph whose `style_id` is `style_id` is formatted
    /// with: that style when the document defines it, else the default
    /// paragraph style — a paragraph naming no style, or one the document
    /// does not define, takes `Normal`, as in Word (ECMA-376 §17.7.4.17).
    /// `None` when neither exists: the cascade is the docDefaults alone.
    pub fn applied_style(&self, style_id: Option<&str>) -> Option<&'a ParagraphStyle> {
        style_id
            .and_then(|id| self.styles.get(id))
            .or(self.default_style)
    }

    /// Issue #818 — two paragraphs are of the same style (what
    /// `<w:contextualSpacing/>` asks): their APPLIED styles, so a paragraph
    /// naming no style and one naming the default style are.
    pub fn same_style(&self, a: Option<&str>, b: Option<&str>) -> bool {
        self.applied_style(a).map(|s| &s.id) == self.applied_style(b).map(|s| &s.id)
    }

    /// The applied style's `<w:basedOn>` chain, LEAF FIRST (callers fold
    /// it reversed: the root first, the leaf last). Cycle-safe (visited
    /// set) and depth-capped at [`MAX_STYLE_CHAIN`]; a dangling parent
    /// ends the chain.
    pub fn chain(&self, style_id: Option<&str>) -> Vec<&'a ParagraphStyle> {
        let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut chain: Vec<&'a ParagraphStyle> = Vec::new();
        let mut current = self.applied_style(style_id);
        while let Some(def) = current {
            if chain.len() >= MAX_STYLE_CHAIN || !visited.insert(def.id.as_str()) {
                break;
            }
            chain.push(def);
            current = def.based_on.as_deref().and_then(|id| self.styles.get(id));
        }
        chain
    }

    /// `style_defaults → [table-style layer] → applied style chain (root
    /// → leaf)`, folded through the direction-aware cascade (issue #395).
    pub fn para(&self, style_defaults: &ParaProperties, style_id: Option<&str>) -> ParaProperties {
        let chain = self.chain(style_id);
        ParaProperties::cascade(
            std::iter::once(style_defaults)
                .chain(self.table_layer.map(|l| &l.para))
                .chain(chain.iter().rev().map(|d| &d.para)),
        )
    }

    /// `run_defaults → [table-style layer <w:rPr>] → applied style chain
    /// <w:rPr> (root → leaf)`: the `SpanStyle` a run of a `style_id`
    /// paragraph inherits before its own formatting (issues #29 / #356).
    /// The paragraph style toggles the table style's on / off properties
    /// (issue #913, [`char_styles`]).
    pub fn run(&self, run_defaults: &SpanStyle, style_id: Option<&str>) -> SpanStyle {
        let chain = self.chain(style_id);
        let over = |below: SpanStyle| {
            let styles = chain.iter().rev();
            styles.fold(below, |out, def| out.merged_with(def.run.clone()))
        };
        match self.table_layer {
            Some(layer) => char_styles::over_level_below(
                run_defaults.clone().merged_with(layer.run.clone()),
                &over(SpanStyle::default()),
                Some(run_defaults),
            ),
            None => over(run_defaults.clone()),
        }
    }

    /// Issue #558 — the formatting of TEXT whose own run formatting is
    /// `own` (`None`: text no span covers) in a paragraph whose run
    /// baseline is `base` ([`Self::run`]): `base → the text's character
    /// style → own`. The character style is the one `own` names
    /// (`SpanStyle::char_style`, issue #801: its `<w:basedOn>` chain, read
    /// from the document's table — a style the document does not define
    /// gives nothing), else the default one (ECMA-376 §17.7.4.17), never
    /// both. It TOGGLES the on / off properties the paragraph level gives
    /// (§17.7.3, [`char_styles`]); `own` is direct formatting and wins as
    /// written. The ONE fold every consumer of a run's effective formatting
    /// goes through — span materialization, the paragraph mark, the caret /
    /// toolbar read-back.
    pub fn text_style(&self, base: &SpanStyle, own: Option<&SpanStyle>) -> SpanStyle {
        let character = match own.and_then(|s| s.char_style.as_deref()) {
            Some(id) => self
                .char_styles
                .and_then(|(styles, _)| char_styles::fold_character_style(styles, id)),
            None => self.default_char.map(std::borrow::Cow::Borrowed),
        };
        let out = match character {
            Some(character) => char_styles::over_paragraph_level(
                base.clone(),
                &character,
                self.char_styles.map(|(_, defaults)| defaults),
            ),
            None => base.clone(),
        };
        match own {
            Some(own) => out.merged_with(own.clone()),
            None => out,
        }
    }

    /// `style_defaults → applied style chain → direct` (`direct`: a
    /// paragraph's `direct_overrides`) in ONE direction-aware cascade
    /// (issue #395 — the logical border edges of every level land on the
    /// side the paragraph's final direction names). Issue #356 — the
    /// MODEL's cascade: never the table-style layer this cascade may
    /// carry (a layout view, [`Self::cell_props`]).
    pub fn resolve(
        &self,
        style_defaults: &ParaProperties,
        style_id: Option<&str>,
        direct: &ParaProperties,
    ) -> ParaProperties {
        let chain = self.chain(style_id);
        ParaProperties::cascade(
            std::iter::once(style_defaults)
                .chain(chain.iter().rev().map(|d| &d.para))
                .chain(std::iter::once(direct)),
        )
    }

    /// Recompute `para.props` from its style cascade ∪ its
    /// `direct_overrides` ([`Self::resolve`]) — and, issue #630, the list
    /// the paragraph is in: its own `<w:numPr>` else its style chain's
    /// ([`ParaProperties::list_binding`]), so a style that carries a
    /// `<w:numPr>` (`List Bullet`, a numbered heading) makes the paragraph
    /// a list item the moment it is applied or minted, as the reader does
    /// on open. Callers re-stamp the markers
    /// (`DocumentTree::with_list_markers_refreshed`): they are derived
    /// state of the whole document order.
    pub fn recompute(&self, para: &mut Paragraph, style_defaults: &ParaProperties) {
        /* A paragraph holding a binding its record does not explain (built
        by hand, a pre-#630 snapshot) keeps it as its own. A no-op on a
        paragraph whose `list_item` already is its cascade's. */
        para.direct_overrides.list_item = para.direct_list_binding();
        para.props = self.resolve(
            style_defaults,
            para.style_id.as_deref(),
            &para.direct_overrides,
        );
        para.list_item = para.props.list_binding();
        if para.list_item.is_none() {
            para.resolved_marker = None;
            para.resolved_list_indent = None;
        }
        self.recompute_recorded(para, style_defaults);
    }

    /// Issue #841 — the recorded `<w:pPr>` of `para` goes through the same
    /// styles: the writer compares the two, and an edited or another style is
    /// no change of what the paragraph says itself.
    pub(crate) fn recompute_recorded(&self, para: &mut Paragraph, style_defaults: &ParaProperties) {
        if let Some(source) = para
            .source_markup
            .as_deref_mut()
            .and_then(|m| m.ppr.as_mut())
            && let Some(own) = source.direct.as_deref()
        {
            source.props = self.resolve(style_defaults, para.style_id.as_deref(), own);
        }
    }

    /// [`Self::recompute`] over a block: a table's cells at any depth, and the
    /// text boxes a paragraph anchors. Whether anything changed.
    fn recompute_block(&self, block: &mut Block, style_defaults: &ParaProperties) -> bool {
        let mut changed = false;
        match block {
            Block::Paragraph(p) => {
                let recorded = |p: &Paragraph| {
                    let source = p.source_markup.as_deref().and_then(|m| m.ppr.as_ref());
                    source.map(|source| source.props.clone())
                };
                let before = (p.props.clone(), p.list_item, recorded(p));
                self.recompute(p, style_defaults);
                changed = before != (p.props.clone(), p.list_item, recorded(p));
                /* DrawingML text is in no style of the document. */
                let objects = p.inline_objects.iter_mut();
                let stories = objects.flat_map(InlineObject::stories_mut);
                for b in stories.filter(|s| !s.unstyled).flat_map(|s| &mut s.body) {
                    changed |= self.recompute_block(b, style_defaults);
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    for b in &mut cell.blocks {
                        changed |= self.recompute_block(b, style_defaults);
                    }
                }
            }
        }
        changed
    }

    /// Issue #630 — put `para` in the list `want` (`None`: in no list)
    /// through its DIRECT formatting, the way Word's list buttons do: the
    /// binding becomes the paragraph's own `<w:numPr>`
    /// (`direct_overrides.list_item`), so a later style change keeps it;
    /// leaving a list its style binds it to records Word's explicit
    /// removal (`num_id` 0) — dropping the direct binding alone would
    /// bring the style's list back (on the next restyle, and on save +
    /// reopen). A paragraph that spells only its LEVEL (issue #651) keeps
    /// spelling only it while it stays in the list its style names.
    /// `props.list_item` / `list_item` are re-derived from the cascade; the
    /// caller re-stamps the markers.
    pub fn bind_list(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        want: Option<ListItem>,
    ) {
        let style = self.para(style_defaults, para.style_id.as_deref());
        let inherited = style.list_binding();
        let own = para.direct_overrides.list_item;
        let shown = NumPr::merged(style.list_item, own).and_then(NumPr::item);
        para.direct_overrides.list_item = match direct_format::settled(&want, &shown, &inherited) {
            direct_format::Own::Stays => own,
            direct_format::Own::Goes => None,
            direct_format::Own::Is => {
                let level_only = own.is_some_and(|own| own.num_id.is_none());
                Some(match want {
                    Some(ListItem { num_id, ilvl })
                        if level_only && inherited.is_some_and(|i| i.num_id == num_id) =>
                    {
                        NumPr {
                            num_id: None,
                            ilvl: Some(ilvl),
                        }
                    }
                    Some(item) => item.into(),
                    None => NumPr::NO_LIST,
                })
            }
        };
        para.props.list_item = NumPr::merged(style.list_item, para.direct_overrides.list_item);
        para.list_item = para.props.list_binding();
    }

    /// Issue #560 — a paragraph the ENGINE creates (a table's cells and
    /// its escape paragraph, a new row / column / split cell, a header /
    /// footer / text-box / note seed, the first paragraph of an empty
    /// container) formatted with `style_id` exactly as the reader formats
    /// a `<w:p>` with no `<w:pPr>` (or only that `<w:pStyle>`): `props` =
    /// this cascade (`style_defaults → applied style chain`, the default
    /// paragraph style for `None`), nothing direct. It lays out now as it
    /// will after save + reopen, and the writer leaves every inherited
    /// value out of its regenerated `<w:pPr>` (#431,
    /// `format_docx::writer::own_props`).
    pub fn new_paragraph(
        &self,
        style_defaults: &ParaProperties,
        style_id: Option<String>,
    ) -> Paragraph {
        let mut para = Paragraph {
            style_id,
            ..Paragraph::default()
        };
        self.recompute(&mut para, style_defaults);
        para
    }

    /// Issue #356 — the properties `para` lays out with in the table cell
    /// this cascade carries the layer of: its `props` with every field
    /// the layer changes in the cascade (`defaults → layer → chain →
    /// direct` against `defaults → chain → direct`,
    /// [`ParaProperties::with_layer_delta`]). `None` when the layer
    /// changes nothing (or there is none): lay out `para.props` as is.
    pub fn cell_props(
        &self,
        para: &Paragraph,
        style_defaults: &ParaProperties,
    ) -> Option<ParaProperties> {
        let layer = self
            .table_layer
            .filter(|l| l.para != ParaProperties::default())?;
        let plain = self.resolve(
            style_defaults,
            para.style_id.as_deref(),
            &para.direct_overrides,
        );
        let chain = self.chain(para.style_id.as_deref());
        let layered = ParaProperties::cascade(
            std::iter::once(style_defaults)
                .chain(std::iter::once(&layer.para))
                .chain(chain.iter().rev().map(|d| &d.para))
                .chain(std::iter::once(&para.direct_overrides)),
        );
        (plain != layered).then(|| para.props.clone().with_layer_delta(&plain, layered))
    }
}

/// Issue #29 — free-fn form of [`DocumentTree::resolve_style_run_cascade`]
/// for callers holding only the style table. Same rule as the para half
/// ([`StyleCascade::run`]); a sweep over many paragraphs builds one
/// [`StyleCascade`] instead.
pub fn resolve_run_cascade(
    styles: &std::collections::HashMap<String, ParagraphStyle>,
    run_defaults: &SpanStyle,
    style_id: Option<&str>,
) -> SpanStyle {
    StyleCascade::new(styles).run(run_defaults, style_id)
}

/// Sprint 12 (#11) — recompute the resolved `props` view on a single
/// paragraph from its `style_id` cascade ∪ `direct_overrides`.
/// `style_defaults` is the document's `<w:docDefaults>` snapshot
/// (sits at the bottom of every cascade). Free-fn form of
/// [`StyleCascade::recompute`]; a sweep builds one [`StyleCascade`].
pub fn recompute_paragraph_props(
    para: &mut Paragraph,
    styles: &std::collections::HashMap<String, ParagraphStyle>,
    style_defaults: &ParaProperties,
) {
    StyleCascade::new(styles).recompute(para, style_defaults);
}

/// Word-style default cell-edge stroke — single 0.5 pt black.
pub fn default_word_stroke() -> BorderStroke {
    BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: DEFAULT_BORDER_SIZE_EIGHTH_PT,
        color: Some([0, 0, 0, 255]),
        ..Default::default()
    }
}

/// All-edges Word default border set. Used for both cell-level and
/// table-level borders on engine-synthesised tables (`InsertTable` /
/// `InsertRow` / `InsertColumn`) so freshly inserted tables paint
/// without the user opening the borders picker first.
pub fn default_word_borders() -> CellBorders {
    let s = default_word_stroke();
    CellBorders {
        top: Some(s.clone()),
        left: Some(s.clone()),
        bottom: Some(s.clone()),
        right: Some(s.clone()),
        inside_h: Some(s.clone()),
        inside_v: Some(s),
        ..CellBorders::default()
    }
}

/// Construct a default table cell — one empty paragraph (so layout
/// has something to measure) + Word-default 0.5 pt single-line
/// borders on every edge. Without the placeholder paragraph cells
/// collapse to zero height; without the borders the table is
/// invisible until the user dresses it up.
///
/// Its paragraph skips every style cascade (a tree with no style table);
/// engine code takes [`DocumentTree::new_table_cell`] (issue #560).
pub fn default_table_cell() -> TableCell {
    table_cell_holding(Paragraph::default())
}

/// A table cell with Word's default borders holding `para`
/// ([`default_table_cell`], [`DocumentTree::new_table_cell`]).
fn table_cell_holding(para: Paragraph) -> TableCell {
    TableCell {
        props: CellProperties {
            borders: Some(default_word_borders()),
            ..CellProperties::default()
        },
        blocks: vec![Block::Paragraph(para)],
        source_markup: None,
    }
}

/// Continue a `block_at` walk from one `Block` through any remaining
/// `Cell + Block` step pairs.
fn block_at_descend<'a>(block: &'a Block, steps: &[PathStep]) -> Option<&'a Block> {
    if steps.is_empty() {
        return Some(block);
    }
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = steps[0] else {
        return None;
    };
    let cell = t.rows.get(row as usize)?.cells.get(col as usize)?;
    let PathStep::Block(n) = *steps.get(1)? else {
        return None;
    };
    let next = cell.blocks.get(n as usize)?;
    block_at_descend(next, &steps[2..])
}

/// Issue #72 (design review B6) / #551 — the first paragraph, in
/// document order, among `blocks` (the container `base` addresses: the
/// root for a body or story, a `Cell`-terminated path for a cell),
/// descending into a table's cells row by row, depth-first. The ONE
/// "first caret home" descent: the document's, a story's and a cell's
/// (`DocumentTree::cell_paragraph_bounds`) all go through it.
///
/// Issue #638 — like every other deep walk ([`visit_rendered_paragraphs`],
/// [`DocumentTree::range_targets`]) it skips a vertically merged
/// continuation cell, whose content is never laid out (a caret there is
/// drawn nowhere), and goes no deeper than [`MAX_TABLE_NESTING`]
/// tables ([`descends_into`]).
fn first_paragraph_in_blocks<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    base: &BlockPath,
) -> Option<BlockPath> {
    for (bi, b) in blocks.into_iter().enumerate() {
        let child = base.clone().push(PathStep::Block(bi as u32));
        match b {
            Block::Paragraph(_) => return Some(child),
            Block::Table(t) if descends_into(&child) => {
                if let Some(p) = first_cell_paragraph_path(t, &child) {
                    return Some(p);
                }
            }
            Block::Table(_) => {}
        }
    }
    None
}

/// Issue #638 — whether the caret-home descent enters the table at `path`:
/// its nesting level (the cells `path` goes through) is one the deep walks
/// visit (below [`MAX_TABLE_NESTING`]).
fn descends_into(path: &BlockPath) -> bool {
    let level = path
        .steps
        .iter()
        .filter(|s| matches!(s, PathStep::Cell { .. }))
        .count();
    (level as u32) < MAX_TABLE_NESTING
}

/// Tail twin of [`first_paragraph_in_blocks`].
fn last_paragraph_in_blocks<'a, I>(blocks: I, base: &BlockPath) -> Option<BlockPath>
where
    I: IntoIterator<Item = &'a Block>,
    I::IntoIter: DoubleEndedIterator + ExactSizeIterator,
{
    for (bi, b) in blocks.into_iter().enumerate().rev() {
        let child = base.clone().push(PathStep::Block(bi as u32));
        match b {
            Block::Paragraph(_) => return Some(child),
            Block::Table(t) if descends_into(&child) => {
                if let Some(p) = last_cell_paragraph_path(t, &child) {
                    return Some(p);
                }
            }
            Block::Table(_) => {}
        }
    }
    None
}

/// First cell paragraph inside `t` (path rooted at `base`, the table's
/// own path): each cell through [`first_paragraph_in_blocks`].
fn first_cell_paragraph_path(t: &Table, base: &BlockPath) -> Option<BlockPath> {
    for (ri, row) in t.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            if cell.props.v_merge == VMergeRole::Continue {
                continue;
            }
            let cell_base = base.clone().push(PathStep::Cell {
                row: ri as u32,
                col: ci as u32,
            });
            if let Some(p) = first_paragraph_in_blocks(&cell.blocks, &cell_base) {
                return Some(p);
            }
        }
    }
    None
}

/// Tail twin of [`first_cell_paragraph_path`].
fn last_cell_paragraph_path(t: &Table, base: &BlockPath) -> Option<BlockPath> {
    for (ri, row) in t.rows.iter().enumerate().rev() {
        for (ci, cell) in row.cells.iter().enumerate().rev() {
            if cell.props.v_merge == VMergeRole::Continue {
                continue;
            }
            let cell_base = base.clone().push(PathStep::Cell {
                row: ri as u32,
                col: ci as u32,
            });
            if let Some(p) = last_paragraph_in_blocks(&cell.blocks, &cell_base) {
                return Some(p);
            }
        }
    }
    None
}

/// Sprint 8 (UI Edition) / issue #717 — every RENDERED paragraph of
/// `blocks` (a body, a header / footer part, a note or text-box story), in
/// document order: top-level paragraphs and the paragraphs of table cells
/// at ANY nesting depth, through the one deep walk
/// [`visit_rendered_paragraphs`] (a vertically merged continuation cell
/// paints nothing and is skipped). The count helpers used a one-cell-level
/// walk that dropped every paragraph of a nested table — a picture there
/// got no image rect, its words no count.
fn walk_paragraphs<'a, F: FnMut(&'a Paragraph)>(
    blocks: impl IntoIterator<Item = &'a Block>,
    f: &mut F,
) {
    visit_rendered_paragraphs(blocks, &mut Vec::new(), 0, &mut |_, p| f(p));
}

/// What `block` adds to [`DocumentTree::count_framed_objects`].
fn framed_objects_in(block: &Block) -> u32 {
    fn count(p: &Paragraph, n: &mut u32) {
        for io in &p.inline_objects {
            if io.kind.has_frame() {
                *n = n.saturating_add(1);
            }
            if let InlineKind::TextBox { story, .. } = &io.kind {
                walk_paragraphs(&story.body, &mut |sp: &Paragraph| count(sp, n));
            }
        }
    }
    let mut n = 0;
    walk_paragraphs([block], &mut |p| count(p, &mut n));
    n
}

/// `p` as new content, without the section break that hangs on its mark: that
/// one goes along on purpose only ([`section_copy`]).
fn strip_section_marker(mut p: Paragraph) -> Paragraph {
    p.section_end = None;
    /* Issues #120 / #199 / #106 — nor the markup of its source, its identity
    (`w14:paraId`) and rsids: a pasted copy is a new paragraph. Of all that
    only its content controls (issue #1088) and the small texts over its words
    (issue #1189) go along. */
    control_copy::keep_controls(&mut p);
    /* Issue #262 — nor a tracked change on the source paragraph's mark. */
    p.mark_revisions.clear();
    p
}

/// Splice a U+FFFC anchor + its [`InlineObject`] into `para` at byte
/// `offset` (clamped to the text length), shifting every overlay at or
/// past the anchor by the sentinel's 3 bytes. Shared by inline images
/// (Phase 7) and note references (issue #80).
fn splice_inline_object(para: &mut Paragraph, offset: u32, kind: InlineKind) -> TextEdit {
    const SENTINEL: &str = "\u{FFFC}";
    let sentinel_len = SENTINEL.len() as u32;
    /* Issue #115 — the crate's single offset policy (module docs);
    issues #250 / #252 — the splice remaps the source markup and returns
    the record the caller feeds to `remap_text_edit`. */
    let edit = para.splice_text(offset, 0, SENTINEL);
    let off = edit.at;
    for s in &mut para.spans {
        if s.start >= off {
            s.start += sentinel_len;
        }
        if s.end >= off {
            s.end += sentinel_len;
        }
    }
    for io in &mut para.inline_objects {
        if io.at >= off {
            io.at += sentinel_len;
        }
    }
    /* Issue #1007 — a link or a field that ends where the object goes in does
    not take it in, like typed text ([`DocumentTree::insert_text`]): a
    field's result is replaced as a whole, and the object would go with it. */
    for h in &mut para.hyperlinks {
        if h.start >= off {
            h.start += sentinel_len;
            h.end += sentinel_len;
        } else if h.end > off {
            h.end += sentinel_len;
        }
    }
    /* Issue #283 — the one revision range rule: an object inserted at a
    revision's end stays outside it (it is not part of that change). */
    para.shift_revisions(edit);
    para.make_room_in_fields(off, sentinel_len);
    para.inline_objects.push(InlineObject {
        at: off,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    crate::sort::by_key(&mut para.inline_objects, |i| i.at);
    para.dirty = true;
    edit
}

/// Issue #80 — collect every note reference inside `block` (cells
/// depth-first) in source order, stamped with the TOP-LEVEL block index
/// `top` so numbering can resolve the owning section.
/// Issue #278 — the note references inside a free-standing block list (a
/// text-box story, a note body, a header part), in story order, tagged
/// `container` and hosted by top-level block 0. Layout uses it to carry
/// a text box's references on its sentinel glyph. Issue #857 — without
/// the ones `hidden` hides.
pub fn note_references_in_blocks(
    blocks: &[Block],
    container: NoteContainer,
    hidden: HiddenText<'_>,
) -> Vec<NoteReference> {
    let mut out = Vec::new();
    for b in blocks {
        walk_block_note_refs(b, 0, container, Some(hidden), &mut out);
    }
    out
}

/// A header / footer part some page shows
/// ([`DocumentTree::painted_hf_parts`]).
pub(crate) struct PaintedPart<'a> {
    pub(crate) header: bool,
    pub(crate) rid: &'a str,
    /// The first block of the first section that shows it.
    pub(crate) at: u32,
    pub(crate) blocks: &'a [Block],
}

/// Issue #278 — the header / footer roles a section's pages paint, in
/// the order its pages show them: `first` (under `titlePg`) on page 1,
/// then `default` on odd pages and `even` (under `evenAndOddHeaders`) on
/// even ones — `even` comes before `default` exactly when page 1 is the
/// title page.
fn painted_hf_roles(title_pg: bool, even_and_odd: bool) -> Vec<HeaderFooterRole> {
    let mut roles = Vec::with_capacity(3);
    if title_pg {
        roles.push(HeaderFooterRole::First);
        if even_and_odd {
            roles.push(HeaderFooterRole::Even);
        }
        roles.push(HeaderFooterRole::Default);
    } else {
        roles.push(HeaderFooterRole::Default);
        if even_and_odd {
            roles.push(HeaderFooterRole::Even);
        }
    }
    roles
}

/// Issue #80 / #278 — append the note references in `block` (hosted by
/// top-level block `top`, sitting in `container`) in document order:
/// a paragraph's inline objects by anchor offset — a text box's story
/// is walked at its anchor's position — and a table's cells row-major,
/// depth-first. Recursion follows the model's own nesting (cells in
/// cells, boxes in boxes), which the reader bounds. What `hidden` hides is
/// left out (issue #857; `None`: nothing).
fn walk_block_note_refs(
    block: &Block,
    top: u32,
    container: NoteContainer,
    hidden: Option<HiddenText<'_>>,
    out: &mut Vec<NoteReference>,
) {
    match block {
        Block::Paragraph(p) => {
            if p.inline_objects.is_empty() {
                return;
            }
            let gone = hidden.map(|h| h.ranges(p)).unwrap_or_default();
            let mut objs: Vec<&InlineObject> = p
                .inline_objects
                .iter()
                .filter(|o| !gone.iter().any(|&(lo, hi)| (lo..hi).contains(&o.at)))
                .collect();
            crate::sort::by_key(&mut objs, |o| o.at);
            for obj in objs {
                let (anchor, custom_mark) = match &obj.kind {
                    InlineKind::FootnoteRef {
                        id,
                        custom_mark_follows,
                    } => (
                        NoteAnchor {
                            kind: NoteKind::Footnote,
                            id: *id,
                        },
                        *custom_mark_follows,
                    ),
                    InlineKind::EndnoteRef {
                        id,
                        custom_mark_follows,
                    } => (
                        NoteAnchor {
                            kind: NoteKind::Endnote,
                            id: *id,
                        },
                        *custom_mark_follows,
                    ),
                    InlineKind::TextBox { story, .. } => {
                        let inner = match container {
                            NoteContainer::Body | NoteContainer::TableCell => {
                                NoteContainer::TextBox
                            }
                            other => other,
                        };
                        for b in &story.body {
                            walk_block_note_refs(b, top, inner, hidden, out);
                        }
                        continue;
                    }
                    InlineKind::Image { .. }
                    | InlineKind::NoteSelfRef { .. }
                    | InlineKind::Symbol { .. }
                    | InlineKind::FormField { .. }
                    | InlineKind::PositionalTab { .. }
                    | InlineKind::Math { .. }
                    | InlineKind::Watermark(_)
                    | InlineKind::HorizontalLine(_) => continue,
                };
                out.push(NoteReference {
                    top_block: top,
                    anchor,
                    custom_mark,
                    container,
                });
            }
        }
        Block::Table(t) => {
            let inner = match container {
                NoteContainer::Body => NoteContainer::TableCell,
                other => other,
            };
            let layers = hidden.and_then(|h| h.table_layers(t));
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    let layer = layers.as_ref().and_then(|f| f.layer(r, c));
                    let hidden = hidden.map(|h| h.in_table_cell(layer));
                    for b in &cell.blocks {
                        walk_block_note_refs(b, top, inner, hidden, out);
                    }
                }
            }
        }
    }
}

/// Issue #72 — header/footer parts, notes and text boxes are body-shaped
/// block lists but are NOT the body: a `section_end` marker inside one would
/// corrupt `effective_sections` the moment the part round-trips through a
/// story tree. Every write into a story funnels through this strip. Issue
/// #368 — ONLY the section marker goes: the blocks are the story's own, so
/// their tracked paragraph marks, content-control envelopes and source
/// markup stay (they used to go with [`strip_section_marker`], the
/// clipboard's rule, on every keystroke in a header).
fn strip_section_markers(mut blocks: Vec<Block>) -> Vec<Block> {
    for b in &mut blocks {
        if let Block::Paragraph(p) = b {
            p.section_end = None;
        }
    }
    blocks
}

/// Issue #83 — [`mutate_paragraph_in_top`] for a paragraph that keeps its
/// passthrough capture (`dirty` / `source_xml` untouched), and so do the
/// tables around it (issue #162): the only caller is a text-box story edit,
/// whose writer path splices the regenerated container into the host bytes.
fn mutate_paragraph_keep_source<F>(top: &mut Vector<Block>, path: &BlockPath, f: F) -> Option<()>
where
    F: FnOnce(&mut Paragraph),
{
    let (PathStep::Block(n), mut steps) = path.steps.split_first()? else {
        return None;
    };
    let mut block = top.get_mut(*n as usize)?;
    while let [PathStep::Cell { row, col }, PathStep::Block(n), rest @ ..] = steps {
        let Block::Table(t) = block else {
            return None;
        };
        let cell = t
            .rows
            .get_mut(*row as usize)?
            .cells
            .get_mut(*col as usize)?;
        block = cell.blocks.get_mut(*n as usize)?;
        steps = rest;
    }
    match block {
        Block::Paragraph(p) if steps.is_empty() => f(p),
        _ => return None,
    }
    Some(())
}

/// Issue #812 — run `f` on the float anchor of `io` (`false` for an inline
/// object); answers whether it changed it.
fn edit_anchor(io: &mut InlineObject, f: impl FnOnce(&mut FloatAnchor)) -> bool {
    let Some(anchor) = io.anchor.as_mut() else {
        return false;
    };
    let before = anchor.clone();
    f(anchor);
    *anchor != before
}

/// Mutate the paragraph addressed by `path` in `top` (the
/// `im::Vector` top-level container). `f` runs against the paragraph in
/// place; `im` clones what an older tree still shares first, so the
/// structural-sharing invariant holds. Returns `Some(())` on success.
fn mutate_paragraph_in_top<F>(top: &mut Vector<Block>, path: &BlockPath, f: F) -> Option<()>
where
    F: FnOnce(&mut Paragraph),
{
    let first = path.steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    /* Edited in place: a tree nobody else holds is not cloned again, so a
    command over every cell of a table clones the table once. */
    let block = top.get_mut(n)?;
    if path.steps.len() == 1 {
        let Block::Paragraph(p) = block else {
            return None;
        };
        f(p);
        p.dirty = true;
        p.source_xml = None;
        return Some(());
    }
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[1] else {
        return None;
    };
    let row_box = t.rows.get_mut(row as usize)?;
    let cell = row_box.cells.get_mut(col as usize)?;
    mutate_paragraph_in_vec(&mut cell.blocks, &path.steps[2..], f)?;
    /* A mutation inside a cell dirties the containing table so the
    writer regenerates it (PR 3 passthrough invariant). */
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

#[allow(clippy::ptr_arg)]
fn mutate_paragraph_in_vec<F>(blocks: &mut Vec<Block>, steps: &[PathStep], f: F) -> Option<()>
where
    F: FnOnce(&mut Paragraph),
{
    let first = steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    let block = blocks.get_mut(n)?;
    if steps.len() == 1 {
        let Block::Paragraph(p) = block else {
            return None;
        };
        f(p);
        p.dirty = true;
        p.source_xml = None;
        return Some(());
    }
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = steps[1] else {
        return None;
    };
    let row_box = t.rows.get_mut(row as usize)?;
    let cell = row_box.cells.get_mut(col as usize)?;
    mutate_paragraph_in_vec(&mut cell.blocks, &steps[2..], f)?;
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

/// Replace the block at `path` with `replacement` in `top`. Used by
/// `split_paragraph` etc. to splice freshly built paragraphs into the
/// container structurally.
fn replace_block_in_top(
    top: &mut Vector<Block>,
    path: &BlockPath,
    replacement: Block,
) -> Option<()> {
    let first = path.steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if path.steps.len() == 1 {
        /* Issue #116 — `im::Vector::set` panics (via `index_mut`) on an
        out-of-range index; a stale wire path must be a no-op instead. */
        if n >= top.len() {
            return None;
        }
        top.set(n, replacement);
        return Some(());
    }
    let mut block = top.get(n)?.clone();
    let Block::Table(ref mut t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    replace_block_in_vec(&mut cell.blocks, &path.steps[2..], replacement)?;
    t.dirty = true;
    t.source_xml = None;
    top.set(n, block);
    Some(())
}

#[allow(clippy::ptr_arg)]
fn replace_block_in_vec(
    blocks: &mut Vec<Block>,
    steps: &[PathStep],
    replacement: Block,
) -> Option<()> {
    let first = steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if steps.len() == 1 {
        if n >= blocks.len() {
            return None;
        }
        blocks[n] = replacement;
        return Some(());
    }
    let block = blocks.get_mut(n)?;
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    replace_block_in_vec(&mut cell.blocks, &steps[2..], replacement)?;
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

/// Put `with` in the place of the block at `path`: a table on the way is
/// copied once, however many blocks there are.
fn splice_block_in_top(top: &mut Vector<Block>, path: &BlockPath, with: Vec<Block>) -> Option<()> {
    let (PathStep::Block(n), inner) = path.steps.split_first()? else {
        return None;
    };
    let n = *n as usize;
    let here = top.get(n)?;
    if inner.is_empty() {
        top.splice(n..=n, with);
        return Some(());
    }
    let mut table = here.clone();
    splice_block_in_table(&mut table, inner, with)?;
    top.set(n, table);
    Some(())
}

/// [`splice_block_in_top`] below the table `steps` lead through.
fn splice_block_in_table(table: &mut Block, steps: &[PathStep], with: Vec<Block>) -> Option<()> {
    let [PathStep::Cell { row, col }, PathStep::Block(n), inner @ ..] = steps else {
        return None;
    };
    let Block::Table(t) = table else {
        return None;
    };
    let cell = t
        .rows
        .get_mut(*row as usize)?
        .cells
        .get_mut(*col as usize)?;
    let n = *n as usize;
    let here = cell.blocks.get_mut(n)?;
    if inner.is_empty() {
        cell.blocks.splice(n..=n, with);
    } else {
        splice_block_in_table(here, inner, with)?;
    }
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

/// Insert `inserted` immediately after `path` in its parent container.
fn insert_block_after_path_in_top(
    top: &mut Vector<Block>,
    path: &BlockPath,
    inserted: Block,
) -> Option<()> {
    let first = path.steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if path.steps.len() == 1 {
        if n >= top.len() {
            top.push_back(inserted);
        } else {
            top.insert(n + 1, inserted);
        }
        return Some(());
    }
    let mut block = top.get(n)?.clone();
    let Block::Table(ref mut t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    insert_block_after_path_in_vec(&mut cell.blocks, &path.steps[2..], inserted)?;
    t.dirty = true;
    t.source_xml = None;
    top.set(n, block);
    Some(())
}

fn insert_block_after_path_in_vec(
    blocks: &mut Vec<Block>,
    steps: &[PathStep],
    inserted: Block,
) -> Option<()> {
    let first = steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if steps.len() == 1 {
        let at = (n + 1).min(blocks.len());
        blocks.insert(at, inserted);
        return Some(());
    }
    let block = blocks.get_mut(n)?;
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    insert_block_after_path_in_vec(&mut cell.blocks, &steps[2..], inserted)?;
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

/// Issue #563 — the two block-list shapes a block is inserted into: the
/// tree's root `im::Vector` and a table cell's `Vec`.
trait BlockList {
    fn block_count(&self) -> usize;
    fn block(&self, i: usize) -> Option<&Block>;
    fn insert_block(&mut self, i: usize, block: Block);
}

impl BlockList for Vector<Block> {
    fn block_count(&self) -> usize {
        self.len()
    }
    fn block(&self, i: usize) -> Option<&Block> {
        self.get(i)
    }
    fn insert_block(&mut self, i: usize, block: Block) {
        self.insert(i, block);
    }
}

impl BlockList for Vec<Block> {
    fn block_count(&self) -> usize {
        self.len()
    }
    fn block(&self, i: usize) -> Option<&Block> {
        self.get(i)
    }
    fn insert_block(&mut self, i: usize, block: Block) {
        self.insert(i, block);
    }
}

/// Issue #562 / #563 — the block `steps` (relative to the top-level block
/// `block`, whose own step is already consumed) addresses, at any depth,
/// for mutation. Every table on the way is marked dirty so the writer
/// regenerates it (the PR 3 passthrough invariant).
fn block_in_block_mut<'a>(block: &'a mut Block, steps: &[PathStep]) -> Option<&'a mut Block> {
    match steps {
        [] => Some(block),
        [PathStep::Cell { row, col }, PathStep::Block(n), rest @ ..] => {
            let Block::Table(t) = block else {
                return None;
            };
            let cell = t
                .rows
                .get_mut(*row as usize)?
                .cells
                .get_mut(*col as usize)?;
            let found = block_in_block_mut(cell.blocks.get_mut(*n as usize)?, rest)?;
            t.dirty = true;
            t.source_xml = None;
            Some(found)
        }
        _ => None,
    }
}

/// Issue #562 — run `f` on the block `path` addresses in `top`, at any
/// depth; the top-level block is cloned and spliced back (structural
/// sharing), every table on the way dirtied. `None` — and `top` untouched
/// — when the path addresses no block or `f` declines.
fn mutate_block_in_top<R>(
    top: &mut Vector<Block>,
    path: &BlockPath,
    f: impl FnOnce(&mut Block) -> Option<R>,
) -> Option<R> {
    let (PathStep::Block(n), rest) = path.steps.split_first()? else {
        return None;
    };
    let n = *n as usize;
    let mut block = top.get(n)?.clone();
    let out = f(block_in_block_mut(&mut block, rest)?)?;
    top.set(n, block);
    Some(out)
}

/// Issue #563 — run `f` on the block list of the table cell the container
/// steps `container` lead into (`[Block(t), Cell { r, c }]`, at any depth),
/// cloning and splicing the top-level block back like
/// [`mutate_block_in_top`]; every table on the way, the cell's own
/// included, is dirtied. `None` when `container` addresses no cell.
fn mutate_cell_blocks_in_top<R>(
    top: &mut Vector<Block>,
    container: &[PathStep],
    f: impl FnOnce(&mut Vec<Block>) -> R,
) -> Option<R> {
    let (PathStep::Cell { row, col }, table) = container.split_last()? else {
        return None;
    };
    let table = BlockPath {
        steps: table.to_vec(),
    };
    mutate_block_in_top(top, &table, |block| {
        let t = block.as_table_mut()?;
        let cell = t
            .rows
            .get_mut(*row as usize)?
            .cells
            .get_mut(*col as usize)?;
        let out = f(&mut cell.blocks);
        t.dirty = true;
        t.source_xml = None;
        Some(out)
    })
}

/// Resolve `path`'s parent container into an owned snapshot (the body's
/// blocks are shared with it, a cell's cloned). Used by range methods
/// that need to walk the paragraphs between two same-container
/// endpoints; structural sharing is preserved by mutating through
/// the dedicated splice helpers above (`replace_block_in_*`,
/// `insert_block_after_path_in_*`), not by writing this snapshot
/// back.
pub fn parent_container_snapshot(doc: &DocumentTree, path: &BlockPath) -> Option<Vector<Block>> {
    if path.steps.len() == 1 {
        return Some(doc.blocks.clone());
    }
    if path.steps.len() < 3 {
        return None;
    }
    let n = path.steps.len();
    let grandparent = BlockPath {
        steps: path.steps[..n - 2].to_vec(),
    };
    let block = doc.block_at(&grandparent)?;
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[n - 2] else {
        return None;
    };
    let cell = t.rows.get(row as usize)?.cells.get(col as usize)?;
    Some(cell.blocks.iter().cloned().collect())
}

/// Issue #422 — [`parent_container_snapshot`]'s length, without the clone:
/// how many blocks the container `path`'s last step indexes into holds
/// (the top-level sequence, or a table cell's blocks). `None` when the
/// path does not resolve to a container.
pub fn parent_container_len(doc: &DocumentTree, path: &BlockPath) -> Option<usize> {
    if path.steps.len() == 1 {
        return Some(doc.blocks.len());
    }
    if path.steps.len() < 3 {
        return None;
    }
    let n = path.steps.len();
    let grandparent = BlockPath {
        steps: path.steps[..n - 2].to_vec(),
    };
    let Block::Table(t) = doc.block_at(&grandparent)? else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[n - 2] else {
        return None;
    };
    Some(
        t.rows
            .get(row as usize)?
            .cells
            .get(col as usize)?
            .blocks
            .len(),
    )
}

/// Issues #374 / #422 — the sibling indices `from..to` (`to` exclusive,
/// widened so `last + 1` never overflows) clipped to the `len` blocks that
/// exist. Block indices arrive off the wire: a fuzz-generated range edit
/// with an end index near `u32::MAX` used to loop over four billion missing
/// siblings (#374: 88 s for one `SetLineSpacing`, over ten minutes for the
/// reported sequence), and a missing index addresses nothing, so the
/// clipped loop visits exactly the blocks the unclipped one found. Every
/// loop over a span of sibling indices ([`DocumentTree::range_targets`],
/// the linear `delete_range`)
/// iterates this range, so its length — never more than `len` — is the
/// loop's whole work.
pub(crate) fn existing_siblings(len: usize, from: u32, to: u64) -> std::ops::Range<u32> {
    let stop = to.min(len as u64) as u32;
    from.min(stop)..stop
}

/// Same parent container? Two paragraph paths share a container
/// when every step but the last is identical.
pub fn same_parent(a: &BlockPath, b: &BlockPath) -> bool {
    a.steps.len() == b.steps.len() && a.parent() == b.parent()
}

/// Path with its last `Block` step's index bumped by 1. Used by
/// `split_paragraph` etc. to compute the path of the inserted
/// sibling.
pub fn bump_last_block_index(path: &BlockPath) -> BlockPath {
    let mut steps = path.steps.clone();
    if let Some(PathStep::Block(n)) = steps.last_mut() {
        *n += 1;
    }
    BlockPath { steps }
}

/// Order two positions in document order. The first returned position
/// is always `<=` the second when compared by `(path, offset)`.
pub fn order_positions(a: LogicalPos, b: LogicalPos) -> (LogicalPos, LogicalPos) {
    use core::cmp::Ordering;
    let ord = a.path.cmp_doc_order(&b.path);
    let swap = match ord {
        Ordering::Less => false,
        Ordering::Greater => true,
        Ordering::Equal => a.offset > b.offset,
    };
    if swap { (b, a) } else { (a, b) }
}

/// Issue #509 — visit every paragraph of `blocks` in the document order
/// list numbering runs in: top-level paragraphs and, depth first, the
/// paragraphs of every table cell (nested tables included, bounded by
/// [`MAX_TABLE_NESTING`]); a vertically merged continuation cell
/// is skipped — its content is ignored at render time. `f` gets the
/// paragraph's full path. [`rendered_paragraphs_mut`] is the mutable twin;
/// both must enumerate identically.
fn visit_rendered_paragraphs<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    steps: &mut Vec<PathStep>,
    depth: u32,
    f: &mut impl FnMut(&[PathStep], &'a Paragraph),
) {
    for (bi, block) in blocks.into_iter().enumerate() {
        steps.push(PathStep::Block(bi as u32));
        match block {
            Block::Paragraph(p) => f(steps, p),
            Block::Table(t) if depth < MAX_TABLE_NESTING => {
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, cell) in row.cells.iter().enumerate() {
                        if cell.props.v_merge == VMergeRole::Continue {
                            continue;
                        }
                        steps.push(PathStep::Cell {
                            row: ri as u32,
                            col: ci as u32,
                        });
                        visit_rendered_paragraphs(cell.blocks.iter(), steps, depth + 1, f);
                        steps.pop();
                    }
                }
            }
            Block::Table(_) => {}
        }
        steps.pop();
    }
}

/// Issue #509 — does any paragraph [`visit_rendered_paragraphs`] would
/// visit carry a list binding? Stops at the first one.
fn has_rendered_list_paragraph<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    depth: u32,
) -> bool {
    blocks.into_iter().any(|block| match block {
        /* Issue #982 — or one that still shows the number of the list it
        just left, the last item of the document's only list. */
        Block::Paragraph(p) => {
            p.list_item.is_some() || p.resolved_marker.is_some() || p.resolved_list_indent.is_some()
        }
        Block::Table(t) if depth < MAX_TABLE_NESTING => t
            .rows
            .iter()
            .flat_map(|row| row.cells.iter())
            .filter(|cell| cell.props.v_merge != VMergeRole::Continue)
            .any(|cell| has_rendered_list_paragraph(cell.blocks.iter(), depth + 1)),
        Block::Table(_) => false,
    })
}

/// Issue #509 — [`visit_rendered_paragraphs`]' enumeration as mutable
/// references: what `numbering::resolve_markers_in_place` stamps. Public
/// so the `.docx` reader numbers a cell's list the same way.
pub fn rendered_paragraphs_mut<'a>(
    blocks: impl IntoIterator<Item = &'a mut Block>,
) -> Vec<&'a mut Paragraph> {
    fn push<'a>(block: &'a mut Block, depth: u32, out: &mut Vec<&'a mut Paragraph>) {
        match block {
            Block::Paragraph(p) => out.push(p),
            Block::Table(t) if depth < MAX_TABLE_NESTING => {
                for row in t.rows.iter_mut() {
                    for cell in row.cells.iter_mut() {
                        if cell.props.v_merge == VMergeRole::Continue {
                            continue;
                        }
                        for inner in cell.blocks.iter_mut() {
                            push(inner, depth + 1, out);
                        }
                    }
                }
            }
            Block::Table(_) => {}
        }
    }
    let mut out = Vec::new();
    for block in blocks {
        push(block, 0, &mut out);
    }
    out
}

/// Issue #509 — one paragraph a logical range reaches, with the bytes of
/// it the range covers. Produced by [`DocumentTree::range_targets`] /
/// [`DocumentTree::cell_rect_targets`]; every character- and
/// paragraph-formatting command that acts on a RANGE resolves it to these
/// first, so a range that crosses cells, rows, a body → table boundary or
/// a nested table reaches EVERY paragraph in it (the old same-parent
/// loops formatted the first paragraph only once the two ends had
/// different parents).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeTarget {
    pub path: BlockPath,
    /// First covered byte (the range start's offset in the first
    /// paragraph, else 0).
    pub lo: u32,
    /// One past the last covered byte (the range end's offset in the last
    /// paragraph, else the paragraph's length).
    pub hi: u32,
    /// The paragraph MARK is covered: the range runs past the
    /// paragraph's end into what follows (every paragraph but the last
    /// one of a linear range), or the selection includes the last
    /// paragraph's mark too ([`DocumentTree::range_targets_with_end_mark`]:
    /// Select All, a triple-click paragraph selection) and reaches its
    /// end, or the paragraph sits in a selected cell rectangle (Word
    /// selects every end-of-cell mark with the cells). Character
    /// formatting patches the mark as well (`Paragraph::mark_style`,
    /// issue #489): the mark's face sizes the paragraph's LAST line
    /// (`mark_line_metrics`) and types into the paragraph once it is
    /// empty (issue #293). A range that stops at the last character
    /// without crossing the mark leaves it alone. The mark is still never
    /// folded into the runs (issue #369) — a reader samples it only for a
    /// paragraph with no text.
    pub mark: bool,
}

/// Collect the paragraphs of one block that fall inside `[start, end]`.
/// `steps` is the block's path, extended in place and restored on return.
/// Returns `false` once the walk has passed `end` (stop).
fn collect_range_block(
    block: &Block,
    steps: &mut Vec<PathStep>,
    depth: u32,
    (start, end): (&LogicalPos, &LogicalPos),
    end_mark: bool,
    out: &mut Vec<RangeTarget>,
) -> bool {
    use core::cmp::Ordering;
    match block {
        Block::Paragraph(p) => {
            if cmp_steps_doc_order(steps, &start.path.steps) == Ordering::Less {
                return true;
            }
            if cmp_steps_doc_order(steps, &end.path.steps) == Ordering::Greater {
                return false;
            }
            let len = p.text.len() as u32;
            let is_start = steps.as_slice() == start.path.steps.as_slice();
            let is_end = steps.as_slice() == end.path.steps.as_slice();
            let hi = if is_end { end.offset.min(len) } else { len };
            out.push(RangeTarget {
                path: BlockPath {
                    steps: steps.clone(),
                },
                lo: if is_start { start.offset.min(len) } else { 0 },
                hi,
                /* Issue #489 — the range crosses this mark, or the
                selection includes the last one and reaches it. */
                mark: !is_end || (end_mark && hi == len),
            });
            !is_end
        }
        Block::Table(t) if depth < MAX_TABLE_NESTING => {
            for (ri, row) in t.rows.iter().enumerate() {
                for (ci, cell) in row.cells.iter().enumerate() {
                    if cell.props.v_merge == VMergeRole::Continue {
                        continue;
                    }
                    steps.push(PathStep::Cell {
                        row: ri as u32,
                        col: ci as u32,
                    });
                    for (bi, inner) in cell.blocks.iter().enumerate() {
                        steps.push(PathStep::Block(bi as u32));
                        let keep_going = collect_range_block(
                            inner,
                            steps,
                            depth + 1,
                            (start, end),
                            end_mark,
                            out,
                        );
                        steps.pop();
                        if !keep_going {
                            steps.pop();
                            return false;
                        }
                    }
                    steps.pop();
                }
            }
            true
        }
        Block::Table(_) => true,
    }
}

/// Every paragraph under `blocks` (nested tables included), WHOLE, with
/// the mark covered (issue #489: a cell selection includes every
/// paragraph mark and end-of-cell mark in it): the shape a cell-rectangle
/// selection formats.
fn collect_whole_paragraphs(
    blocks: &[Block],
    steps: &mut Vec<PathStep>,
    depth: u32,
    out: &mut Vec<RangeTarget>,
) {
    for (bi, block) in blocks.iter().enumerate() {
        steps.push(PathStep::Block(bi as u32));
        match block {
            Block::Paragraph(p) => out.push(RangeTarget {
                path: BlockPath {
                    steps: steps.clone(),
                },
                lo: 0,
                hi: p.text.len() as u32,
                mark: true,
            }),
            Block::Table(t) if depth < MAX_TABLE_NESTING => {
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, cell) in row.cells.iter().enumerate() {
                        if cell.props.v_merge == VMergeRole::Continue {
                            continue;
                        }
                        steps.push(PathStep::Cell {
                            row: ri as u32,
                            col: ci as u32,
                        });
                        collect_whole_paragraphs(&cell.blocks, steps, depth + 1, out);
                        steps.pop();
                    }
                }
            }
            Block::Table(_) => {}
        }
        steps.pop();
    }
}

impl DocumentTree {
    /// Issue #509 — every paragraph the logical range between `a` and `b`
    /// reaches, in document order, at any nesting depth: the paragraphs
    /// of a table the range crosses (cells row by row, vertically merged
    /// continuation cells skipped — their content is ignored at render
    /// time), nested tables included. The first paragraph is covered from
    /// the start's offset, the last up to the end's, every other one
    /// whole. Endpoints are ordered first; an endpoint that does not
    /// address a paragraph reaches whatever follows / precedes it in
    /// document order. Bounded by [`MAX_TABLE_NESTING`].
    ///
    /// Issue #489 — every paragraph the range runs PAST has its mark
    /// covered ([`RangeTarget::mark`]); the last one's is not (the range
    /// stops before it). [`Self::range_targets_with_end_mark`] is the
    /// same walk for a selection that includes that mark too.
    pub fn range_targets(&self, a: &LogicalPos, b: &LogicalPos) -> Vec<RangeTarget> {
        self.range_targets_with_end_mark(a, b, false)
    }

    /// Issue #489 — [`Self::range_targets`], with `end_mark` saying
    /// whether the selection also includes the paragraph mark of its LAST
    /// paragraph: Word's Select All and triple-click paragraph selection
    /// select the pilcrow (there is no caret position after it here, so
    /// the selection's shape cannot say so — the caller knows how it was
    /// made). The mark is covered only when the range reaches the end of
    /// that paragraph's text.
    pub fn range_targets_with_end_mark(
        &self,
        a: &LogicalPos,
        b: &LogicalPos,
        end_mark: bool,
    ) -> Vec<RangeTarget> {
        let (start, end) = order_positions(a.clone(), b.clone());
        let (Some(PathStep::Block(first)), Some(PathStep::Block(last))) = (
            start.path.steps.first().copied(),
            end.path.steps.first().copied(),
        ) else {
            return Vec::new();
        };
        /* The indices come off the wire (#422 / #374): clip to the blocks
        that exist instead of iterating up to a billion missing ones. */
        let mut out = Vec::new();
        let mut steps = Vec::new();
        for i in existing_siblings(self.blocks.len(), first, u64::from(last) + 1) {
            let Some(block) = self.blocks.get(i as usize) else {
                break;
            };
            steps.push(PathStep::Block(i));
            let keep_going =
                collect_range_block(block, &mut steps, 0, (&start, &end), end_mark, &mut out);
            steps.pop();
            if !keep_going {
                break;
            }
        }
        out
    }

    /// The paths of [`Self::range_targets`] — what the paragraph-level
    /// range commands (alignment, indent, list, style, borders, …) act on.
    /// Every paragraph the range reaches: a caller that acts on a SELECTION
    /// first leaves out what it does not hold ([`Self::paragraph_targets`]).
    pub fn range_paragraph_paths(&self, a: &LogicalPos, b: &LogicalPos) -> Vec<BlockPath> {
        self.range_targets(a, b)
            .into_iter()
            .map(|t| t.path)
            .collect()
    }

    /// Issue #901 — the targets of a selection a PARAGRAPH tool (alignment,
    /// indents, spacing, a list, a style …) acts on and reads: all of them
    /// but a last paragraph the selection merely ends at the start of. A
    /// paragraph's formatting belongs to its mark, and such a selection holds
    /// neither that mark nor anything a reader sees of the paragraph:
    /// Shift+Down over one line selects ONE paragraph. A bare caret's
    /// paragraph stays, and so does the empty last cell of rows selected from
    /// outside the table (issue #615 made the selection end there because it
    /// holds the whole row).
    pub fn paragraph_targets<'t>(&self, targets: &'t [RangeTarget]) -> &'t [RangeTarget] {
        let [first, .., last] = targets else {
            return targets;
        };
        let container = last.path.steps.split_last().map_or(&[][..], |(_, up)| up);
        let ends_at_start = !last.mark
            && first.path.steps.starts_with(container)
            && self.paragraph_at_path(&last.path).is_some_and(|p| {
                let shown = self.hidden_on_screen().visible_at(self, &last.path, p);
                shown.at_start(last.hi)
            });
        &targets[..targets.len() - usize::from(ends_at_start)]
    }

    /// Issue #783 — the ONE mutation behind every paragraph-level range
    /// command (alignment, direction, indent, tab stops, line spacing,
    /// shading, borders, paragraph style): run `f` on each paragraph the
    /// range `[start, end)` reaches ([`Self::range_paragraph_paths`]) and
    /// keep only what it CHANGED ([`mutate_format_in_top`]). `None` when no
    /// paragraph changed — the command answers without an undo step, so
    /// the redo branch, the document revision and every paragraph's source
    /// bytes stay as they were.
    fn try_format_range_paragraphs(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        mut f: impl FnMut(&mut Paragraph),
    ) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        let paths = self.range_paragraph_paths(&start, &end);
        let mut blocks = self.blocks.clone();
        mutate_format_in_top(&mut blocks, &paths, |_, para| f(para))
            .then(|| self.with_blocks(blocks))
    }

    /// Issue #509 — the paragraphs of the cell rectangle
    /// `rows.0..=rows.1` x `cols.0..=cols.1` of the table at `table`
    /// (issue #484 — GRID columns, the `TABLE_CELLS` selection's
    /// convention: every cell whose span reaches into the columns),
    /// WHOLE and with their marks covered (issue #489: every one, text or
    /// not): a `TABLE_CELLS` selection formats every paragraph of every
    /// selected cell, nested tables included. Empty when `table`
    /// addresses no table.
    pub fn cell_rect_targets(
        &self,
        table: &BlockPath,
        rows: (u32, u32),
        cols: (u32, u32),
    ) -> Vec<RangeTarget> {
        let Some(t) = self.table_at_path(table) else {
            return Vec::new();
        };
        let depth = (table.steps.len() / 2) as u32;
        let mut out = Vec::new();
        let mut steps = table.steps.clone();
        for (ri, row) in t.rows.iter().enumerate() {
            if (ri as u32) < rows.0 || (ri as u32) > rows.1 {
                continue;
            }
            for (ci, start, span) in row_extents(row) {
                let cell = &row.cells[ci];
                let (first, last) = (start as u32, (start + span - 1) as u32);
                if last < cols.0 || first > cols.1 || cell.props.v_merge == VMergeRole::Continue {
                    continue;
                }
                steps.push(PathStep::Cell {
                    row: ri as u32,
                    col: ci as u32,
                });
                collect_whole_paragraphs(&cell.blocks, &mut steps, depth + 1, &mut out);
                steps.pop();
            }
        }
        out
    }

    /// Issue #1385 — [`Self::cell_rect_targets`] of the cells a command about
    /// `rect` changes ([`Table::owners_in_rect`]): a merged cell's paragraphs,
    /// whichever of its rows `rect` names.
    pub fn owner_targets(&self, table: &BlockPath, rect: GridRect) -> Vec<RangeTarget> {
        let Some(t) = self.table_at_path(table) else {
            return Vec::new();
        };
        let depth = (table.steps.len() / 2) as u32;
        let mut out = Vec::new();
        let mut steps = table.steps.clone();
        /* The owner of a cell that began further up comes before the others. */
        let mut owners = t.owners_in_rect(rect);
        owners.sort_unstable();
        for (row, cell) in owners {
            steps.push(PathStep::Cell {
                row: row as u32,
                col: cell as u32,
            });
            let blocks = &t.rows[row].cells[cell].blocks;
            collect_whole_paragraphs(blocks, &mut steps, depth + 1, &mut out);
            steps.pop();
        }
        out
    }

    /// `self` with its block list replaced by `blocks` (every other
    /// field shared).
    fn with_blocks(&self, blocks: Vector<Block>) -> Self {
        let mut out = self.clone();
        out.blocks = blocks;
        out
    }
}

/// The paragraph `steps` (relative to the top-level block `block`, whose
/// own step is already consumed) addresses, for mutation. With
/// `mark_dirty`, every table on the way is marked dirty so the writer
/// regenerates it (the PR 3 passthrough invariant
/// `mutate_paragraph_in_vec` keeps); derived stamps pass `false`.
fn paragraph_in_block_mut<'a>(
    block: &'a mut Block,
    steps: &[PathStep],
    mark_dirty: bool,
) -> Option<&'a mut Paragraph> {
    match steps {
        [] => block.as_paragraph_mut(),
        [PathStep::Cell { row, col }, PathStep::Block(n), rest @ ..] => {
            let Block::Table(t) = block else {
                return None;
            };
            let cell = t
                .rows
                .get_mut(*row as usize)?
                .cells
                .get_mut(*col as usize)?;
            let inner = cell.blocks.get_mut(*n as usize)?;
            let found = paragraph_in_block_mut(inner, rest, mark_dirty)?;
            if mark_dirty {
                t.dirty = true;
                t.source_xml = None;
            }
            Some(found)
        }
        _ => None,
    }
}

/// Issue #509 — run `f(i, paragraph)` on the paragraph each `paths[i]`
/// addresses (document order, so targets of one top-level block are
/// adjacent). Unlike a loop over [`mutate_paragraph_in_top`], each
/// top-level block that holds a target is cloned ONCE: a 5 000-cell table
/// formatted cell by cell cost 5 000 deep table clones.
///
/// Issues #690 / #672 / #783 — the mutation may leave a paragraph as it
/// was: `f` returns whether it CHANGED the paragraph (it must not touch
/// one it reports unchanged; formatting commands go through
/// [`mutate_format_in_top`], which decides that for them). Only a changed
/// paragraph is marked dirty (its source bytes dropped — an unchanged one
/// keeps its byte-identical save) and only a block holding one is written
/// back. Returns whether anything changed, so the caller can answer a
/// command that changed nothing without an undo step.
fn mutate_changed_paragraphs_in_top(
    top: &mut Vector<Block>,
    paths: &[BlockPath],
    mut f: impl FnMut(usize, &mut Paragraph) -> bool,
) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < paths.len() {
        let head = paths[i].steps.first().copied();
        let mut j = i + 1;
        while j < paths.len() && paths[j].steps.first().copied() == head {
            j += 1;
        }
        if let Some(PathStep::Block(n)) = head
            && let Some(original) = top.get(n as usize)
        {
            let mut block = original.clone();
            let mut touched = false;
            for (k, path) in paths.iter().enumerate().take(j).skip(i) {
                if let Some(p) = paragraph_in_block_mut(&mut block, &path.steps[1..], true)
                    && f(k, p)
                {
                    p.dirty = true;
                    p.source_xml = None;
                    touched = true;
                }
            }
            if touched {
                top.set(n as usize, block);
                changed = true;
            }
        }
        i = j;
    }
    changed
}

/// Issue #783 — is everything a FORMATTING command may change on one
/// paragraph the same in `a` and `b`: its style, resolved and direct
/// paragraph properties, list binding, character spans, paragraph mark and
/// the tracked records of either (a format change recorded and then dropped
/// again because the formatting looks as it did, #381 / #372, leaves them
/// equal)? Compared before and after the command on the paragraphs the
/// command reaches only — never the whole tree.
fn same_format(a: &Paragraph, b: &Paragraph) -> bool {
    a.style_id == b.style_id
        && a.props == b.props
        && a.direct_overrides == b.direct_overrides
        && a.list_item == b.list_item
        && a.spans == b.spans
        && a.same_formulas(b)
        && a.mark_style == b.mark_style
        && a.revisions == b.revisions
        && a.mark_revisions == b.mark_revisions
}

/// Issue #783 — [`mutate_changed_paragraphs_in_top`] for a formatting
/// mutation `f`: a paragraph counts as changed when its formatting differs
/// afterwards ([`same_format`]), so a command that sets what is already there
/// dirties nothing (the paragraph keeps its byte-identical save) and, when
/// no paragraph changed, answers `false` for an undo-free reply
/// ([`UndoStack::push_if_changed`]). Issue #847 — a paragraph `f` left as it
/// was is put back untouched, dirty flag and source bytes included: a table
/// with one changed cell keeps the others' paragraphs verbatim.
fn mutate_format_in_top(
    top: &mut Vector<Block>,
    paths: &[BlockPath],
    mut f: impl FnMut(usize, &mut Paragraph),
) -> bool {
    mutate_changed_paragraphs_in_top(top, paths, |k, para| {
        let before = para.clone();
        f(k, para);
        let changed = !same_format(para, &before);
        if !changed {
            *para = before;
        }
        changed
    })
}

/// Issue #70 — the header / footer parts the section breaks among `gone` named,
/// folded in document order (a later break's part wins).
fn dropped_section_refs<'a>(
    gone: impl Iterator<Item = &'a Block>,
) -> (HeaderFooterRefs, HeaderFooterRefs) {
    let mut dropped = (HeaderFooterRefs::default(), HeaderFooterRefs::default());
    for props in gone
        .filter_map(Block::as_paragraph)
        .filter_map(|p| p.section_end.as_deref())
    {
        let (mut h, mut f) = (props.header_refs.clone(), props.footer_refs.clone());
        h.inherit_missing_from(&dropped.0);
        f.inherit_missing_from(&dropped.1);
        dropped = (h, f);
    }
    dropped
}

/// Remove the block at `path` and nothing else: the caller sees to the
/// envelopes around it ([`envelope::remove_block`] does both).
fn delete_block_at_path(top: &mut Vector<Block>, path: &BlockPath) -> Option<()> {
    let first = path.steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if path.steps.len() == 1 {
        if n >= top.len() {
            return None;
        }
        top.remove(n);
        return Some(());
    }
    let mut block = top.get(n)?.clone();
    let Block::Table(ref mut t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = path.steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    delete_block_in_vec(&mut cell.blocks, &path.steps[2..])?;
    t.dirty = true;
    t.source_xml = None;
    top.set(n, block);
    Some(())
}

fn delete_block_in_vec(blocks: &mut Vec<Block>, steps: &[PathStep]) -> Option<()> {
    let first = steps.first()?;
    let PathStep::Block(n) = first else {
        return None;
    };
    let n = *n as usize;
    if steps.len() == 1 {
        if n >= blocks.len() {
            return None;
        }
        blocks.remove(n);
        return Some(());
    }
    let block = blocks.get_mut(n)?;
    let Block::Table(t) = block else {
        return None;
    };
    let PathStep::Cell { row, col } = steps[1] else {
        return None;
    };
    let cell = t.rows.get_mut(row as usize)?.cells.get_mut(col as usize)?;
    delete_block_in_vec(&mut cell.blocks, &steps[2..])?;
    t.dirty = true;
    t.source_xml = None;
    Some(())
}

/// Bounded undo/redo snapshot stack. Pushing a new snapshot truncates the
/// redo branch (standard editor semantics).
///
/// Issue #774 — one entry is one undo STEP, not one command: a typing (or
/// deleting) burst collects into the step its first keystroke pushed. The
/// engine decides what continues a burst (`engine-wasm` `apply`) and asks
/// for it with [`UndoStack::coalesce_next_push`]; the stack only amends
/// the current step in place, so `cap` bounds steps, and a burst can never
/// push older edits out of the history one character at a time.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UndoStack {
    /// Each element is a complete document snapshot. [`Vector`] clones in O(1)
    /// so pushing a snapshot is cheap structurally; only the modified
    /// block allocates.
    snapshots: Vec<DocumentTree>,
    /// Index of the current document in `snapshots`. Always `< snapshots.len()`.
    cursor: usize,
    /// Maximum snapshots retained (oldest are dropped on overflow).
    cap: usize,
    /// Monotone counter bumped by every operation that changes which
    /// document `current()` returns (`push` / `undo` / `redo` /
    /// `replace_current`). Consumers use it as a cheap cache key for
    /// derived state (the engine's layout snapshot) — two equal
    /// revisions on the SAME stack guarantee an identical `current()`.
    /// A fresh stack restarts at 0, so callers that swap stacks must
    /// invalidate their caches explicitly.
    revision: u64,
    /// Epic #555 row 35 — one id per entry of `snapshots` (same index):
    /// the history STEP the entry is. `push` mints a fresh one,
    /// `replace_current` keeps it (the same step, amended), overflow drops
    /// it with its snapshot. Ids are unique across every stack of the
    /// process ([`next_undo_step_id`]), so a consumer may key side data —
    /// the engine's caret before / after each step — on them without
    /// caring which stack minted them. Not persisted: a deserialized or
    /// rebuilt stack gets fresh ids.
    #[serde(skip)]
    step_ids: Vec<u64>,
    /// Issue #774 — the next [`UndoStack::push`] amends the current step
    /// instead of adding one ([`UndoStack::coalesce_next_push`]). Armed
    /// for exactly one command: that push or [`UndoStack::end_coalesce`]
    /// disarms it. Transient, never persisted.
    #[serde(skip)]
    coalesce: bool,
    /// Issue #1427 — the step that goes on with the one the FIRST entry was
    /// left in: this history is the end of a longer one
    /// ([`UndoStack::from_history`]), where both are one step.
    #[serde(skip)]
    rest_of_first: Option<u64>,
    /// Issue #1428 — see [`UndoStack::stepped`].
    #[serde(skip)]
    stepped: bool,
    /// Issue #47 — the document [`UndoStack::show`] put in front of the
    /// current one, and the tag of its [`UndoStack::revision`].
    #[serde(skip)]
    shown: Option<(Arc<DocumentTree>, u64)>,
    /// Issue #299 — whether a step has left this stack since it began: the
    /// first one asks for pictures that were in the tables before.
    #[serde(skip)]
    has_dropped: bool,
}

/// Epic #555 row 35 — a process-wide fresh [`UndoStack`] step id.
fn next_undo_step_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl UndoStack {
    pub fn new(initial: DocumentTree, cap: usize) -> Self {
        Self {
            snapshots: vec![initial],
            cursor: 0,
            cap,
            revision: 0,
            step_ids: vec![next_undo_step_id()],
            coalesce: false,
            rest_of_first: None,
            stepped: false,
            shown: None,
            has_dropped: false,
        }
    }

    /// Epic #555 row 35 — the id of the history step `current()` is (see
    /// the `step_ids` field). `None` only for a stack deserialized without
    /// ids (it is never minted that way by the engine).
    pub fn current_step(&self) -> Option<u64> {
        self.step_ids.get(self.cursor).copied()
    }

    /// Epic #555 row 35 — whether `id` still names a step of this stack
    /// (undo / redo can reach it), for pruning side data keyed on ids.
    pub fn has_step(&self, id: u64) -> bool {
        self.step_ids.contains(&id)
    }

    /// The document: the shown one while there is one ([`Self::show`]).
    pub fn current(&self) -> &DocumentTree {
        match &self.shown {
            Some((doc, _)) => doc,
            None => self.stored(),
        }
    }

    /// The document as it is stored, whatever a view shows.
    pub fn stored(&self) -> &DocumentTree {
        &self.snapshots[self.cursor]
    }

    /// See the `revision` field: bumped on every mutation of the
    /// current document; stable across read-only access. A shown document
    /// has a revision of its own.
    pub fn revision(&self) -> u64 {
        match self.shown {
            Some((_, tag)) => self.revision | (tag << Self::TAG_SHIFT),
            None => self.revision,
        }
    }

    /// [`Self::revision`] of the stored document.
    pub fn stored_revision(&self) -> u64 {
        self.revision
    }

    /// Where a shown document's tag stands in its revision (a counter no
    /// session brings that far).
    const TAG_SHIFT: u32 = 56;

    /// Issue #47 — until [`Self::hide`], everybody who asks for the document
    /// reads `doc`: what a review view shows of it. Nothing edits it; `tag`
    /// (1..=255) tells the documents shown of one revision apart.
    pub fn show(&mut self, doc: Arc<DocumentTree>, tag: u8) {
        self.shown = Some((doc, u64::from(tag)));
    }

    /// The end of [`Self::show`].
    pub fn hide(&mut self) {
        self.shown = None;
    }

    /// Whether a document is shown in place of the stored one. An edit
    /// meanwhile would be made on what is shown and lose the rest: it is
    /// refused, and a mistake of the caller.
    fn refuses_edits(&self) -> bool {
        debug_assert!(self.shown.is_none(), "an edit of a document on show");
        self.shown.is_some()
    }

    pub fn replace_current(&mut self, doc: DocumentTree) {
        if self.refuses_edits() {
            return;
        }
        text_remap::debug_assert_tree_in_step(&doc);
        let doc = self.seen_as_now(doc);
        self.snapshots[self.cursor] = doc;
        self.revision += 1;
    }

    /// Issue #910 — `doc`, wherever it was made, on the screen as it is.
    fn seen_as_now(&self, doc: DocumentTree) -> DocumentTree {
        let hidden_shown = self.stored().hidden_shown;
        DocumentTree {
            hidden_shown,
            ..doc
        }
    }

    /// Issue #774 — make the next [`Self::push`] (within the same
    /// command) amend the current step instead of adding a new one: the
    /// keystroke continues the burst that step is. The stack's bottom
    /// entry is the state before any step, so it is never amended (a
    /// push at the bottom stays a push).
    pub fn coalesce_next_push(&mut self) {
        self.coalesce = true;
    }

    /// Issue #774 — disarm [`Self::coalesce_next_push`] when the command
    /// that armed it did not push (refused, or a no-op).
    pub fn end_coalesce(&mut self) {
        self.coalesce = false;
    }

    /// Whether the command at work continues the current step
    /// ([`Self::coalesce_next_push`]) and has pushed nothing yet.
    pub fn is_coalescing(&self) -> bool {
        self.coalesce
    }

    /// Issues #690 / #672 — the ONE commit for a mutation that may
    /// change nothing: `Some(doc)` is pushed like [`Self::push`] (one undo
    /// step, the redo branch dropped); `None` — the command left the
    /// document as it was — pushes nothing, so the redo branch survives
    /// and no empty step lands in the bounded history (an empty step made
    /// the next Ctrl+Z appear to do nothing). Returns whether it pushed.
    /// Handlers learn "unchanged" from the mutation itself (the `try_*`
    /// variants answer `None`), never by comparing whole trees.
    pub fn push_if_changed(&mut self, doc: Option<DocumentTree>) -> bool {
        let Some(doc) = doc else {
            return false;
        };
        self.push(doc);
        true
    }

    pub fn push(&mut self, doc: DocumentTree) {
        if self.refuses_edits() {
            return;
        }
        /* Issue #250 — test builds: no committed mutation may leave a
        paragraph's source markup out of step with its text. */
        text_remap::debug_assert_tree_in_step(&doc);
        let doc = self.seen_as_now(doc);
        /* Issue #774 — a continued burst amends its step: the id (and the
        engine's caret-before keyed on it) stays, the redo branch goes. */
        let goes_on = std::mem::take(&mut self.coalesce);
        if goes_on && self.cursor > 0 {
            self.snapshots.truncate(self.cursor + 1);
            self.step_ids
                .resize_with(self.snapshots.len(), next_undo_step_id);
            self.snapshots[self.cursor] = doc;
            self.revision += 1;
            return;
        }
        /* Truncate any redo branch. */
        if self.cursor + 1 < self.snapshots.len() {
            self.snapshots.truncate(self.cursor + 1);
        }
        /* Index-aligned with `snapshots` again: drops the redo branch's
        ids, and gives a stack deserialized without ids fresh ones. */
        self.step_ids
            .resize_with(self.snapshots.len(), next_undo_step_id);
        self.snapshots.push(doc);
        let step = next_undo_step_id();
        self.step_ids.push(step);
        if goes_on {
            self.rest_of_first = Some(step);
        }
        self.cursor = self.snapshots.len() - 1;
        /* Cap from the bottom. */
        while self.snapshots.len() > self.cap {
            let left = self.snapshots.remove(0);
            self.step_ids.remove(0);
            self.cursor = self.cursor.saturating_sub(1);
            unshown_pictures::leave_with(&left, &mut self.snapshots, self.has_dropped);
            self.has_dropped = true;
        }
        self.revision += 1;
    }

    /// Issue #447 — change what is no step of the history, something about
    /// the FILE: no Undo brings it back and no Redo takes it away.
    pub fn change_every_step(&mut self, change: impl Fn(&mut DocumentTree)) {
        if self.refuses_edits() {
            return;
        }
        self.snapshots.iter_mut().for_each(change);
        self.revision += 1;
    }

    /// Issue #910 — the screen shows hidden text or does not
    /// ([`DocumentTree::hidden_shown`]), in every step Undo and Redo can reach.
    /// The document is the one it was, and so is its revision: what was made
    /// of the page is for the caller to throw away.
    pub fn show_hidden_text(&mut self, on: bool) {
        if self.refuses_edits() {
            return;
        }
        for doc in &mut self.snapshots {
            doc.hidden_shown = on;
        }
    }

    /// Issue #1343 — the history begins anew with the document as it is.
    pub fn forget_history(&mut self) {
        if self.refuses_edits() {
            return;
        }
        self.snapshots.truncate(self.cursor + 1);
        self.snapshots.drain(..self.cursor);
        self.step_ids = vec![next_undo_step_id()];
        self.cursor = 0;
        self.coalesce = false;
        self.has_dropped = false;
    }

    /// Issue #1239 — this stack is `before` again, a copy of it from before an
    /// edit that is not to be. The counter goes on: what was made of that edit
    /// must not be taken for the next one's.
    pub fn go_back_to(&mut self, before: Self) {
        if self.refuses_edits() {
            return;
        }
        let revision = self.revision + 1;
        *self = Self { revision, ..before };
    }

    pub fn undo(&mut self) -> bool {
        self.stepped = self.can_undo() && !self.refuses_edits();
        if self.stepped {
            self.cursor -= 1;
            self.revision += 1;
        }
        self.stepped
    }

    pub fn redo(&mut self) -> bool {
        self.stepped = self.can_redo() && !self.refuses_edits();
        if self.stepped {
            self.cursor += 1;
            self.revision += 1;
        }
        self.stepped
    }

    /// Issue #1428 — whether the last [`Self::undo`] or [`Self::redo`] had a
    /// step to take.
    pub fn stepped(&self) -> bool {
        self.stepped
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Issue #1427 — whether an Undo takes back less here than in the longer
    /// history this one is the end of: nothing, or only the rest of a step
    /// that began in front of the first entry (typing that went on).
    pub fn undoes_less(&self) -> bool {
        let rest = self.rest_of_first;
        !self.can_undo() || rest.is_some() && rest == self.current_step()
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.snapshots.len()
    }

    /// How many documents the stack holds: the one it began with, one for
    /// each step and one for each that was undone. So one more than there are
    /// steps (issue #673).
    pub fn depth(&self) -> u32 {
        self.snapshots.len() as u32
    }

    /// Maximum snapshots this stack retains.
    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Issue #85 — the current document with at most `behind` steps behind it
    /// and `ahead` in front of it (what Redo brings back), oldest first, and
    /// where it stands among them: what a crash-recovery snapshot persists.
    /// Issue #1428 — it has an end on both sides: after a run of Undo every
    /// step in front came along, up to the cap, each of them a whole document.
    pub fn history_window(&self, behind: usize, ahead: usize) -> (Vec<DocumentTree>, usize) {
        let window = self.window(behind, ahead);
        let cursor = self.cursor - window.start;
        (self.snapshots[window].to_vec(), cursor)
    }

    /// Issue #774 — the step ids of [`Self::history_window`]'s entries
    /// (same length, same order), so a caller can persist side data keyed
    /// on them beside the window. `None` only for a stack deserialized
    /// without ids.
    pub fn history_window_steps(&self, behind: usize, ahead: usize) -> Vec<Option<u64>> {
        self.window(behind, ahead)
            .map(|i| self.step_ids.get(i).copied())
            .collect()
    }

    /// The documents Undo leads to, the nearest first.
    pub fn behind(&self) -> impl Iterator<Item = &DocumentTree> {
        self.snapshots[..self.cursor].iter().rev()
    }

    /// The documents Redo leads to, the nearest first.
    pub fn ahead(&self) -> impl Iterator<Item = &DocumentTree> {
        self.snapshots.iter().skip(self.cursor + 1)
    }

    /// Issue #774 — the id of the step at `index` (oldest first), for
    /// re-keying persisted side data onto a stack [`Self::from_history`]
    /// rebuilt with fresh ids.
    pub fn step_at(&self, index: usize) -> Option<u64> {
        self.step_ids.get(index).copied()
    }

    /// The entries of [`Self::history_window`].
    fn window(&self, behind: usize, ahead: usize) -> std::ops::Range<usize> {
        let end = self.cursor.saturating_add(ahead).saturating_add(1);
        self.cursor.saturating_sub(behind)..end.min(self.snapshots.len())
    }

    /// Issue #687 — the index, in a persisted window of `len` entries
    /// with cursor `cursor`, of the entry [`Self::from_history`] installs
    /// as the CURRENT document under `cap` (`None` for an empty window):
    /// the cursor clamped to the newest entry, then past the oldest
    /// entries the cap drops. The restore path asks this before the stack
    /// is built (to re-attach the source package and count repairs on the
    /// right entry), so the two can never disagree.
    pub fn history_current(len: usize, cursor: usize, cap: usize) -> Option<usize> {
        let newest = len.checked_sub(1)?;
        let drop = len.saturating_sub(cap.max(1));
        Some(cursor.min(newest).max(drop))
    }

    /// Issue #85 — rebuild a stack from a persisted window. Sanitizes
    /// hostile input: an empty window yields a fresh empty-document stack,
    /// an out-of-range cursor is clamped to the newest entry, and the
    /// window is trimmed from the bottom to `cap`. The revision counter
    /// restarts at 0, so callers must drop any revision-keyed caches.
    pub fn from_history(snapshots: Vec<DocumentTree>, cursor: usize, cap: usize) -> Self {
        let cap = cap.max(1);
        let Some(current) = Self::history_current(snapshots.len(), cursor, cap) else {
            return Self::new(DocumentTree::new(), cap);
        };
        let mut snapshots = snapshots;
        let drop = snapshots.len().saturating_sub(cap);
        snapshots.drain(..drop);
        let cursor = current - drop;
        let step_ids = snapshots.iter().map(|_| next_undo_step_id()).collect();
        Self {
            snapshots,
            cursor,
            cap,
            revision: 0,
            step_ids,
            coalesce: false,
            rest_of_first: None,
            stepped: false,
            shown: None,
            has_dropped: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /* ---- issues #359 / #104 / #249: complex-script twins ---------- */

    #[test]
    fn toggle_fragment_on_reads_st_on_off() {
        assert!(toggle_fragment_on(b"<w:rtl/>", b"w:rtl"));
        assert!(toggle_fragment_on(b"<w:rtl w:val=\"true\"/>", b"w:rtl"));
        assert!(toggle_fragment_on(b"<w:rtl w:val='1'/>", b"w:rtl"));
        assert!(toggle_fragment_on(b"<w:rtl></w:rtl>", b"w:rtl"));
        assert!(!toggle_fragment_on(b"<w:rtl w:val=\"false\"/>", b"w:rtl"));
        assert!(!toggle_fragment_on(b"<w:rtl w:val=\"0\"/>", b"w:rtl"));
        assert!(!toggle_fragment_on(b"<w:rtl w:val=\"off\"/>", b"w:rtl"));
        assert!(!toggle_fragment_on(b"<w:rtlGutter/>", b"w:rtl"));
        assert!(!toggle_fragment_on(b"<w:lang w:bidi=\"ar-SA\"/>", b"w:rtl"));
        assert!(toggle_fragment_on(b"<w:cs/>", b"w:cs"));
    }

    #[test]
    fn the_rtl_or_the_cs_of_a_run_forces_complex_script() {
        let mut s = SpanStyle::default();
        assert!(!s.forces_complex_script());
        GrabBag::push_into(&mut s.grab_bag, b"<w:lang w:val=\"en-US\"/>".to_vec());
        assert!(!s.forces_complex_script());
        s.rtl = Some(false);
        assert!(!s.forces_complex_script());
        GrabBag::push_into(&mut s.grab_bag, b"<w:cs/>".to_vec());
        assert!(s.forces_complex_script());
        s.grab_bag = None;
        s.rtl = Some(true);
        assert!(s.forces_complex_script());
    }

    #[test]
    fn cs_twins_mirror_move_and_view() {
        let latin = SpanStyle {
            font_size: Some(11.0),
            ..Default::default()
        };
        let both = latin.clone().with_cs_twins();
        assert_eq!(both.font_size_cs, Some(11.0));
        /* A twin the caller set is kept. */
        let kept = SpanStyle {
            font_size_cs: Some(14.0),
            ..latin.clone()
        }
        .with_cs_twins();
        assert_eq!(kept.font_size_cs, Some(14.0));
        let cs_only = latin.clone().into_cs_only();
        assert_eq!(
            (cs_only.font_size, cs_only.font_size_cs),
            (None, Some(11.0))
        );
        /* The view never falls back across twins. */
        assert_eq!(latin.complex_script_view().font_size, None);
        assert_eq!(kept.complex_script_view().font_size, Some(14.0));
        /* The twins cascade independently. */
        let base = SpanStyle {
            font_size: Some(12.0),
            font_size_cs: Some(16.0),
            ..Default::default()
        };
        let merged = base.merged_with(latin);
        assert_eq!(
            (merged.font_size, merged.font_size_cs),
            (Some(11.0), Some(16.0))
        );
        /* Issue #104 — the weight / slant twins follow the same rules. */
        let bold = SpanStyle {
            bold: Some(true),
            italic: Some(false),
            ..Default::default()
        };
        let both = bold.clone().with_cs_twins();
        assert_eq!((both.bold_cs, both.italic_cs), (Some(true), Some(false)));
        let cs_only = bold.clone().into_cs_only();
        assert_eq!((cs_only.bold, cs_only.bold_cs), (None, Some(true)));
        let view = SpanStyle {
            bold_cs: Some(false),
            ..bold
        }
        .complex_script_view();
        assert_eq!((view.bold, view.italic), (Some(false), None));
        /* Issue #249 — the family slot too. */
        let fam = SpanStyle {
            font_family: Some(FontFamily::LiberationSans),
            font_theme: Some("minorHAnsi".into()),
            ..Default::default()
        };
        assert_eq!(
            fam.clone().with_cs_twins().font_family_cs,
            Some(FontFamily::LiberationSans)
        );
        let cs_only = fam.clone().into_cs_only();
        assert_eq!(
            (cs_only.font_family, cs_only.font_family_cs),
            (None, Some(FontFamily::LiberationSans))
        );
        let view = fam.complex_script_view();
        assert_eq!((view.font_family, view.font_theme), (None, None));
    }

    /// Issue #424 — an unresolved (raw) family name is a real Latin-slot
    /// claim: the slot routing moves / mirrors it like `font_family`, and
    /// the cascade treats the two fields as one slot.
    #[test]
    fn raw_font_family_is_a_latin_slot_claim() {
        let raw = SpanStyle {
            raw_font_family: Some("Sakkal Majalla".into()),
            ..Default::default()
        };
        let sakkal = FontFamily::from_display_name("Sakkal Majalla");
        assert!(raw.names_latin_family());
        assert!(
            !SpanStyle {
                raw_font_family: Some("  ".into()),
                ..Default::default()
            }
            .names_latin_family(),
            "a blank raw name names nothing"
        );
        /* Both slots: the complex-script slot takes the raw name. */
        let both = raw.clone().with_cs_twins();
        assert_eq!(both.raw_font_family.as_deref(), Some("Sakkal Majalla"));
        assert_eq!(both.font_family_cs, sakkal);
        /* Complex script only: the name leaves the Latin slot. */
        let cs_only = raw.clone().into_cs_only();
        assert_eq!((cs_only.font_family, cs_only.raw_font_family), (None, None));
        assert_eq!(cs_only.font_family_cs, sakkal);
        assert_eq!(
            cs_only
                .font_family_cs
                .as_ref()
                .map(FontFamily::display_name),
            Some("Sakkal Majalla"),
            "written verbatim as w:cs"
        );
        /* A raw pick over a modeled family replaces it (layout and the
        writer prefer `font_family`, which used to shadow the pick)… */
        let amiri = SpanStyle {
            font_family: Some(FontFamily::Amiri),
            font_family_cs: Some(FontFamily::Amiri),
            ..Default::default()
        };
        let picked = amiri.clone().merged_with(raw.clone());
        assert_eq!(picked.font_family, None);
        assert_eq!(picked.raw_font_family.as_deref(), Some("Sakkal Majalla"));
        assert_eq!(
            picked.font_family_cs,
            Some(FontFamily::Amiri),
            "a Latin-only raw pick leaves the complex-script slot"
        );
        /* …a modeled pick drops a stale raw name… */
        let back = picked.merged_with(SpanStyle {
            font_family: Some(FontFamily::LiberationSans),
            ..Default::default()
        });
        assert_eq!(
            (back.font_family, back.raw_font_family),
            (Some(FontFamily::LiberationSans), None)
        );
        /* …and a level naming neither keeps both. */
        let kept = raw.clone().merged_with(SpanStyle {
            bold: Some(true),
            ..Default::default()
        });
        assert_eq!(kept.raw_font_family.as_deref(), Some("Sakkal Majalla"));
        /* A cs-only raw pick claims the `cs` theme binding, not the Latin
        ones (issue #355's claim rule). */
        let themed = SpanStyle {
            font_bindings: Some(Box::new(theme::RunFontBindings {
                ascii: Some(theme::FontBinding::Theme("minorHAnsi".into())),
                h_ansi: Some(theme::FontBinding::Theme("minorHAnsi".into())),
                cs: Some(theme::FontBinding::Theme("minorBidi".into())),
                ..Default::default()
            })),
            ..Default::default()
        };
        let merged = themed.merged_with(raw.into_cs_only());
        let b = merged.font_bindings.as_deref().expect("bindings");
        assert_eq!(b.cs, Some(theme::FontBinding::Name));
        assert_eq!(
            b.ascii,
            Some(theme::FontBinding::Theme("minorHAnsi".into())),
            "the Latin slot stays on the theme"
        );
    }

    /* ---- issue #23: dynamic, string-backed FontFamily ------------- */

    #[test]
    fn font_family_named_ids_and_display_names() {
        assert_eq!(FontFamily::Amiri.id(), "amiri");
        assert_eq!(FontFamily::LiberationSans.id(), "liberation");
        assert_eq!(FontFamily::NotoNaskhArabic.id(), "noto-naskh");
        assert_eq!(FontFamily::Amiri.display_name(), "Amiri");
        assert_eq!(FontFamily::LiberationSans.display_name(), "Liberation Sans");
        assert_eq!(
            FontFamily::NotoNaskhArabic.display_name(),
            "Noto Naskh Arabic"
        );
    }

    #[test]
    fn font_family_from_id_resolves_named_and_custom() {
        assert_eq!(FontFamily::from_id("amiri"), Some(FontFamily::Amiri));
        assert_eq!(
            FontFamily::from_id("noto-naskh"),
            Some(FontFamily::NotoNaskhArabic)
        );
        // Unknown id → Custom, a name guessed from the id.
        assert_eq!(
            FontFamily::from_id("cairo"),
            Some(FontFamily::Custom {
                id: "cairo".into(),
                display: "Cairo".into()
            })
        );
        assert_eq!(
            FontFamily::from_id("times-new-roman"),
            Some(FontFamily::Custom {
                id: "times-new-roman".into(),
                display: "Times New Roman".into()
            })
        );
        assert_eq!(FontFamily::from_id(""), None);
        assert_eq!(FontFamily::from_id("   "), None);
    }

    /// Issue #430 — whatever a command names a font by, the family is the one
    /// the reader makes of the name the save writes: one id, one spelling.
    #[test]
    fn a_font_picked_by_id_or_name_is_the_one_a_reopened_file_names() {
        for (picked, id, name) in [
            ("HP Simplified", "hp-simplified", "HP Simplified"),
            ("Sakkal Majalla", "sakkal-majalla", "Sakkal Majalla"),
            ("sakkal-majalla", "sakkal-majalla", "Sakkal Majalla"),
            /* No rule for capitals finds these; the table knows them. */
            ("segoe-ui", "segoe-ui", "Segoe UI"),
            ("times-new-roman", "times-new-roman", "Times New Roman"),
            /* A name and the slug of a seed face are that face. */
            ("Liberation Sans", "liberation", "Liberation Sans"),
            ("liberation-sans", "liberation", "Liberation Sans"),
            ("noto-naskh-arabic", "noto-naskh", "Noto Naskh Arabic"),
            ("AMIRI", "amiri", "Amiri"),
            ("  Cairo ", "cairo", "Cairo"),
        ] {
            let family = FontFamily::from_id(picked).expect(picked);
            assert_eq!((family.id(), family.display_name()), (id, name), "{picked}");
            let reopened = FontFamily::from_display_name(family.display_name());
            assert_eq!(reopened, Some(family), "{picked}");
        }
    }

    #[test]
    fn font_family_from_display_name_resolves_named_and_custom() {
        assert_eq!(
            FontFamily::from_display_name("Liberation Sans"),
            Some(FontFamily::LiberationSans)
        );
        assert_eq!(
            FontFamily::from_display_name("\"Amiri\""),
            Some(FontFamily::Amiri)
        );
        // Unknown display name → Custom, verbatim display + slugified id.
        assert_eq!(
            FontFamily::from_display_name("Cairo"),
            Some(FontFamily::Custom {
                id: "cairo".into(),
                display: "Cairo".into()
            })
        );
        // Verbatim display is preserved even when slugify→humanize would not
        // recover the original casing — this is what guards docx byte-identity.
        let dejavu = FontFamily::from_display_name("DejaVu Sans").unwrap();
        assert_eq!(dejavu.display_name(), "DejaVu Sans");
        assert_eq!(dejavu.id(), "dejavu-sans");
        assert_eq!(FontFamily::from_display_name("   "), None);
    }

    #[test]
    fn font_family_from_display_name_preserves_verbatim_display() {
        // The display is stored VERBATIM (surrounding whitespace + quotes
        // intact) while the resolution id is derived from the trimmed/unquoted
        // key. This is what guards .docx `<w:rFonts>` byte-identity — the docx
        // reader passes the raw attribute value and must not see it normalized.
        let f = FontFamily::from_display_name("Calibri ").unwrap();
        assert_eq!(f.display_name(), "Calibri ", "trailing space must survive");
        assert_eq!(f.id(), "calibri", "id is the slugified, trimmed key");

        // A name that literally contains quote characters is preserved too.
        let q = FontFamily::from_display_name("\"Weird\" Font").unwrap();
        assert_eq!(q.display_name(), "\"Weird\" Font");
        // Leading/trailing quote+space are stripped only for the match key.
        let amiri = FontFamily::from_display_name("  \"Amiri\"  ").unwrap();
        assert_eq!(amiri, FontFamily::Amiri);
    }

    #[test]
    fn font_family_custom_id_display_round_trip_via_methods() {
        // A custom face's id and display survive the accessor methods intact —
        // the layout/render boundary reads id(), the docx/CSS writer reads
        // display_name().
        let f = FontFamily::Custom {
            id: "cairo".into(),
            display: "Cairo".into(),
        };
        assert_eq!(FontFamily::from_id(f.id()), Some(f.clone()));
    }

    /* ---- Sprint 9: plain-text flattening -------------------------- */

    #[test]
    fn plain_text_two_paragraphs() {
        let d = DocumentTree::from_text("hello");
        let d = d.split_paragraph(LogicalPos {
            path: BlockPath::top(0),
            offset: 5,
        });
        let d = d.insert_text(
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
            "world",
        );
        assert_eq!(d.to_plain_text(), "hello\nworld");
    }

    #[test]
    fn plain_text_image_marker_replaces_sentinel() {
        let mut d = DocumentTree::default();
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "a\u{FFFC}b".into(),
            inline_objects: vec![InlineObject {
                at: 1,
                kind: InlineKind::Image {
                    rel_id: "rId1".into(),
                    width_emu: 0,
                    height_emu: 0,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }));
        assert_eq!(d.to_plain_text(), "a[image]b");
    }

    #[test]
    fn resize_inline_image_overwrites_extent_at_offset() {
        let mut d = DocumentTree::default();
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "a\u{FFFC}b".into(),
            inline_objects: vec![InlineObject {
                at: 1,
                kind: InlineKind::Image {
                    rel_id: "rId1".into(),
                    width_emu: 914_400,
                    height_emu: 914_400,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }));
        let d = d.resize_inline_image_at(&BlockPath::top(0), 1, 457_200, 228_600);
        let InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } = &d.blocks[0].as_paragraph().unwrap().inline_objects[0].kind
        else {
            panic!("expected an image inline object");
        };
        assert_eq!((*width_emu, *height_emu), (457_200, 228_600));
    }

    #[test]
    fn resize_inline_image_clamps_to_at_least_one_emu() {
        let mut d = DocumentTree::default();
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId1".into(),
                    width_emu: 100,
                    height_emu: 100,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }));
        let d = d.resize_inline_image_at(&BlockPath::top(0), 0, 0, -5);
        let InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } = &d.blocks[0].as_paragraph().unwrap().inline_objects[0].kind
        else {
            panic!("expected an image inline object");
        };
        assert_eq!(
            (*width_emu, *height_emu),
            (1, 1),
            "a degenerate resize must clamp to 1 EMU, never 0/negative"
        );
    }

    /* ---------------------------------------------------------------
    Issue #69 — floating anchors.
    --------------------------------------------------------------- */

    fn floating_image_doc(anchor: FloatAnchor) -> DocumentTree {
        let mut d = DocumentTree::default();
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "ab\u{FFFC}cd".into(),
            inline_objects: vec![InlineObject {
                at: 2,
                kind: InlineKind::Image {
                    rel_id: "rId1".into(),
                    width_emu: 914_400,
                    height_emu: 914_400,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: Some(Box::new(anchor)),
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }));
        d
    }

    fn first_object(d: &DocumentTree) -> &InlineObject {
        &d.blocks[0].as_paragraph().unwrap().inline_objects[0]
    }

    #[test]
    fn move_floating_image_sets_fixed_offsets_and_keeps_the_frames() {
        let anchor = FloatAnchor {
            position_h: HPosition {
                relative_from: HRelativeFrom::Margin,
                offset: FloatOffset::Align(FloatAlign::Center),
            },
            position_v: VPosition {
                relative_from: VRelativeFrom::Paragraph,
                offset: FloatOffset::PercentMilli(25_000),
            },
            ..FloatAnchor::default()
        };
        let d = floating_image_doc(anchor).move_floating_image_at(&BlockPath::top(0), 2, 111, 222);
        let obj = first_object(&d);
        let a = obj.anchor.as_deref().expect("still floating");
        assert_eq!(a.position_h.offset, FloatOffset::Emu(111));
        assert_eq!(a.position_v.offset, FloatOffset::Emu(222));
        assert_eq!(
            a.position_h.relative_from,
            HRelativeFrom::Margin,
            "the reference frame is preserved — only the offset moves"
        );
        assert_eq!(a.position_v.relative_from, VRelativeFrom::Paragraph);
        assert!(!a.simple_pos);
        assert!(
            d.blocks[0].as_paragraph().unwrap().dirty,
            "a move dirties the paragraph so the writer regenerates the anchor"
        );
    }

    /// A `simplePos` object was positioned from the page corner; the shell
    /// hands back page-relative offsets, so the move must re-base both axes
    /// onto the `Page` frame (else the object would jump on its first drag).
    #[test]
    fn move_floating_image_rebases_simple_pos_onto_the_page_frame() {
        let anchor = FloatAnchor {
            position_h: HPosition {
                relative_from: HRelativeFrom::Margin,
                offset: FloatOffset::Align(FloatAlign::Center),
            },
            position_v: VPosition {
                relative_from: VRelativeFrom::Paragraph,
                offset: FloatOffset::Emu(5),
            },
            simple_pos: true,
            simple_pos_x_emu: 10,
            simple_pos_y_emu: 20,
            ..FloatAnchor::default()
        };
        let d = floating_image_doc(anchor).move_floating_image_at(&BlockPath::top(0), 2, 111, 222);
        let a = first_object(&d).anchor.as_deref().expect("still floating");
        assert!(!a.simple_pos, "a drag replaces simplePos with the axes");
        assert_eq!(a.position_h.relative_from, HRelativeFrom::Page);
        assert_eq!(a.position_v.relative_from, VRelativeFrom::Page);
        assert_eq!(a.position_h.offset, FloatOffset::Emu(111));
        assert_eq!(a.position_v.offset, FloatOffset::Emu(222));
    }

    #[test]
    fn move_floating_image_is_a_no_op_for_inline_images() {
        let mut d = DocumentTree::default();
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId1".into(),
                    width_emu: 100,
                    height_emu: 100,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }],
            ..Default::default()
        }));
        let moved = d.move_floating_image_at(&BlockPath::top(0), 0, 5, 5);
        assert!(!first_object(&moved).is_floating());
        assert_eq!(moved.count_floating_images(), 0);
        assert_eq!(moved.count_framed_objects(), 1);
    }

    /// Issue #82 — the wrap setter changes the mode, drops the verbatim
    /// element only when the mode changed, keeps side rule + distances,
    /// and ties `behind_doc` to wrap-none.
    #[test]
    fn set_floating_image_wrap_switches_modes_and_layering() {
        let d = floating_image_doc(FloatAnchor {
            wrap: WrapKind::Square,
            wrap_text: WrapText::Left,
            dist_left_emu: 12_700,
            wrap_xml: Some("<wp:wrapSquare wrapText=\"left\"/>".into()),
            ..FloatAnchor::default()
        });
        let same = d.set_floating_image_wrap_at(&BlockPath::top(0), 2, WrapKind::Square, true);
        let a = first_object(&same).anchor.as_deref().unwrap();
        assert!(
            a.wrap_xml.is_some(),
            "unchanged mode keeps the verbatim element"
        );
        assert!(!a.behind_doc, "only wrap-none can sit behind the text");
        let behind = d.set_floating_image_wrap_at(&BlockPath::top(0), 2, WrapKind::None, true);
        let a = first_object(&behind).anchor.as_deref().unwrap();
        assert_eq!(a.wrap, WrapKind::None);
        assert!(a.behind_doc);
        assert!(a.wrap_xml.is_none());
        assert_eq!((a.wrap_text, a.dist_left_emu), (WrapText::Left, 12_700));
        let front = behind.set_floating_image_wrap_at(&BlockPath::top(0), 2, WrapKind::None, false);
        assert!(!first_object(&front).anchor.as_deref().unwrap().behind_doc);
        /* Wrong offset: structural no-op. */
        let none = d.set_floating_image_wrap_at(&BlockPath::top(0), 0, WrapKind::None, false);
        assert_eq!(first_object(&none), first_object(&d));
    }

    #[test]
    fn floating_anchor_survives_offset_shifting_edits() {
        let d = floating_image_doc(FloatAnchor::default());
        assert_eq!(d.count_floating_images(), 1);
        /* Delete the "a" before the anchor: the sentinel shifts left and
        the anchor rides along. */
        let d = d.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 1,
            },
        );
        let obj = first_object(&d);
        assert_eq!(obj.at, 1, "sentinel shifted by the deleted byte");
        assert!(
            obj.is_floating(),
            "the anchor must travel with its sentinel"
        );
        /* Insert text before it: shifts right, still floating. */
        let d = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            "xyz",
        );
        let obj = first_object(&d);
        assert_eq!(obj.at, 4);
        assert!(obj.is_floating());
    }

    /// The pre-#69 snapshot shape (`{at, kind}` with no `anchor`) must keep
    /// decoding — format version 1 is unchanged, `anchor` defaults.
    #[test]
    fn inline_object_without_anchor_field_decodes_as_inline() {
        #[derive(Serialize)]
        struct Legacy {
            at: u32,
            kind: InlineKind,
        }
        let legacy = Legacy {
            at: 3,
            kind: InlineKind::FootnoteRef {
                id: 1,
                custom_mark_follows: false,
            },
        };
        let bytes = rmp_serde::to_vec_named(&legacy).expect("encode legacy");
        let decoded: InlineObject = rmp_serde::from_slice(&bytes).expect("decode with default");
        assert_eq!(decoded.at, 3);
        assert!(decoded.anchor.is_none());
        /* And a floating object round-trips its whole anchor. */
        let obj = InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: "r".into(),
                width_emu: 1,
                height_emu: 2,
                media_key: None,
                framing: Default::default(),
            },
            anchor: Some(Box::new(FloatAnchor {
                wrap: WrapKind::Square,
                wrap_xml: Some("<wp:wrapSquare wrapText=\"bothSides\"/>".into()),
                behind_doc: true,
                ..FloatAnchor::default()
            })),
            source_xml: None,
            drawing: None,
            look: None,
        };
        let bytes = rmp_serde::to_vec_named(&obj).expect("encode");
        let back: InlineObject = rmp_serde::from_slice(&bytes).expect("decode");
        assert_eq!(back, obj);
    }

    #[test]
    fn count_framed_objects_walks_body_cells_and_boxes() {
        let mut d = DocumentTree::from_text("plain");
        assert_eq!(d.count_framed_objects(), 0);
        d.blocks.push_back(Block::Paragraph(Paragraph {
            text: "\u{FFFC}\u{FFFC}".into(),
            inline_objects: vec![
                InlineObject {
                    at: 0,
                    kind: InlineKind::Image {
                        rel_id: "a".into(),
                        width_emu: 1,
                        height_emu: 1,
                        media_key: None,
                        framing: Default::default(),
                    },
                    anchor: None,
                    source_xml: None,
                    drawing: None,
                    look: None,
                },
                InlineObject {
                    at: 3,
                    kind: InlineKind::Image {
                        rel_id: "b".into(),
                        width_emu: 1,
                        height_emu: 1,
                        media_key: None,
                        framing: Default::default(),
                    },
                    anchor: None,
                    source_xml: None,
                    drawing: None,
                    look: None,
                },
            ],
            ..Default::default()
        }));
        assert_eq!(d.count_framed_objects(), 2);
        /* Issue #206 — a picture inside a text box's story counts too. */
        let (boxed, host, at) = d.insert_text_box_at(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            914_400,
            914_400,
        );
        let mut story = DocumentTree::from_text("\u{FFFC}");
        if let Some(Block::Paragraph(p)) = story.blocks.get_mut(0) {
            p.inline_objects.push(InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "c".into(),
                    width_emu: 1,
                    height_emu: 1,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            });
        }
        let boxed = boxed.with_updated_text_box(&host, at, story.blocks.iter().cloned().collect());
        /* Issue #167 — and so does the box. */
        assert_eq!(boxed.count_framed_objects(), 4);
        let tree = boxed.text_box_story_tree(&[(host, at)]).expect("story");
        assert_eq!(tree.count_framed_objects(), 1);
    }

    /// Issue #80 — typing before an inline anchor slides it right with
    /// its sentinel byte; typing after leaves it alone.
    #[test]
    fn typing_after_a_note_reference_does_not_inherit_its_superscript() {
        let mut d = DocumentTree::from_text("ab\u{FFFC}");
        let sup = SpanStyle {
            vert_align: Some(VertAlign::Superscript),
            ..SpanStyle::default()
        };
        {
            let p = d.blocks[0].as_paragraph_mut().unwrap();
            p.inline_objects = vec![InlineObject {
                at: 2,
                kind: InlineKind::FootnoteRef {
                    id: 1,
                    custom_mark_follows: false,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }];
            p.spans = vec![StyleRun {
                start: 2,
                end: 5,
                style: sup.clone(),
            }];
        }
        let at = |o| LogicalPos {
            path: BlockPath::top(0),
            offset: o,
        };
        /* Issue #276 — the anchor's run formatting is not continued. */
        assert_eq!(
            d.nth_paragraph(0).unwrap().typing_style_at(5),
            SpanStyle::default()
        );
        let after = d.insert_text(at(5), " more");
        let p = after.nth_paragraph(0).unwrap();
        assert_eq!(p.style_at(2), sup, "the reference keeps its own style");
        assert_eq!(p.style_at(5), SpanStyle::default());
        assert_eq!(p.style_at(9), SpanStyle::default());
    }

    /// Issues #477 / #481 (nightly `snapshot_decode`) — typing right after an
    /// inline anchor that BEGINS a styled span (an endnote reference and the
    /// italic text behind it, plain text in front, issue #1238) splits that
    /// span around the plain new text. The span used to keep its old end: it
    /// ended inside the inserted text — mid-character after a combining mark,
    /// which panicked the layout's span slicing — and the text after the
    /// insertion lost its formatting.
    #[test]
    fn typing_after_an_anchor_that_begins_a_span_splits_the_span() {
        let mut d = DocumentTree::from_text("ab\u{FFFC}cd");
        let italic = SpanStyle {
            italic: Some(true),
            ..SpanStyle::default()
        };
        {
            let p = d.blocks[0].as_paragraph_mut().unwrap();
            p.inline_objects = vec![InlineObject {
                at: 2,
                kind: InlineKind::EndnoteRef {
                    id: 1,
                    custom_mark_follows: false,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            }];
            p.spans = vec![StyleRun {
                start: 2,
                end: 7,
                style: italic.clone(),
            }];
        }
        let typed = "x \u{301}y";
        let after = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            typed,
        );
        let p = after.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "ab\u{FFFC}x \u{301}ycd");
        let len = typed.len() as u32;
        let edges: Vec<(u32, u32)> = p.spans.iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(edges, vec![(2, 5), (5 + len, 7 + len)]);
        for s in &p.spans {
            assert!(p.text.is_char_boundary(s.start as usize));
            assert!(p.text.is_char_boundary(s.end as usize));
        }
        assert_eq!(p.style_at(2), italic, "the anchor keeps its span");
        assert_eq!(p.style_at(5), SpanStyle::default(), "typed text is plain");
        assert_eq!(
            p.style_at(5 + len),
            italic,
            "the text after keeps its style"
        );
    }

    /// Issue #276 — typed text continues a run's formatting but never its
    /// tracked-formatting record (`<w:rPrChange>` in the grab bag).
    #[test]
    fn typing_after_a_run_with_a_format_change_drops_the_revision_record() {
        let mut bag = None;
        GrabBag::push_into(&mut bag, b"<w:lang w:val=\"de-DE\"/>".to_vec());
        GrabBag::push_into(&mut bag, b"<w:rPrChange w:id=\"8\"/>".to_vec());
        let donor = SpanStyle {
            bold: Some(true),
            grab_bag: bag,
            ..SpanStyle::default()
        };
        let d = DocumentTree::from_text("ab cd").apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            donor.clone(),
        );
        let typed = donor.for_typing();
        assert_eq!(typed.bold, Some(true));
        assert_eq!(
            GrabBag::fragments_of(&typed.grab_bag),
            &[b"<w:lang w:val=\"de-DE\"/>".to_vec()]
        );
        for at in [5, 2] {
            let after = d.insert_text(
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: at,
                },
                "XY",
            );
            let p = after.nth_paragraph(0).unwrap();
            assert_eq!(p.style_at(at), typed, "typed text at {at}");
            assert_eq!(p.style_at(at + 1), typed);
            assert_eq!(p.style_at(0), donor, "the source text keeps it");
            /* Mid-run: the tail of the split donor span keeps it too. */
            assert_eq!(
                p.style_at(6),
                if at == 2 {
                    donor.clone()
                } else {
                    typed.clone()
                }
            );
        }
    }

    #[test]
    fn insert_text_shifts_inline_anchors_past_the_insertion_point() {
        let mut d = DocumentTree::from_text("ab\u{FFFC}cd\u{FFFC}");
        d.blocks[0].as_paragraph_mut().unwrap().inline_objects = vec![
            InlineObject {
                at: 2,
                kind: InlineKind::FootnoteRef {
                    id: 1,
                    custom_mark_follows: false,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            },
            InlineObject {
                at: 7,
                kind: InlineKind::EndnoteRef {
                    id: 1,
                    custom_mark_follows: false,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            },
        ];
        let after = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 1,
            },
            "XYZ",
        );
        let p = after.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.text, "aXYZb\u{FFFC}cd\u{FFFC}");
        assert_eq!(p.inline_objects[0].at, 5);
        assert_eq!(p.inline_objects[1].at, 10);
        assert_eq!(&p.text[5..8], "\u{FFFC}");
        assert_eq!(&p.text[10..13], "\u{FFFC}");
        /* Typing right AT the anchor byte inserts BEFORE the sentinel. */
        let at_anchor = after.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            "!",
        );
        let p = at_anchor.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.text, "aXYZb!\u{FFFC}cd\u{FFFC}");
        assert_eq!(p.inline_objects[0].at, 6);
        /* Typing after every anchor leaves them in place. */
        let tail = after.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 13,
            },
            "end",
        );
        assert_eq!(
            tail.blocks[0].as_paragraph().unwrap().inline_objects[1].at,
            10
        );
    }

    #[test]
    fn resize_inline_image_is_noop_at_a_non_image_offset() {
        let d = DocumentTree::from_text("plain text");
        let before = d.clone();
        let after = d.resize_inline_image_at(&BlockPath::top(0), 3, 500, 500);
        assert_eq!(after.blocks[0].as_paragraph().unwrap().text, "plain text");
        assert_eq!(
            before.blocks[0]
                .as_paragraph()
                .unwrap()
                .inline_objects
                .len(),
            after.blocks[0].as_paragraph().unwrap().inline_objects.len()
        );
    }

    #[test]
    fn plain_text_table_tab_separates_cells() {
        let mut d = DocumentTree::default();
        let cell = |s: &str| TableCell {
            props: CellProperties::default(),
            blocks: vec![Block::Paragraph(Paragraph {
                text: s.into(),
                ..Default::default()
            })],
            source_markup: None,
        };
        d.blocks.push_back(Block::Table(Table {
            grid: vec![6765, 6765],
            props: TableProperties::default(),
            rows: vec![
                TableRow {
                    props: RowProperties::default(),
                    cells: vec![cell("a"), cell("b")],
                    source_markup: None,
                },
                TableRow {
                    props: RowProperties::default(),
                    cells: vec![cell("c"), cell("d")],
                    source_markup: None,
                },
            ]
            .into(),
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }));
        assert_eq!(d.to_plain_text(), "a\tb\nc\td");
    }

    /* ---- Sprint 12 (#11): style cascade + shadow direct_overrides --- */

    /// Issue #21 — ModifyStyle mutates the definition and re-cascades
    /// every dependent paragraph, preserving direct overrides; #29 —
    /// the run half resolves through the chain.
    #[test]
    fn modify_style_recascades_and_flips_dirty() {
        let d = doc_with_heading_style();
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(0), 5);
        let d = d.set_paragraph_style(start, end, Some("Heading1".into()));
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().props.alignment,
            Some(Alignment::Center)
        );
        assert!(!d.styles_dirty, "reads never flip the writer gate");
        let d = d.modify_style(
            "Heading1",
            Some(ParaProperties {
                alignment: Some(Alignment::End),
                ..Default::default()
            }),
            Some(SpanStyle {
                bold: Some(true),
                font_size: Some(16.0),
                ..Default::default()
            }),
            None,
            None,
        );
        assert!(d.styles_dirty, "ModifyStyle must arm styles.xml regen");
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(
            p.props.alignment,
            Some(Alignment::End),
            "dependent paragraph re-cascaded"
        );
        let run = d.resolve_style_run_cascade(Some("Heading1"));
        assert_eq!(run.bold, Some(true));
        assert_eq!(run.font_size, Some(16.0));
        /* Unknown ids are a no-op clone. */
        let same = d.modify_style("Nope", None, None, None, None);
        assert_eq!(same.styles.len(), d.styles.len());
    }

    /// Issue #21 — a direct override survives a style mutation (the #11
    /// re-application discipline).
    #[test]
    fn modify_style_preserves_direct_overrides() {
        let d = doc_with_heading_style();
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(0), 5);
        let d = d.set_paragraph_style(start.clone(), end.clone(), Some("Heading1".into()));
        /* User sets an explicit alignment on top of the style. */
        let mut d = d;
        {
            let mut blocks = d.blocks.clone();
            let mut b = blocks[0].clone();
            if let Block::Paragraph(p) = &mut b {
                p.direct_overrides.alignment = Some(Alignment::Justify);
                recompute_paragraph_props(p, &d.styles, &d.style_defaults);
            }
            blocks.set(0, b);
            d.blocks = blocks;
        }
        let d = d.modify_style(
            "Heading1",
            Some(ParaProperties {
                alignment: Some(Alignment::End),
                ..Default::default()
            }),
            None,
            None,
            None,
        );
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().props.alignment,
            Some(Alignment::Justify),
            "direct override outranks the mutated style"
        );
    }

    fn doc_with_heading_style() -> DocumentTree {
        let mut d = DocumentTree::from_text("hello");
        d.styles.insert(
            "Heading1".into(),
            ParagraphStyle {
                id: "Heading1".into(),
                name: "Heading 1".into(),
                based_on: None,
                para: ParaProperties {
                    alignment: Some(Alignment::Center),
                    ..Default::default()
                },
                run: SpanStyle::default(),
                next: None,
                link: None,
                is_default: false,
                gallery: StyleGallery::default(),
                source_xml: None,
            },
        );
        d
    }

    #[test]
    fn apply_style_sets_style_id_and_props() {
        let d = doc_with_heading_style();
        let p0 = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let d = d.set_paragraph_style(p0.clone(), p0, Some("Heading1".into()));
        let p = d.nth_paragraph(0).expect("paragraph 0");
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
        assert_eq!(
            p.props.alignment,
            Some(Alignment::Center),
            "style cascade should fold into resolved props"
        );
    }

    #[test]
    fn direct_override_survives_subsequent_style_change() {
        /* Apply a direct alignment (Right) first; then apply
        Heading1 (which sets Center). The shadow approach must keep
        Right because direct_overrides win over the style cascade. */
        let d = doc_with_heading_style();
        let p0 = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let d = d.set_alignment(p0.clone(), p0.clone(), Alignment::End);
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.direct_overrides.alignment, Some(Alignment::End));
        let d = d.set_paragraph_style(p0.clone(), p0, Some("Heading1".into()));
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.style_id.as_deref(), Some("Heading1"));
        assert_eq!(
            p.props.alignment,
            Some(Alignment::End),
            "direct_overrides must win over style cascade"
        );
    }

    #[test]
    fn detach_style_falls_back_to_direct_overrides_only() {
        let d = doc_with_heading_style();
        let p0 = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let d = d.set_paragraph_style(p0.clone(), p0.clone(), Some("Heading1".into()));
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::Center)
        );
        let d = d.set_paragraph_style(p0.clone(), p0, None);
        assert_eq!(d.nth_paragraph(0).unwrap().style_id, None);
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            None,
            "detached style + no direct_overrides → default"
        );
    }

    #[test]
    fn style_cascade_walks_based_on_chain() {
        let mut d = DocumentTree::from_text("x");
        d.styles.insert(
            "Base".into(),
            ParagraphStyle {
                id: "Base".into(),
                name: "Base".into(),
                based_on: None,
                para: ParaProperties {
                    alignment: Some(Alignment::Center),
                    ..Default::default()
                },
                run: SpanStyle::default(),
                next: None,
                link: None,
                is_default: false,
                gallery: StyleGallery::default(),
                source_xml: None,
            },
        );
        d.styles.insert(
            "Child".into(),
            ParagraphStyle {
                id: "Child".into(),
                name: "Child".into(),
                based_on: Some("Base".into()),
                /* Child contributes direction; alignment inherits from Base. */
                para: ParaProperties {
                    direction: Some(TextDirection::Rtl),
                    ..Default::default()
                },
                run: SpanStyle::default(),
                next: None,
                link: None,
                is_default: false,
                gallery: StyleGallery::default(),
                source_xml: None,
            },
        );
        let p0 = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let d = d.set_paragraph_style(p0.clone(), p0, Some("Child".into()));
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.props.alignment, Some(Alignment::Center));
        assert_eq!(p.props.direction, Some(TextDirection::Rtl));
    }

    /* ---- Sprint 14 (#14): track-changes recording ----------------- */

    fn tracked_doc() -> DocumentTree {
        DocumentTree::from_text("hello")
    }

    fn pos0(off: u32) -> LogicalPos {
        LogicalPos {
            path: BlockPath::top(0),
            offset: off,
        }
    }

    #[test]
    fn tracked_insert_outside_revision_adds_insert_revision() {
        let d = tracked_doc();
        let d = d.tracked_insert_text(pos0(0), "X", "Alice".into(), "2026-01-01".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "Xhello");
        assert_eq!(p.revisions.len(), 1);
        assert_eq!(p.revisions[0].kind, RevisionKind::Insert);
        assert_eq!(p.revisions[0].start, 0);
        assert_eq!(p.revisions[0].end, 1);
        assert_eq!(p.revisions[0].author, "Alice");
    }

    #[test]
    fn tracked_insert_grows_adjacent_same_author_insert() {
        let d = tracked_doc();
        let d = d.tracked_insert_text(pos0(5), "A", "Alice".into(), "t1".into());
        /* Cursor now at offset 6; same author types another char. */
        let d = d.tracked_insert_text(pos0(6), "B", "Alice".into(), "t2".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "helloAB");
        assert_eq!(
            p.revisions.len(),
            1,
            "adjacent same-author Inserts must merge — got {:?}",
            p.revisions
        );
        assert_eq!(p.revisions[0].start, 5);
        assert_eq!(p.revisions[0].end, 7);
    }

    #[test]
    fn tracked_insert_inside_existing_insert_grows_it_no_new_revision() {
        let d = tracked_doc();
        let d = d.tracked_insert_text(pos0(5), "AAA", "Alice".into(), "t1".into());
        /* Type INSIDE the Insert at offset 6 (between AAA). */
        let d = d.tracked_insert_text(pos0(6), "Z", "Alice".into(), "t2".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "helloAZAA");
        assert_eq!(
            p.revisions.len(),
            1,
            "inside-Insert keystroke must grow the Insert, not split"
        );
        assert_eq!(p.revisions[0].kind, RevisionKind::Insert);
        assert_eq!(p.revisions[0].start, 5);
        assert_eq!(p.revisions[0].end, 9);
    }

    #[test]
    fn tracked_insert_inside_delete_splits_delete_and_adds_insert() {
        let d = tracked_doc();
        /* First mark "hello" entirely as a tracked Delete. */
        let d = d.tracked_delete_range(pos0(0), pos0(5), "Alice".into(), "t1".into());
        assert_eq!(
            d.nth_paragraph(0).unwrap().revisions.len(),
            1,
            "single Delete after mark"
        );
        /* Now type inside the Delete at offset 2 (between "he" and "llo"). */
        let d = d.tracked_insert_text(pos0(2), "X", "Alice".into(), "t2".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "heXllo");
        /* Expected: [0, 2) Delete (he) + [2, 3) Insert (X) + [3, 6) Delete (llo). */
        let kinds: Vec<_> = p
            .revisions
            .iter()
            .map(|r| (r.kind, r.start, r.end))
            .collect();
        assert!(
            kinds.contains(&(RevisionKind::Delete, 0, 2)),
            "left Delete half missing: {kinds:?}"
        );
        assert!(
            kinds.contains(&(RevisionKind::Delete, 3, 6)),
            "right Delete half missing: {kinds:?}"
        );
        assert!(
            kinds.contains(&(RevisionKind::Insert, 2, 3)),
            "Insert in gap missing: {kinds:?}"
        );
    }

    #[test]
    fn tracked_delete_marker_only_preserves_text() {
        let d = tracked_doc();
        let d = d.tracked_delete_range(pos0(0), pos0(3), "Alice".into(), "t1".into());
        let p = d.nth_paragraph(0).unwrap();
        /* Marker-only delete: text remains. */
        assert_eq!(p.text, "hello");
        assert_eq!(p.revisions.len(), 1);
        assert_eq!(p.revisions[0].kind, RevisionKind::Delete);
        assert_eq!(p.revisions[0].start, 0);
        assert_eq!(p.revisions[0].end, 3);
    }

    #[test]
    fn tracked_delete_inside_own_insert_shrinks_insert_removes_text() {
        let d = tracked_doc();
        /* Type 3 chars at offset 5 — Insert overlay covers [5, 8). */
        let d = d.tracked_insert_text(pos0(5), "ABC", "Alice".into(), "t1".into());
        assert_eq!(d.nth_paragraph(0).unwrap().text, "helloABC");
        /* Backspace one char (delete [7, 8)). Range is fully inside
        the same-author Insert → uninsert: text shrinks AND Insert
        end shifts left by 1. */
        let d = d.tracked_delete_range(pos0(7), pos0(8), "Alice".into(), "t2".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "helloAB");
        assert_eq!(p.revisions.len(), 1);
        assert_eq!(p.revisions[0].kind, RevisionKind::Insert);
        assert_eq!(p.revisions[0].start, 5);
        assert_eq!(p.revisions[0].end, 7);
    }

    /// Issue #265 — deleting the reviewer's own pending insertion must
    /// remap EVERY byte-offset table, not just style spans and the
    /// comment anchors (#252): a field, a hyperlink and a picture inside
    /// the removed insertion must leave no stale offsets, and undo must
    /// restore them.
    #[test]
    fn tracked_delete_own_insert_remaps_fields_hyperlinks_and_inline_objects() {
        let base = tracked_doc();
        let mut undo = UndoStack::new(base.clone(), 100);
        let inserted =
            base.tracked_insert_text(pos0(5), "PPPPLL\u{FFFC}", "Alice".into(), "t1".into());
        undo.push(inserted.clone());
        assert_eq!(
            inserted.nth_paragraph(0).unwrap().text,
            "helloPPPPLL\u{FFFC}"
        );
        /* Attach a field over "PPPP" [5, 9), a hyperlink over "LL"
        [9, 11), and a picture at the sentinel [11, 14) — all inside the
        pending Insert revision [5, 14) `tracked_insert_text` just
        recorded. */
        let mut blocks = inserted.blocks.clone();
        if let Block::Paragraph(p) = &mut blocks[0] {
            p.fields.push(Field {
                start: 5,
                end: 9,
                instruction: "PAGE".into(),
                span: None,
                source: None,
            });
            p.hyperlinks.push(Hyperlink {
                start: 9,
                end: 11,
                target: "https://example.com".into(),
                ..Default::default()
            });
            p.inline_objects.push(InlineObject {
                at: 11,
                kind: InlineKind::Image {
                    rel_id: "rId9".into(),
                    width_emu: 100,
                    height_emu: 100,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            });
        }
        let mut with_overlays = inserted;
        with_overlays.blocks = blocks;
        undo.push(with_overlays.clone());
        /* Delete the WHOLE pending insertion — the own-insertion
        (owning_insert) path. */
        let deleted =
            with_overlays.tracked_delete_range(pos0(5), pos0(14), "Alice".into(), "t2".into());
        undo.push(deleted.clone());
        let p = deleted.nth_paragraph(0).unwrap();
        assert_eq!(p.text, "hello");
        assert!(p.fields.is_empty(), "stale field: {:?}", p.fields);
        assert!(
            p.hyperlinks.is_empty(),
            "stale hyperlink: {:?}",
            p.hyperlinks
        );
        assert!(
            p.inline_objects.is_empty(),
            "stale inline object: {:?}",
            p.inline_objects
        );
        assert!(
            p.revisions.iter().all(|r| r.kind != RevisionKind::Insert),
            "the fully-removed Insert must not survive: {:?}",
            p.revisions
        );
        /* Undo restores the overlays and their text. */
        assert!(undo.undo());
        let restored = undo.current().nth_paragraph(0).unwrap();
        assert_eq!(restored.text, "helloPPPPLL\u{FFFC}");
        assert_eq!(restored.fields.len(), 1);
        assert_eq!(restored.hyperlinks.len(), 1);
        assert_eq!(restored.inline_objects.len(), 1);
    }

    #[test]
    fn tracked_delete_merges_adjacent_same_author_delete() {
        let d = tracked_doc();
        let d = d.tracked_delete_range(pos0(0), pos0(2), "Alice".into(), "t1".into());
        let d = d.tracked_delete_range(pos0(2), pos0(4), "Alice".into(), "t2".into());
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(
            p.revisions.len(),
            1,
            "adjacent same-author Deletes must merge"
        );
        assert_eq!(p.revisions[0].start, 0);
        assert_eq!(p.revisions[0].end, 4);
    }

    #[test]
    fn tracked_apply_style_carries_prev_attrs() {
        let d = tracked_doc();
        let bold = SpanStyle {
            bold: Some(true),
            ..Default::default()
        };
        let d = d.tracked_apply_style(pos0(0), pos0(5), bold, "Alice", "t1");
        let p = d.nth_paragraph(0).unwrap();
        let rev = p
            .revisions
            .iter()
            .find(|r| r.kind == RevisionKind::FormatChange);
        let rev = rev.expect("FormatChange revision present");
        assert_eq!(rev.start, 0);
        assert_eq!(rev.end, 5);
        assert_eq!(rev.prev_attrs, Some(SpanStyle::default()));
        assert_eq!(p.style_at(0).bold, Some(true));
    }

    #[test]
    fn undo_of_tracked_insert_restores_snapshot_no_counter_delete() {
        /* UndoStack is snapshot-based: undo restores the prior tree,
        which had no revisions. No counter-Delete should appear. */
        let initial = tracked_doc();
        let mut stack = UndoStack::new(initial.clone(), 100);
        let after_insert = initial.tracked_insert_text(pos0(0), "X", "Alice".into(), "t1".into());
        stack.push(after_insert);
        assert_eq!(stack.current().nth_paragraph(0).unwrap().text, "Xhello");
        assert_eq!(stack.current().nth_paragraph(0).unwrap().revisions.len(), 1);
        stack.undo();
        let p = stack.current().nth_paragraph(0).unwrap();
        assert_eq!(p.text, "hello");
        assert!(
            p.revisions.is_empty(),
            "undo of tracked insert must NOT leave a counter-Delete revision"
        );
    }

    /* ---- Sprint 10: section + cell read-back helpers --------------- */

    #[test]
    fn section_for_block_returns_default_a4_when_no_sections() {
        let d = DocumentTree::from_text("hello");
        let s = d.section_for_block(0);
        assert!((s.geometry.width - 595.3).abs() < 0.5);
        assert!((s.geometry.height - 841.9).abs() < 0.5);
        assert_eq!(s.columns.count, 1);
    }

    #[test]
    fn section_for_block_picks_matching_section() {
        /* Marker-model rewrite of the old range-stamped test (was
        `d.sections = vec![Section{0..1, narrow}, Section{1..5, a4}]`).
        The sole paragraph (index 0) closes the narrow section via its
        `section_end` marker; the trailing `body_section` (doc-wide
        a4 default) plays the role of the old second range — a query
        past the marker (block 2, which doesn't even exist in this
        1-paragraph doc) must still fall through to it, exactly as the
        old out-of-range `end_block: 5` did. */
        let mut d = DocumentTree::from_text("a");
        let mut narrow = PageGeometry::a4();
        narrow.margin_left = 36.0;
        if let Some(Block::Paragraph(p)) = d.blocks.get(0) {
            let mut p = p.clone();
            p.section_end = Some(Box::new(SectionProps {
                geometry: narrow,
                ..Default::default()
            }));
            d.blocks.set(0, Block::Paragraph(p));
        }
        d.body_section = SectionProps {
            geometry: PageGeometry::a4(),
            ..Default::default()
        };
        assert!((d.section_for_block(0).geometry.margin_left - 36.0).abs() < 0.1);
        assert!((d.section_for_block(2).geometry.margin_left - 72.0).abs() < 0.1);
    }

    /* ================================================================
    Phase 3 (#40) — paragraph-anchored section markers. Every rule in
    `Paragraph::section_end`'s doc comment has a regression test here.
    ================================================================ */

    /// Two-section fixture: paragraphs "a" | "b" "c", the marker on "a"
    /// carrying `margin_left = 30`, the body section stock A4 (72).
    fn two_section_doc() -> DocumentTree {
        let blocks = vec![
            Block::Paragraph(Paragraph {
                text: "a".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "b".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "c".into(),
                ..Default::default()
            }),
        ];
        let mut narrow = PageGeometry::a4();
        narrow.margin_left = 30.0;
        let sections = vec![
            Section {
                geometry: narrow,
                start_block: 0,
                end_block: 1,
                ..Default::default()
            },
            Section {
                start_block: 1,
                end_block: 3,
                ..Default::default()
            },
        ];
        DocumentTree::from_blocks_with_sections(blocks, sections)
    }

    #[test]
    fn from_blocks_with_sections_stamps_markers_and_body_section() {
        let d = two_section_doc();
        let marker = d
            .paragraph_at_path(&BlockPath::top(0))
            .and_then(|p| p.section_end.as_ref())
            .expect("paragraph 0 carries the interior section marker");
        assert!((marker.geometry.margin_left - 30.0).abs() < 0.1);
        /* Load-time stamping must not dirty the paragraph — its
        source_xml (when present) already carries the sectPr, and the
        writer passthrough must stay byte-stable. */
        assert!(!d.paragraph_at_path(&BlockPath::top(0)).unwrap().dirty);
        assert!((d.body_section.geometry.margin_left - 72.0).abs() < 0.1);
        let derived = d.effective_sections();
        assert_eq!(derived.len(), 2);
        assert_eq!((derived[0].start_block, derived[0].end_block), (0, 1));
        assert_eq!((derived[1].start_block, derived[1].end_block), (1, 3));
    }

    #[test]
    fn editing_above_a_boundary_keeps_section_coverage() {
        /* THE desync regression (pre-Phase-3 bug B1): pressing Enter in
        section 1 grew `blocks` without re-indexing later sections, so
        every block after the boundary fell under the wrong geometry.
        With markers the boundary rides its paragraph. */
        let d = two_section_doc();
        let split = d.split_paragraph(LogicalPos::new(BlockPath::top(0), 0));
        let derived = split.effective_sections();
        assert_eq!(derived.len(), 2, "boundary survived the split");
        /* The marker travelled with the RIGHT half (original mark), so
        section 1 now covers blocks [0, 2). */
        assert_eq!((derived[0].start_block, derived[0].end_block), (0, 2));
        assert_eq!((derived[1].start_block, derived[1].end_block), (2, 4));
        assert!((split.section_for_block(3).geometry.margin_left - 72.0).abs() < 0.1);
        assert!((split.section_for_block(1).geometry.margin_left - 30.0).abs() < 0.1);
    }

    #[test]
    fn split_at_moves_marker_to_right_half_only() {
        let mut p = Paragraph {
            text: "xy".into(),
            ..Default::default()
        };
        p.section_end = Some(Box::new(SectionProps::default()));
        let (left, right) = p.split_at(1);
        assert!(left.section_end.is_none(), "left half gets a fresh mark");
        assert!(right.section_end.is_some(), "original mark ends the right");
    }

    /// Issue #506 — an inline object travels with the half that holds its
    /// sentinel, the right half's re-based to it. The right half used to
    /// drop every object: Enter left of a picture lost it (an orphan
    /// U+FFFC stayed in the text) and a clipboard slice starting at a
    /// picture carried no picture.
    #[test]
    fn split_at_keeps_each_inline_object_with_its_sentinel() {
        let img = |rel: &str| ImageBlob {
            content_type: "image/png".into(),
            data: rel.as_bytes().to_vec().into(),
        };
        let at = |off: u32| LogicalPos::new(BlockPath::top(0), off);
        let d = DocumentTree::from_text("abcd")
            .insert_inline_image_at(at(3), img("r"), 9525, 9525)
            .insert_inline_image_at(at(1), img("l"), 9525, 9525);
        let p = d
            .paragraph_at_path(&BlockPath::top(0))
            .expect("paragraph")
            .clone();
        assert_eq!(p.text, "a\u{FFFC}bc\u{FFFC}d");
        let objects = |q: &Paragraph| q.inline_objects.iter().map(|o| o.at).collect::<Vec<_>>();
        assert_eq!(objects(&p), vec![1, 6]);
        for cut in [0_u32, 1, 4, 5, 6, 9, 10] {
            let (left, right) = p.split_at(cut);
            for (half, side) in [(&left, "left"), (&right, "right")] {
                let sentinels: Vec<u32> = half
                    .text
                    .match_indices('\u{FFFC}')
                    .map(|(i, _)| i as u32)
                    .collect();
                assert_eq!(
                    objects(half),
                    sentinels,
                    "cut {cut}: {side} half objects sit on its sentinels"
                );
            }
        }
        /* Enter left of the picture: the picture moves to the new paragraph. */
        let entered = d.split_paragraph(at(0));
        let second = entered
            .paragraph_at_path(&BlockPath::top(1))
            .expect("second");
        assert_eq!(
            objects(second),
            vec![1, 6],
            "both pictures survive the Enter"
        );
    }

    #[test]
    fn concat_takes_the_tail_marker_deleting_the_heads() {
        /* Deliberately inverted from concat's head-wins convention:
        merging deletes the HEAD's paragraph mark, so the head's
        section break dies and the TAIL's survives (Word: deleting a
        section break makes preceding text adopt the FOLLOWING
        section's properties). */
        let mut head = Paragraph {
            text: "h".into(),
            ..Default::default()
        };
        let mut head_props = SectionProps::default();
        head_props.geometry.margin_left = 30.0;
        head.section_end = Some(Box::new(head_props));
        let tail = Paragraph {
            text: "t".into(),
            ..Default::default()
        };
        let merged = head.concat(&tail);
        assert!(
            merged.section_end.is_none(),
            "head's break deleted; tail carried no marker"
        );

        let mut tail2 = Paragraph {
            text: "t".into(),
            ..Default::default()
        };
        let mut tail_props = SectionProps::default();
        tail_props.geometry.margin_left = 40.0;
        tail2.section_end = Some(Box::new(tail_props));
        let merged2 = head.concat(&tail2);
        let kept = merged2.section_end.expect("tail marker survives");
        assert!((kept.geometry.margin_left - 40.0).abs() < 0.1);
    }

    #[test]
    fn deleting_across_a_marker_merges_sections_following_props_win() {
        let d = two_section_doc();
        /* Delete from mid-"a" (the marker paragraph) into "b" — the
        marker paragraph's mark is consumed by the merge. */
        let merged = d.delete_range(
            LogicalPos::new(BlockPath::top(0), 0),
            LogicalPos::new(BlockPath::top(1), 0),
        );
        let derived = merged.effective_sections();
        assert_eq!(derived.len(), 1, "sections merged");
        assert!(
            (derived[0].geometry.margin_left - 72.0).abs() < 0.1,
            "following (body) section's geometry governs the merged range"
        );
    }

    #[test]
    fn blocks_put_in_transplant_no_section_break() {
        let d = two_section_doc();
        /* Copy a range covering the marker paragraph... */
        let fragment = d.slice_blocks(
            LogicalPos::new(BlockPath::top(0), 0),
            LogicalPos::new(BlockPath::top(1), 1),
        );
        let paras: Vec<Paragraph> = fragment
            .iter()
            .filter_map(|b| b.as_paragraph().cloned())
            .collect();
        assert_eq!(paras.len(), 2);
        /* ...and put it in at the document end: a break goes along only
        through the door that is for it (`section_copy_tests.rs`). */
        let before = d.effective_sections().len();
        let (pasted, _) = d.insert_rich(d.end_of_document(), &paras);
        assert_eq!(pasted.effective_sections().len(), before);
        let (pasted2, _) = d.insert_rich_blocks(d.end_of_document(), &fragment);
        assert_eq!(pasted2.effective_sections().len(), before);
    }

    #[test]
    fn fresh_document_section_setters_hit_body_section() {
        /* Pre-Phase-3 bug B2: on a fresh document (`sections` empty),
        SetPageMargins/SetPageOrientation/SetColumns silently no-opped.
        The always-present `body_section` makes them land. */
        let d = DocumentTree::from_text("hello");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let with_margins = d.set_section_margins_at(pos.clone(), 10.0, 20.0, 30.0, 40.0);
        let s = with_margins.section_for_block(0);
        assert!((s.geometry.margin_top - 10.0).abs() < 0.1);
        assert!((s.geometry.margin_left - 40.0).abs() < 0.1);

        let landscape = d.set_section_orientation_at(pos.clone(), true);
        let s = landscape.section_for_block(0);
        assert!(s.geometry.width > s.geometry.height);

        let cols = d.set_section_columns_at(pos, 2, 18.0);
        assert_eq!(cols.section_for_block(0).columns.count, 2);
    }

    #[test]
    fn interior_section_setter_mutates_the_marker_and_dirties_it() {
        let d = two_section_doc();
        let updated =
            d.set_section_margins_at(LogicalPos::new(BlockPath::top(0), 0), 5.0, 6.0, 7.0, 8.0);
        let marker_para = updated.paragraph_at_path(&BlockPath::top(0)).unwrap();
        let props = marker_para.section_end.as_ref().expect("marker survives");
        assert!((props.geometry.margin_top - 5.0).abs() < 0.1);
        assert!(
            marker_para.dirty,
            "writer must regenerate the pPr with the mutated sectPr"
        );
        /* The FOLLOWING section is untouched. */
        assert!((updated.section_for_block(2).geometry.margin_top - 72.0).abs() < 0.1);
    }

    #[test]
    fn marker_on_last_block_suppresses_empty_trailing_section() {
        let d = two_section_doc();
        /* Delete blocks 1..3 ("b", "c") so the marker paragraph "a"
        becomes the final block. */
        let truncated = d.delete_range(
            LogicalPos::new(BlockPath::top(0), 1),
            LogicalPos::new(BlockPath::top(2), 1),
        );
        let derived = truncated.effective_sections();
        assert!(
            !derived.iter().any(|s| s.end_block <= s.start_block),
            "no empty derived section: {derived:?}"
        );
    }

    #[test]
    fn insert_section_break_splits_and_stamps() {
        let d = DocumentTree::from_text("hello world");
        let broken =
            d.insert_section_break_at(LogicalPos::new(BlockPath::top(0), 5), SectionType::NextPage);
        let sections = broken.effective_sections();
        assert_eq!(sections.len(), 2);
        assert_eq!((sections[0].start_block, sections[0].end_block), (0, 1));
        assert_eq!((sections[1].start_block, sections[1].end_block), (1, 2));
        assert_eq!(broken.paragraph_text(0), Some("hello"));
        assert_eq!(broken.paragraph_text(1), Some(" world"));
        /* Both halves share the covering geometry (Word clones on
        insert). */
        assert!((sections[0].geometry.margin_left - 72.0).abs() < 0.1);
        assert!((sections[1].geometry.margin_left - 72.0).abs() < 0.1);
    }

    #[test]
    fn insert_continuous_break_types_the_following_section() {
        let d = DocumentTree::from_text("hello world");
        let broken = d.insert_section_break_at(
            LogicalPos::new(BlockPath::top(0), 5),
            SectionType::Continuous,
        );
        let sections = broken.effective_sections();
        assert_eq!(sections.len(), 2);
        assert_eq!(
            sections[0].section_type,
            SectionType::NextPage,
            "first half keeps the covering section's own start type"
        );
        assert_eq!(
            sections[1].section_type,
            SectionType::Continuous,
            "<w:type> describes how the section it OPENS begins"
        );
    }

    #[test]
    fn insert_break_targets_the_covering_sections_own_terminal() {
        /* A | B | C — critic Q2's off-by-one-section hazard: a break
        inside B must retype B's OWN terminal, never C's storage. */
        let d = two_section_doc(); /* A = [0,1) narrow-marker, B = body [1,3) */
        let broken = d.insert_section_break_at(
            LogicalPos::new(BlockPath::top(1), 1),
            SectionType::Continuous,
        );
        let sections = broken.effective_sections();
        assert_eq!(sections.len(), 3);
        /* A untouched. */
        assert!((sections[0].geometry.margin_left - 30.0).abs() < 0.1);
        assert_eq!(sections[0].section_type, SectionType::NextPage);
        /* B's first half: new marker, B's original start type. */
        assert_eq!(sections[1].section_type, SectionType::NextPage);
        /* B's second half (closed by body_section) starts continuous. */
        assert_eq!(sections[2].section_type, SectionType::Continuous);
        assert_eq!(broken.body_section.section_type, SectionType::Continuous);
    }

    #[test]
    fn insert_break_on_a_marker_paragraph_itself() {
        /* Splitting the marker paragraph: the original marker rides the
        right half; the new marker lands on the left; the right-half
        marker (the covering section's own terminal) takes the kind. */
        let d = two_section_doc();
        let broken = d.insert_section_break_at(
            LogicalPos::new(BlockPath::top(0), 1),
            SectionType::Continuous,
        );
        let sections = broken.effective_sections();
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[1].section_type, SectionType::Continuous);
        /* The old narrow geometry now closes section 2 (the original
        marker, retyped). */
        assert!((sections[1].geometry.margin_left - 30.0).abs() < 0.1);
        /* Body section untouched. */
        assert_eq!(broken.body_section.section_type, SectionType::NextPage);
    }

    #[test]
    fn insert_break_inside_a_table_cell_is_rejected() {
        let mut d = DocumentTree::from_text("body");
        d.blocks.push_back(Block::Table(Table {
            grid: vec![2000],
            props: TableProperties::default(),
            rows: vec![TableRow {
                props: RowProperties::default(),
                cells: vec![TableCell {
                    props: CellProperties::default(),
                    blocks: vec![Block::Paragraph(Paragraph {
                        text: "cell".into(),
                        ..Default::default()
                    })],
                    source_markup: None,
                }],
                source_markup: None,
            }]
            .into(),
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }));
        let cell_pos = LogicalPos::new(
            BlockPath::top(1)
                .push(PathStep::Cell { row: 0, col: 0 })
                .push(PathStep::Block(0)),
            0,
        );
        let out = d.insert_section_break_at(cell_pos, SectionType::NextPage);
        assert_eq!(out.effective_sections().len(), 1, "no section created");
        assert_eq!(out.block_count(), d.block_count(), "no split happened");
    }

    #[test]
    fn document_tree_default_body_section_is_a4() {
        /* Guards the indirect Default chain: if PageGeometry ever gains
        a derived (zeroed) Default, a fresh document would silently lay
        out on a 0x0 page. */
        let d = DocumentTree::default();
        assert!((d.body_section.geometry.width - 595.3).abs() < 0.5);
        assert!((d.body_section.geometry.height - 841.9).abs() < 0.5);
        let derived = d.effective_sections();
        assert_eq!(derived.len(), 1, "empty doc still derives one section");
    }

    #[test]
    fn formatting_a_marker_paragraph_keeps_the_break() {
        let d = two_section_doc();
        let marker_para = d.paragraph_at_path(&BlockPath::top(0)).unwrap();
        let styled = marker_para.apply_style(
            0,
            1,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        assert!(styled.section_end.is_some(), "apply_style preserves marker");
        let deleted = marker_para.delete_text(0, 1);
        assert!(
            deleted.section_end.is_some(),
            "in-paragraph deletion preserves the mark's marker"
        );
    }

    #[test]
    fn innermost_cell_props_returns_none_outside_table() {
        let d = DocumentTree::from_text("hello");
        let path = BlockPath::top(0);
        assert!(d.innermost_cell_props_at(&path).is_none());
    }

    #[test]
    fn innermost_cell_props_finds_cell_at_top_level_table() {
        let mut d = DocumentTree::default();
        let mut cell = TableCell {
            props: CellProperties::default(),
            blocks: vec![Block::Paragraph(Paragraph {
                text: "x".into(),
                ..Default::default()
            })],
            source_markup: None,
        };
        cell.props.shading = Some([0xff, 0, 0, 0xff]);
        d.blocks.push_back(Block::Table(Table {
            grid: vec![6765],
            props: TableProperties::default(),
            rows: vec![TableRow {
                props: RowProperties::default(),
                cells: vec![cell],
                source_markup: None,
            }]
            .into(),
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }));
        let path = BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
            ],
        };
        let props = d.innermost_cell_props_at(&path).expect("cell resolved");
        assert_eq!(props.shading, Some([0xff, 0, 0, 0xff]));
    }

    #[test]
    fn insert_into_empty() {
        let d = DocumentTree::new();
        let d = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            "hello",
        );
        assert_eq!(d.paragraph_text(0), Some("hello"));
    }

    #[test]
    fn insert_mid_paragraph() {
        let d = DocumentTree::from_text("hello world");
        let d = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            ",",
        );
        assert_eq!(d.paragraph_text(0), Some("hello, world"));
    }

    #[test]
    fn apply_style_creates_span() {
        let doc = DocumentTree::from_text("hello world");
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                font_size: Some(20.0),
                color: None,
                ..Default::default()
            },
        );
        let spans = &doc.nth_paragraph(0).unwrap().spans;
        assert_eq!(spans.len(), 1);
        assert_eq!(
            spans[0],
            StyleRun {
                start: 0,
                end: 5,
                style: SpanStyle {
                    font_size: Some(20.0),
                    color: None,
                    ..Default::default()
                },
            }
        );
    }

    /// Issue #56 — applying character formatting must never drop a
    /// hyperlink overlay AND its tracked-change revisions; `apply_style`
    /// doesn't touch `text`, so both overlays' byte ranges are still valid
    /// after the patch (the epic's manual-QA scenario: a hyperlink +
    /// Track Changes revision surviving a style apply).
    #[test]
    fn apply_style_preserves_hyperlink_overlay() {
        let mut doc = DocumentTree::from_text("hello world");
        let mut para = doc.nth_paragraph(0).unwrap().clone();
        para.hyperlinks.push(Hyperlink {
            start: 0,
            end: 5,
            target: "https://example.com".to_string(),
            ..Default::default()
        });
        para.revisions.push(Revision {
            start: 6,
            end: 11,
            kind: RevisionKind::Insert,
            author: "Reviewer".to_string(),
            date: "2026-01-01T00:00:00Z".to_string(),
            id: Some(1),
            prev_attrs: None,
            move_name: None,
        });
        doc.blocks[0] = Block::Paragraph(para);

        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let revisions = &doc.nth_paragraph(0).unwrap().revisions;
        assert_eq!(
            revisions.len(),
            1,
            "tracked-change revision must survive a style apply"
        );
        assert_eq!(revisions[0].author, "Reviewer");
        let hyperlinks = &doc.nth_paragraph(0).unwrap().hyperlinks;
        assert_eq!(hyperlinks.len(), 1, "hyperlink must survive a style apply");
        assert_eq!(hyperlinks[0].target, "https://example.com");
    }

    /// Issue #56 — a `style_id`-bound paragraph must keep its `<w:pStyle>`
    /// binding after direct formatting, and the cascade must still resolve
    /// through it (pins the #29 cascade path against regressing here).
    #[test]
    fn apply_style_preserves_style_id_and_cascade_still_resolves() {
        let mut doc = DocumentTree::from_text("hello world");
        doc.styles.insert(
            "Heading1".to_string(),
            ParagraphStyle {
                id: "Heading1".to_string(),
                name: "Heading 1".to_string(),
                based_on: None,
                para: ParaProperties {
                    alignment: Some(Alignment::Center),
                    ..Default::default()
                },
                run: SpanStyle::default(),
                next: None,
                link: None,
                is_default: false,
                gallery: StyleGallery::default(),
                source_xml: None,
            },
        );
        let mut para = doc.nth_paragraph(0).unwrap().clone();
        para.style_id = Some("Heading1".to_string());
        doc.blocks[0] = Block::Paragraph(para);

        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let style_id = doc.nth_paragraph(0).unwrap().style_id.clone();
        assert_eq!(
            style_id.as_deref(),
            Some("Heading1"),
            "style_id must survive a style apply"
        );
        assert_eq!(
            doc.resolve_style_cascade(style_id.as_deref()).alignment,
            Some(Alignment::Center),
            "the cascade must still resolve through the preserved style_id"
        );
    }

    #[test]
    fn overlapping_styles_split_and_merge() {
        let doc = DocumentTree::from_text("hello world");
        let red = SpanStyle {
            font_size: None,
            color: Some([255, 0, 0, 255]),
            ..Default::default()
        };
        let big = SpanStyle {
            font_size: Some(30.0),
            color: None,
            ..Default::default()
        };
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 8,
            },
            red.clone(),
        );
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 4,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 11,
            },
            big.clone(),
        );
        let spans = &doc.nth_paragraph(0).unwrap().spans;
        /* [0,4) red ; [4,8) red+big ; [8,11) big */
        assert_eq!(spans.len(), 3);
        assert_eq!((spans[0].start, spans[0].end), (0, 4));
        assert_eq!(spans[0].style, red);
        assert_eq!((spans[1].start, spans[1].end), (4, 8));
        assert_eq!(
            spans[1].style,
            SpanStyle {
                font_size: Some(30.0),
                color: Some([255, 0, 0, 255]),
                ..Default::default()
            }
        );
        assert_eq!((spans[2].start, spans[2].end), (8, 11));
        assert_eq!(spans[2].style, big);
    }

    /// Issue #84 — a grab bag is an opaque attachment on the span style:
    /// it rides every clone, never merges across spans that differ only
    /// by bag, and is never inherited by a formatting patch.
    #[test]
    fn grab_bag_survives_split_merge_and_formatting() {
        fn bag(frag: &str) -> Option<Box<GrabBag>> {
            let mut slot = None;
            GrabBag::push_into(&mut slot, frag.as_bytes().to_vec());
            slot
        }
        let bold = |b: Option<Box<GrabBag>>| SpanStyle {
            bold: Some(true),
            grab_bag: b,
            ..Default::default()
        };
        let para = Paragraph {
            text: "abcdef".into(),
            spans: vec![
                StyleRun {
                    start: 0,
                    end: 3,
                    style: bold(bag("<w:lang w:val=\"en-GB\"/>")),
                },
                StyleRun {
                    start: 3,
                    end: 6,
                    style: bold(bag("<w:lang w:val=\"ar-SA\"/>")),
                },
            ],
            ..Default::default()
        };

        /* A patch over both spans re-derives every interval; the two are
        identical in modeled fields but differ by bag, so they must NOT
        coalesce, and each keeps its own bag. */
        let italic = SpanStyle {
            italic: Some(true),
            ..Default::default()
        };
        let p = para.apply_style(0, 6, italic.clone());
        assert_eq!(p.spans.len(), 2, "byte-different bags never merge");
        assert_eq!(p.spans[0].style.italic, Some(true));
        assert_eq!(p.spans[0].style.grab_bag, bag("<w:lang w:val=\"en-GB\"/>"));
        assert_eq!(p.spans[1].style.grab_bag, bag("<w:lang w:val=\"ar-SA\"/>"));

        /* Byte-equal bags DO merge. */
        let mut same = para.clone();
        same.spans[1].style.grab_bag = bag("<w:lang w:val=\"en-GB\"/>");
        let p = same.apply_style(0, 6, italic);
        assert_eq!(p.spans.len(), 1, "byte-equal bags coalesce");
        assert_eq!(p.spans[0].style.grab_bag, bag("<w:lang w:val=\"en-GB\"/>"));

        /* Splitting inside a span clones the bag to both halves. */
        let (l, r) = para.split_at(1);
        assert_eq!(l.spans[0].style.grab_bag, bag("<w:lang w:val=\"en-GB\"/>"));
        assert_eq!(r.spans[0].style.grab_bag, bag("<w:lang w:val=\"en-GB\"/>"));
        assert_eq!(r.spans[1].style.grab_bag, bag("<w:lang w:val=\"ar-SA\"/>"));

        /* Merge precedence: the patch's bag wins when it has one, else the
        receiver keeps its own — a cascade baseline never carries one, so
        a direct `<w:rPr>` bag always comes through unchanged. */
        let base = bold(bag("<w:base/>"));
        assert_eq!(
            base.clone().merged_with(SpanStyle::default()).grab_bag,
            bag("<w:base/>")
        );
        assert_eq!(
            SpanStyle::default().merged_with(base.clone()).grab_bag,
            bag("<w:base/>")
        );
        assert_eq!(
            base.merged_with(bold(bag("<w:direct/>"))).grab_bag,
            bag("<w:direct/>")
        );
        let pp = ParaProperties {
            grab_bag: bag("<w:framePr/>"),
            ..Default::default()
        };
        assert_eq!(
            ParaProperties::default().merged_with(pp.clone()).grab_bag,
            bag("<w:framePr/>")
        );
        assert_eq!(
            pp.merged_with(ParaProperties::default()).grab_bag,
            bag("<w:framePr/>")
        );
    }

    /// Issue #84 — paragraph-level bags ride `props` through split /
    /// concat like every other paragraph property.
    #[test]
    fn paragraph_grab_bag_rides_split_and_concat() {
        let mut slot = None;
        GrabBag::push_into(&mut slot, b"<w:cnfStyle w:val=\"1\"/>".to_vec());
        let para = Paragraph {
            text: "hello".into(),
            props: ParaProperties {
                grab_bag: slot.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (l, r) = para.split_at(2);
        assert_eq!(l.props.grab_bag, slot);
        assert_eq!(r.props.grab_bag, slot);
        let joined = l.concat(&r);
        assert_eq!(joined.props.grab_bag, slot);
        assert_eq!(joined.text, "hello");
    }

    #[test]
    fn insert_shifts_spans() {
        let doc = DocumentTree::from_text("abcdef");
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 2,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 4,
            },
            SpanStyle {
                font_size: None,
                color: Some([1, 2, 3, 255]),
                ..Default::default()
            },
        );
        let doc = doc.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            "XX",
        );
        let span = doc.nth_paragraph(0).unwrap().spans[0].clone();
        assert_eq!((span.start, span.end), (4, 6));
    }

    #[test]
    fn word_bounds_latin() {
        let p = Paragraph {
            text: "hello world".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        /* Issue #598 — a word carries its trailing space (memo §6). */
        assert_eq!(p.word_bounds(2), (0, 6));
        assert_eq!(p.word_bounds(0), (0, 6));
        assert_eq!(p.word_bounds(5), (0, 6)); // on the space: the word it trails
        assert_eq!(p.word_bounds(8), (6, 11));
        assert_eq!(p.word_bounds(11), (6, 11)); // end of text → last word
    }

    #[test]
    fn word_bounds_arabic() {
        /* "مرحبا بالعالم" — 5-char word, space, 7-char word; 2 bytes/char. */
        let p = Paragraph {
            text: "مرحبا بالعالم".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        assert_eq!(p.word_bounds(4), (0, 11));
        assert_eq!(p.word_bounds(0), (0, 11));
        assert_eq!(p.word_bounds(12), (11, 25)); // mid-char offset clamps
    }

    #[test]
    fn word_bounds_empty() {
        let p = Paragraph {
            text: String::new(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        assert_eq!(p.word_bounds(0), (0, 0));
    }

    #[test]
    fn delete_within_paragraph() {
        let d = DocumentTree::from_text("hello world");
        let d = d.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 11,
            },
        );
        assert_eq!(d.paragraph_text(0), Some("hello"));
    }

    #[test]
    fn delete_merges_paragraphs() {
        let d = DocumentTree::from_paragraphs(["abc".to_string(), "def".to_string()]);
        let d = d.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
        );
        assert_eq!(d.paragraph_count(), 1);
        assert_eq!(d.paragraph_text(0), Some("abcdef"));
    }

    #[test]
    fn delete_clips_spans() {
        let doc = DocumentTree::from_text("hello world");
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                font_size: Some(20.0),
                color: None,
                ..Default::default()
            },
        );
        let doc = doc.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
        );
        assert_eq!(doc.paragraph_text(0), Some("hel world"));
        let spans = &doc.nth_paragraph(0).unwrap().spans;
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start, spans[0].end), (0, 3));
    }

    #[test]
    fn split_paragraph_in_two() {
        let d = DocumentTree::from_text("hello world");
        let d = d.split_paragraph(LogicalPos {
            path: BlockPath::top(0),
            offset: 5,
        });
        assert_eq!(d.paragraph_count(), 2);
        assert_eq!(d.paragraph_text(0), Some("hello"));
        assert_eq!(d.paragraph_text(1), Some(" world"));
    }

    #[test]
    fn prev_next_offset_utf8() {
        /* "a"=1 byte, "م"=2 bytes, "b"=1 byte → grapheme boundaries 0,1,3,4. */
        let p = Paragraph {
            text: "aمb".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        assert_eq!(p.next_offset(0), 1);
        assert_eq!(p.next_offset(1), 3);
        assert_eq!(p.prev_offset(4), 3);
        assert_eq!(p.prev_offset(3), 1);
    }

    /// Audit gap B.H1 — `prev_offset` / `next_offset` step by UAX-#29
    /// extended grapheme cluster, not Unicode scalar. The Arabic letter
    /// `ي` plus FATHATAN diacritic `ً` forms one user-perceived
    /// character (two `char`s, four UTF-8 bytes); the arrows and a forward
    /// Delete step over it whole (a Backspace takes the mark alone:
    /// `backspace_tests`).
    #[test]
    fn prev_next_offset_step_grapheme_cluster() {
        /* Byte map for "aيًb":
          0: 'a'                              (1 byte)
          1: 'ي'         start of cluster    (2 bytes)
          3: ARABIC FATHATAN U+064B          (2 bytes, combining)
          5: 'b'                              (1 byte)
          6: end
        The يً cluster spans bytes 1..5. */
        let p = Paragraph {
            text: "aيًb".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        /* Forward from 'a' jumps over the whole يً cluster, not just 'ي'. */
        assert_eq!(p.next_offset(1), 5, "forward must skip the FATHATAN");
        /* Backward from 'b' jumps over both letters of the cluster. */
        assert_eq!(p.prev_offset(5), 1, "backward must skip the FATHATAN");
        /* Edges still pin / clamp. */
        assert_eq!(p.prev_offset(0), 0);
        assert_eq!(p.next_offset(6), 6);
    }

    #[test]
    fn text_range_within_and_across() {
        let d = DocumentTree::from_paragraphs(["hello world".to_string(), "second".to_string()]);
        assert_eq!(
            d.text_range(
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: 0
                },
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: 5
                },
            ),
            "hello"
        );
        assert_eq!(
            d.text_range(
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: 6
                },
                LogicalPos {
                    path: BlockPath::top(1),
                    offset: 6
                },
            ),
            "world\nsecond"
        );
        /* reversed args normalize to document order */
        assert_eq!(
            d.text_range(
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: 5
                },
                LogicalPos {
                    path: BlockPath::top(0),
                    offset: 0
                },
            ),
            "hello"
        );
    }

    #[test]
    fn apply_style_bold_italic_underline() {
        let doc = DocumentTree::from_text("hello world");
        /* Apply bold over [0,5). */
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(doc.nth_paragraph(0).unwrap().spans.len(), 1);
        assert_eq!(
            doc.nth_paragraph(0).unwrap().spans[0].style.bold,
            Some(true)
        );
        /* Overlay italic + underline on the same range — they merge in. */
        let doc = doc.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 5,
            },
            SpanStyle {
                italic: Some(true),
                underline: Some(UnderlineStyle::Single),
                ..Default::default()
            },
        );
        let style = doc.nth_paragraph(0).unwrap().style_at(2);
        assert_eq!(style.bold, Some(true));
        assert_eq!(style.italic, Some(true));
        assert_eq!(style.underline, Some(UnderlineStyle::Single));
        /* Outside the styled range — unstyled. */
        assert_eq!(
            doc.nth_paragraph(0).unwrap().style_at(8),
            SpanStyle::default()
        );
    }

    #[test]
    fn undo_redo_cycle() {
        let initial = DocumentTree::from_text("abc");
        let mut undo = UndoStack::new(initial.clone(), 16);

        let d2 = initial.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            "def",
        );
        undo.push(d2.clone());
        assert_eq!(undo.current().paragraph_text(0), Some("abcdef"));

        let d3 = d2.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 6,
            },
            "ghi",
        );
        undo.push(d3.clone());
        assert_eq!(undo.current().paragraph_text(0), Some("abcdefghi"));

        undo.undo();
        assert_eq!(undo.current().paragraph_text(0), Some("abcdef"));
        undo.undo();
        assert_eq!(undo.current().paragraph_text(0), Some("abc"));
        assert!(!undo.can_undo());

        undo.redo();
        assert_eq!(undo.current().paragraph_text(0), Some("abcdef"));
    }

    #[test]
    fn set_alignment_marks_spanned_paragraphs() {
        let d = DocumentTree::from_paragraphs(["a".into(), "b".into(), "c".into()]);
        let d = d.set_alignment(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
            Alignment::Center,
        );
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::Center)
        );
        assert_eq!(
            d.nth_paragraph(1).unwrap().props.alignment,
            Some(Alignment::Center)
        );
        /* outside the range — untouched */
        assert_eq!(d.nth_paragraph(2).unwrap().props.alignment, None);
    }

    #[test]
    fn set_direction_marks_spanned_paragraphs() {
        let d = DocumentTree::from_paragraphs(["a".into(), "b".into(), "c".into()]);
        let d = d.set_direction(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
            TextDirection::Rtl,
        );
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.direction,
            Some(TextDirection::Rtl)
        );
        assert_eq!(
            d.nth_paragraph(1).unwrap().props.direction,
            Some(TextDirection::Rtl)
        );
        /* outside the range — untouched */
        assert_eq!(d.nth_paragraph(2).unwrap().props.direction, None);
    }

    #[test]
    fn set_paragraph_indent_allows_negative_outdent() {
        /* Bug B — negative `<w:start>` / `<w:end>` are first-class outdents
        (ECMA-376 ST_SignedTwipsMeasure). The `.max(0.0)` floor used to
        clobber them to zero, making the grey-margin drag a no-op. */
        let d = DocumentTree::from_paragraphs(["a".into(), "b".into()]);
        let d = d.set_paragraph_indent(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            -18.0, // start: 18 pt outdent
            -6.0,  // end: 6 pt outdent
            -12.0, // first-line: negative ⇒ hanging
        );
        let ind = d.nth_paragraph(0).unwrap().props.indent;
        assert_eq!(ind.start_twips, -360, "negative start survives (−18 pt)");
        assert_eq!(ind.end_twips, -120, "negative end survives (−6 pt)");
        /* first_line stays signed only through the firstLine/hanging split:
        the magnitude is stored non-negative in `hanging_twips`. */
        assert_eq!(ind.first_line_twips, 0);
        assert_eq!(
            ind.hanging_twips, 240,
            "negative first-line ⇒ hanging (12 pt)"
        );
    }

    #[test]
    fn alignment_survives_text_edits() {
        let d = DocumentTree::from_text("hello world");
        let d = d.set_alignment(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            Alignment::End,
        );
        /* insertion clones the paragraph in place — alignment rides along */
        let d = d.insert_text(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            "X",
        );
        assert_eq!(d.paragraph_text(0), Some("Xhello world"));
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::End)
        );
        /* a style change preserves alignment */
        let d = d.apply_style(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::End)
        );
        /* and so does a deletion */
        let d = d.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 1,
            },
        );
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::End)
        );
    }

    #[test]
    fn split_paragraph_inherits_alignment() {
        let d = DocumentTree::from_text("hello world");
        let d = d.set_alignment(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            Alignment::Center,
        );
        let d = d.split_paragraph(LogicalPos {
            path: BlockPath::top(0),
            offset: 5,
        });
        assert_eq!(d.paragraph_count(), 2);
        /* both halves carry the original paragraph's alignment */
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::Center)
        );
        assert_eq!(
            d.nth_paragraph(1).unwrap().props.alignment,
            Some(Alignment::Center)
        );
    }

    #[test]
    fn merge_keeps_first_paragraph_alignment() {
        let d = DocumentTree::from_paragraphs(["abc".into(), "def".into()]);
        let d = d.set_alignment(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            Alignment::Center,
        );
        let d = d.set_alignment(
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
            Alignment::End,
        );
        /* deleting the paragraph break merges the two */
        let d = d.delete_range(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0,
            },
        );
        assert_eq!(d.paragraph_count(), 1);
        assert_eq!(d.paragraph_text(0), Some("abcdef"));
        /* the surviving paragraph keeps the first paragraph's alignment */
        assert_eq!(
            d.nth_paragraph(0).unwrap().props.alignment,
            Some(Alignment::Center)
        );
    }

    #[test]
    fn insert_multiline_single_line_is_plain_insert() {
        let d = DocumentTree::from_text("abcd");
        let (d, caret) = d.insert_multiline(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 2,
            },
            "XY",
        );
        assert_eq!(d.paragraph_count(), 1);
        assert_eq!(d.paragraph_text(0), Some("abXYcd"));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(0),
                offset: 4
            }
        );
    }

    #[test]
    fn insert_multiline_splits_into_paragraphs() {
        let d = DocumentTree::from_text("abcd");
        let (d, caret) = d.insert_multiline(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 2,
            },
            "L0\nL1\nL2",
        );
        assert_eq!(d.paragraph_count(), 3);
        /* the original paragraph splits around the caret; the tail rides the
        last pasted line's paragraph */
        assert_eq!(d.paragraph_text(0), Some("abL0"));
        assert_eq!(d.paragraph_text(1), Some("L1"));
        assert_eq!(d.paragraph_text(2), Some("L2cd"));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(2),
                offset: 2
            }
        );
    }

    #[test]
    fn insert_multiline_normalizes_crlf_and_cr() {
        let d = DocumentTree::from_text("");
        let (d, _) = d.insert_multiline(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 0,
            },
            "a\r\nb\rc",
        );
        assert_eq!(d.paragraph_count(), 3);
        assert_eq!(d.paragraph_text(0), Some("a"));
        assert_eq!(d.paragraph_text(1), Some("b"));
        assert_eq!(d.paragraph_text(2), Some("c"));
    }

    #[test]
    fn insert_multiline_trailing_newline_makes_empty_paragraph() {
        let d = DocumentTree::from_text("xy");
        let (d, caret) = d.insert_multiline(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 2,
            },
            "Z\n",
        );
        assert_eq!(d.paragraph_count(), 2);
        assert_eq!(d.paragraph_text(0), Some("xyZ"));
        assert_eq!(d.paragraph_text(1), Some(""));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(1),
                offset: 0
            }
        );
    }

    #[test]
    fn insert_multiline_into_second_paragraph() {
        let d = DocumentTree::from_paragraphs(["first".to_string(), "second".to_string()]);
        let (d, caret) = d.insert_multiline(
            LogicalPos {
                path: BlockPath::top(1),
                offset: 3,
            },
            "A\nB",
        );
        assert_eq!(d.paragraph_count(), 3);
        assert_eq!(d.paragraph_text(0), Some("first"));
        assert_eq!(d.paragraph_text(1), Some("secA"));
        assert_eq!(d.paragraph_text(2), Some("Bond"));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(2),
                offset: 1
            }
        );
    }

    #[test]
    fn slice_single_paragraph_clips_and_shifts_spans() {
        /* "hello world" with bold over "world" (bytes 6-11). */
        let bold = SpanStyle {
            bold: Some(true),
            ..Default::default()
        };
        let para = Paragraph {
            text: "hello world".into(),
            spans: vec![StyleRun {
                start: 6,
                end: 11,
                style: bold.clone(),
            }],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        };
        let doc = DocumentTree::from_rich_paragraphs([para]);
        /* Slice "lo wor" (bytes 3-9) — the bold span clips to 3-6, local. */
        let cut = doc.slice_blocks(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 3,
            },
            LogicalPos {
                path: BlockPath::top(0),
                offset: 9,
            },
        );
        assert_eq!(cut.len(), 1);
        let cut = cut[0].as_paragraph().expect("a paragraph");
        assert_eq!(cut.text, "lo wor");
        assert_eq!(
            cut.spans,
            vec![StyleRun {
                start: 3,
                end: 6,
                style: bold,
            }]
        );
    }

    #[test]
    fn insert_rich_single_paragraph_merges_inline() {
        let doc = DocumentTree::from_text("hello world");
        let frag = vec![Paragraph {
            text: "BRAVE ".into(),
            spans: vec![],
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: Vec::new(),
            hyperlinks: Vec::new(),
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            changed: Vec::new(),
            mark_style: None,
        }];
        let (out, caret) = doc.insert_rich(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 6,
            },
            &frag,
        );
        assert_eq!(out.paragraph_count(), 1);
        assert_eq!(out.paragraph_text(0), Some("hello BRAVE world"));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(0),
                offset: 12
            }
        );
    }

    #[test]
    fn insert_rich_multi_paragraph_splices_and_keeps_spans() {
        let doc = DocumentTree::from_text("ABCD");
        let bold = SpanStyle {
            bold: Some(true),
            ..Default::default()
        };
        let frag = vec![
            Paragraph {
                text: "one".into(),
                spans: vec![],
                props: ParaProperties::default(),
                list_item: None,
                resolved_marker: None,
                resolved_list_indent: None,
                dirty: false,
                source_xml: None,
                inline_objects: Vec::new(),
                hyperlinks: Vec::new(),
                revisions: Vec::new(),
                fields: Vec::new(),
                style_id: None,
                direct_overrides: ParaProperties::default(),
                section_end: None,
                bookmarks: Vec::new(),
                body_xml: None,
                source_markup: None,
                mark_revisions: Vec::new(),
                changed: Vec::new(),
                mark_style: None,
            },
            Paragraph {
                text: "two".into(),
                spans: vec![StyleRun {
                    start: 0,
                    end: 3,
                    style: bold,
                }],
                props: ParaProperties::default(),
                list_item: None,
                resolved_marker: None,
                resolved_list_indent: None,
                dirty: false,
                source_xml: None,
                inline_objects: Vec::new(),
                hyperlinks: Vec::new(),
                revisions: Vec::new(),
                fields: Vec::new(),
                style_id: None,
                direct_overrides: ParaProperties::default(),
                section_end: None,
                bookmarks: Vec::new(),
                body_xml: None,
                source_markup: None,
                mark_revisions: Vec::new(),
                changed: Vec::new(),
                mark_style: None,
            },
        ];
        let (out, caret) = doc.insert_rich(
            LogicalPos {
                path: BlockPath::top(0),
                offset: 2,
            },
            &frag,
        );
        assert_eq!(out.paragraph_count(), 2);
        assert_eq!(out.paragraph_text(0), Some("ABone"));
        assert_eq!(out.paragraph_text(1), Some("twoCD"));
        assert_eq!(
            caret,
            LogicalPos {
                path: BlockPath::top(1),
                offset: 3
            }
        );
        assert_eq!(out.nth_paragraph(1).unwrap().style_at(0).bold, Some(true));
        assert_eq!(out.nth_paragraph(1).unwrap().style_at(3).bold, None);
    }

    /* ---- Phase 5 PR 3: table command suite ------------------------- */

    #[test]
    fn insert_table_synthesises_dirty_block_with_no_source() {
        let d = DocumentTree::from_text("hello");
        let d = d.insert_table(BlockPath::top(1), 2, 3);
        /* 3 blocks: "hello" + table + auto-appended trailing empty
        paragraph (the OOXML-mandated escape paragraph). */
        assert_eq!(d.blocks.len(), 3);
        let t = d.blocks[1].as_table().expect("Block::Table");
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0].cells.len(), 3);
        assert_eq!(t.grid.len(), 3);
        assert!(t.dirty, "synthesised tables must regen on save");
        assert!(t.source_xml.is_none());
        assert!(
            d.blocks[2]
                .as_paragraph()
                .is_some_and(|p| p.text.is_empty()),
            "trailing escape paragraph"
        );
    }

    /// PR 4 visibility fix — a freshly inserted table must paint:
    /// each cell carries an empty paragraph placeholder so layout has
    /// something to measure, and the 0.5 pt single lines of the Table
    /// Grid style, so the user sees the table on the canvas immediately.
    #[test]
    fn insert_table_seeds_placeholder_paragraph_and_default_borders() {
        let d = DocumentTree::new().insert_table(BlockPath::top(0), 3, 3);
        let t = d.blocks[0].as_table().expect("Block::Table");
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                assert!(
                    !cell.blocks.is_empty(),
                    "cell ({r},{c}) needs a placeholder paragraph for layout"
                );
                let p = cell.blocks[0]
                    .as_paragraph()
                    .expect("cell placeholder is a Paragraph");
                assert!(p.text.is_empty(), "placeholder is the empty paragraph");
                /* Issue #864 — the lines are the Table Grid style's, so
                another style can replace them. */
                assert_eq!(cell.props.borders, None);
                assert_eq!(cell.props.width, Some(CellWidth::Dxa(t.grid[c])));
                let format = d.table_format(t);
                let borders = &format.cell(r, c).unwrap().borders;
                let drawn = |e: &Option<BorderStroke>| {
                    e.as_ref()
                        .is_some_and(|s| s.style == BorderStyle::Single && s.size_eighth_pt == 4)
                };
                assert!(
                    drawn(&borders.top)
                        && drawn(&borders.left)
                        && drawn(&borders.bottom)
                        && drawn(&borders.right),
                    "cell ({r},{c}) paints its four edges"
                );
            }
        }
        assert_eq!(t.props.borders, None);
        assert_eq!(t.props.table_style_id.as_deref(), Some("TableGrid"));
    }

    /// Inserting a column re-divides the grid so total stays under
    /// the A4 content area instead of pushing the table past the
    /// right margin.
    #[test]
    fn insert_column_redivides_grid_within_content_width() {
        let mut d = DocumentTree::new();
        d.settings.compatibility_mode = Some(15);
        let d = d.insert_table(BlockPath::top(0), 1, 3);
        let d = d.insert_column(BlockPath::top(0), 0);
        let t = d.blocks[0].as_table().unwrap();
        assert_eq!(t.grid.len(), 4);
        let total: i32 = t.grid.iter().sum();
        assert!(total <= DEFAULT_A4_CONTENT_TWIPS);
    }

    #[test]
    fn insert_row_appends_with_matching_column_count() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 1, 2);
        let d = d.insert_row(BlockPath::top(1), 0);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[1].cells.len(), 2);
    }

    /// Sprint 2 (UI Edition) hotfix — prepending a row at index 0
    /// must NOT underflow the wire `u32` or be silently coerced to
    /// "insert after row 0". `insert_row(path, 0)` lands the new row
    /// at index 0; the original row shifts to index 1.
    /// Issue #25 — `set_line_spacing` stores Word's Auto multiplier as
    /// 240-ths twips on props AND direct_overrides; `<= 0` clears.
    #[test]
    fn set_line_spacing_stores_auto_multiplier_and_clears() {
        let d = DocumentTree::from_text("hi");
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(0), 2);
        let d = d.set_line_spacing(start.clone(), end.clone(), 1.15);
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.props.line_height, Some(LineHeight::Auto { twips: 276 }));
        assert_eq!(
            p.direct_overrides.line_height,
            Some(LineHeight::Auto { twips: 276 })
        );
        let d = d.set_line_spacing(start, end, 0.0);
        assert_eq!(d.blocks[0].as_paragraph().unwrap().props.line_height, None);
    }

    /// Issue #422 — a wire end index of `u32::MAX` used to walk ~4 billion
    /// missing siblings (88 s for one fuzz `SetLineSpacing`). The range is
    /// clipped to the blocks that exist; the same paragraphs change.
    #[test]
    fn range_edits_clip_a_hostile_end_index_to_existing_siblings() {
        let mut d = DocumentTree::from_text("a");
        let p = d.blocks[0].clone();
        d.blocks.push_back(p.clone());
        d.blocks.push_back(p);
        let start = LogicalPos::new(BlockPath::top(1), 0);
        let end = LogicalPos::new(BlockPath::top(u32::MAX), 0);
        /* The work bound itself is `existing_siblings`' (issue #374, the
        test below): no wall clock here. */
        let spaced = d.set_line_spacing(start.clone(), end.clone(), 2.0);
        let aligned = d.set_alignment(start.clone(), end.clone(), Alignment::Center);
        let styled = d.apply_style(
            start.clone(),
            end,
            SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        );
        let lh =
            |doc: &DocumentTree, i: usize| doc.blocks[i].as_paragraph().unwrap().props.line_height;
        assert_eq!(lh(&spaced, 0), None);
        assert_eq!(lh(&spaced, 1), Some(LineHeight::Auto { twips: 480 }));
        assert_eq!(lh(&spaced, 2), Some(LineHeight::Auto { twips: 480 }));
        let al = |i: usize| aligned.blocks[i].as_paragraph().unwrap().props.alignment;
        assert_eq!(
            (al(0), al(1), al(2)),
            (None, Some(Alignment::Center), Some(Alignment::Center))
        );
        assert!(styled.blocks[0].as_paragraph().unwrap().spans.is_empty());
        assert!(!styled.blocks[2].as_paragraph().unwrap().spans.is_empty());
        // A start index past the end addresses nothing.
        let far = LogicalPos::new(BlockPath::top(u32::MAX - 1), 0);
        let none = d.set_line_spacing(
            far.clone(),
            LogicalPos::new(BlockPath::top(u32::MAX), 0),
            2.0,
        );
        assert!((0..3).all(|i| lh(&none, i).is_none()));
    }

    /// Issue #374 — the work of every loop over a span of wire sibling
    /// indices is the length of its `existing_siblings` range: never more
    /// than the container holds, whatever the wire said (the reported hang
    /// was such a loop over four billion missing paragraphs). The linear
    /// range functions given a `u32::MAX` end answer what the missing
    /// indices imply: nothing past the last block.
    #[test]
    fn hostile_sibling_spans_cost_at_most_the_container() {
        let past_u32 = u64::from(u32::MAX) + 1;
        assert_eq!(existing_siblings(3, 0, past_u32), 0..3);
        assert_eq!(existing_siblings(3, 1, 2), 1..2);
        assert_eq!(existing_siblings(3, 5, past_u32).len(), 0);
        assert_eq!(existing_siblings(3, u32::MAX, past_u32).len(), 0);
        assert_eq!(existing_siblings(0, 0, 7).len(), 0);
        let d = DocumentTree::from_paragraphs(["ab", "cd", "ef"].map(String::from));
        let at = |block, offset| LogicalPos::new(BlockPath::top(block), offset);
        let far = at(u32::MAX, 0);
        /* Issue #561 — `text_range` reads `range_targets` (below) and
        refuses an endpoint that addresses no paragraph. */
        assert_eq!(d.text_range(at(1, 1), far.clone()), "");
        assert_eq!(d.text_range(at(1, 1), at(2, 2)), "d\nef");
        let texts: Vec<String> = d
            .slice_blocks(at(0, 1), far.clone())
            .iter()
            .filter_map(|b| b.as_paragraph().map(|p| p.text.clone()))
            .collect();
        assert_eq!(texts, ["b", "cd", "ef"]);
        let deleted = d.delete_range(at(0, 1), far);
        assert_eq!(deleted.blocks.len(), 1);
        assert_eq!(
            deleted.blocks[0].as_paragraph().map(|p| p.text.as_str()),
            Some("a")
        );
        /* `range_targets` (every paragraph-level range command) too. */
        assert_eq!(d.range_targets(&at(1, 0), &at(u32::MAX, 0)).len(), 2);
    }

    /// Issue #145 — `SetTabStops` must not clobber an existing leader
    /// when the wire omits it (a caller that only edits position, like
    /// the Ruler drag path, and therefore sends `leader: None`). `None`
    /// inherits per-index from the paragraph's *current* stops; an
    /// explicit `Some` sets or clears; a genuinely new index (beyond
    /// the old list) has nothing to inherit and resolves to
    /// `TabLeader::None`.
    #[test]
    fn set_tab_stops_preserves_leader_when_wire_omits_it() {
        let d = DocumentTree::from_text("hi");
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(0), 2);

        /* Seed a dot-leadered right tab — the TOC entry shape. */
        let d = d.set_tab_stops(
            start.clone(),
            end.clone(),
            vec![TabStopPatch {
                position_pt: 400.0,
                kind: TabKind::Right,
                leader: Some(TabLeader::Dot),
            }],
        );
        let stop = d.blocks[0].as_paragraph().unwrap().props.tab_stops[0];
        assert_eq!(stop.leader, TabLeader::Dot);

        /* The Ruler drags the same stop to a new position without
        itself tracking leaders, so it dispatches `leader: None`. The
        dot leader must survive — this is the bug #145 fixes. */
        let d = d.set_tab_stops(
            start.clone(),
            end.clone(),
            vec![TabStopPatch {
                position_pt: 420.0,
                kind: TabKind::Right,
                leader: None,
            }],
        );
        let stop = d.blocks[0].as_paragraph().unwrap().props.tab_stops[0];
        assert_eq!(stop.position_pt, 420.0, "position must still move");
        assert_eq!(
            stop.leader,
            TabLeader::Dot,
            "leader must survive an omitted patch"
        );

        /* An explicit `Some(TabLeader::None)` is the deliberate clear. */
        let d = d.set_tab_stops(
            start.clone(),
            end.clone(),
            vec![TabStopPatch {
                position_pt: 420.0,
                kind: TabKind::Right,
                leader: Some(TabLeader::None),
            }],
        );
        let stop = d.blocks[0].as_paragraph().unwrap().props.tab_stops[0];
        assert_eq!(stop.leader, TabLeader::None);

        /* A brand-new stop at an index beyond the old list has nothing
        to inherit from — `None` must not pick up a stale leader from
        some other index. */
        let d = d.set_tab_stops(
            start,
            end,
            vec![
                TabStopPatch {
                    position_pt: 100.0,
                    kind: TabKind::Left,
                    leader: Some(TabLeader::Hyphen),
                },
                TabStopPatch {
                    position_pt: 420.0,
                    kind: TabKind::Right,
                    leader: None,
                },
            ],
        );
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.props.tab_stops[0].leader, TabLeader::Hyphen);
        assert_eq!(p.props.tab_stops[1].leader, TabLeader::None);
    }

    /// Issue #50 — ToggleList must stamp BOTH the marker text and the
    /// numbering level's indent; the indent is what layout consumes to
    /// park the bullet in the hanging gutter instead of underneath the
    /// first text glyph.
    #[test]
    fn toggle_list_stamps_marker_and_level_indent() {
        let d = DocumentTree::from_text("alpha");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.toggle_list_on_range(pos.clone(), pos, numbering::ListSynthesisKind::Bullet);
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.resolved_marker.as_deref(), Some("\u{2022}"));
        assert_eq!(
            p.resolved_list_indent,
            Some(Indent {
                start_twips: 720,
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            }),
            "level-0 stock indent must ride along with the marker"
        );
    }

    /// Issue #42 — Tab (delta +1) demotes a bulleted list item's outline
    /// level and the marker re-resolves against the deeper stock level's
    /// glyph (level 0 "•" → level 1 "◦"), with its indent following.
    #[test]
    fn change_list_level_demotes_bullet_marker_and_indent() {
        let d = DocumentTree::from_text("alpha");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.toggle_list_on_range(
            pos.clone(),
            pos.clone(),
            numbering::ListSynthesisKind::Bullet,
        );
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().list_item.unwrap().ilvl,
            0
        );
        let d = d.change_list_level_on_range(pos.clone(), pos.clone(), 1);
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.list_item.unwrap().ilvl, 1);
        assert_eq!(p.resolved_marker.as_deref(), Some("\u{25E6}"));
        assert_eq!(
            p.resolved_list_indent,
            Some(Indent {
                start_twips: 1080,
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            }),
            "level-1 stock indent must follow the demote"
        );
        /* Shift+Tab (delta -1) promotes back to level 0. */
        let d = d.change_list_level_on_range(pos.clone(), pos, -1);
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.list_item.unwrap().ilvl, 0);
        assert_eq!(p.resolved_marker.as_deref(), Some("\u{2022}"));
    }

    /// Issue #42 — level clamps at the top (promote past 0 stays 0) and
    /// the bottom (demote past the 9 stock levels stays at 8), matching
    /// Word's outline-level bounds.
    #[test]
    fn change_list_level_clamps_at_bounds() {
        let d = DocumentTree::from_text("alpha");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.toggle_list_on_range(
            pos.clone(),
            pos.clone(),
            numbering::ListSynthesisKind::Bullet,
        );
        let d = d.change_list_level_on_range(pos.clone(), pos.clone(), -5);
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().list_item.unwrap().ilvl,
            0
        );
        let d = d.change_list_level_on_range(pos.clone(), pos.clone(), 20);
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().list_item.unwrap().ilvl,
            8
        );
        let d = d.change_list_level_on_range(pos.clone(), pos, 3);
        assert_eq!(
            d.blocks[0].as_paragraph().unwrap().list_item.unwrap().ilvl,
            8,
            "demoting past the deepest stock level stays clamped at 8"
        );
    }

    /// Issue #42 — a non-list paragraph is left untouched (no `list_item`
    /// to demote/promote), matching the Tab key's fallback-to-tab-char
    /// contract in the shell.
    #[test]
    fn change_list_level_is_noop_on_non_list_paragraph() {
        let d = DocumentTree::from_text("alpha");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.change_list_level_on_range(pos.clone(), pos, 1);
        assert!(d.blocks[0].as_paragraph().unwrap().list_item.is_none());
    }

    /// Issue #50 — Enter inside a numbered list renumbers the tail;
    /// `Paragraph::split_at` alone clones "1." onto both halves.
    #[test]
    fn split_inside_numbered_list_renumbers_the_tail() {
        let d = DocumentTree::from_text("onetwo");
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(0), 6);
        let d = d.toggle_list_on_range(start, end, numbering::ListSynthesisKind::Number);
        assert_eq!(
            d.blocks[0]
                .as_paragraph()
                .unwrap()
                .resolved_marker
                .as_deref(),
            Some("1.")
        );
        let d = d.split_paragraph(LogicalPos::new(BlockPath::top(0), 3));
        let markers: Vec<Option<&str>> = d
            .blocks
            .iter()
            .filter_map(|b| b.as_paragraph())
            .map(|p| p.resolved_marker.as_deref())
            .collect();
        assert_eq!(
            markers,
            vec![Some("1."), Some("2.")],
            "split must renumber, not duplicate the head's marker"
        );
    }

    /// Issue #50 — merging across the break (delete_range) and clearing
    /// list membership both re-resolve the remaining markers.
    #[test]
    fn merge_and_clear_renumber_following_list_items() {
        /* three numbered paragraphs: one / two / three */
        let d = DocumentTree::from_text("one");
        let d = d.split_paragraph(LogicalPos::new(BlockPath::top(0), 3));
        let d = d.insert_text(LogicalPos::new(BlockPath::top(1), 0), "two");
        let d = d.split_paragraph(LogicalPos::new(BlockPath::top(1), 3));
        let d = d.insert_text(LogicalPos::new(BlockPath::top(2), 0), "three");
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let end = LogicalPos::new(BlockPath::top(2), 5);
        let d = d.toggle_list_on_range(start, end, numbering::ListSynthesisKind::Number);
        /* delete across the first paragraph break — "one" and "two"
        merge; the survivors renumber 1. / 2. */
        let d = d.delete_range(
            LogicalPos::new(BlockPath::top(0), 3),
            LogicalPos::new(BlockPath::top(1), 0),
        );
        let markers: Vec<Option<String>> = d
            .blocks
            .iter()
            .filter_map(|b| b.as_paragraph())
            .map(|p| p.resolved_marker.clone())
            .collect();
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].as_deref(), Some("1."));
        assert_eq!(markers[1].as_deref(), Some("2."));
        /* clearing the first item renumbers the rest from 1. */
        let p0 = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.clear_list_item_on_range(p0.clone(), p0);
        let p = d.blocks[0].as_paragraph().unwrap();
        assert!(p.resolved_marker.is_none() && p.resolved_list_indent.is_none());
        assert_eq!(
            d.blocks[1]
                .as_paragraph()
                .unwrap()
                .resolved_marker
                .as_deref(),
            Some("1."),
            "the surviving list item restarts at 1."
        );
    }

    #[test]
    fn insert_row_at_zero_prepends_no_underflow() {
        let d = DocumentTree::new().insert_table(BlockPath::top(0), 2, 2);
        let before = d.blocks[0].as_table().unwrap().clone();
        let d = d.insert_row(BlockPath::top(0), 0);
        let t = d.blocks[0].as_table().unwrap();
        assert_eq!(t.rows.len(), 3, "row was not inserted");
        assert_eq!(
            t.rows[1].cells.len(),
            before.rows[0].cells.len(),
            "row 1 should be the original row 0 after prepend",
        );
        /* Appending at `at == row_count` lands at the end. */
        let d = d.insert_row(BlockPath::top(0), 3);
        let t = d.blocks[0].as_table().unwrap();
        assert_eq!(t.rows.len(), 4);
    }

    /// Sprint 2 (UI Edition) hotfix — prepending a column at index 0
    /// is the mirror invariant for [`insert_row_at_zero_prepends_no_underflow`].
    #[test]
    fn insert_column_at_zero_prepends_no_underflow() {
        let d = DocumentTree::new().insert_table(BlockPath::top(0), 2, 2);
        let d = d.insert_column(BlockPath::top(0), 0);
        let t = d.blocks[0].as_table().unwrap();
        assert_eq!(t.grid.len(), 3);
        assert!(t.rows.iter().all(|r| r.cells.len() == 3));
    }

    #[test]
    fn insert_column_widens_grid_and_every_row() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 2, 2);
        let d = d.insert_column(BlockPath::top(1), 0);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.grid.len(), 3);
        assert!(t.rows.iter().all(|r| r.cells.len() == 3));
    }

    #[test]
    fn delete_row_and_column() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 3, 3);
        let d = d.delete_row(BlockPath::top(1), 1);
        let d = d.delete_column(BlockPath::top(1), 0);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.grid.len(), 2);
        assert!(t.rows.iter().all(|r| r.cells.len() == 2));
    }

    #[test]
    fn merge_cells_horizontal_sets_grid_span_and_drops_partners() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 1, 3);
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 0, 2);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells.len(), 1);
        assert_eq!(t.rows[0].cells[0].props.grid_span, 3);
        assert_eq!(t.rows[0].cells[0].props.v_merge, VMergeRole::None);
    }

    #[test]
    fn merge_cells_vertical_flips_continue_rows() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 3, 2);
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 2, 0);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells[0].props.v_merge, VMergeRole::Restart);
        assert_eq!(t.rows[1].cells[0].props.v_merge, VMergeRole::Continue);
        assert_eq!(t.rows[2].cells[0].props.v_merge, VMergeRole::Continue);
    }

    /// A rectangular merge must produce Word's on-disk shape: every
    /// member row collapses to ONE spanning cell (partners physically
    /// removed), so per-row grid-column accounting stays exact for
    /// cells to the right of the merge.
    #[test]
    fn merge_cells_rectangular_collapses_continuation_rows() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 3, 3);
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 1, 1);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells.len(), 2, "top row collapses 3 → 2 cells");
        assert_eq!(t.rows[0].cells[0].props.grid_span, 2);
        assert_eq!(t.rows[0].cells[0].props.v_merge, VMergeRole::Restart);
        assert_eq!(t.rows[0].cells[1].props.grid_span.max(1), 1);
        assert_eq!(
            t.rows[1].cells.len(),
            2,
            "continuation row collapses 3 → 2 cells"
        );
        assert_eq!(t.rows[1].cells[0].props.grid_span, 2);
        assert_eq!(t.rows[1].cells[0].props.v_merge, VMergeRole::Continue);
        assert_eq!(
            t.rows[1].cells[1].props.v_merge,
            VMergeRole::None,
            "cell right of the merge is untouched"
        );
        assert_eq!(t.rows[2].cells.len(), 3, "row below the merge untouched");
    }

    /// Issue #471 - a merge keeps every row's span sum: the survivor's
    /// span is the SUM of what it absorbs, so a rectangle holding an
    /// existing `gridSpan` cell widens the owner by that cell's whole span
    /// (the old `c1 - c0 + 1` arithmetic counted it as one column).
    #[test]
    fn merge_cells_absorbing_a_gridspan_cell_sums_the_spans() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 2, 4);
        let d = d.merge_cells(BlockPath::top(1), 0, 1, 0, 2);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells.len(), 3, "[a, B(2), d]");
        assert_eq!(t.ragged_row_count(), 0);
        /* Grid columns 0-2 of row 0 now hold a, B(2): span 1 + 2. */
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 0, 2);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells.len(), 2, "[ABC(3), d]");
        assert_eq!(t.rows[0].cells[0].props.grid_span, 3);
        assert_eq!(t.rows[0].cells[1].props.grid_span.max(1), 1);
        assert_eq!(t.ragged_row_count(), 0);
        assert_eq!(d.ragged_table_rows(), 0);
    }

    /// Issue #471 - `check_merge_rect` accepts exactly the rectangles that
    /// hold every merged region they touch, and names the region that a
    /// refused one cuts. Coordinates are grid columns.
    #[test]
    fn check_merge_rect_requires_whole_regions() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 3, 4);
        /* A = row 0, columns 1-2. B = rows 1-2, column 3. */
        let d = d.merge_cells(BlockPath::top(1), 0, 1, 0, 2);
        let d = d.merge_cells(BlockPath::top(1), 1, 3, 2, 3);
        let t = d.blocks[1].as_table().unwrap();
        /* Disjoint, enclosing and touching-but-not-overlapping are fine. */
        for (r0, c0, r1, c1) in [
            (0, 0, 0, 0),
            (1, 0, 2, 2),
            (0, 1, 0, 2),
            (0, 0, 0, 3),
            (0, 1, 2, 3),
            (0, 0, 2, 3),
            (1, 3, 2, 3),
        ] {
            assert_eq!(
                t.check_merge_rect(r0, c0, r1, c1),
                Ok(()),
                "({r0},{c0})-({r1},{c1})"
            );
        }
        /* Cut A from either side, and B from above and below. */
        let cut_a = Err(TableError::CrossesMerge {
            top: 0,
            left: 1,
            bottom: 0,
            right: 2,
        });
        assert_eq!(t.check_merge_rect(0, 0, 0, 1), cut_a);
        assert_eq!(t.check_merge_rect(0, 2, 1, 2), cut_a);
        assert_eq!(t.check_merge_rect(1, 3, 0, 2), cut_a, "corners swapped");
        let cut_b = Err(TableError::CrossesMerge {
            top: 1,
            left: 3,
            bottom: 2,
            right: 3,
        });
        assert_eq!(t.check_merge_rect(0, 3, 1, 3), cut_b);
        assert_eq!(t.check_merge_rect(2, 2, 2, 3), cut_b);
        /* Corners past the table. */
        assert_eq!(
            t.check_merge_rect(0, 0, 3, 0),
            Err(TableError::RowOutOfRange { row: 3, rows: 3 })
        );
        assert_eq!(
            t.check_merge_rect(0, 0, 0, 4),
            Err(TableError::ColOutOfRange { col: 4, cols: 4 })
        );
    }

    /// Issue #471 - a refused rectangle is a `TableError` the wire maps to
    /// a message naming the region, not a panic or a silent success.
    #[test]
    fn crosses_merge_message_names_the_region() {
        let msg = TableError::CrossesMerge {
            top: 1,
            left: 2,
            bottom: 3,
            right: 4,
        }
        .to_string();
        assert!(msg.contains("rows 1-3, columns 2-4"), "{msg}");
    }

    /// `split_cell` is the true inverse of `merge_cells`: it restores
    /// the horizontally-removed partners in the owner row AND in every
    /// vertical continuation row, matched by starting grid column.
    #[test]
    fn split_cell_restores_merged_partners() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 3, 3);
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 1, 1);
        let d = d.split_cell(BlockPath::top(1), 0, 0);
        let t = d.blocks[1].as_table().unwrap();
        for (r, row) in t.rows.iter().enumerate() {
            assert_eq!(row.cells.len(), 3, "row {r} must be back to 3 cells");
            for (c, cell) in row.cells.iter().enumerate() {
                assert_eq!(cell.props.grid_span.max(1), 1, "cell {r},{c} span reset");
                assert_eq!(
                    cell.props.v_merge,
                    VMergeRole::None,
                    "cell {r},{c} vMerge cleared"
                );
            }
        }
    }

    /// Horizontal-only merge + split round-trips the row shape.
    #[test]
    fn split_cell_restores_horizontal_only_merge() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 1, 3);
        let d = d.merge_cells(BlockPath::top(1), 0, 0, 0, 2);
        assert_eq!(d.blocks[1].as_table().unwrap().rows[0].cells.len(), 1);
        let d = d.split_cell(BlockPath::top(1), 0, 0);
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells.len(), 3);
        assert!(
            t.rows[0]
                .cells
                .iter()
                .all(|c| c.props.grid_span.max(1) == 1 && c.props.v_merge == VMergeRole::None)
        );
    }

    #[test]
    fn set_table_bidi_visual_flips_flag_and_dirty() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 1, 3);
        assert!(!d.blocks[1].as_table().unwrap().props.bidi_visual);
        let d = d.set_table_bidi_visual(BlockPath::top(1), true);
        let t = d.blocks[1].as_table().unwrap();
        assert!(t.props.bidi_visual);
        assert!(t.dirty);
        assert!(t.source_xml.is_none());
        /* Logical cell order is untouched — the flag is purely visual. */
        assert_eq!(t.rows[0].cells.len(), 3);
        let d = d.set_table_bidi_visual(BlockPath::top(1), false);
        assert!(!d.blocks[1].as_table().unwrap().props.bidi_visual);
        /* A non-table path is a no-op. */
        let d2 = d.set_table_bidi_visual(BlockPath::top(0), true);
        assert!(d2.blocks[0].as_table().is_none());
    }

    #[test]
    fn set_cell_shading_and_borders_flip_dirty() {
        let d = DocumentTree::from_text("hi").insert_table(BlockPath::top(1), 1, 1);
        /* The previously-inserted table starts dirty (synthesised); force
        a "clean" reset to exercise the dirty-flip invariant on a
        passthrough-eligible table. */
        let mut blocks = d.blocks.clone();
        if let Some(t) = blocks[1].as_table_mut() {
            t.dirty = false;
            t.source_xml = Some(b"<w:tbl/>".to_vec());
        }
        let d = DocumentTree {
            blocks,
            body_section: SectionProps::default(),
            headers: Default::default(),
            footers: Default::default(),
            media: Default::default(),
            footnote_stories: Default::default(),
            endnote_stories: Default::default(),
            footnote_props: NoteProps::default(),
            endnote_props: NoteProps::default(),
            notes_dirty: NotesDirty::default(),
            comment_defs: Default::default(),
            comment_ranges: Default::default(),
            deleted_comments: Vec::new(),
            decided_revision_ids: Vec::new(),
            settings: DocumentSettings::default(),
            styles: Default::default(),
            table_styles: Default::default(),
            style_defaults: ParaProperties::default(),
            style_run_defaults: SpanStyle::default(),
            line_number_style: None,
            default_char_style: None,
            char_styles: Default::default(),
            styles_dirty: false,
            numbering: Default::default(),
            hf_dirty: HfDirty::default(),
            hf_copied_from: Default::default(),
            settings_dirty: false,
            document_root_attrs: Default::default(),
            part_root_attrs: Default::default(),
            document_envelope: Default::default(),
            source_package: None,
            theme: None,
            charts: None,
            hidden_shown: false,
        };
        let d = d.set_cell_shading(BlockPath::top(1), 0, 0, Some([0xFF, 0, 0, 0xFF]));
        let t = d.blocks[1].as_table().unwrap();
        assert_eq!(t.rows[0].cells[0].props.shading, Some([0xFF, 0, 0, 0xFF]));
        assert!(t.dirty, "shading edit must flip dirty");
        assert!(t.source_xml.is_none(), "shading edit must drop source");

        let d = d.set_cell_borders(
            BlockPath::top(1),
            0,
            0,
            CellBorders {
                top: Some(BorderStroke {
                    style: BorderStyle::Single,
                    size_eighth_pt: 8,
                    color: Some([0, 0, 0xFF, 0xFF]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let t = d.blocks[1].as_table().unwrap();
        assert!(t.rows[0].cells[0].props.borders.is_some());
    }

    #[test]
    fn delete_table_removes_top_level_block() {
        let d = DocumentTree::from_text("before").insert_table(BlockPath::top(1), 1, 1);
        /* 3 blocks: "before" + table + auto-trailing empty paragraph
        (the OOXML-mandated escape paragraph `insert_table` appends). */
        assert_eq!(d.blocks.len(), 3);
        let d = d.delete_table(BlockPath::top(1));
        /* 2 blocks remain: "before" + the trailing empty paragraph
        (delete_table removes only the Table block at idx 1). */
        assert_eq!(d.blocks.len(), 2);
        assert!(d.blocks[0].as_paragraph().is_some());
        assert!(
            d.blocks[1]
                .as_paragraph()
                .is_some_and(|p| p.text.is_empty())
        );
    }

    /* ---- issue #27: threaded comment replies ----------------------- */

    /// Anchor a top-level comment on a non-trivial range so the reply's
    /// cloned range is distinguishable from a default.
    fn doc_with_comment() -> (DocumentTree, u32) {
        let doc = DocumentTree::from_text("hello world");
        doc.insert_comment(
            LogicalPos::new(BlockPath::top(0), 2),
            LogicalPos::new(BlockPath::top(0), 7),
            "root comment".into(),
            "Alice".into(),
            "2026-07-01T00:00:00Z".into(),
        )
    }

    #[test]
    fn reply_to_comment_mints_id_sets_parent_and_clones_range() {
        let (doc, parent) = doc_with_comment();
        let (doc, reply) = doc
            .reply_to_comment(
                parent,
                "reply body".into(),
                "Bob".into(),
                "2026-07-02T00:00:00Z".into(),
            )
            .expect("parent exists");
        assert_eq!(reply, parent + 1, "next sequential id minted");
        let def = doc.comment_defs.get(&reply).expect("reply def");
        assert_eq!(def.parent_id, Some(parent));
        assert_eq!(def.paragraphs, vec!["reply body".to_string()]);
        assert_eq!(def.author, "Bob");
        assert!(!def.resolved);
        /* The reply's range is a clone of the parent's span. */
        let pr = doc
            .comment_ranges
            .iter()
            .find(|r| r.id == parent)
            .expect("parent range");
        let rr = doc
            .comment_ranges
            .iter()
            .find(|r| r.id == reply)
            .expect("reply range");
        assert_eq!(rr.start, pr.start);
        assert_eq!(rr.end, pr.end);
    }

    #[test]
    fn reply_to_unknown_parent_returns_none() {
        let (doc, _parent) = doc_with_comment();
        assert!(
            doc.reply_to_comment(999, "x".into(), "Bob".into(), "d".into())
                .is_none()
        );
    }

    #[test]
    fn delete_comment_cascades_to_transitive_replies() {
        let (doc, parent) = doc_with_comment();
        let (doc, reply) = doc
            .reply_to_comment(parent, "reply".into(), "Bob".into(), "d".into())
            .expect("parent exists");
        let (doc, nested) = doc
            .reply_to_comment(reply, "reply to reply".into(), "Carol".into(), "d".into())
            .expect("reply exists");
        assert_eq!(doc.comment_defs.len(), 3);
        assert_eq!(doc.comment_ranges.len(), 3);
        let doc = doc.delete_comment(parent);
        assert!(doc.comment_defs.is_empty(), "cascade removed the thread");
        assert!(doc.comment_ranges.is_empty());
        let _ = nested;
    }

    #[test]
    fn deleting_a_reply_leaves_the_parent() {
        let (doc, parent) = doc_with_comment();
        let (doc, reply) = doc
            .reply_to_comment(parent, "reply".into(), "Bob".into(), "d".into())
            .expect("parent exists");
        let doc = doc.delete_comment(reply);
        assert!(doc.comment_defs.contains_key(&parent));
        assert!(!doc.comment_defs.contains_key(&reply));
        assert!(doc.comment_ranges.iter().any(|r| r.id == parent));
        assert!(!doc.comment_ranges.iter().any(|r| r.id == reply));
    }

    /// Issue #282 — deleting a thread tombstones every id it removed (the
    /// writer strips their source anchors), a new comment never reuses a
    /// tombstoned id, and undo — the previous tree — has no tombstone.
    #[test]
    fn delete_comment_tombstones_the_thread_and_ids_are_never_reused() {
        let (doc, parent) = doc_with_comment();
        let (doc, reply) = doc
            .reply_to_comment(parent, "reply".into(), "Bob".into(), "d".into())
            .expect("parent exists");
        let before = doc.clone();
        let doc = doc.delete_comment(parent);
        assert_eq!(doc.deleted_comments, vec![parent, reply]);
        assert!(before.deleted_comments.is_empty(), "the undo state");
        /* Deleting an unknown id tombstones nothing. */
        assert_eq!(
            doc.delete_comment(999).deleted_comments,
            vec![parent, reply]
        );
        let (doc, fresh) = doc.insert_comment(
            LogicalPos::new(BlockPath::top(0), 0),
            LogicalPos::new(BlockPath::top(0), 1),
            "x".into(),
            "C".into(),
            "d".into(),
        );
        assert_eq!(fresh, reply + 1, "above every tombstone");
        let (_, again) = doc
            .reply_to_comment(fresh, "y".into(), "D".into(), "d".into())
            .expect("parent exists");
        assert_eq!(again, fresh + 1);
        /* A range whose body is missing still owns its id. */
        let mut orphan = DocumentTree::from_text("ab");
        orphan.comment_ranges.push(CommentRange {
            id: 7,
            start: LogicalPos::new(BlockPath::top(0), 0),
            end: LogicalPos::new(BlockPath::top(0), 1),
        });
        assert_eq!(orphan.next_comment_id(), 8);
    }

    /* ================================================================
    Issues #70 / #43 / #73 / #74 — Stage 1 engine core: inheritance
    resolver, marker-drop backfill, field-overlay survival, field
    authoring, story-aware counts, role setters.
    ================================================================ */

    fn hf(default: Option<&str>, first: Option<&str>, even: Option<&str>) -> HeaderFooterRefs {
        HeaderFooterRefs {
            default: default.map(str::to_string),
            first: first.map(str::to_string),
            even: even.map(str::to_string),
        }
    }

    #[test]
    fn hf_inheritance_folds_forward_per_role_slot() {
        let sections = vec![
            Section {
                header_refs: hf(Some("h1"), Some("f1"), None),
                ..Default::default()
            },
            Section {
                header_refs: hf(None, None, Some("e2")),
                ..Default::default()
            },
            Section {
                header_refs: hf(Some("h3"), None, None),
                ..Default::default()
            },
        ];
        let resolved = resolve_hf_inheritance(&sections);
        /* Section 0 — own slots only; unset even stays blank. */
        assert_eq!(resolved[0].0.default.as_deref(), Some("h1"));
        assert_eq!(resolved[0].0.first.as_deref(), Some("f1"));
        assert_eq!(resolved[0].0.even, None);
        /* Section 1 — inherits default+first, owns even. */
        assert_eq!(resolved[1].0.default.as_deref(), Some("h1"));
        assert_eq!(resolved[1].0.first.as_deref(), Some("f1"));
        assert_eq!(resolved[1].0.even.as_deref(), Some("e2"));
        /* Section 2 — own default WINS over the carried h1; first and
        even carry through the whole chain. */
        assert_eq!(resolved[2].0.default.as_deref(), Some("h3"));
        assert_eq!(resolved[2].0.first.as_deref(), Some("f1"));
        assert_eq!(resolved[2].0.even.as_deref(), Some("e2"));
    }

    #[test]
    fn hf_resolve_is_blank_not_default_fallback() {
        /* Issue #70 removed the same-section role→Default fallback:
        titlePg with no first ref shows a BLANK first-page header
        (Word-observed), never the Default content. */
        let refs = hf(Some("d"), None, None);
        assert_eq!(refs.resolve(HeaderFooterRole::Default), Some("d"));
        assert_eq!(refs.resolve(HeaderFooterRole::First), None);
        assert_eq!(refs.resolve(HeaderFooterRole::Even), None);
    }

    #[test]
    fn insert_break_clears_right_terminal_refs_left_keeps_copy() {
        let mut d = DocumentTree::from_text("hello world");
        d.body_section.header_refs.default = Some("rIdA".into());
        let broken =
            d.insert_section_break_at(LogicalPos::new(BlockPath::top(0), 5), SectionType::NextPage);
        let sections = broken.effective_sections();
        assert_eq!(sections.len(), 2);
        assert_eq!(
            sections[0].header_refs.default.as_deref(),
            Some("rIdA"),
            "left half owns the covering section's original refs"
        );
        assert!(
            sections[1].header_refs.is_empty(),
            "second half is born LINKED (absence = inherit, like Word)"
        );
        /* Rendering unchanged: inheritance resolves section 2 to rIdA. */
        let resolved = resolve_hf_inheritance(&sections);
        assert_eq!(resolved[1].0.default.as_deref(), Some("rIdA"));
    }

    #[test]
    fn insert_then_delete_break_restores_refs_via_backfill() {
        /* Design review B1 — the content-loss repro: insert a break
        into a doc whose ONLY ref lives on body_section, then delete
        the break. Without the marker-drop backfill the ref would be
        orphaned (left marker holds the only copy and tail-wins concat
        discards it). */
        let mut d = DocumentTree::from_text("hello world");
        d.body_section.header_refs.default = Some("rIdA".into());
        d.body_section.footer_refs.even = Some("rIdF".into());
        let broken =
            d.insert_section_break_at(LogicalPos::new(BlockPath::top(0), 5), SectionType::NextPage);
        /* Backspace across the boundary — merges the marker paragraph
        into the following one. */
        let merged = broken.delete_range(
            LogicalPos::new(BlockPath::top(0), 5),
            LogicalPos::new(BlockPath::top(1), 0),
        );
        let sections = merged.effective_sections();
        assert_eq!(sections.len(), 1, "back to one section");
        assert_eq!(
            sections[0].header_refs.default.as_deref(),
            Some("rIdA"),
            "insert+delete round trip must not lose the header"
        );
        assert_eq!(sections[0].footer_refs.even.as_deref(), Some("rIdF"));
    }

    #[test]
    fn deleting_a_break_keeps_downstream_linked_sections_rendering() {
        /* Imported shape: section A owns the header on its marker; B
        and the trailing body section are linked (empty refs). Deleting
        A's break must backfill A's refs into the next terminal so B/C
        keep rendering the header. */
        let blocks = vec![
            Block::Paragraph(Paragraph {
                text: "a".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "b".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "c".into(),
                ..Default::default()
            }),
        ];
        let sections = vec![
            Section {
                header_refs: hf(Some("rIdA"), None, None),
                start_block: 0,
                end_block: 1,
                ..Default::default()
            },
            Section {
                start_block: 1,
                end_block: 2,
                ..Default::default()
            },
            Section {
                start_block: 2,
                end_block: 3,
                ..Default::default()
            },
        ];
        let d = DocumentTree::from_blocks_with_sections(blocks, sections);
        let merged = d.delete_range(
            LogicalPos::new(BlockPath::top(0), 1),
            LogicalPos::new(BlockPath::top(1), 0),
        );
        let derived = merged.effective_sections();
        assert_eq!(derived.len(), 2, "A merged into B");
        assert_eq!(
            derived[0].header_refs.default.as_deref(),
            Some("rIdA"),
            "A's ref backfilled into B's terminal"
        );
        let resolved = resolve_hf_inheritance(&derived);
        assert_eq!(
            resolved[1].0.default.as_deref(),
            Some("rIdA"),
            "trailing section still inherits"
        );
    }

    #[test]
    fn backfill_never_overrides_an_owned_slot() {
        /* Word: when the FOLLOWING section owns its header, deleting
        the break keeps the following section's header. */
        let blocks = vec![
            Block::Paragraph(Paragraph {
                text: "a".into(),
                ..Default::default()
            }),
            Block::Paragraph(Paragraph {
                text: "b".into(),
                ..Default::default()
            }),
        ];
        let sections = vec![
            Section {
                header_refs: hf(Some("rIdA"), Some("rIdAF"), None),
                start_block: 0,
                end_block: 1,
                ..Default::default()
            },
            Section {
                header_refs: hf(Some("rIdB"), None, None),
                start_block: 1,
                end_block: 2,
                ..Default::default()
            },
        ];
        let d = DocumentTree::from_blocks_with_sections(blocks, sections);
        let merged = d.delete_range(
            LogicalPos::new(BlockPath::top(0), 1),
            LogicalPos::new(BlockPath::top(1), 0),
        );
        let derived = merged.effective_sections();
        assert_eq!(derived.len(), 1);
        assert_eq!(
            derived[0].header_refs.default.as_deref(),
            Some("rIdB"),
            "owned slot wins over the dropped marker's"
        );
        assert_eq!(
            derived[0].header_refs.first.as_deref(),
            Some("rIdAF"),
            "unowned slot backfills from the dropped marker"
        );
    }

    #[test]
    fn delete_text_remaps_field_overlays() {
        let p = Paragraph {
            text: "abc PAGE xyz".into(),
            fields: vec![Field {
                start: 4,
                end: 8,
                instruction: "PAGE".into(),
                span: None,
                source: None,
            }],
            ..Default::default()
        };
        /* Delete strictly before — field shifts left. */
        let d1 = p.delete_text(0, 2);
        assert_eq!((d1.fields[0].start, d1.fields[0].end), (2, 6));
        /* Delete strictly after — untouched. */
        let d2 = p.delete_text(9, 12);
        assert_eq!((d2.fields[0].start, d2.fields[0].end), (4, 8));
        /* Delete strictly inside — field shrinks. */
        let d3 = p.delete_text(5, 7);
        assert_eq!((d3.fields[0].start, d3.fields[0].end), (4, 6));
        /* Delete crossing a boundary — the atom breaks, field drops. */
        let d4 = p.delete_text(2, 6);
        assert!(d4.fields.is_empty());
    }

    #[test]
    fn split_and_concat_field_rules() {
        let p = Paragraph {
            text: "ab12cd".into(),
            fields: vec![Field {
                start: 2,
                end: 4,
                instruction: "PAGE".into(),
                span: None,
                source: None,
            }],
            ..Default::default()
        };
        /* Split before the field — right keeps it, rebased. */
        let (l, r) = p.split_at(1);
        assert!(l.fields.is_empty());
        assert_eq!((r.fields[0].start, r.fields[0].end), (1, 3));
        /* Split after — left keeps it. */
        let (l2, r2) = p.split_at(5);
        assert_eq!((l2.fields[0].start, l2.fields[0].end), (2, 4));
        assert!(r2.fields.is_empty());
        /* Split inside — one field over both (issue #1133), and one again
        in one paragraph. */
        let (l3, r3) = p.split_at(3);
        let half = |p: &Paragraph| (p.fields[0].start, p.fields[0].end, p.fields[0].span);
        assert_eq!(half(&l3), (2, 3, Some(FieldSpan::Head)));
        assert_eq!(half(&r3), (0, 1, Some(FieldSpan::Tail)));
        assert_eq!(half(&l3.concat(&r3)), (2, 4, None));
        /* Concat — tail's field shifts right by head len. */
        let head = Paragraph {
            text: "head ".into(),
            ..Default::default()
        };
        let merged = head.concat(&p);
        assert_eq!((merged.fields[0].start, merged.fields[0].end), (7, 9));
    }

    #[test]
    fn insert_text_shifts_field_anchors() {
        let mut d = DocumentTree::from_text("Page 1");
        {
            let mut blocks = d.blocks.clone();
            let _ = mutate_paragraph_in_top(&mut blocks, &BlockPath::top(0), |para| {
                para.fields.push(Field {
                    start: 5,
                    end: 6,
                    instruction: "PAGE".into(),
                    span: None,
                    source: None,
                });
            });
            d.blocks = blocks;
        }
        /* Typing before the field shifts it whole. */
        let d2 = d.insert_text(LogicalPos::new(BlockPath::top(0), 0), "X: ");
        let p2 = d2.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!((p2.fields[0].start, p2.fields[0].end), (8, 9));
        /* Typing right AT the field start stays outside (shift). */
        let d3 = d.insert_text(LogicalPos::new(BlockPath::top(0), 5), "~");
        let p3 = d3.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!((p3.fields[0].start, p3.fields[0].end), (6, 7));
    }

    #[test]
    fn insert_field_at_authors_text_and_overlay() {
        let d = DocumentTree::from_text("Page  of it");
        let with_field = d.insert_field_at(LogicalPos::new(BlockPath::top(0), 5), "PAGE", "1");
        let p = with_field.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.text, "Page 1 of it");
        assert_eq!(p.fields.len(), 1);
        assert_eq!((p.fields[0].start, p.fields[0].end), (5, 6));
        assert_eq!(p.fields[0].instruction, "PAGE");
        assert!(p.dirty, "authoring dirties the paragraph for the writer");
    }

    #[test]
    fn with_spliced_range_full_overlay_discipline() {
        /* Design review M5's mandated case: a style-span boundary
        strictly inside the field's cached range must clamp, never
        dangle. Text "Page 999 end", field [5,9), span [6,7) fully
        inside, span [9,12) after. Splice the field to "12". */
        let p = Paragraph {
            text: "Page 999 end".into(),
            fields: vec![Field {
                start: 5,
                end: 8,
                instruction: "NUMPAGES".into(),
                span: None,
                source: None,
            }],
            spans: vec![
                StyleRun {
                    start: 6,
                    end: 7,
                    style: SpanStyle::default(),
                },
                StyleRun {
                    start: 9,
                    end: 12,
                    style: SpanStyle::default(),
                },
            ],
            ..Default::default()
        };
        let s = p.with_spliced_range(5, 8, "12");
        assert_eq!(s.text, "Page 12 end");
        /* Interior span stretches over the whole replacement. */
        assert_eq!((s.spans[0].start, s.spans[0].end), (5, 7));
        /* Trailing span shifts by the length delta (-1). */
        assert_eq!((s.spans[1].start, s.spans[1].end), (8, 11));
        /* The field itself now covers the replacement exactly. */
        assert_eq!((s.fields[0].start, s.fields[0].end), (5, 7));
        /* Degenerate span (entirely inside, zero-width after clamp
        when replacement is empty) drops. */
        let gone = p.with_spliced_range(6, 7, "");
        assert!(gone.spans.iter().all(|r| r.start < r.end));
        /* Of the spans that meet inside, the first has the replacement. */
        let spans = [(0, 6), (6, 7), (7, 12)].map(|(start, end)| StyleRun {
            start,
            end,
            style: SpanStyle::default(),
        });
        let several = Paragraph {
            spans: spans.to_vec(),
            ..p
        };
        let one = several.with_spliced_range(5, 8, "12");
        let spans: Vec<_> = one.spans.iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(spans, [(0, 7), (7, 11)]);
    }

    #[test]
    fn date_picture_render_and_switch_parse() {
        let on = |picture: &str, date| {
            let env = FieldEnv {
                date: Some(date),
                ..Default::default()
            };
            render_date_time_picture(picture, DateCalendar::Gregorian, &env)
        };
        assert_eq!(on("M/d/yyyy", (2026, 7, 5)).as_deref(), Some("7/5/2026"));
        assert_eq!(on("dd MM yy", (2026, 7, 5)).as_deref(), Some("05 07 26"));
        assert_eq!(
            on("yyyy-MM-dd", (2026, 12, 31)).as_deref(),
            Some("2026-12-31")
        );
        let f = Field {
            start: 0,
            end: 1,
            instruction: "DATE \\@ \"dd/MM/yyyy\" \\* MERGEFORMAT".into(),
            span: None,
            source: None,
        };
        assert_eq!(f.date_picture().as_deref(), Some("dd/MM/yyyy"));
        let bare = Field {
            start: 0,
            end: 1,
            instruction: "DATE".into(),
            span: None,
            source: None,
        };
        assert_eq!(bare.date_picture(), None);
    }

    #[test]
    fn role_setters_and_settings_toggles() {
        let d = DocumentTree::from_text("x");
        let pos = LogicalPos::new(BlockPath::top(0), 0);
        let d = d.set_section_hf_ref_at(pos.clone(), false, HeaderFooterRole::Even, Some("fe"));
        assert_eq!(
            d.effective_sections()[0].footer_refs.even.as_deref(),
            Some("fe")
        );
        /* Clearing = relink (absence-based linked state). */
        let d = d.set_section_hf_ref_at(pos.clone(), false, HeaderFooterRole::Even, None);
        assert!(d.effective_sections()[0].footer_refs.even.is_none());
        let d = d.set_section_title_pg_at(pos, true);
        assert!(d.effective_sections()[0].title_pg);
        assert!(!d.settings_dirty, "sectPr edits never dirty settings.xml");
        let d = d.with_even_odd_headers(true);
        assert!(d.settings.even_and_odd_headers);
        assert!(d.settings_dirty, "settings edit flips the dirty flag");
        let same = d.with_even_odd_headers(true);
        assert!(same.settings_dirty, "no-op toggle keeps existing dirt");
    }

    #[test]
    fn deep_paragraph_paths_descend_into_table_cells() {
        /* Design review B6 — a table-only document/story must resolve
        caret homes INSIDE the table, never a bare table path. */
        let table = Table {
            rows: vec![TableRow {
                cells: vec![default_table_cell(), default_table_cell()],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        };
        let d = DocumentTree::from_blocks(vec![Block::Table(table)]);
        let first = d.path_to_first_paragraph_deep().expect("first path");
        assert_eq!(
            first.steps,
            vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0)
            ]
        );
        let last = d.path_to_last_paragraph_deep().expect("last path");
        assert_eq!(
            last.steps,
            vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 1 },
                PathStep::Block(0)
            ]
        );
        assert!(
            d.paragraph_at_path(&first).is_some(),
            "deep path resolves to a real paragraph"
        );
    }
}

/// Issue #165 — accessible labels of text boxes from `<wp:docPr>`.
#[cfg(test)]
mod text_box_label_tests {
    use super::*;

    fn text_box(anchor_doc_pr: Option<&str>, source: Option<&str>) -> InlineObject {
        InlineObject {
            at: 0,
            kind: InlineKind::TextBox {
                width_emu: 914_400,
                height_emu: 457_200,
                story: Box::new(TextBoxStory {
                    source_xml: source.map(str::to_string),
                    ..TextBoxStory::default()
                }),
            },
            anchor: anchor_doc_pr.map(|x| {
                Box::new(FloatAnchor {
                    doc_pr_xml: Some(x.to_string()),
                    ..FloatAnchor::default()
                })
            }),
            source_xml: None,
            drawing: None,
            look: None,
        }
    }

    #[test]
    fn anchor_doc_pr_names_and_describes_the_box() {
        let io = text_box(
            Some(r#"<wp:docPr id="3" name="Callout &amp; note" descr='Side &#x2014; bar'/>"#),
            None,
        );
        assert_eq!(
            io.text_box_label(),
            Some((
                Some("Callout & note".to_string()),
                Some("Side \u{2014} bar".to_string())
            ))
        );
    }

    #[test]
    fn inline_box_reads_the_outer_doc_pr_from_its_source() {
        let src = r#"<w:drawing><wp:inline><wp:docPrX name="no"/><wp:docPr id="1" name="Outer" descr="  "/><wps:txbx><w:txbxContent><wp:docPr id="2" name="Inner"/></w:txbxContent></wps:txbx></wp:inline></w:drawing>"#;
        let io = text_box(None, Some(src));
        assert_eq!(io.text_box_label(), Some((Some("Outer".to_string()), None)));
    }

    #[test]
    fn vml_alt_is_the_description_and_non_boxes_have_no_label() {
        let src = r#"<w:pict><v:shapetype alt="x"/><v:shape id="s" alt="Pull quote"><v:textbox/></v:shape></w:pict>"#;
        assert_eq!(
            text_box(None, Some(src)).text_box_label(),
            Some((None, Some("Pull quote".to_string())))
        );
        assert_eq!(text_box(None, None).text_box_label(), Some((None, None)));
        let pic = InlineObject {
            at: 0,
            kind: InlineKind::NoteSelfRef {
                kind: NoteKind::Footnote,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        };
        assert_eq!(pic.text_box_label(), None);
    }
}

#[cfg(test)]
mod image_label_tests {
    use super::*;

    fn image(anchor_doc_pr: Option<&str>, source: Option<&str>) -> InlineObject {
        InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: "rId1".to_string(),
                width_emu: 914_400,
                height_emu: 914_400,
                media_key: None,
                framing: Default::default(),
            },
            anchor: anchor_doc_pr.map(|x| {
                Box::new(FloatAnchor {
                    doc_pr_xml: Some(x.to_string()),
                    ..FloatAnchor::default()
                })
            }),
            source_xml: source.map(|s| s.as_bytes().to_vec()),
            drawing: None,
            look: None,
        }
    }

    #[test]
    fn anchor_doc_pr_names_and_describes_the_picture() {
        let io = image(
            Some(r#"<wp:docPr id="4" name="Diagram" descr="A flow diagram"/>"#),
            None,
        );
        assert_eq!(
            io.image_label(),
            Some((
                Some("Diagram".to_string()),
                Some("A flow diagram".to_string())
            ))
        );
    }

    #[test]
    fn inline_picture_reads_the_doc_pr_from_its_own_source() {
        let src = r#"<w:drawing><wp:inline><wp:docPr id="2" name="Logo" descr="Company logo"/></wp:inline></w:drawing>"#;
        let io = image(None, Some(src));
        assert_eq!(
            io.image_label(),
            Some((Some("Logo".to_string()), Some("Company logo".to_string())))
        );
    }

    #[test]
    fn vml_alt_is_the_description_and_non_images_have_no_label() {
        let src = r#"<w:pict><v:shape id="s" alt="Scanned page"><v:imagedata/></v:shape></w:pict>"#;
        assert_eq!(
            image(None, Some(src)).image_label(),
            Some((None, Some("Scanned page".to_string())))
        );
        assert_eq!(image(None, None).image_label(), Some((None, None)));
        let tb = InlineObject {
            at: 0,
            kind: InlineKind::NoteSelfRef {
                kind: NoteKind::Footnote,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        };
        assert_eq!(tb.image_label(), None);
    }
}

/// Issue #85 — crash-recovery persistence of the undo stack.
#[cfg(test)]
mod undo_history_tests {
    use super::*;

    fn stack_with(n_pushes: usize, cap: usize) -> UndoStack {
        let mut s = UndoStack::new(DocumentTree::from_text("0"), cap);
        for i in 1..=n_pushes {
            s.push(DocumentTree::from_text(&i.to_string()));
        }
        s
    }

    fn text(d: &DocumentTree) -> &str {
        d.paragraph_text(0).unwrap()
    }

    /// Epic #555 row 35 — every history step has an id: `push` mints a
    /// fresh one, `replace_current` keeps it, undo / redo walk back to the
    /// same ids, a new push after an undo drops the redo branch's ids, and
    /// overflow drops the oldest with its snapshot.
    #[test]
    fn step_ids_follow_push_replace_undo_redo_and_overflow() {
        let mut s = stack_with(2, 3); /* "0" "1" "2" */
        let two = s.current_step().unwrap();
        s.replace_current(DocumentTree::from_text("2b"));
        assert_eq!(s.current_step(), Some(two), "an amended step keeps its id");
        assert!(s.undo());
        let one = s.current_step().unwrap();
        assert_ne!(one, two);
        assert!(s.redo());
        assert_eq!(s.current_step(), Some(two));
        assert!(s.undo());
        s.push(DocumentTree::from_text("x"));
        let x = s.current_step().unwrap();
        assert!(![one, two].contains(&x), "a push mints a fresh id");
        assert!(!s.has_step(two), "the dropped redo branch's id is gone");
        assert!(s.has_step(one));
        s.push(DocumentTree::from_text("y")); /* cap 3: "0" falls out */
        assert_eq!(s.depth(), 3);
        assert!(s.has_step(one) && s.has_step(x));
        let rebuilt = UndoStack::from_history(vec![DocumentTree::from_text("r")], 0, 3);
        assert!(rebuilt.current_step().is_some());
        assert_ne!(
            rebuilt.current_step(),
            s.current_step(),
            "ids are process-unique"
        );
    }

    /// Issues #447 / #1343 — what belongs to the file has no history of its
    /// own, and a history can end without the document.
    #[test]
    fn the_whole_history_changes_or_ends() {
        let mut s = stack_with(2, 3); /* "0" "1" "2" */
        assert!(s.undo());
        let revision = s.revision();
        s.change_every_step(|doc| doc.settings.mirror_margins = true);
        assert!(s.revision() > revision, "another current document");
        assert!(s.current().settings.mirror_margins);
        assert!(s.undo() && s.current().settings.mirror_margins);
        assert!(s.redo() && s.redo() && s.current().settings.mirror_margins);
        assert!(s.undo());
        let step = s.current_step().unwrap();
        s.forget_history();
        assert_eq!((text(s.current()), s.depth()), ("1", 1));
        assert!(!s.has_step(step) && !s.undo() && !s.redo());
        s.push(DocumentTree::from_text("next"));
        assert!(s.undo());
        assert_eq!(text(s.current()), "1");
    }

    /// Issue #774 — an armed push amends the current step: same id, same
    /// depth, the redo branch dropped, the revision bumped; the cap counts
    /// steps; the bottom entry is never amended; disarming without a push
    /// leaves the next push a plain one.
    #[test]
    fn a_coalesced_push_amends_the_current_step() {
        let mut s = stack_with(1, 3); /* "0" "1" */
        let one = s.current_step().unwrap();
        let rev = s.revision();
        s.coalesce_next_push();
        s.push(DocumentTree::from_text("1b"));
        assert_eq!(s.current_step(), Some(one), "the burst keeps its step");
        assert_eq!(s.depth(), 2);
        assert_eq!(text(s.current()), "1b");
        assert_eq!(s.revision(), rev + 1);
        assert!(s.undo());
        assert_eq!(text(s.current()), "0", "one undo takes the whole burst");
        assert!(s.redo());
        assert_eq!(text(s.current()), "1b");
        /* Armed for one push only. */
        s.coalesce_next_push();
        s.push(DocumentTree::from_text("1c"));
        s.push(DocumentTree::from_text("2"));
        assert_eq!(s.depth(), 3);
        assert_ne!(s.current_step(), Some(one));
        /* Disarmed by `end_coalesce`. */
        s.coalesce_next_push();
        s.end_coalesce();
        s.push(DocumentTree::from_text("3")); /* cap 3: "0" falls out */
        assert_eq!(s.depth(), 3);
        assert_eq!(text(s.current()), "3");
        /* Never the bottom entry. */
        let mut b = UndoStack::new(DocumentTree::from_text("base"), 3);
        b.coalesce_next_push();
        b.push(DocumentTree::from_text("x"));
        assert_eq!(b.depth(), 2, "the base state stays undoable-to");
        /* Issue #1427 — and what went on with it is known as less than a step,
        the step behind that is a whole one. */
        assert!(b.undoes_less());
        b.push(DocumentTree::from_text("y"));
        assert!(!b.undoes_less());
        assert!(b.undo());
        assert!(b.undoes_less() && b.undo() && b.undoes_less());
        assert_eq!(text(b.current()), "base");
        /* Issue #1428 — a step that was none is known as none. */
        assert!(b.stepped() && !b.undo() && !b.stepped());
        assert!(b.redo() && b.stepped());
        /* A window's step ids are aligned with its entries. */
        let (win, _) = s.history_window(1, 0);
        let ids = s.history_window_steps(1, 0);
        assert_eq!(win.len(), ids.len());
        assert_eq!(ids.last().copied().flatten(), s.current_step());
        assert_eq!(s.step_at(s.depth() as usize - 1), s.current_step());
    }

    #[test]
    fn history_window_keeps_the_newest_entries_and_remaps_the_cursor() {
        let s = stack_with(9, 100); /* entries "0".."9", cursor 9 */
        let (win, cursor) = s.history_window(3, 3);
        assert_eq!(win.len(), 4);
        assert_eq!(text(&win[0]), "6");
        assert_eq!(text(&win[3]), "9");
        assert_eq!(cursor, 3);
        assert_eq!(text(&win[cursor]), text(s.current()));
    }

    /// Issue #1428 — after a run of Undo the window has an end in front of the
    /// current document too.
    #[test]
    fn history_window_has_an_end_in_front_of_the_current_document() {
        let mut s = stack_with(99, 100);
        for _ in 0..60 {
            assert!(s.undo());
        }
        assert_eq!(text(s.current()), "39");
        let texts = |behind, ahead| {
            let (win, cursor) = s.history_window(behind, ahead);
            assert_eq!(text(&win[cursor]), "39");
            assert_eq!(s.history_window_steps(behind, ahead).len(), win.len());
            assert_eq!(
                s.history_window_steps(behind, ahead)[cursor],
                s.current_step()
            );
            win.iter().map(|d| text(d).to_string()).collect::<Vec<_>>()
        };
        assert_eq!(texts(0, 0), ["39"]);
        assert_eq!(texts(2, 1), ["37", "38", "39", "40"]);
        assert_eq!(texts(usize::MAX, usize::MAX).len(), 100);
        assert_eq!(s.behind().map(text).next(), Some("38"));
        assert_eq!(s.ahead().map(text).next(), Some("40"));
        assert_eq!((s.behind().count(), s.ahead().count()), (39, 60));
    }

    #[test]
    fn history_window_with_fewer_entries_than_max_returns_everything() {
        let s = stack_with(2, 100);
        let (win, cursor) = s.history_window(15, 15);
        assert_eq!(win.len(), 3);
        assert_eq!(cursor, 2);
    }

    #[test]
    fn from_history_round_trips_a_window_and_keeps_undo_redo_working() {
        let s = stack_with(9, 100);
        let (win, cursor) = s.history_window(3, 0);
        let mut r = UndoStack::from_history(win, cursor, 100);
        assert_eq!(text(r.current()), "9");
        assert_eq!(r.depth(), 4);
        assert!(r.can_undo());
        assert!(!r.can_redo());
        assert!(r.undo());
        assert_eq!(text(r.current()), "8");
        assert!(r.redo());
        assert_eq!(text(r.current()), "9");
        /* Below the window there is nothing to undo into. */
        assert!(r.undo() && r.undo() && r.undo());
        assert!(!r.undo());
        assert_eq!(text(r.current()), "6");
        assert_eq!(r.revision(), 5, "fresh revision counter, bumped per op");
    }

    #[test]
    fn from_history_sanitizes_hostile_input() {
        let fresh = UndoStack::from_history(Vec::new(), 7, 100);
        assert_eq!(fresh.depth(), 1);
        assert!(!fresh.can_undo());

        let docs = vec![DocumentTree::from_text("a"), DocumentTree::from_text("b")];
        let clamped = UndoStack::from_history(docs, 99, 100);
        assert_eq!(text(clamped.current()), "b");

        /* A window larger than the cap is trimmed from the bottom. */
        let big: Vec<_> = (0..10)
            .map(|i| DocumentTree::from_text(&i.to_string()))
            .collect();
        let trimmed = UndoStack::from_history(big, 9, 4);
        assert_eq!(trimmed.depth(), 4);
        assert_eq!(text(trimmed.current()), "9");
        assert_eq!(trimmed.cap(), 4);
    }
}

/// Issues #114–#117 — wire-value validation at the model boundary. Table-
/// driven over the scripts that broke the #90 sweep: Arabic (2-byte
/// scalars), stacked combining marks, emoji (4-byte), ZWJ sequences.
#[cfg(test)]
mod wire_validation_tests {
    use super::*;

    const ARABIC: &str = "السلام"; // six 2-byte letters, 12 bytes

    const SAMPLES: &[&str] = &[
        "السلام عليكم ورحمة الله",
        "e\u{0301}\u{0301}\u{0301}",
        "🙂🙂 emoji run",
        "👨\u{200D}👩\u{200D}👧 family",
        "mixed عربي 🙂 e\u{0301} end",
        "",
        "a",
    ];

    fn every_offset(text: &str) -> impl Iterator<Item = u32> {
        0..=(text.len() as u32 + 3)
    }

    fn pos(block: u32, offset: u32) -> LogicalPos {
        LogicalPos {
            path: BlockPath::top(block),
            offset,
        }
    }

    fn bold() -> SpanStyle {
        SpanStyle {
            bold: Some(true),
            ..Default::default()
        }
    }

    fn para(text: &str) -> Paragraph {
        Paragraph {
            text: text.to_string(),
            ..Default::default()
        }
    }

    /// Every stored offset that later slices `text` sits on a char boundary.
    fn assert_boundaries(p: &Paragraph) {
        let ok = |o: u32| p.text.is_char_boundary(o as usize);
        for s in &p.spans {
            assert!(
                ok(s.start) && ok(s.end),
                "span {:?} in {:?}",
                (s.start, s.end),
                p.text
            );
        }
        for f in &p.fields {
            assert!(
                ok(f.start) && ok(f.end),
                "field {:?} in {:?}",
                (f.start, f.end),
                p.text
            );
        }
        for r in &p.revisions {
            assert!(
                ok(r.start) && ok(r.end),
                "revision {:?} in {:?}",
                (r.start, r.end),
                p.text
            );
        }
    }

    fn all_paragraphs(doc: &DocumentTree) -> Vec<&Paragraph> {
        fn walk<'a>(b: &'a Block, out: &mut Vec<&'a Paragraph>) {
            match b {
                Block::Paragraph(p) => out.push(p),
                Block::Table(t) => {
                    for row in &t.rows {
                        for cell in &row.cells {
                            for cb in &cell.blocks {
                                walk(cb, out);
                            }
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for b in doc.blocks.iter() {
            walk(b, &mut out);
        }
        out
    }

    #[test]
    fn snap_offset_floors_to_char_boundary_and_is_idempotent() {
        for text in SAMPLES {
            for off in every_offset(text) {
                let s = snap_offset(text, off);
                let cap = (off as usize).min(text.len());
                assert!(text.is_char_boundary(s as usize), "{text:?} @ {off}");
                assert!(s as usize <= cap, "snap never moves forward");
                assert_eq!(snap_offset(text, s), s, "idempotent");
                /* Floor: no boundary strictly between the snap and the cap. */
                for k in (s as usize + 1)..=cap {
                    assert!(
                        !text.is_char_boundary(k),
                        "{text:?}: {k} is a closer boundary"
                    );
                }
            }
        }
        assert_eq!(snap_offset(ARABIC, 1), 0);
        assert_eq!(snap_offset(ARABIC, 3), 2);
        assert_eq!(snap_offset(ARABIC, 12), 12);
        assert_eq!(snap_offset(ARABIC, 13), 12);
        assert_eq!(snap_offset("🙂", 2), 0);
        assert_eq!(
            snap_offset("e\u{0301}", 2),
            1,
            "a combining mark is its own scalar"
        );
    }

    #[test]
    fn paragraph_primitives_never_panic_at_any_offset_pair() {
        for text in SAMPLES {
            let p = para(text);
            for a in every_offset(text) {
                for b in every_offset(text) {
                    let d = p.delete_text(a, b);
                    assert_boundaries(&d);
                    let (l, r) = p.split_at(a);
                    assert_eq!(l.text.len() + r.text.len(), text.len());
                    assert_boundaries(&l);
                    assert_boundaries(&r);
                    let styled = p.apply_style(a, b, bold());
                    assert_boundaries(&styled);
                    let spliced = p.with_spliced_range(a, b, "XY");
                    assert_boundaries(&spliced);
                    let (ws, we) = p.word_bounds(a);
                    assert!(
                        text.is_char_boundary(ws as usize) && text.is_char_boundary(we as usize)
                    );
                    assert!(text.is_char_boundary(p.prev_offset(a) as usize));
                    assert!(text.is_char_boundary(p.next_offset(a) as usize));
                }
            }
        }
    }

    #[test]
    fn document_text_ops_snap_mid_scalar_offsets_and_never_panic() {
        for text in SAMPLES {
            let doc = DocumentTree::from_text(text);
            for a in every_offset(text) {
                for b in every_offset(text) {
                    let results = [
                        doc.delete_range(pos(0, a), pos(0, b)),
                        doc.insert_text(pos(0, a), "x"),
                        doc.split_paragraph(pos(0, a)),
                        doc.apply_style(pos(0, a), pos(0, b), bold()),
                        doc.tracked_delete_range(pos(0, a), pos(0, b), "a".into(), "d".into()),
                        doc.tracked_insert_text(pos(0, a), "yz", "a".into(), "d".into()),
                        doc.tracked_apply_style(pos(0, a), pos(0, b), bold(), "a", "d"),
                        doc.insert_field_at(pos(0, a), "PAGE", "1"),
                        doc.insert_comment(
                            pos(0, a),
                            pos(0, b),
                            "c".into(),
                            "a".into(),
                            "d".into(),
                        )
                        .0,
                    ];
                    for d in &results {
                        for p in all_paragraphs(d) {
                            assert_boundaries(p);
                        }
                    }
                    let _ = doc.text_range(pos(0, a), pos(0, b));
                    let _ = doc.slice_blocks(pos(0, a), pos(0, b));
                }
            }
        }
    }

    #[test]
    fn mid_scalar_offsets_resolve_to_the_boundary_before_the_scalar() {
        let doc = DocumentTree::from_text(ARABIC);
        /* [1, 3) snaps to [0, 2): exactly the first letter goes. */
        let d = doc.delete_range(pos(0, 1), pos(0, 3));
        assert_eq!(d.to_plain_text(), &ARABIC[2..]);
        /* Insert at 3 lands at 2. */
        let d = doc.insert_text(pos(0, 3), "x");
        assert_eq!(
            d.to_plain_text(),
            format!("{}x{}", &ARABIC[..2], &ARABIC[2..])
        );
        /* Split at 3 splits at 2. */
        let d = doc.split_paragraph(pos(0, 3));
        assert_eq!(d.blocks[0].as_paragraph().unwrap().text, &ARABIC[..2]);
        assert_eq!(d.blocks[1].as_paragraph().unwrap().text, &ARABIC[2..]);
        /* A mid-scalar style range snaps to the enclosing boundaries. */
        let d = doc.apply_style(pos(0, 1), pos(0, 5), bold());
        let spans = &d.blocks[0].as_paragraph().unwrap().spans;
        assert_eq!((spans[0].start, spans[0].end), (0, 4));
        /* Reads agree with writes. */
        assert_eq!(doc.text_range(pos(0, 1), pos(0, 5)), &ARABIC[0..4]);
    }

    #[test]
    fn tracked_insert_revision_anchors_on_the_pre_insert_boundary() {
        let doc = DocumentTree::from_text(ARABIC);
        let d = doc.tracked_insert_text(pos(0, 3), "zz", "a".into(), "d".into());
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.text, format!("{}zz{}", &ARABIC[..2], &ARABIC[2..]));
        assert_eq!(p.revisions.len(), 1);
        assert_eq!((p.revisions[0].start, p.revisions[0].end), (2, 4));
    }

    #[test]
    fn field_anchor_snaps_to_the_pre_insert_boundary() {
        let doc = DocumentTree::from_text(ARABIC);
        let d = doc.insert_field_at(pos(0, 3), "PAGE", "1");
        let p = d.blocks[0].as_paragraph().unwrap();
        assert_eq!(p.text, format!("{}1{}", &ARABIC[..2], &ARABIC[2..]));
        assert_eq!((p.fields[0].start, p.fields[0].end), (2, 3));
    }

    #[test]
    fn out_of_range_block_paths_are_no_ops_not_panics() {
        let doc = DocumentTree::from_text("one");
        let far = pos(7, 2);
        let _ = doc.delete_range(far.clone(), pos(9, 3));
        let _ = doc.apply_style(far.clone(), pos(9, 3), bold());
        let _ = doc.split_paragraph(far.clone());
        let _ = doc.insert_text(far, "x");
        let mut blocks = doc.blocks.clone();
        assert!(
            replace_block_in_top(
                &mut blocks,
                &BlockPath::top(5),
                Block::Paragraph(Paragraph::default())
            )
            .is_none()
        );
        assert_eq!(blocks.len(), 1, "an out-of-range replace touched nothing");
    }

    // ---- tables (#114 / #116) -------------------------------------------------

    #[test]
    fn check_table_dims_enforces_the_caps_before_any_allocation() {
        assert_eq!(check_table_dims(0, 3), Err(TableError::ZeroDimension));
        assert_eq!(check_table_dims(3, 0), Err(TableError::ZeroDimension));
        assert!(matches!(
            check_table_dims(u32::MAX, u32::MAX),
            Err(TableError::TooManyRows { .. })
        ));
        assert!(matches!(
            check_table_dims(32_768, 1),
            Err(TableError::TooManyRows { .. })
        ));
        assert!(matches!(
            check_table_dims(1, 64),
            Err(TableError::TooManyCols { .. })
        ));
        assert!(matches!(
            check_table_dims(2_000, 63),
            Err(TableError::TooManyCells { .. })
        ));
        for (r, c) in [(1, 1), (32_767, 2), (1_040, 63), (63, 63)] {
            assert_eq!(check_table_dims(r, c), Ok(()), "{r}x{c} is legal");
        }
        let doc = DocumentTree::from_text("x");
        /* The #114 reproducer: a ~128 GB request must return, not abort. */
        assert!(matches!(
            doc.try_insert_table(BlockPath::top(0), u32::MAX, u32::MAX),
            Err(TableError::TooManyRows { .. })
        ));
        assert_eq!(
            doc.try_insert_table(BlockPath::top(0), 0, 1).err(),
            Some(TableError::ZeroDimension)
        );
        let ok = doc.try_insert_table(BlockPath::top(0), 2, 3).unwrap();
        let t = ok.blocks[0].as_table().unwrap();
        assert_eq!((t.rows.len(), t.rows[0].cells.len()), (2, 3));
    }

    // ---- scale / render-date validation (#186 / #187) ----------------------

    #[test]
    fn validate_finite_scale_rejects_nan_and_infinity_only() {
        assert!(matches!(
            validate_finite_scale(f32::NAN),
            Err(ScaleError::NotFinite { .. })
        ));
        assert!(matches!(
            validate_finite_scale(f32::INFINITY),
            Err(ScaleError::NotFinite { .. })
        ));
        assert!(matches!(
            validate_finite_scale(f32::NEG_INFINITY),
            Err(ScaleError::NotFinite { .. })
        ));
        // Finite is `Ok` regardless of whether it's inside the documented
        // clamp range — `validate_finite_scale` only guards finiteness;
        // `do_set_zoom` / `do_set_device_scale` still clamp the range.
        for v in [0.0_f32, 1.0, 0.25, 4.0, 0.5, 8.0, -1.0, 1_000.0] {
            assert_eq!(validate_finite_scale(v), Ok(()), "{v} is finite");
        }
    }

    #[test]
    fn validate_render_date_enforces_calendar_bounds() {
        // The #187 repro: a fuzzer-sent `month: 960_639_140`.
        assert!(matches!(
            validate_render_date(2026, 960_639_140, 5, None, None, None),
            Err(DateError::MonthOutOfRange { .. })
        ));
        assert!(matches!(
            validate_render_date(0, 1, 1, None, None, None),
            Err(DateError::YearOutOfRange { year: 0 })
        ));
        assert!(matches!(
            validate_render_date(10_000, 1, 1, None, None, None),
            Err(DateError::YearOutOfRange { year: 10_000 })
        ));
        assert!(matches!(
            validate_render_date(2026, 0, 1, None, None, None),
            Err(DateError::MonthOutOfRange { month: 0 })
        ));
        assert!(matches!(
            validate_render_date(2026, 13, 1, None, None, None),
            Err(DateError::MonthOutOfRange { month: 13 })
        ));
        // April has 30 days.
        assert!(matches!(
            validate_render_date(2026, 4, 31, None, None, None),
            Err(DateError::DayOutOfRange { .. })
        ));
        // 2026 is not a leap year; 2024 is.
        assert!(matches!(
            validate_render_date(2026, 2, 29, None, None, None),
            Err(DateError::DayOutOfRange { .. })
        ));
        assert_eq!(validate_render_date(2024, 2, 29, None, None, None), Ok(()));
        assert!(matches!(
            validate_render_date(2026, 1, 0, None, None, None),
            Err(DateError::DayOutOfRange { day: 0, .. })
        ));
        assert!(matches!(
            validate_render_date(2026, 7, 5, Some(24), Some(0), None),
            Err(DateError::HourOutOfRange { hour: 24 })
        ));
        assert!(matches!(
            validate_render_date(2026, 7, 5, Some(0), Some(60), None),
            Err(DateError::MinuteOutOfRange { minute: 60 })
        ));
        assert_eq!(
            validate_render_date(2026, 7, 5, Some(23), Some(59), Some(59)),
            Ok(())
        );
        /* Issue #695 — the seconds. */
        assert!(matches!(
            validate_render_date(2026, 7, 5, Some(0), Some(0), Some(60)),
            Err(DateError::SecondOutOfRange { second: 60 })
        ));
        assert_eq!(validate_render_date(2026, 7, 5, None, None, None), Ok(()));
        assert_eq!(validate_render_date(1, 1, 1, None, None, None), Ok(()));
        assert_eq!(validate_render_date(9999, 12, 31, None, None, None), Ok(()));
    }

    #[test]
    fn infallible_insert_table_clamps_into_the_caps() {
        let doc = DocumentTree::from_text("x");
        let t = doc.insert_table(BlockPath::top(0), 5, u32::MAX);
        let t = t.blocks[0].as_table().unwrap();
        assert_eq!(
            (t.rows.len(), t.column_count()),
            (5, MAX_TABLE_COLS as usize)
        );
        let t = doc.insert_table(BlockPath::top(0), u32::MAX, u32::MAX);
        let t = t.blocks[0].as_table().unwrap();
        assert_eq!(t.column_count(), MAX_TABLE_COLS as usize);
        assert_eq!(t.rows.len() as u64, MAX_TABLE_CELLS / MAX_TABLE_COLS as u64);
        let t = doc.insert_table(BlockPath::top(0), 0, 0);
        let t = t.blocks[0].as_table().unwrap();
        assert_eq!((t.rows.len(), t.column_count()), (1, 1));
    }

    #[test]
    fn resolve_table_target_returns_typed_errors() {
        let doc = DocumentTree::from_text("p").insert_table(BlockPath::top(0), 2, 3);
        assert!(matches!(
            doc.resolve_table(&BlockPath::top(1)),
            Err(TableError::NotATable { .. })
        ));
        assert!(matches!(
            doc.resolve_table(&BlockPath::top(9)),
            Err(TableError::NotATable { .. })
        ));
        assert!(matches!(
            doc.resolve_table(&BlockPath::root()),
            Err(TableError::NotATable { .. })
        ));
        assert!(doc.resolve_table(&BlockPath::top(0)).is_ok());
        assert_eq!(
            doc.resolve_table_target(&BlockPath::top(0), Some(2), None)
                .err(),
            Some(TableError::RowOutOfRange { row: 2, rows: 2 })
        );
        assert_eq!(
            doc.resolve_table_target(&BlockPath::top(0), Some(1), Some(3))
                .err(),
            Some(TableError::ColOutOfRange { col: 3, cols: 3 })
        );
        assert_eq!(
            doc.resolve_table_target(&BlockPath::top(0), None, Some(3))
                .err(),
            Some(TableError::ColOutOfRange { col: 3, cols: 3 })
        );
        assert!(
            doc.resolve_table_target(&BlockPath::top(0), Some(1), Some(2))
                .is_ok()
        );
        assert!(
            doc.resolve_table_target(&BlockPath::top(0), None, Some(2))
                .is_ok()
        );
        /* A cell paragraph is not a table … */
        let cell_para = BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(0));
        assert!(matches!(
            doc.resolve_table(&cell_para),
            Err(TableError::NotATable { .. })
        ));
        /* … and (issue #175) a real nested table resolves to ITSELF, with
        its own bounds. */
        let mut nested = doc.clone();
        let mut blocks = nested.blocks.clone();
        let mut b = blocks[0].clone();
        if let Block::Table(t) = &mut b {
            t.rows[0].cells[0]
                .blocks
                .push(Block::Table(Table::default()));
        }
        blocks.set(0, b);
        nested.blocks = blocks;
        let nested_path = BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(1));
        assert!(
            nested
                .resolve_table(&nested_path)
                .is_ok_and(|t| t.rows.is_empty())
        );
        assert_eq!(
            nested
                .resolve_table_target(&nested_path, Some(0), None)
                .err(),
            Some(TableError::RowOutOfRange { row: 0, rows: 0 })
        );
        /* Every error renders as a human-readable message. */
        for e in [
            TableError::NotATable {
                path: BlockPath::top(1),
            },
            TableError::RowOutOfRange { row: 2, rows: 2 },
            TableError::ZeroDimension,
            TableError::TooManyCells {
                requested: 1,
                max: 1,
            },
        ] {
            assert!(!e.to_string().is_empty());
        }
    }

    #[test]
    fn table_growth_is_capped() {
        let wide = Table {
            grid: vec![1; MAX_TABLE_COLS as usize],
            rows: vec![TableRow::default()].into(),
            ..Default::default()
        };
        assert!(matches!(
            wide.check_growth(0, 1),
            Err(TableError::TooManyCols { .. })
        ));
        assert_eq!(wide.check_growth(1, 0), Ok(()));
        let tall = Table {
            grid: vec![1; 2],
            rows: (0..MAX_TABLE_ROWS).map(|_| TableRow::default()).collect(),
            ..Default::default()
        };
        assert!(matches!(
            tall.check_growth(1, 0),
            Err(TableError::TooManyRows { .. })
        ));
        assert!(matches!(
            tall.check_growth(0, 1),
            Err(TableError::TooManyCells { .. })
        ));
    }

    #[test]
    fn table_mutations_with_out_of_range_indices_never_panic() {
        let doc = DocumentTree::from_text("p").insert_table(BlockPath::top(0), 2, 2);
        let paths = [
            BlockPath::top(0),
            BlockPath::top(1),
            BlockPath::top(7),
            BlockPath::root(),
            BlockPath::top(0).push(PathStep::Cell { row: 0, col: 0 }),
        ];
        for path in &paths {
            for r in [0u32, 1, 2, 99] {
                for c in [0u32, 1, 2, 99] {
                    let _ = doc.insert_row(path.clone(), r as usize);
                    let _ = doc.delete_row(path.clone(), r);
                    let _ = doc.insert_column(path.clone(), c as usize);
                    let _ = doc.delete_column(path.clone(), c);
                    let _ = doc.merge_cells(path.clone(), r, c, 99, 99);
                    let _ = doc.merge_cells(path.clone(), 99, 99, r, c);
                    let _ = doc.merge_cells(path.clone(), r, c, 0, 0);
                    let _ = doc.split_cell(path.clone(), r, c);
                    let _ = doc.set_cell_shading(path.clone(), r, c, Some([1, 2, 3, 4]));
                    let _ = doc.set_cell_borders(path.clone(), r, c, CellBorders::default());
                }
            }
            let _ = doc.delete_table(path.clone());
        }
        /* The `len - 1` underflow: merge across a row that has no cells. */
        let mut hollow = doc.clone();
        let mut blocks = hollow.blocks.clone();
        let mut b = blocks[0].clone();
        if let Block::Table(t) = &mut b {
            t.rows[0].cells.clear();
        }
        blocks.set(0, b);
        hollow.blocks = blocks;
        let _ = hollow.merge_cells(BlockPath::top(0), 0, 0, 1, 1);
        let _ = hollow.merge_cells(BlockPath::top(0), 1, 0, 0, 1);
        let _ = hollow.merge_cells(BlockPath::top(0), 1, 5, 1, 9);
    }
}

/// Issues #199 / #106 — the travel rules of [`SourceMarkup`].
#[cfg(test)]
mod source_markup_tests {
    use super::*;

    fn run(start: u32, end: u32, rsid: &str) -> SourceRun {
        SourceRun {
            start,
            end,
            attrs: vec![SourceAttr {
                name: "w:rsidR".into(),
                value: rsid.into(),
                ..Default::default()
            }],
            ..SourceRun::default()
        }
    }

    fn marker(at: u32) -> SourceMarker {
        SourceMarker {
            at,
            xml: b"<w:proofErr/>".to_vec(),
            ..SourceMarker::default()
        }
    }

    /// "Hello " [0,6) + "world" [6,11), a marker at 6 and one at the end.
    fn para() -> Paragraph {
        Paragraph {
            text: "Hello world".into(),
            source_markup: Some(Box::new(SourceMarkup {
                text_len: 11,
                attrs: vec![
                    SourceAttr {
                        name: "w14:paraId".into(),
                        value: "1A2B3C4D".into(),
                        ..Default::default()
                    },
                    SourceAttr {
                        name: "w:rsidR".into(),
                        value: "00A1".into(),
                        ..Default::default()
                    },
                ],
                ppr: None,
                runs: vec![run(0, 6, "01"), run(6, 11, "02")],
                markers: vec![marker(6), marker(11)],
                ..Default::default()
            })),
            ..Paragraph::default()
        }
    }

    fn markup(p: &Paragraph) -> &SourceMarkup {
        p.source_markup.as_deref().unwrap()
    }

    fn ranges(m: &SourceMarkup) -> Vec<(u32, u32)> {
        m.runs.iter().map(|r| (r.start, r.end)).collect()
    }

    #[test]
    fn insert_extends_the_run_it_ends_or_lands_in() {
        let doc = DocumentTree {
            blocks: vec![Block::Paragraph(para())].into(),
            ..DocumentTree::default()
        };
        let pos = |o| LogicalPos {
            path: BlockPath::top(0),
            offset: o,
        };
        /* At a run boundary: the run ending there grows, the next shifts. */
        let d = doc.insert_text(pos(6), "XY");
        let m = markup(d.nth_paragraph(0).unwrap());
        assert_eq!(ranges(m), vec![(0, 8), (8, 13)]);
        assert_eq!(m.markers[0].at, 8);
        assert_eq!(m.text_len, 13);
        /* At the paragraph end: the last run continues. */
        let d = doc.insert_text(pos(11), "!");
        let m = markup(d.nth_paragraph(0).unwrap());
        assert_eq!(ranges(m), vec![(0, 6), (6, 12)]);
        assert_eq!(m.markers[1].at, 12);
        /* At the paragraph start: the first run. */
        let d = doc.insert_text(pos(0), ">");
        assert_eq!(
            ranges(markup(d.nth_paragraph(0).unwrap())),
            vec![(0, 7), (7, 12)]
        );
    }

    /// Issue #276 — style spans follow the SAME run choice as the source
    /// markup: the span holding the character before the insertion grows
    /// over it (at the paragraph start: the span holding the first
    /// character), so typed text continues that run's formatting.
    #[test]
    fn insert_continues_the_style_span_before_the_caret() {
        let bold = SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        };
        let mut p = para();
        p.spans = vec![StyleRun {
            start: 0,
            end: 6,
            style: bold.clone(),
        }];
        let doc = DocumentTree {
            blocks: vec![Block::Paragraph(p)].into(),
            ..DocumentTree::default()
        };
        let pos = |o| LogicalPos {
            path: BlockPath::top(0),
            offset: o,
        };
        /* At the bold span's end: it grows, exactly like source run 0. */
        let d = doc.insert_text(pos(6), "XY");
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!((p.spans[0].start, p.spans[0].end), (0, 8));
        assert_eq!(ranges(markup(p)), vec![(0, 8), (8, 13)]);
        assert_eq!(p.typing_style_at(8), bold);
        /* At the paragraph start: the first span. */
        let d = doc.insert_text(pos(0), ">");
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!((p.spans[0].start, p.spans[0].end), (0, 7));
        /* After unstyled text: stays unstyled. */
        let d = doc.insert_text(pos(11), "!");
        let p = d.nth_paragraph(0).unwrap();
        assert_eq!(p.spans.len(), 1);
        assert_eq!(p.style_at(11), SpanStyle::default());
    }

    #[test]
    fn delete_clips_runs_and_collapses_markers() {
        let p = para().delete_text(4, 8);
        let m = markup(&p);
        assert_eq!(ranges(m), vec![(0, 4), (4, 7)]);
        assert_eq!(m.markers[0].at, 4);
        assert_eq!(m.text_len, 7);
        assert!(m.offsets_valid(p.text.len()));
        /* Deleting a whole run drops it. */
        let p = para().delete_text(6, 11);
        assert_eq!(ranges(markup(&p)), vec![(0, 6)]);
    }

    #[test]
    fn split_keeps_identity_left_and_rsids_on_both_halves() {
        let (l, r) = para().split_at(8);
        let (ml, mr) = (markup(&l), markup(&r));
        assert_eq!(ranges(ml), vec![(0, 6), (6, 8)]);
        assert_eq!(ranges(mr), vec![(0, 3)]);
        assert_eq!(ml.runs[1].attrs, mr.runs[0].attrs, "split run: both halves");
        assert!(ml.attrs.iter().any(|a| a.name == "w14:paraId"));
        assert!(!mr.attrs.iter().any(|a| a.name == "w14:paraId"));
        assert!(mr.attrs.iter().any(|a| a.name == "w:rsidR"));
        assert_eq!(ml.markers.len(), 1);
        assert_eq!(mr.markers[0].at, 3);
        assert!(ml.offsets_valid(l.text.len()) && mr.offsets_valid(r.text.len()));
    }

    #[test]
    fn concat_shifts_the_tail_and_keeps_the_head_identity() {
        let (l, r) = para().split_at(8);
        let joined = l.concat(&r);
        let m = markup(&joined);
        assert_eq!(ranges(m), vec![(0, 6), (6, 11)], "one run again");
        assert_eq!(
            m.markers.iter().map(|k| k.at).collect::<Vec<_>>(),
            vec![6, 11]
        );
        assert!(m.attrs.iter().any(|a| a.name == "w14:paraId"));
        assert!(m.offsets_valid(joined.text.len()));
    }

    #[test]
    fn an_unaware_text_edit_goes_stale_instead_of_misplacing() {
        let mut p = para();
        p.text.push_str(" more");
        assert!(!markup(&p).offsets_valid(p.text.len()));
        /* A later remap keeps an explicitly stale record stale. (A remap
        over a SILENTLY out-of-step record trips the issue #250 test
        assertion instead — see `text_remap::tests`.) */
        p.source_markup.as_deref_mut().unwrap().text_len = STALE_TEXT_LEN;
        let q = p.delete_text(0, 1);
        assert!(!markup(&q).offsets_valid(q.text.len()));
    }

    #[test]
    fn clipboard_fragments_drop_the_markup() {
        assert!(strip_section_marker(para()).source_markup.is_none());
    }
}
