//! `read_docx` output → a laid-out `Vec<PageBox>`, native (no wasm, no
//! browser). This is a deliberately smaller pipeline than
//! `crates/engine-wasm`'s interactive one: it re-derives page geometry,
//! resolved paragraph properties, style spans and list markers from the
//! `engine::DocumentTree` and drives `layout::layout_paragraph` +
//! `layout::Paginator` directly, the same building blocks engine-wasm uses.
//!
//! Deliberately out of scope (documented in `tools/differential/README.md`
//! rather than silently approximated away):
//!
//! - headers / footers, PAGE / NUMPAGES / DATE field evaluation, footnotes,
//!   inline images, hyperlinks, tracked-change overlays, multi-column
//!   sections, and custom `<w:tabs>` stops.
//! - table cell vertical alignment (always top) and vertical-merge height
//!   synchronization across rows (a `Restart` cell's height comes only from
//!   its own row; `Continue` cells render no content), and the room a
//!   table's borders take (issue #875).
//!
//! None of this is copied from or informed by `/data/code/reference/` — it
//! re-derives the same public `layout` / `text-pipeline` APIs `engine-wasm`
//! (this repo's own code) already calls.

use engine::{
    Alignment as EngineAlignment, Block, DocumentTree, Indent, ParaProperties, Paragraph,
    SpanStyle, Table, TextDirection,
};
use layout::{
    FontLinePitch, LayoutBlock, Margins, PageBox, PaginatePageGeometry as LayoutPageGeometry,
    Paginator, ParagraphBox, ParagraphConfig, Point, Size, StyleSpan, TableBox, TableCellBox,
    TableRowBox, layout_paragraph,
};
use text_pipeline::{Alignment as TpAlignment, FontStack, Script, ShapingDirection};

/// Fallback body font size (pt) when no style / span sets one. Matches the
/// `<w:docDefaults>` value most `.docx` templates ship (10-12pt); 12pt is
/// also the seed size `format-pdf`'s own `export_profiles` example uses.
pub const DEFAULT_FONT_SIZE_PT: f32 = 12.0;

/// Approximate "single spacing" line height at the default font size —
/// mirrors engine-wasm's `RenderConfig.line_height` default (a document-wide
/// constant derived from the seed font size at ~1.15x).
const DEFAULT_LINE_HEIGHT_PT: f32 = DEFAULT_FONT_SIZE_PT * 1.15;

const TWIPS_PER_PT: f32 = 20.0;

fn twips_to_pt(t: i32) -> f32 {
    t as f32 / TWIPS_PER_PT
}

/// Output of [`build_pages`]: the laid-out page tree plus the flat
/// per-paragraph source-text table `format_pdf::export_pdf` needs (indexed
/// by `ParagraphBox::source_paragraph_id`).
pub struct BuiltDoc {
    pub pages: Vec<PageBox>,
    pub para_texts: Vec<String>,
}

/// Lay out every section of `doc` onto pages. Takes `doc` by `&mut` only to
/// resolve list markers in place (`engine::numbering::resolve_markers_in_place`
/// — the reader does not do this; engine-wasm calls it once after load).
pub fn build_pages(doc: &mut DocumentTree, fonts: &FontStack) -> BuiltDoc {
    resolve_list_markers(doc);

    let mut para_texts: Vec<String> = Vec::new();
    let mut next_id: u32 = 0;
    let mut pages: Vec<PageBox> = Vec::new();

    for section in doc.effective_sections() {
        let geometry = to_layout_geometry(&section.page_geometry());
        let mut pag = Paginator::with_default_bands(geometry, None, None);
        let content_width = pag.content_width();
        for idx in section.start_block..section.end_block {
            let Some(block) = doc.blocks.get(idx as usize) else {
                continue;
            };
            let mut lb = build_layout_block(
                block,
                doc,
                fonts,
                content_width,
                &mut para_texts,
                &mut next_id,
            );
            /* Issue #75 mirror — `<w:pageBreakBefore/>` on a BODY
            paragraph (cell paragraphs ignore it, as in engine-wasm). */
            if let (Block::Paragraph(p), LayoutBlock::Paragraph(pb)) = (block, &mut lb) {
                pb.flow.page_break_before = resolved_props(doc, p).page_break_before_on();
            }
            let (before, after) = block_spacing(block, doc);
            pag.push_block(lb, before, after);
        }
        pages.extend(pag.finish());
    }

    if pages.is_empty() {
        let geometry = to_layout_geometry(&engine::PageGeometry::default());
        let pag = Paginator::with_default_bands(geometry, None, None);
        pages = pag.finish();
    }

    BuiltDoc { pages, para_texts }
}

