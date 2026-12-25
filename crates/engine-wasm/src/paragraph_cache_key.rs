//! Issue #456 — the paragraph layout cache key, exhaustive by
//! construction (the pattern of `table_cache.rs`, issue #379).
//!
//! The key used to be a hand-kept field list: a new `Paragraph` /
//! `SpanStyle` field silently stayed out of it, and the table cache —
//! which embeds every cell paragraph through this same key — inherited
//! each omission. Now every struct the layout can read is destructured
//! WITHOUT `..`: adding a field is a compile error here until it is
//! either hashed or listed as layout-irrelevant with a reason. The
//! runtime backstop stays [`cached_paragraph_is_consistent`] (issue
//! #87): a key is a prediction, a hit is verified.
//!
//! What "layout" means here is [`layout_paragraph_wrapped_uncached`]
//! and its helpers (`paragraph_layout_spans`, `build_inline_object_infos`,
//! `auto_hyphenation_ranges`). Things the callers stamp onto the box AFTER
//! the cache lookup (`fields`, `borders`, `shading`, the review-mark
//! colour) or stack AROUND it (`spacing`) are not box inputs.

use super::*;
use std::hash::{Hash, Hasher};

/// A fieldless enum has no `Hash` derive in the model: its discriminant
/// is the whole value.
fn hash_disc<T, H: Hasher>(value: &T, h: &mut H) {
    std::mem::discriminant(value).hash(h);
}

/// Every layout-read field of a run style. Used for the cascade base
/// (`sctx.run_base`), each span's direct formatting ([`hash_run`]), and the
/// paragraph mark's style, so a field is classified once for all three.
fn hash_span_style<H: Hasher>(style: &engine::SpanStyle, h: &mut H) {
    let engine::SpanStyle {
        font_size,
        font_size_cs,
        color,
        bold,
        bold_cs,
        italic,
        italic_cs,
        underline,
        strike,
        bg_color,
        bg_pattern,
        highlight,
        font_family,
        font_family_cs,
        // A name: what the style gives the text is hashed resolved, where
        // the style table is at hand (`hash_run`).
        char_style: _,
        caps,
        small_caps,
        vert_align,
        vanish,
        advanced,
        letters,
        typography,
        rtl,
        raw_font_family,
        font_theme,
        // The only layout read of the grab bag is `forces_complex_script()`
        // (`<w:cs/>`), hashed below.
        grab_bag: _,
        font_bindings,
        color_theme,
        // `w:val` decides hyphenation, which the key mixes in through the
        // resolved hyphenatable ranges (and the hyphenator identity), and whose
        // letters the text is set in, where fonts have some (issue #1454);
        // `w:bidi` this and the order of the numbers in right-to-left text,
        // `w:eastAsia` the theme font of East Asian text.
        lang,
    } = style;
    font_size.map(f32::to_bits).hash(h);
    font_size_cs.map(f32::to_bits).hash(h);
    color.hash(h);
    bold.hash(h);
    bold_cs.hash(h);
    italic.hash(h);
    italic_cs.hash(h);
    underline.hash(h);
    strike.hash(h);
    (bg_color, bg_pattern).hash(h);
    highlight.hash(h);
    font_family.hash(h);
    font_family_cs.hash(h);
    caps.hash(h);
    small_caps.hash(h);
    vert_align.as_ref().map(std::mem::discriminant).hash(h);
    vanish.hash(h);
    advanced.hash(h);
    hash_letters(letters, h);
    typography.hash(h);
    rtl.hash(h);
    let lang = lang.as_deref();
    let letters = lang.and_then(|l| l.val.as_deref());
    letters.and_then(text_pipeline::LanguageForms::of).hash(h);
    lang.and_then(|l| l.bidi.as_deref()).hash(h);
    lang.and_then(|l| l.east_asia.as_deref()).hash(h);
    raw_font_family.hash(h);
    font_theme.hash(h);
    font_bindings.hash(h);
    color_theme.hash(h);
    style.forces_complex_script().hash(h);
}

