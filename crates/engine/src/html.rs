//! Lightweight HTML (de)serialization for styled paragraphs (Backlog #12).
//!
//! The rich clipboard copies a selection out as semantic HTML and pastes
//! HTML back in. [`to_html`] renders `&[Paragraph]`; [`from_html`] parses an
//! HTML string into `Vec<Paragraph>`.
//!
//! [`from_html`] is a hand-rolled tag tokenizer driving a **style stack** —
//! no `html5ever` / `scraper` dependency, so the engine crate stays
//! dependency-free and the WASM artifact small. It is deliberately lenient:
//! unknown tags are ignored, unclosed tags are tolerated (a close pops down
//! to the nearest matching open, or nothing), and whitespace is collapsed the
//! way a browser would. That is enough for our own `to_html` output and for
//! the well-formed HTML Google Docs / Word place on the clipboard.

use crate::{
    Block, BorderStroke, BorderStyle, CellBorders, CellProperties, FontFamily, InlineKind,
    InlineObject, ParaProperties, Paragraph, RowProperties, SpanStyle, StyleRun, Table, TableCell,
    TableProperties, TableRow, TextDirection,
};

/// `<w:sz>` is in eighths of a point. CSS borders are typed in CSS px;
/// at 96 DPI, 1 pt = 4/3 CSS px → 1 eighth-pt = 1/6 CSS px. Round-trip
/// boundary: an OOXML stroke of size 4 eighth-pt (= 0.5 pt) emits as
/// `0.67px` and re-parses to ~4 eighth-pt (rounded to nearest integer).
fn eighth_pt_to_css_px(eighth_pt: u16) -> f32 {
    (eighth_pt as f32) / 6.0
}

/// Issue #503 (residue): a pasted CSS width is clamped into Word's
/// 1/4 pt ..= 6 pt (`engine::border_bounds`) - `0` would round-trip as
/// "no border", and `border: 1e30px solid` is not a line Word can draw.
/// `px` is finite (the caller drops a `NaN` / `inf` token).
fn css_px_to_eighth_pt(px: f32) -> u16 {
    let eighths = (px * 6.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
    crate::clamp_border_eighth_pt(&BorderStyle::Single, eighths)
}

/// CSS `border-style` token for an OOXML border style.
fn border_css_style(style: &BorderStyle) -> &'static str {
    match style {
        BorderStyle::Single => "solid",
        BorderStyle::Double => "double",
        BorderStyle::Dotted => "dotted",
        BorderStyle::Dashed => "dashed",
        BorderStyle::None => "none",
        BorderStyle::Other(_) => "solid",
    }
}

fn border_style_from_css(token: &str) -> BorderStyle {
    match token.trim().to_ascii_lowercase().as_str() {
        "solid" => BorderStyle::Single,
        "double" => BorderStyle::Double,
        "dotted" => BorderStyle::Dotted,
        "dashed" => BorderStyle::Dashed,
        "none" | "hidden" => BorderStyle::None,
        other => BorderStyle::Other(other.to_string()),
    }
}

/* ---- font family <-> CSS name ------------------------------------------ */

fn family_name(f: &FontFamily) -> &str {
    f.display_name()
}

fn family_from_name(s: &str) -> Option<FontFamily> {
    /* Accept the CSS name, the engine's loaded-font id, and any custom face
    name alike. CSS quoting + padding are syntax, not part of the family name,
    so strip them here before delegating — `from_display_name` stores its input
    verbatim (it must, for the docx reader's byte-identity), so the caller owns
    CSS normalization. An empty token yields `None` so `find_map` falls through
    to the next family in a comma list. */
    let cleaned = s.trim().trim_matches(['"', '\'']).trim();
    FontFamily::from_display_name(cleaned)
}

/* ---- colour helpers ---------------------------------------------------- */

fn color_to_hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Parse a CSS colour: `#rgb`, `#rrggbb`, or `rgb()/rgba()`. Alpha is forced
/// opaque — the document model paints solid colours.
fn parse_css_color(v: &str) -> Option<[u8; 4]> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        let h = hex.trim();
        /* Issue #592 (audit sibling) - `h.len()` counts BYTES and the digits
        below are sliced by byte index, so a multi-byte character would put
        a slice inside a scalar (`#` + e-acute + `a` is three bytes). A hex
        colour is ASCII; anything else is not a colour. */
        if !h.is_ascii() {
            return None;
        }
        if h.len() == 3 {
            let d = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok();
            let (r, g, b) = (d(0)?, d(1)?, d(2)?);
            return Some([r * 17, g * 17, b * 17, 255]);
        }
        if h.len() == 6 {
            let d = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
            return Some([d(0)?, d(2)?, d(4)?, 255]);
        }
        return None;
    }
    if let Some(inner) = v.strip_prefix("rgb").and_then(|s| {
        s.trim_start_matches('a')
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')
    }) {
        let mut it = inner.split(',').map(|n| n.trim().parse::<f32>().ok());
        let r = it.next()??;
        let g = it.next()??;
        let b = it.next()??;
        let q = |f: f32| f.clamp(0.0, 255.0).round() as u8;
        return Some([q(r), q(g), q(b), 255]);
    }
    None
}

/* ======================================================================= */
/* Serialization — Paragraph -> HTML                                       */
/* ======================================================================= */

fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

/// `style="..."` declarations for the non-flag attributes, or `None` when the
/// run carries colour/background/family/size that all sit at their defaults.
fn style_attr(s: &SpanStyle) -> Option<String> {
    let mut css = String::new();
    if let Some(c) = s.color {
        css.push_str(&format!("color:{};", color_to_hex(c)));
    }
    if let Some(c) = s.bg_color {
        css.push_str(&format!("background-color:{};", color_to_hex(c)));
    }
    if let Some(f) = &s.font_family {
        match f {
            /* Seed faces have known, CSS-safe names — emit bare. */
            FontFamily::Amiri | FontFamily::LiberationSans | FontFamily::NotoNaskhArabic => {
                css.push_str(&format!("font-family:{};", family_name(f)));
            }
            /* Issue #23 — a Custom face's display is an arbitrary author string;
            quote + escape attribute-significant chars so it can't break out of
            the `style="..."` attribute. */
            FontFamily::Custom { .. } => {
                css.push_str("font-family:\"");
                for c in family_name(f).chars() {
                    match c {
                        '&' => css.push_str("&amp;"),
                        '<' => css.push_str("&lt;"),
                        '>' => css.push_str("&gt;"),
                        '"' => css.push_str("&quot;"),
                        _ => css.push(c),
                    }
                }
                css.push_str("\";");
            }
        }
    }
    if let Some(px) = s.font_size {
        css.push_str(&format!("font-size:{px}px;"));
    }
    if css.is_empty() { None } else { Some(css) }
}