fn resolve_list_markers(doc: &mut DocumentTree) {
    // Clone first — `doc.blocks.iter_mut()` below needs an exclusive borrow
    // of `doc`, which would otherwise conflict with the immutable borrows the
    // call holds.
    let read = doc.clone();
    let mut refs: Vec<&mut Paragraph> = doc
        .blocks
        .iter_mut()
        .filter_map(Block::as_paragraph_mut)
        .collect();
    engine::numbering::resolve_markers_in_place(&mut refs, &read.numbering, |p| {
        read.marker_language(p)
    });
}

fn to_layout_geometry(g: &engine::PageGeometry) -> LayoutPageGeometry {
    /* Issue #872 — an exact margin: the distance, and that it is one. */
    let exact = g.exact_margins();
    let g = g.with_margin_distances();
    LayoutPageGeometry {
        width: g.width,
        height: g.height,
        margins: Margins {
            top: g.margin_top,
            right: g.margin_right,
            bottom: g.margin_bottom,
            left: g.margin_left,
        },
        header_offset: g.header_offset,
        footer_offset: g.footer_offset,
        exact,
    }
}

/// `style_cascade(style_id) ∪ direct_overrides` — the documented resolved
/// view (`ParaProperties` doc comment / Sprint 12 (#11)). Computed fresh
/// rather than trusting `Paragraph::props`, since the reader does not
/// guarantee that field already reflects the cascade at parse time.
fn resolved_props(doc: &DocumentTree, p: &Paragraph) -> ParaProperties {
    doc.resolve_style_cascade(p.style_id.as_deref())
        .merged_with(p.direct_overrides.clone())
}

fn map_alignment(a: EngineAlignment) -> TpAlignment {
    match a {
        EngineAlignment::Start => TpAlignment::Start,
        EngineAlignment::End => TpAlignment::End,
        EngineAlignment::Center => TpAlignment::Center,
        EngineAlignment::Justify => TpAlignment::Justify,
        EngineAlignment::Distribute => TpAlignment::Distribute,
        EngineAlignment::LowKashida => TpAlignment::LowKashida,
        EngineAlignment::MediumKashida => TpAlignment::MediumKashida,
        EngineAlignment::HighKashida => TpAlignment::HighKashida,
    }
}

/// The paragraph's resolved direction (its cascade folds the document
/// defaults in), else LTR — never its text: Word does not infer a
/// paragraph's direction from its content (issue #731, engine-wasm
/// `paragraph_base_direction`).
fn resolve_direction(props: &ParaProperties) -> ShapingDirection {
    match props.direction {
        Some(TextDirection::Rtl) => ShapingDirection::Rtl,
        Some(TextDirection::Ltr) | None => ShapingDirection::Ltr,
    }
}