/// Issues #1208 / #912 — what is drawn at the letters is on their runs.
fn hash_letters<H: Hasher>(letters: &engine::LetterLook, h: &mut H) {
    let engine::LetterLook {
        line_color,
        line_color_theme,
        double_strike,
        border,
        emphasis,
        outline,
        shadow,
        emboss,
        imprint,
    } = letters;
    (line_color, line_color_theme, double_strike).hash(h);
    border.is_some().hash(h);
    if let Some(engine::BorderStroke {
        style,
        size_eighth_pt,
        color,
        space_pt,
        shadow,
        frame,
        color_theme,
    }) = border.as_deref()
    {
        style.token().hash(h);
        (size_eighth_pt, color, space_pt, shadow, frame, color_theme).hash(h);
    }
    emphasis.hash(h);
    (outline, shadow, emboss, imprint).hash(h);
}

/// A run's (or a paragraph mark's) own formatting and, when it names a
/// character style (issue #801), what it looks like with it over `base`:
/// the definition is document state, so an edited style never meets the old
/// one's box.
fn hash_run<H: Hasher>(
    style: &engine::SpanStyle,
    sctx: &StyleContext,
    base: &engine::SpanStyle,
    h: &mut H,
) {
    hash_span_style(style, h);
    if style.char_style.is_some() {
        0x801_u16.hash(h);
        hash_span_style(&sctx.text_style(base, Some(style)), h);
    }
}

fn hash_indent<H: Hasher>(indent: &engine::Indent, h: &mut H) {
    let engine::Indent {
        start_twips,
        end_twips,
        first_line_twips,
        hanging_twips,
        // Issue #819 — an explicit zero holds a list level's indent off
        // (`Paragraph::shown_indent`).
        zero:
            engine::IndentZero {
                start: zero_start,
                end: zero_end,
                first_line: zero_first_line,
            },
    } = indent;
    start_twips.hash(h);
    end_twips.hash(h);
    first_line_twips.hash(h);
    hanging_twips.hash(h);
    (zero_start, zero_end, zero_first_line).hash(h);
}

fn hash_float_anchor<H: Hasher>(anchor: &engine::FloatAnchor, h: &mut H) {
    let engine::FloatAnchor {
        position_h,
        position_v,
        simple_pos,
        simple_pos_x_emu,
        simple_pos_y_emu,
        relative_height,
        behind_doc,
        // Editing locks / table-cell anchoring / overlap policy: pagination
        // and the editor read them, `float_spec_from_anchor` /
        // `float_wrap_from_anchor` (the layout lowering) do not.
        locked: _,
        layout_in_cell: _,
        allow_overlap: _,
        hidden,
        dist_top_emu,
        dist_bottom_emu,
        dist_left_emu,
        dist_right_emu,
        wrap,
        wrap_text,
        wrap_polygon,
        // Verbatim source markup for the writer.
        wrap_xml: _,
        doc_pr_xml: _,
    } = anchor;
    position_h.hash(h);
    position_v.hash(h);
    simple_pos.hash(h);
    simple_pos_x_emu.hash(h);
    simple_pos_y_emu.hash(h);
    relative_height.hash(h);
    behind_doc.hash(h);
    hidden.hash(h);
    /* The wrap contract rides the object to pagination for every kind
    (`float_wrap_from_anchor`), not only text boxes. */
    dist_top_emu.hash(h);
    dist_bottom_emu.hash(h);
    dist_left_emu.hash(h);
    dist_right_emu.hash(h);
    wrap.hash(h);
    wrap_text.hash(h);
    wrap_polygon.hash(h);
}

