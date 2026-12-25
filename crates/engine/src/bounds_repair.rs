//! Issue #503 (item 1) - the restore-side repair for Word's size / point
//! bounds.
//!
//! #501 / #503 bound every door that SETS a font size or a page /
//! paragraph point field: the command guards refuse, the `.docx` reader
//! and the HTML paste door clamp. A crash-recovery snapshot is a door
//! none of them guard - its bytes come back from IndexedDB (or, for the
//! `snapshot_decode` fuzz target, from anywhere) and `Engine::restore`
//! installed them verbatim, so a `1e33` pt run or a `1e9` pt margin that
//! the command path would have refused reached layout and was defended
//! only by the paginator's cull clamp and the #499 progress bound.
//!
//! [`DocumentTree::repair_bounds`] is the restore door's clamp, the twin of
//! `repair_text_offsets` (#686, formerly #283's `repair_revision_ranges`):
//! it walks the whole model - body, table cells at every depth, text-box
//! stories, headers, footers, notes, the style table and the document
//! defaults - and pulls every value into the SAME bounds the other doors
//! enforce (`font_size_bounds`, `point_bounds`, `emu_bounds`), counting
//! what it moved. The count is reported on
//! `Event::Recovered.bounds_repaired` so the user is told (a repaired
//! value is a changed document, however small).
//!
//! What it covers is exactly what the executable rules
//! ([`crate::first_font_size_beyond_bound`] /
//! [`crate::first_point_field_beyond_bound`]) check, so "restore, then the
//! rule holds" is an invariant the `snapshot_decode` fuzz target asserts.
//! A value that is not a number (NaN survives a MessagePack float) is
//! dropped (a size becomes unset and inherits) or reset to the A4 default,
//! never clamped into a bound it has no ordering against.
//!
//! Issue #679 - the walk is an EXHAUSTIVE destructure of every struct it
//! visits (`Paragraph`, `ParaProperties`, `SpanStyle`, `InlineObject` and
//! its kinds, `FloatAnchor`, `TextBoxStory`, `Table` / `TableRow` /
//! `TableCell` and their properties, `SectionProps`, `PageGeometry`,
//! `LineNumbering`): a new numeric field does not compile until it is
//! repaired here (and scanned by the matching `first_*_beyond_bound`) or
//! classified with the reason it needs no bound. It now also holds every
//! drawing measure (extents, insets, outline width, fixed offsets,
//! `simplePos`, wrap distances and polygon vertices: the reader's
//! `EMU_EXTENT` / `EMU_COORD` 22 in, `emu_bounds`), every table measure
//! (grid columns, preferred widths, cell margins, row heights: `TWIPS`;
//! the indent: `SIGNED_TWIPS`), the line-number distance and the list
//! indents (numbering levels and the ones stamped on paragraphs). The
//! byte offsets are `offset_repair`'s (#686). Issue #639 - and the
//! document's automatic tab grid (`DocumentSettings::default_tab_stop`).

use crate::{
    Block, CellMargins, CellProperties, CellWidth, ColumnDef, ColumnSpec, DocumentTree,
    FloatAnchor, FloatOffset, HPosition, Indent, InlineKind, InlineObject, LineHeight,
    PageGeometry, PageNumType, ParaProperties, Paragraph, PropsChange, RowHeight, RowProperties,
    SectionProps, ShapeOutline, Spacing, SpanStyle, StyledRowProps, StyledTableProps, TabStop,
    Table, TableCell, TableOffset, TablePosition, TableProperties, TableRow, TableStyle,
    TableStylePart, TextBoxStory, TextDistance, TrackedProps, VPosition, border_bounds,
    font_size_bounds, page_decor::LineNumbering, point_bounds,
};

/// Word's largest drawing extent / offset (issue #459), in EMU.
const MAX_EMU: i64 = crate::MAX_DRAWING_EMU;

/// The point-field bound in twips (issue #503).
const MAX_TWIPS: i32 = point_bounds::MAX_POINT_FIELD_TWIPS;

/// Pull `v` into `lo..=hi`; `1` when it moved.
fn clamp_i32(v: &mut i32, lo: i32, hi: i32) -> u32 {
    let c = (*v).clamp(lo, hi);
    u32::from(std::mem::replace(v, c) != c)
}

/// [`clamp_i32`] for an unsigned measure's upper bound.
fn clamp_max_u32(v: &mut u32, hi: u32) -> u32 {
    let c = (*v).min(hi);
    u32::from(std::mem::replace(v, c) != c)
}

/// [`clamp_i32`] for an EMU measure.
fn clamp_i64(v: &mut i64, lo: i64, hi: i64) -> u32 {
    let c = (*v).clamp(lo, hi);
    u32::from(std::mem::replace(v, c) != c)
}

/// [`clamp_i32`] for an optional measure (`None` stays unset).
fn clamp_opt_i32(v: &mut Option<i32>, lo: i32, hi: i32) -> u32 {
    v.as_mut().map_or(0, |v| clamp_i32(v, lo, hi))
}

/// Pull `v` into `lo..=hi` (a NaN becomes `nan_to`); `1` when it moved.
fn clamp_f32(v: &mut f32, lo: f32, hi: f32, nan_to: f32) -> u32 {
    let c = if v.is_nan() { nan_to } else { v.clamp(lo, hi) };
    /* Bitwise: `-0.0 == 0.0`, and a NaN never equals itself. */
    let moved = c.to_bits() != v.to_bits();
    *v = c;
    u32::from(moved)
}

fn repair_size(size: &mut Option<f32>) -> u32 {
    let Some(pt) = *size else { return 0 };
    if font_size_bounds::stored_size_in_bound(pt) {
        return 0;
    }
    *size = pt
        .is_finite()
        .then(|| font_size_bounds::clamp_font_size_pt(pt));
    1
}

/// A run / mark / style size pair pulled into Word's `0.5..=1638` pt; the
/// number of values moved.
pub fn repair_span_style_sizes(style: &mut SpanStyle) -> u32 {
    /* Issues #852 / #1208 — no repair, so not counted: an older snapshot
    holds the run's direction and what is drawn at its letters in the grab
    bag. */
    style.lift_rtl();
    style.lift_letters();
    /* Issue #679 — exhaustive: a new run property does not compile until
    it is classified here. The two sizes and the spacing / scale /
    position are measures. */
    let SpanStyle {
        font_size,
        font_size_cs,
        color: _,
        bold: _,
        bold_cs: _,
        italic: _,
        italic_cs: _,
        underline: _,
        strike: _,
        bg_color: _,
        bg_pattern: _,
        highlight: _,
        font_family: _,
        font_family_cs: _,
        char_style: _,
        caps: _,
        small_caps: _,
        vert_align: _,
        vanish: _,
        advanced,
        letters,
        typography: _,
        rtl: _,
        raw_font_family: _,
        font_theme: _,
        grab_bag: _,
        font_bindings: _,
        color_theme: _,
        lang: _,
    } = style;
    let bounded = advanced.clamped();
    let moved = u32::from(std::mem::replace(advanced, bounded) != bounded);
    let boxed = letters
        .border
        .as_deref_mut()
        .map_or(0, crate::border_bounds::repair_text_box_line);
    repair_size(font_size) + repair_size(font_size_cs) + moved + boxed
}