/// Emit one styled run: a `<span style>` wrapper for colour/family/size, then
/// nested `<b>/<i>/<u>/<s>` for the flags.
fn emit_run(text: &str, s: &SpanStyle, out: &mut String) {
    let span = style_attr(s);
    if let Some(css) = &span {
        out.push_str("<span style=\"");
        out.push_str(css);
        out.push_str("\">");
    }
    let flags: [(bool, &str); 4] = [
        (s.bold == Some(true), "b"),
        (s.italic == Some(true), "i"),
        (
            s.underline.is_some_and(crate::UnderlineStyle::is_visible),
            "u",
        ),
        (s.strike == Some(true), "s"),
    ];
    for (on, tag) in flags {
        if on {
            out.push('<');
            out.push_str(tag);
            out.push('>');
        }
    }
    escape_into(text, out);
    for (on, tag) in flags.iter().rev() {
        if *on {
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    }
    if span.is_some() {
        out.push_str("</span>");
    }
}

/// EMU → CSS px (1 EMU = 1/914400 in; CSS px = 1/96 in → 1 EMU =
/// 96/914400 CSS px = 1/9525 CSS px). Round to nearest integer for
/// readable HTML; `data-*-emu` attributes carry the exact value for
/// lossless engine round-trip.
fn emu_to_css_px(emu: i64) -> i64 {
    (emu + 4762) / 9525
}

fn css_px_to_emu(px: i64) -> i64 {
    px.saturating_mul(9525)
}

/// Emit a `<p>` paragraph with inline-image anchor support. Inline
/// objects at byte offset `at` interrupt the text walk: the segment up
/// to `at` emits with its current style; the object emits as an
/// `<img>` (or footnote ref marker); the walk resumes from the
/// OBJECT REPLACEMENT CHARACTER's end.
fn emit_paragraph(p: &Paragraph, out: &mut String) {
    out.push_str("<p>");
    let len = p.text.len();
    let mut cursor = 0usize;
    /* Index inline_objects by byte offset for the walk. Sorted by `at`
    per the engine invariant. */
    let mut next_obj_idx = 0;
    for run in &p.spans {
        let (rs, re) = (run.start as usize, run.end as usize);
        if rs > cursor {
            emit_styled_text_with_objects(
                p,
                &mut next_obj_idx,
                cursor,
                rs,
                &SpanStyle::default(),
                out,
            );
        }
        if re > rs {
            emit_styled_text_with_objects(p, &mut next_obj_idx, rs, re, &run.style, out);
        }
        cursor = re;
    }
    if cursor < len {
        emit_styled_text_with_objects(
            p,
            &mut next_obj_idx,
            cursor,
            len,
            &SpanStyle::default(),
            out,
        );
    }
    out.push_str("</p>");
}

/// Walk `text[lo..hi]` segment by inline-object anchor. Each anchor
/// found in the range splits the text emit at `obj.at` and emits the
/// inline object inline (currently only `<img>` for `InlineKind::Image`).
fn emit_styled_text_with_objects(
    p: &Paragraph,
    next_obj_idx: &mut usize,
    lo: usize,
    hi: usize,
    style: &SpanStyle,
    out: &mut String,
) {
    let mut start = lo;
    while *next_obj_idx < p.inline_objects.len() {
        let obj = &p.inline_objects[*next_obj_idx];
        let at = obj.at as usize;
        if at < start {
            *next_obj_idx += 1;
            continue;
        }
        if at >= hi {
            break;
        }
        if at > start {
            emit_run(&p.text[start..at], style, out);
        }
        emit_inline_object(obj, out);
        /* Skip the OBJECT REPLACEMENT CHARACTER (U+FFFC, 3 UTF-8 bytes). */
        let after = at.saturating_add(3).min(hi);
        start = after;
        *next_obj_idx += 1;
    }
    if start < hi {
        emit_run(&p.text[start..hi], style, out);
    }
}

fn emit_inline_object(obj: &InlineObject, out: &mut String) {
    match &obj.kind {
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
        } => {
            let w_px = emu_to_css_px(*width_emu);
            let h_px = emu_to_css_px(*height_emu);
            // `data-rel-id` lets the engine resolve the image back to
            // its word/media archive blob on same-document paste — the
            // rich HTML keeps the document-local pointer. The data-emu
            // attributes carry the exact OOXML extents so the engine
            // round-trips lossless without depending on the px↔EMU
            // rounding. `src` is empty for now (data URI emission ships
            // in a follow-up); the attributes are enough for engine
            // round-trip.
            out.push_str("<img src=\"\" data-rel-id=\"");
            escape_into(rel_id, out);
            /* Issue #188 — `rel_id` is part-scoped; the media key is what
            the pasted copy paints from. */
            if let Some(key) = media_key {
                out.push_str("\" data-media-key=\"");
                escape_into(key, out);
            }
            out.push_str(&format!(
                "\" data-width-emu=\"{width_emu}\" data-height-emu=\"{height_emu}\" width=\"{w_px}\" height=\"{h_px}\"/>"
            ));
        }
        InlineKind::FootnoteRef { id, .. } | InlineKind::EndnoteRef { id, .. } => {
            /* Note references render as a superscript marker in the
            HTML payload. The displayed number is a document-order
            derivation (`DocumentTree::note_markers`) the clipboard
            slice cannot see, so the OOXML id stands in — Word's ids run
            1, 2, 3… in reference order, so the two usually agree. Not
            yet a paste target (issue #80 keeps note authoring on the
            `InsertFootnote` / `InsertEndnote` command path). */
            let kind = if matches!(obj.kind, InlineKind::FootnoteRef { .. }) {
                "footnote"
            } else {
                "endnote"
            };
            out.push_str(&format!(
                "<sup data-nge-note=\"{kind}\" data-nge-note-id=\"{id}\">{id}</sup>"
            ));
        }
        InlineKind::NoteSelfRef { .. } => {
            /* The self-mark inside a note body carries no number of its
            own on the clipboard. */
        }
        InlineKind::TextBox { story, .. } => {
            /* Issue #83 — a text box copies as its story text in an
            inline-block frame (not a paste target: text boxes are
            authored through `InsertTextBox`). */
            out.push_str("<span data-nge-text-box=\"1\">");
            for (i, b) in story.body.iter().enumerate() {
                if let crate::Block::Paragraph(sp) = b {
                    if i > 0 {
                        out.push_str("<br/>");
                    }
                    escape_into(&sp.text.replace('\u{FFFC}', ""), out);
                }
            }
            out.push_str("</span>");
        }
        InlineKind::Symbol { font, char } => {
            /* Issue #357 — a symbol copies as its Unicode equivalent (a
            paste reads the character); the source font and code ride
            along as data attributes. */
            out.push_str("<span data-nge-sym-font=\"");
            escape_into(font, out);
            out.push_str("\" data-nge-sym-char=\"");
            escape_into(char, out);
            out.push_str("\">");
            escape_into(
                &crate::run_content::symbol_char(font, char).to_string(),
                out,
            );
            out.push_str("</span>");
        }
        /* Issue #357 — a positional tab copies as a tab. */
        InlineKind::PositionalTab { .. } => out.push('\t'),
    }
}

/// Render styled paragraphs as semantic HTML — one `<p>` per paragraph.
pub fn to_html(paras: &[Paragraph]) -> String {
    let mut out = String::new();
    for p in paras {
        emit_paragraph(p, &mut out);
    }
    out
}

/// CSS declarations for a cell's shading + per-edge borders. Returns
/// `None` when the cell carries no styling (avoid an empty `style=""`).
fn cell_style_attr(props: &CellProperties) -> Option<String> {
    let mut css = String::new();
    if let Some(shade) = props.shading {
        /* OOXML alpha is opaque-ish; CSS treats `background-color`
        without alpha as opaque. Hex form is the most readable. */
        css.push_str(&format!("background-color:{};", color_to_hex(shade)));
    }
    if let Some(borders) = &props.borders {
        for (edge, side) in [
            (&borders.top, "top"),
            (&borders.left, "left"),
            (&borders.bottom, "bottom"),
            (&borders.right, "right"),
        ] {
            if let Some(stroke) = edge {
                let style = border_css_style(&stroke.style);
                if matches!(style, "none") {
                    /* `border-X: none` is the engine's source of truth
                    for "this edge is off"; emit it. */
                    css.push_str(&format!("border-{side}:none;"));
                    continue;
                }
                let px = eighth_pt_to_css_px(stroke.size_eighth_pt);
                let color = stroke
                    .color
                    .map(color_to_hex)
                    .unwrap_or_else(|| "#000000".to_string());
                css.push_str(&format!("border-{side}:{px}px {style} {color};"));
            }
        }
    }
    if css.is_empty() { None } else { Some(css) }
}

fn emit_table(t: &Table, out: &mut String) {
    /* Outer style: collapse borders so cell borders abut without
    doubling. Word's default. */
    out.push_str("<table style=\"border-collapse:collapse;\">");
    for row in &t.rows {
        out.push_str("<tr>");
        for cell in &row.cells {
            if cell.props.v_merge == crate::VMergeRole::Continue {
                /* Continue cells are not emitted; the visual span is
                owned by the Restart cell. Skipping them keeps the HTML
                table rectangular without a `rowspan` (Phase 5 PR 3
                tracks merges via VMerge, not via OOXML rowSpan). */
                continue;
            }
            out.push_str("<td");
            if let Some(css) = cell_style_attr(&cell.props) {
                out.push_str(" style=\"");
                out.push_str(&css);
                out.push('"');
            }
            out.push('>');
            for inner in &cell.blocks {
                match inner {
                    Block::Paragraph(p) => emit_paragraph(p, out),
                    Block::Table(nested) => emit_table(nested, out),
                }
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
}

/// Render a block sequence as semantic HTML — paragraphs become `<p>`,
/// tables become `<table>` with inline CSS for shading + borders so
/// the engine round-trips cell styling losslessly through the
/// clipboard. Inline images emit as `<img data-rel-id=... width=H
/// height=W>` for same-document round-trip; `data-width-emu` /
/// `data-height-emu` carry the exact OOXML extents.
pub fn to_html_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        match b {
            Block::Paragraph(p) => emit_paragraph(p, &mut out),
            Block::Table(t) => emit_table(t, &mut out),
        }
    }
    out
}

/* ======================================================================= */
/* Parsing — HTML -> Paragraph                                             */
/* ======================================================================= */

/// U+00A0 NO-BREAK SPACE — what `&nbsp;` decodes to (issue #599).
const NBSP: char = '\u{00A0}';

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        /* Issue #592 - the entity's `;` must sit within the first 12 BYTES.
        Search the bytes, never `rest[..12]`: a byte index is not a char
        boundary when a multi-byte letter straddles it (`R&amp;` followed by
        Arabic text), and slicing there panics. `;` is ASCII, so `semi`
        itself is on a boundary and so is `&rest[1..semi]` below. */
        let Some(semi) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            /* Issue #599 - the NO-BREAK SPACE, never an ASCII space:
            `collapse_ws` (ASCII whitespace only) must leave it alone, so
            Word's `&nbsp;` indentation runs and a browser's `a&nbsp;&nbsp;b`
            keep every one, and layout will not break a line at it. The
            numeric spellings (`&#160;`, `&#xA0;`) already decoded to it. */
            "nbsp" => Some(NBSP),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Collapse every run of ASCII whitespace to a single space — the browser
/// rule for non-`<pre>` content; keeps pasted HTML indentation out of the text.
/// Only ASCII whitespace: U+00A0 (`&nbsp;`) and every other Unicode space
/// are content, never collapsed (issue #599).
fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if c.is_ascii_whitespace() {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// Value of attribute `name` in a start-tag body (`span style="..."`),
/// quoted with `"` or `'`, or unquoted (`p dir=RTL` — Word's clipboard
/// HTML), in which case it runs to the next whitespace.
fn extract_attr(body: &str, name: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(name) {
        let at = from + rel;
        let after = at + name.len();
        let pre_ok = at == 0 || body.as_bytes()[at - 1].is_ascii_whitespace();
        let eq = body[after..].trim_start();
        if pre_ok && eq.starts_with('=') {
            let v = eq[1..].trim_start();
            let quote = v.chars().next()?;
            if quote == '"' || quote == '\'' {
                let end = v[1..].find(quote)?;
                return Some(v[1..1 + end].to_string());
            }
            let end = v.find(|c: char| c.is_ascii_whitespace()).unwrap_or(v.len());
            if end > 0 {
                return Some(v[..end].to_string());
            }
        }
        from = after;
    }
    None
}

/// Parse a CSS `style` attribute into the style fields it sets.
fn parse_inline_style(css: &str) -> SpanStyle {
    let mut s = SpanStyle::default();
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        match k.as_str() {
            "color" => s.color = parse_css_color(v),
            "background-color" | "background" => s.bg_color = parse_css_color(v),
            "font-family" => {
                s.font_family = v.split(',').find_map(family_from_name);
            }
            "font-weight" => {
                let bold = v.eq_ignore_ascii_case("bold")
                    || v.parse::<u32>().map(|n| n >= 600).unwrap_or(false);
                if bold {
                    s.bold = Some(true);
                }
            }
            "font-style"
                if v.eq_ignore_ascii_case("italic") || v.eq_ignore_ascii_case("oblique") =>
            {
                s.italic = Some(true);
            }
            "text-decoration" | "text-decoration-line" => {
                if v.contains("underline") {
                    s.underline = Some(crate::UnderlineStyle::Single);
                }
                if v.contains("line-through") {
                    s.strike = Some(true);
                }
            }
            "font-size" => {
                /* Issue #501 - a pasted size is clamped into Word's
                1..=1638 pt (`MAX_FONT_SIZE_PT`), and a non-finite one
                (`f32::from_str` takes `NaN` / `inf`) is no size at all. */
                if let Some(px) = v
                    .strip_suffix("px")
                    .and_then(|n| n.trim().parse::<f32>().ok())
                    .filter(|px| px.is_finite())
                {
                    s.font_size = Some(crate::clamp_font_size_pt(px));
                }
            }
            _ => {}
        }
    }
    s
}

/// The style a styling tag contributes, or `None` when the tag carries no
/// style (so the caller knows not to stack it).
fn tag_style(name: &str, body: &str) -> Option<SpanStyle> {
    let mut s = SpanStyle::default();
    match name {
        "b" | "strong" => s.bold = Some(true),
        "i" | "em" => s.italic = Some(true),
        "u" | "ins" => s.underline = Some(crate::UnderlineStyle::Single),
        "s" | "strike" | "del" => s.strike = Some(true),
        "span" | "font" => {
            if let Some(css) = extract_attr(body, "style") {
                s = parse_inline_style(&css);
            }
            if let Some(c) = extract_attr(body, "color").and_then(|c| parse_css_color(&c)) {
                s.color = Some(c);
            }
        }
        _ => return None,
    }
    /* Issue #359 — CSS has no per-script slot: pasted formatting applies
    to Latin and complex-script text alike. */
    Some(s.with_cs_twins())
}

const VOID_TAGS: [&str; 6] = ["br", "hr", "img", "meta", "link", "input"];

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div" | "br" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "tr"
    )
}

