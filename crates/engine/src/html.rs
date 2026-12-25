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

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::html_bookmark;
pub use crate::html_brought::BroughtPicture;
use crate::html_brought::{Brought, same_picture};
use crate::html_cell_text::push_in_style;
pub use crate::html_cell_text::{CellText, push_in_cell};
use crate::html_control::{BlockControls, Landing};
use crate::html_css::{Sheet, style_sheets, value_of};
use crate::html_field;
use crate::html_grid::Fill;
use crate::html_hidden::displayed;
pub use crate::html_inline::{InlineWriter, push_inline};
pub use crate::html_list::{OpenLists, list_tag, number_attributes};
use crate::html_list_level::{LevelLook, push_level_look, sheet_levels};
use crate::html_list_read::{
    FragmentList, FragmentLists, InItem, ItemTag, ListElement, ListTag, Wanted,
};
use crate::html_note::{self, NoteTexts};
pub use crate::html_note::{CopiedNote, PastedNote};
use crate::html_object::{self, ObjectReader, ObjectWriter, Objects};
pub use crate::html_page::{PageLook, PagePlace, WrittenText, list_room};
use crate::html_para::{
    Dir, MsoList, PStyle, STYLE_NAME, declared_direction, implied_mark, push_alignment,
};
use crate::html_para_look::{Standing, push_look};
pub use crate::html_picture::{PicturePlace, corners_of, picture_place};
use crate::html_reader::{MAX_READ_AGAIN, Source, read_html};
use crate::html_run::{Css, push_mark};
pub use crate::html_run::{WrittenRun, push_run};
use crate::html_styles::{self, Kind};
pub use crate::html_table::{CellContent, TableHtml, push_table};
use crate::html_tags::{attr, next_tag, raw_attr};
pub use crate::html_text::push_text;
use crate::image_natural::EMU_PER_TWIP;
use crate::media::{
    DataUriRefusal, MAX_CLIPBOARD_MEDIA_BYTES, check_image_data_uri, embeddable_image_type,
    media_fingerprint, mint_media_key,
};
use crate::numbering::{NumFmt, NumberingDefinitions};
use crate::section_copy::{CopiedBreaks, PastedBreaks};
use crate::{
    Block, FontFamily, ImageBlob, Indent, InlineKind, InlineObject, ListItem, ParaProperties,
    Paragraph, SpanStyle, Table, TextDirection,
};

/// On the line break a copy ends with: it stands for an empty paragraph, the
/// mark in front of it was copied too.
pub(crate) const COPIED_MARK: &str = "data-nge-mark";

/// On a paragraph of our own copy whose `dir` is only what the markup around
/// it does not say: nothing in its document gives it one.
pub(crate) const NO_DIRECTION: &str = "data-nge-no-dir";

/// Where a link of our own copy goes, when its `href` is not absolute.
pub(crate) const LINK_TARGET: &str = "data-nge-href";

/* ---- font family <-> CSS name ------------------------------------------ */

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

