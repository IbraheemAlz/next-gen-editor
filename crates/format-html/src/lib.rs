//! `format-html` — strict `DocumentTree` -> standalone HTML serializer.
//!
//! Sprint 9 deliverable. The rich-clipboard HTML in `engine::html` is the
//! clipboard payload (issues #579 / #714 / #716: picture bytes plus the
//! document-local pointers, `dir` / alignment / style / lists / links,
//! `colspan` / `rowspan`). This crate is the **file-export** path: a
//! free-standing HTML5 document with `<p dir="ltr|rtl">` per paragraph,
//! headings and nested lists with the numbers the page shows (issue #977),
//! table cells emitted with proper `colspan` / `rowspan` from `grid_span` /
//! `VMergeRole`, and inline images carried inline as
//! `src="data:image/...;base64,..."` from `DocumentTree.media` so the file
//! opens by itself.
//!
//! BiDi is preserved per-paragraph (UAX #9 runs per line — never flatten
//! across line breaks). Plain-text fallback lives in
//! `engine::DocumentTree::to_plain_text_file` as a sibling deliverable.
//!
//! Issue #226 — the body walk used to be the whole story: headers,
//! footers, footnote/endnote stories and text-box stories are separate
//! `DocumentTree` structures the body walk never visits, so they used to
//! export silently as nothing (a Tier-3 violation — no story content may
//! be dropped on export). This crate now also emits:
//!
//! - the first section's default header/footer band once each as a
//!   landmark `<header>` / `<footer>` (`First` / `Even` variants have no
//!   flattened-document equivalent — no page concept survives export —
//!   so they ride as `data-header-first-rid` / `data-header-even-rid` /
//!   `data-footer-first-rid` / `data-footer-even-rid` attributes instead
//!   of a second element);
//! - footnotes/endnotes as a trailing region mirroring the #203 a11y
//!   mirror's structure: each footnote an `<aside role="doc-footnote">`,
//!   every endnote an `<li>` inside one trailing
//!   `<section role="doc-endnotes">`, with `<a role="doc-noteref">` links
//!   at the in-text reference marks. The visible marker is document-order
//!   (`DocumentTree::note_markers`) unless the caller passes painted
//!   per-page labels through [`to_html_with_note_markers`] /
//!   [`to_html_fragment_with_note_markers`] — the engine-wasm caller does
//!   this whenever a live layout snapshot exists (`painted_note_markers`);
//! - text-box stories inline as an `<aside>` at their anchor paragraph,
//!   recursing through the same block walk as the body (previously a
//!   bespoke plain-text join that silently dropped a box's own
//!   formatting, images and nested boxes).

use engine::html::{OpenLists, list_tag, number_attributes};
use engine::text_ground::automatic_text_color;
use engine::{
    Block, BorderStyle, CellBorders, CellProperties, DocumentTree, FontFamily, InlineKind,
    InlineObject, Paragraph, SpanStyle, StyleRun, Table, TextDirection, UnderlineStyle,
};
use std::cell::Cell;
use std::collections::HashMap;

/// Top-level entry point — render the whole `DocumentTree` as a
/// standalone HTML5 document. UTF-8 encoded, with a `<meta>` declaring
/// the encoding so a downstream tool that re-opens the file picks the
/// right codec. Body wraps the blocks in a `dir="auto"` container so a
/// per-paragraph `dir` override always wins. Note markers are document
/// order — see [`to_html_with_note_markers`] for a caller with a live
/// layout snapshot.
pub fn to_html(doc: &DocumentTree) -> String {
    to_html_with_note_markers(doc, &doc.note_markers())
}

/// [`to_html`], with a caller-supplied override for the footnote/endnote
/// marker labels (both at the in-text reference mark and on the trailing
/// note region). This crate has no access to a live layout, so it can
/// only ever compute the plain document-order labels
/// (`DocumentTree::note_markers`); a caller that holds a layout snapshot
/// — engine-wasm's `painted_note_markers` — passes the PAINTED per-page
/// label instead (the number a footnote actually carries on the page it
/// lands on, for an each-page-restart numbering scheme).
pub fn to_html_with_note_markers(
    doc: &DocumentTree,
    note_markers: &HashMap<engine::NoteAnchor, String>,
) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\
         <title>Document</title></head><body dir=\"auto\">",
    );
    emit_document_body(doc, note_markers, &mut out);
    out.push_str("</body></html>");
    out
}

/// Render just the block sequence (no `<html>` envelope) — useful for
/// embedding a document fragment into an existing host page. Identical
/// rules as `to_html` for paragraphs, tables, inline images, and (issue
/// #226) stories. Note markers are document order — see
/// [`to_html_fragment_with_note_markers`] for a caller with a live layout
/// snapshot.
pub fn to_html_fragment(doc: &DocumentTree) -> String {
    to_html_fragment_with_note_markers(doc, &doc.note_markers())
}

/// [`to_html_fragment`] with the [`to_html_with_note_markers`] override.
pub fn to_html_fragment_with_note_markers(
    doc: &DocumentTree,
    note_markers: &HashMap<engine::NoteAnchor, String>,
) -> String {
    let mut out = String::with_capacity(512);
    emit_document_body(doc, note_markers, &mut out);
    out
}

/// Shared body for [`to_html_with_note_markers`] /
/// [`to_html_fragment_with_note_markers`]: header band, body blocks,
/// trailing notes, footer band. Issue #857 — the document a reader sees:
/// hidden text never leaves it this way.
fn emit_document_body(
    doc: &DocumentTree,
    note_markers: &HashMap<engine::NoteAnchor, String>,
    out: &mut String,
) {
    let shown = doc.without_hidden_text();
    let doc = &*shown;
    let media = Media::new(doc, note_markers);
    emit_hf_band("header", doc, &doc.headers, |s| &s.header_refs, &media, out);
    emit_blocks(&doc.blocks_slice(), &media, out);
    emit_trailing_notes(doc, &media, out);
    emit_hf_band("footer", doc, &doc.footers, |s| &s.footer_refs, &media, out);
}

/* --------------------------------------------------------------------- */
/* Block dispatch                                                        */
/* --------------------------------------------------------------------- */

/// Document-scoped export context: the media table inline images
/// resolve against, plus (issue #80, extended by #226) the note markers
/// a footnote/endnote reference and its trailing region export their
/// displayed number with, not their OOXML id — document order by
/// default, or a caller's painted-label override (see
/// [`to_html_with_note_markers`]).
struct Media<'a> {
    /// Issue #801 — a run names its character style; what it looks like is
    /// in the document's style table.
    doc: &'a DocumentTree,
    headings: engine::toc::HeadingLevels<'a>,
    blobs: &'a HashMap<String, engine::ImageBlob>,
    markers: &'a HashMap<engine::NoteAnchor, String>,
    /// Issue #786 — a table's direction may come from its table style.
    table_styles: &'a HashMap<String, engine::TableStyle>,
    /// Issue #1019 — the shading of the cell being written.
    ground: Cell<Option<[u8; 4]>>,
}

impl<'a> Media<'a> {
    fn new(doc: &'a DocumentTree, markers: &'a HashMap<engine::NoteAnchor, String>) -> Self {
        Self {
            doc,
            headings: engine::toc::HeadingLevels::of(doc),
            blobs: &doc.media,
            markers,
            table_styles: &doc.table_styles,
            ground: Cell::new(None),
        }
    }