/// Issue #339 — elements whose content is never document text: metadata
/// and raw-text elements. A whole `.html` file carries a `<head>` (title,
/// `<style>` sheets — Word's clipboard HTML too), so its text must not leak
/// into paragraphs.
const SKIPPED_ELEMENTS: [&str; 7] = [
    "head", "script", "style", "title", "template", "noscript", "xml",
];

/// Issue #339 — block containers whose `dir` attribute (or CSS
/// `direction`) sets the base direction of the paragraphs inside them.
/// Inline elements (`<span dir>`) never decide a paragraph's direction.
fn is_dir_container(name: &str) -> bool {
    is_block(name)
        || matches!(
            name,
            "html"
                | "body"
                | "section"
                | "article"
                | "main"
                | "header"
                | "footer"
                | "aside"
                | "nav"
                | "ul"
                | "ol"
                | "dl"
                | "dd"
                | "dt"
                | "td"
                | "th"
                | "figure"
                | "figcaption"
                | "address"
                | "pre"
        )
}

/// The base direction a start tag declares: `dir="rtl|ltr"` (any case),
/// else a CSS `direction: rtl|ltr` declaration. `Some(None)` is an explicit
/// `dir="auto"` (first-strong); `None` declares nothing.
fn declared_direction(body: &str) -> Option<Option<TextDirection>> {
    let parse = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
        "rtl" => Some(Some(TextDirection::Rtl)),
        "ltr" => Some(Some(TextDirection::Ltr)),
        "auto" => Some(None),
        _ => None,
    };
    if let Some(dir) = extract_attr(body, "dir").and_then(|v| parse(&v)) {
        return Some(dir);
    }
    let css = extract_attr(body, "style")?;
    css.split(';').find_map(|decl| {
        let (k, v) = decl.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("direction") {
            parse(v)
        } else {
            None
        }
    })
}

/// One open block container that declared a direction.
struct DirFrame {
    tag: String,
    dir: Option<TextDirection>,
}

/// Bake the current paragraph, stamping the innermost declared direction
/// as an explicit, DIRECT paragraph direction (so `ApplyStyle` keeps it —
/// issue #218 — and the `.docx` writer emits `<w:bidi>`).
fn finish_paragraph(cur: &mut ParaBuilder, dirs: &[DirFrame]) -> Option<Paragraph> {
    let mut p = cur.finish()?;
    if let Some(d) = dirs.last().and_then(|f| f.dir) {
        p.props.direction = Some(d);
        p.direct_overrides.direction = Some(d);
    }
    Some(p)
}

/// Byte index just past the first case-insensitive `</name ...>` at or
/// after `from`, or `None` when the element is never closed.
fn skip_past_close(html: &str, from: usize, name: &str) -> Option<usize> {
    let lower = html[from..].to_ascii_lowercase();
    let needle = format!("</{name}");
    let at = lower.find(&needle)?;
    let gt = lower[at..].find('>')?;
    Some(from + at + gt + 1)
}

/// Object replacement character used as the anchor byte for an inline
/// object inside a paragraph's `text`. Mirrors `engine::OBJECT_REPLACE`.
const OBJECT_REPLACE: char = '\u{FFFC}';

/// Parse an `<img>` body's attributes into an `InlineObject` carrying
/// the image's archive rel-id (via `data-rel-id`) and EMU extents (via
/// `data-width-emu` / `data-height-emu`, else inferred from `width` /
/// `height` CSS px). Returns `None` when no rel-id is present — an
/// inline image without an archive target can't round-trip through the
/// paragraph's `inline_objects` list.
fn parse_img(body: &str) -> Option<InlineObject> {
    let rel_id = extract_attr(body, "data-rel-id")?;
    /* EMU is the engine's canonical extent unit; the px-derived
    fallback covers HTML pasted from other editors that emit only
    `width` / `height`. */
    let width_emu = extract_attr(body, "data-width-emu")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .or_else(|| {
            extract_attr(body, "width")
                .and_then(|s| s.trim().trim_end_matches("px").parse::<i64>().ok())
                .map(css_px_to_emu)
        })
        .unwrap_or(0)
        /* Issue #459 - pasted markup is as untrusted as a command: an
        extent past Word's 22 in (or negative) never reaches layout. */
        .clamp(0, crate::MAX_DRAWING_EMU);
    let height_emu = extract_attr(body, "data-height-emu")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .or_else(|| {
            extract_attr(body, "height")
                .and_then(|s| s.trim().trim_end_matches("px").parse::<i64>().ok())
                .map(css_px_to_emu)
        })
        .unwrap_or(0)
        .clamp(0, crate::MAX_DRAWING_EMU);
    Some(InlineObject {
        /* `at` is filled in by the caller once the paragraph's running
        text length is known. */
        at: 0,
        kind: InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key: extract_attr(body, "data-media-key"),
        },
        anchor: None,
        source_xml: None,
    })
}

/// Parse one CSS `border-X: Wpx STYLE COLOR;` shorthand into a
/// `BorderStroke`. Lenient: missing tokens default; `none` style returns
/// `None` (caller represents "no border" by absence on `CellBorders`).
fn parse_border_shorthand(v: &str) -> Option<BorderStroke> {
    let parts: Vec<&str> = v.split_ascii_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    let mut size_eighth_pt: Option<u16> = None;
    let mut style: Option<BorderStyle> = None;
    let mut color: Option<[u8; 4]> = None;
    for tok in parts {
        if let Some(num) = tok
            .strip_suffix("px")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|n| n.is_finite())
        {
            size_eighth_pt = Some(css_px_to_eighth_pt(num));
        } else if let Some(c) = parse_css_color(tok) {
            color = Some(c);
        } else {
            style = Some(border_style_from_css(tok));
        }
    }
    let style = style.unwrap_or(BorderStyle::Single);
    if matches!(style, BorderStyle::None) {
        return None;
    }
    Some(BorderStroke {
        style,
        size_eighth_pt: size_eighth_pt.unwrap_or(4),
        color,
        ..Default::default()
    })
}

/// Parse a `<td>`'s `style` attribute into `CellProperties` (shading +
/// per-edge borders). The pure-text fields are left at their defaults;
/// `grid_span`, `v_merge`, `v_align`, `width` aren't expressible in
/// inline CSS without bespoke `data-*` extensions.
fn parse_cell_style(css: &str) -> CellProperties {
    let mut props = CellProperties::default();
    let mut borders = CellBorders::default();
    let mut any_border = false;
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        match k.as_str() {
            "background-color" | "background" => {
                if let Some(c) = parse_css_color(v) {
                    props.shading = Some(c);
                }
            }
            "border-top" => {
                borders.top = parse_border_shorthand(v);
                any_border = true;
            }
            "border-left" => {
                borders.left = parse_border_shorthand(v);
                any_border = true;
            }
            "border-bottom" => {
                borders.bottom = parse_border_shorthand(v);
                any_border = true;
            }
            "border-right" => {
                borders.right = parse_border_shorthand(v);
                any_border = true;
            }
            "border" => {
                /* CSS `border` shorthand applies to all four edges. */
                let stroke = parse_border_shorthand(v);
                borders.top = stroke.clone();
                borders.left = stroke.clone();
                borders.bottom = stroke.clone();
                borders.right = stroke;
                any_border = true;
            }
            _ => {}
        }
    }
    if any_border {
        props.borders = Some(borders);
    }
    props
}