/// Issue #329 — the line pitch, as engine-wasm's `paragraph_line_rule`
/// builds it for a document read from a Word package (every input here
/// is): `exact` is a fixed `(pt, true)`; `auto` (or no `w:spacing`, single)
/// and `atLeast` are Word's font-derived pitch — each line as tall as its
/// faces say under `text_pipeline::LineMetrics`, times the multiple /
/// floored by `atLeast` — with `empty` (the paragraph mark's face) for a
/// line without text. The returned `line_height` is the nominal pitch of a
/// mark-face line (what the band heuristics size against).
fn resolve_line_height(
    line_height: Option<engine::LineHeight>,
    empty: (f32, f32),
) -> (f32, bool, Option<FontLinePitch>) {
    let (multiple, at_least) = match line_height {
        Some(engine::LineHeight::Exact { twips }) => return (twips_to_pt(twips), true, None),
        Some(engine::LineHeight::Auto { twips }) => {
            let m = twips as f32 / 240.0;
            (
                if m.is_finite() {
                    m.clamp(0.06, 132.0)
                } else {
                    1.0
                },
                0.0,
            )
        }
        Some(engine::LineHeight::AtLeast { twips }) => (1.0, twips_to_pt(twips).max(0.0)),
        None => (1.0, 0.0),
    };
    (
        ((empty.0 + empty.1) * multiple).max(at_least),
        false,
        Some(FontLinePitch {
            multiple,
            at_least,
            empty,
        }),
    )
}

/// Issue #329 — `(ascent + gap, descent)` of one line in the paragraph
/// MARK's face (the run cascade under the mark's own formatting; its
/// complex-script set in an RTL paragraph), resolved through the stack
/// like a text run. Under Word's font pitch this is what sizes an empty
/// paragraph (issue #370's rule; the configured-pitch
/// `layout::empty_mark_pitch` scaling does not apply here).
fn mark_line_extents(
    p: &Paragraph,
    doc: &DocumentTree,
    fonts: &FontStack,
    rtl: bool,
) -> (f32, f32) {
    /* Issue #558 — the mark is a run naming no character style: the
    default character style formats it (engine-wasm's one fold). */
    let style = doc.resolve_text_style(p.style_id.as_deref(), p.mark_style.as_deref());
    let theme = doc.theme.as_deref();
    let complex = rtl || style.forces_complex_script();
    let (script, class, hint, size, bold, italic) = if complex {
        (
            Script::Arabic,
            engine::FontClass::ComplexScript,
            Some("Arab"),
            style.font_size_cs,
            style.bold_cs,
            style.italic_cs,
        )
    } else {
        (
            Script::Latin,
            engine::FontClass::Latin,
            None,
            style.font_size,
            style.bold,
            style.italic,
        )
    };
    let family = style
        .resolve_font(theme, class, hint)
        .map(|r| r.family.id().to_string());
    let px = size.unwrap_or(DEFAULT_FONT_SIZE_PT);
    match fonts.resolve_detailed(
        script,
        family.as_deref(),
        bold.unwrap_or(false),
        italic.unwrap_or(false),
    ) {
        Some(r) => {
            let measured = r.metrics_id.and_then(|id| fonts.line_metrics(id));
            measured.unwrap_or(r.face.line_metrics()).scaled(px)
        }
        None => (DEFAULT_LINE_HEIGHT_PT * 0.82, DEFAULT_LINE_HEIGHT_PT * 0.18),
    }
}

/// `style` as layout spans over `[start, end)` of `text`, one for each font
/// its characters show. Issue #329 — the families are resolved as
/// engine-wasm resolves them (`SpanStyle::font_stretches`: the slot's theme
/// binding through the document theme, else its explicit name), so a document
/// naming Calibri — directly or through the theme — reaches the font stack's
/// substitution table instead of the per-script fallback.
fn push_spans(
    style: &SpanStyle,
    start: u32,
    end: u32,
    text: &str,
    theme: Option<&engine::DocumentTheme>,
    out: &mut Vec<StyleSpan>,
) {
    let run_text = text.get(start as usize..end as usize).unwrap_or("");
    /* Issues #359 / #852 — a run shows ONE of its two sets, picked by its
    mark, exactly as engine-wasm's `StyleContext::run_face` does. */
    let shown = style.clone().shown_set();
    style.font_stretches(theme, run_text, &mut |r, font| {
        let (from, to) = (start + r.start as u32, start + r.end as u32);
        let family = font.map(|f| f.id().to_string());
        out.push(span_from_style(&shown, from, to, family));
    });
}