    /// Issue #1019 — the colour text without one has on `fill`, where it is
    /// another than around it.
    fn ink_on(&self, fill: Option<[u8; 4]>) -> Option<[u8; 4]> {
        let ink = automatic_text_color(fill.or(self.ground.get()));
        (ink != automatic_text_color(self.ground.get())).then_some(ink)
    }
}

/// Issue #226 — the DOM id a note's trailing region is written at, and
/// the in-text `<a role="doc-noteref">`'s link target: mirrors
/// engine-wasm's `a11y_note_id` (issue #203) so both the a11y mirror and
/// the exported file address the same note the same way.
fn note_dom_id(anchor: engine::NoteAnchor) -> String {
    match anchor.kind {
        engine::NoteKind::Footnote => format!("footnote-{}", anchor.id),
        engine::NoteKind::Endnote => format!("endnote-{}", anchor.id),
    }
}

/// Issue #226 — the first section's default header/footer band, emitted
/// once as a landmark `<header>` / `<footer>` (browsers assign these the
/// implicit `banner` / `contentinfo` ARIA role already). A section with
/// no `default` slot — or whose `default` rid does not resolve to a
/// parsed part — emits nothing. `First` / `Even` variants have no
/// flattened-document equivalent (a static export has no page concept to
/// switch bands on), so their part ids ride as `data-{tag}-first-rid` /
/// `data-{tag}-even-rid` attributes instead of a second element — lossy
/// for round-trip, but at least discoverable, never silently dropped.
fn emit_hf_band(
    tag: &str,
    doc: &DocumentTree,
    parts: &HashMap<String, Vec<Block>>,
    refs_of: impl Fn(&engine::Section) -> &engine::HeaderFooterRefs,
    media: &Media<'_>,
    out: &mut String,
) {
    let Some(section) = doc.effective_sections().into_iter().next() else {
        return;
    };
    let refs = refs_of(&section);
    let Some(default_rid) = refs.default.as_deref() else {
        return;
    };
    let Some(blocks) = parts.get(default_rid) else {
        return;
    };
    out.push('<');
    out.push_str(tag);
    for (attr, rid) in [
        (format!("data-{tag}-first-rid"), refs.first.as_deref()),
        (format!("data-{tag}-even-rid"), refs.even.as_deref()),
    ] {
        if let Some(rid) = rid {
            out.push(' ');
            out.push_str(&attr);
            out.push_str("=\"");
            escape_attr_into(rid, out);
            out.push('"');
        }
    }
    out.push('>');
    emit_blocks(blocks, media, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// Issue #226 (mirrors #203's a11y structure) — footnotes/endnotes as a
/// trailing region: each footnote an `<aside role="doc-footnote">`,
/// every endnote an `<li>` filed into one trailing
/// `<section role="doc-endnotes">` (DPUB-ARIA 1.1's replacement for the
/// deprecated `doc-endnote` role) — in document order of first
/// reference, deduplicated (a note referenced more than once is written
/// once). Each region opens with its visible marker (`<sup>…</sup>`,
/// from `media.markers`) since — unlike the visually-hidden a11y mirror —
/// an exported file has no on-canvas number to fall back on.
fn emit_trailing_notes(doc: &DocumentTree, media: &Media<'_>, out: &mut String) {
    if doc.footnote_stories.is_empty() && doc.endnote_stories.is_empty() {
        return;
    }
    let mut seen: std::collections::HashSet<engine::NoteAnchor> = std::collections::HashSet::new();
    let mut endnotes = String::new();
    for r in doc.note_references() {
        if !seen.insert(r.anchor) {
            continue;
        }
        let Some(story) = doc.note_story(r.anchor) else {
            continue;
        };
        let marker = media
            .markers
            .get(&r.anchor)
            .cloned()
            .unwrap_or_else(|| r.anchor.id.to_string());
        let dom_id = note_dom_id(r.anchor);
        match r.anchor.kind {
            engine::NoteKind::Footnote => {
                out.push_str("<aside role=\"doc-footnote\" id=\"");
                escape_attr_into(&dom_id, out);
                out.push_str("\">");
                push_note_marker(&marker, out);
                emit_blocks(&story.body, media, out);
                out.push_str("</aside>");
            }
            engine::NoteKind::Endnote => {
                endnotes.push_str("<li id=\"");
                escape_attr_into(&dom_id, &mut endnotes);
                endnotes.push_str("\">");
                push_note_marker(&marker, &mut endnotes);
                emit_blocks(&story.body, media, &mut endnotes);
                endnotes.push_str("</li>");
            }
        }
    }
    if !endnotes.is_empty() {
        out.push_str("<section role=\"doc-endnotes\" aria-label=\"Endnotes\"><ol>");
        out.push_str(&endnotes);
        out.push_str("</ol></section>");
    }
}

fn push_note_marker(marker: &str, out: &mut String) {
    out.push_str("<sup>");
    escape_text_into(marker, out);
    out.push_str("</sup> ");
}

fn emit_blocks(blocks: &[Block], media: &Media<'_>, out: &mut String) {
    let mut lists = OpenLists::default();
    for b in blocks {
        match b {
            Block::Paragraph(p) => emit_paragraph(p, &mut lists, media, out),
            Block::Table(t) => {
                lists.close(out);
                emit_table(t, media, out);
            }
        }
    }
    lists.close(out);
}

/* --------------------------------------------------------------------- */
/* Paragraph                                                             */
/* --------------------------------------------------------------------- */

fn dir_attr(dir: Option<TextDirection>) -> &'static str {
    match dir {
        Some(TextDirection::Rtl) => " dir=\"rtl\"",
        Some(TextDirection::Ltr) => " dir=\"ltr\"",
        None => "",
    }
}

/// A list item shows the marker the page shows: the `<ol>` says where it
/// starts for a reader that counts by itself, and the item its exact
/// marker (`2.1`, `(أ)`), which no counter style of CSS spells.
fn push_marker_style(marker: &str, out: &mut String) {
    if marker.is_empty() {
        out.push_str(" style=\"list-style-type:none\"");
        return;
    }
    let mut css = String::from("list-style-type:'");
    for c in marker.chars().filter(|c| !c.is_control()) {
        if matches!(c, '\'' | '\\') {
            css.push('\\');
        }
        css.push(c);
    }
    css.push_str(" '");
    out.push_str(" style=\"");
    escape_attr_into(&css, out);
    out.push('"');
}

/// Issue #977 — a heading is `<h1>`…`<h6>`, its number (as Word's own HTML
/// has it) the first of its text; a list item is an `<li>` of nested lists.
fn emit_paragraph(p: &Paragraph, lists: &mut OpenLists, media: &Media<'_>, out: &mut String) {
    const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
    let heading = media
        .headings
        .level(p)
        .and_then(|l| HEADINGS.get(usize::from(l).checked_sub(1)?).copied());
    let marker = p.resolved_marker.as_deref().unwrap_or_default();
    let item = p.list_item.filter(|_| heading.is_none());
    let mut element = heading.unwrap_or("p");
    if let Some(item) = item {
        let tag = list_tag(Some(media.doc), item.num_id, item.ilvl.min(8));
        let mut attributes = |own: bool, out: &mut String| {
            /* The room for the markers is on the list's own start side. */
            out.push_str(dir_attr(p.props.direction));
            if own && tag == "ol" {
                out.push_str(&number_attributes(media.doc, p, item));
            }
        };
        lists.next_item(item, tag, &mut attributes, out);
        element = "";
    } else {
        lists.close(out);
        out.push('<');
        out.push_str(element);
    }
    out.push_str(dir_attr(p.props.direction));
    if item.is_some() {
        push_marker_style(marker, out);
    }
    out.push('>');
    if heading.is_some() && !marker.is_empty() {
        escape_text_into(marker, out);
        out.push(' ');
    }
    /* Walk paragraph spans + inline-object anchors in document order.
    Each inline object owns one OBJECT REPLACEMENT CHARACTER in `text`
    (UTF-8 3 bytes); we skip those bytes and emit the object instead. */
    let text_len = p.text.len();
    let mut cursor: usize = 0;
    let mut obj_idx: usize = 0;
    for run in &p.spans {
        let (rs, re) = (run.start as usize, run.end as usize);
        if rs > cursor {
            emit_text_segment(
                p,
                media,
                &mut obj_idx,
                cursor,
                rs,
                &SpanStyle::default(),
                out,
            );
        }
        if re > rs {
            let mut style = media.doc.run_look(p.style_id.as_deref(), &run.style);
            if style.resolve_color(media.doc.theme.as_deref()).is_none() {
                let ink = media.ink_on(style.fill());
                if ink.is_some() {
                    style.to_mut().color = ink;
                }
            }
            emit_text_segment(p, media, &mut obj_idx, rs, re, &style, out);
        }
        cursor = re;
    }
    if cursor < text_len {
        emit_text_segment(
            p,
            media,
            &mut obj_idx,
            cursor,
            text_len,
            &SpanStyle::default(),
            out,
        );
    }
    /* `OpenLists` closes an item: a deeper list goes inside it. */
    if !element.is_empty() {
        out.push_str("</");
        out.push_str(element);
        out.push('>');
    }
}

/// Emit `p.text[lo..hi]` styled by `style`, interleaving any inline
/// objects anchored within that range. Each object's anchor is a
/// 3-byte U+FFFC; we split the text emit around it.
fn emit_text_segment(
    p: &Paragraph,
    media: &Media<'_>,
    obj_idx: &mut usize,
    lo: usize,
    hi: usize,
    style: &SpanStyle,
    out: &mut String,
) {
    let mut start = lo;
    while *obj_idx < p.inline_objects.len() {
        let obj = &p.inline_objects[*obj_idx];
        let at = obj.at as usize;
        if at < start {
            *obj_idx += 1;
            continue;
        }
        if at >= hi {
            break;
        }
        if at > start {
            emit_styled_run(&p.text[start..at], style, out);
        }
        emit_inline_object(obj, media, out);
        start = at.saturating_add(3).min(hi);
        *obj_idx += 1;
    }
    if start < hi {
        emit_styled_run(&p.text[start..hi], style, out);
    }
}

/* --------------------------------------------------------------------- */
/* Styled run                                                            */
/* --------------------------------------------------------------------- */

fn emit_styled_run(text: &str, style: &SpanStyle, out: &mut String) {
    if text.is_empty() {
        return;
    }
    let css = build_inline_style(style);
    let open_span = !css.is_empty();
    if open_span {
        out.push_str("<span style=\"");
        out.push_str(&css);
        out.push_str("\">");
    }
    /* Emit decoration tags innermost so the visual nesting (b > i > u > s)
    matches the typical browser collapse. */
    let mut closers: Vec<&str> = Vec::new();
    if style.bold == Some(true) {
        out.push_str("<b>");
        closers.push("</b>");
    }
    if style.italic == Some(true) {
        out.push_str("<i>");
        closers.push("</i>");
    }
    if style.underline.is_some_and(UnderlineStyle::is_visible) {
        out.push_str("<u>");
        closers.push("</u>");
    }
    if style.strike == Some(true) {
        out.push_str("<s>");
        closers.push("</s>");
    }
    escape_text_into(text, out);
    for tag in closers.into_iter().rev() {
        out.push_str(tag);
    }
    if open_span {
        out.push_str("</span>");
    }
}

fn build_inline_style(s: &SpanStyle) -> String {
    let mut css = String::new();
    if let Some(c) = s.color {
        css.push_str(&format!("color:{};", color_to_hex(c)));
    }
    if let Some(c) = s.shading() {
        css.push_str(&format!("background-color:{};", color_to_hex(c)));
    }
    if let Some(fam) = &s.font_family {
        match fam {
            /* Seed faces have known, CSS-safe names — emit bare (matches the
            prior output + the round-trip expectation). */
            FontFamily::Amiri | FontFamily::LiberationSans | FontFamily::NotoNaskhArabic => {
                css.push_str(&format!("font-family:{};", family_css_name(fam)));
            }
            /* Issue #23 — a Custom face's display is an arbitrary author string;
            quote + escape it like the raw branch so spaces/specials can't break
            out of the `style="..."` attribute. */
            FontFamily::Custom { .. } => {
                css.push_str("font-family:\"");
                escape_attr_into(family_css_name(fam), &mut css);
                css.push_str("\";");
            }
        }
    } else if let Some(name) = s.raw_font_family.as_deref() {
        /* Raw font name: a `<w:rFonts w:ascii>` value the engine could not
        resolve to a loaded face. Quote so spaces/specials are safe. */
        css.push_str("font-family:\"");
        escape_attr_into(name, &mut css);
        css.push_str("\";");
    }
    /* Issue #781 - the model's size is in points; `px` would be read as
    3/4 of it by every browser and by the editor's own `.html` open. */
    if let Some(pt) = s.font_size {
        css.push_str(&format!("font-size:{pt}pt;"));
    }
    css
}

fn family_css_name(f: &FontFamily) -> &str {
    f.display_name()
}

fn color_to_hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/* --------------------------------------------------------------------- */
/* Inline objects                                                        */
/* --------------------------------------------------------------------- */

fn emit_inline_object(obj: &InlineObject, media: &Media<'_>, out: &mut String) {
    match &obj.kind {
        /* Issue #856 — a drawing is no picture with bytes; the texts in its
        shapes are what a page of text can show of it. */
        InlineKind::Image { .. } if obj.stories().next().is_some() => {
            for story in obj.stories() {
                out.push_str(
                    "<aside style=\"display:inline-block;vertical-align:top;border:1px solid #000;padding:4px\">",
                );
                emit_blocks(&story.body, media, out);
                out.push_str("</aside>");
            }
        }
        /* Issue #188 — the blob lives under the part-resolved media key;
        `rel_id` is only part-local. */
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            media_key,
            framing,
        } => {
            /* Issue #191 — a cropped / turned picture exports as an `<img>`
            of the whole picture inside the frame that clips and turns it. */
            let framed = engine::FramedImg::new(framing, *width_emu, *height_emu);
            if let Some(f) = &framed {
                out.push_str(&f.open);
            }
            emit_image(
                media_key.as_deref().unwrap_or(rel_id),
                *width_emu,
                *height_emu,
                framed.as_ref(),
                media,
                out,
            );
            if let Some(f) = &framed {
                out.push_str(f.close);
            }
        }
        InlineKind::FootnoteRef { id, .. } | InlineKind::EndnoteRef { id, .. } => {
            /* Issue #80 — the displayed number is derived in document
            order (or the caller's painted override, issue #226); a
            dangling reference (no marker) falls back to the id. Issue
            #226 — the mark links to its trailing region
            (`emit_trailing_notes`) as an `<a role="doc-noteref">`,
            mirroring the #203 a11y mirror's reference-mark structure. */
            let anchor = engine::NoteAnchor {
                kind: if matches!(obj.kind, InlineKind::FootnoteRef { .. }) {
                    engine::NoteKind::Footnote
                } else {
                    engine::NoteKind::Endnote
                },
                id: *id,
            };
            let marker = media
                .markers
                .get(&anchor)
                .cloned()
                .unwrap_or_else(|| id.to_string());
            out.push_str("<sup><a role=\"doc-noteref\" href=\"#");
            escape_attr_into(&note_dom_id(anchor), out);
            out.push_str("\">");
            escape_text_into(&marker, out);
            out.push_str("</a></sup>");
        }
        InlineKind::NoteSelfRef { .. } => {}
        /* Issue #226 — a text box exports as an `<aside>` at its anchor
        paragraph, recursing through the same block walk as the body:
        earlier this joined only bare paragraph text, silently dropping a
        box's own formatting, images and nested boxes. */
        InlineKind::TextBox {
            width_emu, story, ..
        } => {
            let w_px = emu_to_css_px(*width_emu);
            out.push_str(&format!(
                "<aside style=\"display:inline-block;vertical-align:top;border:1px solid #000;padding:4px;width:{w_px}px\">"
            ));
            emit_blocks(&story.body, media, out);
            out.push_str("</aside>");
        }
        /* Issue #357 — a symbol exports as its Unicode equivalent. */
        InlineKind::Symbol { font, char } => {
            escape_text_into(
                &engine::run_content::symbol_char(font, char).to_string(),
                out,
            );
        }
        /* Issue #357 — a positional tab exports as a tab character. */
        InlineKind::PositionalTab { .. } => out.push('\t'),
        InlineKind::Math { formula } => engine::html_math::formula_html(formula, None, out),
        /* Issue #860 — the pages' watermark has no place in a flow of
        text; a horizontal line is an `<hr>`. */
        InlineKind::HorizontalLine(l) => out.push_str(&l.to_html()),
        InlineKind::Watermark(_) => {}
    }
}