fn hash_inline_object<H: Hasher>(io: &engine::InlineObject, h: &mut H) {
    let engine::InlineObject {
        at,
        kind,
        anchor,
        // Verbatim source markup for the writer, but for the room it asks
        // for (issue #1276).
        source_xml: _,
        drawing,
        look,
    } = io;
    at.hash(h);
    if anchor.is_none() {
        format_docx::schema::effect_extent::effect_extent(io).hash(h);
    }
    /* Issue #856 — everything it paints is lowered onto the glyph; so is
    what a picture is shown in (#1338). */
    drawing.hash(h);
    look.hash(h);
    match kind {
        engine::InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
            framing,
        } => {
            1u8.hash(h);
            rel_id.hash(h);
            /* Issue #188 — the laid-out glyph carries the media key. */
            media_key.hash(h);
            width_emu.hash(h);
            height_emu.hash(h);
            /* Issue #191 — a rotation moves the reserved box; the crop and
            the flips ride the laid-out glyph to the painters. */
            framing.hash(h);
        }
        engine::InlineKind::FootnoteRef {
            id,
            custom_mark_follows,
        } => {
            2u8.hash(h);
            id.hash(h);
            custom_mark_follows.hash(h);
        }
        engine::InlineKind::EndnoteRef {
            id,
            custom_mark_follows,
        } => {
            3u8.hash(h);
            id.hash(h);
            custom_mark_follows.hash(h);
        }
        /* Issue #80 — the self-mark's resolved text is mixed in below. */
        engine::InlineKind::NoteSelfRef { kind } => {
            4u8.hash(h);
            matches!(kind, engine::NoteKind::Endnote).hash(h);
        }
        /* Issue #83 — the story rides the sentinel glyph, so its content
        is a layout input of the HOST paragraph. */
        engine::InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => {
            5u8.hash(h);
            text_box_key(story, *width_emu, *height_emu).hash(h);
        }
        /* Issue #357. */
        engine::InlineKind::Symbol { font, char } => {
            6u8.hash(h);
            font.hash(h);
            char.hash(h);
        }
        engine::InlineKind::FormField { field } => {
            8u8.hash(h);
            field.hash(h);
        }
        engine::InlineKind::PositionalTab {
            alignment,
            relative_to,
            leader,
        } => {
            7u8.hash(h);
            alignment.hash(h);
            relative_to.hash(h);
            leader.hash(h);
        }
        /* Issue #858 — what it is set from, and nothing else. */
        engine::InlineKind::Math { formula } => {
            8u8.hash(h);
            formula.hash(h);
        }
        /* Issue #860 — both derive `Hash` over every field. */
        engine::InlineKind::Watermark(w) => {
            9u8.hash(h);
            w.hash(h);
        }
        engine::InlineKind::HorizontalLine(l) => {
            10u8.hash(h);
            l.hash(h);
        }
    }
    match anchor.as_deref() {
        None => 0u8.hash(h),
        Some(a) => {
            1u8.hash(h);
            hash_float_anchor(a, h);
        }
    }
}