fn span_from_style(
    style: &SpanStyle,
    start: u32,
    end: u32,
    font_family: Option<String>,
) -> StyleSpan {
    StyleSpan {
        start,
        end,
        px_size: style.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT),
        color: style.color.unwrap_or([0, 0, 0, 255]),
        bold: style.bold.unwrap_or(false),
        italic: style.italic.unwrap_or(false),
        underline: style.underline.unwrap_or(engine::UnderlineStyle::None),
        strike: style.strike.unwrap_or(false),
        bg_color: style.shading(None),
        font_family,
        caps_transform: style.caps.unwrap_or(false),
        baseline_shift_px: 0.0,
        cs: None,
        fx: layout::SpanFx {
            order: Some(style.run_order()),
            ..Default::default()
        },
    }
}

/// Fold `style_run_defaults → pStyle-chain <w:rPr> → direct span formatting`
/// (issue #29's run cascade) into a gap-free `Vec<StyleSpan>` covering
/// `[0, text.len())`. `Paragraph::spans` never carries the cascade baked in
/// (`engine-wasm`'s `build_style_spans` does this at layout time) — a plain
/// per-span read would silently drop any inherited style.
fn build_style_spans(p: &Paragraph, doc: &DocumentTree) -> Vec<StyleSpan> {
    /* Issue #558 — text naming no character style takes the default one
    over the paragraph baseline (`StyleCascade::text_style`, as in
    engine-wasm). */
    let styles = doc.style_cascade();
    let base = doc.resolve_style_run_cascade(p.style_id.as_deref());
    let plain = styles.text_style(&base, None);
    let theme = doc.theme.as_deref();
    let text_len = p.text.len() as u32;
    let mut spans = p.spans.clone();
    spans.sort_by_key(|s| s.start);

    let mut out = Vec::with_capacity(spans.len() + 1);
    let mut cursor = 0u32;
    for run in &spans {
        let start = run.start.min(text_len).max(cursor);
        let end = run.end.min(text_len);
        if end <= start {
            continue;
        }
        if start > cursor {
            push_spans(&plain, cursor, start, &p.text, theme, &mut out);
        }
        let merged = styles.text_style(&base, Some(&run.style));
        push_spans(&merged, start, end, &p.text, theme, &mut out);
        cursor = end;
    }
    if cursor < text_len || out.is_empty() {
        /* Issue #370 — an empty paragraph's one zero-width span is its
        paragraph MARK (`<w:pPr><w:rPr>` over the style), which sizes its
        line (`layout::empty_line_extents`), as in engine-wasm. */
        let style = match p.mark_style.as_deref() {
            Some(mark) if text_len == 0 => styles.text_style(
                &base,
                Some(&SpanStyle {
                    grab_bag: None,
                    ..mark.clone()
                }),
            ),
            _ => plain.clone(),
        };
        push_spans(&style, cursor, text_len, &p.text, theme, &mut out);
    }
    out
}