/// One `<img>`: the frame's size, or — `framed`, issue #191 — the whole
/// picture's, placed by the frame's own style.
fn emit_image(
    rel_id: &str,
    width_emu: i64,
    height_emu: i64,
    framed: Option<&engine::FramedImg>,
    media: &Media<'_>,
    out: &mut String,
) {
    let (w_px, h_px) = match framed {
        Some(f) => (f.width_px, f.height_px),
        None => (emu_to_css_px(width_emu), emu_to_css_px(height_emu)),
    };
    out.push_str("<img alt=\"\"");
    if let Some(f) = framed {
        out.push_str(" style=\"");
        escape_attr_into(&f.style, out);
        out.push('"');
    }
    if w_px > 0 {
        out.push_str(&format!(" width=\"{w_px}\""));
    }
    if h_px > 0 {
        out.push_str(&format!(" height=\"{h_px}\""));
    }
    out.push_str(" src=\"");
    match media.blobs.get(rel_id) {
        Some(blob) if !blob.data.is_empty() => {
            out.push_str("data:");
            escape_attr_into(&blob.content_type, out);
            out.push_str(";base64,");
            base64_encode_into(&blob.data, out);
        }
        _ => {
            /* No blob — emit a placeholder rel ref so the export is not
            silently lossy; a downstream pipeline can swap in real bytes. */
            out.push_str("cid:");
            escape_attr_into(rel_id, out);
        }
    }
    out.push_str("\"/>");
}