fn repair_tab_stops(stops: &mut Vec<TabStop>) -> u32 {
    let max = point_bounds::MAX_POINT_FIELD_PT;
    /* Word's 64-stop list: keep the first 64 (the reader's rule), count
    each stop dropped. */
    let dropped = stops.len().saturating_sub(point_bounds::MAX_TAB_STOPS);
    stops.truncate(point_bounds::MAX_TAB_STOPS);
    let moved: u32 = stops
        .iter_mut()
        .map(
            |TabStop {
                 position_pt,
                 kind: _,
                 leader: _,
             }| { clamp_f32(position_pt, -max, max, 0.0) },
        )
        .sum();
    moved.saturating_add(u32::try_from(dropped).unwrap_or(u32::MAX))
}

/// A list level: the indent and the tab stops its items take from it, the
/// sizes of its numbers.
fn repair_list_level(level: &mut crate::numbering::LvlDef) -> u32 {
    /* Issue #679 — exhaustive (see `repair_span_style_sizes`). The numbers
    themselves are bounded where they are spelled (`list_count`). */
    let crate::numbering::LvlDef {
        ilvl: _,
        start: _,
        num_fmt: _,
        lvl_text: _,
        lvl_restart: _,
        is_legal: _,
        indent,
        marker_font: _,
        suffix: _,
        align: _,
        tab_stops,
        marker_style,
        style: _,
    } = level;
    let style = marker_style.as_deref_mut();
    repair_indent(indent) + repair_tab_stops(tab_stops) + style.map_or(0, repair_span_style_sizes)
}

/// An indent (a paragraph's, a list level's, a stamped list indent):
/// start / end signed, first line / hanging unsigned, all within 22 in.
fn repair_indent(i: &mut Indent) -> u32 {
    let Indent {
        start_twips,
        end_twips,
        first_line_twips,
        hanging_twips,
        /* Issue #819 — flags beside a value; any combination is valid. */
        zero: _,
    } = i;
    clamp_i32(start_twips, -MAX_TWIPS, MAX_TWIPS)
        + clamp_i32(end_twips, -MAX_TWIPS, MAX_TWIPS)
        + clamp_i32(first_line_twips, 0, MAX_TWIPS)
        + clamp_i32(hanging_twips, 0, MAX_TWIPS)
}

pub(crate) fn repair_para_props(p: &mut ParaProperties) -> u32 {
    /* Issue #679 — exhaustive (see `repair_span_style_sizes`). */
    let ParaProperties {
        alignment: _,
        indent,
        spacing: Spacing {
            before_twips,
            after_twips,
        },
        /* Issue #623 — flags beside a value; any combination is valid. */
        spacing_zero: _,
        /* Issue #818 — switches, not measures. */
        auto_spacing: _,
        contextual_spacing: _,
        direction: _,
        line_height,
        keep_next: _,
        keep_lines: _,
        page_break_before: _,
        borders,
        border_spelling: _,
        tab_stops,
        /* Numbering ids, looked up with `get`: a dangling one paints no
        marker. */
        list_item: _,
        shading: _,
        shading_pattern: _,
        grab_bag: _,
        /* 0..=9 by meaning; read only by the TOC collector's comparisons. */
        outline_level: _,
        widow_control: _,
        suppress_auto_hyphens: _,
        suppress_line_numbers: _,
        /* Issue #382 — the `<w:pPrChange>` record, repaired below. */
        change,
    } = p;
    let mut n = repair_indent(indent);
    n += clamp_i32(before_twips, 0, MAX_TWIPS);
    n += clamp_i32(after_twips, 0, MAX_TWIPS);
    if let Some(
        LineHeight::Auto { twips } | LineHeight::Exact { twips } | LineHeight::AtLeast { twips },
    ) = line_height.as_mut()
    {
        n += clamp_i32(twips, -MAX_TWIPS, MAX_TWIPS);
    }
    n += border_bounds::repair_cell_borders(borders);
    n += repair_tab_stops(tab_stops);
    /* Issue #382 — a rejected property change makes its recorded
    properties live (one level: a recorded `<w:pPr>` holds no change). */
    if let Some(c) = change.as_deref_mut() {
        n += repair_props_change(c);
    }
    n
}

/// A `<w:pPrChange>` record (issue #382): only its recorded properties
/// hold measures.
fn repair_props_change(c: &mut crate::ParaPropsChange) -> u32 {
    let crate::ParaPropsChange {
        /* A property change's revision: `start` / `end` unused (it is no
        text range), no recorded run formatting. */
        revision: _,
        style_id: _,
        list_item: _,
        props,
    } = c;
    repair_recorded_props(props)
}

/// [`repair_para_props`] of a [`crate::ParaPropsChange`]'s recorded
/// properties, without descending into their (never read) change.
fn repair_recorded_props(p: &mut ParaProperties) -> u32 {
    let nested = p.change.take();
    let n = repair_para_props(p);
    p.change = nested;
    n
}

fn repair_geometry(g: &mut PageGeometry) -> u32 {
    let max = point_bounds::MAX_POINT_FIELD_PT;
    let a4 = PageGeometry::a4();
    let mut n = 0;
    {
        let PageGeometry {
            width,
            height,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
            header_offset,
            footer_offset,
            gutter,
            /* Issue #610 — the binding side: a flag. */
            rtl_gutter: _,
        } = g;
        n += clamp_f32(width, point_bounds::MIN_PAGE_SIDE_PT, max, a4.width);
        n += clamp_f32(height, point_bounds::MIN_PAGE_SIDE_PT, max, a4.height);
        for (v, default) in [
            (margin_top, a4.margin_top),
            (margin_right, a4.margin_right),
            (margin_bottom, a4.margin_bottom),
            (margin_left, a4.margin_left),
            (header_offset, a4.header_offset),
            (footer_offset, a4.footer_offset),
        ] {
            n += clamp_f32(v, -max, max, default);
        }
        /* Issue #610 — the reader's `w:gutter` is `TWIPS`. What it takes
        of the text area is bounded where it is spent
        (`PageGeometry::with_gutter_on`). */
        n += clamp_f32(gutter, 0.0, max, 0.0);
    }
    /* What no single field shows: margins that together swallow the page
    (the reader's own repair, `DocxWarning::MeasureClamped`). */
    n + u32::from(point_bounds::fit_margins_to_text_area(g))
}