/// `#rrggbb`.
pub fn color_to_hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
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
pub(crate) fn css_color_value(v: &str) -> Option<Option<[u8; 4]>> {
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
pub(crate) fn css_background_color(v: &str) -> Option<[u8; 4]> {
    if let Some(c) = css_color_value(v) {
        return c;
    }
    css_tokens(v).find_map(css_color_value).flatten()
}

/// The space-separated tokens of a CSS value, a parenthesised group
/// (`rgb(0, 0, 0)`) kept whole.
pub(crate) fn css_tokens(v: &str) -> impl Iterator<Item = &str> {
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
pub(crate) fn css_font_size_pt(v: &str) -> Option<f32> {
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
pub(crate) fn css_font_family(v: &str) -> Option<FontFamily> {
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
pub fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape_attr_into(value, out);
    out.push('"');
}

/// EMU → CSS px (1 EMU = 1/914400 in; CSS px = 1/96 in → 1 EMU =
/// 96/914400 CSS px = 1/9525 CSS px). Round to nearest integer for
/// readable HTML; `data-*-emu` attributes carry the exact value for
/// lossless engine round-trip.
fn emu_to_css_px(emu: i64) -> i64 {
    (emu + 4762) / 9525
}

/// Issue #731 — the direction the editor RESOLVES for the paragraph
/// (engine-wasm `paragraph_base_direction`): its own `props.direction`, else
/// what its applied style's cascade declares in its document, never inferred
/// from its text. `None`: nothing gives it one, and it runs from the left.
pub fn paragraph_direction(
    p: &Paragraph,
    doc: Option<&crate::DocumentTree>,
) -> Option<TextDirection> {
    p.props
        .direction
        .or_else(|| doc?.style_cascade().direction(p.style_id.as_deref()))
}

/// Its `dir`, in markup that runs from the right (`around`) or from the left.
pub fn push_direction(
    p: &Paragraph,
    doc: Option<&crate::DocumentTree>,
    around: bool,
    out: &mut String,
) {
    match paragraph_direction(p, doc) {
        Some(TextDirection::Rtl) => out.push_str(" dir=\"rtl\""),
        Some(TextDirection::Ltr) => out.push_str(" dir=\"ltr\""),
        None if around => {
            out.push_str(" dir=\"ltr\"");
            push_attr(out, NO_DIRECTION, "1");
        }
        None => {}
    }
}

/// Issue #714 — the paragraph-level attributes a paragraph element
/// carries, so a paste (ours, or another application's) keeps what the
/// paragraph IS, not only its text: `dir` (the paragraph's direction), its
/// look ([`push_look`], issue #1085; alignment is logical `start` / `end`, so
/// an RTL paragraph's means the same edge after the paste) and
/// `data-nge-style` (the paragraph style id, which [`from_html`] restores),
/// with the style's name where the id does not say it.
#[inline(never)]
fn push_paragraph_attrs(p: &Paragraph, around: bool, w: &Writer<'_>, out: &mut String) {
    push_direction(p, w.source, around, out);
    if let Some(doc) = w.source {
        let layer = w.cell.as_ref().map(CellText::layer);
        let shown = doc
            .style_cascade()
            .in_table_cell(layer)
            .cell_props(p, &doc.style_defaults);
        let at = Standing {
            rtl: paragraph_direction(p, w.source) == Some(TextDirection::Rtl),
            no_auto: doc.settings.no_html_auto_spacing,
            alike: w.alike,
            theme: doc.theme.as_deref(),
        };
        push_look(p, shown.as_ref().unwrap_or(&p.props), at, out);
    } else if let Some(a) = p.props.alignment {
        let mut css = Css::default();
        push_alignment(&mut css, a);
        push_attr(out, "style", css.0.trim_end_matches(';'));
    }
    let Some(id) = &p.style_id else { return };
    push_attr(out, "data-nge-style", id);
    let name = w.source.and_then(|doc| Some(&doc.styles.get(id)?.name));
    let told = crate::builtin_styles::builtin_paragraph_style(id, "Normal");
    if let Some(name) = name.filter(|name| told.is_none_or(|def| def.name != **name)) {
        push_attr(out, STYLE_NAME, name);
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

/// Emit a paragraph as its element (`<p>` / `<hN>`). Like all that writes a
/// paragraph it stays out of [`emit_blocks_into`], which a nested table comes
/// back to ([`push_table`]).
#[inline(never)]
fn emit_paragraph(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    let tag = paragraph_tag(p, w);
    out.push('<');
    out.push_str(tag);
    push_paragraph_attrs(p, w.rtl, w, out);
    out.push('>');
    emit_paragraph_content(p, w, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// What stands in a paragraph ([`push_inline`]), and what its mark looks like
/// where a reader would take it for something else: Word's `<o:p>`. An empty
/// paragraph has nothing but that, and a line for a browser to show.
#[inline(never)]
fn emit_paragraph_content(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    let (given, doc) = (w.cell.clone(), w.source);
    let heading = paragraph_tag(p, w) != "p" && p.list_item.is_none();
    push_in_cell(given.as_ref(), p, doc, true, out, |out| {
        push_in_style(given.as_ref(), p, doc, heading, out, |out| {
            emit_own_content(p, w, out);
        });
    });
}

fn emit_own_content(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    push_inline(p, w.source, w, out);
    push_break(p, w, out);
    /* HTML has no words for what has no field of its own. */
    let own = SpanStyle {
        grab_bag: None,
        ..p.mark_look()
    };
    let blank = p.text.is_empty();
    if blank || own != implied_mark(p) {
        let look = w.source.map_or(Cow::Borrowed(&own), |doc| {
            doc.run_look(p.style_id.as_deref(), &own)
        });
        let named = matches!(look, Cow::Owned(_)).then_some(&own);
        push_mark(
            WrittenRun {
                look: &look,
                own: named,
                page: false,
                theme: w.source.and_then(|doc| doc.theme.as_deref()),
                clears: &[],
            },
            blank,
            out,
        );
    }
}

/// Issue #1207 — the section that ends with `p`, on an element with nothing in
/// it: other programs show none of it.
fn push_break(p: &Paragraph, w: &mut Writer<'_>, out: &mut String) {
    let Some(section) = &p.section_end else {
        return;
    };
    let (Some(doc), Some(write)) = (w.source, w.objects.write) else {
        return;
    };
    let band = |blocks: &[Block], write: &dyn ObjectWriter, room: &mut usize| {
        let mut html = String::new();
        let mut w = Writer {
            source: Some(doc),
            objects: Objects::new(Some(write)),
            embed: true,
            budget: *room,
            fragment: blocks,
            ..Writer::pointers_only()
        };
        emit_blocks_into(blocks, &mut w, &mut html);
        *room = w.budget;
        html
    };
    if let Some(said) = w.breaks.attributes(section, doc, write, band) {
        out.push_str("<span");
        out.push_str(&said);
        out.push_str("></span>");
    }
}

impl InlineWriter for Writer<'_> {
    fn object(&mut self, object: &InlineObject, _in_link: bool, out: &mut String) {
        emit_inline_object(object, self, out);
    }

    /// Issue #714 — an `<a href>` whose target [`safe_link_target`] admits.
    /// A browser completes one that is not absolute with the address of the
    /// page it copies from, so that rides along as it is.
    fn link(&self, link: &crate::ParagraphLink) -> Option<String> {
        let to = safe_link_target(&link.address)?;
        let mut out = String::new();
        push_attr(&mut out, "href", to);
        if !to.contains(':') {
            push_attr(&mut out, LINK_TARGET, to);
        }
        if let Some(tip) = link.tooltip.as_deref().filter(|t| !t.is_empty()) {
            push_attr(&mut out, "title", tip);
        }
        Some(out)
    }

    fn field(&self, field: &crate::Field) -> Option<String> {
        let mut tag = html_field::attributes(field)?;
        tag.push_str(&self.objects.form(field));
        Some(tag)
    }

    fn controls(&self, p: &Paragraph) -> Vec<(u32, u32, String)> {
        self.objects.controls_in(p, self.source)
    }

    fn guide(&self, open: &[u8]) -> String {
        self.objects.guide(open)
    }

    fn places(&self, p: &Paragraph) -> Vec<(u32, String)> {
        let fields = p.fields.iter().filter_map(html_field::comment);
        fields
            .chain(html_bookmark::places(p))
            .chain(crate::comment_copy::places(p, self.source))
            .collect()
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

fn emit_inline_object(obj: &InlineObject, w: &mut Writer<'_>, out: &mut String) {
    /* Issue #968 — with the object itself, for a paste of our own. */
    let carried = html_object::travels_whole(&obj.kind) && w.objects.open(obj, &mut w.budget, out);
    match &obj.kind {
        /* A shape, a chart, a diagram: what it says. */
        InlineKind::Image { rel_id, .. } if rel_id.is_empty() => {
            html_object::push_shown_text(obj, w.source, out);
        }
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
            let corners = corners_of(obj, false);
            let framed =
                crate::FramedImg::new(framing, *width_emu, *height_emu, corners.as_deref());
            let (w_px, h_px) = match &framed {
                Some(f) => (f.width_px, f.height_px),
                None => (emu_to_css_px(*width_emu), emu_to_css_px(*height_emu)),
            };
            /* Issue #1089 — where it stands and its border: on the `<img>`,
            around the frame of one that has a frame. */
            let place = picture_place(obj, w.source);
            if let Some(f) = &framed {
                out.push_str(&place.open_around());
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
            /* Issue #896 — what the picture says about itself goes along. */
            let alt = obj.alt_text().unwrap_or_default();
            if !alt.text.is_empty() {
                push_attr(out, "alt", &alt.text);
            }
            if alt.decorative == Some(true) {
                push_attr(out, "data-nge-decorative", "1");
            }
            out.push_str(&format!(
                " data-width-emu=\"{width_emu}\" data-height-emu=\"{height_emu}\""
            ));
            out.push_str(&crate::FramedImg::data_attrs(framing));
            out.push_str(&w.objects.picture(obj, &mut w.budget));
            out.push_str(&format!(" width=\"{w_px}\" height=\"{h_px}\""));
            if let Some(align) = place.align.filter(|_| framed.is_none()) {
                push_attr(out, "align", align);
            }
            /* Issue #1097 — a browser turns a photo by itself; the frame
            around it is of the stored pixels. */
            let as_stored = w
                .source
                .and_then(|doc| doc.media.get(media_key.as_deref().unwrap_or(rel_id)))
                .and_then(|blob| crate::browser_style(&blob.data));
            let own = match &framed {
                Some(f) => f.style.as_str(),
                None => place.css.as_str(),
            };
            let style = [own, as_stored.unwrap_or_default()];
            let style: Vec<&str> = style.into_iter().filter(|css| !css.is_empty()).collect();
            if !style.is_empty() {
                push_attr(out, "style", &style.join(";"));
            }
            out.push_str("/>");
            if let Some(f) = &framed {
                out.push_str(f.close);
                out.push_str(place.close_around());
            }
        }
        InlineKind::FootnoteRef { .. } | InlineKind::EndnoteRef { .. } => {
            /* The number the document shows for the note (issue #718), its
            id where there is no document. */
            let Some((at, custom)) = html_note::referred(&obj.kind) else {
                return;
            };
            let marker = w.note_marker(at);
            if w.within.is_none() && w.notes.iter().any(|note| note.at == at) {
                html_note::push_number(at, false, (!custom).then_some(&marker), out);
            } else {
                out.push_str("<sup>");
                escape_text_into(&marker, out);
                out.push_str("</sup>");
            }
        }
        InlineKind::NoteSelfRef { .. } => {
            /* Copied out of a note, it is no number of anything. */
            if let Some(at) = w.within {
                html_note::push_number(at, true, Some(&w.note_marker(at)), out);
            }
        }
        InlineKind::TextBox { story, .. } => {
            /* Issue #83 — a text box copies as its story text. */
            html_object::push_story_text(&story.body, &mut 0, out);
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
        InlineKind::PositionalTab { .. } => push_text("\t", 0, 1, out),
        /* Issue #275 — a form field copies as what it shows. */
        InlineKind::FormField { field } => escape_text_into(&field.shown_text(), out),
        InlineKind::Math { formula } => {
            crate::html_math::formula_html(formula, obj.source_xml.as_deref(), out);
        }
        /* Issue #860 — a horizontal line is HTML's own; a watermark
        belongs to the pages, not to the text that is copied. */
        InlineKind::HorizontalLine(l) => out.push_str(&l.to_html(true)),
        InlineKind::Watermark(_) => {}
    }
    if carried {
        out.push_str("</span>");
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

/// Twips as an exact CSS `pt` length (1 pt = 20 twips): `4513` →
/// `225.65pt`, read back by [`css_length_to_twips`] to the same twips.
pub(crate) fn twips_to_css_pt(tw: i32) -> String {
    let (whole, frac) = (tw / 20, (tw % 20).abs() * 5);
    if frac == 0 {
        format!("{whole}pt")
    } else {
        let sign = if tw < 0 && whole == 0 { "-" } else { "" };
        let frac = format!("{frac:02}");
        format!("{sign}{whole}.{}pt", frac.trim_end_matches('0'))
    }
}

/// A table ([`html_table::push_table`]) with everything our own paste reads.
fn emit_table(t: &Table, w: &mut Writer<'_>, out: &mut String) {
    let how = TableHtml {
        doc: w.source,
        around: w.rtl,
        lists: true,
    };
    let around = (w.rtl, w.cell.take());
    push_table(
        t,
        how,
        &mut |cell, out| {
            (w.rtl, w.cell) = (cell.rtl, cell.text);
            emit_blocks_into(cell.blocks, w, out);
        },
        out,
    );
    (w.rtl, w.cell) = around;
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
    let mut lists = OpenLists::new(w.rtl);
    let mut controls = BlockControls::default();
    let style = |i: usize| match blocks.get(i)? {
        Block::Paragraph(p) => Some(p.style_id.as_deref()),
        Block::Table(_) => None,
    };
    for (i, b) in blocks.iter().enumerate() {
        let own = style(i);
        let alike = |i: Option<usize>| own.is_some() && i.and_then(style) == own;
        w.alike = [alike(i.checked_sub(1)), alike(Some(i + 1))];
        let item = match b {
            Block::Paragraph(p) => p.list_item.map(|it| (p, it)),
            Block::Table(_) => None,
        };
        /* Issue #1088 — a list goes on in the control, and behind it. */
        let begun = controls.begin(b, &w.objects, w.source);
        if !begun.is_empty() {
            lists.close(out);
            out.push_str(&begun);
        }
        let Some((p, item)) = item else {
            lists.close(out);
            match b {
                Block::Paragraph(p) => emit_paragraph(p, w, out),
                Block::Table(t) => emit_table(t, w, out),
            }
            out.push_str(&controls.end(b));
            continue;
        };
        emit_list_item(p, item, &mut lists, w, out);
        let ended = controls.end(b);
        if !ended.is_empty() {
            lists.close(out);
            out.push_str(&ended);
        }
    }
    lists.close(out);
    out.push_str(&controls.end_all());
}

#[inline(never)]
fn emit_list_item(
    p: &Paragraph,
    item: ListItem,
    lists: &mut OpenLists,
    w: &mut Writer<'_>,
    out: &mut String,
) {
    let tag = list_tag(w.source, item.num_id, item.ilvl.min(8));
    let rtl = paragraph_direction(p, w.source) == Some(TextDirection::Rtl);
    let mut attributes = |own: bool, _: i32, out: &mut String| {
        out.push_str(&format!(" data-nge-list=\"{}\"", item.num_id));
        w.push_list_id(item.num_id, out);
        if own && let Some(doc) = w.source {
            if tag == "ol" {
                out.push_str(&number_attributes(doc, p, item));
            }
            if let Some(level) = doc.numbering.level_for(item.num_id, item.ilvl) {
                push_level_look(level, out);
            }
        }
    };
    lists.next_item(item, tag, rtl, 0, &mut attributes, out);
    push_paragraph_attrs(p, lists.rtl(), w, out);
    out.push('>');
    emit_paragraph_content(p, w, out);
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
    clipboard_html(blocks, source, None, &[], &|| source.note_markers())
}

/// Issue #968 — [`to_clipboard_html`] with `objects` to write what HTML has no
/// element for, (issue #1086) the `notes` that go along
/// ([`crate::DocumentTree::copied_notes`]) and `labels`: the numbers the notes
/// have on the page (#238).
pub fn to_clipboard_html_with(
    blocks: &[Block],
    source: &crate::DocumentTree,
    objects: &dyn ObjectWriter,
    notes: &[CopiedNote],
    labels: crate::NoteLabels,
) -> ClipboardHtml {
    clipboard_html(blocks, source, Some(objects), notes, labels)
}

fn clipboard_html(
    blocks: &[Block],
    source: &crate::DocumentTree,
    objects: Option<&dyn ObjectWriter>,
    notes: &[CopiedNote],
    labels: crate::NoteLabels,
) -> ClipboardHtml {
    let in_notes = [crate::NoteKind::Footnote, crate::NoteKind::Endnote]
        .map(|kind| (kind, objects.map(|write| write.in_notes(kind))));
    let mut w = Writer {
        labels: Some(labels),
        source: Some(source),
        objects: Objects::new(objects),
        embed: true,
        budget: MAX_CLIPBOARD_MEDIA_BYTES,
        embedded: Vec::new(),
        fragment: blocks,
        named: Vec::new(),
        markers: OnceCell::new(),
        notes,
        within: None,
        rtl: false,
        cell: None,
        alike: [false; 2],
        breaks: CopiedBreaks::of(blocks),
    };
    let mut html = String::new();
    /* The copy ends with the mark of a paragraph: the empty one behind it is
    a line of its own only for a program that would show it. */
    let (shown, mark) = match blocks {
        [rest @ .., Block::Paragraph(last)] if !rest.is_empty() && is_bare(last) => (rest, true),
        _ => (blocks, false),
    };
    emit_blocks_into(shown, &mut w, &mut html);
    if mark {
        html.push_str("<br class=\"Apple-interchange-newline\" ");
        html.push_str(COPIED_MARK);
        html.push('>');
    }
    html_note::push_notes(notes, &mut html, |note, out| {
        w.within = Some(note.at);
        let rows = source.note_rows(note.at);
        let part = in_notes.iter().find(|(kind, _)| *kind == rows);
        w.objects
            .written_by(part.and_then(|(_, write)| write.as_deref()));
        emit_blocks_into(&note.body, &mut w, out);
    });
    let copied = blocks
        .iter()
        .chain(notes.iter().flat_map(|note| &note.body));
    ClipboardHtml {
        html: html_styles::with_styles(html, copied, source, objects),
        media: w.embedded,
    }
}

/// Whether a copy of ours ends with the mark of its last paragraph: an empty
/// one stands behind it when it is read.
pub fn ends_with_its_mark(html: &str) -> bool {
    html.contains(COPIED_MARK)
}

/// Nothing is in it, and nothing is to be said of it.
fn is_bare(p: &Paragraph) -> bool {
    p.text.is_empty()
        && p.fields.is_empty()
        && p.list_item.is_none()
        && p.body_xml.is_none()
        && p.source_markup.is_none()
}

/// What the HTML writer knows of the document it writes from: the
/// source tree (issue #579: picture bytes; issue #714: list formats,
/// heading levels) and how many picture bytes it may still embed.
struct Writer<'a> {
    /// `None` writes pointers only (the pre-#579 `src=""` form), lists
    /// as `<ul>` and no heading elements.
    source: Option<&'a crate::DocumentTree>,
    /// The objects HTML has no element for (issue #968).
    objects: Objects<'a>,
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
    /// What the document shows for its notes, asked once one is copied.
    labels: Option<crate::NoteLabels<'a>>,
    markers: OnceCell<HashMap<crate::NoteAnchor, String>>,
    /// Issue #1086 — the notes that are written behind the text.
    notes: &'a [CopiedNote],
    /// The one that is being written.
    within: Option<crate::NoteAnchor>,
    /// The markup around the next element runs from the right.
    rtl: bool,
    /// What the table around it gives the text (issue #836).
    cell: Option<CellText>,
    /// The paragraph above the next one is in its style, and the one below.
    alike: [bool; 2],
    /// Issue #1207 — the sections that end in it.
    breaks: CopiedBreaks,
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
            labels: None,
            objects: Objects::new(None),
            embed: false,
            budget: 0,
            embedded: Vec::new(),
            fragment: &[],
            named: Vec::new(),
            markers: OnceCell::new(),
            notes: &[],
            within: None,
            rtl: false,
            cell: None,
            alike: [false; 2],
            breaks: CopiedBreaks::of(&[]),
        }
    }

    /// The number the note `at` shows.
    fn note_marker(&self, at: crate::NoteAnchor) -> String {
        let shown = self.labels.and_then(|labels| {
            let markers = self.markers.get_or_init(labels);
            markers.get(&at).cloned()
        });
        shown.unwrap_or_else(|| at.id.to_string())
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

/// Value of attribute `name` in a start-tag body (`span style="..."`),
/// quoted with `"` or `'`, or unquoted (`p dir=RTL` — Word's clipboard
/// HTML), in which case it runs to the next whitespace. Character
/// references in the value are decoded (issue #713: the writer escapes
/// every attribute value, so `&quot;` / `&amp;` must read back as `"` /
/// `&` — a link's `?a=1&amp;b=2` is `?a=1&b=2`).
pub(crate) fn extract_attr(body: &str, name: &str) -> Option<String> {
    attr(body, name).map(std::borrow::Cow::into_owned)
}

/// Byte index of the first ASCII-case-insensitive `needle` in `hay`.
/// `needle` is ASCII, so the index is a char boundary.
pub(crate) fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    hay.as_bytes()
        .windows(n.len())
        .position(|w| w.eq_ignore_ascii_case(n))
}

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
pub(crate) struct HtmlMedia<'a> {
    /// The target's media; `None` resolves keys only (no `data:` decode).
    existing: Option<&'a HashMap<String, ImageBlob>>,
    /// Blobs this parse registered, under their new keys, in document
    /// order (one entry per distinct picture).
    pub(crate) added: Vec<(String, ImageBlob)>,
    /// Issue #616 — every `<img>` that resolved to no picture, and why.
    pub(crate) skipped: Vec<PictureSkip>,
    /// Issue #1125 — the pictures that came beside the HTML.
    pub(crate) brought: Brought<'a>,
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
        let found = self.found(body, rel, key, existing);
        /* Issue #616 — dropped, and the reply will say why. */
        found.map_err(|why| self.skipped.push(why)).ok()
    }

    fn found(
        &mut self,
        body: &str,
        rel: Option<String>,
        key: Option<String>,
        existing: &HashMap<String, ImageBlob>,
    ) -> Result<(String, Option<String>), PictureSkip> {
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
                return Ok((rel, key));
            }
            return Ok((self.register(blob)?, None));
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
            return Ok((rel, key));
        }
        if let Some(picture) = self.brought.named_in(body) {
            let blob = self.brought.fitting(picture)?;
            let twin = same_picture(existing, &blob);
            return Ok((twin.map_or_else(|| self.register(blob), Ok)?, None));
        }
        let refusal = decoded.and_then(Result::err);
        Err(picture_skip(body, src.as_deref(), refusal))
    }

    /// Whether `key` is taken.
    pub(crate) fn holds(&self, key: &str) -> bool {
        self.blob(key).is_some()
    }

    /// The blob `key` names here.
    pub(crate) fn blob(&self, key: &str) -> Option<&ImageBlob> {
        let added = self.added.iter().rev().find(|(k, _)| k == key);
        added
            .map(|(_, blob)| blob)
            .or_else(|| self.existing?.get(key))
    }

    /// Register `blob` under a fresh key (one key per distinct picture of
    /// the fragment), where the document has room for it.
    fn register(&mut self, blob: ImageBlob) -> Result<String, PictureSkip> {
        if let Some((k, _)) = self.added.iter().find(|(_, b)| b.data == blob.data) {
            return Ok(k.clone());
        }
        self.brought.make_room(blob.data.len())?;
        let existing = self.existing;
        let added = &self.added;
        let key = mint_media_key(existing.map_or(0, HashMap::len) + added.len(), |k| {
            existing.is_some_and(|m| m.contains_key(k)) || added.iter().any(|(a, _)| a == k)
        });
        self.added.push((key.clone(), blob));
        Ok(key)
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
    match src.map(str::trim) {
        None | Some("") => PictureSkip::NoData,
        Some(src) if is_web_address(src) => PictureSkip::WebAddress,
        Some(_) => PictureSkip::LinkedFile,
    }
}

/// `http:`, `https:`, and what begins with `//` and takes the page's.
fn is_web_address(src: &str) -> bool {
    let scheme = src.split_once(':').map(|(scheme, _)| scheme);
    let web = |s: &str| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https");
    scheme.is_some_and(web) || src.starts_with("//")
}

/// Issue #806 — whether the `src` of a picture names a file no page can read:
/// `file:///…/clip_image001.png`, the `cid:` of an e-mail.
pub(crate) fn names_a_file(src: &str) -> bool {
    let src = src.trim();
    let data = src.get(..5);
    let holds_it = data.is_some_and(|s| s.eq_ignore_ascii_case("data:"));
    !(src.is_empty() || holds_it || is_web_address(src))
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
///   a list of its own, once per list of the fragment: the levels of a new
///   one, in the look of its source ([`crate::html_list_level`], #1063);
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
    pub(crate) media: HtmlMedia<'a>,
    /// Issue #968 — what reads an object our own copy carries; `None`: its
    /// text is pasted.
    pub(crate) objects: Option<&'a dyn ObjectReader>,
    /// What the charts among them say, by the names of their parts.
    pub(crate) charts: Vec<(String, Arc<crate::chart::ChartSpec>)>,
    /// How many of them were read, forms included.
    pub(crate) carried: usize,
    /// How many pictures came with their own markup (issue #1089).
    pub(crate) carried_pictures: usize,
    /// How many phonetic guides did (issue #1189).
    pub(crate) guides: usize,
    /// Issue #858 — what reads a formula our own copy carries; `None`: its
    /// linear text is pasted.
    formulas: Option<crate::html_math::FormulaReader>,
    /// The document adopted into: its styles cascade the parsed paragraphs.
    doc: Option<&'a crate::DocumentTree>,
    /// The target's numbering, as list adoption grows it; `None`: no lists.
    pub(crate) numbering: Option<Arc<NumberingDefinitions>>,
    /// The room there is where the fragment lands, when the caller knows it
    /// ([`Self::with_room`]).
    pub(crate) room: Option<crate::TextArea>,
    /// The kind of story that is ([`Self::landing_in`]).
    pub(crate) place: PastePlace,
    /// The fragment's lists there.
    lists: FragmentLists,
    /// Issues #801 / #1085 / #1301 — the target with the styles the fragment
    /// needs.
    pub(crate) styled: Option<crate::DocumentTree>,
    /// Issue #1301 — the styles the fragment brings.
    pub(crate) brought: html_styles::Brought,
    /// Issue #801 — each character style the fragment names: the target's id
    /// for it, `None` where the target knows no such style.
    character_styles: HashMap<String, Option<String>>,
    /// Issue #1085 — likewise each paragraph style that is not the target's
    /// by its id.
    paragraph_styles: HashMap<PStyle, Option<String>>,
    /// Issue #1086 — the notes the fragment brings.
    pub(crate) notes: html_note::Notes,
    /// Issue #1088 — the content controls where it lands.
    pub(crate) controls: Landing,
    /// Issue #1277 — which ends of comments the fragment has named, `true` for
    /// a start; `None`: it brings none ([`crate::comment_copy`]).
    pub(crate) comments: Option<HashSet<(u32, bool)>>,
    /// Issue #1207 — the section breaks it brings.
    pub(crate) breaks: PastedBreaks,
    /// Issue #1145 — what the fragment may still ask for beyond its own
    /// markup, its notes with it: cells its tables add, and bytes of style
    /// read once more ([`crate::html_reader`]).
    pub(crate) fill: Fill,
    pub(crate) again: usize,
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
    /// Issue #1125 — with it the document would hold more pictures than one
    /// that can be opened again.
    NoRoom,
    /// Issue #968 — not a picture but a drawing, a chart, a text box or a
    /// form field, which could not come along: its text stands for it.
    Drawing,
    /// Issue #1084 — a text box where none can stand
    /// ([`PastePlace::refuses`]): its text stands for it.
    TextBox,
}

/// The kind of story a fragment lands in ([`HtmlTarget::landing_in`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PastePlace {
    #[default]
    Body,
    HeaderFooter,
    /// A footnote or an endnote.
    Note,
    TextBox,
}

impl PastePlace {
    /// Whether an object can only stand in the line there: nothing floats in
    /// a note or in a text box.
    pub fn in_line(self) -> bool {
        matches!(self, PastePlace::Note | PastePlace::TextBox)
    }

    /// Why `object` cannot stand there. Word has text boxes in the text, in
    /// headers and in footers only, and no shape in a text box.
    pub(crate) fn refuses(self, object: &InlineObject) -> Option<PictureSkip> {
        let shape = object.drawing.is_some() && object.kind.chart_part().is_none();
        match object.kind {
            _ if !self.in_line() => None,
            InlineKind::TextBox { .. } => Some(PictureSkip::TextBox),
            _ if object.is_floating() || shape && self == PastePlace::TextBox => {
                Some(PictureSkip::Drawing)
            }
            _ => None,
        }
    }
}

/// What [`HtmlTarget::finish`] hands back for the target document.
#[derive(Debug, Default)]
pub struct HtmlAdoption {
    /// The blobs to add to the target's media map, keyed as the parsed
    /// pictures name them (issue #579).
    pub media: Vec<(String, ImageBlob)>,
    /// Issue #968 — what the charts among them say
    /// ([`crate::DocumentTree::charts`]).
    pub charts: Vec<(String, Arc<crate::chart::ChartSpec>)>,
    /// The target's numbering with the lists the fragment needed — `None`
    /// when it needed none the target lacked.
    pub numbering: Option<Arc<NumberingDefinitions>>,
    /// Issues #801 / #1085 — the target with the styles the fragment needed
    /// ([`crate::DocumentTree::adopt_styles_of`]); `None` when it lacked none.
    pub styled: Option<crate::DocumentTree>,
    /// Issue #1086 — the notes its references name, for the target's stories
    /// ([`crate::DocumentTree::with_pasted_notes`]).
    pub notes: Vec<PastedNote>,
    /// Issue #1277 — its text names comments, for the target
    /// ([`crate::DocumentTree::with_pasted_comments`]).
    pub commented: bool,
    /// Issue #1207 — the headers and footers its sections name
    /// ([`crate::DocumentTree::with_pasted_bands`]).
    pub bands: Vec<crate::PastedBand>,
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

    /// Issue #968 — read the objects a copy of ours carries through `reader`.
    pub fn with_object_reader(mut self, reader: &'a dyn ObjectReader) -> Self {
        self.objects = Some(reader);
        self
    }

    /// The fragment lands in text this wide, on pages this high: a table that
    /// asks for no width is that wide, one that asks for a part of it gets that
    /// part; no picture is larger.
    pub fn with_room(mut self, room: crate::TextArea) -> Self {
        self.room = Some(room);
        self
    }

    /// Issue #1125 — `pictures` came beside the HTML, of which the document
    /// takes any up to `most` bytes and `room` bytes of all, those in the HTML
    /// too.
    pub fn with_pictures(mut self, pictures: &'a [BroughtPicture], most: usize, room: u64) -> Self {
        self.media.brought = Brought::new(pictures, most, room);
        self
    }

    /// Issue #1084 — the fragment lands in a story of this kind, which may
    /// not hold everything the text of a document can.
    pub fn landing_in(mut self, place: PastePlace) -> Self {
        self.place = place;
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
                brought: Brought::default(),
            },
            objects: None,
            charts: Vec::new(),
            carried: 0,
            carried_pictures: 0,
            guides: 0,
            formulas: None,
            doc: None,
            numbering: None,
            room: None,
            place: PastePlace::Body,
            lists: FragmentLists::default(),
            styled: None,
            brought: html_styles::Brought::default(),
            character_styles: HashMap::new(),
            paragraph_styles: HashMap::new(),
            notes: html_note::Notes::default(),
            controls: Landing::default(),
            comments: None,
            breaks: PastedBreaks::default(),
            fill: Fill::default(),
            again: MAX_READ_AGAIN,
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
        crate::sort::natural(&mut skipped);
        HtmlAdoption {
            media: self.media.added,
            charts: self.charts,
            numbering: (self.numbering).filter(|_| self.lists.grew() || self.brought.grew()),
            styled: self.styled,
            notes: self.notes.finish(),
            commented: self.comments.is_some_and(|read| !read.is_empty()),
            bands: self.breaks.bands,
            skipped,
        }
    }

    /// The document adopted into.
    pub(crate) fn document(&self) -> Option<&'a crate::DocumentTree> {
        self.doc
    }

    /// How wide the text is where the fragment lands, in twips.
    pub(crate) fn text_width(&self) -> i32 {
        let room = self.room.and_then(|room| room.width_twips());
        room.unwrap_or(crate::DEFAULT_A4_CONTENT_TWIPS)
    }

    /// The object of our own copy that the element of the tag `body` stands
    /// for: a formula (issue #858), or one HTML has no element for (issue
    /// #968). `None`: its content is all there is.
    pub(crate) fn own_object(&mut self, body: &str) -> Option<InlineObject> {
        if !body.contains("data-nge-") {
            return None;
        }
        if let Some(payload) = attr(body, crate::html_math::PAYLOAD) {
            return crate::html_math::pasted_formula(&payload, self.formulas?);
        }
        self.carried_object(body)
    }

    /// What a paragraph of the list `mso` asks for (issue #749): the level is
    /// Word's (1-based), the format its style sheet's.
    pub(crate) fn word_item(&self, mso: MsoList) -> Wanted {
        let look = self.lists.sheet.get(&(mso.list, mso.level));
        let format = look.and_then(|look| look.format.clone());
        let ordered = format != Some(NumFmt::Bullet);
        Wanted {
            source: FragmentList::Word {
                list: mso.list,
                lfo: mso.lfo,
            },
            ordered,
            level: mso.level - 1,
            format: format.filter(|_| ordered),
            /* The sheet has every level of the list. */
            look: LevelLook::default(),
            number: None,
        }
    }

    /// The document as it will be: with the styles the fragment brought.
    pub(crate) fn styles(&self) -> Option<&crate::DocumentTree> {
        self.styled.as_ref().or(self.doc)
    }

    /// Issue #1085 — what its style gives `p` here, its lines in the colours
    /// one sees, as the markup has them.
    pub(crate) fn given_to(&self, p: &Paragraph) -> ParaProperties {
        let direction = ParaProperties {
            direction: p.direct_overrides.direction,
            ..ParaProperties::default()
        };
        let Some(doc) = self.styles() else {
            return direction;
        };
        let cascade = doc.style_cascade();
        let mut given = cascade.resolve(&doc.style_defaults, p.style_id.as_deref(), &direction);
        given.borders = given.borders.map(|b| b.in_theme(doc.theme.as_deref()));
        given
    }

    /// Issue #1085 — the target's id for the paragraph style `style` of the
    /// fragment, its definition added when the target lacks one that is Word's
    /// or that the fragment brings ([`html_styles`]); `None` when the target
    /// knows no such style.
    pub(crate) fn paragraph_style(&mut self, style: &PStyle) -> Option<String> {
        let Some(doc) = self.styles() else {
            return Some(style.id.to_string());
        };
        if let Some(own) = doc.styles.get(&*style.id)
            && (style.name.as_deref()).is_none_or(|name| own.name.eq_ignore_ascii_case(name))
        {
            return Some(own.id.clone());
        }
        if let Some(known) = self.paragraph_styles.get(style) {
            return known.clone();
        }
        let known = self.adopt_paragraph_style(style);
        self.paragraph_styles.insert(style.clone(), known.clone());
        known
    }

    fn adopt_paragraph_style(&mut self, style: &PStyle) -> Option<String> {
        let doc = self.styles()?;
        if let Some(name) = style.name.as_deref() {
            let same = doc.styles.values();
            let same = same.filter(|s| crate::own_styles::is_named(&s.id, &s.name, name));
            if let Some(found) = same.map(|s| &s.id).min() {
                return Some(found.clone());
            }
        }
        if let Some(brought) = self.brought_style(Kind::Paragraph, &style.id) {
            return Some(brought);
        }
        let id = match style.name.as_deref() {
            Some(name) => html_styles::id_of_word(Kind::Paragraph, name)?,
            None => style.id.to_string(),
        };
        crate::builtin_styles::builtin_paragraph_style(&id, "Normal")?;
        let doc = self.styles()?;
        let (defined, id) = doc.with_style_for(&id);
        if !doc.styles.contains_key(&id) {
            self.styled = Some(defined);
        }
        Some(id)
    }

    /// What text in the paragraph style and the character style named has
    /// before its own formatting.
    pub(crate) fn text_base(&self, style: Option<&str>, character: Option<&str>) -> SpanStyle {
        let Some(doc) = self.styles() else {
            return SpanStyle::default();
        };
        let named = SpanStyle {
            char_style: character.map(str::to_owned),
            ..SpanStyle::default()
        };
        doc.resolve_text_style(style, Some(&named))
    }

    /// The list element that the tag `name` (`ul`, `ol`, `li`, …) + `body`,
    /// declaring `css`, opens inside the list `outer`. Issue #970 — the first
    /// element of a list of ours says how to recognise the list it was copied
    /// from.
    pub(crate) fn list_element(
        &mut self,
        name: &str,
        body: &str,
        css: &str,
        outer: Option<&mut ListTag>,
    ) -> ListElement {
        if name == "li" {
            return ListElement::Item(ItemTag::open(body, css, outer));
        }
        let list = self.lists.open(name, body, css, outer.as_deref());
        if let Some(num_id) = list.source()
            && let Some(doc) = self.doc
            && let Some(id) = extract_attr(body, "data-nge-list-id")
        {
            self.lists
                .own
                .entry(num_id)
                .or_insert_with(|| crate::html_list::is_same_list(doc, num_id, &id));
        }
        ListElement::List(list)
    }

    /// Make `p`, a paragraph of the open `item` of `list`, what it is there
    /// ([`InItem`]); `by_style`: it was in the list through its style.
    pub(crate) fn place_in_item(
        &mut self,
        p: &mut Paragraph,
        (list, item): (&mut ListTag, &mut ItemTag),
        by_style: bool,
    ) {
        match item.place() {
            InItem::First => {
                let place = match by_style {
                    true => self.list_of_style(p),
                    false => {
                        Wanted::of(list, item).and_then(|want| self.list_item(&want, Some(list), p))
                    }
                };
                item.placed(place);
                self.cascade(p, place);
            }
            InItem::Under(item) => {
                self.cascade(p, None);
                self.indent_under(p, item);
            }
            InItem::Text => self.cascade(p, None),
        }
    }

    /// The place its style gives `p` in a list here.
    pub(crate) fn list_of_style(&self, p: &Paragraph) -> Option<ListItem> {
        self.styles()?.list_of_style(p.style_id.as_deref()?)
    }

    /// The target list item for `p`, an item of the open element `list` that
    /// asks for `want` ([`FragmentLists::join`]).
    ///
    /// Issue #970 — a list of another document is a list of its own here,
    /// except where the item's style binds one: a numbered heading pasted
    /// into a document whose headings are numbered is the next of those.
    pub(crate) fn list_item(
        &mut self,
        want: &Wanted,
        list: Option<&mut ListTag>,
        p: &Paragraph,
    ) -> Option<ListItem> {
        let numbering = self.numbering.as_mut()?;
        let style = p.style_id.as_deref();
        let doc = self.styled.as_ref().or(self.doc);
        if !matches!(want.source, FragmentList::Element(_))
            && self.lists.known(want.source).is_none()
            && let Some(doc) = doc.filter(|_| style.is_some())
            && let Some(bound) = doc
                .style_cascade()
                .para(&doc.style_defaults, style)
                .list_binding()
            && numbering.is_numbered(bound.num_id, want.level) == Some(want.ordered)
        {
            return Some(ListItem {
                num_id: bound.num_id,
                ilvl: want.level,
            });
        }
        Some(self.lists.join(numbering, want, list))
    }

    /// Issue #888 — `p`, a further paragraph of the list item `item`, starts
    /// where the item's text does.
    fn indent_under(&self, p: &mut Paragraph, item: ListItem) {
        let numbering = self.numbering.as_ref();
        if let Some(doc) = self.styles()
            && let Some(level) = numbering.and_then(|n| n.level_for(item.num_id, item.ilvl))
        {
            let cascade = doc.style_cascade();
            let style = cascade.para(&doc.style_defaults, p.style_id.as_deref());
            let mut indent = Indent::default();
            indent.set_start(level.indent.start_twips);
            indent.set_first_line(0);
            p.direct_overrides.indent = indent.zeros_over(&style.indent, &Indent::default());
            cascade.recompute(p, &doc.style_defaults);
        }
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
        let brought = self.brought_style(Kind::Character, id);
        let doc = self.styles()?;
        let (defined, id) = doc.with_char_style_for(brought.as_deref().unwrap_or(id));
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
    /// removal is recorded), and an item keeps its list whatever its style;
    /// ours says when that was the style's doing ([`Self::list_of_style`]).
    pub(crate) fn cascade(&self, p: &mut Paragraph, list: Option<ListItem>) {
        match self.styles() {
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

    /// Issue #968 — `p`, read from a file format, formatted by the target's
    /// styles; its list is its own.
    pub(crate) fn restyle(&self, p: &mut Paragraph) {
        if let Some(doc) = self.styles() {
            doc.style_cascade().recompute(p, &doc.style_defaults);
        }
    }
}

/// Parse an `<img>` body's attributes into an `InlineObject` carrying
/// the image's media pointer (issue #579: a `data:` picture registered
/// through `media`, else `data-rel-id` / `data-media-key`) and EMU extents
/// (`data-width-emu` / `data-height-emu`, else CSS `width` / `height` of
/// its declarations `css`, else the attributes, else the size the picture
/// itself has). Returns `None` when the picture resolves to nothing — an
/// inline image without a blob or an archive target can't round-trip
/// through the paragraph's `inline_objects` list.
pub(crate) fn parse_img(
    body: &str,
    css: &str,
    target: &mut HtmlTarget<'_>,
) -> Option<InlineObject> {
    let (rel_id, media_key) = target.media.resolve(body)?;
    let blob = target.media.blob(media_key.as_deref().unwrap_or(&rel_id));
    /* Issue #1097 — a photo of another page stands the way its file says, as
    a browser shows it; the sizes below are of what is seen. */
    let ours = raw_attr(body, "data-width-emu").is_some();
    let as_stored =
        value_of(css, "image-orientation").is_some_and(|v| v.trim().eq_ignore_ascii_case("none"));
    /* Issue #806 — or whoever brought it says how it sits in its frame. */
    let brought = target.media.brought.named_in(body).and_then(|p| p.framing);
    let held = match blob {
        _ if brought.is_some() => brought.unwrap_or_default(),
        Some(blob) if !ours && !as_stored => crate::upright_framing(&blob.data),
        _ => crate::ImageFraming::default(),
    };
    let side = |exact: &str, name: &str| {
        let exact = attr(body, exact).and_then(|s| s.trim().parse::<i64>().ok());
        exact
            .or_else(|| {
                let twips = value_of(css, name)
                    .and_then(css_twips)
                    .or_else(|| attr(body, name).and_then(|v| css_twips(&v)))?;
                /* Bounded for the arithmetic only: the picture is made
                smaller as a whole below, never one side of it. */
                Some((twips.min(1.0e9) * EMU_PER_TWIP as f64).round() as i64)
            })
            .filter(|emu| *emu > 0)
    };
    let (width_emu, height_emu) = match (
        side("data-width-emu", "width"),
        side("data-height-emu", "height"),
    ) {
        (Some(w), Some(h)) => (w, h),
        (w, h) => {
            /* The picture keeps its proportions, as in a browser. */
            let (nw, nh) = blob
                .and_then(|blob| {
                    let (w, h) = crate::pixel_size(&blob.data)?;
                    Some(held.seen_sides(crate::natural_extent_emu(&blob.data, w, h)))
                })
                .unwrap_or((0, 0));
            let scaled = |side: i64, of: i64, by: i64| {
                (by > 0)
                    .then(|| i64::try_from(i128::from(side) * i128::from(of) / i128::from(by)).ok())
                    .flatten()
                    .unwrap_or(0)
            };
            match (w, h) {
                (Some(w), _) => (w, scaled(w, nh, nw)),
                (_, Some(h)) => (scaled(h, nw, nh), h),
                _ => (nw, nh),
            }
        }
    };
    /* A picture of another application that is larger than the text of a
    page goes in as Insert > Picture has it; one of ours has the size it was
    given. */
    let (width_emu, height_emu) = match target.room {
        Some(room) if !ours => {
            crate::shrink_to_fit(width_emu, height_emu, room.width_emu, room.page_height_emu)
        }
        _ => (width_emu, height_emu),
    };
    /* Issue #459 - pasted markup is as untrusted as a command: an
    extent past Word's 22 in (or negative) never reaches layout. */
    let (width_emu, height_emu) = held.seen_sides(crate::fit_extent_within_bound(
        width_emu.max(0),
        height_emu.max(0),
    ));
    let framing = if held.is_identity() {
        /* Issue #191 — our own clipboard's crop / rotation. */
        crate::image_framing_html::framing_from_attrs(|name| extract_attr(body, name))
    } else {
        held
    };
    let mut picture = InlineObject {
        /* `at` is filled in by the caller once the paragraph's running
        text length is known. */
        at: 0,
        kind: InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
            framing,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    picture.set_alt_text(
        &extract_attr(body, "alt").unwrap_or_default(),
        extract_attr(body, "data-nge-decorative").is_some(),
    );
    Some(target.with_own_markup(body, picture))
}

/// Issue #716 — a CSS length (`pt`, `px`, `in`, `cm`, `mm`; a bare number
/// is px, as HTML's `width` attribute means) in twips, bounded to a page
/// width Word can hold (22 in); `None` for anything else (`%`, `auto`, a
/// non-finite or negative number).
pub(crate) fn css_length_to_twips(v: &str) -> Option<i32> {
    Some(css_twips(v)?.round().min(22.0 * 1440.0) as i32)
}

/// The same, however long.
pub(crate) fn css_twips(v: &str) -> Option<f64> {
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
    Some(n * per)
}

/// Parse an HTML string into a `Vec<Block>` — paragraphs and tables
/// preserved as the engine block model ([`crate::html_reader`]). Tables
/// surface their cell shading + borders from CSS.
///
/// Issue #378 — the HTML door of the model's nesting bound (`.html` open
/// and HTML paste both come through here): a table whose cells would sit
/// deeper than [`crate::MAX_TABLE_NESTING`] cells keeps its text (one
/// paragraph per cell) and not its grid.
pub fn from_html_blocks(html: &str) -> Vec<Block> {
    from_html_blocks_into(html, &mut HtmlTarget::pointers_only())
}

/// Issue #579 / #714 — [`from_html_blocks`] for a paste (or a `.html`
/// open): the fragment is adopted into `target` ([`HtmlTarget`]) — a
/// `data:` picture is registered there instead of being dropped, a list
/// item names a list the target has (or will have), every paragraph is
/// formatted through the target's style cascade. The caller applies
/// [`HtmlTarget::finish`] to the target before it splices the blocks in.
pub fn from_html_blocks_into(html: &str, target: &mut HtmlTarget<'_>) -> Vec<Block> {
    adopt_html(html, Source::Fragment, target)
}

/// Parse an HTML string into styled paragraphs, the ones in table cells
/// among them; an empty vec when there is no text content.
pub fn from_html(html: &str) -> Vec<Paragraph> {
    fn flatten(blocks: Vec<Block>, out: &mut Vec<Paragraph>) {
        for block in blocks {
            match block {
                Block::Paragraph(p) => out.push(p),
                Block::Table(t) => {
                    for cell in t.rows.into_iter().flat_map(|row| row.cells) {
                        flatten(cell.blocks, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    flatten(from_html_blocks(html), &mut out);
    out
}

fn adopt_html(html: &str, source: Source, target: &mut HtmlTarget<'_>) -> Vec<Block> {
    let sheets = style_sheets(html);
    /* Issue #749 — the list levels Word's `@list` rules declare. */
    if target.numbering.is_some() {
        target.lists.sheet = sheet_levels(&sheets);
    }
    let sheet = Sheet::new(&sheets);
    target.brought = html_styles::Brought::of(html);
    let html = displayed(html, &sheet);
    let notes = NoteTexts::of(&html);
    target.find_breaks(&html);
    let mut blocks = read_html(&html, &sheet, source, &notes, target);
    target.end_breaks(&mut blocks);
    let none = NoteTexts::default();
    target.read_notes(&notes, |html, target| {
        read_html(html, &sheet, Source::Page(None), &none, target)
    });
    blocks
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
    /// Issue #1086 — its notes ([`HtmlAdoption::notes`]).
    pub notes: Vec<PastedNote>,
    /// Issue #805 — the pictures the file has and the document does not
    /// ([`HtmlAdoption::skipped`]).
    pub skipped: Vec<(PictureSkip, u32)>,
}

/// Issue #339 — parse a complete `.html` file (`<head>` metadata never
/// becomes text) through the same parser the rich paste uses — paragraphs,
/// tables, styles, `dir` / CSS `direction` on block containers. A
/// document-level `dir` on `<body>` / `<html>` is inherited by every
/// paragraph (table cells included) that declares none itself, and by one of
/// `dir="auto"` without a letter.
pub fn from_html_document(html: &str) -> HtmlDocument {
    let direction = page_direction(html);
    /* What the page says beyond the look its document will have. */
    let empty = crate::DocumentTree::from_blocks(Vec::new()).with_new_document_look(true);
    let mut target = HtmlTarget::new(&empty);
    let mut blocks = adopt_html(html, Source::Page(direction), &mut target);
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
        notes: adopted.notes,
        skipped: adopted.skipped,
    }
}

/// What `<body>`, else `<html>`, says about the direction of the page.
fn page_direction(html: &str) -> Option<TextDirection> {
    let mut says = [None; 2];
    let mut at = 0;
    while let Some(tag) = next_tag(html, at) {
        at = tag.after;
        let page = match tag.name.as_ref() {
            "html" => 0,
            "body" => 1,
            _ => continue,
        };
        if tag.end {
            continue;
        }
        let css = attr(tag.body, "style").unwrap_or_default();
        says[page] = declared_direction(tag.body, &css);
        if page == 1 {
            break;
        }
    }
    says[1].or(says[0]).and_then(Dir::fixed)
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
    use crate::html_tags::decode_entities;
    use crate::{
        Alignment, BorderStroke, BorderStyle, CellBorders, CellProperties, Hyperlink,
        ParaProperties, RowProperties, StyleRun, TableCell, TableProperties, TableRow, VMergeRole,
    };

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
            look: None,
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
            changed: Vec::new(),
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
            changed: Vec::new(),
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
            changed: Vec::new(),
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
            changed: Vec::new(),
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
    /// and a run of them became one.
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
    /// line the author wrote, not inter-tag whitespace, so it is kept (as a
    /// browser keeps it); a paragraph of ASCII whitespace alone is still
    /// dropped. Word's clipboard HTML spells every empty paragraph
    /// `<p><o:p>&nbsp;</o:p></p>`: what is in an `<o:p>` is the mark's (issue
    /// #1038), the paragraph is empty.
    #[test]
    fn a_paragraph_holding_only_nbsp_is_kept() {
        let p = from_html("<p>one</p><p>&nbsp;</p><p>two</p>");
        let texts: Vec<&str> = p.iter().map(only_text).collect();
        assert_eq!(texts, ["one", "\u{a0}", "two"]);

        let p = from_html("<p class=MsoNormal><o:p>&nbsp;</o:p></p>");
        assert_eq!(p.len(), 1);
        assert_eq!(only_text(&p[0]), "");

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

    /// Issue #592 (audit sibling) - the colour reader sliced a hex colour by
    /// byte index after checking its BYTE length, so a multi-byte character
    /// in a `#...` colour of 3 or 6 bytes (`#` + e-acute + `a`) put a slice
    /// inside a scalar and panicked the same way. A pasted `style="color:..."`
    /// or `<font color>` reaches it.
    #[test]
    fn a_non_ascii_hex_colour_is_no_colour_not_a_panic() {
        for v in [
            "#\u{e9}a",
            "#a\u{e9}",
            "#\u{e9}\u{e9}\u{e9}",
            "#a\u{e9}a\u{e9}a",
            "#\u{634}\u{631}\u{643}",
            "#\u{1f600}\u{1f600}",
            "#ab\u{e9}",
        ] {
            assert_eq!(css_color_value(v).flatten(), None, "{v:?}");
        }
        assert_eq!(
            css_color_value("#abc").flatten(),
            Some([170, 187, 204, 255])
        );
        assert_eq!(css_color_value("#ff0000").flatten(), Some([255, 0, 0, 255]));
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

    /// Issue #501 - a pasted `font-size` lands inside what a document holds,
    /// 0.5..=1638 pt (issue #1039: a copy of half a point stays half a
    /// point); a non-finite one is no size at all.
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
        assert_eq!(size("0px"), Some(0.5));
        assert_eq!(size("0.5pt"), Some(0.5));
        assert_eq!(size("-4px"), Some(0.5));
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
            rows: vec![row].into(),
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }
    }

    /// Round-trip the cell shading + top-border through HTML and back.
    /// Issue #503 (residue): a pasted border width lands inside Word's
    /// 1/4 pt ..= 12 pt (2..=96 eighths of a point) whatever the CSS says -
    /// hostile numbers clamp, what is no length is no width (CSS `medium`),
    /// and a line of no width is none.
    #[test]
    fn pasted_border_widths_clamp_into_words_range() {
        let width = |css: &str| -> Option<u16> {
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
        };
        assert_eq!(width("1px"), Some(6));
        assert_eq!(width("16px"), Some(96), "12 pt itself");
        assert_eq!(width("16.2px"), Some(96), "97 eighths -> 96");
        assert_eq!(width("1e30px"), Some(96));
        assert_eq!(width("99999px"), Some(96));
        /* Issue #988 - Word writes points, others any CSS length. */
        assert_eq!(width("1.0pt"), Some(8));
        assert_eq!(width(".5PT"), Some(4));
        assert_eq!(width("1mm"), Some(23));
        assert_eq!(width("thin"), Some(6));
        assert_eq!(width("1e30pt"), Some(96));
        assert_eq!(width("0px"), None);
        assert_eq!(width("0"), None);
        assert_eq!(width("0.01px"), Some(2), "a drawn line is at least 1/4 pt");
        for none in ["-5px", "NaNpx", "infpx", "x"] {
            assert_eq!(width(none), Some(18), "{none}");
        }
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
                look: None,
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
            changed: Vec::new(),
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
            look: None,
        });
        p
    }

    /// A document holding `media` (the clipboard writer's source).
    fn doc_with_media(media: HashMap<String, ImageBlob>) -> crate::DocumentTree {
        let mut d = crate::DocumentTree::from_blocks(Vec::new());
        d.media = media.into();
        d
    }

    fn png_blob(fill: u8) -> ImageBlob {
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend([fill; 24]);
        ImageBlob {
            content_type: "image/png".into(),
            data: data.into(),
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
                data: vec![1, 2, 3].into(),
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
    /// out, the text of a range has every one.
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
            look: None,
        });
        let doc = crate::DocumentTree::from_rich_paragraphs([p, para_with_picture("k")]);
        let at = |b: u32, o: u32| crate::LogicalPos {
            path: crate::BlockPath::top(b),
            offset: o,
        };
        let plain = |s: crate::LogicalPos, e: crate::LogicalPos| {
            doc.targets_plain_text(&doc.range_targets(&s, &e))
        };
        assert_eq!(plain(at(0, 0), at(1, 5)), "ab\t\nab");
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
                Some(TextDirection::Ltr),
            ],
            "issue #398: `auto` is that of its first letter"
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
            look: None,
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
            "<p><span style=\"font-family:&quot;A\\&quot;B&lt;&#39;&amp;&quot;;\">x</span>\
             <o:p></o:p></p>",
            "the mark is not in that font"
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
        /* Issue #1085 — no gaps, and nothing the paragraph says itself. The
        heading is in no list because its style is in none (#1301). */
        let gaps = "margin-top:0pt;margin-bottom:0pt;\" data-nge-own=\"";
        assert_eq!(
            html,
            format!(
                "<h2 style=\"{gaps}list:style;\" data-nge-style=\"Heading2\">\
                 <span data-nge-given=\"style\" style=\"font-weight:normal;\">Title</span></h2>\
                 <ul dir=\"rtl\" data-nge-list=\"{bullets}\" data-nge-list-id=\"{bullets_id}\">\
                 <li dir=\"rtl\" style=\"text-align:center;{gaps}\">one\
                 <ul dir=\"ltr\" data-nge-list=\"{bullets}\">\
                 <li style=\"list-style-type:none\">\
                 <ul data-nge-list=\"{bullets}\"><li style=\"{gaps}\">deep</li></ul></li></ul>\
                 </li><li dir=\"ltr\" data-nge-no-dir=\"1\" style=\"{gaps}\">two</li></ul>\
                 <ol data-nge-list=\"{numbers}\" data-nge-list-id=\"{numbers_id}\">\
                 <li style=\"{gaps}\">n1</li></ol>\
                 <p style=\"{gaps}\"><a href=\"https://example.com/a?b=1&amp;c=2\" \
                 style=\"color:inherit;text-decoration:none\">go</a> bad</p>"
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
        one.direct_overrides.alignment = Some(Alignment::End);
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
            props: TableProperties {
                cell_margins: crate::CellMargins::STOCK,
                ..TableProperties::default()
            },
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
            ]
            .into(),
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
        let look = |v: &str| format!("style=\"vertical-align:{v};padding:0pt 5.4pt 0pt 5.4pt;\">");
        let wide = format!("<td colspan=\"2\" {}", look("top"));
        assert!(html.contains(&wide), "{html}");
        let tall = format!("<td rowspan=\"3\" {}", look("middle"));
        assert!(html.contains(&tall), "{html}");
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

    /// Issue #374 / #378 — a tag is found by its whole name in any spelling,
    /// one the input ends in is none, and many sibling tables are read in one
    /// pass.
    #[test]
    fn table_tags_are_matched_by_name_in_one_pass() {
        let tables = |html: &str| {
            let blocks = from_html_blocks(html);
            blocks
                .iter()
                .filter(|b| matches!(b, Block::Table(_)))
                .count()
        };
        assert_eq!(tables("ab<TaBlE x><tr><td>c</Table>tail"), 1);
        assert_eq!(tables("<tablex><tr><td>c</tablex>"), 0);
        assert_eq!(tables("<p>c</p><table"), 0);
        assert_eq!(tables("<p>c</p><tab"), 0);
        let siblings = "<table><tr><td>c</td></tr></table>".repeat(20_000);
        assert_eq!(from_html_blocks(&siblings).len(), 20_000);
    }
}