fn build_paragraph_box(
    p: &Paragraph,
    doc: &DocumentTree,
    fonts: &FontStack,
    max_width: f32,
    para_texts: &mut Vec<String>,
    next_id: &mut u32,
) -> ParagraphBox {
    let props = resolved_props(doc, p);
    let spans = build_style_spans(p, doc);
    let alignment = props
        .alignment
        .map(map_alignment)
        .unwrap_or(TpAlignment::Start);
    let direction = resolve_direction(&props);
    let empty = mark_line_extents(p, doc, fonts, direction == ShapingDirection::Rtl);
    let (line_height, line_height_exact, font_line) = resolve_line_height(props.line_height, empty);

    // Issue #50 — a list paragraph with no direct `<w:ind>` falls back to
    // the numbering level's indent (the resolver stamped it alongside the
    // marker text).
    let indent: Indent = if props.indent != Indent::default() {
        props.indent
    } else {
        p.resolved_list_indent.unwrap_or_default()
    };

    let marker_px = spans
        .first()
        .map(|s| s.px_size)
        .unwrap_or(DEFAULT_FONT_SIZE_PT);

    let cfg = ParagraphConfig {
        text: &p.text,
        fonts,
        inline_objects: &[],
        spans: &spans,
        base_direction: direction,
        max_width,
        line_height,
        line_height_exact,
        alignment,
        indent_start_px: twips_to_pt(indent.start_twips),
        indent_end_px: twips_to_pt(indent.end_twips),
        first_line_indent_px: twips_to_pt(indent.first_line_twips),
        hanging_indent_px: twips_to_pt(indent.hanging_twips),
        marker_text: p.resolved_marker.clone().map(Into::into),
        px_size_for_marker: marker_px,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        font_line,
        hyphenation: None,
        breaks: Default::default(),
    };

    let mut pbox = layout_paragraph(cfg);
    pbox.source_paragraph_id = *next_id;
    *next_id += 1;
    para_texts.push(p.text.clone());

    // Phase 2 audit (gap A.12) mirror — a `\u{000C}` FORM FEED (the
    // reader's `<w:br w:type="page"/>` mapping) forces a page flush after
    // its containing line, same as engine-wasm's `compute_page_break_lines`.
    pbox.page_break_after_line = compute_page_break_lines(&p.text, &pbox);
    let indents = [
        twips_to_pt(indent.start_twips),
        twips_to_pt(indent.end_twips),
        twips_to_pt(indent.first_line_twips),
        twips_to_pt(indent.hanging_twips),
    ];
    pbox.set_borders(
        props
            .borders
            .as_ref()
            .and_then(|b| layout::ParagraphBorders::around_indents(b, direction, indents, 1.0)),
    );
    pbox.shading = props
        .shade(None)
        .map(|rgba| layout::ParagraphFill::around_indents(rgba, direction, indents, 1.0));
    pbox
}