/// Find the first `<name` opening tag in `s` (ASCII case-insensitive; the
/// name must end at `>`, `/`, whitespace or the end of `s`), returning its
/// start byte index or `None`. Issue #374 / #378 — scans `s` in place: it
/// used to lowercase the WHOLE rest of the input on every call, and the
/// table scanners call it once per tag, so a paste of N nested tables cost
/// O(N x input).
fn find_open_tag(s: &str, name: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while let Some(rel) = bytes.get(i..)?.iter().position(|&b| b == b'<') {
        let at = i + rel;
        if tag_name_at(bytes, at + 1, name.as_bytes()) {
            return Some(at);
        }
        i = at + 1;
    }
    None
}

/// `true` when `bytes[at..]` spells the tag name `name` (ASCII
/// case-insensitive) and the name ends right after it: at `>`, `/`,
/// whitespace or the end of the input (`<tablex` is no `<table`).
fn tag_name_at(bytes: &[u8], at: usize, name: &[u8]) -> bool {
    let Some(candidate) = at
        .checked_add(name.len())
        .and_then(|end| bytes.get(at..end))
    else {
        return false;
    };
    candidate.eq_ignore_ascii_case(name)
        && match bytes.get(at + name.len()) {
            None => true,
            Some(&b) => b == b'>' || b == b'/' || b.is_ascii_whitespace(),
        }
}

/// Locate the matching `</table>` for a `<table>` opening at `from`.
/// Returns `(close_start, after_close)` byte offsets. Tolerates nested
/// tables by counting depth. One forward scan (issue #374 / #378 — it
/// re-searched, and re-lowercased, the rest of the input per tag).
fn find_close_table(s: &str, from: usize) -> Option<(usize, usize)> {
    const CLOSE: &[u8] = b"</table>";
    let bytes = s.as_bytes();
    let mut depth: u32 = 1;
    let mut i = from + "<table".len();
    while let Some(rel) = bytes.get(i..)?.iter().position(|&b| b == b'<') {
        let at = i + rel;
        if tag_name_at(bytes, at + 1, b"table") {
            depth += 1;
            i = at + "<table".len();
        } else if bytes
            .get(at..at + CLOSE.len())
            .is_some_and(|c| c.eq_ignore_ascii_case(CLOSE))
        {
            depth -= 1;
            if depth == 0 {
                return Some((at, at + CLOSE.len()));
            }
            i = at + CLOSE.len();
        } else {
            i = at + 1;
        }
    }
    None
}

/// Carve `<tr>...</tr>` substrings out of a `<table>` body. Tolerant
/// of malformed input: unclosed rows are treated as ending at the
/// table's end.
fn split_rows(table_body: &str) -> Vec<&str> {
    let mut rows: Vec<&str> = Vec::new();
    let lower = table_body.to_ascii_lowercase();
    let mut from = 0;
    while let Some(open_rel) = lower[from..].find("<tr") {
        let open_at = from + open_rel;
        /* Skip to the end of the `<tr ...>` opening tag. */
        let body_start = match table_body[open_at..].find('>') {
            Some(rel) => open_at + rel + 1,
            None => break,
        };
        let close_at = lower[body_start..]
            .find("</tr>")
            .map(|rel| body_start + rel)
            .unwrap_or(table_body.len());
        rows.push(&table_body[body_start..close_at]);
        from = close_at + "</tr>".len().min(table_body.len() - close_at);
    }
    rows
}

/// Split a `<tr>` body into its `<td>` cells. Returns each cell as
/// `(style_attr_value, inner_html)` so the caller can parse styles
/// separately. Tolerant of unclosed cells.
fn split_cells(row_body: &str) -> Vec<(Option<String>, &str)> {
    let mut cells: Vec<(Option<String>, &str)> = Vec::new();
    let lower = row_body.to_ascii_lowercase();
    let mut from = 0;
    while let Some(open_rel) = lower[from..].find("<td") {
        let open_at = from + open_rel;
        let tag_end = match row_body[open_at..].find('>') {
            Some(rel) => open_at + rel,
            None => break,
        };
        let tag_body = &row_body[open_at + 3..tag_end];
        let style = extract_attr(tag_body, "style");
        let body_start = tag_end + 1;
        let close_at = lower[body_start..]
            .find("</td>")
            .map(|rel| body_start + rel)
            .unwrap_or(row_body.len());
        cells.push((style, &row_body[body_start..close_at]));
        from = close_at + "</td>".len().min(row_body.len() - close_at);
    }
    cells
}

/// Parse a `<table>...</table>` substring (excluding the outer tags
/// for inner scan, but accepting the full thing) into a `Table`. `cells`
/// is how many table cells already enclose it (issue #378).
fn parse_table_html(table_str: &str, cells: u32) -> Option<Table> {
    /* Skip past the opening `<table ...>`. */
    let open_end = table_str.find('>')?;
    let body = &table_str[open_end + 1..];
    /* Trim a trailing `</table>` if present. */
    let lower = body.to_ascii_lowercase();
    let inner = match lower.rfind("</table>") {
        Some(at) => &body[..at],
        None => body,
    };
    let mut rows: Vec<TableRow> = Vec::new();
    let mut max_cells: usize = 0;
    for row_inner in split_rows(inner) {
        let mut cells_out: Vec<TableCell> = Vec::new();
        for (style, cell_inner) in split_cells(row_inner) {
            let props = style.as_deref().map(parse_cell_style).unwrap_or_default();
            /* Cell contents — recursive descent: parse nested
            paragraphs (and tables) into Block via `blocks_at`, one cell
            deeper (bounded by the nesting cap, issue #378). */
            let blocks = blocks_at(cell_inner, cells + 1);
            let final_blocks = if blocks.is_empty() {
                vec![Block::Paragraph(Paragraph::default())]
            } else {
                blocks
            };
            cells_out.push(TableCell {
                props,
                blocks: final_blocks,
                source_markup: None,
            });
        }
        if cells_out.is_empty() {
            continue;
        }
        max_cells = max_cells.max(cells_out.len());
        rows.push(TableRow {
            props: RowProperties::default(),
            cells: cells_out,
            source_markup: None,
        });
    }
    if rows.is_empty() {
        return None;
    }
    /* Even column grid — caller can adjust if widths are supplied via
    `data-grid` or `<col>` extensions. Twips per column = A4 content
    width / max_cells (matches `insert_table`'s default). */
    let per_col = (crate::DEFAULT_A4_CONTENT_TWIPS / max_cells.max(1) as i32).max(720);
    let grid = vec![per_col; max_cells];
    Some(Table {
        grid,
        props: TableProperties::default(),
        rows,
        /* Pasted tables are engine-synthesised — no source bytes. */
        dirty: true,
        source_xml: None,
        body_xml: None,
        source_markup: None,
    })
}

/// Parse an HTML string into a `Vec<Block>` — paragraphs and tables
/// preserved as the engine block model. Tables surface their cell
/// shading + borders from inline CSS; nested tables work via recursive
/// descent. Inline images inside paragraphs are not extracted by this
/// path — they are picked up by the inner `from_html`'s `<img>`
/// handling (which fills in `inline_objects` on each Paragraph).
///
/// Issue #378 — the HTML door of the model's nesting bound (`.html` open
/// and HTML paste both come through here): a table whose cells would sit
/// deeper than [`crate::MAX_TABLE_NESTING`] cells is not parsed as a grid —
/// its markup goes through [`from_html`], which keeps the text (one
/// paragraph per `<tr>`) with an explicit stack. The descent therefore
/// recurses at most that many levels whatever the input nests, and the
/// result holds the model invariant.
pub fn from_html_blocks(html: &str) -> Vec<Block> {
    blocks_at(html, 0)
}

/// [`from_html_blocks`] for markup already `cells` table cells deep.
fn blocks_at(html: &str, cells: u32) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        match find_open_tag(rest, "table") {
            Some(idx) => {
                if idx > 0 {
                    for p in from_html(&rest[..idx]) {
                        out.push(Block::Paragraph(p));
                    }
                }
                match find_close_table(rest, idx) {
                    Some((_close_start, after_close)) => {
                        let table_str = &rest[idx..after_close];
                        if cells >= crate::MAX_TABLE_NESTING {
                            /* Its cells would sit past the cap: keep the
                            text, not the grid. */
                            out.extend(from_html(table_str).into_iter().map(Block::Paragraph));
                        } else if let Some(t) = parse_table_html(table_str, cells) {
                            out.push(Block::Table(t));
                        }
                        rest = &rest[after_close..];
                    }
                    None => {
                        /* Unclosed table — fall back to paragraph
                        parsing on the remainder so we don't lose data. */
                        for p in from_html(&rest[idx..]) {
                            out.push(Block::Paragraph(p));
                        }
                        break;
                    }
                }
            }
            None => {
                for p in from_html(rest) {
                    out.push(Block::Paragraph(p));
                }
                break;
            }
        }
    }
    out
}

/// One open styling tag on the parser stack.
struct Frame {
    tag: String,
    style: SpanStyle,
}

/// One emit-event the parser feeds to the paragraph builder. `Text` is
/// styled UTF-8; `Object` is an inline anchor (image, footnote ref).
enum BuilderEvent {
    Text(String, SpanStyle),
    Object(InlineObject),
}

/// Accumulates the events of one paragraph, then bakes them into a
/// `Paragraph` with `inline_objects` set in document order.
#[derive(Default)]
struct ParaBuilder {
    events: Vec<BuilderEvent>,
}

impl ParaBuilder {
    fn push_text(&mut self, text: &str, style: SpanStyle) {
        /* Issue #467 — an entity (`&#1;`) or a raw control character in
        pasted / opened markup must not reach the model: repaired, never
        refused (the user cannot retype a decoded entity). */
        let text = crate::text_input::sanitize_input_text_lossy(text);
        if !text.is_empty() {
            self.events
                .push(BuilderEvent::Text(text.into_owned(), style));
        }
    }

    fn push_object(&mut self, obj: InlineObject) {
        self.events.push(BuilderEvent::Object(obj));
    }

