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

use std::collections::HashMap;
use std::sync::Arc;

use crate::html_char_style::{self, CharStyleSpan};
use crate::html_hidden::{Hiding, displayed, tag_hides};
pub use crate::html_list::{OpenLists, list_tag, number_attributes};
use crate::html_table;
pub use crate::html_table::{push_skipped_columns, table_lines_css};
use crate::media::{
    DataUriRefusal, MAX_CLIPBOARD_MEDIA_BYTES, check_image_data_uri, embeddable_image_type,
    media_fingerprint, mint_media_key,
};
use crate::numbering::NumberingDefinitions;
use crate::{
    Alignment, Block, BorderStroke, BorderStyle, CellBorders, CellProperties, FontFamily,
    Hyperlink, ImageBlob, InlineKind, InlineObject, ListItem, ParaProperties, Paragraph, SpanStyle,
    StyleRun, Table, TableCell, TableProperties, TableRow, TextDirection, VMergeRole,
};

/// `<w:sz>` is in eighths of a point. CSS borders are typed in CSS px;
/// at 96 DPI, 1 pt = 4/3 CSS px → 1 eighth-pt = 1/6 CSS px. Round-trip
/// boundary: an OOXML stroke of size 4 eighth-pt (= 0.5 pt) emits as
/// `0.67px` and re-parses to ~4 eighth-pt (rounded to nearest integer).
fn eighth_pt_to_css_px(eighth_pt: u16) -> f32 {
    (eighth_pt as f32) / 6.0
}

/// The width in a CSS border shorthand: a length (Word writes points) or a
/// keyword; `None` for anything else. Issue #503 (residue): it is clamped
/// into the range of `engine::border_bounds` - `0` would round-trip as "no
/// border", and `border: 1e30px solid` is not a line Word can draw.
fn css_border_width(token: &str) -> Option<u16> {
    let token = token.to_ascii_lowercase();
    let eighths = match token.as_str() {
        "thin" => 6.0,
        "medium" => 18.0,
        "thick" => 30.0,
        "0" => 0.0,
        _ => [
            ("px", 6.0),
            ("pt", 8.0),
            ("pc", 96.0),
            ("in", 576.0),
            ("cm", 576.0 / 2.54),
            ("mm", 57.6 / 2.54),
        ]
        .iter()
        .find_map(|&(unit, per)| {
            let n: f32 = token.strip_suffix(unit)?.parse().ok()?;
            n.is_finite().then_some(n * per)
        })?,
    };
    let eighths = eighths.round().clamp(0.0, f32::from(u16::MAX)) as u16;
    Some(crate::clamp_border_eighth_pt(&BorderStyle::Single, eighths))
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

/// Parse a CSS colour into the solid colour the document model paints, or
/// `None` when the value is not a colour or paints nothing
/// ([`css_color_value`]).
fn parse_css_color(v: &str) -> Option<[u8; 4]> {
    css_color_value(v).flatten()
}

/// Issue #781 — what a CSS colour value paints:
///
/// - `Some(Some(rgba))` — a colour: `#rgb`, `#rgba`, `#rrggbb`,
///   `#rrggbbaa`, `rgb()` / `rgba()` (comma or space separated, `/ alpha`,
///   percentages) or one of the basic named colours. The model paints
///   solid colours, so a translucent one (`0 < alpha < 1`) is composited
///   over the white page — what a browser shows on one;
/// - `Some(None)` — a colour that paints nothing: `transparent`, any colour
///   with alpha 0 (Word for the web's computed `background: rgba(0, 0, 0,
///   0)`, which used to paste as an opaque BLACK highlight), and the
///   keywords that defer to the surroundings (`currentcolor`, `inherit`,
///   Word's `windowtext`, …);
/// - `None` — not a colour at all.
fn css_color_value(v: &str) -> Option<Option<[u8; 4]>> {
    let v = v.trim();
    let (rgb, alpha) = if let Some(hex) = v.strip_prefix('#') {
        hex_color(hex.trim())?
    } else if let Some(args) = css_function_args(v, "rgba").or_else(|| css_function_args(v, "rgb"))
    {
        rgb_function_color(args)?
    } else {
        return named_color(v);
    };
    if alpha <= 0.0 {
        return Some(None);
    }
    if alpha >= 1.0 {
        return Some(Some([rgb[0], rgb[1], rgb[2], 255]));
    }
    /* Over the white page. */
    let over_white = |c: u8| (f32::from(c) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
    Some(Some([
        over_white(rgb[0]),
        over_white(rgb[1]),
        over_white(rgb[2]),
        255,
    ]))
}

/// The arguments of the CSS function `name(...)` in `v` (any case).
fn css_function_args<'v>(v: &'v str, name: &str) -> Option<&'v str> {
    let head = v.get(..name.len())?;
    if !head.eq_ignore_ascii_case(name) {
        return None;
    }
    v[name.len()..]
        .trim_start()
        .strip_prefix('(')?
        .trim_end()
        .strip_suffix(')')
}

/// `#rgb` / `#rgba` / `#rrggbb` / `#rrggbbaa` (without the `#`): the
/// colour and its alpha in `0..=1`.
fn hex_color(h: &str) -> Option<([u8; 3], f32)> {
    /* Issue #592 (audit sibling) - `h.len()` counts BYTES and the digits
    below are sliced by byte index, so a multi-byte character would put
    a slice inside a scalar (`#` + e-acute + `a` is three bytes). A hex
    colour is ASCII; anything else is not a colour. */
    if !h.is_ascii() {
        return None;
    }
    let nibble = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|d| d * 17);
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let (r, g, b, a) = match h.len() {
        3 => (nibble(0)?, nibble(1)?, nibble(2)?, 255),
        4 => (nibble(0)?, nibble(1)?, nibble(2)?, nibble(3)?),
        6 => (byte(0)?, byte(2)?, byte(4)?, 255),
        8 => (byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    };
    Some(([r, g, b], f32::from(a) / 255.0))
}