fn repair_section(s: &mut SectionProps) -> u32 {
    /* Issue #679 — exhaustive (see `repair_span_style_sizes`). */
    let SectionProps {
        geometry,
        header_refs: _,
        footer_refs: _,
        title_pg: _,
        columns:
            ColumnSpec {
                count,
                gutter_pt,
                equal_width: _,
                cols,
                separator: _,
            },
        /* Issue #460 — a right-to-left section: a flag. */
        bidi: _,
        /* Issue #1194 — a chapter of no heading has no number. */
        page_num:
            PageNumType {
                start: _,
                format: _,
                chapter: _,
            },
        section_type: _,
        footnote_props: _,
        endnote_props: _,
        page_borders,
        line_numbering,
        /* Issue #1080 — one of four. */
        v_align: _,
        note_columns,
        change,
        source_xml: _,
    } = s;
    /* Issue #967 — a rejected change makes the recorded properties live
    (one level: they hold no change of their own). */
    let recorded = match change.as_deref_mut() {
        Some(change) => {
            change.before.change = None;
            repair_section(&mut change.before)
        }
        None => 0,
    };
    /* `page_num.start` is a counter seed the reader takes as any `u32`:
    `PageNumType::number` saturates and `PageNumFormat::render` caps its
    letters (issue #732). The note properties' `num_start` is seeded through
    `.max(1)` and counted with `saturating_add`. */
    let mut n = recorded
        + border_bounds::repair_page_borders(page_borders)
        + repair_geometry(geometry)
        + clamp_f32(
            gutter_pt,
            0.0,
            point_bounds::MAX_POINT_FIELD_PT,
            crate::DEFAULT_COLUMN_SPACE_PT,
        );
    /* Issue #729 — Word's column limit, for the equal-width count and the
    explicit `<w:col>` list alike (`MAX_COLUMNS`, the bound every other
    door holds). */
    if !crate::column_count_in_bound(usize::from(*count)) {
        *count = crate::clamp_column_count(u64::from(*count));
        n += 1;
    }
    if usize::from(*note_columns) > crate::MAX_COLUMNS {
        *note_columns = crate::MAX_COLUMNS as u8;
        n += 1;
    }
    /* Issue #460 — explicit `<w:col>` widths / spaces: the gutter's
    bound. */
    if cols.len() > crate::MAX_COLUMNS {
        cols.truncate(crate::MAX_COLUMNS);
        n += 1;
    }
    for ColumnDef { width_pt, space_pt } in cols.iter_mut() {
        for v in [width_pt, space_pt] {
            n += clamp_f32(v, 0.0, point_bounds::MAX_POINT_FIELD_PT, 0.0);
        }
    }
    if let Some(LineNumbering {
        count_by: _,
        start: _,
        distance_pt,
        restart: _,
    }) = line_numbering.as_mut()
    {
        /* `count_by` is taken through `.max(1)` before the modulo and
        `start` through `saturating_add`; the distance is a point measure
        (the reader's `w:distance` is `TWIPS`). A NaN is "automatic". */
        n += match distance_pt {
            Some(d) if d.is_nan() => {
                *distance_pt = None;
                1
            }
            Some(d) => clamp_f32(d, 0.0, point_bounds::MAX_POINT_FIELD_PT, 0.0),
            None => 0,
        };
    }
    n
}

/// A fixed placement offset (`<wp:posOffset>`) within +-22 in; an
/// alignment has no measure, and a percentage is a fraction of a bounded
/// frame (finite for any `i32`).
fn repair_offset(o: &mut FloatOffset) -> u32 {
    match o {
        FloatOffset::Emu(v) => clamp_i64(v, -MAX_EMU, MAX_EMU),
        FloatOffset::Align(_) | FloatOffset::PercentMilli(_) => 0,
    }
}

fn repair_anchor(a: &mut FloatAnchor) -> u32 {
    /* Issue #679 — exhaustive (see `repair_span_style_sizes`); the bounds
    are the reader's (`schema::measure::EMU_EXTENT` / `EMU_COORD`). */
    let FloatAnchor {
        position_h:
            HPosition {
                relative_from: _,
                offset: offset_h,
            },
        position_v:
            VPosition {
                relative_from: _,
                offset: offset_v,
            },
        simple_pos: _,
        simple_pos_x_emu,
        simple_pos_y_emu,
        /* z-order key: compared, never measured. */
        relative_height: _,
        behind_doc: _,
        locked: _,
        layout_in_cell: _,
        allow_overlap: _,
        hidden: _,
        dist_top_emu,
        dist_bottom_emu,
        dist_left_emu,
        dist_right_emu,
        wrap: _,
        wrap_text: _,
        wrap_polygon,
        wrap_xml: _,
        doc_pr_xml: _,
    } = a;
    let mut n = repair_offset(offset_h) + repair_offset(offset_v);
    n += clamp_i64(simple_pos_x_emu, -MAX_EMU, MAX_EMU);
    n += clamp_i64(simple_pos_y_emu, -MAX_EMU, MAX_EMU);
    for d in [dist_top_emu, dist_bottom_emu, dist_left_emu, dist_right_emu] {
        n += clamp_i64(d, 0, MAX_EMU);
    }
    for (x, y) in wrap_polygon.iter_mut().flatten() {
        n += clamp_i64(x, -MAX_EMU, MAX_EMU) + clamp_i64(y, -MAX_EMU, MAX_EMU);
    }
    n
}

/// A text box's own measures; its `body` is walked by the caller.
fn repair_text_box_story(story: &mut TextBoxStory) -> u32 {
    let TextBoxStory {
        body: _,
        inset_left_emu,
        inset_top_emu,
        inset_right_emu,
        inset_bottom_emu,
        v_align: _,
        fill: _,
        outline,
        auto_fit: _,
        source_xml: _,
        /* Byte ranges into `source_xml`, re-checked by the writer before
        it splices (`parts::textbox::splice_story`, the host-range
        check): a stale one regenerates, it never slices out of bounds. */
        story_ranges: _,
        host_range: _,
        dirty: _,
        unstyled: _,
    } = story;
    let mut n = 0;
    /* `ST_Coordinate32` insets: a VML `inset` may be negative. */
    for i in [
        inset_left_emu,
        inset_top_emu,
        inset_right_emu,
        inset_bottom_emu,
    ] {
        n += clamp_i64(i, -MAX_EMU, MAX_EMU);
    }
    if let Some(ShapeOutline {
        color: _,
        width_emu,
    }) = outline.as_mut()
    {
        n += clamp_i64(width_emu, 0, MAX_EMU);
    }
    n
}