fn emu_to_css_px(emu: i64) -> i64 {
    /* 1 EMU = 1/9525 CSS px at 96 DPI; round to nearest. */
    if emu <= 0 {
        return 0;
    }
    (emu + 4762) / 9525
}

/* --------------------------------------------------------------------- */
/* Tables                                                                */
/* --------------------------------------------------------------------- */

fn emit_table(t: &Table, media: &Media<'_>, out: &mut String) {
    out.push_str("<table");
    // Issue #176 — `<w:tblPr><w:bidiVisual/>` (ECMA-376 §17.4.1) is purely
    // visual: the browser needs `dir="rtl"` to mirror columns the same way
    // Word does. Recursing through `emit_blocks` for cell contents means a
    // nested table (its own `Block::Table`) picks up its own `bidi_visual`
    // independently here — no separate nested-table handling needed.
    if t.props.is_bidi_visual(media.table_styles) {
        out.push_str(" dir=\"rtl\"");
    }
    out.push_str(" style=\"border-collapse:collapse;\">");
    /* Issue #716 — the rows every cell spans, through the ONE reading of
    a vertical merge ([`engine::Table::row_spans`], by grid column): `0`
    for a cell a merge above covers (HTML writes none there). */
    let spans = t.row_spans();
    for (row, row_spans) in t.rows.iter().zip(&spans) {
        out.push_str("<tr>");
        for (cell, &rowspan) in row.cells.iter().zip(row_spans) {
            if rowspan == 0 {
                continue;
            }
            emit_table_cell(cell, media, rowspan, out);
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
}

fn emit_table_cell(cell: &engine::TableCell, media: &Media<'_>, rowspan: u32, out: &mut String) {
    out.push_str("<td");
    let colspan = u32::from(cell.props.grid_span.max(1));
    if colspan > 1 {
        out.push_str(&format!(" colspan=\"{colspan}\""));
    }
    if rowspan > 1 {
        out.push_str(&format!(" rowspan=\"{rowspan}\""));
    }
    let fill = cell.props.shading.filter(|&[_, _, _, alpha]| alpha != 0);
    let mut style = cell_inline_style(&cell.props);
    if let Some(ink) = media.ink_on(fill) {
        style.push_str(&format!("color:{};", color_to_hex(ink)));
    }
    if !style.is_empty() {
        out.push_str(" style=\"");
        out.push_str(&style);
        out.push('"');
    }
    out.push('>');
    let around = media.ground.replace(fill.or(media.ground.get()));
    emit_blocks(&cell.blocks, media, out);
    media.ground.set(around);
    out.push_str("</td>");
}

fn cell_inline_style(props: &CellProperties) -> String {
    let mut css = String::new();
    if let Some(shade) = props.shading {
        css.push_str(&format!("background-color:{};", color_to_hex(shade)));
    }
    if let Some(borders) = &props.borders {
        emit_border_edges(borders, &mut css);
    }
    css
}

fn emit_border_edges(b: &CellBorders, css: &mut String) {
    for (edge, name) in [
        (&b.top, "top"),
        (&b.left, "left"),
        (&b.bottom, "bottom"),
        (&b.right, "right"),
    ] {
        if let Some(stroke) = edge {
            let style_token = border_css_style(&stroke.style);
            if style_token == "none" {
                css.push_str(&format!("border-{name}:none;"));
                continue;
            }
            let px = (f32::from(stroke.size_eighth_pt)) / 6.0;
            let color = stroke
                .color
                .map(color_to_hex)
                .unwrap_or_else(|| "#000000".to_string());
            css.push_str(&format!("border-{name}:{px}px {style_token} {color};"));
        }
    }
}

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

/* --------------------------------------------------------------------- */
/* Text/attribute escaping                                               */
/* --------------------------------------------------------------------- */

/* Issue #713 — the engine's escapers are the ONE implementation: the
clipboard HTML and this export escape attribute values alike (`&`, `<`,
`>`, `"`, `'`). */
use engine::html::{escape_attr_into, escape_text_into};

/* --------------------------------------------------------------------- */
/* Base64 — issue #579: the engine's codec is the ONE implementation       */
/* --------------------------------------------------------------------- */

use engine::base64::encode_into as base64_encode_into;

/* --------------------------------------------------------------------- */
/* Small accessor extension on `DocumentTree`                            */
/*                                                                       */
/* The engine model stores top-level blocks in an `im::Vector<Block>`.   */
/* Walking that for read-only emit wants a `&[Block]` slice; the trait   */
/* extension keeps that local to this crate without bloating the engine. */
/* --------------------------------------------------------------------- */

trait DocBlocksSlice {
    fn blocks_slice(&self) -> Vec<Block>;
}

impl DocBlocksSlice for DocumentTree {
    fn blocks_slice(&self) -> Vec<Block> {
        /* `im::Vector` is structurally shared; `iter().cloned()` is the
        documented way to materialise a `Vec`. Blocks themselves are
        cheap to clone — paragraphs hold `Vec<StyleRun>` etc. but the
        export path is one-shot, off the editing critical path. */
        self.blocks.iter().cloned().collect()
    }
}

/* Make `StyleRun` reachable for tests through the public re-export
trail; not used by the emit logic above but pulled in via tests. */
#[allow(dead_code)]
fn _ensure_use_of_style_run(_r: &StyleRun) {}

/* ===================================================================== */
/* Tests                                                                 */
/* ===================================================================== */

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{
        Block, BorderStroke, BorderStyle, CellBorders, CellProperties, DocumentTree, FontFamily,
        InlineKind, InlineObject, ParaProperties, Paragraph, SpanStyle, StyleRun, Table, TableCell,
        TableProperties, TableRow, TextDirection, VMergeRole,
    };

    fn doc_with(blocks: Vec<Block>) -> DocumentTree {
        let mut doc = DocumentTree::default();
        for b in blocks {
            doc.blocks.push_back(b);
        }
        doc
    }

    /* ---- empty document ------------------------------------------------ */

    #[test]
    fn empty_document_emits_envelope_only() {
        let html = to_html(&DocumentTree::default());
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<body dir=\"auto\"></body>"));
        assert!(html.trim_end().ends_with("</html>"));
    }

    #[test]
    fn empty_fragment_is_empty_string() {
        assert_eq!(to_html_fragment(&DocumentTree::default()), "");
    }

    /* ---- lists and headings (issue #977) ------------------------------- */

    fn numbered(lines: &[&str]) -> DocumentTree {
        let at = |i: usize| engine::LogicalPos::new(engine::BlockPath::top(i as u32), 0);
        DocumentTree::from_paragraphs(lines.iter().map(|l| l.to_string())).toggle_list_on_range(
            at(0),
            at(lines.len() - 1),
            engine::numbering::ListSynthesisKind::Number,
        )
    }

    #[test]
    fn a_nested_list_is_a_list_with_the_numbers_of_the_page() {
        let at = |i: u32| engine::LogicalPos::new(engine::BlockPath::top(i), 0);
        let d = numbered(&["one", "two", "three"]).change_list_level_on_range(at(1), at(1), 1);
        let li = |marker: &str, text: &str| {
            format!("<li style=\"list-style-type:&#39;{marker} &#39;\">{text}")
        };
        let html = to_html_fragment(&d);
        assert_eq!(
            html,
            format!(
                "<ol>{}<ol type=\"a\">{}</li></ol></li>{}</li></ol>",
                li("1.", "one"),
                li("a.", "two"),
                li("2.", "three")
            )
        );
        /* And it is a list again where the file is opened. */
        let target = DocumentTree::default();
        let mut adopt = engine::html::HtmlTarget::new(&target);
        let back = engine::html::from_html_blocks_into(&to_html(&d), &mut adopt);
        let levels: Vec<_> = back
            .iter()
            .filter_map(|b| b.as_paragraph()?.list_item.map(|li| li.ilvl))
            .collect();
        assert_eq!(levels, [0, 1, 0]);
    }

    #[test]
    fn a_right_to_left_list_has_its_markers_on_the_right() {
        let mut d = numbered(&["بند"]);
        if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
            p.props.direction = Some(TextDirection::Rtl);
        }
        let html = to_html_fragment(&d);
        assert!(
            html.starts_with("<ol dir=\"rtl\"><li dir=\"rtl\" style="),
            "{html}"
        );
    }

    #[test]
    fn a_heading_is_a_heading_with_its_number() {
        let mut d = numbered(&["Aim", "text"]);
        let at = |i: u32| engine::LogicalPos::new(engine::BlockPath::top(i), 0);
        d = d.clear_list_item_on_range(at(1), at(1));
        if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
            p.style_id = Some("Heading2".into());
        }
        let html = to_html_fragment(&d);
        assert!(html.starts_with("<h2>1. Aim</h2><p"), "{html}");
    }

    /* ---- mixed-style paragraph ----------------------------------------- */

    #[test]
    fn mixed_style_paragraph_emits_decorations_and_inline_style() {
        let p = Paragraph {
            text: "Hello bold!".into(),
            spans: vec![StyleRun {
                start: 6,
                end: 10,
                style: SpanStyle {
                    bold: Some(true),
                    color: Some([0xff, 0x00, 0x00, 0xff]),
                    font_size: Some(14.0),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        /* Default-styled prefix "Hello ", then styled "bold", then "!". */
        assert!(html.starts_with("<p>Hello "), "got: {html}");
        assert!(
            html.contains("<span style=\"color:#ff0000;font-size:14pt;\"><b>bold</b></span>"),
            "got: {html}"
        );
        assert!(html.ends_with("!</p>"));
    }

    #[test]
    fn paragraph_escapes_html_specials() {
        let p = Paragraph {
            text: "a < b & c > d".into(),
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert_eq!(html, "<p>a &lt; b &amp; c &gt; d</p>");
    }

    /* ---- 2 x 2 table --------------------------------------------------- */

    fn cell_with_text(s: &str) -> TableCell {
        TableCell {
            props: CellProperties::default(),
            blocks: vec![Block::Paragraph(Paragraph {
                text: s.into(),
                ..Default::default()
            })],
            source_markup: None,
        }
    }

    #[test]
    fn two_by_two_table_with_shaded_cell_and_top_border() {
        let mut top_left = cell_with_text("TL");
        top_left.props.shading = Some([0xff, 0xff, 0x99, 0xff]);
        top_left.props.borders = Some(CellBorders {
            top: Some(BorderStroke {
                style: BorderStyle::Single,
                size_eighth_pt: 8, // 1 pt
                color: Some([0, 0, 0, 0xff]),
                ..Default::default()
            }),
            ..Default::default()
        });
        let table = Table {
            grid: vec![6765, 6765],
            props: TableProperties::default(),
            rows: vec![
                TableRow {
                    props: Default::default(),
                    cells: vec![top_left, cell_with_text("TR")],
                    source_markup: None,
                },
                TableRow {
                    props: Default::default(),
                    cells: vec![cell_with_text("BL"), cell_with_text("BR")],
                    source_markup: None,
                },
            ],
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        };
        let html = to_html_fragment(&doc_with(vec![Block::Table(table)]));
        assert!(html.starts_with("<table style=\"border-collapse:collapse;\">"));
        assert_eq!(html.matches("<tr>").count(), 2);
        assert_eq!(html.matches("<td").count(), 4);
        assert!(
            html.contains("background-color:#ffff99;"),
            "shading css missing in: {html}"
        );
        assert!(
            html.contains("border-top:") && html.contains("solid #000000"),
            "border css missing in: {html}"
        );
        assert!(html.contains("<p>TL</p>"));
        assert!(html.contains("<p>BR</p>"));
    }

    /* ---- issue #176: bidiVisual table emits dir="rtl" ------------------ */

    fn table_with(props: TableProperties, rows: Vec<TableRow>) -> Table {
        Table {
            grid: vec![6765, 6765],
            props,
            rows,
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        }
    }

    #[test]
    fn bidi_visual_table_emits_dir_rtl() {
        let table = table_with(
            TableProperties {
                bidi_visual: true,
                ..Default::default()
            },
            vec![TableRow {
                props: Default::default(),
                cells: vec![cell_with_text("يمين"), cell_with_text("left")],
                source_markup: None,
            }],
        );
        let html = to_html_fragment(&doc_with(vec![Block::Table(table)]));
        assert!(
            html.starts_with("<table dir=\"rtl\" style=\"border-collapse:collapse;\">"),
            "bidiVisual table missing dir=\"rtl\": {html}"
        );
    }

    #[test]
    fn non_bidi_visual_table_omits_dir_attr() {
        let table = table_with(
            TableProperties::default(),
            vec![TableRow {
                props: Default::default(),
                cells: vec![cell_with_text("a"), cell_with_text("b")],
                source_markup: None,
            }],
        );
        let html = to_html_fragment(&doc_with(vec![Block::Table(table)]));
        assert!(html.starts_with("<table style=\"border-collapse:collapse;\">"));
        assert!(!html.contains("dir=\"rtl\""));
    }

    #[test]
    fn nested_bidi_visual_table_gets_its_own_dir_attr_independent_of_parent() {
        /* An LTR outer table holding an RTL (bidiVisual) inner table in one
        cell: each `<table>` resolves its own `bidi_visual` — the nested
        table's `dir="rtl"` must not leak onto (or depend on) the parent's,
        since `emit_table` recurses through `emit_blocks` per cell. */
        let inner = table_with(
            TableProperties {
                bidi_visual: true,
                ..Default::default()
            },
            vec![TableRow {
                props: Default::default(),
                cells: vec![cell_with_text("inner")],
                source_markup: None,
            }],
        );
        let outer_cell = TableCell {
            props: CellProperties::default(),
            blocks: vec![Block::Table(inner)],
            source_markup: None,
        };
        let outer = table_with(
            TableProperties::default(),
            vec![TableRow {
                props: Default::default(),
                cells: vec![outer_cell],
                source_markup: None,
            }],
        );
        let html = to_html_fragment(&doc_with(vec![Block::Table(outer)]));
        assert!(
            html.starts_with("<table style=\"border-collapse:collapse;\">"),
            "outer table wrongly picked up dir=\"rtl\": {html}"
        );
        assert!(
            html.contains("<table dir=\"rtl\" style=\"border-collapse:collapse;\"><tr><td><p>inner</p></td></tr></table>"),
            "nested bidiVisual table missing its own dir=\"rtl\": {html}"
        );
    }

    /* ---- BiDi: Arabic + English paragraph emits dir="rtl" ------------- */

    #[test]
    fn rtl_paragraph_emits_dir_rtl() {
        let p = Paragraph {
            text: "مرحبا hello".into(),
            props: ParaProperties {
                direction: Some(TextDirection::Rtl),
                ..Default::default()
            },
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(
            html.starts_with("<p dir=\"rtl\">"),
            "RTL paragraph missing dir attr: {html}"
        );
        assert!(html.contains("مرحبا hello"));
    }

    #[test]
    fn ltr_paragraph_emits_dir_ltr_when_set_explicitly() {
        let p = Paragraph {
            text: "abc".into(),
            props: ParaProperties {
                direction: Some(TextDirection::Ltr),
                ..Default::default()
            },
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(html.starts_with("<p dir=\"ltr\">"));
    }

    /* ---- inline image: data: URI from media table ---------------------- */

    #[test]
    fn paragraph_with_inline_image_emits_data_uri() {
        let mut media: std::collections::HashMap<String, engine::ImageBlob> = Default::default();
        /* 4 raw bytes — base64 = "AAECAw==". */
        media.insert(
            "rId7".into(),
            engine::ImageBlob {
                content_type: "image/png".into(),
                data: vec![0, 1, 2, 3],
            },
        );
        let p = Paragraph {
            text: "x\u{FFFC}y".into(),
            inline_objects: vec![InlineObject {
                at: 1, /* byte offset of U+FFFC inside "x\u{FFFC}y" */
                kind: InlineKind::Image {
                    rel_id: "rId7".into(),
                    width_emu: 1_905_000,
                    height_emu: 1_524_000,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.media = media;
        let html = to_html_fragment(&doc);
        assert!(
            html.contains("src=\"data:image/png;base64,AAECAw==\""),
            "expected data URI in: {html}"
        );
        assert!(html.contains("<p>x"), "expected text before image: {html}");
        assert!(html.contains("y</p>"), "expected text after image: {html}");
        assert!(html.contains("width=\"200\""));
        assert!(html.contains("height=\"160\""));
    }

    /// Issue #191 — a cropped, turned picture exports inside a frame that
    /// clips and turns it; the `<img>` keeps the whole picture's
    /// proportions, so nothing that ignores the frame distorts it.
    #[test]
    fn a_cropped_turned_image_exports_inside_its_frame() {
        let p = Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId7".into(),
                    width_emu: 200 * 9_525,
                    height_emu: 100 * 9_525,
                    media_key: None,
                    framing: engine::ImageFraming {
                        crop: engine::ImageCrop {
                            left: 25_000,
                            right: 25_000,
                            ..Default::default()
                        },
                        rotation: 5_400_000,
                        ..Default::default()
                    },
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(
            html.contains(
                "<p><span style=\"display:inline-block;position:relative;width:100px;height:200px\">\
                 <span style=\"position:absolute;left:-50px;top:50px;width:200px;height:100px;\
                 overflow:hidden;transform:rotate(90deg)\">\
                 <img alt=\"\" style=\"position:absolute;left:-100px;top:0px;width:400px;\
                 height:100px;max-width:none\" width=\"400\" height=\"100\" src=\"cid:rId7\"/>\
                 </span></span></p>"
            ),
            "{html}"
        );
    }

    #[test]
    fn image_without_media_blob_falls_back_to_cid_pointer() {
        let p = Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rIdMissing".into(),
                    width_emu: 0,
                    height_emu: 0,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        /* No blob -> the placeholder src ensures we never silently drop
        the image; downstream pipelines can rewrite the cid: pointer. */
        assert!(
            html.contains("src=\"cid:rIdMissing\""),
            "expected cid fallback: {html}"
        );
    }

    /* ---- vMerge -> rowspan; grid_span -> colspan ---------------------- */

    #[test]
    fn vmerge_restart_collects_rowspan_skips_continue() {
        let mut tl = cell_with_text("Owner");
        tl.props.v_merge = VMergeRole::Restart;
        let mut cont = cell_with_text(""); /* ignored at render */
        cont.props.v_merge = VMergeRole::Continue;
        let mut wide = cell_with_text("wide");
        wide.props.grid_span = 2;
        let table = Table {
            grid: vec![3000, 3000],
            props: TableProperties::default(),
            rows: vec![
                TableRow {
                    props: Default::default(),
                    cells: vec![tl, cell_with_text("R0C1")],
                    source_markup: None,
                },
                TableRow {
                    props: Default::default(),
                    cells: vec![cont, cell_with_text("R1C1")],
                    source_markup: None,
                },
                TableRow {
                    props: Default::default(),
                    cells: vec![wide],
                    source_markup: None,
                },
            ],
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        };
        let html = to_html_fragment(&doc_with(vec![Block::Table(table)]));
        assert!(
            html.contains("rowspan=\"2\""),
            "owner rowspan missing: {html}"
        );
        assert!(
            html.contains("colspan=\"2\""),
            "wide cell colspan missing: {html}"
        );
        /* The Continue cell renders nothing of its own — only the owner
        cell's contents appear. Crude check: "Owner" appears exactly once. */
        assert_eq!(html.matches("Owner").count(), 1);
        assert!(html.contains("R0C1"));
        assert!(html.contains("R1C1"));
        assert!(html.contains("wide"));
    }

    /* ---- font family + raw_font_family ---- */

    #[test]
    fn font_family_emits_resolved_or_raw_name() {
        let resolved = Paragraph {
            text: "a".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 1,
                style: SpanStyle {
                    font_family: Some(FontFamily::Amiri),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let raw = Paragraph {
            text: "b".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 1,
                style: SpanStyle {
                    raw_font_family: Some("Cambria".into()),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![
            Block::Paragraph(resolved),
            Block::Paragraph(raw),
        ]));
        assert!(html.contains("font-family:Amiri;"));
        assert!(html.contains("font-family:\"Cambria\";"));
    }

    /* Issue #23 — a Custom (string-backed) face emits its display name QUOTED +
    escaped, so a multi-word name is valid CSS and an attribute-significant char
    can't break out of `style="..."`. Seed faces stay bare (asserted above). */
    #[test]
    fn custom_font_family_emits_quoted_and_escaped() {
        let multiword = Paragraph {
            text: "a".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 1,
                style: SpanStyle {
                    font_family: Some(FontFamily::Custom {
                        id: "times-new-roman".into(),
                        display: "Times New Roman".into(),
                    }),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let nasty = Paragraph {
            text: "b".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 1,
                style: SpanStyle {
                    font_family: Some(FontFamily::Custom {
                        id: "weird".into(),
                        display: "Ev\"il".into(),
                    }),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![
            Block::Paragraph(multiword),
            Block::Paragraph(nasty),
        ]));
        assert!(html.contains("font-family:\"Times New Roman\";"));
        // The double-quote in the display is escaped, not left to close the attr.
        assert!(html.contains("font-family:\"Ev&quot;il\";"));
    }

    /* ===================================================================
    Issue #226 — headers / footers / footnotes / endnotes / text boxes.
    =================================================================== */

    fn para(text: &str) -> Paragraph {
        Paragraph {
            text: text.into(),
            ..Default::default()
        }
    }

    /* ---- header / footer bands ------------------------------------- */

    #[test]
    fn header_and_footer_bands_emit_once_from_first_sections_default() {
        let mut doc = doc_with(vec![Block::Paragraph(para("Body"))]);
        doc.body_section.header_refs.default = Some("rId1".into());
        doc.body_section.header_refs.first = Some("rId2".into());
        doc.body_section.footer_refs.default = Some("rId3".into());
        doc.body_section.footer_refs.even = Some("rId4".into());
        doc.headers.insert(
            "rId1".into(),
            vec![Block::Paragraph(para("Default header"))],
        );
        doc.headers
            .insert("rId2".into(), vec![Block::Paragraph(para("First header"))]);
        doc.footers.insert(
            "rId3".into(),
            vec![Block::Paragraph(para("Default footer"))],
        );
        doc.footers
            .insert("rId4".into(), vec![Block::Paragraph(para("Even footer"))]);

        let html = to_html_fragment(&doc);
        assert_eq!(html.matches("<header").count(), 1, "header emitted once");
        assert_eq!(html.matches("<footer").count(), 1, "footer emitted once");
        assert!(
            html.contains("<header data-header-first-rid=\"rId2\"><p>Default header</p></header>"),
            "got: {html}"
        );
        assert!(
            html.contains("<footer data-footer-even-rid=\"rId4\"><p>Default footer</p></footer>"),
            "got: {html}"
        );
        /* Header precedes the body; footer trails it. */
        let header_at = html.find("<header").unwrap();
        let body_at = html.find("<p>Body</p>").unwrap();
        let footer_at = html.find("<footer").unwrap();
        assert!(header_at < body_at && body_at < footer_at, "got: {html}");
    }

    #[test]
    fn header_with_no_first_or_even_variant_carries_no_data_attributes() {
        let mut doc = doc_with(vec![Block::Paragraph(para("Body"))]);
        doc.body_section.header_refs.default = Some("rId1".into());
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(para("Header"))]);
        let html = to_html_fragment(&doc);
        assert!(
            html.contains("<header><p>Header</p></header>"),
            "got: {html}"
        );
        assert!(!html.contains("data-header-first-rid"));
        assert!(!html.contains("data-header-even-rid"));
    }

    #[test]
    fn no_section_refs_emits_no_header_or_footer() {
        let doc = doc_with(vec![Block::Paragraph(para("Body"))]);
        let html = to_html_fragment(&doc);
        assert!(!html.contains("<header"));
        assert!(!html.contains("<footer"));
    }

    #[test]
    fn rtl_paragraph_inside_header_gets_dir_rtl_like_the_body() {
        let mut doc = doc_with(vec![Block::Paragraph(para("Body"))]);
        doc.body_section.header_refs.default = Some("rId1".into());
        doc.headers.insert(
            "rId1".into(),
            vec![Block::Paragraph(Paragraph {
                text: "مرحبا".into(),
                props: ParaProperties {
                    direction: Some(TextDirection::Rtl),
                    ..Default::default()
                },
                ..Default::default()
            })],
        );
        let html = to_html_fragment(&doc);
        assert!(
            html.contains("<header><p dir=\"rtl\">مرحبا</p></header>"),
            "got: {html}"
        );
    }

    /* ---- footnotes / endnotes ---------------------------------------- */

    fn footnote_ref(id: u32, at: u32) -> InlineObject {
        InlineObject {
            at,
            kind: InlineKind::FootnoteRef {
                id,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        }
    }

    fn endnote_ref(id: u32, at: u32) -> InlineObject {
        InlineObject {
            at,
            kind: InlineKind::EndnoteRef {
                id,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
        }
    }

    fn note_story(id: i32, kind: engine::NoteKind, text: &str) -> engine::NoteStory {
        engine::NoteStory {
            id,
            kind,
            note_type: engine::NoteType::Normal,
            body: vec![Block::Paragraph(para(text))],
            source_xml: None,
            dirty: false,
        }
    }

    #[test]
    fn footnote_reference_links_to_a_trailing_aside_with_its_marker() {
        let p = Paragraph {
            text: "See\u{FFFC} note".into(),
            inline_objects: vec![footnote_ref(1, 3)],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.footnote_stories.insert(
            1,
            note_story(1, engine::NoteKind::Footnote, "Footnote text"),
        );

        let html = to_html_fragment(&doc);
        assert!(
            html.contains("<sup><a role=\"doc-noteref\" href=\"#footnote-1\">1</a></sup>"),
            "reference mark missing: {html}"
        );
        assert!(
            html.contains("<aside role=\"doc-footnote\" id=\"footnote-1\"><sup>1</sup> <p>Footnote text</p></aside>"),
            "trailing region missing: {html}"
        );
        /* No endnotes exist — no empty `doc-endnotes` section is emitted. */
        assert!(!html.contains("doc-endnotes"));
    }

    #[test]
    fn endnote_is_filed_into_one_trailing_doc_endnotes_section() {
        let p = Paragraph {
            text: "See\u{FFFC} note".into(),
            inline_objects: vec![endnote_ref(7, 3)],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.endnote_stories
            .insert(7, note_story(7, engine::NoteKind::Endnote, "Endnote text"));

        let html = to_html_fragment(&doc);
        assert!(
            html.contains("<sup><a role=\"doc-noteref\" href=\"#endnote-7\">1</a></sup>"),
            "endnotes number from 1 in document order, not the OOXML id: {html}"
        );
        assert!(
            html.contains(
                "<section role=\"doc-endnotes\" aria-label=\"Endnotes\"><ol><li id=\"endnote-7\"><sup>1</sup> <p>Endnote text</p></li></ol></section>"
            ),
            "got: {html}"
        );
        assert!(
            html.trim_end().ends_with("</section>"),
            "endnotes trail everything: {html}"
        );
    }

    #[test]
    fn a_note_referenced_twice_is_written_once() {
        let p = Paragraph {
            text: "a\u{FFFC}b\u{FFFC}c".into(),
            inline_objects: vec![footnote_ref(1, 1), footnote_ref(1, 5)],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.footnote_stories
            .insert(1, note_story(1, engine::NoteKind::Footnote, "Once"));
        let html = to_html_fragment(&doc);
        assert_eq!(
            html.matches("role=\"doc-footnote\"").count(),
            1,
            "got: {html}"
        );
        assert_eq!(html.matches("<a role=\"doc-noteref\"").count(), 2);
    }

    #[test]
    fn painted_note_markers_override_the_document_order_label() {
        let p = Paragraph {
            text: "x\u{FFFC}y".into(),
            inline_objects: vec![footnote_ref(1, 1)],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.footnote_stories
            .insert(1, note_story(1, engine::NoteKind::Footnote, "Body"));

        /* Document order labels this "1"; a caller with a live layout
        that restarts numbering each page can paint a different label
        for the same OOXML id. */
        let mut painted = std::collections::HashMap::new();
        painted.insert(
            engine::NoteAnchor {
                kind: engine::NoteKind::Footnote,
                id: 1,
            },
            "i".to_string(),
        );
        let html = to_html_fragment_with_note_markers(&doc, &painted);
        assert!(html.contains("href=\"#footnote-1\">i</a>"), "got: {html}");
        assert!(html.contains("<sup>i</sup> <p>Body</p>"), "got: {html}");

        /* The plain entry point stays document order. */
        let default_html = to_html_fragment(&doc);
        assert!(default_html.contains("href=\"#footnote-1\">1</a>"));
    }

    #[test]
    fn rtl_paragraph_inside_a_footnote_gets_dir_rtl_like_the_body() {
        let p = Paragraph {
            text: "x\u{FFFC}y".into(),
            inline_objects: vec![footnote_ref(1, 1)],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.footnote_stories.insert(
            1,
            engine::NoteStory {
                id: 1,
                kind: engine::NoteKind::Footnote,
                note_type: engine::NoteType::Normal,
                body: vec![Block::Paragraph(Paragraph {
                    text: "مرحبا".into(),
                    props: ParaProperties {
                        direction: Some(TextDirection::Rtl),
                        ..Default::default()
                    },
                    ..Default::default()
                })],
                source_xml: None,
                dirty: false,
            },
        );
        let html = to_html_fragment(&doc);
        assert!(html.contains("<p dir=\"rtl\">مرحبا</p>"), "got: {html}");
    }

    /* ---- text boxes ---------------------------------------------------- */

    #[test]
    fn text_box_story_exports_as_an_aside_preserving_formatting() {
        let boxed = Paragraph {
            text: "bold".into(),
            spans: vec![StyleRun {
                start: 0,
                end: 4,
                style: SpanStyle {
                    bold: Some(true),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let p = Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::TextBox {
                    width_emu: 914_400,
                    height_emu: 914_400,
                    story: Box::new(engine::TextBoxStory {
                        body: vec![Block::Paragraph(boxed)],
                        ..Default::default()
                    }),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(
            html.contains("<aside style=\"display:inline-block;vertical-align:top;border:1px solid #000;padding:4px;width:96px\">"),
            "got: {html}"
        );
        assert!(
            html.contains("<p><b>bold</b></p>"),
            "the box's own formatting must survive, not just its bare text: {html}"
        );
        assert!(html.contains("</aside>"));
    }

    /// Issue #1019 — text without a colour is white on a dark cell and black
    /// again on a light one inside it, as on the page.
    #[test]
    fn text_without_a_colour_shows_on_a_dark_cell() {
        let text = |style: SpanStyle| {
            Block::Paragraph(Paragraph {
                text: "x".into(),
                spans: vec![StyleRun {
                    start: 0,
                    end: 1,
                    style,
                }],
                ..Default::default()
            })
        };
        let cell = |shading, blocks| TableCell {
            blocks,
            props: CellProperties {
                shading,
                ..Default::default()
            },
            ..Default::default()
        };
        let table = |cells| {
            Block::Table(Table {
                rows: vec![TableRow {
                    cells,
                    ..Default::default()
                }],
                ..Default::default()
            })
        };
        let filled = |bg_color| SpanStyle {
            bg_color,
            ..Default::default()
        };
        let (dark, light) = (Some([0, 0, 0, 255]), Some([255, 255, 255, 255]));
        let inner = table(vec![cell(light, vec![text(SpanStyle::default())])]);
        let html = to_html_fragment(&doc_with(vec![table(vec![
            cell(dark, vec![text(filled(light)), inner]),
            cell(None, vec![text(filled(dark))]),
        ])]));
        for part in [
            "background-color:#000000;color:#ffffff;",
            "background-color:#ffffff;color:#000000;",
            "color:#000000;background-color:#ffffff;",
            "color:#ffffff;background-color:#000000;",
        ] {
            assert_eq!(html.matches(part).count(), 1, "{part} in {html}");
        }
    }

    #[test]
    fn rtl_paragraph_inside_a_text_box_gets_dir_rtl_like_the_body() {
        let boxed = Paragraph {
            text: "مرحبا".into(),
            props: ParaProperties {
                direction: Some(TextDirection::Rtl),
                ..Default::default()
            },
            ..Default::default()
        };
        let p = Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind: InlineKind::TextBox {
                    width_emu: 914_400,
                    height_emu: 914_400,
                    story: Box::new(engine::TextBoxStory {
                        body: vec![Block::Paragraph(boxed)],
                        ..Default::default()
                    }),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(html.contains("<p dir=\"rtl\">مرحبا</p>"), "got: {html}");
    }
}