/// The arguments of `rgb()` / `rgba()`: three channels (numbers `0..=255`
/// or percentages) and an optional alpha (a number `0..=1` or a
/// percentage), separated by commas or — the modern syntax — spaces with
/// the alpha after a `/`.
fn rgb_function_color(args: &str) -> Option<([u8; 3], f32)> {
    let parts: Vec<&str> = args
        .split([',', '/', ' ', '\t', '\n', '\r'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let number = |p: &str, percent_of: f32| -> Option<f32> {
        let n = match p.strip_suffix('%') {
            Some(pct) => pct.trim().parse::<f32>().ok()? / 100.0 * percent_of,
            None => p.parse::<f32>().ok()?,
        };
        n.is_finite().then_some(n)
    };
    let channel = |p: &str| number(p, 255.0).map(|n| n.clamp(0.0, 255.0).round() as u8);
    let alpha = match parts.get(3) {
        Some(a) => number(a, 1.0)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    Some((
        [channel(parts[0])?, channel(parts[1])?, channel(parts[2])?],
        alpha,
    ))
}

/// The basic CSS named colours (CSS 2.1's seventeen plus `grey`) — the
/// names Word's own clipboard HTML uses for its highlight colours
/// (`background:yellow`) — and the keywords that paint nothing of their
/// own ([`css_color_value`]).
fn named_color(v: &str) -> Option<Option<[u8; 4]>> {
    let rgb: [u8; 3] = match v.to_ascii_lowercase().as_str() {
        "transparent" | "currentcolor" | "inherit" | "initial" | "unset" | "revert" | "auto"
        | "windowtext" | "window" => return Some(None),
        "black" => [0, 0, 0],
        "silver" => [192, 192, 192],
        "gray" | "grey" => [128, 128, 128],
        "white" => [255, 255, 255],
        "maroon" => [128, 0, 0],
        "red" => [255, 0, 0],
        "purple" => [128, 0, 128],
        "fuchsia" | "magenta" => [255, 0, 255],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "olive" => [128, 128, 0],
        "yellow" => [255, 255, 0],
        "navy" => [0, 0, 128],
        "blue" => [0, 0, 255],
        "teal" => [0, 128, 128],
        "aqua" | "cyan" => [0, 255, 255],
        "orange" => [255, 165, 0],
        _ => return None,
    };
    Some(Some([rgb[0], rgb[1], rgb[2], 255]))
}

/// Issue #781 — the colour a CSS `background` shorthand paints (`yellow`,
/// `rgba(0, 0, 0, 0) none repeat scroll 0% 0%`): the whole value as a
/// colour, else its first token that is one; `None` when it paints none.
fn css_background_color(v: &str) -> Option<[u8; 4]> {
    if let Some(c) = css_color_value(v) {
        return c;
    }
    css_tokens(v).find_map(css_color_value).flatten()
}

/// The space-separated tokens of a CSS value, a parenthesised group
/// (`rgb(0, 0, 0)`) kept whole.
fn css_tokens(v: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut out = Vec::new();
    for (i, c) in v.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if c.is_ascii_whitespace() && depth == 0 => {
                if start < i {
                    out.push(&v[start..i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < v.len() {
        out.push(&v[start..]);
    }
    out.into_iter()
}

/// Issue #781 — a CSS `font-size` in points: `pt`, `px` (a CSS px is
/// 3/4 pt — Word for the web writes its computed `29.3333px` for 22 pt),
/// `pc`, `in`, `cm`, `mm`, rounded to 1/100 pt (a computed px value is
/// itself rounded: `29.3333px` is 21.999975 pt, and is 22). `None` for
/// anything else (`em`, `%`, a keyword, a bare number, a non-finite value).
fn css_font_size_pt(v: &str) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let (num, per) = [
        ("pt", 1.0),
        ("px", 0.75),
        ("pc", 12.0),
        ("in", 72.0),
        ("cm", 72.0 / 2.54),
        ("mm", 72.0 / 25.4),
    ]
    .iter()
    .find_map(|&(unit, per)| v.strip_suffix(unit).map(|n| (n.trim().to_string(), per)))?;
    let n: f32 = num.parse().ok().filter(|n: &f32| n.is_finite())?;
    let pt = n * per;
    /* A finite size past what the rounding can hold stays as it is (the
    caller clamps it into Word's bound). */
    Some(if pt.abs() < 1.0e6 {
        (pt * 100.0).round() / 100.0
    } else {
        pt
    })
}

/// The CSS generic families and keywords a `font-family` list may end in:
/// not a face, so never a run's family.
const CSS_GENERIC_FAMILIES: [&str; 18] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
    "fangsong",
    "-apple-system",
    "inherit",
    "initial",
    "unset",
    "revert",
];

/// Issue #781 — the run family a CSS `font-family` list names: its first
/// REAL family. Word for the web lists its web-font aliases ahead of the
/// face (`WordVisi_MSFontService, Aptos, Aptos_EmbeddedFont,
/// Aptos_MSFontService, sans-serif`): an `_MSFontService` /
/// `_EmbeddedFont` alias stands for its base family (`Aptos`), and
/// `WordVisi` (Word's formatting-mark font) and the CSS generic families
/// are no face at all.
fn css_font_family(v: &str) -> Option<FontFamily> {
    v.split(',').find_map(|name| {
        let cleaned = name.trim().trim_matches(['"', '\'']).trim();
        let lower = cleaned.to_ascii_lowercase();
        let base_len = ["_msfontservice", "_embeddedfont"]
            .iter()
            .find_map(|alias| lower.strip_suffix(alias).map(str::len))
            .unwrap_or(cleaned.len());
        let base = cleaned[..base_len].trim();
        let base_lower = &lower[..base_len];
        if base_lower.trim().starts_with("wordvisi")
            || CSS_GENERIC_FAMILIES.contains(&base_lower.trim())
        {
            return None;
        }
        family_from_name(base)
    })
}

/* ======================================================================= */
/* Serialization — Paragraph -> HTML                                       */
/* ======================================================================= */

/// Escape `text` for HTML text content: `&`, `<`, `>`.
pub fn escape_text_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

/// Issue #713 — escape `value` for a quoted HTML attribute value: `&`,
/// `<`, `>`, `"` and `'`. The ONE attribute escaper: every attribute the
/// HTML writers emit with a value the document controls (a media key, a
/// symbol font, a style id, a link target, a CSS declaration list) goes
/// through it, so no value can close its attribute and inject another
/// (`x" onerror="…`). `format-html` uses it too.
pub fn escape_attr_into(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
}

/// Write ` name="value"` with `value` through [`escape_attr_into`].
pub(crate) fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape_attr_into(value, out);
    out.push('"');
}

/// `style="..."` declarations for the non-flag attributes, or `None` when the
/// run carries colour/background/family/size that all sit at their defaults.
fn style_attr(s: &SpanStyle) -> Option<String> {
    let mut css = String::new();
    if let Some(c) = s.color {
        css.push_str(&format!("color:{};", color_to_hex(c)));
    }
    if let Some(c) = s.shading() {
        css.push_str(&format!("background-color:{};", color_to_hex(c)));
    }
    if let Some(f) = &s.font_family {
        match f {
            /* Seed faces have known, CSS-safe names — emit bare. */
            FontFamily::Amiri | FontFamily::LiberationSans | FontFamily::NotoNaskhArabic => {
                css.push_str(&format!("font-family:{};", family_name(f)));
            }
            /* Issue #23 — a Custom face's display is an arbitrary author
            string: a quoted CSS string (its `"` / `\` CSS-escaped). Issue
            #713 — the whole declaration list is attribute-escaped where it
            is written ([`push_attr`]), so nothing here can leave the
            `style="..."` attribute. */
            FontFamily::Custom { .. } => {
                css.push_str("font-family:\"");
                for c in family_name(f).chars() {
                    if matches!(c, '"' | '\\') {
                        css.push('\\');
                    }
                    css.push(c);
                }
                css.push_str("\";");
            }
        }
    }
    /* Issue #781 - the model's size is in points: written in `pt` (it
    used to be written as that number of `px`, 3/4 of the size for every
    other application that reads the clipboard). */
    if let Some(pt) = s.font_size {
        css.push_str(&format!("font-size:{pt}pt;"));
    }
    if css.is_empty() { None } else { Some(css) }
}

/// What a run looks like, and (issue #801) its own formatting when that
/// names a character style: the look is the style's too.
#[derive(Clone, Copy)]
struct RunLook<'a> {
    look: &'a SpanStyle,
    named: Option<&'a SpanStyle>,
}

/// Emit one styled run: a `<span style>` wrapper for colour/family/size (and
/// the run's character style, [`html_char_style`]), then nested
/// `<b>/<i>/<u>/<s>` for the flags.
fn emit_run(text: &str, run: RunLook<'_>, out: &mut String) {
    let s = run.look;
    let css = style_attr(s);
    let span = css.is_some() || run.named.is_some();
    if span {
        out.push_str("<span");
        if let Some(own) = run.named {
            html_char_style::push_attrs(own, out);
        }
        if let Some(css) = &css {
            push_attr(out, "style", css);
        }
        out.push('>');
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
    escape_text_into(text, out);
    for (on, tag) in flags.iter().rev() {
        if *on {
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    }
    if span {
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

/// Issue #714 — the paragraph-level attributes a paragraph element
/// carries, so a paste (ours, or another application's) keeps what the
/// paragraph IS, not only its text: `dir` (the paragraph's direction),
/// `style="text-align:…"` (logical `start` / `end`, so an RTL paragraph's
/// alignment means the same edge after the paste) and `data-nge-style` (the
/// paragraph style id, which [`from_html`] restores).
///
/// Issue #731 — `dir` is the direction the editor RESOLVES for the
/// paragraph (engine-wasm `paragraph_base_direction`): its own
/// `props.direction`, else what its applied style's cascade declares in
/// the source document — never inferred from its text. A paragraph
/// nothing gives a direction says nothing (HTML's LTR, the editor's).
fn push_paragraph_attrs(p: &Paragraph, w: &Writer<'_>, out: &mut String) {
    let direction = p.props.direction.or_else(|| {
        w.source
            .and_then(|d| d.style_cascade().direction(p.style_id.as_deref()))
    });
    match direction {
        Some(TextDirection::Rtl) => out.push_str(" dir=\"rtl\""),
        Some(TextDirection::Ltr) => out.push_str(" dir=\"ltr\""),
        None => {}
    }
    if let Some(a) = p.props.alignment {
        let token = match a {
            crate::Alignment::Start => "start",
            crate::Alignment::End => "end",
            crate::Alignment::Center => "center",
            crate::Alignment::Justify => "justify",
        };
        push_attr(out, "style", &format!("text-align:{token}"));
    }
    if let Some(id) = &p.style_id {
        push_attr(out, "data-nge-style", id);
    }
}

/// The element a (non-list) paragraph is written as: `h1`…`h6` for a
/// heading of outline level 1–6 ([`crate::DocumentTree::
/// outline_heading_level`], issue #714 — other applications see a
/// heading), else `p`.
fn paragraph_tag(p: &Paragraph, w: &Writer<'_>) -> &'static str {
    const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
    w.source
        .and_then(|d| d.outline_heading_level(p))
        .and_then(|lvl| HEADINGS.get(usize::from(lvl).checked_sub(1)?).copied())
        .unwrap_or("p")
}

/// Emit a paragraph as its element (`<p>` / `<hN>`) with inline-image
/// anchor support. Inline objects at byte offset `at` interrupt the text
/// walk: the segment up to `at` emits with its current style; the object
/// emits as an `<img>` (or footnote ref marker); the walk resumes from
/// the OBJECT REPLACEMENT CHARACTER's end.
fn emit_paragraph(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    let tag = paragraph_tag(p, w);
    out.push('<');
    out.push_str(tag);
    push_paragraph_attrs(p, w, out);
    out.push('>');
    emit_paragraph_content(p, w, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// A paragraph's runs, inline objects and (issue #714) hyperlinks: the
/// text is cut at every style-run and link boundary; each piece is
/// written with its run's style, inside an `<a href>` while a link (whose
/// target [`safe_link_target`] admits) covers it.
fn emit_paragraph_content(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    let len = p.text.len();
    let snap = |o: u32| p.snap_offset(o) as usize;
    let links: Vec<(usize, usize, String)> = p
        .links()
        .iter()
        .filter_map(|l| {
            let to = safe_link_target(&l.address)?.to_owned();
            Some((snap(l.start), snap(l.end), to))
        })
        .filter(|(s, e, _)| s < e)
        .collect();
    let mut cuts: Vec<usize> = vec![0, len];
    for r in &p.spans {
        cuts.extend([snap(r.start), snap(r.end)]);
    }
    for (s, e, _) in &links {
        cuts.extend([*s, *e]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let default = SpanStyle::default();
    let mut next_obj_idx = 0;
    let mut run_idx = 0;
    let mut open: Option<usize> = None;
    for piece in cuts.windows(2) {
        let (lo, hi) = (piece[0], piece[1]);
        if lo >= hi {
            continue;
        }
        /* Runs are sorted and disjoint: advance past the ones ending at
        or before this piece. */
        while p.spans.get(run_idx).is_some_and(|r| snap(r.end) <= lo) {
            run_idx += 1;
        }
        let own = p
            .spans
            .get(run_idx)
            .filter(|r| snap(r.start) <= lo)
            .map_or(&default, |r| &r.style);
        /* Issue #801 — the run says only the NAME of its character style. */
        let look = w.source.map_or(std::borrow::Cow::Borrowed(own), |doc| {
            doc.run_look(p.style_id.as_deref(), own)
        });
        let run = RunLook {
            look: &look,
            named: matches!(look, std::borrow::Cow::Owned(_)).then_some(own),
        };
        let link = links.iter().position(|(s, e, _)| *s <= lo && lo < *e);
        if link != open {
            if open.is_some() {
                out.push_str("</a>");
            }
            if let Some(i) = link {
                out.push_str("<a");
                push_attr(out, "href", &links[i].2);
                out.push('>');
            }
            open = link;
        }
        emit_styled_text_with_objects(p, &mut next_obj_idx, (lo, hi), run, w, out);
    }
    if open.is_some() {
        out.push_str("</a>");
    }
}

/// Issue #714 — the link target an `<a href>` may carry, written and read
/// alike: an internal `#bookmark`, a relative reference, or an absolute URL
/// whose scheme is `http`, `https`, `mailto`, `ftp` or `tel`. Anything else
/// (`javascript:`, `data:`, `vbscript:`, …) is no link at all — the text
/// survives, the target does not. Leading spaces / C0 controls are ignored
/// (as a browser's URL parser ignores them); a target holding any other
/// control character is refused outright — a browser drops tabs and line
/// breaks from a URL, so `java\nscript:` would otherwise pass as a
/// relative reference and run as `javascript:`.
pub fn safe_link_target(target: &str) -> Option<&str> {
    const SCHEMES: [&str; 5] = ["http", "https", "mailto", "ftp", "tel"];
    let t = target.trim_start_matches(|c: char| c <= ' ');
    if t.is_empty() || t.contains(['\t', '\n', '\r']) || t.chars().any(char::is_control) {
        return None;
    }
    match t.find([':', '/', '?', '#']) {
        Some(i) if t.as_bytes()[i] == b':' => {
            let scheme = &t[..i];
            SCHEMES
                .iter()
                .any(|s| s.eq_ignore_ascii_case(scheme))
                .then_some(t)
        }
        _ => Some(t),
    }
}

/// `text[lo..hi]`, both ends clamped to the text and snapped down to a
/// char boundary (an inverted range reads as empty). Issue #686 — the
/// serializer's second line: span / object offsets are held to the text on
/// every door (`check_text_offsets`; a restored snapshot by
/// `DocumentTree::repair_text_offsets`), but a clipboard copy must never
/// slice out of bounds or inside a character if one slips through.
fn text_slice(text: &str, lo: usize, hi: usize) -> &str {
    let snap = |o: usize| crate::snap_offset(text, u32::try_from(o).unwrap_or(u32::MAX)) as usize;
    let (lo, hi) = (snap(lo), snap(hi));
    text.get(lo..hi.max(lo)).unwrap_or("")
}

/// Walk `text[lo..hi]` segment by inline-object anchor. Each anchor
/// found in the range splits the text emit at `obj.at` and emits the
/// inline object inline (currently only `<img>` for `InlineKind::Image`).
fn emit_styled_text_with_objects(
    p: &Paragraph,
    next_obj_idx: &mut usize,
    (lo, hi): (usize, usize),
    run: RunLook<'_>,
    w: &mut Writer<'_>,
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
            emit_run(text_slice(&p.text, start, at), run, out);
        }
        emit_inline_object(obj, w, out);
        /* Skip the OBJECT REPLACEMENT CHARACTER (U+FFFC, 3 UTF-8 bytes). */
        let after = at.saturating_add(3).min(hi);
        start = after;
        *next_obj_idx += 1;
    }
    if start < hi {
        emit_run(text_slice(&p.text, start, hi), run, out);
    }
}

fn emit_inline_object(obj: &InlineObject, w: &mut Writer<'_>, out: &mut String) {
    match &obj.kind {
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
            framing,
        } => {
            /* Issue #191 — a cropped / turned picture: the frame is markup
            around an `<img>` of the WHOLE picture, whose size it then
            carries; the exact values ride `data-nge-*`. */
            let framed = crate::FramedImg::new(framing, *width_emu, *height_emu);
            let (w_px, h_px) = match &framed {
                Some(f) => (f.width_px, f.height_px),
                None => (emu_to_css_px(*width_emu), emu_to_css_px(*height_emu)),
            };
            if let Some(f) = &framed {
                out.push_str(&f.open);
            }
            /* Issue #579 — `src` carries the picture's bytes as a `data:`
            URI (the clipboard writer; [`to_clipboard_html`]), so another
            document or application gets the picture itself. `data-rel-id`
            / `data-media-key` keep the document-local pointer: a
            same-document paste resolves the image back to its blob
            without a second copy. The data-emu attributes carry the exact
            OOXML extents so the engine round-trips lossless without
            depending on the px↔EMU rounding. Issue #713 — the pointers
            are document-controlled strings: attribute-escaped. */
            out.push_str("<img src=\"");
            let embedded = w.embed_into(media_key.as_deref().unwrap_or(rel_id), out);
            out.push('"');
            push_attr(out, "data-rel-id", rel_id);
            /* Issue #188 — `rel_id` is part-scoped; the media key is what
            the pasted copy paints from. */
            if let Some(key) = media_key {
                push_attr(out, "data-media-key", key);
            }
            embedded.write_attrs(out);
            out.push_str(&format!(
                " data-width-emu=\"{width_emu}\" data-height-emu=\"{height_emu}\""
            ));
            out.push_str(&crate::FramedImg::data_attrs(framing));
            out.push_str(&format!(" width=\"{w_px}\" height=\"{h_px}\""));
            if let Some(f) = &framed {
                push_attr(out, "style", &f.style);
            }
            out.push_str("/>");
            if let Some(f) = &framed {
                out.push_str(f.close);
            }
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
                    escape_text_into(&sp.text.replace('\u{FFFC}', ""), out);
                }
            }
            out.push_str("</span>");
        }
        InlineKind::Symbol { font, char } => {
            /* Issue #357 — a symbol copies as its Unicode equivalent (a
            paste reads the character); the source font and code ride
            along as data attributes (issue #713: attribute-escaped). */
            out.push_str("<span");
            push_attr(out, "data-nge-sym-font", font);
            push_attr(out, "data-nge-sym-char", char);
            out.push('>');
            escape_text_into(
                &crate::run_content::symbol_char(font, char).to_string(),
                out,
            );
            out.push_str("</span>");
        }
        /* Issue #357 — a positional tab copies as a tab. */
        InlineKind::PositionalTab { .. } => out.push('\t'),
        InlineKind::Math { formula } => {
            crate::html_math::formula_html(formula, obj.source_xml.as_deref(), out);
        }
        /* Issue #860 — a horizontal line is HTML's own; a watermark
        belongs to the pages, not to the text that is copied. */
        InlineKind::HorizontalLine(l) => out.push_str(&l.to_html()),
        InlineKind::Watermark(_) => {}
    }
}

/// Render styled paragraphs as semantic HTML — one element per paragraph.
pub fn to_html(paras: &[Paragraph]) -> String {
    let mut out = String::new();
    let mut w = Writer::pointers_only();
    for p in paras {
        emit_paragraph(p, &mut w, &mut out);
    }
    out
}

/// A stroke as a CSS `border-*` shorthand value; `none` is the engine's
/// source of truth for "this edge is off". Read back by
/// [`parse_border_shorthand`].
pub(crate) fn border_css(stroke: &BorderStroke) -> String {
    let style = border_css_style(&stroke.style);
    if matches!(style, "none") {
        return style.to_string();
    }
    let px = eighth_pt_to_css_px(stroke.size_eighth_pt);
    let color = stroke
        .color
        .map(color_to_hex)
        .unwrap_or_else(|| "#000000".to_string());
    format!("{px}px {style} {color}")
}

/// The lines of a cell as CSS. A line across it (issue #988) has no CSS of
/// its own: Word and Excel write and read these two names.
pub fn push_cell_lines_css(b: &CellBorders, css: &mut String) {
    for (property, stroke) in [
        ("border-top", &b.top),
        ("border-left", &b.left),
        ("border-bottom", &b.bottom),
        ("border-right", &b.right),
        ("mso-diagonal-down", &b.tl2br),
        ("mso-diagonal-up", &b.tr2bl),
    ] {
        if let Some(stroke) = stroke {
            css.push_str(&format!("{property}:{};", border_css(stroke)));
        }
    }
}

/// CSS declarations for a cell's shading + per-edge borders, its vertical
/// alignment and (issue #716) a fixed width. Returns `None` when the cell
/// carries no styling (avoid an empty `style=""`).
fn cell_style_attr(props: &CellProperties) -> Option<String> {
    let mut css = String::new();
    if let Some(shade) = props.shading {
        /* OOXML alpha is opaque-ish; CSS treats `background-color`
        without alpha as opaque. Hex form is the most readable. */
        css.push_str(&format!("background-color:{};", color_to_hex(shade)));
    }
    if let Some(borders) = &props.borders {
        push_cell_lines_css(borders, &mut css);
    }
    match props.v_align {
        crate::VerticalAlign::Top => {}
        crate::VerticalAlign::Center => css.push_str("vertical-align:middle;"),
        crate::VerticalAlign::Bottom => css.push_str("vertical-align:bottom;"),
    }
    if let Some(crate::CellWidth::Dxa(tw)) = props.width {
        css.push_str(&format!("width:{};", twips_to_css_pt(tw)));
    }
    if css.is_empty() { None } else { Some(css) }
}

/// Twips as an exact CSS `pt` length (1 pt = 20 twips): `4513` →
/// `225.65pt`, read back by [`css_length_to_twips`] to the same twips.
pub(crate) fn twips_to_css_pt(tw: i32) -> String {
    let (whole, frac) = (tw / 20, (tw % 20).abs() * 5);
    if frac == 0 {
        format!("{whole}pt")
    } else {
        let sign = if tw < 0 && whole == 0 { "-" } else { "" };
        format!("{sign}{whole}.{frac:02}pt")
    }
}

/// Issue #716 — a table with its column grid (`<colgroup>`, exact
/// widths), every merge (`colspan` from `gridSpan`, `rowspan` from a
/// vertical merge — [`Table::row_spans`]; the cells a merge covers are
/// not written, as HTML wants) and its cells' styling. Issue #617 — the
/// table's own formatting (style, look, borders, width, …) and its rows'
/// ride along, and with a source document each cell carries the borders
/// and shading it PAINTS ([`crate::html_table`]).
fn emit_table(t: &Table, w: &mut Writer<'_>, out: &mut String) {
    let painted = w.source.map(|d| html_table::PaintedTable::new(t, d));
    out.push_str("<table");
    html_table::push_table_attrs(t, w.source, painted.as_ref(), out);
    out.push('>');
    let layout = match w.source {
        Some(d) => t.props.layout_in(&d.table_styles),
        None => t.props.layout,
    };
    let grid = match layout {
        crate::TableLayout::Autofit => std::borrow::Cow::Borrowed(&t.grid[..]),
        crate::TableLayout::Fixed => t.fixed_columns(crate::DEFAULT_A4_CONTENT_TWIPS),
    };
    if !grid.is_empty() {
        out.push_str("<colgroup>");
        for tw in grid.iter() {
            out.push_str("<col");
            push_attr(out, "style", &format!("width:{}", twips_to_css_pt(*tw)));
            out.push('>');
        }
        out.push_str("</colgroup>");
    }
    let spans = t.row_spans();
    for (r, (row, row_spans)) in t.rows.iter().zip(&spans).enumerate() {
        out.push_str("<tr");
        html_table::push_row_attrs(&row.props, painted.as_ref(), r, out);
        out.push('>');
        push_skipped_columns(row.props.grid_before, out);
        for (c, (cell, &rowspan)) in row.cells.iter().zip(row_spans).enumerate() {
            if rowspan == 0 {
                /* Covered by the merge's first cell above. */
                continue;
            }
            out.push_str("<td");
            if cell.props.grid_span > 1 {
                out.push_str(&format!(" colspan=\"{}\"", cell.props.grid_span));
            }
            if rowspan > 1 {
                out.push_str(&format!(" rowspan=\"{rowspan}\""));
            }
            let (shown, list) = html_table::painted_cell(&cell.props, painted.as_ref(), (r, c));
            if let Some(css) = cell_style_attr(&shown) {
                push_attr(out, "style", &css);
            }
            list.write(out);
            out.push('>');
            emit_blocks_into(&cell.blocks, w, out);
            out.push_str("</td>");
        }
        push_skipped_columns(row.props.grid_after, out);
        out.push_str("</tr>");
    }
    out.push_str("</table>");
}

/// Render a block sequence as semantic HTML — paragraphs become `<p>`,
/// tables become `<table>` with inline CSS for shading + borders so
/// the engine round-trips cell styling losslessly through the
/// clipboard. Inline images emit as `<img src="" data-rel-id=... width=H
/// height=W>` — the document-local pointer only; `data-width-emu` /
/// `data-height-emu` carry the exact OOXML extents. The clipboard uses
/// [`to_clipboard_html`], which also embeds the pictures' bytes and knows
/// the source document (list kinds, heading levels).
pub fn to_html_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    emit_blocks_into(blocks, &mut Writer::pointers_only(), &mut out);
    out
}

/// Issue #714 — paragraphs and tables in order, consecutive list
/// paragraphs as nested lists ([`OpenLists`]): `<ul>` / `<ol>` carrying
/// `data-nge-list="<numId>"`, one `<li>` per paragraph.
fn emit_blocks_into(blocks: &[Block], w: &mut Writer<'_>, out: &mut String) {
    let mut lists = OpenLists::default();
    for b in blocks {
        let item = match b {
            Block::Paragraph(p) => p.list_item.map(|it| (p, it)),
            Block::Table(_) => None,
        };
        let Some((p, item)) = item else {
            lists.close(out);
            match b {
                Block::Paragraph(p) => emit_paragraph(p, w, out),
                Block::Table(t) => emit_table(t, w, out),
            }
            continue;
        };
        let tag = list_tag(w.source, item.num_id, item.ilvl.min(8));
        let mut attributes = |own: bool, out: &mut String| {
            out.push_str(&format!(" data-nge-list=\"{}\"", item.num_id));
            w.push_list_id(item.num_id, out);
            if own
                && tag == "ol"
                && let Some(doc) = w.source
            {
                out.push_str(&number_attributes(doc, p, item));
            }
        };
        lists.next_item(item, tag, &mut attributes, out);
        push_paragraph_attrs(p, w, out);
        out.push('>');
        emit_paragraph_content(p, w, out);
    }
    lists.close(out);
}

/// Issue #579 — the clipboard's HTML flavour plus the picture blobs it
/// embeds.
#[derive(Debug, Clone, Default)]
pub struct ClipboardHtml {
    /// [`to_html_blocks`]'s markup, every picture's `src` a `data:` URI of
    /// its bytes while they fit the payload's budget.
    pub html: String,
    /// `(media key, blob)` of every picture embedded in `html`, once per
    /// key, in document order — what the shell may put on the clipboard
    /// as a picture flavour of its own.
    pub media: Vec<(String, ImageBlob)>,
}

/// Issue #579 — [`to_html_blocks`] for the clipboard: each picture's
/// bytes ride its `<img src="data:…">`, looked up in `source`'s media (the
/// document the blocks were copied from — the REAL tree, whose blobs a
/// story's synthetic tree does not hold), so a paste into another
/// document or application gets the picture, not a key that names nothing
/// there. The payload embeds at most [`MAX_CLIPBOARD_MEDIA_BYTES`] of
/// picture bytes in all; a picture past that budget, one whose format is
/// not [`crate::media::EMBEDDABLE_IMAGE_TYPES`], or one with no blob is
/// copied by its key only and says why (`data-nge-media="too-large"` /
/// `"unsupported"` / `"missing"`), with `data-nge-media-fp` — the blob's
/// [`media_fingerprint`] — so a paste elsewhere can tell when the key names
/// another picture there. Issue #714 — `source` also says which lists are
/// bulleted (`<ul>`) or numbered (`<ol>`) and which paragraphs are
/// headings (`<h1>`…`<h6>`).
pub fn to_clipboard_html(blocks: &[Block], source: &crate::DocumentTree) -> ClipboardHtml {
    let mut w = Writer {
        source: Some(source),
        embed: true,
        budget: MAX_CLIPBOARD_MEDIA_BYTES,
        embedded: Vec::new(),
        fragment: blocks,
        named: Vec::new(),
    };
    let mut html = String::new();
    emit_blocks_into(blocks, &mut w, &mut html);
    ClipboardHtml {
        html,
        media: w.embedded,
    }
}

/// What the HTML writer knows of the document it writes from: the
/// source tree (issue #579: picture bytes; issue #714: list formats,
/// heading levels) and how many picture bytes it may still embed.
struct Writer<'a> {
    /// `None` writes pointers only (the pre-#579 `src=""` form), lists
    /// as `<ul>` and no heading elements.
    source: Option<&'a crate::DocumentTree>,
    /// Embed picture bytes (the clipboard writer).
    embed: bool,
    /// Picture bytes the payload may still embed.
    budget: usize,
    /// Every embedded `(key, blob)`, once per key.
    embedded: Vec<(String, ImageBlob)>,
    /// All that is copied, table cells included.
    fragment: &'a [Block],
    /// The lists whose `data-nge-list-id` is written: their first element
    /// carries it.
    named: Vec<u32>,
}

/// What [`Writer::embed_into`] wrote for one picture.
enum Embedded {
    /// Pointers only were asked for.
    PointerOnly,
    /// `src` is the picture's `data:` URI.
    Inline,
    /// The key names no blob (or an empty one).
    Missing,
    /// Copied by key only: the format is not embeddable.
    Unsupported(u64),
    /// Copied by key only: past the payload's budget.
    TooLarge(u64),
}

impl Writer<'_> {
    fn pointers_only() -> Self {
        Writer {
            source: None,
            embed: false,
            budget: 0,
            embedded: Vec::new(),
            fragment: &[],
            named: Vec::new(),
        }
    }

    /// Issue #970 — how to recognise the list `num_id` where the fragment
    /// is pasted, once per list.
    fn push_list_id(&mut self, num_id: u32, out: &mut String) {
        if self.named.contains(&num_id) {
            return;
        }
        self.named.push(num_id);
        if let Some(id) = self
            .source
            .and_then(|doc| crate::html_list::list_id(doc, num_id, self.fragment))
        {
            push_attr(out, "data-nge-list-id", &id);
        }
    }

    /// Write the `src` value for the picture `key` names.
    fn embed_into(&mut self, key: &str, out: &mut String) -> Embedded {
        let Some(media) = self.source.filter(|_| self.embed).map(|d| &d.media) else {
            return Embedded::PointerOnly;
        };
        let Some(blob) = media.get(key).filter(|b| !b.data.is_empty()) else {
            return Embedded::Missing;
        };
        let fp = media_fingerprint(&blob.data);
        let Some(mime) = embeddable_image_type(&blob.content_type) else {
            return Embedded::Unsupported(fp);
        };
        if blob.data.len() > self.budget {
            return Embedded::TooLarge(fp);
        }
        self.budget -= blob.data.len();
        out.push_str("data:");
        out.push_str(mime);
        out.push_str(";base64,");
        crate::base64::encode_into(&blob.data, out);
        if !self.embedded.iter().any(|(k, _)| k == key) {
            self.embedded.push((key.to_string(), blob.clone()));
        }
        Embedded::Inline
    }
}

impl Embedded {
    /// The attributes saying why a picture travels by key only.
    fn write_attrs(&self, out: &mut String) {
        let (why, fp) = match self {
            Embedded::PointerOnly | Embedded::Inline => return,
            Embedded::Missing => ("missing", None),
            Embedded::Unsupported(fp) => ("unsupported", Some(fp)),
            Embedded::TooLarge(fp) => ("too-large", Some(fp)),
        };
        out.push_str(" data-nge-media=\"");
        out.push_str(why);
        out.push('"');
        if let Some(fp) = fp {
            out.push_str(&format!(" data-nge-media-fp=\"{fp:016x}\""));
        }
    }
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
/// HTML), in which case it runs to the next whitespace. Character
/// references in the value are decoded (issue #713: the writer escapes
/// every attribute value, so `&quot;` / `&amp;` must read back as `"` /
/// `&` — a link's `?a=1&amp;b=2` is `?a=1&b=2`).
pub(crate) fn extract_attr(body: &str, name: &str) -> Option<String> {
    extract_attr_raw(body, name).map(decode_entities)
}

/// [`extract_attr`] without the character-reference decoding.
fn extract_attr_raw<'b>(body: &'b str, name: &str) -> Option<&'b str> {
    /* Issue #579 - matched in place ([`find_ci`]), never on a lowered
    copy of the whole tag: an `<img>` body carries its picture's megabytes
    of base64 and is searched once per attribute. `name` is a lower-case
    ASCII literal, so a match starts and ends on char boundaries. */
    let mut from = 0;
    while let Some(rel) = find_ci(&body[from..], name) {
        let at = from + rel;
        let after = at + name.len();
        let pre_ok = at == 0 || body.as_bytes()[at - 1].is_ascii_whitespace();
        let eq = body[after..].trim_start();
        if pre_ok && eq.starts_with('=') {
            let v = eq[1..].trim_start();
            let quote = v.chars().next()?;
            if quote == '"' || quote == '\'' {
                let end = v[1..].find(quote)?;
                return Some(&v[1..1 + end]);
            }
            let end = v.find(|c: char| c.is_ascii_whitespace()).unwrap_or(v.len());
            if end > 0 {
                return Some(&v[..end]);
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
        /* Issue #781 - a computed-style dump marks some values
        `!important`: a priority, not part of the value. */
        let v = v
            .get(..v.len().saturating_sub("!important".len()))
            .filter(|_| {
                v.len() >= "!important".len()
                    && v[v.len() - "!important".len()..].eq_ignore_ascii_case("!important")
            })
            .map_or(v, str::trim_end);
        match k.as_str() {
            "color" => s.color = parse_css_color(v),
            "background-color" | "background" => s.bg_color = css_background_color(v),
            "font-family" => s.font_family = css_font_family(v),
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
                (`f32::from_str` takes `NaN` / `inf`) is no size at all.
                Issue #781 - in POINTS: a `px` size is 3/4 of its number. */
                if let Some(pt) = css_font_size_pt(v) {
                    s.font_size = Some(crate::clamp_font_size_pt(pt));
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
pub(crate) fn is_dir_container(name: &str) -> bool {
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

/// One open block container (`p`, `li`, `h1`, `div`, `ul`, `td`, …) and
/// what it declares for the paragraphs inside it. Every container is
/// pushed — declaring something or not — so its end tag pops exactly it.
#[derive(Default)]
struct BlockFrame {
    tag: String,
    /// `dir` / CSS `direction` (issue #339): `Some(None)` is `dir="auto"`.
    dir: Option<Option<TextDirection>>,
    /// Issue #714 — CSS `text-align` (or the legacy `align` attribute).
    align: Option<CssAlign>,
    /// Issue #714 — the paragraph style: `data-nge-style`, else a heading
    /// element's `HeadingN`.
    style: Option<String>,
    /// Issue #714 — a `<ul>` / `<ol>`: numbered?, and the source list
    /// (`data-nge-list`, our own clipboard).
    list: Option<(bool, Option<u32>)>,
    /// Issue #749 — a Word list paragraph (`style="mso-list:l0 level2
    /// lfo1"`).
    mso_list: Option<MsoList>,
    /// Issue #981 — Word's hidden text: what is in it, marks included
    /// (its own declaration, or the container's around it).
    hides: bool,
}

/// Issue #749 — Word's list membership of a paragraph in its clipboard /
/// "Save as Web Page" HTML: `mso-list: l<list> level<level> lfo<lfo>`.
/// Word writes no `<ul>` / `<ol>`: every item is a `<p class=MsoListParagraph…>`,
/// its kind is declared per level in the `<style>` sheet (`@list l0:level1
/// { mso-level-number-format: bullet; … }`, [`mso_list_kinds`]) and `lfo`
/// names the list instance (a restarted list is another `lfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MsoList {
    list: u32,
    /// 1-based, as Word writes it.
    level: u8,
    lfo: u32,
}

/// The [`MsoList`] a CSS declaration list declares, or `None` (no
/// `mso-list`, or `mso-list: none` / `Ignore` / `skip`).
fn declared_mso_list(css: &str) -> Option<MsoList> {
    let value = css.split(';').find_map(|decl| {
        let (k, v) = decl.split_once(':')?;
        k.trim().eq_ignore_ascii_case("mso-list").then_some(v)
    })?;
    let mut list = None;
    let mut level = 1u8;
    let mut lfo = 0u32;
    for tok in value.split_ascii_whitespace() {
        let tok = tok.to_ascii_lowercase();
        let number = |prefix: &str| tok.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
        if let Some(n) = number("level") {
            level = n.clamp(1, 9) as u8;
        } else if let Some(n) = number("lfo") {
            lfo = n;
        } else if let Some(n) = number("l") {
            list = Some(n);
        }
    }
    Some(MsoList {
        list: list?,
        level,
        lfo,
    })
}

/// Issue #749 — `true` for a CSS declaration list holding
/// `mso-list: Ignore`: Word's list marker text (`·`, `1.`, `o` + padding)
/// for applications that do not draw list markers. The engine draws the
/// marker from the numbering, so that text is dropped.
fn declares_mso_list_ignore(css: &str) -> bool {
    css.split(';').any(|decl| {
        decl.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("mso-list") && v.trim().eq_ignore_ascii_case("ignore")
        })
    })
}

/// Issue #749 — the kind of every Word list level the fragment's `<style>`
/// sheets declare: `(list, level) -> bulleted?` from `@list l0:level1 {
/// mso-level-number-format: bullet; … }`. A level the sheet does not
/// declare (or declares without a number format: Word's default is
/// decimal) is numbered.
fn mso_list_kinds(html: &str) -> HashMap<(u32, u8), bool> {
    let mut kinds = HashMap::new();
    let mut from = 0;
    while let Some(rel) = find_ci(&html[from..], "<style") {
        let open = from + rel;
        let Some(gt) = html[open..].find('>') else {
            break;
        };
        let body_start = open + gt + 1;
        let body_end =
            find_ci(&html[body_start..], "</style").map_or(html.len(), |e| body_start + e);
        read_list_rules(&html[body_start..body_end], &mut kinds);
        from = body_end;
        if from >= html.len() {
            break;
        }
    }
    kinds
}

/// [`mso_list_kinds`] over one style sheet's text.
fn read_list_rules(css: &str, kinds: &mut HashMap<(u32, u8), bool>) {
    let mut rest = css;
    while let Some(at) = find_ci(rest, "@list") {
        rest = &rest[at + "@list".len()..];
        let Some(open) = rest.find('{') else {
            break;
        };
        let selector = rest[..open].trim().to_ascii_lowercase();
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
        let block = &rest[open + 1..close];
        rest = &rest[close..];
        /* `l0:level1` — a list-wide rule (`l0`) says nothing of a level. */
        let Some((list, level)) = selector.split_once(':') else {
            continue;
        };
        let (Some(list), Some(level)) = (
            list.trim()
                .strip_prefix('l')
                .and_then(|n| n.parse::<u32>().ok()),
            level
                .trim()
                .strip_prefix("level")
                .and_then(|n| n.parse::<u8>().ok()),
        ) else {
            continue;
        };
        let bullet = block.split(';').any(|decl| {
            decl.split_once(':').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("mso-level-number-format")
                    && matches!(v.trim().to_ascii_lowercase().as_str(), "bullet" | "image")
            })
        });
        kinds.insert((list, level), bullet);
    }
}

impl BlockFrame {
    /// The frame a start tag `name` (body `body`) opens.
    fn open(name: &str, body: &str) -> Self {
        let heading = match name.as_bytes() {
            [b'h', d @ b'1'..=b'6'] => Some(format!("Heading{}", char::from(*d))),
            _ => None,
        };
        let style = extract_attr(body, "data-nge-style")
            .filter(|s| !s.is_empty())
            .or(heading);
        let list = matches!(name, "ul" | "ol").then(|| {
            let source = extract_attr(body, "data-nge-list").and_then(|v| v.trim().parse().ok());
            (name == "ol", source)
        });
        let mso_list = extract_attr(body, "style")
            .as_deref()
            .and_then(declared_mso_list);
        BlockFrame {
            tag: name.to_string(),
            dir: declared_direction(body),
            align: declared_alignment(body),
            style,
            list,
            mso_list,
            hides: tag_hides(body) == Hiding::Text,
        }
    }
}

/// A CSS `text-align` value: logical (`start` / `end`), physical (`left`
/// / `right`, resolved against the paragraph's direction) or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CssAlign {
    Start,
    End,
    Left,
    Right,
    Center,
    Justify,
}

/// The alignment a start tag declares: CSS `text-align`, else the legacy
/// `align` attribute (`<p align=center>`, Word's clipboard HTML).
fn declared_alignment(body: &str) -> Option<CssAlign> {
    let parse = |v: &str| match v.trim().to_ascii_lowercase().as_str() {
        "start" => Some(CssAlign::Start),
        "end" => Some(CssAlign::End),
        "left" => Some(CssAlign::Left),
        "right" => Some(CssAlign::Right),
        "center" | "middle" => Some(CssAlign::Center),
        "justify" => Some(CssAlign::Justify),
        _ => None,
    };
    extract_attr(body, "style")
        .and_then(|css| {
            css.split(';').find_map(|decl| {
                let (k, v) = decl.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case("text-align")
                    .then(|| parse(v))?
            })
        })
        .or_else(|| extract_attr(body, "align").and_then(|v| parse(&v)))
}

/// Issue #714 — the first strong direction of `text`, for reading a
/// physical `text-align: left / right` on a paragraph that declares no
/// direction (Google Docs writes `right` on an Arabic paragraph): a
/// character of the Hebrew / Arabic / Syriac / Thaana / NKo blocks (and
/// their presentation forms) is right-to-left, any other letter
/// left-to-right. A reading of foreign markup only — never a paragraph's
/// layout direction (that is the bidi pipeline's, `.claude/rules/render.md`).
fn first_strong_is_rtl(text: &str) -> bool {
    text.chars()
        .find_map(|c| {
            let rtl = matches!(u32::from(c),
                0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x1_0800..=0x1_0FFF | 0x1_E800..=0x1_EFFF);
            (rtl || c.is_alphabetic()).then_some(rtl)
        })
        .unwrap_or(false)
}

/// Bake the current paragraph with what its open containers declare
/// (innermost first): its direction (issue #339 — an explicit, DIRECT
/// direction, so `ApplyStyle` keeps it, issue #218, and the `.docx`
/// writer emits `<w:bidi>`), and, issue #714, its alignment (direct), its
/// paragraph style, and — inside a list item — its list membership at the
/// list's nesting depth. The target's style cascade then re-derives the
/// resolved properties ([`HtmlTarget::cascade`]).
fn finish_paragraph(
    cur: &mut ParaBuilder,
    frames: &[BlockFrame],
    target: &mut HtmlTarget<'_>,
) -> Option<Paragraph> {
    let mut p = cur.finish()?;
    if frames.last().is_some_and(|f| f.hides) {
        p.mark_style = Some(Box::new(hidden_text()));
    }
    let declared = frames.iter().rev().find_map(|f| f.dir).flatten();
    if let Some(d) = declared {
        p.props.direction = Some(d);
        p.direct_overrides.direction = Some(d);
    }
    if let Some(align) = frames.iter().rev().find_map(|f| f.align) {
        let rtl =
            declared.map_or_else(|| first_strong_is_rtl(&p.text), |d| d == TextDirection::Rtl);
        let a = match align {
            CssAlign::Start => Alignment::Start,
            CssAlign::End => Alignment::End,
            CssAlign::Center => Alignment::Center,
            CssAlign::Justify => Alignment::Justify,
            CssAlign::Left if rtl => Alignment::End,
            CssAlign::Left => Alignment::Start,
            CssAlign::Right if rtl => Alignment::Start,
            CssAlign::Right => Alignment::End,
        };
        p.props.alignment = Some(a);
        p.direct_overrides.alignment = Some(a);
    }
    p.style_id = frames.iter().rev().find_map(|f| f.style.clone());
    /* A list item: an `<li>` open inside the innermost list. Its level is
    the list nesting depth. */
    let item_or_list = frames
        .iter()
        .rev()
        .find(|f| f.tag == "li" || f.list.is_some());
    let mut list = None;
    if item_or_list.is_some_and(|f| f.tag == "li")
        && let Some((ordered, source)) = frames.iter().rev().find_map(|f| f.list)
    {
        let depth = frames.iter().filter(|f| f.list.is_some()).count();
        let level = depth.saturating_sub(1).min(8) as u8;
        let source = source.map_or(FragmentList::Unnamed, FragmentList::Own);
        list = target.list_item(ordered, level, source, p.style_id.as_deref());
    } else if let Some(mso) = frames.iter().rev().find_map(|f| f.mso_list) {
        /* Issue #749 — a Word list paragraph: its level is Word's
        (1-based), its kind the style sheet's. */
        let ordered = !target
            .mso_lists
            .get(&(mso.list, mso.level))
            .copied()
            .unwrap_or(false);
        list = target.list_item(
            ordered,
            mso.level - 1,
            FragmentList::Word {
                list: mso.list,
                lfo: mso.lfo,
            },
            p.style_id.as_deref(),
        );
    }
    target.cascade(&mut p, list);
    Some(p)
}

/// Byte offset of the first ASCII-case-insensitive occurrence of `needle`
/// (a lower-case ASCII literal) in `hay`: `hay.to_ascii_lowercase()
/// .find(needle)` without the copy. Issue #579 - a pasted fragment carries
/// its pictures' megabytes of base64, and the table walk searches the rest
/// of the markup once per table / row / cell.
pub(crate) fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    hay.as_bytes()
        .windows(n.len())
        .position(|w| w.eq_ignore_ascii_case(n))
}

/// [`find_ci`] from the end (`rfind`).
fn rfind_ci(hay: &str, needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(hay.len());
    }
    hay.as_bytes()
        .windows(n.len())
        .rposition(|w| w.eq_ignore_ascii_case(n))
}

/// Byte index just past the first case-insensitive `</name ...>` at or
/// after `from`, or `None` when the element is never closed.
pub(crate) fn skip_past_close(html: &str, from: usize, name: &str) -> Option<usize> {
    let rest = &html[from..];
    let at = find_ci(rest, &format!("</{name}"))?;
    let gt = rest[at..].find('>')?;
    Some(from + at + gt + 1)
}

/// Object replacement character used as the anchor byte for an inline
/// object inside a paragraph's `text`. Mirrors `engine::OBJECT_REPLACE`.
const OBJECT_REPLACE: char = '\u{FFFC}';

/// Issue #579 — where the pictures an HTML fragment carries land: the
/// TARGET document's media map plus the blobs this parse registers in it.
/// A picture's `src="data:…"` (our own clipboard, Word, a browser, another
/// editor) is decoded through [`crate::media::decode_image_data_uri`] and registered
/// under a key minted in the target ([`mint_media_key`]) — unless the
/// fragment's own key still names those very bytes there (a paste back
/// into the document it was copied from keeps its pointer, no second
/// copy). A picture with no usable `src` keeps its key (`data-rel-id` /
/// `data-media-key`, the pre-#579 form, also what a picture over the
/// clipboard's size budget travels as) where that key names a blob in the
/// target — and, when its `data-nge-media-fp` says which blob, that very
/// one; otherwise it is dropped rather than left as a picture with no
/// bytes (or painted as another one).
struct HtmlMedia<'a> {
    /// The target's media; `None` resolves keys only (no `data:` decode).
    existing: Option<&'a HashMap<String, ImageBlob>>,
    /// Blobs this parse registered, under their new keys, in document
    /// order (one entry per distinct picture).
    added: Vec<(String, ImageBlob)>,
    /// Issue #616 — every `<img>` that resolved to no picture, and why.
    skipped: Vec<PictureSkip>,
}

impl<'a> HtmlMedia<'a> {
    /// `(rel_id, media_key)` for the picture an `<img>` body describes, or
    /// `None` when it names no picture this document can hold.
    fn resolve(&mut self, body: &str) -> Option<(String, Option<String>)> {
        let rel = extract_attr(body, "data-rel-id");
        let key = extract_attr(body, "data-media-key");
        let Some(existing) = self.existing else {
            return Some((rel?, key));
        };
        let named = key
            .as_deref()
            .or(rel.as_deref())
            .and_then(|k| existing.get(k));
        let src = extract_attr(body, "src");
        let decoded = src.as_deref().map(check_image_data_uri);
        if let Some(Ok(blob)) = decoded {
            if let Some(rel) = rel
                && named.is_some_and(|here| here.data == blob.data)
            {
                return Some((rel, key));
            }
            return Some((self.register(blob), None));
        }
        /* Key only: the pointer is good only where it names a blob (a
        picture with none would paint as the placeholder for ever and save
        as an `r:embed` no relationship resolves) — and the SAME blob, when
        the source stamped its fingerprint. */
        let fingerprint = extract_attr(body, "data-nge-media-fp")
            .and_then(|v| u64::from_str_radix(v.trim(), 16).ok());
        if let (Some(rel), Some(here)) = (rel, named)
            && fingerprint.is_none_or(|fp| media_fingerprint(&here.data) == fp)
        {
            return Some((rel, key));
        }
        /* Issue #616 — dropped, and the reply will say why. */
        let refusal = decoded.and_then(Result::err);
        self.skipped
            .push(picture_skip(body, src.as_deref(), refusal));
        None
    }

    /// Register `blob` under a fresh key (one key per distinct picture of
    /// the fragment).
    fn register(&mut self, blob: ImageBlob) -> String {
        if let Some((k, _)) = self.added.iter().find(|(_, b)| b.data == blob.data) {
            return k.clone();
        }
        let existing = self.existing;
        let added = &self.added;
        let key = mint_media_key(existing.map_or(0, HashMap::len) + added.len(), |k| {
            existing.is_some_and(|m| m.contains_key(k)) || added.iter().any(|(a, _)| a == k)
        });
        self.added.push((key.clone(), blob));
        key
    }
}

/// Issue #616 — why an `<img>` (body `body`, `src` value `src`, its
/// `data:` refusal `refusal`) resolved to no picture: the reason the
/// copying editor stamped (`data-nge-media`), else what the `src` is.
fn picture_skip(body: &str, src: Option<&str>, refusal: Option<DataUriRefusal>) -> PictureSkip {
    match extract_attr(body, "data-nge-media")
        .as_deref()
        .map(str::trim)
    {
        Some("too-large") => return PictureSkip::TooLarge,
        Some("unsupported") => return PictureSkip::UnsupportedFormat,
        Some("missing") => return PictureSkip::NoData,
        _ => {}
    }
    match refusal {
        Some(DataUriRefusal::TooLarge) => return PictureSkip::TooLarge,
        Some(DataUriRefusal::Unsupported) => return PictureSkip::UnsupportedFormat,
        Some(DataUriRefusal::NotDataUri) | None => {}
    }
    let src = src.map(str::trim).unwrap_or("");
    if src.is_empty() {
        return PictureSkip::NoData;
    }
    let scheme = src.split_once(':').map(|(scheme, _)| scheme).filter(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    });
    let web = scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"))
        /* A protocol-relative `//host/a.png` is a web address too. */
        || src.starts_with("//");
    if web {
        PictureSkip::WebAddress
    } else {
        PictureSkip::LinkedFile
    }
}