/// One inline object's measures; a text box's story blocks are queued on
/// `children`.
fn repair_object<'a>(io: &'a mut InlineObject, children: &mut Vec<&'a mut Block>) -> u32 {
    let InlineObject {
        /* A byte offset: `offset_repair`. */
        at: _,
        kind,
        anchor,
        source_xml: _,
        drawing,
        look,
    } = io;
    let mut n = anchor.as_deref_mut().map_or(0, repair_anchor);
    /* Issue #856 — its shapes, and the text they carry. */
    if let Some(d) = drawing {
        let d = std::sync::Arc::make_mut(d);
        n += d.repair_bounds();
        for story in d.stories_mut() {
            n += repair_text_box_story(story);
            children.extend(story.body.iter_mut());
        }
    }
    /* Issue #1338 — a picture's border and outline; it holds no text. */
    if let Some(look) = look {
        let look = std::sync::Arc::make_mut(look);
        n += look.repair_bounds() + u32::from(look.text.take().is_some());
    }
    match kind {
        InlineKind::Image {
            rel_id: _,
            width_emu,
            height_emu,
            media_key: _,
            framing,
        } => {
            n += clamp_i64(width_emu, 0, MAX_EMU) + clamp_i64(height_emu, 0, MAX_EMU);
            /* Issue #191 — crop edges and rotation. */
            n += framing.repair();
        }
        InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => {
            n += clamp_i64(width_emu, 0, MAX_EMU) + clamp_i64(height_emu, 0, MAX_EMU);
            n += repair_text_box_story(story);
            children.extend(story.body.iter_mut());
        }
        /* Issue #860. */
        InlineKind::Watermark(w) => {
            let crate::watermark::Watermark {
                text: _,
                font: _,
                bold: _,
                italic: _,
                color: _,
                width_emu,
                height_emu,
                /* An angle in 60 000ths of a degree: every value is one. */
                rotation: _,
                word_art: _,
            } = w.as_mut();
            n += clamp_i64(width_emu, 0, MAX_EMU) + clamp_i64(height_emu, 0, MAX_EMU);
        }
        InlineKind::HorizontalLine(l) => {
            let crate::horizontal_line::HorizontalLine {
                width,
                height_emu,
                align: _,
                color: _,
            } = l;
            n += clamp_i64(height_emu, 0, MAX_EMU);
            /* A part of the text line is clamped where it is drawn. */
            if let crate::horizontal_line::HorizontalLineWidth::Emu(w) = width {
                n += clamp_i64(w, 0, MAX_EMU);
            }
        }
        /* Note ids key the note stories (a dangling one paints no
        number); a symbol / positional tab carries no measure. A formula
        checks itself as it is read (issue #858, `math::MathFormula`). */
        InlineKind::FootnoteRef {
            id: _,
            custom_mark_follows: _,
        }
        | InlineKind::EndnoteRef {
            id: _,
            custom_mark_follows: _,
        }
        | InlineKind::NoteSelfRef { kind: _ }
        | InlineKind::Symbol { font: _, char: _ }
        /* Read from its bytes, the size already held to Word's range. */
        | InlineKind::FormField { field: _ }
        | InlineKind::PositionalTab {
            alignment: _,
            relative_to: _,
            leader: _,
        }
        | InlineKind::Math { formula: _ } => {}
    }
    n
}

fn repair_paragraph<'a>(para: &'a mut Paragraph, children: &mut Vec<&'a mut Block>) -> u32 {
    /* Issue #679 — exhaustive: a new paragraph field does not compile
    until it is classified here (repaired, or why it needs no bound). The
    byte offsets (spans' ranges, objects' `at`, revisions, hyperlinks,
    fields) are `offset_repair`'s. A drop cap is not stored: it is derived
    from the pPr grab bag by `page_decor::drop_cap_from_bag`, which clamps
    `w:lines` to 1..=10 and `w:hSpace` to a finite 0..=1584 pt itself. */
    let Paragraph {
        text: _,
        spans,
        props,
        list_item: _,
        resolved_marker: _,
        resolved_list_indent,
        dirty: _,
        source_xml: _,
        inline_objects,
        hyperlinks: _,
        revisions,
        fields: _,
        style_id: _,
        direct_overrides,
        section_end,
        bookmarks: _,
        body_xml: _,
        /* Run / marker offsets the writer re-checks (char boundaries,
        `offsets_valid`) before it cuts at them. */
        source_markup: _,
        /* Its `start` / `end` are unused on a mark (issue #262); a mark
        formatting change's recorded `prev_attrs` (#372) is repaired below. */
        mark_revisions,
        mark_style,
        /* Derived, never in a snapshot (issue #47). */
        changed: _,
    } = para;
    let mut n = repair_para_props(props) + repair_para_props(direct_overrides);
    for run in spans.iter_mut() {
        n += repair_span_style_sizes(&mut run.style);
    }
    if let Some(mark) = mark_style.as_deref_mut() {
        n += repair_span_style_sizes(mark);
    }
    /* Issue #372 — a mark formatting change's record too. */
    for rev in revisions.iter_mut().chain(mark_revisions.iter_mut()) {
        if let Some(prev) = rev.prev_attrs.as_mut() {
            n += repair_span_style_sizes(prev);
        }
    }
    /* Issue #679 — the list indent the marker resolver stamps is laid out
    when the paragraph has none of its own; a restored one is not
    re-stamped before the first paint. */
    if let Some(indent) = resolved_list_indent.as_mut() {
        n += repair_indent(indent);
    }
    if let Some(section) = section_end.as_deref_mut() {
        n += repair_section(section);
    }
    for io in inline_objects.iter_mut() {
        n += repair_object(io, children);
    }
    n
}

fn repair_cell_margins(m: &mut CellMargins) -> u32 {
    let CellMargins {
        top_twips,
        left_twips,
        bottom_twips,
        right_twips,
    } = m;
    /* `ST_TwipsMeasure` (the reader's `cell_margin_twips`): unsigned. */
    [top_twips, left_twips, bottom_twips, right_twips]
        .into_iter()
        .map(|v| clamp_opt_i32(v, 0, MAX_TWIPS))
        .sum()
}

/// A preferred width: a `dxa` one is a twips measure (unsigned, like the
/// reader's); a `pct` one a fraction of the available width, finite for
/// any `u16`.
fn repair_width(w: &mut Option<CellWidth>) -> u32 {
    match w {
        Some(CellWidth::Dxa(t)) => clamp_i32(t, 0, MAX_TWIPS),
        Some(CellWidth::Pct(_) | CellWidth::Auto | CellWidth::Nil) | None => 0,
    }
}