fn compute_page_break_lines(text: &str, para_box: &ParagraphBox) -> Vec<usize> {
    let ff_positions: Vec<usize> = text
        .char_indices()
        .filter_map(|(i, c)| (c == '\u{000C}').then_some(i))
        .collect();
    if ff_positions.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<usize> = Vec::new();
    for (line_idx, line) in para_box.lines.iter().enumerate() {
        for run in &line.runs {
            let lo = run.source_range.start as usize;
            let hi = run.source_range.end as usize;
            for &pos in &ff_positions {
                if pos >= lo && pos < hi && !out.contains(&line_idx) {
                    out.push(line_idx);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn block_spacing(block: &Block, doc: &DocumentTree) -> (f32, f32) {
    match block {
        Block::Paragraph(p) => {
            let props = resolved_props(doc, p);
            (
                twips_to_pt(props.spacing.before_twips),
                twips_to_pt(props.spacing.after_twips),
            )
        }
        Block::Table(_) => (0.0, 0.0),
    }
}

fn build_layout_block(
    block: &Block,
    doc: &DocumentTree,
    fonts: &FontStack,
    avail_width: f32,
    para_texts: &mut Vec<String>,
    next_id: &mut u32,
) -> LayoutBlock {
    match block {
        Block::Paragraph(p) => LayoutBlock::Paragraph(build_paragraph_box(
            p,
            doc,
            fonts,
            avail_width,
            para_texts,
            next_id,
        )),
        Block::Table(t) => LayoutBlock::Table(build_table_box(
            t,
            doc,
            fonts,
            avail_width,
            para_texts,
            next_id,
        )),
    }
}

fn compute_col_count(t: &Table) -> usize {
    if !t.grid.is_empty() {
        return t.grid.len();
    }
    t.rows
        .iter()
        .map(engine::TableRow::grid_columns)
        .max()
        .unwrap_or(1)
}

fn compute_col_widths_pt(t: &Table, col_count: usize, avail_width: f32) -> Vec<f32> {
    if !t.grid.is_empty() {
        let widths: Vec<f32> = t.grid.iter().map(|w| twips_to_pt(*w)).collect();
        let sum: f32 = widths.iter().sum();
        // `<w:tblGrid>` occasionally overruns the section's content width
        // (a table authored for a wider page, or twips-vs-pt rounding);
        // scale down proportionally rather than let the table overflow the
        // page — Word's own "Autofit to Window" does the equivalent.
        if sum > avail_width && sum > 0.0 {
            let scale = avail_width / sum;
            return widths.into_iter().map(|w| w * scale).collect();
        }
        return widths;
    }
    let n = col_count.max(1) as f32;
    vec![avail_width / n; col_count.max(1)]
}

fn prefix_sums(widths: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(widths.len());
    let mut acc = 0.0f32;
    for w in widths {
        out.push(acc);
        acc += w;
    }
    out
}

fn build_table_box(
    t: &Table,
    doc: &DocumentTree,
    fonts: &FontStack,
    avail_width: f32,
    para_texts: &mut Vec<String>,
    next_id: &mut u32,
) -> TableBox {
    let format = doc.table_format(t);
    let col_count = compute_col_count(t);
    let col_widths = compute_col_widths_pt(t, col_count, avail_width);
    let col_x = prefix_sums(&col_widths);
    let total_width: f32 = col_widths.iter().sum();

    let mut rows_out: Vec<TableRowBox> = Vec::with_capacity(t.rows.len());
    let mut y = 0.0f32;
    for (r, row) in t.rows.iter().enumerate() {
        let props = format.row(r);
        let mut cells_out: Vec<TableCellBox> = Vec::with_capacity(row.cells.len());
        let mut row_height = 0.0f32;

        for (i, col_idx, span) in row.grid_extents() {
            let cell = &row.cells[i];
            let width_pt: f32 = col_widths.iter().skip(col_idx).take(span).sum();
            let margins = format.cell(r, i).map(|c| c.margins).unwrap_or_default();
            let pad_l = twips_to_pt(margins.left_twips);
            let pad_r = twips_to_pt(margins.right_twips);
            let pad_t = twips_to_pt(margins.top_twips);
            let pad_b = twips_to_pt(margins.bottom_twips);
            let content_w = (width_pt - pad_l - pad_r).max(0.0);

            let mut content_blocks: Vec<LayoutBlock> = Vec::new();
            let mut cy = 0.0f32;
            // A `Continue` (vertical-merge) cell renders no content of its
            // own — the `Restart` cell above visually owns the block. Full
            // cross-row height synchronization is a documented limitation
            // (module docs).
            if !matches!(cell.props.v_merge, engine::VMergeRole::Continue) {
                for b in &cell.blocks {
                    let mut lb = build_layout_block(b, doc, fonts, content_w, para_texts, next_id);
                    cy = layout::join_stacked(
                        LayoutBlock::last_shown(&mut content_blocks),
                        &mut lb,
                        cy,
                    );
                    let mut origin = lb.origin();
                    origin.x = pad_l + lb.placement_dx();
                    origin.y = cy + pad_t;
                    lb.set_origin(origin);
                    cy += lb.size().height;
                    content_blocks.push(lb);
                }
            }
            let cell_h = cy + pad_t + pad_b;
            row_height = row_height.max(cell_h);

            cells_out.push(TableCellBox {
                origin: Point {
                    x: col_x.get(col_idx).copied().unwrap_or(total_width),
                    y: 0.0,
                },
                size: Size {
                    width: width_pt,
                    height: 0.0, // patched below once `row_height` is final
                },
                grid_col: col_idx as u32,
                grid_span: cell.props.grid_span.max(1),
                v_merge: cell.props.v_merge,
                borders: cell.props.borders.clone().unwrap_or_default(),
                shading: cell.props.shading,
                content: content_blocks,
                padding_left: pad_l,
                padding_top: pad_t,
                padding_right: pad_r,
                padding_bottom: pad_b,
                ..TableCellBox::default()
            });
        }

        /* Mirrors engine-wasm's `<w:trHeight>`: `atLeast` floors the
        content height; `exact` (issue #169) IS the row height and the
        overflow is clipped at paint time. */
        let mut exact_height = false;
        let mut at_least = 0.0;
        match props.height {
            Some(engine::RowHeight::AtLeast { twips }) => {
                at_least = twips_to_pt(twips);
                row_height = row_height.max(at_least);
            }
            Some(engine::RowHeight::Exact { twips }) if twips > 0 => {
                row_height = twips_to_pt(twips);
                exact_height = true;
            }
            _ => {}
        }
        for cell_out in cells_out.iter_mut() {
            cell_out.size.height = row_height;
        }

        rows_out.push(TableRowBox {
            origin: Point { x: 0.0, y },
            size: Size {
                width: total_width,
                height: row_height,
            },
            cells: cells_out.into(),
            header: props.header,
            /* Mirrors engine-wasm (issue #155): an exact-height row
            never breaks across pages. */
            cant_split: props.cant_split
                || matches!(props.height, Some(engine::RowHeight::Exact { .. })),
            source_row: rows_out.len() as u32,
            exact_height,
            at_least,
            ..TableRowBox::default()
        });
        y += row_height;
    }

    let mut table_box = TableBox {
        origin: Point::default(),
        size: Size {
            width: total_width,
            height: y,
        },
        columns: col_widths,
        rows: rows_out,
        outer_borders: t.props.borders.clone().unwrap_or_default(),
        placement_dx: 0.0,
    };
    /* Issue #79 — `<w:bidiVisual>` RTL tables: the same visual mirror
    the production layout applies. */
    if t.props.bidi_visual {
        layout::mirror_bidi_visual(&mut table_box);
    }
    /* Issue #183 — before Word 2013 a table reaches past the text by its
    cell margins. This mirror gives table borders no room (issue #875 is
    engine-wasm's `TableRooms`). */
    let centred = format.props.alignment == Some(EngineAlignment::Center);
    let outside = if doc.settings.tables_stand_by_text() && !centred {
        format.text_reach().map(|twips| -twips_to_pt(twips))
    } else {
        [0.0; 2]
    };
    /* Issue #173 — `<w:jc>` + `<w:tblInd>`: the same placement the
    production layout resolves (the paginator adds it to the column x,
    the cell-content stacking above keeps it). */
    layout::place_table(
        &mut table_box,
        format.props.alignment,
        twips_to_pt(format.props.indent_twips.unwrap_or(0)),
        t.props.bidi_visual,
        avail_width,
        outside,
    );
    table_box
}

#[cfg(test)]
mod tests {
    use super::*;
    use text_pipeline::LoadedFont;

    fn liberation_stack() -> FontStack {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let face = LoadedFont::parse("liberation".into(), bytes).expect("parse font");
        let mut faces: std::collections::HashMap<String, std::sync::Arc<LoadedFont>> =
            std::collections::HashMap::new();
        faces.insert("liberation".to_string(), std::sync::Arc::new(face));
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn single_paragraph_yields_one_page() {
        let mut doc = DocumentTree::from_text("hello world");
        let fonts = liberation_stack();
        let built = build_pages(&mut doc, &fonts);
        assert_eq!(built.pages.len(), 1);
        assert_eq!(built.para_texts, vec!["hello world".to_string()]);
        let para = built.pages[0]
            .blocks
            .first()
            .and_then(LayoutBlock::as_paragraph)
            .expect("first block is a paragraph");
        assert_eq!(para.source_paragraph_id, 0);
        assert!(!para.lines.is_empty());
    }

    #[test]
    fn overflowing_text_paginates_into_multiple_pages() {
        // 40 paragraphs of filler text should overflow a single A4 page at
        // the default 12pt body size.
        let filler = "The quick brown fox jumps over the lazy dog. ".repeat(6);
        let texts = (0..40).map(|i| format!("Paragraph {i}: {filler}"));
        let mut doc = DocumentTree::from_paragraphs(texts);
        let fonts = liberation_stack();
        let built = build_pages(&mut doc, &fonts);
        assert!(
            built.pages.len() > 1,
            "expected multiple pages, got {}",
            built.pages.len()
        );
        assert_eq!(built.para_texts.len(), 40);
    }
}