/// Issue #714 — the document an HTML fragment is adopted INTO (a paste
/// target, or the fresh document a `.html` file opens as), and what the
/// adoption adds to it:
///
/// - pictures (issue #579): a `data:` picture is registered under a key
///   minted in the target;
/// - lists: a `<ul>` / `<ol>` item becomes a list paragraph at its nesting
///   depth. The list a fragment names (`data-nge-list`, our own clipboard)
///   is kept where it is the target's own (issue #970,
///   `data-nge-list-id`) and of the same kind at that level (a paste back
///   into the same document continues its list); otherwise the target gets
///   a list of the item's kind through
///   [`crate::numbering::NumberingDefinitions::start_new_list`] —
///   the definition the Bullets / Numbering commands use — once per list
///   of the fragment;
/// - paragraph formatting: every parsed paragraph's resolved `props` are
///   re-derived through the target's style cascade (its style id — a
///   heading's `HeadingN` — then what the markup set directly), as for any
///   paragraph the engine mints (#560);
/// - character styles (issue #801, [`html_char_style`]): text keeps the one it
///   was copied with where the target knows it, a Word built-in the target
///   lacks coming with its definition.
///
/// A target-less parse ([`from_html`], [`from_html_blocks`]) keeps picture
/// pointers only and makes no list paragraphs (there is no numbering to
/// name).
pub struct HtmlTarget<'a> {
    media: HtmlMedia<'a>,
    /// Issue #858 — what reads a formula our own copy carries; `None`: its
    /// linear text is pasted.
    formulas: Option<crate::html_math::FormulaReader>,
    /// The document adopted into: its styles cascade the parsed paragraphs.
    doc: Option<&'a crate::DocumentTree>,
    /// The target's numbering, as list adoption grows it; `None`: no lists.
    numbering: Option<Arc<NumberingDefinitions>>,
    /// `(fragment list, ordered) -> target numId`, one per fragment list.
    lists: Vec<((FragmentList, bool), u32)>,
    /// Issue #970 — the numIds the fragment says how to recognise: is it
    /// this document's list of that number? One the fragment only numbers
    /// (an older copy) is taken as before.
    own_lists: HashMap<u32, bool>,
    /// A list adoption added a definition to `numbering`.
    numbering_grew: bool,
    /// Issue #749 — the fragment's Word list levels and their kinds
    /// ([`mso_list_kinds`]: `(list, level) -> bulleted?`).
    mso_lists: HashMap<(u32, u8), bool>,
    /// Issue #801 — the target with the built-in character styles the
    /// fragment needs.
    styled: Option<crate::DocumentTree>,
    /// Issue #801 — each character style the fragment names: the target's id
    /// for it, `None` where the target knows no such style.
    character_styles: HashMap<String, Option<String>>,
}