fn repair_row_height(height: &mut Option<RowHeight>) -> u32 {
    match height {
        Some(RowHeight::AtLeast { twips } | RowHeight::Exact { twips }) => {
            clamp_i32(twips, 0, MAX_TWIPS)
        }
        Some(RowHeight::Auto) | None => 0,
    }
}

/// One table's own measures (borders, grid, indent, margins, widths,
/// row heights); its cell blocks are queued on `children`.
fn repair_table<'a>(t: &'a mut Table, children: &mut Vec<&'a mut Block>) -> u32 {
    /* Issue #679 — exhaustive (see `repair_paragraph`); the bounds are the
    `.docx` reader's (`parts::table`: `TWIPS` widths / margins / heights,
    a `SIGNED_TWIPS` indent). */
    let Table {
        grid,
        props,
        rows,
        dirty: _,
        source_xml: _,
        body_xml: _,
        source_markup: _,
    } = t;
    let mut n = repair_grid(grid) + repair_table_props(props);
    for TableRow {
        props,
        cells,
        source_markup: _,
    } in rows.iter_mut()
    {
        n += repair_row_props(props);
        for TableCell {
            props,
            blocks,
            source_markup: _,
        } in cells.iter_mut()
        {
            n += repair_cell_props(props);
            children.extend(blocks.iter_mut());
        }
    }
    n
}

fn repair_grid(grid: &mut [i32]) -> u32 {
    let columns = grid.iter_mut();
    columns.map(|w| clamp_i32(w, 0, MAX_TWIPS)).sum()
}

/// Issue #660 — rejecting a change makes what it recorded live (one level: it
/// holds no change of its own).
fn repair_change<T: TrackedProps>(
    change: &mut Option<Box<PropsChange<T>>>,
    repair: fn(&mut T) -> u32,
) -> u32 {
    let Some(change) = change.as_deref_mut() else {
        return 0;
    };
    *change.before.change_mut() = None;
    repair_grid(&mut change.grid) + repair(&mut change.before)
}

/// Issue #185 — the place of a table beside the text.
fn repair_position(position: &mut TablePosition) -> u32 {
    let TablePosition {
        h_anchor: _,
        h,
        v_anchor: _,
        v,
        from_text:
            TextDistance {
                left,
                right,
                top,
                bottom,
            },
        apart: _,
    } = position;
    let offset = |at: &mut TableOffset| match at {
        TableOffset::Twips(t) => clamp_i32(t, -MAX_TWIPS, MAX_TWIPS),
        TableOffset::Align(_) => 0,
    };
    let distance = |t: &mut u32| {
        let most = MAX_TWIPS as u32;
        let over = *t > most;
        *t = (*t).min(most);
        u32::from(over)
    };
    offset(h) + offset(v) + [left, right, top, bottom].map(distance).iter().sum::<u32>()
}

fn repair_table_props(props: &mut TableProperties) -> u32 {
    let TableProperties {
        width,
        alignment: _,
        indent_twips,
        indent_stated: _,
        autofit_stated: _,
        borders,
        cell_margins,
        table_style_id: _,
        layout: _,
        bidi_visual: _,
        bidi_visual_off: _,
        grab_bag: _,
        /* Issue #356 — `<w:tblLook>` is six flags. A band size
        is a row / column COUNT, not a measure: the table-style
        resolver caps it where it reads it (1000,
        `table_style::TableStyleScope::new`). */
        look: _,
        row_band_size: _,
        col_band_size: _,
        position,
        cell_spacing,
        change,
    } = props;
    border_bounds::repair_cell_borders(borders)
        + repair_width(width)
        + position.as_mut().map_or(0, repair_position)
        + clamp_i32(indent_twips, -MAX_TWIPS, MAX_TWIPS)
        + repair_cell_margins(cell_margins)
        + repair_width(cell_spacing)
        + repair_change(change, repair_table_props)
}

fn repair_row_props(props: &mut RowProperties) -> u32 {
    let RowProperties {
        height,
        cant_split: _,
        header: _,
        grab_bag: _,
        /* `start` / `end` unused on a row (issue #365). */
        revisions: _,
        grid_before,
        grid_after,
        width_before,
        width_after,
        cell_spacing,
        cant_split_off: _,
        header_off: _,
        exceptions,
        alignment: _,
        change,
    } = props;
    let mut n = 0;
    if let Some(own) = exceptions {
        let props = &mut own.props;
        if let Some(indent) = &mut props.indent_twips {
            n += clamp_i32(indent, -MAX_TWIPS, MAX_TWIPS);
        }
        n += repair_cell_margins(&mut props.cell_margins);
        n += repair_width(&mut props.cell_spacing);
    }
    for skipped in [grid_before, grid_after] {
        /* Issue #986 — no table has more columns to skip. */
        if u32::from(*skipped) > crate::MAX_TABLE_COLS {
            *skipped = crate::MAX_TABLE_COLS as u8;
            n += 1;
        }
    }
    n + repair_width(width_before)
        + repair_width(width_after)
        + repair_width(cell_spacing)
        + repair_row_height(height)
        + repair_change(change, repair_row_props)
}

fn repair_cell_props(props: &mut CellProperties) -> u32 {
    let CellProperties {
        /* A `u8` every consumer reads through `.max(1)` (0 is
        the model's default and means 1); a span past the grid
        is a ragged row, which layout tolerates (#471). */
        grid_span: _,
        v_merge: _,
        width,
        borders,
        shading: _,
        shading_pattern: _,
        v_align: _,
        v_align_top: _,
        text: _,
        cell_margins,
        grab_bag: _,
        change,
    } = props;
    repair_width(width)
        + border_bounds::repair_cell_borders(borders)
        + cell_margins.as_mut().map_or(0, repair_cell_margins)
        + repair_change(change, repair_cell_props)
}