    fn is_empty(&self) -> bool {
        self.events.iter().all(|e| match e {
            /* Issue #599 - inter-tag formatting whitespace is ASCII; a
            paragraph holding only `&nbsp;` is a blank line the author wrote
            (Word's clipboard HTML spells every empty paragraph that way),
            and `str::trim` would drop it as Unicode white space. */
            BuilderEvent::Text(t, _) => {
                t.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty()
            }
            BuilderEvent::Object(_) => false,
        })
    }

    /// Bake into a `Paragraph`, or `None` when the paragraph holds no
    /// text or objects (inter-tag whitespace between block elements).
    fn finish(&mut self) -> Option<Paragraph> {
        if self.events.is_empty() || self.is_empty() {
            self.events.clear();
            return None;
        }
        let mut text = String::new();
        let mut spans: Vec<StyleRun> = Vec::new();
        let mut inline_objects: Vec<InlineObject> = Vec::new();
        for ev in self.events.drain(..) {
            match ev {
                BuilderEvent::Text(chunk, style) => {
                    let start = text.len() as u32;
                    text.push_str(&chunk);
                    let end = text.len() as u32;
                    if style == SpanStyle::default() || start == end {
                        continue;
                    }
                    match spans.last_mut() {
                        Some(last) if last.end == start && last.style == style => last.end = end,
                        _ => spans.push(StyleRun { start, end, style }),
                    }
                }
                BuilderEvent::Object(mut obj) => {
                    /* The anchor byte is the OBJECT REPLACEMENT
                    CHARACTER's start in the running text. */
                    obj.at = text.len() as u32;
                    text.push(OBJECT_REPLACE);
                    inline_objects.push(obj);
                }
            }
        }
        Some(Paragraph {
            text,
            spans,
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            /* HTML paste creates fresh paragraphs; never inherits source. */
            dirty: false,
            source_xml: None,
            inline_objects,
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
            mark_style: None,
        })
    }
}