/// Issue #749 — which list of the FRAGMENT a list item belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FragmentList {
    /// A `<ul>` / `<ol>` that names none.
    Unnamed,
    /// `data-nge-list`: a numId of the document it was copied from (our
    /// own clipboard) — kept where the target defines it alike.
    Own(u32),
    /// Word's `mso-list: l<list> … lfo<lfo>` — names nothing in the target.
    Word { list: u32, lfo: u32 },
}

/// Issue #616 — why a picture of an adopted fragment did not come across
/// ([`HtmlAdoption::skipped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PictureSkip {
    /// Too large to cross the clipboard: the copy carried it by key only
    /// (`data-nge-media="too-large"`, over
    /// [`MAX_CLIPBOARD_MEDIA_BYTES`]), or a `data:` picture over that bound.
    TooLarge,
    /// A format the paste does not take (EMF / WMF / TIFF / BMP / SVG, …:
    /// `data-nge-media="unsupported"`, or such a `data:` URI), or a `data:`
    /// payload that does not decode.
    UnsupportedFormat,
    /// Issue #614 — `src` is a web address (`http:` / `https:`). The
    /// editor does not download pictures: the page is cross-origin
    /// isolated (`Cross-Origin-Embedder-Policy: require-corp`), so a
    /// picture from a server that sends no CORS / CORP headers cannot be
    /// read at all, and a paste must not reach out to the network on the
    /// user's behalf. The picture is reported instead.
    WebAddress,
    /// Issue #614 — `src` names a file the page cannot read: Word's
    /// `file:///…/clip_image001.png` temp file, an e-mail's `cid:`
    /// attachment, a `blob:` URL of another page, a relative path.
    LinkedFile,
    /// No picture data at all: no `src` and a media key that names no
    /// picture here (or another one).
    NoData,
}

/// What [`HtmlTarget::finish`] hands back for the target document.
#[derive(Debug, Default)]
pub struct HtmlAdoption {
    /// The blobs to add to the target's media map, keyed as the parsed
    /// pictures name them (issue #579).
    pub media: Vec<(String, ImageBlob)>,
    /// The target's numbering with the lists the fragment needed — `None`
    /// when it needed none the target lacked.
    pub numbering: Option<Arc<NumberingDefinitions>>,
    /// Issue #801 — the target with the character styles the fragment needed
    /// ([`crate::DocumentTree::adopt_styles_of`]); `None` when it lacked none.
    pub styled: Option<crate::DocumentTree>,
    /// Issue #616 — the pictures the fragment carried that did not come
    /// across, counted per reason (in [`PictureSkip`] order; no entry for a
    /// reason with none).
    pub skipped: Vec<(PictureSkip, u32)>,
}

impl<'a> HtmlTarget<'a> {
    /// Adopt into `doc`: its media, numbering and style cascade.
    pub fn new(doc: &'a crate::DocumentTree) -> Self {
        HtmlTarget {
            doc: Some(doc),
            numbering: Some(doc.numbering.clone()),
            ..Self::media_only(&doc.media)
        }
    }

    /// Read the formulas a copy of ours carries through `reader` (issue
    /// #858).
    pub fn with_formula_reader(mut self, reader: crate::html_math::FormulaReader) -> Self {
        self.formulas = Some(reader);
        self
    }

    /// Adopt pictures only, into a document whose media map is `existing`
    /// (no lists, no style cascade).
    pub fn media_only(existing: &'a HashMap<String, ImageBlob>) -> Self {
        let mut target = Self::pointers_only();
        target.media.existing = Some(existing);
        target
    }

    /// Keys only — the pre-#579 parse ([`from_html`], [`from_html_blocks`]).
    fn pointers_only() -> Self {
        HtmlTarget {
            media: HtmlMedia {
                existing: None,
                added: Vec::new(),
                skipped: Vec::new(),
            },
            formulas: None,
            doc: None,
            numbering: None,
            lists: Vec::new(),
            own_lists: HashMap::new(),
            numbering_grew: false,
            mso_lists: HashMap::new(),
            styled: None,
            character_styles: HashMap::new(),
        }
    }

    /// What the target must take on before the parsed blocks are spliced
    /// in.
    pub fn finish(self) -> HtmlAdoption {
        let mut skipped: Vec<(PictureSkip, u32)> = Vec::new();
        for why in self.media.skipped {
            match skipped.iter_mut().find(|(w, _)| *w == why) {
                Some((_, n)) => *n += 1,
                None => skipped.push((why, 1)),
            }
        }
        skipped.sort();
        HtmlAdoption {
            media: self.media.added,
            numbering: self.numbering.filter(|_| self.numbering_grew),
            styled: self.styled,
            skipped,
        }
    }

    /// Issue #749 — read the list levels the `<style>` sheets of `html`
    /// declare (Word's `@list` rules), once per fragment, before its
    /// paragraphs are parsed.
    fn read_style_sheets(&mut self, html: &str) {
        if self.numbering.is_some() {
            self.mso_lists = mso_list_kinds(html);
        }
    }

    /// Issue #970 — a list element of the fragment says how to recognise
    /// the list `num_id` it was copied from (its first element does).
    fn note_list_id(&mut self, num_id: u32, body: &str) {
        if let Some(doc) = self.doc
            && let Some(id) = extract_attr(body, "data-nge-list-id")
        {
            self.own_lists
                .entry(num_id)
                .or_insert_with(|| crate::html_list::is_same_list(doc, num_id, &id));
        }
    }

    /// The target list item for an item of an `ordered` (`<ol>`) or
    /// bulleted list at `level`, whose fragment list is `source`; `style`
    /// is the item's paragraph style.
    ///
    /// Issue #970 — a list of another document is a list of its own here,
    /// except where the item's style binds one: a numbered heading pasted
    /// into a document whose headings are numbered is the next of those.
    fn list_item(
        &mut self,
        ordered: bool,
        level: u8,
        source: FragmentList,
        style: Option<&str>,
    ) -> Option<ListItem> {
        let numbering = self.numbering.as_mut()?;
        let same_kind = |numbering: &NumberingDefinitions, id: u32| {
            numbering.level_for(id, level).is_some_and(|lvl| {
                matches!(lvl.num_fmt, crate::numbering::NumFmt::Bullet) != ordered
            })
        };
        let own = match source {
            FragmentList::Own(id) if self.own_lists.get(&id).copied().unwrap_or(true) => Some(id),
            _ => None,
        };
        if own.is_none()
            && source != FragmentList::Unnamed
            && let Some(doc) = self.doc.filter(|_| style.is_some())
            && let Some(bound) = doc
                .style_cascade()
                .para(&doc.style_defaults, style)
                .list_binding()
            && same_kind(numbering, bound.num_id)
        {
            return Some(ListItem {
                num_id: bound.num_id,
                ilvl: level.min(8),
            });
        }
        let key = (source, ordered);
        let num_id = match self.lists.iter().find(|(k, _)| *k == key) {
            Some(&(_, id)) => id,
            None => {
                let id = match own.filter(|&id| same_kind(numbering, id)) {
                    Some(id) => id,
                    None => {
                        let before = numbering.num_instances.len();
                        let id = Arc::make_mut(numbering).start_new_list(if ordered {
                            crate::numbering::ListSynthesisKind::Number
                        } else {
                            crate::numbering::ListSynthesisKind::Bullet
                        });
                        self.numbering_grew |= numbering.num_instances.len() != before;
                        id
                    }
                };
                self.lists.push((key, id));
                id
            }
        };
        Some(ListItem {
            num_id,
            ilvl: level.min(8),
        })
    }

    /// The target's id for the character style `id` of the fragment, its
    /// definition added when it is a Word built-in the target lacks; `None`
    /// when the target knows no such style.
    pub(crate) fn character_style(&mut self, id: &str) -> Option<String> {
        if let Some(known) = self.character_styles.get(id) {
            return known.clone();
        }
        let known = self.adopt_character_style(id);
        self.character_styles.insert(id.to_owned(), known.clone());
        known
    }

    fn adopt_character_style(&mut self, id: &str) -> Option<String> {
        let doc = self.styled.as_ref().or(self.doc)?;
        let (defined, id) = doc.with_char_style_for(id);
        if defined.char_styles.get(&id)?.is_default {
            return None;
        }
        if !doc.char_styles.contains_key(&id) {
            self.styled = Some(defined);
        }
        Some(id)
    }

    /// Re-derive `p`'s resolved paragraph properties through the target's
    /// style cascade (#560): its style, then what the markup set directly;
    /// and put it in `list` — or, `None`, in no list — the way the list
    /// commands do (issue #630, [`crate::StyleCascade::bind_list`]): the
    /// markup says whether the paragraph is a list item, so a style that
    /// binds a list does not make a pasted non-item one (its explicit
    /// removal is recorded), and an item keeps its list whatever its style.
    fn cascade(&self, p: &mut Paragraph, list: Option<ListItem>) {
        match self.doc {
            Some(doc) => {
                let cascade = doc.style_cascade();
                cascade.recompute(p, &doc.style_defaults);
                /* In that list through its style already (a numbered
                heading): it leaves it with the style, as it did at home. */
                if p.list_item != list {
                    cascade.bind_list(p, &doc.style_defaults, list);
                }
            }
            None => p.list_item = list,
        }
    }
}

