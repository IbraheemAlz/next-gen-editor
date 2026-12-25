//! `layout` — paragraph + page box layout on top of `text-pipeline`.
//!
//! Phase 3: a hierarchical box model (`boxes`) — `PageBox` → `ParagraphBox` →
//! `LineBox` → `VisualRun` → `PositionedGlyph` — with parent-relative origins.
//! `layout_paragraph` owns all geometry; the renderer is a pure tree walk.

/* The model of a table asks for it, see `engine`. */
#![recursion_limit = "256"]

mod band_blocks;
pub mod band_drawings;
#[cfg(test)]
mod band_drawings_tests;
mod bar_tabs;
pub mod border_paint;
pub mod boxes;
mod break_rules;
mod cell_diagonal;
pub mod cell_turn;
pub mod change_bars;
mod char_fx;
pub mod check_box;
/// Issue #1077 — where the text goes on behind a "Text Wrapping" break.
mod clear_break;
pub mod column_flow;
#[cfg(test)]
mod column_flow_tests;
#[cfg(test)]
mod cuts_meet_tests;
pub mod decor;
pub mod drawing;
pub mod dropped_letter;
pub mod floats;
pub mod format_marks;
#[cfg(test)]
mod fragment_layout_tests;
mod glyph_fallback;
/// Issue #1189 — small text over a word.
pub mod guide;
mod hidden;
pub mod hyphen;
mod justify;
#[cfg(test)]
mod justify_space_tests;
mod kashida;
pub mod letter_paint;
#[cfg(test)]
mod line_compose_tests;
mod line_fill;
mod line_pitch;
mod line_runs;
#[cfg(test)]
mod line_width_tests;
pub mod mark;
pub mod marker;
pub mod math;
/// Issue #1082 — Windows metafiles, played into paths, words and bitmaps.
pub mod metafile;
mod missing_text;
#[cfg(test)]
mod nbsp_tests;
pub mod note_separator;
#[cfg(test)]
mod own_time;
pub mod page;
pub mod paginate;
#[cfg(test)]
mod pair_font_tests;
pub mod para_border;
pub mod paragraph;
pub mod pattern;
#[cfg(test)]
mod picture_line_tests;
mod probe;
#[cfg(test)]
mod probe_tests;
pub mod review_pilcrow;
mod row_cells;
pub mod shade;
pub mod shape;
pub mod shape_geometry;
pub mod shape_shadow;
#[cfg(test)]
mod sign_order_tests;
#[cfg(test)]
mod space_break_tests;
#[cfg(test)]
mod squeeze_tests;
pub mod story_wrap;
#[cfg(test)]
mod tab_tests;
pub mod table_beside;
pub mod table_bidi;
pub mod table_border;
mod table_merge;
pub mod table_place;
mod table_split;
#[cfg(test)]
mod table_split_tests;
pub mod tabs;
pub mod vector;
pub mod watchdog;
pub mod wrap;
#[cfg(test)]
mod wrap_fixtures;
/// Issue #139 — text in the openings of a wrap polygon.
mod wrap_through;