/// Issue #356 — one table style's measures: every part's paragraph
/// properties (indents, spacing, tabs, borders) and run sizes, the
/// style's `<w:tblBorders>` and every part's `<w:tcBorders>` — the same
/// bounds as a paragraph style's and a cell's. Exhaustive (see
/// `repair_paragraph`).
fn repair_table_style(style: &mut TableStyle) -> u32 {
    let TableStyle {
        id: _,
        name: _,
        based_on: _,
        is_default: _,
        table_borders,
        /* Row / column COUNTS, capped by the resolver where it reads them
        (see `repair_table`). */
        row_band_size: _,
        col_band_size: _,
        bidi_visual: _,
        /* Issue #726 — bounded like a table's own. */
        props:
            StyledTableProps {
                alignment: _,
                indent_twips,
                cell_margins,
                cell_spacing,
                layout: _,
            },
        parts,
        /* Bytes, read again when the file they are saved in is. */
        source_xml: _,
    } = style;
    let mut n = border_bounds::repair_cell_borders(table_borders);
    if let Some(indent) = indent_twips {
        n += clamp_i32(indent, -MAX_TWIPS, MAX_TWIPS);
    }
    n += repair_cell_margins(cell_margins);
    n += repair_width(cell_spacing);
    for TableStylePart {
        para,
        run,
        /* Colours. */
        shading: _,
        shading_pattern: _,
        borders,
        cell_margins,
        v_align: _,
        text: _,
        row:
            StyledRowProps {
                header: _,
                cant_split: _,
                height,
            },
    } in parts.values_mut()
    {
        n += cell_margins.as_mut().map_or(0, repair_cell_margins);
        n += repair_row_height(height);
        n += repair_para_props(para);
        n += repair_span_style_sizes(run);
        n += border_bounds::repair_cell_borders(borders);
    }
    n
}

/// Every paragraph reachable from `roots` - through table cells and
/// text-box stories at any depth. An explicit worklist, not recursion: a
/// hostile tree's depth cannot run the walker off the stack.
fn repair_blocks<'a>(roots: impl Iterator<Item = &'a mut Block>) -> u32 {
    let mut n = 0;
    let mut stack: Vec<&'a mut Block> = roots.collect();
    while let Some(block) = stack.pop() {
        match block {
            Block::Paragraph(p) => n += repair_paragraph(p, &mut stack),
            Block::Table(t) => n += repair_table(t, &mut stack),
        }
    }
    n
}

impl DocumentTree {
    /// Issue #503 - hold every font size and every page / paragraph point
    /// field of this tree to Word's bounds, in place; the number of values
    /// moved (`0` for any tree the engine, the reader or a command built).
    /// Issue #679 - and every drawing extent / offset / inset / wrap
    /// distance (22 in, `MAX_DRAWING_EMU`), every table measure (grid,
    /// indent, cell margins, widths, row heights) and the list indents
    /// (the numbering levels' and the ones stamped on paragraphs).
    /// Run on a restored snapshot, whose bytes may come from anywhere (see
    /// the module doc). Idempotent: a repaired tree repairs to `0`.
    pub fn repair_bounds(&mut self) -> u32 {
        let mut n = repair_blocks(self.blocks.iter_mut());
        for part in self.headers.values_mut().chain(self.footers.values_mut()) {
            n += repair_blocks(part.iter_mut());
        }
        for note in self
            .footnote_stories
            .values_mut()
            .chain(self.endnote_stories.values_mut())
        {
            n += repair_blocks(note.body.iter_mut());
        }
        n += repair_section(&mut self.body_section);
        n += repair_para_props(&mut self.style_defaults);
        n += repair_span_style_sizes(&mut self.style_run_defaults);
        if let Some(style) = self.line_number_style.as_mut() {
            n += repair_span_style_sizes(style);
        }
        /* Issue #558 — the default character style's sizes too. */
        if let Some(style) = self.default_char_style.as_mut() {
            n += repair_span_style_sizes(style);
        }
        for style in self.styles.values_mut() {
            n += repair_para_props(&mut style.para);
            n += repair_span_style_sizes(&mut style.run);
        }
        /* Issue #801 — the character styles' sizes. */
        for style in self.char_styles.values_mut() {
            n += repair_span_style_sizes(&mut style.run);
        }
        /* Issue #679 — a list level's `<w:ind>` is what the marker
        resolver stamps on its paragraphs (`resolved_list_indent`). */
        for level in self.numbering_mut().levels_mut() {
            n += repair_list_level(level);
        }
        /* Issue #356 — table styles: every part's paragraph / run
        properties and every border set (`repair_table_style`; the
        `first_*_beyond_bound` scans read the same). */
        for style in self.table_styles.values_mut() {
            n += repair_table_style(style);
        }
        /* Issue #639 — the distance between automatic tab stops (the
        reader's `TWIPS`). `0` stays: it reads as Word's default
        (`DocumentSettings::default_tab_stop_twips`). */
        if let Some(grid) = self.settings.default_tab_stop.as_mut() {
            n += clamp_max_u32(grid, MAX_TWIPS as u32);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{StyleRun, TabKind, TabLeader};

    fn sized(pt: f32) -> SpanStyle {
        SpanStyle {
            font_size: Some(pt),
            ..Default::default()
        }
    }

    fn hostile() -> DocumentTree {
        let mut doc = DocumentTree::from_text("hello");
        {
            let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
            p.spans.push(StyleRun {
                start: 0,
                end: 5,
                style: sized(1.0e33),
            });
            p.mark_style = Some(Box::new(sized(0.0)));
            p.props.indent.start_twips = i32::MAX;
            p.props.spacing.after_twips = -5;
            p.props.tab_stops.push(TabStop {
                position_pt: -1e30,
                kind: TabKind::Left,
                leader: TabLeader::None,
            });
            p.props.tab_stops.push(TabStop {
                position_pt: f32::NAN,
                kind: TabKind::Left,
                leader: TabLeader::None,
            });
        }
        doc.body_section.geometry.margin_left = 1e9;
        doc.body_section.geometry.margin_right = 1e9;
        doc.body_section.columns.gutter_pt = f32::MAX;
        doc.style_run_defaults = sized(5000.0);
        doc
    }

    #[test]
    fn a_clean_tree_repairs_to_zero() {
        let mut doc = DocumentTree::from_text("hello");
        assert_eq!(doc.repair_bounds(), 0);
        let mut a4 = DocumentTree::new();
        assert_eq!(a4.repair_bounds(), 0);
    }

    #[test]
    fn a_hostile_tree_is_clamped_counted_and_then_holds_the_rules() {
        let mut doc = hostile();
        assert!(first_font_size_beyond_bound_or_point(&doc));
        let n = doc.repair_bounds();
        /* run size, mark size, indent, spacing, two tab stops, the two
        margins (clamped to 1584 then fitted - the fit counts once), the
        gutter, the run default. */
        assert!(n >= 9, "{n}");
        assert_eq!(crate::first_font_size_beyond_bound(&doc), None);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        let p = doc.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.spans[0].style.font_size, Some(1638.0));
        assert_eq!(p.mark_style.as_ref().and_then(|m| m.font_size), Some(0.5));
        assert_eq!(p.props.tab_stops[1].position_pt, 0.0, "NaN resets to 0");
        assert_eq!(doc.repair_bounds(), 0, "idempotent");
    }

    /// Issue #729 — a restored section holds a column count Word can hold,
    /// on the body section and on a section break's; issue #610 — and a
    /// page gutter inside 0 ..= 22 in.
    #[test]
    fn a_column_count_and_a_page_gutter_are_held_to_words_limits() {
        for (count, want) in [(0u8, 1u8), (1, 1), (45, 45), (46, 45), (255, 45)] {
            let mut doc = DocumentTree::from_text("hello");
            doc.body_section.columns.count = count;
            let mut inner = SectionProps::default();
            inner.columns.count = count;
            doc.blocks[0]
                .as_paragraph_mut()
                .expect("paragraph")
                .section_end = Some(Box::new(inner));
            let repaired = doc.repair_bounds();
            assert_eq!(repaired, if count == want { 0 } else { 2 }, "{count}");
            assert_eq!(doc.body_section.columns.count, want);
            let p = doc.blocks[0].as_paragraph().expect("paragraph");
            assert_eq!(p.section_end.as_ref().expect("section").columns.count, want);
            assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
            assert_eq!(doc.repair_bounds(), 0, "idempotent");
        }
        for (gutter, want) in [(f32::NAN, 0.0), (-5.0, 0.0), (1e30, 1584.0), (36.0, 36.0)] {
            let mut doc = DocumentTree::from_text("hello");
            doc.body_section.geometry.gutter = gutter;
            doc.repair_bounds();
            assert_eq!(doc.body_section.geometry.gutter, want, "{gutter}");
            assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        }
    }

    /// Word keeps 64 tab stops per paragraph: a restored list longer than
    /// that keeps its first 64 (the reader's rule) and counts each stop it
    /// dropped.
    #[test]
    fn a_tab_stop_list_is_cut_to_64() {
        let mut doc = DocumentTree::from_text("hello");
        {
            let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
            for i in 0..70 {
                p.props.tab_stops.push(TabStop {
                    position_pt: i as f32,
                    kind: TabKind::Left,
                    leader: TabLeader::None,
                });
            }
        }
        assert!(crate::first_point_field_beyond_bound(&doc).is_some());
        assert_eq!(doc.repair_bounds(), 6);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        let p = doc.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.props.tab_stops.len(), 64);
        assert_eq!(p.props.tab_stops[63].position_pt, 63.0, "the first 64");
        assert_eq!(doc.repair_bounds(), 0, "idempotent");
    }