/// Content + render-config hash that keys the paragraph layout cache
/// (Backlog #13). Two paragraphs hash equal only when `layout_paragraph`
/// would produce identical boxes. `scale` is the value passed to
/// `build_page` — PDF export lays out at `1.0` regardless of the cached
/// device scale — so it is hashed explicitly.
pub(crate) fn paragraph_layout_key(
    para: &engine::Paragraph,
    cfg: &RenderConfig,
    scale: f32,
    max_width_px: f32,
    sctx: StyleContext,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();

    /* ---- the paragraph: no `..`, every field classified ---- */
    let engine::Paragraph {
        text,
        spans,
        props,
        // The numbering resolver turns it into `resolved_marker` /
        // `resolved_list_indent`; what its level says besides (issue #885)
        // is hashed with the number.
        list_item: _,
        // Hashed as a reader sees it (issue #916).
        resolved_marker: _,
        resolved_list_indent,
        // Writer passthrough flags / source bytes.
        dirty: _,
        source_xml: _,
        inline_objects,
        hyperlinks,
        revisions,
        // Evaluated into the text (`splice_resolved_fields_into`) before
        // layout; the box only gets the ranges stamped on afterwards. Which
        // text is a page number (issue #1289) is hashed with the runs.
        fields: _,
        style_id,
        // Already folded into the resolved `props` (cascade ∪ overrides).
        direct_overrides: _,
        // Pagination (section break), not a box input.
        section_end: _,
        // Bookmark anchors paint nothing and move no glyph.
        bookmarks: _,
        body_xml: _,
        // But for the small texts over words, hashed at the end.
        source_markup: _,
        // Review-mark pilcrow tint: stamped onto the box after the cache
        // lookup (`review_mark_color`), paint-only.
        mark_revisions: _,
        // Issue #47 — where a decided change was: paint-only like the
        // mark's (`paragraph_decor`).
        changed: _,
        mark_style,
    } = para;

    text.hash(&mut h);

    /* ---- paragraph properties ---- */
    let engine::ParaProperties {
        // With the document's, as the layout gets it (`StyleContext::
        // alignment`): hashed below.
        alignment: _,
        indent,
        // Stacked around the box by `build_pages` / the cell stacker.
        spacing: _,
        spacing_zero: _,
        auto_spacing: _,
        contextual_spacing: _,
        direction,
        line_height,
        // Pagination (keep chains, page breaks, widow control).
        keep_next: _,
        keep_lines: _,
        page_break_before: _,
        // Border / shading rules are stamped onto the box after the lookup;
        // the room of a border (issue #648) is added there too, around text
        // lines that do not depend on it.
        borders: _,
        border_spelling: _,
        // Hashed together with the list level's, as the layout gets them.
        tab_stops: _,
        // See `Paragraph::list_item` above.
        list_item: _,
        // … but for the colour text without one takes on it
        // (`StyleContext::automatic_color`, below).
        shading: _,
        shading_pattern: _,
        grab_bag: _,
        // Navigation / TOC metadata.
        outline_level: _,
        widow_control: _,
        suppress_auto_hyphens,
        // Issue #487 — a page decoration's switch, not a layout input.
        suppress_line_numbers: _,
        // Issue #382 — a tracked change's record, not a layout input.
        change: _,
    } = props;
    tp_align_disc(sctx.alignment(para, cfg)).hash(&mut h);
    /* Phase 9c — paragraph base direction is part of the layout contract
    (`resolve_base_direction` prefers the explicit override). */
    match direction {
        None => 0u8.hash(&mut h),
        Some(engine::TextDirection::Ltr) => 1u8.hash(&mut h),
        Some(engine::TextDirection::Rtl) => 2u8.hash(&mut h),
    }
    /* Issue #731 — a paragraph with no direction of its own takes its
    style cascade's (`paragraph_base_direction`), which neither `direction`
    nor the config shows: hash the resolution itself. */
    matches!(
        resolve_base_direction(para, cfg, sctx),
        ShapingDirection::Rtl
    )
    .hash(&mut h);
    hash_indent(indent, &mut h);
    match line_height {
        None => 0u8.hash(&mut h),
        Some(engine::LineHeight::Auto { twips }) => {
            1u8.hash(&mut h);
            twips.hash(&mut h);
        }
        Some(engine::LineHeight::Exact { twips }) => {
            2u8.hash(&mut h);
            twips.hash(&mut h);
        }
        Some(engine::LineHeight::AtLeast { twips }) => {
            3u8.hash(&mut h);
            twips.hash(&mut h);
        }
    }
    suppress_auto_hyphens.hash(&mut h);
    /* Audit gap A.M3 / issue #346 — tab stops steer glyph advances while a
    line is filled: position AND kind AND leader (a left → right change at
    the same position must not collide). Hashed as the layout gets them: a
    decimal stop with the document's sign (#881) and whether it leads the
    lines of a cell (#882); a bar is a decoration (#880). */
    let stops = tab_stops_to_layout_px(para, scale, sctx);
    (stops.len() as u64).hash(&mut h);
    for (position, kind, leader) in stops {
        position.to_bits().hash(&mut h);
        kind.hash(&mut h);
        leader.hash(&mut h);
    }

    /* Issue #50 — the numbering level's indent
    (`effective_layout_indents`). */
    match resolved_list_indent {
        None => 0u8.hash(&mut h),
        Some(li) => {
            1u8.hash(&mut h);
            hash_indent(li, &mut h);
        }
    }

    /* ---- run styles ---- */
    /* Issue #29/#21 — the resolved run-cascade base feeds span
    materialization, so two style-table states must never collide on a
    key. `style_id` itself is covered by what it resolves to. */
    let run_base = sctx.run_base(style_id.as_deref());
    hash_span_style(&run_base, &mut h);
    /* Issues #885 / #886 / #916 — the number in front of the text
    (`list_marker::list_marker`): what shows of it, its look (its colour
    too: the shaped number is in the box) and how its level sets it. Mixed
    in only where one shows. */
    if let Some(marker) = sctx.hidden.marker(para) {
        0x885_u16.hash(&mut h);
        marker.hash(&mut h);
        hash_span_style(&sctx.marker_look(para, &run_base), &mut h);
        let level = sctx.list_level(para);
        level.map(|l| (l.suffix, l.align)).hash(&mut h);
        sctx.marker_symbol_font(para).hash(&mut h);
        /* Issue #1226 — a box one can tick is another thing than the same
        sign in front of an item of an ordinary list. */
        if let Some(ticked) = sctx.hidden.tick_box(para) {
            (0x1226_u16, ticked).hash(&mut h);
        }
    }
    /* Issue #910 — the screen shows what this one hides, also in a small text
    over a word. Mixed in only there: the others are not laid out again when
    that view is turned. */
    if sctx.hidden.is_shown()
        && (!sctx.hidden.shown(false).ranges(para).is_empty() || !para.guided_words().is_empty())
    {
        0x910_u16.hash(&mut h);
    }
    /* Issue #558 — the default character style sits between that base
    and every run naming no character style: what such text starts from.
    Mixed in only when there is one, so every other document keeps its
    keys. */
    if sctx.cascade.default_character().is_some() {
        0x55_u8.hash(&mut h);
        hash_span_style(&sctx.text_style(&run_base, None), &mut h);
    }
    /* Issue #355 — the theme decides what a font binding names. */
    let StyleContext {
        // Reached through `run_base`, the default character style / the
        // marker texts hashed below (issue #356: a table cell's style
        // layer rides the cascade, so `run_base` folds it).
        cascade: _,
        // Issue #857 — what the paragraph hides follows from its spans,
        // its mark and the run base hashed above; whether it shows all the
        // same is hashed above too.
        hidden: _,
        // Issue #885 — a level is hashed with the number and the tab
        // stops above.
        lists: _,
        run_defaults: _,
        note_markers: _,
        theme: _,
        theme_key,
        note_self_mark,
        // The settings a paragraph lays out with: the automatic tab grid
        // (#639) and automatic hyphenation (#326), hashed below, and the
        // decimal sign (#881), hashed with the stops that align by it.
        settings: _,
        // Issue #882 — only a decimal tab stop knows a table cell: hashed
        // with the stops.
        table_cell: _,
        // Issue #356 — read only by the table layout, which lays out a
        // cell paragraph with its layered properties
        // (`StyleContext::cell_paragraph`): hashed above as the
        // paragraph's `props`.
        table_styles: _,
        para_defaults: _,
        // Issue #1019 — with the paragraph's shading: hashed below as the
        // colour of its automatic text.
        ground: _,
        charts,
        media,
        // Part of `StyleContext::break_rules`, hashed below, and of the
        // alignment, hashed above.
        measuring: _,
        // Issue #163 — only says whether a box fits its text: the height
        // is hashed (`text_box_fit::keyed`).
        boxes: _,
        // Issue #1289 — decides how a page number reads: hashed with the runs.
        band: _,
        // The caches empty when a face comes or goes.
        faces: _,
    } = sctx;
    theme_key.hash(&mut h);
    sctx.automatic_color(para).hash(&mut h);
    /* Issue #639 — the document's automatic tab grid (`scale` is hashed
    below). */
    sctx.default_tab_twips().hash(&mut h);
    /* Issue #859 — a chart object names a part; what it paints is the
    chart read from it (two documents may both hold `chart1.xml`). Mixed in
    only for charts, so every other paragraph keeps its key. */
    for io in inline_objects {
        let chart = chart_key(&io.kind, charts);
        if chart != 0 {
            0x859_u16.hash(&mut h);
            chart.hash(&mut h);
        }
        crate::foreign_pictures::hash_drawn(io, media, &mut h);
    }
    /* Issue #370 — an EMPTY paragraph's line is sized by its mark (the
    pilcrow's size / face). Mixed in only for empty paragraphs, so every
    paragraph with text keeps its key. */
    if text.is_empty()
        && let Some(mark) = mark_style.as_deref()
    {
        0x70_u8.hash(&mut h);
        hash_run(mark, &sctx, &run_base, &mut h);
    }
    /* Issues #329 / #475 — under Word's font-derived pitch (every
    document's model) the paragraph mark's face sizes any line with no
    text run (a doubled soft break, not only an empty paragraph). */
    if let Some(mark) = mark_style.as_deref() {
        0x329_u16.hash(&mut h);
        hash_run(mark, &sctx, &run_base, &mut h);
    }
    /* Audit gap A.H2 — the laid-out max width: the same paragraph at
    page-wide vs column-narrow widths breaks differently. */
    max_width_px.to_bits().hash(&mut h);
    (spans.len() as u64).hash(&mut h);
    for run in spans {
        let engine::StyleRun { start, end, style } = run;
        start.hash(&mut h);
        end.hash(&mut h);
        hash_run(style, &sctx, &run_base, &mut h);
    }
    /* Issue #1289 — how a run in the page number of a header reads. Mixed in
    only where there is one, so every other paragraph keeps its key. */
    let numbers = crate::field_order::numbers(para, sctx);
    if !numbers.is_empty() {
        0x1289_u16.hash(&mut h);
        numbers.hash(&mut h);
    }

    /* Issue #69 (and #44) — inline objects are layout inputs, every one of
    them: no command clears the cache when it changes one. */
    (inline_objects.len() as u64).hash(&mut h);
    for io in inline_objects {
        hash_inline_object(io, &mut h);
    }

    /* Phase 7 — hyperlinks change the span overlay; an internal
    (`#anchor`) link renders in the run's own look, so the target's
    internal-ness is an input, not only the range. So does the link of an
    object itself (issue #894). */
    (hyperlinks.len() as u64).hash(&mut h);
    for hl in hyperlinks {
        let engine::Hyperlink {
            start,
            end,
            target,
            // Verbatim `<w:hyperlink>` attributes for the writer.
            attrs: _,
            in_drawing,
        } = hl;
        start.hash(&mut h);
        end.hash(&mut h);
        (target.starts_with('#') || *in_drawing).hash(&mut h);
    }
    /* Phase 8b / issues #247, #307 — revisions overlay the spans, and each
    kind paints differently (Insert / Delete / Move* / FormatChange): the
    full discriminant, not "insert or not". */
    (revisions.len() as u64).hash(&mut h);
    for r in revisions {
        let engine::Revision {
            start,
            end,
            kind,
            // Review-pane metadata; the overlay paints one tint per kind.
            author: _,
            date: _,
            id: _,
            prev_attrs: _,
            move_name: _,
        } = r;
        start.hash(&mut h);
        end.hash(&mut h);
        hash_disc(kind, &mut h);
    }

    /* Issue #80 — note markers are shaped into the line, so the resolved
    display text of every reference (and the self-mark of a note body) is
    a layout input: inserting a note renumbers every later reference
    without touching its paragraph's text. */
    for obj in inline_objects {
        /* Issue #856 — the text of grouped shapes is set with the host (a
        text box's own story is not): what its paragraphs take from the
        styles is an input of the host. Their content is in the drawing's
        hash above. */
        if let Some(d) = obj.drawing.as_deref()
            && !matches!(obj.kind, engine::InlineKind::TextBox { .. })
        {
            for story in d.stories() {
                engine::for_each_paragraph_nested(&story.body, &mut |_, p| {
                    paragraph_layout_key(p, cfg, scale, 0.0, sctx).hash(&mut h);
                });
            }
        }
        match &obj.kind {
            engine::InlineKind::FootnoteRef { id, .. } => {
                1u8.hash(&mut h);
                sctx.note_marker_text(engine::NoteAnchor {
                    kind: engine::NoteKind::Footnote,
                    id: *id,
                })
                .hash(&mut h);
            }
            engine::InlineKind::EndnoteRef { id, .. } => {
                2u8.hash(&mut h);
                sctx.note_marker_text(engine::NoteAnchor {
                    kind: engine::NoteKind::Endnote,
                    id: *id,
                })
                .hash(&mut h);
            }
            engine::InlineKind::NoteSelfRef { .. } => {
                3u8.hash(&mut h);
                note_self_mark.hash(&mut h);
            }
            /* Issue #278 — a box's story references ride its sentinel
            glyph with their markers. Nothing is mixed in for a story
            without one. */
            engine::InlineKind::TextBox { story, .. } => {
                for (anchor, mark) in text_box_note_anchors(story, sctx) {
                    4u8.hash(&mut h);
                    anchor.hash(&mut h);
                    mark.hash(&mut h);
                }
            }
            engine::InlineKind::Image { .. }
            | engine::InlineKind::Symbol { .. }
            | engine::InlineKind::FormField { .. }
            | engine::InlineKind::PositionalTab { .. }
            | engine::InlineKind::Math { .. }
            | engine::InlineKind::Watermark(_)
            | engine::InlineKind::HorizontalLine(_) => {}
        }
    }

    /* ---- render config: no `..` ---- */
    let RenderConfig {
        font_id,
        base_direction,
        px_size,
        line_height: cfg_line_height,
        // With the paragraph's own, above.
        alignment: _,
        // Paint-side scale / zoom are not layout inputs: the layout scale
        // is the explicit `scale` argument, hashed below.
        scale: _,
        base_scale: _,
        zoom: _,
    } = cfg;
    font_id.hash(&mut h);
    matches!(base_direction, ShapingDirection::Rtl).hash(&mut h);
    px_size.to_bits().hash(&mut h);
    cfg_line_height.to_bits().hash(&mut h);
    scale.to_bits().hash(&mut h);

    /* Issue #326 — automatic hyphenation is a layout input: the settings
    and the hyphenatable ranges (the resolved run languages). Mixed in
    only when it applies, so every other key is unchanged. */
    let hy_ranges = auto_hyphenation_ranges(para, sctx);
    if let Some(s) = sctx.settings.filter(|_| !hy_ranges.is_empty()) {
        0x326_u16.hash(&mut h);
        s.hyphenation_zone_twips().hash(&mut h);
        s.consecutive_hyphen_limit.hash(&mut h);
        s.do_not_hyphenate_caps.hash(&mut h);
        for (r, hy) in &hy_ranges {
            r.start.hash(&mut h);
            r.end.hash(&mut h);
            (*hy as *const text_pipeline::Hyphenator as usize).hash(&mut h);
        }
    }
    /* Issues #603 / #1077 — what the break characters do to the lines. Mixed
    in only where it is not the default, so every other key is unchanged. */
    let clearing = para.clearing_breaks();
    let breaks = sctx.break_rules(&clearing);
    if breaks != layout::BreakRules::default() {
        0x603_u16.hash(&mut h);
        let layout::BreakRules {
            expand_soft_break,
            squeeze_spaces,
            clearing,
            // By the bytes that say them, next.
            guides: _,
        } = breaks;
        (expand_soft_break, squeeze_spaces, clearing).hash(&mut h);
    }
    /* Issue #1189 — the small texts over words: the bytes that say them, and
    what they look like as a run of the paragraph. Nothing for a paragraph
    without one. */
    for (word, bytes) in para.guided_words() {
        0x1189_u16.hash(&mut h);
        word.hash(&mut h);
        bytes.hash(&mut h);
        let guide = engine::phonetic_guide::PhoneticGuide::read(bytes);
        for run in guide.iter().flat_map(|g| &g.runs) {
            let own = format_docx::schema::ct_rpr::mark_rpr_style(&run.rpr);
            hash_run(&own, &sctx, &run_base, &mut h);
        }
    }
    h.finish()
}