/// Parse an HTML string into styled paragraphs. Tolerant of unknown and
/// unclosed tags; returns an empty vec when there is no text content.
pub fn from_html(html: &str) -> Vec<Paragraph> {
    let mut paras: Vec<Paragraph> = Vec::new();
    let mut cur = ParaBuilder::default();
    let mut stack: Vec<Frame> = Vec::new();
    /* Issue #339 — open block containers that declared a direction. */
    let mut dirs: Vec<DirFrame> = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;

    /* Resolved style = every stacked frame's style merged bottom-to-top. */
    let resolved = |stack: &[Frame]| -> SpanStyle {
        stack.iter().fold(SpanStyle::default(), |acc, f| {
            acc.merged_with(f.style.clone())
        })
    };

    while i < bytes.len() {
        if bytes[i] == b'<' {
            /* Issue #339 — a comment runs to `-->`, not to the first `>`
            (Word's conditional comments carry `>` inside). */
            if html[i..].starts_with("<!--") {
                match html[i + 4..].find("-->") {
                    Some(end) => {
                        i += 4 + end + 3;
                        continue;
                    }
                    None => break,
                }
            }
            let Some(close_rel) = html[i..].find('>') else {
                break;
            };
            let raw = &html[i + 1..i + close_rel];
            i += close_rel + 1;

            /* Skip CDATA / doctype / processing instructions. */
            if raw.starts_with('!') || raw.starts_with('?') {
                continue;
            }
            let is_end = raw.starts_with('/');
            let tag_body = raw.trim_start_matches('/').trim().trim_end_matches('/');
            let name = tag_body
                .split([' ', '\t', '\n', '\r'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }

            if is_end {
                if is_block(&name) {
                    if let Some(p) = finish_paragraph(&mut cur, &dirs) {
                        paras.push(p);
                    }
                }
                /* Pop down to the nearest matching open frame, if any. */
                if let Some(pos) = stack.iter().rposition(|f| f.tag == name) {
                    stack.truncate(pos);
                }
                if let Some(pos) = dirs.iter().rposition(|f| f.tag == name) {
                    /* A container closing ends its paragraph even when it
                    is not a paragraph-breaking block itself (`</body>`). */
                    if let Some(p) = finish_paragraph(&mut cur, &dirs) {
                        paras.push(p);
                    }
                    dirs.truncate(pos);
                }
            } else {
                if SKIPPED_ELEMENTS.contains(&name.as_str()) && !raw.ends_with('/') {
                    match skip_past_close(html, i, &name) {
                        Some(next) => {
                            i = next;
                            continue;
                        }
                        None => break,
                    }
                }
                if is_block(&name) {
                    if let Some(p) = finish_paragraph(&mut cur, &dirs) {
                        paras.push(p);
                    }
                }
                if name == "img" {
                    if let Some(obj) = parse_img(tag_body) {
                        cur.push_object(obj);
                    }
                    continue;
                }
                if VOID_TAGS.contains(&name.as_str()) {
                    continue;
                }
                if is_dir_container(&name)
                    && !raw.ends_with('/')
                    && let Some(dir) = declared_direction(tag_body)
                {
                    /* The new container's content starts a fresh
                    paragraph under its own direction. */
                    if let Some(p) = finish_paragraph(&mut cur, &dirs) {
                        paras.push(p);
                    }
                    dirs.push(DirFrame {
                        tag: name.clone(),
                        dir,
                    });
                }
                if let Some(style) = tag_style(&name, tag_body) {
                    stack.push(Frame { tag: name, style });
                }
            }
        } else {
            let Some(next_rel) = html[i..].find('<') else {
                let chunk = collapse_ws(&decode_entities(&html[i..]));
                cur.push_text(&chunk, resolved(&stack));
                break;
            };
            let chunk = collapse_ws(&decode_entities(&html[i..i + next_rel]));
            cur.push_text(&chunk, resolved(&stack));
            i += next_rel;
        }
    }
    if let Some(p) = finish_paragraph(&mut cur, &dirs) {
        paras.push(p);
    }
    paras
}

/// Issue #339 — a whole HTML document parsed for `OpenDocument`.
pub struct HtmlDocument {
    /// The body's paragraphs and tables ([`from_html_blocks`]), with every
    /// paragraph that declared no direction of its own given the
    /// document-level one (below).
    pub blocks: Vec<Block>,
    /// The base direction `<body dir>` (else `<html dir>`) declares;
    /// `None` when neither does (or says `auto`).
    pub direction: Option<TextDirection>,
}

/// Issue #339 — parse a complete `.html` file: the `<body>` content when
/// there is one (`<head>` metadata never becomes text either way), through
/// the same parser the rich paste uses — paragraphs, tables, inline
/// styles, `dir` / CSS `direction` on block containers. A document-level
/// `dir` on `<body>` / `<html>` is inherited by every paragraph (table
/// cells included) that declares none itself; an explicit `dir="auto"`
/// paragraph inside an RTL body is indistinguishable from an undeclared
/// one here and inherits too.
pub fn from_html_document(html: &str) -> HtmlDocument {
    let tag_dir = |name: &str| -> Option<TextDirection> {
        let at = find_open_tag(html, name)?;
        let end = html[at..].find('>')?;
        declared_direction(&html[at + 1..at + end]).flatten()
    };
    let direction = tag_dir("body").or_else(|| tag_dir("html"));
    let body = match find_open_tag(html, "body") {
        Some(at) => {
            let start = html[at..].find('>').map_or(html.len(), |gt| at + gt + 1);
            let lower = html[start..].to_ascii_lowercase();
            let end = lower.rfind("</body").map_or(html.len(), |e| start + e);
            &html[start..end]
        }
        None => html,
    };
    let mut blocks = from_html_blocks(body);
    if let Some(d) = direction {
        for b in &mut blocks {
            inherit_direction(b, d);
        }
    }
    HtmlDocument { blocks, direction }
}

/// Give every paragraph in `block` (recursively through table cells) that
/// has no direction of its own the inherited `dir`, as a direct override.
fn inherit_direction(block: &mut Block, dir: TextDirection) {
    match block {
        Block::Paragraph(p) => {
            if p.props.direction.is_none() {
                p.props.direction = Some(dir);
                p.direct_overrides.direction = Some(dir);
            }
        }
        Block::Table(t) => {
            for row in &mut t.rows {
                for cell in &mut row.cells {
                    for b in &mut cell.blocks {
                        inherit_direction(b, dir);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> [u8; 4] {
        [255, 0, 0, 255]
    }

    #[test]
    fn to_html_plain_paragraph() {
        let p = Paragraph {
            text: "hello".into(),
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
            mark_style: None,
        };
        assert_eq!(to_html(&[p]), "<p>hello</p>");
    }

    #[test]
    fn to_html_escapes_text() {
        let p = Paragraph {
            text: "a < b & c".into(),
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
            mark_style: None,
        };
        assert_eq!(to_html(&[p]), "<p>a &lt; b &amp; c</p>");
    }

    #[test]
    fn to_html_emits_bold_and_colour() {
        let p = Paragraph {
            text: "xy".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 2,
                style: SpanStyle {
                    bold: Some(true),
                    color: Some(red()),
                    ..Default::default()
                },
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
            mark_style: None,
        };
        assert_eq!(
            to_html(&[p]),
            "<p><span style=\"color:#ff0000;\"><b>xy</b></span></p>"
        );
    }

    #[test]
    fn from_html_round_trips_our_own_output() {
        let original = vec![Paragraph {
            text: "bold red".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 4,
                style: SpanStyle {
                    bold: Some(true),
                    color: Some(red()),
                    ..Default::default()
                },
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
            mark_style: None,
        }];
        let parsed = from_html(&to_html(&original));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "bold red");
        assert_eq!(parsed[0].spans.len(), 1);
        assert_eq!(parsed[0].spans[0].start, 0);
        assert_eq!(parsed[0].spans[0].end, 4);
        assert_eq!(parsed[0].spans[0].style.bold, Some(true));
        assert_eq!(parsed[0].spans[0].style.color, Some(red()));
    }

    #[test]
    fn from_html_two_paragraphs() {
        let parsed = from_html("<p>one</p>\n  <p>two</p>");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].text, "one");
        assert_eq!(parsed[1].text, "two");
    }

    #[test]
    fn from_html_nested_and_italic_em() {
        let parsed = from_html("<p><b>a<em>b</em></b>c</p>");
        assert_eq!(parsed[0].text, "abc");
        assert_eq!(parsed[0].style_at(0).bold, Some(true));
        assert_eq!(parsed[0].style_at(1).bold, Some(true));
        assert_eq!(parsed[0].style_at(1).italic, Some(true));
        assert_eq!(parsed[0].style_at(2), SpanStyle::default());
    }

    #[test]
    fn from_html_tolerates_unknown_and_wrapper_tags() {
        let parsed = from_html("<html><body><div><p>hi <xyz>there</xyz></p></div></body></html>");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "hi there");
    }

    #[test]
    fn from_html_decodes_entities() {
        let parsed = from_html("<p>a &amp; b &lt;c&gt; &#65;</p>");
        assert_eq!(parsed[0].text, "a & b <c> A");
    }

    /// Issue #592 - the entity scan looks for its `;` in the first 12 BYTES
    /// after the `&`. It used to slice `rest[..12]`, which panics when byte
    /// 12 falls inside a multi-byte character (`end byte index 12 is not a
    /// char boundary`) - an engine trap in the shipped wasm
    /// (`panic = "abort"`), reachable from any pasted HTML with an `&`
    /// before non-ASCII text.
    #[test]
    fn decode_entities_reproducer_from_issue_592_does_not_panic() {
        /* The 33-byte nightly input (`tlZId3eJ04hodHRwJi9aWlpaWnNlYUHEk7p3bHd8d3e6`)
        decodes to a `PasteHtml` of this string: from the `&`, byte index 12 is the
        second byte of `U+0113` (bytes 11..13), so `rest[..12]` split it. */
        let pasted = "\u{4c8}http&/ZZZZZseaA\u{113}";
        let amp = pasted.find('&').unwrap();
        assert_eq!(pasted.len() - amp, 13);
        assert!(!pasted.is_char_boundary(amp + 12));
        assert_eq!(decode_entities(pasted), pasted);
        let parsed = from_html(pasted);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, pasted);
    }

    /// Issue #592 - realistic input: a legal entity followed by Arabic text
    /// whose 12th byte lands mid-letter. Whether it panicked depended on
    /// byte alignment alone, so to a user it looked random.
    #[test]
    fn decode_entities_before_arabic_text_decodes_and_keeps_the_text() {
        let arabic = "\u{634}\u{631}\u{643}\u{629} \u{627}\u{644}\u{639}\u{631}\u{628}";
        assert_eq!(
            decode_entities(&format!("R&amp;{arabic}")),
            format!("R&{arabic}")
        );
        /* A bare `&` (no entity) in front of the same text. */
        assert_eq!(
            decode_entities(&format!("AT&T{arabic}")),
            format!("AT&T{arabic}")
        );
        assert_eq!(
            from_html(&format!("<p>R&amp;{arabic}</p>"))[0].text,
            format!("R&{arabic}")
        );
        assert_eq!(
            from_html(&format!("<p>AT&T{arabic}</p>"))[0].text,
            format!("AT&T{arabic}")
        );
        /* The survivor from the triage: here byte 12 is a boundary. */
        assert_eq!(
            from_html(&format!("<p>Tom &amp; {arabic}</p>"))[0].text,
            format!("Tom & {arabic}")
        );
    }

    /// Issue #592 - an entity cut by the 12-byte window inside Arabic: the
    /// `;` sits beyond byte 12 (so it is NOT this `&`'s terminator, exactly
    /// as before) and the window ends mid-letter. Nothing decodes, nothing
    /// is lost, whatever the byte alignment of the `&`.
    #[test]
    fn decode_entities_window_ending_inside_a_letter_decodes_nothing() {
        let tail = "\u{634}".repeat(8); /* 16 bytes, no `;` in the window */
        for pad in 0..=14 {
            let plain = format!("&{}{tail};", "a".repeat(pad));
            assert_eq!(decode_entities(&plain), plain, "pad {pad}");
            let lead = format!("{}&{}{tail}", "\u{634}".repeat(2), "a".repeat(pad));
            assert_eq!(decode_entities(&lead), lead, "lead, pad {pad}");
        }
        /* Every alignment of the window against 2-, 3- and 4-byte scalars. */
        for ch in ['\u{634}', '\u{20ac}', '\u{1f600}'] {
            for pad in 0..=12 {
                let s = format!("&{}{}", "x".repeat(pad), ch.to_string().repeat(6));
                assert_eq!(decode_entities(&s), s, "{ch:?} pad {pad}");
            }
        }
        /* The `;` is accepted at byte 11 of the window and refused at 12 -
        the same 12-byte contract the char-slice had. */
        assert_eq!(decode_entities("&#x00000041;"), "A");
        assert_eq!(decode_entities("&#x000000041;"), "&#x000000041;");
    }

    /// Issue #592 - an entity with no `;` at the end of the text, with and
    /// without non-ASCII text in front, is left as written.
    #[test]
    fn decode_entities_unterminated_entity_at_the_end_is_kept() {
        assert_eq!(decode_entities("a &amp"), "a &amp");
        assert_eq!(decode_entities("&"), "&");
        assert_eq!(decode_entities("x &#65"), "x &#65");
        assert_eq!(
            decode_entities("\u{634}\u{631} &amp"),
            "\u{634}\u{631} &amp"
        );
        assert_eq!(
            decode_entities("\u{634}\u{631}\u{643}\u{629} &#x"),
            "\u{634}\u{631}\u{643}\u{629} &#x"
        );
        /* An unknown / out-of-range entity stays literal, `&` first. */
        assert_eq!(
            decode_entities("&bogus; &#xD800; &#;"),
            "&bogus; &#xD800; &#;"
        );
    }

    /// Issue #592 - plain ASCII entities decode exactly as they always did.
    #[test]
    fn decode_entities_ascii_behaviour_is_unchanged() {
        assert_eq!(
            decode_entities("a &amp; b &lt;c&gt; &#65; &#x42; &quot;q&quot; &apos; &#39;"),
            "a & b <c> A B \"q\" ' '"
        );
        assert_eq!(decode_entities("&&amp;&"), "&&&");
        assert_eq!(decode_entities("no entities"), "no entities");
        assert_eq!(decode_entities(""), "");
    }

    /// Issue #599 - `&nbsp;` is U+00A0 in every spelling (named, decimal,
    /// hex), never an ASCII space: the named entity used to decode to U+0020
    /// and `collapse_ws` then merged a run of them into one.
    #[test]
    fn nbsp_decodes_to_u00a0_in_every_spelling() {
        assert_eq!(decode_entities("&nbsp;"), "\u{a0}");
        assert_eq!(decode_entities("&#160;"), "\u{a0}");
        assert_eq!(decode_entities("&#xA0;"), "\u{a0}");
        assert_eq!(decode_entities("&#xa0;"), "\u{a0}");
        assert_eq!(decode_entities("&#XA0;"), "\u{a0}");
        assert_eq!(
            decode_entities("a&nbsp;&nbsp;&nbsp;b"),
            "a\u{a0}\u{a0}\u{a0}b"
        );
        /* HTML entity names are case-sensitive: `&NBSP;` is no entity here
        (the unknown-entity rule keeps its `&`). */
        assert_eq!(decode_entities("&NBSP;"), "&NBSP;");
    }

    /// Issue #599 - `collapse_ws` collapses ASCII whitespace only: a no-break
    /// space (and any other Unicode space) is content.
    #[test]
    fn collapse_ws_leaves_no_break_spaces_alone() {
        assert_eq!(collapse_ws("a \n\t b"), "a b");
        assert_eq!(collapse_ws("a\u{a0}\u{a0}\u{a0}b"), "a\u{a0}\u{a0}\u{a0}b");
        /* An ASCII space next to a no-break one stays two characters. */
        assert_eq!(collapse_ws("a \u{a0} b"), "a \u{a0} b");
        assert_eq!(collapse_ws("a\u{2003}\u{2003}b"), "a\u{2003}\u{2003}b");
    }

    fn only_text(p: &Paragraph) -> &str {
        &p.text
    }

    /// Issue #599 - the shapes a browser / Word clipboard writes: an
    /// indentation run, a gap between words, a trailing no-break space.
    #[test]
    fn from_html_keeps_every_no_break_space() {
        let p = from_html("<p>a&nbsp;&nbsp;&nbsp;b</p>");
        assert_eq!(p.len(), 1);
        assert_eq!(only_text(&p[0]), "a\u{a0}\u{a0}\u{a0}b");

        /* Word's indentation: a run in front of the text. */
        let p = from_html("<p class=MsoNormal>&nbsp;&nbsp;&nbsp;&nbsp;indented</p>");
        assert_eq!(only_text(&p[0]), "\u{a0}\u{a0}\u{a0}\u{a0}indented");

        /* Source formatting whitespace around it still collapses; the
        no-break space is kept apart from the ASCII spaces next to it. */
        let p = from_html("<p>a\n    &nbsp;\n    b&nbsp;</p>");
        assert_eq!(only_text(&p[0]), "a \u{a0} b\u{a0}");

        /* The numeric spellings behave the same. */
        let p = from_html("<p>a&#160;&#xA0;b</p>");
        assert_eq!(only_text(&p[0]), "a\u{a0}\u{a0}b");

        /* Inside an inline style, the styled run keeps it. */
        let p = from_html("<p><b>x&nbsp;&nbsp;y</b></p>");
        assert_eq!(only_text(&p[0]), "x\u{a0}\u{a0}y");
        assert!(p[0].spans.iter().any(|s| s.style.bold == Some(true)));
    }

    /// Issue #599 - a paragraph (or cell) holding ONLY `&nbsp;` is a blank
    /// line the author wrote - Word's clipboard HTML spells every empty
    /// paragraph `<p><o:p>&nbsp;</o:p></p>` - not inter-tag whitespace, so it
    /// is kept (as a browser keeps it); a paragraph of ASCII whitespace alone
    /// is still dropped.
    #[test]
    fn a_paragraph_holding_only_nbsp_is_kept() {
        let p = from_html("<p>one</p><p>&nbsp;</p><p>two</p>");
        let texts: Vec<&str> = p.iter().map(only_text).collect();
        assert_eq!(texts, ["one", "\u{a0}", "two"]);

        let p = from_html("<p class=MsoNormal><o:p>&nbsp;</o:p></p>");
        assert_eq!(p.len(), 1);
        assert_eq!(only_text(&p[0]), "\u{a0}");

        /* ASCII-whitespace-only paragraphs are formatting, not content. */
        assert!(from_html("<p> </p><p>\n\t</p>").is_empty());
        assert!(from_html("   \n  ").is_empty());

        let blocks = from_html_blocks("<table><tr><td>&nbsp;</td><td> </td></tr></table>");
        let Some(Block::Table(t)) = blocks.first() else {
            panic!("a table: {blocks:?}");
        };
        let cell_text = |i: usize| match t.rows[0].cells[i].blocks.first() {
            Some(Block::Paragraph(p)) => p.text.clone(),
            other => panic!("a paragraph: {other:?}"),
        };
        assert_eq!(cell_text(0), "\u{a0}");
        assert_eq!(cell_text(1), "");
    }

    /// Issue #599 - a `.html` file opened as a document keeps them too.
    #[test]
    fn from_html_document_keeps_no_break_spaces() {
        let doc = from_html_document(
            "<!DOCTYPE html><html><head><title>t&nbsp;t</title></head>\
             <body><p>a&nbsp;&nbsp;b</p><p>&nbsp;</p></body></html>",
        );
        let texts: Vec<String> = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => p.text.clone(),
                Block::Table(_) => panic!("no table"),
            })
            .collect();
        assert_eq!(texts, ["a\u{a0}\u{a0}b", "\u{a0}"]);
    }

    /// Issue #592 (audit sibling) - `parse_css_color` sliced a hex colour by
    /// byte index after checking its BYTE length, so a multi-byte character
    /// in a `#...` colour of 3 or 6 bytes (`#` + e-acute + `a`) put a slice
    /// inside a scalar and panicked the same way. A pasted `style="color:..."`
    /// or `<font color>` reaches it.
    #[test]
    fn parse_css_color_non_ascii_hex_is_no_colour_not_a_panic() {
        for v in [
            "#\u{e9}a",
            "#a\u{e9}",
            "#\u{e9}\u{e9}\u{e9}",
            "#a\u{e9}a\u{e9}a",
            "#\u{634}\u{631}\u{643}",
            "#\u{1f600}\u{1f600}",
            "#ab\u{e9}",
        ] {
            assert_eq!(parse_css_color(v), None, "{v:?}");
        }
        assert_eq!(parse_css_color("#abc"), Some([170, 187, 204, 255]));
        assert_eq!(parse_css_color("#ff0000"), Some([255, 0, 0, 255]));
        let parsed = from_html(
            "<p><span style=\"color:#\u{e9}a\">x</span><font color=\"#\u{e9}a\">y</font></p>",
        );
        assert_eq!(parsed[0].text, "xy");
        assert_eq!(parsed[0].style_at(0).color, None);
    }

    #[test]
    fn from_html_span_style_background_and_family() {
        let parsed = from_html(
            "<p><span style=\"background-color:#00ff00;font-family:Liberation Sans\">x</span></p>",
        );
        let st = parsed[0].style_at(0);
        assert_eq!(st.bg_color, Some([0, 255, 0, 255]));
        assert_eq!(st.font_family, Some(FontFamily::LiberationSans));
    }

    /// Issue #501 - a pasted `font-size` lands inside Word's 1..=1638 pt;
    /// a non-finite one is no size at all.
    #[test]
    fn from_html_font_size_is_clamped_into_words_bound() {
        let size = |css: &str| {
            let parsed = from_html(&format!("<p><span style=\"font-size:{css}\">x</span></p>"));
            parsed[0].style_at(0).font_size
        };
        assert_eq!(size("12px"), Some(12.0));
        assert_eq!(size("1638px"), Some(1638.0));
        assert_eq!(size("1638.5px"), Some(1638.0));
        assert_eq!(size("1e33px"), Some(1638.0));
        assert_eq!(size("0px"), Some(1.0));
        assert_eq!(size("0.5px"), Some(1.0));
        assert_eq!(size("-4px"), Some(1.0));
        assert_eq!(size("NaNpx"), None);
        assert_eq!(size("infpx"), None);
        assert_eq!(size("-infpx"), None);
    }

    #[test]
    fn from_html_empty_is_empty_vec() {
        assert!(from_html("").is_empty());
        assert!(from_html("   \n  ").is_empty());
    }

    #[test]
    fn from_html_unclosed_tag_does_not_panic() {
        let parsed = from_html("<p><b>stuck");
        assert_eq!(parsed[0].text, "stuck");
        assert_eq!(parsed[0].style_at(0).bold, Some(true));
    }

    /* ---- Phase 3: high-fidelity table + image round-trip ---------- */

    fn make_styled_table() -> Table {
        let yellow = [0xff, 0xff, 0x99, 0xff];
        let red = [0xff, 0, 0, 0xff];
        let mut cell = TableCell::default();
        cell.blocks.push(Block::Paragraph(Paragraph {
            text: "cell text".into(),
            ..Default::default()
        }));
        cell.props.shading = Some(yellow);
        cell.props.borders = Some(CellBorders {
            top: Some(BorderStroke {
                style: BorderStyle::Single,
                size_eighth_pt: 8, // 1pt
                color: Some(red),
                ..Default::default()
            }),
            ..Default::default()
        });
        let row = TableRow {
            props: RowProperties::default(),
            cells: vec![cell],
            source_markup: None,
        };
        Table {
            grid: vec![6765],
            props: TableProperties::default(),
            rows: vec![row],
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }
    }

    /// Round-trip the cell shading + top-border through HTML and back.
    /// Issue #503 (residue): a pasted border width lands inside Word's
    /// 1/4 pt ..= 6 pt (2..=48 eighths of a point) whatever the CSS says -
    /// hostile numbers clamp, a non-finite one is no width (the default).
    #[test]
    fn pasted_border_widths_clamp_into_words_range() {
        let width = |css: &str| -> u16 {
            let html = format!(
                r#"<table><tr><td style="border-top:{css} solid #000">c</td></tr></table>"#
            );
            let blocks = from_html_blocks(&html);
            let Some(Block::Table(t)) = blocks.iter().find(|b| matches!(b, Block::Table(_))) else {
                panic!("table for {css}")
            };
            t.rows[0].cells[0]
                .props
                .borders
                .as_ref()
                .and_then(|b| b.top.as_ref())
                .map(|s| s.size_eighth_pt)
                .unwrap_or_else(|| panic!("a top stroke for {css}"))
        };
        assert_eq!(width("1px"), 6);
        assert_eq!(width("8px"), 48, "6 pt itself");
        assert_eq!(width("8.2px"), 48, "49 eighths -> 48");
        assert_eq!(width("1e30px"), 48);
        assert_eq!(width("99999px"), 48);
        assert_eq!(width("0px"), 2, "a drawn line is at least 1/4 pt");
        assert_eq!(width("0.01px"), 2);
        assert_eq!(width("-5px"), 2);
        /* A non-finite number is no width: the 4-eighth default. */
        assert_eq!(width("NaNpx"), 4);
        assert_eq!(width("infpx"), 4);
        assert_eq!(css_px_to_eighth_pt(f32::MAX), 48);
        assert_eq!(css_px_to_eighth_pt(f32::MIN), 2);
    }

    /// Shading and the OOXML border eighth-point stroke survive within
    /// ±1 eighth-pt of rounding (CSS px → eighth-pt has 6:1 ratio).
    #[test]
    fn html_blocks_round_trip_cell_shading_and_borders() {
        let original = vec![Block::Table(make_styled_table())];
        let html = to_html_blocks(&original);
        let parsed = from_html_blocks(&html);
        assert_eq!(parsed.len(), 1);
        let table = parsed[0].as_table().expect("parsed back into Table");
        assert_eq!(table.rows.len(), 1);
        let cell = &table.rows[0].cells[0];
        assert_eq!(
            cell.props.shading,
            Some([0xff, 0xff, 0x99, 0xff]),
            "shading round-trips byte-exact"
        );
        let borders = cell.props.borders.as_ref().expect("borders");
        let top = borders.top.as_ref().expect("top border");
        assert!(matches!(top.style, BorderStyle::Single));
        assert_eq!(top.color, Some([0xff, 0, 0, 0xff]));
        /* 8 eighth-pt = 1 pt = 1.33 CSS px → re-parsed at 1.33 × 6 = 8. */
        assert!(
            top.size_eighth_pt.abs_diff(8) <= 1,
            "border weight round-trips within ±1 eighth-pt: got {}",
            top.size_eighth_pt
        );
    }

    /// Inline image emits as `<img data-rel-id=... data-width-emu=...>`
    /// and parses back into the paragraph's `inline_objects` with the
    /// exact OOXML EMU extents preserved.
    #[test]
    fn html_inline_image_round_trips_emu_extents() {
        let p = Paragraph {
            text: "\u{FFFC}".into(),
            spans: Vec::new(),
            props: ParaProperties::default(),
            list_item: None,
            resolved_marker: None,
            resolved_list_indent: None,
            dirty: false,
            source_xml: None,
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId7".into(),
                    width_emu: 1_905_000,  // 200 px @ 96 DPI
                    height_emu: 1_524_000, // 160 px @ 96 DPI
                    media_key: Some("word/media/image7.png".into()),
                },
                anchor: None,
                source_xml: None,
            }],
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
            mark_style: None,
        };
        let html = to_html(&[p]);
        assert!(html.contains("data-rel-id=\"rId7\""));
        assert!(html.contains("data-width-emu=\"1905000\""));
        let parsed = from_html(&html);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].inline_objects.len(), 1);
        let kind = &parsed[0].inline_objects[0].kind;
        match kind {
            InlineKind::Image {
                rel_id,
                width_emu,
                height_emu,
                media_key,
            } => {
                assert_eq!(rel_id, "rId7");
                assert_eq!(
                    media_key.as_deref(),
                    Some("word/media/image7.png"),
                    "issue #188 — the part-resolved media key survives the clipboard"
                );
                assert_eq!(*width_emu, 1_905_000, "EMU is lossless via data-*-emu");
                assert_eq!(*height_emu, 1_524_000);
            }
            _ => panic!("expected InlineKind::Image, got {kind:?}"),
        }
    }

    /// Issue #459 - a pasted `<img>` never carries an extent past Word's
    /// 22 in (or a negative one), whichever attribute spelled it.
    #[test]
    fn from_html_clamps_pasted_image_extents() {
        let extents = |html: &str| {
            let parsed = from_html(html);
            match &parsed[0].inline_objects[0].kind {
                InlineKind::Image {
                    width_emu,
                    height_emu,
                    ..
                } => (*width_emu, *height_emu),
                other => panic!("expected an image, got {other:?}"),
            }
        };
        let max = crate::MAX_DRAWING_EMU;
        assert_eq!(
            extents(
                r#"<p><img data-rel-id="r" data-width-emu="9223372036854775807" data-height-emu="-5"/></p>"#
            ),
            (max, 0)
        );
        assert_eq!(
            extents(
                r#"<p><img data-rel-id="r" width="9223372036854775807" height="99999999"/></p>"#
            ),
            (max, max)
        );
        assert_eq!(
            extents(r#"<p><img data-rel-id="r" data-width-emu="20116800" height="96"/></p>"#),
            (max, 914_400),
            "the bound itself and an ordinary px height pass untouched"
        );
    }

    fn dirs(paras: &[Paragraph]) -> Vec<Option<TextDirection>> {
        paras.iter().map(|p| p.props.direction).collect()
    }

    /// Issue #339 — `dir` on a paragraph (quoted or Word's unquoted
    /// `dir=RTL`) becomes an explicit, direct paragraph direction.
    #[test]
    fn from_html_honours_paragraph_dir() {
        let parsed = from_html(
            "<p dir=\"rtl\">مرحبا</p><p dir=LTR>hello</p><p>plain</p><p dir='auto'>x</p>",
        );
        assert_eq!(
            dirs(&parsed),
            vec![
                Some(TextDirection::Rtl),
                Some(TextDirection::Ltr),
                None,
                None
            ]
        );
        assert_eq!(
            parsed[0].direct_overrides.direction,
            Some(TextDirection::Rtl),
            "a direct override, so ApplyStyle keeps it (#218)"
        );
    }

    /// Issue #339 — a container's `dir` (or CSS `direction`) is inherited
    /// by the paragraphs inside it until a nested one overrides it; an
    /// inline `<span dir>` never decides the paragraph direction.
    #[test]
    fn from_html_inherits_container_dir() {
        let parsed = from_html(
            "<div dir=\"rtl\"><p>one</p><p dir=\"ltr\">two</p>three</div>\
             <p>four <span dir=\"rtl\">x</span> five</p>\
             <div style=\"color:red; direction: rtl\">six</div>",
        );
        let texts: Vec<&str> = parsed.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["one", "two", "three", "four x five", "six"]);
        assert_eq!(
            dirs(&parsed),
            vec![
                Some(TextDirection::Rtl),
                Some(TextDirection::Ltr),
                Some(TextDirection::Rtl),
                None,
                Some(TextDirection::Rtl),
            ]
        );
    }

    /// Issue #339 — `<head>`, `<style>`, `<script>`, `<title>` content and
    /// comments containing `>` never leak into the document text.
    #[test]
    fn from_html_skips_metadata_and_raw_text_elements() {
        let parsed = from_html(
            "<html><head><title>Ignored title</title><style>p > b { color: red }</style>\
             </head><body><!--[if gte mso 9]><xml>junk</xml><![endif]-->\
             <script>var a = 1 > 0;</script><p>kept</p></body></html>",
        );
        let texts: Vec<&str> = parsed.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["kept"]);
    }

    /// Issue #339 — a whole document: the body's blocks (tables included),
    /// with `<body dir>` inherited by every paragraph that declares none
    /// (table-cell paragraphs too).
    #[test]
    fn from_html_document_parses_the_body_with_its_direction() {
        let doc = from_html_document(
            "<!DOCTYPE html><html lang=\"ar\"><head><meta charset=\"utf-8\">\
             <title>Doc</title></head><body dir=\"rtl\"><p>مرحبا</p>\
             <table><tr><td>a</td><td><p dir=\"ltr\">b</p></td></tr></table>\
             <p>بعد</p></body></html>",
        );
        assert_eq!(doc.direction, Some(TextDirection::Rtl));
        assert_eq!(doc.blocks.len(), 3, "paragraph, table, paragraph");
        let Block::Paragraph(first) = &doc.blocks[0] else {
            panic!("a paragraph first");
        };
        assert_eq!(first.text, "مرحبا");
        assert_eq!(first.props.direction, Some(TextDirection::Rtl));
        let Block::Table(t) = &doc.blocks[1] else {
            panic!("a table second");
        };
        let cell_dir = |c: usize| match &t.rows[0].cells[c].blocks[0] {
            Block::Paragraph(p) => p.props.direction,
            Block::Table(_) => None,
        };
        assert_eq!(cell_dir(0), Some(TextDirection::Rtl), "inherited");
        assert_eq!(cell_dir(1), Some(TextDirection::Ltr), "own dir wins");
        let Block::Paragraph(last) = &doc.blocks[2] else {
            panic!("a paragraph last");
        };
        assert_eq!(last.props.direction, Some(TextDirection::Rtl));

        let plain = from_html_document("<p>no envelope</p>");
        assert_eq!(plain.direction, None);
        assert_eq!(plain.blocks.len(), 1);
    }

    /// `n` tables, each opened inside the previous one's (never closed)
    /// row and cell, the innermost holding `inner` — the shape that nests
    /// as deep as it is long (closed `</td>` / `</tr>` cut the descent).
    fn hostile_tower(n: usize, inner: &str) -> String {
        let mut html = "<table><tr><td>".repeat(n);
        html.push_str(inner);
        html.push_str(&"</table>".repeat(n));
        html
    }

    /// Issue #378 — the HTML door of the nesting bound: a paste nesting
    /// tables 20 000 deep parses into a tree that keeps the model invariant
    /// (grids down to `MAX_TABLE_NESTING` cells, the rest as paragraphs),
    /// its text kept, without recursing per level.
    #[test]
    fn a_hostile_table_tower_is_capped_at_the_model_bound_and_keeps_its_text() {
        let html = hostile_tower(20_000, "deep text");
        let blocks = std::thread::scope(|s| {
            std::thread::Builder::new()
                /* The descent is bounded by the cap, not by the input: an
                unoptimized build spends over 16 KiB of stack per level
                (an optimized one under 4 KiB), so 64 levels fit here
                while one level per input table (the old descent) would
                need over 300 MiB. */
                .stack_size(8 << 20)
                .spawn_scoped(s, || from_html_blocks(&html))
                .expect("spawn")
                .join()
                .expect("join")
        });
        assert_eq!(crate::max_cell_depth(&blocks), crate::MAX_TABLE_NESTING);
        assert_eq!(crate::blocks_nesting_excess(&blocks), None);
        let mut texts = Vec::new();
        crate::for_each_paragraph_nested(&blocks, &mut |_, p| texts.push(p.text.clone()));
        assert!(
            texts.iter().any(|t| t.contains("deep text")),
            "the innermost text survives: {:?}",
            texts.last()
        );
        /* The same through the `.html` open path. */
        let doc = from_html_document(&format!("<html><body>{html}</body></html>"));
        assert_eq!(crate::blocks_nesting_excess(&doc.blocks), None);
        /* The cap itself stays a grid all the way down. */
        let at_cap = from_html_blocks(&hostile_tower(crate::MAX_TABLE_NESTING as usize, "x"));
        assert_eq!(crate::max_cell_depth(&at_cap), crate::MAX_TABLE_NESTING);
    }

    /// Issue #374 / #378 — the table scanners are linear: the tag finder no
    /// longer lowercases the rest of the input per call. Spelling and
    /// boundaries are unchanged.
    #[test]
    fn the_table_scanners_match_tags_case_insensitively_on_a_name_boundary() {
        assert_eq!(find_open_tag("ab<TaBlE x>", "table"), Some(2));
        assert_eq!(find_open_tag("<tablex><table/>", "table"), Some(8));
        assert_eq!(find_open_tag("<table", "table"), Some(0));
        assert_eq!(find_open_tag("<tab", "table"), None);
        let s = "<table><TABLE>x</Table></table>tail";
        assert_eq!(find_close_table(s, 0), Some((23, 31)));
        assert_eq!(find_close_table("<table><table></table>", 0), None);
        /* Many sibling tables: one pass each, the whole paste linear. */
        let siblings = "<table><tr><td>c</td></tr></table>".repeat(20_000);
        assert_eq!(from_html_blocks(&siblings).len(), 20_000);
    }
}