    /// Issue #639 - the automatic tab grid is held to 22 in; a zero is no
    /// measure to repair (it lays out as Word's 720 twips).
    #[test]
    fn the_automatic_tab_grid_is_repaired_and_never_zero_wide() {
        let mut doc = DocumentTree::from_text("hello");
        assert_eq!(doc.settings.default_tab_stop_twips(), 720, "absent");
        for (stored, kept, effective, moved) in [
            (0, 0, 720, 0),
            (1, 1, 1, 0),
            (360, 360, 360, 0),
            (31_680, 31_680, 31_680, 0),
            (31_681, 31_680, 31_680, 1),
            (u32::MAX, 31_680, 31_680, 1),
        ] {
            doc.settings.default_tab_stop = Some(stored);
            assert_eq!(doc.settings.default_tab_stop_twips(), effective, "{stored}");
            assert_eq!(
                crate::first_point_field_beyond_bound(&doc).is_some(),
                moved == 1,
                "{stored}"
            );
            assert_eq!(doc.repair_bounds(), moved, "{stored}");
            assert_eq!(doc.settings.default_tab_stop, Some(kept), "{stored}");
            assert_eq!(doc.settings.default_tab_stop_twips(), effective, "{stored}");
            assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        }
    }

    /// Issue #679 - the drawing, table, line-numbering and list-indent
    /// measures no restore used to touch.
    #[test]
    fn drawing_table_and_list_measures_are_repaired() {
        use crate::{
            CellMargins, CellProperties, CellWidth, FloatAnchor, FloatOffset, HPosition,
            InlineObject, RowHeight, RowProperties, ShapeOutline, Table, TableCell,
            TableProperties, TableRow, TextBoxStory,
        };
        let big = i64::MAX;
        let anchor = FloatAnchor {
            position_h: HPosition {
                relative_from: Default::default(),
                offset: FloatOffset::Emu(big),
            },
            simple_pos_x_emu: i64::MIN,
            dist_top_emu: -1,
            dist_right_emu: big,
            wrap_polygon: Some(vec![(big, i64::MIN), (0, 0)]),
            ..Default::default()
        };
        let mut host = Paragraph {
            text: "\u{FFFC}\u{FFFC}".into(),
            resolved_list_indent: Some(Indent {
                start_twips: i32::MIN,
                hanging_twips: -1,
                ..Default::default()
            }),
            ..Default::default()
        };
        host.inline_objects.push(InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: "r".into(),
                width_emu: big,
                height_emu: -7,
                media_key: None,
                /* Issue #191 - crop edges and rotation are bounded too. */
                framing: crate::ImageFraming {
                    crop: crate::ImageCrop {
                        left: i32::MAX,
                        bottom: i32::MIN,
                        ..Default::default()
                    },
                    rotation: -5_400_000,
                    flip_h: true,
                    flip_v: false,
                    washout: false,
                },
            },
            anchor: Some(Box::new(anchor)),
            source_xml: None,
            drawing: None,
            look: None,
        });
        host.inline_objects.push(InlineObject {
            at: 3,
            kind: InlineKind::TextBox {
                width_emu: big,
                height_emu: 10,
                story: Box::new(TextBoxStory {
                    inset_left_emu: i64::MIN,
                    outline: Some(ShapeOutline {
                        color: [0; 4],
                        width_emu: -3,
                    }),
                    ..Default::default()
                }),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        let cell = TableCell {
            props: CellProperties {
                width: Some(CellWidth::Dxa(-5)),
                cell_margins: Some(CellMargins {
                    left_twips: Some(i32::MAX),
                    ..Default::default()
                }),
                ..Default::default()
            },
            blocks: vec![Block::Paragraph(Paragraph::default())],
            ..Default::default()
        };
        let table = Table {
            grid: vec![i32::MAX, -1],
            props: TableProperties {
                width: Some(CellWidth::Dxa(i32::MAX)),
                indent_twips: i32::MIN,
                cell_margins: CellMargins {
                    top_twips: Some(-9),
                    ..Default::default()
                },
                ..Default::default()
            },
            rows: vec![TableRow {
                props: RowProperties {
                    height: Some(RowHeight::Exact { twips: i32::MAX }),
                    ..Default::default()
                },
                cells: vec![cell],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        };
        let mut doc = DocumentTree::from_blocks([Block::Paragraph(host), Block::Table(table)]);
        doc.body_section.line_numbering = Some(crate::page_decor::LineNumbering {
            count_by: 1,
            distance_pt: Some(f32::INFINITY),
            ..Default::default()
        });
        let mut level = crate::numbering::LvlDef::default();
        level.indent.end_twips = i32::MAX;
        level.tab_stops = vec![TabStop {
            position_pt: f32::NAN,
            ..Default::default()
        }];
        level.marker_style = Some(Box::new(sized(0.0)));
        doc.numbering_mut()
            .abstract_nums
            .insert(1, crate::numbering::AbstractNum::new(1, vec![level]));
        assert!(crate::first_image_beyond_bound(&doc).is_some());
        assert!(crate::first_point_field_beyond_bound(&doc).is_some());
        assert!(crate::first_font_size_beyond_bound(&doc).is_some());
        let n = doc.repair_bounds();
        /* Picture: width, height, offset, simplePos x, two distances, two
        polygon coordinates (8), two crop edges and the rotation (3); text
        box: width, inset, outline (3); list
        indent: start, hanging (2); table: two grid columns, width, indent,
        table margin, row height, cell width, cell margin (8); line-number
        distance (1); list level: indent, tab stop, the numbers' size (3). */
        assert_eq!(n, 28);
        assert_eq!(crate::first_font_size_beyond_bound(&doc), None);
        assert_eq!(crate::first_image_beyond_bound(&doc), None);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        assert_eq!(doc.repair_bounds(), 0, "idempotent");
        let p = doc.blocks[0].as_paragraph().expect("paragraph");
        let InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = p.inline_objects[0].kind
        else {
            panic!("image");
        };
        assert_eq!((width_emu, height_emu), (crate::MAX_DRAWING_EMU, 0));
        assert_eq!(
            (framing.crop.left, framing.crop.bottom, framing.rotation),
            (crate::MAX_CROP, crate::MIN_CROP, 16_200_000),
            "-90 degrees is the same turn as 270"
        );
        assert!(framing.flip_h);
        let Block::Table(t) = &doc.blocks[1] else {
            panic!("table");
        };
        assert_eq!(t.grid, vec![MAX_TWIPS, 0]);
        assert_eq!(t.props.indent_twips, -MAX_TWIPS);
    }

    /// Issue #679 - a table nested in a cell that spans wide columns gets
    /// grid columns of at most 22 in (the command path holds the same
    /// table-measure bound the reader and the restore do).
    #[test]
    fn a_table_nested_in_a_wide_cell_keeps_its_grid_within_22_inches() {
        use crate::{BlockPath, CellProperties, PathStep, Table, TableCell, TableRow};
        let wide = TableCell {
            props: CellProperties {
                grid_span: 3,
                ..Default::default()
            },
            blocks: vec![Block::Paragraph(Paragraph::default())],
            ..Default::default()
        };
        let table = Table {
            grid: vec![30_000, 30_000, 30_000],
            rows: vec![TableRow {
                cells: vec![wide],
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        };
        let doc = DocumentTree::from_blocks([Block::Table(table)]);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
        let at = BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 0, col: 0 },
                PathStep::Block(0),
            ],
        };
        let doc = doc.insert_table(at, 1, 1);
        let Block::Table(outer) = &doc.blocks[0] else {
            panic!("table");
        };
        let Some(Block::Table(inner)) = outer.rows[0].cells[0].blocks.first() else {
            panic!("a nested table");
        };
        assert_eq!(inner.grid, vec![MAX_TWIPS]);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
    }

    /// Issue #679 - a drop cap is derived from the pPr grab bag, never
    /// stored, and the derivation clamps it: nothing for the restore to
    /// repair, whatever bytes a hostile bag holds.
    #[test]
    fn a_hostile_drop_cap_derives_inside_its_bounds() {
        let mut bag = None;
        crate::GrabBag::push_into(
            &mut bag,
            br#"<w:framePr w:dropCap="drop" w:lines="99999" w:hSpace="NaN"/>"#.to_vec(),
        );
        let dc = crate::page_decor::drop_cap_from_bag(&bag).expect("drop cap");
        assert_eq!((dc.lines, dc.h_space_pt), (10, 0.0));
        let mut bag = None;
        crate::GrabBag::push_into(
            &mut bag,
            br#"<w:framePr w:dropCap="margin" w:lines="0" w:hSpace="1e30"/>"#.to_vec(),
        );
        let dc = crate::page_decor::drop_cap_from_bag(&bag).expect("drop cap");
        assert_eq!((dc.lines, dc.h_space_pt), (1, 1584.0));
    }

    #[test]
    fn a_nan_size_is_dropped_not_clamped() {
        let mut style = sized(f32::NAN);
        assert_eq!(repair_span_style_sizes(&mut style), 1);
        assert_eq!(style.font_size, None);
        let mut inf = sized(f32::INFINITY);
        assert_eq!(repair_span_style_sizes(&mut inf), 1);
        assert_eq!(inf.font_size, None);
    }

    fn first_font_size_beyond_bound_or_point(doc: &DocumentTree) -> bool {
        crate::first_font_size_beyond_bound(doc).is_some()
            && crate::first_point_field_beyond_bound(doc).is_some()
    }

    #[test]
    fn it_reaches_cells_headers_notes_styles_and_text_boxes() {
        use crate::{ParagraphStyle, Table, TableCell, TableRow};
        let mut doc = DocumentTree::from_text("body");
        let mut cell_para = Paragraph::default();
        cell_para.props.indent.end_twips = -99_999;
        let cell = TableCell {
            blocks: vec![Block::Paragraph(cell_para)],
            ..Default::default()
        };
        let row = TableRow {
            cells: vec![cell],
            ..Default::default()
        };
        let table = Table {
            rows: vec![row].into(),
            ..Default::default()
        };
        doc.blocks.push_back(Block::Table(table));
        let mut head = Paragraph::default();
        head.spans.push(StyleRun {
            start: 0,
            end: 0,
            style: sized(9999.0),
        });
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(head)]);
        doc.styles.insert(
            "Big".into(),
            ParagraphStyle {
                id: "Big".into(),
                run: sized(1e30),
                para: ParaProperties {
                    line_height: Some(LineHeight::Exact { twips: i32::MIN }),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        assert!(crate::first_font_size_beyond_bound(&doc).is_some());
        assert!(crate::first_point_field_beyond_bound(&doc).is_some());
        assert_eq!(doc.repair_bounds(), 4);
        assert_eq!(crate::first_font_size_beyond_bound(&doc), None);
        assert_eq!(crate::first_point_field_beyond_bound(&doc), None);
    }
}