/// Parse an `<img>` body's attributes into an `InlineObject` carrying
/// the image's media pointer (issue #579: a `data:` picture registered
/// through `media`, else `data-rel-id` / `data-media-key`) and EMU extents
/// (via `data-width-emu` / `data-height-emu`, else inferred from `width` /
/// `height` CSS px). Returns `None` when the picture resolves to nothing —
/// an inline image without a blob or an archive target can't round-trip
/// through the paragraph's `inline_objects` list.
fn parse_img(body: &str, target: &mut HtmlTarget<'_>) -> Option<InlineObject> {
    let (rel_id, media_key) = target.media.resolve(body)?;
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
            media_key,
            /* Issue #191 — our own clipboard's crop / rotation. */
            framing: crate::image_framing_html::framing_from_attrs(|name| extract_attr(body, name)),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
    })
}

/// Parse one CSS `border-X: W STYLE COLOR;` shorthand into a
/// `BorderStroke`. Lenient: missing tokens default; `none` style returns
/// `None` (caller represents "no border" by absence on `CellBorders`).
pub(crate) fn parse_border_shorthand(v: &str) -> Option<BorderStroke> {
    let parts: Vec<&str> = v.split_ascii_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    let mut size_eighth_pt: Option<u16> = None;
    let mut style: Option<BorderStyle> = None;
    let mut color: Option<[u8; 4]> = None;
    for tok in parts {
        if let Some(width) = css_border_width(tok) {
            size_eighth_pt = Some(width);
        } else if let Some(c) = css_color_value(tok) {
            /* Issue #781 - `transparent` / `windowtext` are colours too:
            never read as the line style. */
            color = c.or(color);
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

/// Parse a `<td>`'s `style` attribute into `CellProperties`: shading,
/// per-edge borders, (issue #716) `vertical-align` and a fixed `width`.
/// The merge fields come from the cell's `colspan` / `rowspan` attributes
/// ([`parse_table_html`]).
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
                if let Some(c) = css_background_color(v) {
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
            "mso-diagonal-down" => {
                borders.tl2br = parse_border_shorthand(v);
                any_border = true;
            }
            "mso-diagonal-up" => {
                borders.tr2bl = parse_border_shorthand(v);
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
            "vertical-align" => {
                if let Some(a) = vertical_align_from(v) {
                    props.v_align = a;
                }
            }
            "width" => {
                if let Some(tw) = css_length_to_twips(v) {
                    props.width = Some(crate::CellWidth::Dxa(tw));
                }
            }
            _ => {}
        }
    }
    if any_border {
        props.borders = Some(borders);
    }
    props
}

/// A CSS `vertical-align` / HTML `valign` value as a cell's vertical
/// alignment.
fn vertical_align_from(v: &str) -> Option<crate::VerticalAlign> {
    match v.trim().to_ascii_lowercase().as_str() {
        "top" | "baseline" => Some(crate::VerticalAlign::Top),
        "middle" | "center" => Some(crate::VerticalAlign::Center),
        "bottom" => Some(crate::VerticalAlign::Bottom),
        _ => None,
    }
}

/// Issue #716 — a CSS length (`pt`, `px`, `in`, `cm`, `mm`; a bare number
/// is px, as HTML's `width` attribute means) in twips, bounded to a page
/// width Word can hold (22 in); `None` for anything else (`%`, `auto`, a
/// non-finite or negative number).
fn css_length_to_twips(v: &str) -> Option<i32> {
    let v = v.trim().to_ascii_lowercase();
    let (num, per) = [
        ("pt", 20.0),
        ("px", 15.0),
        ("in", 1440.0),
        ("cm", 1440.0 / 2.54),
        ("mm", 144.0 / 2.54),
    ]
    .iter()
    .find_map(|&(unit, per)| v.strip_suffix(unit).map(|n| (n.trim().to_string(), per)))
    .unwrap_or((v.clone(), 15.0));
    let n: f64 = num
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)?;
    Some((n * per).round().min(22.0 * 1440.0) as i32)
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

/// Byte offset of the first case-insensitive `<name` start tag (or, with
/// `close`, `</name`) in `s` at or after `from` that is not inside a
/// nested `<table>` — a row of the table being split, never a row of a
/// table inside one of its cells. The tag name must end there (`<th` is
/// not `<thead`).
fn find_tag_outside_tables(s: &str, from: usize, name: &str, close: bool) -> Option<usize> {
    let needle = if close {
        format!("</{name}")
    } else {
        format!("<{name}")
    };
    let mut i = from;
    loop {
        let mut j = i;
        let hit = loop {
            let at = j + find_ci(&s[j..], &needle)?;
            let after = at + needle.len();
            match s.as_bytes().get(after) {
                Some(&b) if b == b'>' || b == b'/' || b.is_ascii_whitespace() => break at,
                None => break at,
                _ => j = after,
            }
        };
        match find_open_tag(&s[i..hit], "table") {
            /* A nested table opens before the hit: skip past it. */
            Some(rel) => match find_close_table(s, i + rel) {
                Some((_, after)) => i = after,
                None => return None,
            },
            None => return Some(hit),
        }
    }
}

/// Carve the rows out of a `<table>` body: each `<tr>`'s start-tag body
/// and content. Rows of a table nested in a cell stay inside that cell.
/// Tolerant of malformed input: an unclosed row ends at the next row or
/// the table's end.
fn split_rows(table_body: &str) -> Vec<(&str, &str)> {
    let mut rows: Vec<(&str, &str)> = Vec::new();
    let mut from = 0;
    while let Some(open_at) = find_tag_outside_tables(table_body, from, "tr", false) {
        /* Skip to the end of the `<tr ...>` opening tag. */
        let body_start = match table_body[open_at..].find('>') {
            Some(rel) => open_at + rel + 1,
            None => break,
        };
        let next_row = find_tag_outside_tables(table_body, body_start, "tr", false);
        let close = find_tag_outside_tables(table_body, body_start, "tr", true)
            .filter(|&c| next_row.is_none_or(|n| c < n));
        let close_at = close.or(next_row).unwrap_or(table_body.len());
        rows.push((
            &table_body[open_at + "<tr".len()..body_start - 1],
            &table_body[body_start..close_at],
        ));
        from = match close {
            Some(c) => table_body[c..]
                .find('>')
                .map_or(table_body.len(), |gt| c + gt + 1),
            None => close_at,
        };
    }
    rows
}

/// Split a `<tr>` body into its cells — `<td>` and (issue #716) `<th>`,
/// in order — as `(start-tag body, content)`. A cell of a table nested in
/// a cell stays inside that cell. Tolerant of unclosed cells (a cell ends
/// at the next one).
fn split_cells(row_body: &str) -> Vec<(&str, &str)> {
    let next_cell = |from: usize| -> Option<(usize, usize)> {
        let td = find_tag_outside_tables(row_body, from, "td", false);
        let th = find_tag_outside_tables(row_body, from, "th", false);
        match (td, th) {
            (Some(a), Some(b)) => Some((a.min(b), 3)),
            (Some(a), None) | (None, Some(a)) => Some((a, 3)),
            (None, None) => None,
        }
    };
    let mut cells: Vec<(&str, &str)> = Vec::new();
    let mut from = 0;
    while let Some((open_at, name_len)) = next_cell(from) {
        let tag_end = match row_body[open_at..].find('>') {
            Some(rel) => open_at + rel,
            None => break,
        };
        let tag_body = row_body[open_at + name_len..tag_end].trim_end_matches('/');
        let body_start = tag_end + 1;
        let next = next_cell(body_start).map(|(at, _)| at);
        let close = [
            find_tag_outside_tables(row_body, body_start, "td", true),
            find_tag_outside_tables(row_body, body_start, "th", true),
        ]
        .into_iter()
        .flatten()
        .min()
        .filter(|&c| next.is_none_or(|n| c < n));
        let close_at = close.or(next).unwrap_or(row_body.len());
        cells.push((tag_body, &row_body[body_start..close_at]));
        from = match close {
            Some(c) => row_body[c..]
                .find('>')
                .map_or(row_body.len(), |gt| c + gt + 1),
            None => close_at,
        };
    }
    cells
}

/// Issue #716 — the column widths a table's `<col>` elements declare, in
/// twips, one per grid column (`span` repeats one), or `None` when any
/// width is missing or unreadable.
fn parse_col_widths(table_body: &str) -> Option<Vec<i32>> {
    let mut widths = Vec::new();
    let first_row = find_tag_outside_tables(table_body, 0, "tr", false).unwrap_or(table_body.len());
    let head = &table_body[..first_row];
    let mut from = 0;
    while let Some(at) = find_tag_outside_tables(head, from, "col", false) {
        let end = head[at..].find('>').map_or(head.len(), |gt| at + gt);
        let body = &head[at + 4..end];
        let width = extract_attr(body, "style")
            .and_then(|css| {
                css.split(';').find_map(|decl| {
                    let (k, v) = decl.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("width")
                        .then(|| css_length_to_twips(v))?
                })
            })
            .or_else(|| extract_attr(body, "width").and_then(|v| css_length_to_twips(&v)))?;
        let span = extract_attr(body, "span")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, crate::MAX_TABLE_COLS as usize);
        widths.extend(std::iter::repeat_n(width, span));
        if widths.len() > crate::MAX_TABLE_COLS as usize {
            return None;
        }
        from = end;
    }
    (!widths.is_empty()).then_some(widths)
}

/// A merge started by a `rowspan` cell, still covering rows below.
struct OpenRowSpan {
    /// Rows still to cover (`usize::MAX`: `rowspan="0"`, to the end).
    rows_left: usize,
    /// Grid columns the merge is wide.
    span: u8,
    /// The merge's first cell's properties, for the cells it covers.
    props: CellProperties,
}

/// Parse a `<table>...</table>` substring into a `Table`. Issue #716 —
/// cells are placed on the column grid the HTML table model describes:
/// a `colspan` cell spans grid columns (`grid_span`), a `rowspan` cell
/// starts a vertical merge (`Restart`) and the rows below it get a
/// covered `Continue` cell at its grid column (HTML writes none there).
/// Spans are bounded by Word's 63 columns (a cell past them is dropped
/// with its content folded into the row's last cell — never lost) and by
/// the rows the table has.
fn parse_table_html(table_str: &str, cells: u32, target: &mut HtmlTarget<'_>) -> Option<Table> {
    const MAX_COLS: usize = crate::MAX_TABLE_COLS as usize;
    /* Skip past the opening `<table ...>`. */
    let open_end = table_str.find('>')?;
    let table_attrs = &table_str[..open_end];
    let body = &table_str[open_end + 1..];
    /* Trim a trailing `</table>` if present. */
    let inner = match rfind_ci(body, "</table>") {
        Some(at) => &body[..at],
        None => body,
    };
    let empty_cell = |props: CellProperties| TableCell {
        props,
        blocks: vec![Block::Paragraph(Paragraph::default())],
        source_markup: None,
    };
    /* Columns marked as skipped with a cell behind them: an empty cell. */
    let fill_gap = |gap: &mut usize, cells: &mut Vec<TableCell>| {
        if *gap > 0 {
            cells.push(empty_cell(CellProperties {
                grid_span: *gap as u8,
                ..CellProperties::default()
            }));
            *gap = 0;
        }
    };
    let mut rows: Vec<TableRow> = Vec::new();
    let mut open: Vec<Option<OpenRowSpan>> = Vec::new();
    let mut max_cols: usize = 0;
    /* Issue #617 — the table's own formatting, when our clipboard wrote
    it, and whether it inherits its style's here. */
    let mut props = TableProperties {
        bidi_visual: matches!(
            declared_direction(table_attrs),
            Some(Some(TextDirection::Rtl))
        ),
        ..TableProperties::default()
    };
    let inherits = html_table::read_table_attrs(
        extract_attr(table_attrs, "data-nge-table-style"),
        extract_attr(table_attrs, "data-nge-table").as_deref(),
        target.doc,
        &mut props,
    );
    for (row_attrs, row_inner) in split_rows(inner) {
        let mut cells_out: Vec<TableCell> = Vec::new();
        let mut g = 0usize;
        /* Issue #986 — the columns the row skips in front of its first cell,
        and those behind the last one so far. */
        let (mut before, mut after) = (0usize, 0usize);
        /* Cover the grid columns a merge from above still holds, from
        `g` on: a `Continue` cell as wide as its merge. */
        let cover =
            |g: &mut usize, cells_out: &mut Vec<TableCell>, open: &mut Vec<Option<OpenRowSpan>>| {
                while let Some(Some(m)) = open.get_mut(*g) {
                    let span = m.span;
                    let mut props = m.props.clone();
                    props.v_merge = VMergeRole::Continue;
                    m.rows_left = m.rows_left.saturating_sub(1);
                    if m.rows_left == 0 {
                        open[*g] = None;
                    }
                    cells_out.push(empty_cell(props));
                    *g += usize::from(span);
                }
            };
        for (tag_body, cell_inner) in split_cells(row_inner) {
            cover(&mut g, &mut cells_out, &mut open);
            let colspan = extract_attr(tag_body, "colspan")
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_COLS.saturating_sub(g).max(1));
            if g < MAX_COLS && html_table::is_skipped_columns(tag_body) {
                if cells_out.is_empty() {
                    before += colspan;
                } else {
                    after += colspan;
                }
                g += colspan;
                continue;
            }
            /* Skipped columns stand at the ends of a row only. */
            fill_gap(&mut after, &mut cells_out);
            /* Cell contents — recursive descent: parse nested
            paragraphs (and tables) into Block via `blocks_at`, one cell
            deeper (bounded by the nesting cap, issue #378). */
            let blocks = blocks_at(cell_inner, cells + 1, target);
            if g >= MAX_COLS {
                /* Past Word's column limit: the content joins the row's
                last cell. */
                if let Some(last) = cells_out.last_mut() {
                    last.blocks.extend(blocks);
                }
                continue;
            }
            let mut props = extract_attr(tag_body, "style")
                .as_deref()
                .map(parse_cell_style)
                .unwrap_or_default();
            if let Some(a) = extract_attr(tag_body, "valign").and_then(|v| vertical_align_from(&v))
            {
                props.v_align = a;
            }
            let rowspan = extract_attr(tag_body, "rowspan")
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(1);
            if let Some(list) = extract_attr(tag_body, "data-nge-cell") {
                html_table::read_cell_attrs(&list, inherits, &mut props);
            }
            props.grid_span = colspan as u8;
            if rowspan != 1 {
                props.v_merge = VMergeRole::Restart;
                if open.len() < g + 1 {
                    open.resize_with(g + 1, || None);
                }
                open[g] = Some(OpenRowSpan {
                    rows_left: if rowspan == 0 {
                        usize::MAX
                    } else {
                        rowspan - 1
                    },
                    span: colspan as u8,
                    props: props.clone(),
                });
            }
            cells_out.push(TableCell {
                props,
                blocks: if blocks.is_empty() {
                    vec![Block::Paragraph(Paragraph::default())]
                } else {
                    blocks
                },
                source_markup: None,
            });
            g += colspan;
        }
        /* Merges reaching past the row's last cell: fill the gap with
        plain cells, then cover them. */
        while let Some(next) = (g..open.len()).find(|&c| open[c].is_some()) {
            fill_gap(&mut after, &mut cells_out);
            while g < next {
                cells_out.push(empty_cell(CellProperties::default()));
                g += 1;
            }
            cover(&mut g, &mut cells_out, &mut open);
        }
        if cells_out.is_empty() {
            continue;
        }
        max_cols = max_cols.max(g);
        let mut props = html_table::read_row_attrs(
            extract_attr(row_attrs, "data-nge-row").as_deref(),
            inherits,
        );
        (props.grid_before, props.grid_after) = (before as u8, after as u8);
        rows.push(TableRow {
            props,
            cells: cells_out,
            source_markup: None,
        });
    }
    if rows.is_empty() {
        return None;
    }
    /* The `<col>` widths when they describe this grid; else an even
    grid — twips per column = A4 content width / columns (matches
    `insert_table`'s default). */
    let grid = parse_col_widths(inner)
        .filter(|w| w.len() == max_cols)
        .unwrap_or_else(|| {
            let per_col = (crate::DEFAULT_A4_CONTENT_TWIPS / max_cols.max(1) as i32).max(720);
            vec![per_col; max_cols]
        });
    for row in &mut rows {
        row.restate_gap_widths(&grid);
    }
    Some(Table {
        grid,
        props,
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
    from_html_blocks_in(html, &mut HtmlTarget::pointers_only())
}

/// Issue #579 / #714 — [`from_html_blocks`] for a paste (or a `.html`
/// open): the fragment is adopted into `target` ([`HtmlTarget`]) — a
/// `data:` picture is registered there instead of being dropped, a list
/// item names a list the target has (or will have), every paragraph is
/// formatted through the target's style cascade. The caller applies
/// [`HtmlTarget::finish`] to the target before it splices the blocks in.
pub fn from_html_blocks_into(html: &str, target: &mut HtmlTarget<'_>) -> Vec<Block> {
    target.read_style_sheets(html);
    from_html_blocks_in(html, target)
}

fn from_html_blocks_in(html: &str, target: &mut HtmlTarget<'_>) -> Vec<Block> {
    blocks_at(&displayed(html), 0, target)
}

/// [`from_html_blocks_in`] for markup already `cells` table cells deep.
fn blocks_at(html: &str, cells: u32, target: &mut HtmlTarget<'_>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        match find_open_tag(rest, "table") {
            Some(idx) => {
                if idx > 0 {
                    for p in from_html_in(&rest[..idx], target) {
                        out.push(Block::Paragraph(p));
                    }
                }
                match find_close_table(rest, idx) {
                    Some((_close_start, after_close)) => {
                        let table_str = &rest[idx..after_close];
                        if cells >= crate::MAX_TABLE_NESTING {
                            /* Its cells would sit past the cap: keep the
                            text, not the grid. */
                            out.extend(
                                from_html_in(table_str, target)
                                    .into_iter()
                                    .map(Block::Paragraph),
                            );
                        } else if let Some(t) = parse_table_html(table_str, cells, target) {
                            out.push(Block::Table(t));
                        }
                        rest = &rest[after_close..];
                    }
                    None => {
                        /* Unclosed table — fall back to paragraph
                        parsing on the remainder so we don't lose data. */
                        for p in from_html_in(&rest[idx..], target) {
                            out.push(Block::Paragraph(p));
                        }
                        break;
                    }
                }
            }
            None => {
                for p in from_html_in(rest, target) {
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
    /// Issue #749 — a `mso-list: Ignore` element: Word's marker text for
    /// applications without list support; nothing inside it is content.
    ignore: bool,
    /// Issue #801 — text copied in a character style the target knows.
    character: Option<CharStyleSpan>,
}

/// Issue #749 — the end of Word's "no list support" block starting at
/// `at` (`<![if !supportLists]>…<![endif]>`, or the comment spelling
/// `<!--[if !supportLists]-->…<!--[endif]-->`): the marker text Word writes
/// for applications that draw no list markers. `None` when `at` starts no
/// such block (any other conditional, `<![if !vml]>`, keeps its content).
fn support_lists_block_end(html: &str, at: usize) -> Option<usize> {
    let rest = &html[at..];
    let (cond_len, end_tag) = if rest.starts_with("<![") {
        (rest.find(']')? + 1, "<![endif]")
    } else if rest.starts_with("<!--[") {
        let close = rest.find("-->")?;
        /* An opening-only conditional comment: its content follows it. */
        if find_ci(&rest[..close], "<![endif]").is_some() {
            return None;
        }
        (close, "<!--[endif]")
    } else {
        return None;
    };
    let cond = &rest[..cond_len];
    if find_ci(cond, "if").is_none() || find_ci(cond, "supportlists").is_none() {
        return None;
    }
    let end = find_ci(&rest[cond_len..], end_tag)? + cond_len;
    let gt = rest[end..].find('>')?;
    Some(at + end + gt + 1)
}

/// One emit-event the parser feeds to the paragraph builder. `Text` is
/// styled UTF-8, `Object` an inline anchor (image, footnote ref), each with
/// the link target (issue #714) covering it.
enum BuilderEvent {
    Text(String, SpanStyle, Option<String>),
    Object(InlineObject, Option<String>, SpanStyle),
}

/// Accumulates the events of one paragraph, then bakes them into a
/// `Paragraph` with `inline_objects` set in document order.
#[derive(Default)]
struct ParaBuilder {
    events: Vec<BuilderEvent>,
    /// Issue #981 — the source hides the paragraph's mark: Word writes it as
    /// an `<o:p>` inside the hidden text.
    mark_hidden: bool,
}

impl ParaBuilder {
    fn push_text(&mut self, text: &str, style: SpanStyle, link: Option<&str>) {
        /* Issue #467 — an entity (`&#1;`) or a raw control character in
        pasted / opened markup must not reach the model: repaired, never
        refused (the user cannot retype a decoded entity). */
        let text = crate::text_input::sanitize_input_text_lossy(text);
        if !text.is_empty() {
            self.events.push(BuilderEvent::Text(
                text.into_owned(),
                style,
                link.map(str::to_string),
            ));
        }
    }

    /// `hides`: it stands in hidden text (issue #981).
    fn push_object(&mut self, obj: InlineObject, link: Option<String>, hides: bool) {
        let style = if hides {
            hidden_text()
        } else {
            SpanStyle::default()
        };
        self.events.push(BuilderEvent::Object(obj, link, style));
    }

    fn is_empty(&self) -> bool {
        self.events.iter().all(|e| match e {
            /* Issue #599 - inter-tag formatting whitespace is ASCII; a
            paragraph holding only `&nbsp;` is a blank line the author wrote
            (Word's clipboard HTML spells every empty paragraph that way),
            and `str::trim` would drop it as Unicode white space. */
            BuilderEvent::Text(t, ..) => {
                t.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty()
            }
            BuilderEvent::Object(..) => false,
        })
    }

    /// Bake into a `Paragraph`, or `None` when the paragraph holds no
    /// text or objects (inter-tag whitespace between block elements).
    fn finish(&mut self) -> Option<Paragraph> {
        let mark_hidden = std::mem::take(&mut self.mark_hidden);
        if self.events.is_empty() || self.is_empty() {
            self.events.clear();
            return None;
        }
        let mut text = String::new();
        let mut spans: Vec<StyleRun> = Vec::new();
        let mut inline_objects: Vec<InlineObject> = Vec::new();
        let mut hyperlinks: Vec<Hyperlink> = Vec::new();
        /* Issue #714 — a link covers its text and its pictures; adjacent
        pieces of one link (a style change inside it, a picture in it) are
        one. */
        let mut cover = |start: u32, end: u32, link: Option<String>| {
            let Some(target) = link.filter(|_| start < end) else {
                return;
            };
            match hyperlinks.last_mut() {
                Some(h) if h.end == start && h.target == target => h.end = end,
                _ => hyperlinks.push(Hyperlink {
                    start,
                    end,
                    target,
                    ..Hyperlink::default()
                }),
            }
        };
        let mut dress = |start: u32, end: u32, style: SpanStyle| {
            if style == SpanStyle::default() || start == end {
                return;
            }
            match spans.last_mut() {
                Some(last) if last.end == start && last.style == style => last.end = end,
                _ => spans.push(StyleRun { start, end, style }),
            }
        };
        for ev in self.events.drain(..) {
            match ev {
                BuilderEvent::Text(chunk, style, link) => {
                    let start = text.len() as u32;
                    text.push_str(&chunk);
                    let end = text.len() as u32;
                    cover(start, end, link);
                    dress(start, end, style);
                }
                BuilderEvent::Object(mut obj, link, style) => {
                    /* The anchor byte is the OBJECT REPLACEMENT
                    CHARACTER's start in the running text. */
                    obj.at = text.len() as u32;
                    text.push(OBJECT_REPLACE);
                    cover(obj.at, text.len() as u32, link);
                    dress(obj.at, text.len() as u32, style);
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
            hyperlinks,
            revisions: Vec::new(),
            fields: Vec::new(),
            style_id: None,
            direct_overrides: ParaProperties::default(),
            section_end: None,
            bookmarks: Vec::new(),
            body_xml: None,
            source_markup: None,
            mark_revisions: Vec::new(),
            mark_style: mark_hidden.then(|| Box::new(hidden_text())),
        })
    }
}

fn hidden_text() -> SpanStyle {
    SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    }
}

/// Parse an HTML string into styled paragraphs. Tolerant of unknown and
/// unclosed tags; returns an empty vec when there is no text content.
pub fn from_html(html: &str) -> Vec<Paragraph> {
    from_html_in(&displayed(html), &mut HtmlTarget::pointers_only())
}

fn from_html_in(html: &str, target: &mut HtmlTarget<'_>) -> Vec<Paragraph> {
    let mut paras: Vec<Paragraph> = Vec::new();
    let mut cur = ParaBuilder::default();
    let mut stack: Vec<Frame> = Vec::new();
    /* Issue #339 / #714 — the open block containers and what they declare
    (direction, alignment, style, list). */
    let mut frames: Vec<BlockFrame> = Vec::new();
    /* Issue #714 — the open `<a>` elements' link targets (`None`: an
    anchor with no admissible `href`). */
    let mut links: Vec<Option<String>> = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;

    /* Resolved style = every stacked frame's style merged bottom-to-top;
    issue #801 — in a character style, that is what the text looks like. */
    let resolved = |stack: &[Frame]| -> SpanStyle {
        let look = stack.iter().fold(SpanStyle::default(), |acc, f| {
            acc.merged_with(f.style.clone())
        });
        match stack.iter().rev().find_map(|f| f.character.as_ref()) {
            Some(style) => style.formatting(&look),
            None => look,
        }
    };
    let link = |links: &[Option<String>]| links.last().cloned().flatten();
    /* Issue #981 — whether what comes now is Word's hidden text. */
    let hides = |stack: &[Frame], frames: &[BlockFrame]| {
        frames.last().is_some_and(|f| f.hides) || stack.iter().any(|f| f.style.vanish == Some(true))
    };
    /* Issue #378 — how many `stack` / `frames` entries are open under each
    tag name. A close tag naming none of them is ignored WITHOUT scanning
    the stack: a hostile tower's thousands of `</table>`s, closing cells
    that pushed frames no `table` ever matched, rescanned every open cell
    each (quadratic — seconds per 100 KB). A matching close truncates what
    it scanned, so the scans of matched closes add up to the pushes. */
    let mut open_styles: HashMap<String, usize> = HashMap::new();
    let mut open_frames: HashMap<String, usize> = HashMap::new();
    fn forget<'t>(open: &mut HashMap<String, usize>, gone: impl Iterator<Item = &'t String>) {
        for tag in gone {
            if let Some(n) = open.get_mut(tag) {
                *n = n.saturating_sub(1);
            }
        }
    }
    let is_open =
        |open: &HashMap<String, usize>, name: &str| open.get(name).is_some_and(|&n| n > 0);

    /* Issue #749 — how many `mso-list: Ignore` elements are open (a
    count, like `open_styles`: no stack scan per text chunk). */
    let mut ignoring = 0usize;

    /* In HTML a `<` opens a tag only in front of a letter, `/`, `!` or `?`:
    the one in `a < b` is text. */
    let opens_tag = |at: usize| {
        html[at + 1..]
            .starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
    };
    while i < bytes.len() {
        if bytes[i] == b'<' && opens_tag(i) {
            /* Issue #749 — Word's list marker for applications without
            list support: the engine draws the marker from the numbering. */
            if let Some(end) = support_lists_block_end(html, i) {
                i = end;
                continue;
            }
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
                    if let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                }
                /* Pop down to the nearest matching open frame, if any. */
                if is_open(&open_styles, &name)
                    && let Some(pos) = stack.iter().rposition(|f| f.tag == name)
                {
                    forget(&mut open_styles, stack[pos..].iter().map(|f| &f.tag));
                    ignoring -= stack[pos..].iter().filter(|f| f.ignore).count();
                    stack.truncate(pos);
                }
                if name == "a" {
                    links.pop();
                }
                if is_open(&open_frames, &name)
                    && let Some(pos) = frames.iter().rposition(|f| f.tag == name)
                {
                    /* A container closing ends its paragraph even when it
                    is not a paragraph-breaking block itself (`</body>`,
                    `</ul>`). */
                    if let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                    forget(&mut open_frames, frames[pos..].iter().map(|f| &f.tag));
                    frames.truncate(pos);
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
                    if let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                }
                if name == "img" {
                    /* Issue #749 — a picture bullet is marker, not content
                    (and not a picture the paste left behind). */
                    if ignoring == 0
                        && let Some(obj) = parse_img(tag_body, target)
                    {
                        cur.push_object(obj, link(&links), hides(&stack, &frames));
                    }
                    continue;
                }
                /* Issue #860 — a line of ours stands where it was in its
                paragraph; any other `<hr>` is a paragraph of its own. */
                if name == "hr" && ignoring == 0 {
                    let (line, own) = crate::horizontal_line::HorizontalLine::from_html(|a| {
                        extract_attr(tag_body, a)
                    });
                    if !own && let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                    cur.push_object(
                        InlineObject {
                            at: 0,
                            kind: InlineKind::HorizontalLine(line),
                            anchor: None,
                            source_xml: None,
                            drawing: None,
                        },
                        link(&links),
                        hides(&stack, &frames),
                    );
                    if !own && let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                    continue;
                }
                if VOID_TAGS.contains(&name.as_str()) {
                    continue;
                }
                /* Issue #858 — a formula of our own copy: the object, and
                none of the text that stands for it. */
                if let Some(obj) = target
                    .formulas
                    .filter(|_| ignoring == 0 && !raw.ends_with('/'))
                    .and_then(|read| {
                        let payload = extract_attr_raw(tag_body, crate::html_math::PAYLOAD)?;
                        crate::html_math::pasted_formula(payload, read)
                    })
                    && let Some(next) = skip_past_close(html, i, &name)
                {
                    cur.push_object(obj, link(&links), hides(&stack, &frames));
                    i = next;
                    continue;
                }
                if name == "o:p" {
                    cur.mark_hidden |= hides(&stack, &frames);
                }
                if name == "a" && !raw.ends_with('/') {
                    links.push(
                        extract_attr(tag_body, "href")
                            .as_deref()
                            .and_then(safe_link_target)
                            .map(str::to_string),
                    );
                }
                if is_dir_container(&name) && !raw.ends_with('/') {
                    /* The new container's content starts a fresh
                    paragraph under what it declares. */
                    if let Some(p) = finish_paragraph(&mut cur, &frames, target) {
                        paras.push(p);
                    }
                    /* Implied end tags (HTML's rule for the common case):
                    a `<p>` closes an open `<p>`, an `<li>` closes the
                    previous item of its list. */
                    let implied = match name.as_str() {
                        "li" => frames
                            .iter()
                            .rposition(|f| f.tag == "li" || f.list.is_some())
                            .filter(|&pos| frames[pos].tag == "li"),
                        "p" => frames
                            .len()
                            .checked_sub(1)
                            .filter(|&top| frames[top].tag == "p"),
                        _ => None,
                    };
                    if let Some(pos) = implied {
                        forget(&mut open_frames, frames[pos..].iter().map(|f| &f.tag));
                        frames.truncate(pos);
                    }
                    let mut frame = BlockFrame::open(&name, tag_body);
                    frame.hides |= frames.last().is_some_and(|f| f.hides);
                    frames.push(frame);
                    if let Some((_, Some(num_id))) = frames.last().and_then(|f| f.list) {
                        target.note_list_id(num_id, tag_body);
                    }
                    *open_frames.entry(name.clone()).or_default() += 1;
                }
                let ignore = name == "span"
                    && !raw.ends_with('/')
                    && extract_attr(tag_body, "style")
                        .as_deref()
                        .is_some_and(declares_mso_list_ignore);
                let mut style = match tag_style(&name, tag_body) {
                    Some(style) => Some(style),
                    None if ignore => Some(SpanStyle::default()),
                    None => None,
                };
                /* Issue #981 — Word's hidden text; a block says it for all
                it holds ([`BlockFrame::hides`]). */
                if !is_dir_container(&name)
                    && !raw.ends_with('/')
                    && tag_hides(tag_body) == Hiding::Text
                {
                    style.get_or_insert_default().vanish = Some(true);
                }
                if let Some(style) = style {
                    *open_styles.entry(name.clone()).or_default() += 1;
                    ignoring += usize::from(ignore);
                    let character = (name == "span")
                        .then(|| CharStyleSpan::open(tag_body, target))
                        .flatten();
                    stack.push(Frame {
                        tag: name,
                        style,
                        ignore,
                        character,
                    });
                }
            }
        } else {
            let from = i + usize::from(bytes[i] == b'<');
            let end = html[from..].find('<').map_or(html.len(), |rel| from + rel);
            if ignoring == 0 {
                let chunk = collapse_ws(&decode_entities(&html[i..end]));
                let mut style = resolved(&stack);
                if hides(&stack, &frames) {
                    style.vanish = Some(true);
                }
                cur.push_text(&chunk, style, link(&links).as_deref());
            }
            i = end;
        }
    }
    if let Some(p) = finish_paragraph(&mut cur, &frames, target) {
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
    /// Issue #579 — the `data:` pictures the file embeds, under the keys
    /// `blocks` name them by (minted for a fresh, empty media map): the
    /// opened document's [`crate::DocumentTree::media`].
    pub media: Vec<(String, ImageBlob)>,
    /// Issue #714 — the list definitions the file's `<ul>` / `<ol>` items
    /// name (minted for an empty numbering): the opened document's
    /// [`crate::DocumentTree::numbering`].
    pub numbering: Arc<NumberingDefinitions>,
    /// Issue #801 — the character styles its text is in, when there are any
    /// (the opened document takes them: [`crate::DocumentTree::adopt_styles_of`]).
    pub styled: Option<crate::DocumentTree>,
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
            let end = rfind_ci(&html[start..], "</body").map_or(html.len(), |e| start + e);
            &html[start..end]
        }
        None => html,
    };
    let empty = crate::DocumentTree::from_blocks(Vec::new());
    let mut target = HtmlTarget::new(&empty);
    /* Issue #749 — the `<style>` sheets sit in the `<head>`. */
    target.read_style_sheets(html);
    let mut blocks = from_html_blocks_in(body, &mut target);
    if let Some(d) = direction {
        for b in &mut blocks {
            inherit_direction(b, d);
        }
    }
    let adopted = target.finish();
    HtmlDocument {
        blocks,
        direction,
        media: adopted.media,
        numbering: adopted.numbering.unwrap_or_default(),
        styled: adopted.styled,
    }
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
    use crate::RowProperties;

    fn red() -> [u8; 4] {
        [255, 0, 0, 255]
    }

    /// Issue #686 — the serializer's second line: span / object offsets
    /// past the text or inside a character (which no door lets through any
    /// more) slice a snapped range instead of panicking.
    #[test]
    fn hostile_offsets_never_slice_out_of_bounds() {
        let span = |start, end| StyleRun {
            start,
            end,
            style: SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        };
        let object = |at| InlineObject {
            at,
            kind: InlineKind::FootnoteRef {
                id: 1,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        };
        let p = Paragraph {
            text: "aéb".into(),
            spans: vec![span(0, 2), span(2, 4_000_000_000)],
            inline_objects: vec![object(1)],
            ..Default::default()
        };
        let html = to_html_blocks(&[Block::Paragraph(p)]);
        assert!(html.starts_with("<p>"), "{html}");
        assert!(html.contains('a') && html.contains('b'), "{html}");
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

    /// Issues #731 x #714 — the clipboard writes the direction the editor
    /// RESOLVES: a paragraph with no direction of its own takes its
    /// applied style's (`Normal`'s `<w:bidi/>` here), and an Arabic
    /// paragraph nothing gives a direction says nothing (no first-strong).
    #[test]
    fn the_clipboard_writes_the_resolved_direction_never_the_texts() {
        let mut doc = crate::DocumentTree::from_text("");
        doc.styles.insert(
            "Normal".into(),
            crate::ParagraphStyle {
                id: "Normal".into(),
                name: "Normal".into(),
                is_default: true,
                para: ParaProperties {
                    direction: Some(TextDirection::Rtl),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let unstyled = Paragraph {
            text: "Latin".into(),
            ..Default::default()
        };
        let html = to_clipboard_html(&[Block::Paragraph(unstyled.clone())], &doc).html;
        assert!(html.contains("dir=\"rtl\""), "{html}");
        let plain_doc = crate::DocumentTree::from_text("");
        let arabic = Paragraph {
            text: "مرحبا".into(),
            ..Default::default()
        };
        let html = to_clipboard_html(&[Block::Paragraph(arabic)], &plain_doc).html;
        assert!(!html.contains("dir="), "{html}");
    }

    /// Issue #731 — a paragraph's direction is a property, never read
    /// off its text: an explicit one rides the clipboard / HTML export as
    /// `dir` and reads back as the same DIRECT direction, so an RTL
    /// paragraph copied and pasted stays RTL; one with none says nothing.
    #[test]
    fn an_explicit_paragraph_direction_round_trips_as_dir() {
        let mut rtl = Paragraph {
            text: "مرحبا".into(),
            ..Default::default()
        };
        rtl.props.direction = Some(TextDirection::Rtl);
        let mut ltr = Paragraph {
            text: "hello".into(),
            ..Default::default()
        };
        ltr.props.direction = Some(TextDirection::Ltr);
        let plain = Paragraph {
            text: "plain".into(),
            ..Default::default()
        };
        let html = to_html(&[rtl, ltr, plain]);
        assert_eq!(
            html,
            "<p dir=\"rtl\">مرحبا</p><p dir=\"ltr\">hello</p><p>plain</p>"
        );
        let back = from_html(&html);
        let dirs: Vec<_> = back
            .iter()
            .map(|p| (p.props.direction, p.direct_overrides.direction))
            .collect();
        assert_eq!(
            dirs,
            vec![
                (Some(TextDirection::Rtl), Some(TextDirection::Rtl)),
                (Some(TextDirection::Ltr), Some(TextDirection::Ltr)),
                (None, None),
            ]
        );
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
        assert_eq!(size("12pt"), Some(12.0));
        assert_eq!(size("1638pt"), Some(1638.0));
        assert_eq!(size("1638.5pt"), Some(1638.0));
        assert_eq!(size("1e33px"), Some(1638.0));
        assert_eq!(size("0px"), Some(1.0));
        assert_eq!(size("0.5pt"), Some(1.0));
        assert_eq!(size("-4px"), Some(1.0));
        assert_eq!(size("NaNpx"), None);
        assert_eq!(size("infpt"), None);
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
    /// 1/4 pt ..= 12 pt (2..=96 eighths of a point) whatever the CSS says -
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
        assert_eq!(width("16px"), 96, "12 pt itself");
        assert_eq!(width("16.2px"), 96, "97 eighths -> 96");
        assert_eq!(width("1e30px"), 96);
        assert_eq!(width("99999px"), 96);
        assert_eq!(width("0px"), 2, "a drawn line is at least 1/4 pt");
        assert_eq!(width("0.01px"), 2);
        assert_eq!(width("-5px"), 2);
        /* A non-finite number is no width: the 4-eighth default. */
        assert_eq!(width("NaNpx"), 4);
        assert_eq!(width("infpx"), 4);
        /* Issue #988 - Word writes points, others any CSS length. */
        assert_eq!(width("1.0pt"), 8);
        assert_eq!(width(".5PT"), 4);
        assert_eq!(width("1mm"), 23);
        assert_eq!(width("thin"), 6);
        assert_eq!(width("1e30pt"), 96);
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
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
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
                framing,
            } => {
                assert!(framing.is_identity());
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

    /// Issue #191 — a cropped, turned picture keeps its exact values through
    /// our own clipboard, and its `<img>` carries the whole picture's
    /// proportions (400 x 100 for a 200 x 100 frame cut to its middle half),
    /// so a reader that drops the frame shows it undistorted.
    #[test]
    fn html_cropped_turned_image_round_trips_its_framing() {
        let mut p = para_with_picture("rId7");
        let want = crate::ImageFraming {
            crop: crate::ImageCrop {
                left: 25_000,
                right: 25_000,
                bottom: -12_345,
                ..Default::default()
            },
            rotation: 5_400_000,
            flip_h: false,
            flip_v: true,
            washout: true,
        };
        if let InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = &mut p.inline_objects[0].kind
        {
            (*width_emu, *height_emu) = (200 * 9_525, 100 * 9_525);
            *framing = want;
        }
        let html = to_html(&[p]);
        assert!(html.contains(" width=\"400\" height=\"89\" "), "{html}");
        assert!(
            html.contains(" data-nge-crop=\"25000 0 25000 -12345\""),
            "{html}"
        );
        let back = from_html(&html);
        assert_eq!(back.len(), 1, "{html}");
        assert_eq!(back[0].text, "a\u{FFFC}b");
        let InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = &back[0].inline_objects[0].kind
        else {
            panic!("image");
        };
        assert_eq!((*width_emu, *height_emu), (200 * 9_525, 100 * 9_525));
        assert_eq!(*framing, want);
        assert!(
            back[0]
                .spans
                .iter()
                .all(|s| s.style == SpanStyle::default()),
            "the frame's CSS is no text formatting: {:?}",
            back[0].spans
        );
    }

    /// `a<picture>b` where the picture names `key`.
    fn para_with_picture(key: &str) -> Paragraph {
        let mut p = Paragraph {
            text: "a\u{FFFC}b".into(),
            ..Paragraph::default()
        };
        p.inline_objects.push(InlineObject {
            at: 1,
            kind: InlineKind::Image {
                rel_id: key.into(),
                width_emu: 9525 * 40,
                height_emu: 9525 * 20,
                media_key: None,
                framing: Default::default(),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        });
        p
    }

    /// A document holding `media` (the clipboard writer's source).
    fn doc_with_media(media: HashMap<String, ImageBlob>) -> crate::DocumentTree {
        let mut d = crate::DocumentTree::from_blocks(Vec::new());
        d.media = media;
        d
    }

    fn png_blob(fill: u8) -> ImageBlob {
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend([fill; 24]);
        ImageBlob {
            content_type: "image/png".into(),
            data,
        }
    }

    fn image_key(p: &Paragraph) -> (String, Option<String>) {
        match &p.inline_objects[0].kind {
            InlineKind::Image {
                rel_id, media_key, ..
            } => (rel_id.clone(), media_key.clone()),
            other => panic!("expected an image, got {other:?}"),
        }
    }

    /// Issue #579 — the clipboard writer embeds the picture's bytes; the
    /// pointer-only writers (`to_html` / `to_html_blocks`) keep `src=""`.
    #[test]
    fn the_clipboard_html_embeds_a_picture_by_its_bytes() {
        let blob = png_blob(3);
        let media = HashMap::from([("nge_img_1".to_string(), blob.clone())]);
        let blocks = [Block::Paragraph(para_with_picture("nge_img_1"))];
        let clip = to_clipboard_html(&blocks, &doc_with_media(media.clone()));
        assert!(
            clip.html.contains(&format!(
                "<img src=\"data:image/png;base64,{}\" data-rel-id=\"nge_img_1\" data-width-emu",
                crate::base64::encode(&blob.data)
            )),
            "{}",
            clip.html
        );
        assert!(!clip.html.contains("data-nge-media"), "{}", clip.html);
        assert_eq!(clip.media.len(), 1);
        assert_eq!(clip.media[0].0, "nge_img_1");
        assert_eq!(clip.media[0].1.data, blob.data);
        assert!(to_html_blocks(&blocks).contains("<img src=\"\" data-rel-id=\"nge_img_1\""));

        /* No blob, or a format the paste side would refuse: key only, and
        the HTML says why. */
        let missing = to_clipboard_html(&blocks, &doc_with_media(HashMap::new()));
        assert!(missing.html.contains("src=\"\""), "{}", missing.html);
        assert!(missing.html.contains("data-nge-media=\"missing\""));
        let emf = HashMap::from([(
            "nge_img_1".to_string(),
            ImageBlob {
                content_type: "image/x-emf".into(),
                data: vec![1, 2, 3],
            },
        )]);
        let unsupported = to_clipboard_html(&blocks, &doc_with_media(emf.clone()));
        assert!(unsupported.html.contains("data-nge-media=\"unsupported\""));
        assert!(unsupported.html.contains(&format!(
            "data-nge-media-fp=\"{:016x}\"",
            media_fingerprint(&[1, 2, 3])
        )));
        assert!(unsupported.media.is_empty());
    }

    /// Issue #579 — the paste side registers a `data:` picture under a key
    /// minted in the TARGET (past every key it already holds), keeps the
    /// pointer where the key still names the same bytes, and drops a
    /// key-only picture whose fingerprint says the key names another one.
    #[test]
    fn a_pasted_data_picture_is_adopted_under_a_target_key() {
        let red = png_blob(1);
        let source = HashMap::from([("nge_img_1".to_string(), red.clone())]);
        let blocks = [Block::Paragraph(para_with_picture("nge_img_1"))];
        let html = to_clipboard_html(&blocks, &doc_with_media(source.clone())).html;

        /* Another document: its own picture owns `nge_img_1`. */
        let target = HashMap::from([("nge_img_1".to_string(), png_blob(2))]);
        let mut media = HtmlTarget::media_only(&target);
        let parsed = from_html_blocks_into(&html, &mut media);
        let added = media.finish().media;
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].0, "nge_img_2");
        assert_eq!(added[0].1.data, red.data);
        let Block::Paragraph(p) = &parsed[0] else {
            panic!("expected a paragraph");
        };
        assert_eq!(image_key(p), ("nge_img_2".to_string(), None));

        /* The same document: the pointer stays, nothing is added. */
        let mut same = HtmlTarget::media_only(&source);
        let parsed = from_html_blocks_into(&html, &mut same);
        assert!(same.finish().media.is_empty());
        let Block::Paragraph(p) = &parsed[0] else {
            panic!("expected a paragraph");
        };
        assert_eq!(image_key(p), ("nge_img_1".to_string(), None));

        /* Two copies of one picture in one paste share one new key. */
        let twice = format!("{html}{html}");
        let mut empty_target = HtmlTarget::media_only(&target);
        from_html_blocks_into(&twice, &mut empty_target);
        assert_eq!(empty_target.finish().media.len(), 1);

        /* Key only (an oversize copy): a fingerprint that disagrees with
        what the key names here drops the picture, never borrows it. */
        let fp = media_fingerprint(&red.data);
        let key_only = format!(
            "<p>a<img src=\"\" data-rel-id=\"nge_img_1\" data-nge-media=\"too-large\" \
             data-nge-media-fp=\"{fp:016x}\">b</p>"
        );
        let mut other = HtmlTarget::media_only(&target);
        let parsed = from_html_blocks_into(&key_only, &mut other);
        let Block::Paragraph(p) = &parsed[0] else {
            panic!("expected a paragraph");
        };
        assert_eq!(p.text, "ab");
        assert!(p.inline_objects.is_empty());
        let mut own = HtmlTarget::media_only(&source);
        let parsed = from_html_blocks_into(&key_only, &mut own);
        let Block::Paragraph(p) = &parsed[0] else {
            panic!("expected a paragraph");
        };
        assert_eq!(image_key(p), ("nge_img_1".to_string(), None));
        /* A key that names nothing in the target is no picture there. */
        let nothing = HashMap::new();
        for html in [key_only.as_str(), "<p>a<img data-rel-id=\"rId7\">b</p>"] {
            let mut none = HtmlTarget::media_only(&nothing);
            let parsed = from_html_blocks_into(html, &mut none);
            let Block::Paragraph(p) = &parsed[0] else {
                panic!("expected a paragraph");
            };
            assert_eq!(p.text, "ab", "{html}");
            assert!(p.inline_objects.is_empty(), "{html}");
        }

        /* The pointer-only parse is the pre-#579 one: a `data:` picture
        with no key is dropped, a key is taken as it is. */
        assert!(from_html("<p><img src=\"data:image/png;base64,AAAA\"></p>").is_empty());
        let legacy = from_html(&html);
        assert_eq!(image_key(&legacy[0]), ("nge_img_1".to_string(), None));
    }

    /// Issue #579 — the clipboard's plain text leaves a picture's sentinel
    /// out and keeps every other object's.
    #[test]
    fn clipboard_plain_text_has_no_picture_sentinel() {
        let mut p = para_with_picture("nge_img_1");
        p.text.push('\u{FFFC}');
        p.inline_objects.push(InlineObject {
            at: 5,
            kind: InlineKind::PositionalTab {
                alignment: Default::default(),
                relative_to: Default::default(),
                leader: Default::default(),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        });
        let doc = crate::DocumentTree::from_rich_paragraphs([p, para_with_picture("k")]);
        let at = |b: u32, o: u32| crate::LogicalPos {
            path: crate::BlockPath::top(b),
            offset: o,
        };
        let plain = |s: crate::LogicalPos, e: crate::LogicalPos| {
            doc.targets_plain_text(&doc.range_targets(&s, &e))
        };
        assert_eq!(plain(at(0, 0), at(1, 5)), "ab\u{FFFC}\nab");
        assert_eq!(doc.text_range(at(0, 0), at(0, 4)), "a\u{FFFC}");
        assert_eq!(plain(at(0, 1), at(0, 4)), "");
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

    fn plain_para(text: &str) -> Paragraph {
        Paragraph {
            text: text.into(),
            ..Paragraph::default()
        }
    }

    fn para_of(b: &Block) -> &Paragraph {
        match b {
            Block::Paragraph(p) => p,
            Block::Table(_) => panic!("expected a paragraph, got a table"),
        }
    }

    /// Issue #713 — every attribute value the writer takes from the
    /// document (a picture's pointers, a symbol's font and code, a style
    /// id, a link target) is attribute-escaped: a `"` cannot close its
    /// attribute and inject another, and each value reads back as written.
    #[test]
    fn every_document_attribute_value_is_escaped() {
        let hostile = "x\" onerror=\"alert(1)\" a='<b>&amp;";
        let escaped = "x&quot; onerror=&quot;alert(1)&quot; a=&#39;&lt;b&gt;&amp;amp;";
        let mut p = para_with_picture(hostile);
        if let InlineKind::Image { media_key, .. } = &mut p.inline_objects[0].kind {
            *media_key = Some(hostile.into());
        }
        p.text.push('\u{FFFC}');
        p.inline_objects.push(InlineObject {
            at: 5,
            kind: InlineKind::Symbol {
                font: hostile.into(),
                char: hostile.into(),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        });
        p.style_id = Some(hostile.into());
        let link = format!("https://example.com/?q={hostile}");
        p.hyperlinks.push(Hyperlink {
            start: 0,
            end: 1,
            target: link.clone(),
            ..Hyperlink::default()
        });
        let html = to_html_blocks(&[Block::Paragraph(p.clone())]);
        assert!(
            !html.contains("onerror=\""),
            "an attribute was injected: {html}"
        );
        for attr in [
            "data-rel-id",
            "data-media-key",
            "data-nge-sym-font",
            "data-nge-sym-char",
            "data-nge-style",
        ] {
            assert!(
                html.contains(&format!("{attr}=\"{escaped}\"")),
                "{attr} not escaped: {html}"
            );
        }
        assert!(html.contains(&format!("href=\"https://example.com/?q={escaped}\"")));
        /* The clipboard writer (picture bytes, `ul` / heading lookups)
        escapes alike. */
        let mut source = doc_with_media(HashMap::new());
        let style = crate::CharacterStyle {
            id: hostile.into(),
            ..Default::default()
        };
        source.char_styles.insert(style.id.clone(), style);
        p.spans.push(StyleRun {
            start: 0,
            end: 1,
            style: SpanStyle {
                char_style: Some(hostile.into()),
                ..SpanStyle::default()
            },
        });
        let clip = to_clipboard_html(&[Block::Paragraph(p)], &source);
        assert!(!clip.html.contains("onerror=\""), "{}", clip.html);
        assert!(
            clip.html
                .contains(&format!("data-nge-character-style=\"{escaped}\"")),
            "{}",
            clip.html
        );

        let back = from_html_blocks(&html);
        let q = para_of(&back[0]);
        assert_eq!(
            image_key(q),
            (hostile.to_string(), Some(hostile.to_string()))
        );
        assert_eq!(q.style_id.as_deref(), Some(hostile));
        assert_eq!(q.hyperlinks.len(), 1);
        assert_eq!(q.hyperlinks[0].target, link);
    }

    /// Issue #713 — a Custom font family is a CSS string inside an
    /// attribute-escaped `style`: neither its quotes nor `<` / `&` escape.
    #[test]
    fn a_custom_font_family_stays_inside_its_style_attribute() {
        let family = FontFamily::from_display_name("A\"B<'&").expect("a family");
        let p = Paragraph {
            text: "x".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 1,
                style: SpanStyle {
                    font_family: Some(family),
                    ..SpanStyle::default()
                },
            }],
            ..Paragraph::default()
        };
        let html = to_html(&[p]);
        assert_eq!(
            html,
            "<p><span style=\"font-family:&quot;A\\&quot;B&lt;&#39;&amp;&quot;;\">x</span></p>"
        );
    }

    /// Issue #714 — the paragraph-level attributes: `dir`, logical
    /// `text-align`, the style id; a heading of the source document as
    /// `<hN>`; lists nested by level in `<ul>` / `<ol>` by number format;
    /// links as `<a href>` (an inadmissible scheme is no link).
    #[test]
    fn the_clipboard_writes_what_a_paragraph_is() {
        let mut source = crate::DocumentTree::from_blocks(Vec::new());
        let bullets = source
            .numbering_mut()
            .start_new_list(crate::numbering::ListSynthesisKind::Bullet);
        let numbers = source
            .numbering_mut()
            .start_new_list(crate::numbering::ListSynthesisKind::Number);
        let mut heading = plain_para("Title");
        heading.style_id = Some("Heading2".into());
        let mut one = plain_para("one");
        one.list_item = Some(ListItem {
            num_id: bullets,
            ilvl: 0,
        });
        one.props.direction = Some(TextDirection::Rtl);
        one.props.alignment = Some(Alignment::Center);
        let mut deep = plain_para("deep");
        deep.list_item = Some(ListItem {
            num_id: bullets,
            ilvl: 2,
        });
        let mut two = plain_para("two");
        two.list_item = Some(ListItem {
            num_id: bullets,
            ilvl: 0,
        });
        let mut n1 = plain_para("n1");
        n1.list_item = Some(ListItem {
            num_id: numbers,
            ilvl: 0,
        });
        let mut linked = plain_para("go bad");
        linked.hyperlinks = vec![
            Hyperlink {
                start: 0,
                end: 2,
                target: "https://example.com/a?b=1&c=2".into(),
                ..Hyperlink::default()
            },
            Hyperlink {
                start: 3,
                end: 6,
                target: "javascript:alert(1)".into(),
                ..Hyperlink::default()
            },
        ];
        let blocks: Vec<Block> = [heading, one, deep, two, n1, linked]
            .into_iter()
            .map(Block::Paragraph)
            .collect();
        let html = to_clipboard_html(&blocks, &source).html;
        let id = |num| crate::html_list::list_id(&source, num, &blocks).expect("a list");
        let (bullets_id, numbers_id) = (id(bullets), id(numbers));
        assert_eq!(
            html,
            format!(
                "<h2 data-nge-style=\"Heading2\">Title</h2>\
                 <ul data-nge-list=\"{bullets}\" data-nge-list-id=\"{bullets_id}\">\
                 <li dir=\"rtl\" style=\"text-align:center\">one\
                 <ul data-nge-list=\"{bullets}\"><li style=\"list-style-type:none\">\
                 <ul data-nge-list=\"{bullets}\"><li>deep</li></ul></li></ul>\
                 </li><li>two</li></ul>\
                 <ol data-nge-list=\"{numbers}\" data-nge-list-id=\"{numbers_id}\">\
                 <li>n1</li></ol>\
                 <p><a href=\"https://example.com/a?b=1&amp;c=2\">go</a> bad</p>"
            )
        );
    }

    /// Issue #714 — the paste side reads all of it back into the target:
    /// direction, alignment, style, list membership + level (the source's
    /// list kept where the target defines it alike, else a new one of the
    /// item's kind), links.
    #[test]
    fn a_pasted_fragment_keeps_what_its_paragraphs_are() {
        let mut source = crate::DocumentTree::from_blocks(Vec::new());
        let bullets = source
            .numbering_mut()
            .start_new_list(crate::numbering::ListSynthesisKind::Bullet);
        let mut one = plain_para("one");
        one.list_item = Some(ListItem {
            num_id: bullets,
            ilvl: 0,
        });
        one.props.direction = Some(TextDirection::Rtl);
        one.props.alignment = Some(Alignment::End);
        one.style_id = Some("Quote".into());
        let mut deep = plain_para("deep");
        deep.list_item = Some(ListItem {
            num_id: bullets,
            ilvl: 2,
        });
        let mut linked = plain_para("go");
        linked.hyperlinks.push(Hyperlink {
            start: 0,
            end: 2,
            target: "https://example.com/a?b=1&c=2".into(),
            ..Hyperlink::default()
        });
        let blocks: Vec<Block> = [one, deep, linked]
            .into_iter()
            .map(Block::Paragraph)
            .collect();
        let html = to_clipboard_html(&blocks, &source).html;

        /* Another document, with no list: a bullet list is minted there. */
        let target = crate::DocumentTree::from_blocks(Vec::new());
        let mut adopt = HtmlTarget::new(&target);
        let parsed = from_html_blocks_into(&html, &mut adopt);
        let numbering = adopt.finish().numbering.expect("a list was added");
        assert_eq!(parsed.len(), 3, "{parsed:?}");
        let (one, deep, linked) = (
            para_of(&parsed[0]),
            para_of(&parsed[1]),
            para_of(&parsed[2]),
        );
        assert_eq!(one.text, "one");
        assert_eq!(one.props.direction, Some(TextDirection::Rtl));
        assert_eq!(one.direct_overrides.direction, Some(TextDirection::Rtl));
        assert_eq!(one.props.alignment, Some(Alignment::End));
        assert_eq!(one.style_id.as_deref(), Some("Quote"));
        let item = one.list_item.expect("a list item");
        assert_eq!(item.ilvl, 0);
        assert!(matches!(
            numbering.level_for(item.num_id, 0).map(|l| &l.num_fmt),
            Some(crate::numbering::NumFmt::Bullet)
        ));
        assert_eq!(
            deep.list_item,
            Some(ListItem {
                num_id: item.num_id,
                ilvl: 2
            })
        );
        assert_eq!(linked.list_item, None);
        assert_eq!(linked.hyperlinks.len(), 1);
        assert_eq!(linked.hyperlinks[0].target, "https://example.com/a?b=1&c=2");
        assert_eq!(
            (linked.hyperlinks[0].start, linked.hyperlinks[0].end),
            (0, 2)
        );

        /* The source document itself: its own list continues, nothing is
        added. */
        let mut same = HtmlTarget::new(&source);
        let parsed = from_html_blocks_into(&html, &mut same);
        assert!(same.finish().numbering.is_none());
        assert_eq!(
            para_of(&parsed[0]).list_item,
            Some(ListItem {
                num_id: bullets,
                ilvl: 0
            })
        );

        /* Target-less parse: no numbering to name, no list paragraph. */
        assert!(
            from_html_blocks(&html)
                .iter()
                .all(|b| para_of(b).list_item.is_none())
        );
    }

    /// Issues #714 x #630 — the markup decides list membership: a pasted
    /// paragraph whose style binds a list is NOT made a list item when the
    /// markup does not say so (its explicit removal is recorded, as the
    /// list commands record it), and an `<li>` keeps the list the fragment
    /// names whatever its style.
    #[test]
    fn a_pasted_paragraph_is_a_list_item_only_when_the_markup_says_so() {
        let mut target = crate::DocumentTree::from_blocks(Vec::new());
        let numbered = target
            .numbering_mut()
            .start_new_list(crate::numbering::ListSynthesisKind::Number);
        target.styles.insert(
            "ListNumber".into(),
            crate::ParagraphStyle {
                id: "ListNumber".into(),
                name: "List Number".into(),
                para: ParaProperties {
                    list_item: Some(crate::NumPr {
                        num_id: Some(numbered),
                        ilvl: Some(0),
                    }),
                    ..ParaProperties::default()
                },
                ..crate::ParagraphStyle::default()
            },
        );
        let mut adopt = HtmlTarget::new(&target);
        let parsed = from_html_blocks_into(
            "<p data-nge-style=\"ListNumber\">plain</p>\
             <ul><li data-nge-style=\"ListNumber\">bullet</li></ul>",
            &mut adopt,
        );
        let numbering = adopt.finish().numbering.expect("a bullet list was added");
        let plain = para_of(&parsed[0]);
        assert_eq!(plain.style_id.as_deref(), Some("ListNumber"));
        assert_eq!(plain.list_item, None, "not an item: the markup said so");
        assert_eq!(
            plain.direct_overrides.list_item,
            Some(crate::NumPr::NO_LIST),
            "the style's list explicitly removed"
        );
        let bullet = para_of(&parsed[1]).list_item.expect("an item");
        assert_ne!(bullet.num_id, numbered);
        assert!(matches!(
            numbering.level_for(bullet.num_id, 0).map(|l| &l.num_fmt),
            Some(crate::numbering::NumFmt::Bullet)
        ));
    }

    /// Issue #714 — another application's markup: `<h1>`, nested
    /// `<ol>` / `<ul>` with `<p>` inside `<li>`, a physical `text-align`
    /// read against the paragraph's direction (declared, else its first
    /// strong letter), the legacy `align`, links with an inadmissible
    /// scheme dropped.
    #[test]
    fn foreign_headings_lists_alignment_and_links_paste() {
        let target = crate::DocumentTree::from_blocks(Vec::new());
        let mut adopt = HtmlTarget::new(&target);
        let parsed = from_html_blocks_into(
            "<h1>Title</h1>\
             <ol><li><p dir=\"rtl\" style=\"text-align:right\">\u{645}\u{631}\u{62d}\u{628}\u{627}</p></li>\
             <li>b<ul><li>c</li></ul></li><li>d</ol>\
             <p style=\"text-align: right\">\u{645}\u{631}\u{62d}\u{628}\u{627}</p>\
             <p style=\"text-align:right\">latin</p><p align=center>mid</p>\
             <p><a href=\"javascript:alert(1)\">x</a> <a href=\" java\nscript:alert(1)\">z</a> \
             <a href=\"#here\">y</a></p>",
            &mut adopt,
        );
        let numbering = adopt.finish().numbering.expect("lists were added");
        let texts: Vec<&str> = parsed.iter().map(|b| para_of(b).text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Title",
                "\u{645}\u{631}\u{62d}\u{628}\u{627}",
                "b",
                "c",
                "d",
                "\u{645}\u{631}\u{62d}\u{628}\u{627}",
                "latin",
                "mid",
                "x z y"
            ]
        );
        let p = |i: usize| para_of(&parsed[i]);
        assert_eq!(p(0).style_id.as_deref(), Some("Heading1"));
        assert_eq!(p(1).props.direction, Some(TextDirection::Rtl));
        assert_eq!(p(1).props.alignment, Some(Alignment::Start), "right in RTL");
        let ordered = p(1).list_item.expect("an item");
        assert!(matches!(
            numbering.level_for(ordered.num_id, 0).map(|l| &l.num_fmt),
            Some(crate::numbering::NumFmt::Decimal)
        ));
        assert_eq!(p(2).list_item, Some(ordered));
        let bullet = p(3).list_item.expect("a nested item");
        assert_eq!(bullet.ilvl, 1);
        assert_ne!(bullet.num_id, ordered.num_id, "a <ul> inside an <ol>");
        assert_eq!(p(4).list_item, Some(ordered), "an unclosed <li>");
        assert_eq!(p(5).list_item, None);
        assert_eq!(p(5).props.direction, None);
        assert_eq!(p(5).props.alignment, Some(Alignment::Start), "Arabic text");
        assert_eq!(p(6).props.alignment, Some(Alignment::End), "Latin text");
        assert_eq!(p(7).props.alignment, Some(Alignment::Center));
        let links: Vec<&str> = p(8).hyperlinks.iter().map(|h| h.target.as_str()).collect();
        assert_eq!(links, ["#here"]);
    }

    /// A table whose second row starts with a two-column cell, then a
    /// cell that starts a vertical merge over the rows below — at grid
    /// column 2, cell index 1.
    fn merged_table() -> Table {
        let cell = |text: &str, span: u8, v: VMergeRole| TableCell {
            props: CellProperties {
                grid_span: span,
                v_merge: v,
                v_align: if v == VMergeRole::Restart {
                    crate::VerticalAlign::Center
                } else {
                    crate::VerticalAlign::Top
                },
                ..CellProperties::default()
            },
            blocks: vec![Block::Paragraph(plain_para(text))],
            source_markup: None,
        };
        let row = |cells: Vec<TableCell>| TableRow {
            props: RowProperties::default(),
            cells,
            source_markup: None,
        };
        Table {
            grid: vec![1440, 2000, 4513],
            props: TableProperties::default(),
            rows: vec![
                row(vec![
                    cell("a", 1, VMergeRole::None),
                    cell("b", 1, VMergeRole::None),
                    cell("c", 1, VMergeRole::None),
                ]),
                row(vec![
                    cell("wide", 2, VMergeRole::None),
                    cell("tall", 1, VMergeRole::Restart),
                ]),
                row(vec![
                    cell("d", 1, VMergeRole::None),
                    cell("e", 1, VMergeRole::None),
                    cell("", 1, VMergeRole::Continue),
                ]),
                row(vec![
                    cell("f", 2, VMergeRole::None),
                    cell("", 1, VMergeRole::Continue),
                ]),
            ],
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }
    }

    fn shape(t: &Table) -> Vec<Vec<(u8, VMergeRole, String)>> {
        t.rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| {
                        let text = c
                            .blocks
                            .iter()
                            .map(|b| match b {
                                Block::Paragraph(p) => p.text.clone(),
                                Block::Table(_) => "<nested>".to_string(),
                            })
                            .collect::<String>();
                        (c.props.grid_span.max(1), c.props.v_merge, text)
                    })
                    .collect()
            })
            .collect()
    }

    /// Issue #716 — merges by grid column: the vertical merge two rows
    /// down from a cell that sits at index 1 but grid column 2.
    #[test]
    fn row_spans_read_merges_by_grid_column() {
        assert_eq!(
            merged_table().row_spans(),
            vec![vec![1, 1, 1], vec![1, 3], vec![1, 1, 0], vec![1, 0]]
        );
    }

    /// Issue #716 — a table's merges cross the clipboard: `colspan` /
    /// `rowspan` out (no cell where a merge covers one), back into
    /// `gridSpan` / `vMerge` at the right grid column; the column grid
    /// (exact twips) and a cell's vertical alignment ride along.
    #[test]
    fn a_merged_table_round_trips_through_html() {
        let t = merged_table();
        let html = to_html_blocks(&[Block::Table(t.clone())]);
        assert!(html.contains("<td colspan=\"2\">"), "{html}");
        assert!(
            html.contains("<td rowspan=\"3\" style=\"vertical-align:middle;\">"),
            "{html}"
        );
        assert_eq!(
            html.matches("<td").count(),
            8,
            "covered cells are not written: {html}"
        );
        assert!(html.contains("<col style=\"width:225.65pt\">"), "{html}");
        let back = from_html_blocks(&html);
        let Block::Table(u) = &back[0] else {
            panic!("a table");
        };
        assert_eq!(shape(u), shape(&t));
        assert_eq!(u.grid, t.grid);
        assert_eq!(
            u.rows[1].cells[1].props.v_align,
            crate::VerticalAlign::Center
        );
    }

    /// Issue #716 — another application's table: `<th>` cells, a
    /// `rowspan` / `colspan`, a row shorter than its merges, a nested table
    /// whose rows and cells stay in their cell.
    #[test]
    fn a_foreign_table_with_spans_and_header_cells_pastes() {
        let parsed = from_html_blocks(
            "<table><thead><tr><th>A</th><th colspan=\"2\">B</th></tr></thead>\
             <tbody><tr><td rowspan=\"2\">x</td><td>y</td>\
             <td><table><tr><td>n1</td><td>n2</td></tr><tr><td>n3</td></tr></table></td></tr>\
             <tr><td>z</td></tr>\
             <tr><td colspan=3 rowspan=0>all</td></tr><tr></tr></tbody></table>",
        );
        let Block::Table(t) = &parsed[0] else {
            panic!("a table: {parsed:?}");
        };
        let none = VMergeRole::None;
        let s = |span: u8, v: VMergeRole, text: &str| (span, v, text.to_string());
        let got = shape(t);
        /* The nested table is the third cell's block. */
        let nested = match &t.rows[1].cells[2].blocks[0] {
            Block::Table(n) => shape(n),
            Block::Paragraph(p) => panic!("expected the nested table, got {p:?}"),
        };
        assert_eq!(
            nested,
            vec![
                vec![s(1, none, "n1"), s(1, none, "n2")],
                vec![s(1, none, "n3")]
            ]
        );
        assert_eq!(
            got,
            vec![
                vec![s(1, none, "A"), s(2, none, "B")],
                vec![
                    s(1, VMergeRole::Restart, "x"),
                    s(1, none, "y"),
                    s(1, none, "<nested>")
                ],
                vec![s(1, VMergeRole::Continue, ""), s(1, none, "z")],
                vec![s(3, VMergeRole::Restart, "all")],
                /* An empty row a `rowspan="0"` merge runs through. */
                vec![s(3, VMergeRole::Continue, "")],
            ]
        );
        assert_eq!(t.grid.len(), 3);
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
    /// tables 5 000 deep parses into a tree that keeps the model invariant
    /// (grids down to `MAX_TABLE_NESTING` cells, the rest as paragraphs),
    /// its text kept, without recursing per level.
    #[test]
    fn a_hostile_table_tower_is_capped_at_the_model_bound_and_keeps_its_text() {
        let html = hostile_tower(5_000, "deep text");
        let blocks = std::thread::scope(|s| {
            std::thread::Builder::new()
                /* The descent is bounded by the cap, not by the input: an
                unoptimized build spends over 16 KiB of stack per level
                (an optimized one under 4 KiB), so 64 levels fit here
                while one level per input table (the old descent) would
                need over 80 MiB. */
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