pub use band_blocks::BandBlocks;
pub use band_drawings::BandDrawing;
pub use border_paint::{
    BorderEdge, BorderPiece, BorderSide, BorderUnits, border_pieces, border_thickness,
};
pub use boxes::{
    BesideBands, COLUMN_RULE_WIDTH, CellAnchorRef, CellGap, CellStep, ColumnRegion, ColumnsBeside,
    ComplexScriptAttrs, FloatAnchorRef, FloatBox, FloatGlyph, FloatLayer, FloatOffsetPx, FloatSpec,
    FloatWrap, FontId, FootnoteEntry, GapRule, HeaderFooterBox, LayoutBlock, LayoutField, LineBox,
    LineHyphen, LineSegment, LiveText, MAX_TABLE_LAYOUT_DEPTH, MarkerBox, NoteBand, PageBorderBox,
    PageBox, PageColumn, PageDecor, ParaFlow, ParagraphBox, PictureFrame, Point, PositionedGlyph,
    ReadsAs, ReviewMarks, Size, SpanFace, SpanFx, StackCursor, StyleSpan, TabFill, TabLeaderKind,
    TableBox, TableCellBox, TableRowBox, TextAttrs, TextBoxFrame, TextBoxGlyph, VisualRun,
    WrapSide, for_each_paragraph_in_blocks, stacked_height,
};
pub use break_rules::{BreakRules, INERT_BREAK, NoteMark, line_opportunities};
pub use cell_diagonal::CellDiagonal;
pub use cell_turn::{CellTurn, fit_line};
pub use char_fx::{script_size, small_caps_size};
pub use check_box::{CheckBoxShape, CheckMark, check_mark, without_drawn_boxes};
pub use column_flow::{ColumnReflow, refit_fragment};
pub use drawing::{
    DrawingBox, DrawingImage, DrawingItem, DrawingText, FramedPicture, InlinePicture, LiveDrawing,
    rule_path, whole_picture,
};
pub use engine::{ColumnBand, ColumnLayout};
pub use floats::{resolve_page_floats, story_frame_page};
pub use format_marks::{BreakKind, BreakNames, Mark, MarkSheet, ParagraphSource};
pub use guide::{GuideBox, WordGuide};
pub use letter_paint::{LetterFx, LetterInk, TextBorder, TextLine};
pub use line_runs::LineRuns;
pub use mark::{empty_line_extents, empty_mark_pitch, mark_line_ratio};
pub use marker::ListMarker;
pub use missing_text::{
    MissingStyle, MissingText, note_unseen_text, put_missing_text, take_missing_text, text_face,
};
pub use note_separator::{NoteSeparator, NoteSeparators, note_rule_rise};
pub use page::{A4Page, Margins};
pub use paginate::{
    FOOTNOTE_SEPARATOR_HEIGHT_PT, FlowPoint, HeaderBands, HeaderRole, NoteBody,
    PageGeometry as PaginatePageGeometry, Paginator, collect_note_anchors, page_note_order,
    page_note_ordinals, renumber_paragraphs, split_paragraph_at_line, stamp_page_count,
};
pub use para_border::{
    BorderJoin, DecorEdge, ParagraphBorders, ParagraphDecor, ParagraphFill, join_stacked,
    paragraph_decor, text_inset,
};
pub use paragraph::{
    FontLinePitch, InlineObjectInfo, ParagraphConfig, WrappedParagraph, layout_fragment_wrapped,
    layout_paragraph, layout_paragraph_fragment, layout_paragraph_wrapped,
    layout_paragraph_wrapped_with_cap, wrap_band_cap,
};
pub use pattern::{MAX_PATTERN_TILES, PatternBudget, pattern_tile_bound};
pub use row_cells::{Reach, RowCells, RowFacts};
pub use shade::{ShadeFill, shade_fill};
pub use story_wrap::{BandPlace, band_frame_page, cell_content_height, cell_frame_page};
pub use table_beside::{SideTable, TableBeside, TablePlace};
pub use table_bidi::{mirror_bidi_visual, mirror_rows};
pub use table_border::{
    border_room, cell_inset, close_last_row, seen_in_cell, table_border_pieces,
};
pub use table_merge::{align_cells, fit_merged_cells, recompute_vmerge_spans};
pub use table_place::{place_row, place_table, resolve_table_placement};
pub use table_split::restack_rows;
pub use vector::{
    GradientStop, LineCap, LineJoin, PathItem, PathSeg, Transform, VectorPaint, VectorPath,
    VectorStroke,
};
pub use watchdog::{
    BlockFingerprint, DegradeReason, DegradeStage, FastPathMismatch, LayoutDegradation,
    PageRefConvergence, Watchdog, converge_page_refs, converge_stamped, geometry_fingerprint,
    verify_prefix, verify_prefix_open,
};
pub use wrap::{
    FloatKey, WrapConvergence, WrapCutout, WrapPlan, WrapVerdict, cutouts_for_float, cuts_meet,
    cuts_of_fragment, derive_plan, float_key, next_band_edge, plans_equal, segments_for_band,
};
