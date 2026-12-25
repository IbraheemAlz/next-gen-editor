//! `format-html` — strict `DocumentTree` -> standalone HTML serializer.
//!
//! Sprint 9 deliverable. The rich-clipboard HTML in `engine::html` is the
//! clipboard payload (issues #579 / #714 / #716: picture bytes plus the
//! document-local pointers, `dir` / alignment / style / lists / links,
//! `colspan` / `rowspan`). This crate is the **file-export** path: a
//! free-standing HTML5 document that looks like the pages (issue #1173,
//! [`engine::html::PageLook`]), with `<p dir="ltr|rtl">` per paragraph,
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
//! - the headers and footers of every section where it begins and ends
//!   (issue #279), each a landmark `<header>` / `<footer>`, once for as long
//!   as the sections in a row show the same; one that no page shows rides as
//!   a `data-header-even-rid` (`-first-`, `data-footer-…`) attribute;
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

use engine::html::{
    CellContent, CellText, InlineWriter, OpenLists, PageLook, PagePlace, TableHtml, WrittenText,
    corners_of, escape_attr_into, escape_text_into, list_room, list_tag, number_attributes,
    paragraph_direction, picture_place, push_attr, push_inline, push_table, push_text,
    safe_link_target,
};
use engine::{
    Band, Block, BlockPath, DocumentTree, HeaderFooterRole, InlineKind, InlineObject, Paragraph,
    ParagraphLink, PathStep, Table, TextDirection,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// Top-level entry point — render the whole `DocumentTree` as a
/// standalone HTML5 document. UTF-8 encoded, with a `<meta>` declaring
/// the encoding so a downstream tool that re-opens the file picks the
/// right codec. The body has the document's direction, never `auto`: what
/// says nothing runs from the left in a document, whatever its text is. Note
/// markers are document order — see [`to_html_with_note_markers`] for a
/// caller with a live layout snapshot.
pub fn to_html(doc: &DocumentTree) -> String {
    to_html_with_note_markers(doc, &doc.note_markers(), &[])
}

/// [`to_html`], with a caller-supplied override for the footnote/endnote
/// marker labels (both at the in-text reference mark and on the trailing
/// note region). This crate has no access to a live layout, so it can
/// only ever compute the plain document-order labels
/// (`DocumentTree::note_markers`); a caller that holds a layout snapshot
/// — engine-wasm's `painted_note_markers` — passes the PAINTED per-page
/// label instead (the number a footnote actually carries on the page it
/// lands on, for an each-page-restart numbering scheme). `order`: the notes in
/// the order they count on those pages, empty where it is the document's
/// ([`DocumentTree::notes_in_order`]).
pub fn to_html_with_note_markers(
    doc: &DocumentTree,
    note_markers: &HashMap<engine::NoteAnchor, String>,
    order: &[engine::NoteAnchor],
) -> String {
    let mut out = String::with_capacity(4096);
    let page = PageLook::new(doc);
    let rtl = page.is_rtl();
    let dir = if rtl { " dir=\"rtl\"" } else { " dir=\"ltr\"" };
    out.push_str("<!DOCTYPE html>\n<html");
    if let Some(language) = page.language() {
        push_attr(&mut out, "lang", &language);
    }
    out.push_str(dir);
    out.push_str(
        "><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Document</title><style>\n",
    );
    out.push_str(&page.sheet());
    out.push_str("</style></head><body");
    out.push_str(dir);
    out.push('>');
    emit_document_body(doc, note_markers, order, rtl, &mut out);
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
    emit_document_body(doc, note_markers, &[], false, &mut out);
    out
}

/// Shared body for [`to_html_with_note_markers`] /
/// [`to_html_fragment_with_note_markers`]: the blocks of the body with the
/// headers and footers of their sections around them (issue #279,
/// [`DocumentTree::banded_sections`]), the notes behind the last of them.
/// Issue #857 — the document a reader sees: hidden text never leaves it this
/// way. `rtl`: the markup around it runs from the right.
fn emit_document_body(
    doc: &DocumentTree,
    note_markers: &HashMap<engine::NoteAnchor, String>,
    order: &[engine::NoteAnchor],
    rtl: bool,
    out: &mut String,
) {
    let shown = doc.without_hidden_text();
    let doc = &*shown;
    let media = Media::new(doc, note_markers, rtl);
    let blocks = doc.blocks_slice();
    let sections = doc.banded_sections();
    let mut from = 0;
    /* What no band parts is written at once: a list goes on, boxes touch. */
    let mut up_to = |end: usize, out: &mut String| {
        let end = end.clamp(from, blocks.len());
        emit_blocks(&blocks[from..end], from, &media, out);
        from = end;
    };
    media.with_places(&blocks, || {
        for (i, section) in sections.iter().enumerate() {
            if !section.headers.is_empty() {
                up_to(section.blocks.start, out);
                emit_bands("header", i, &section.headers, &media, out);
            }
            let last = i + 1 == sections.len();
            if last {
                up_to(blocks.len(), out);
                emit_trailing_notes(doc, order, &media, out);
            }
            if !section.footers.is_empty() {
                up_to(section.blocks.end, out);
                emit_bands("footer", i, &section.footers, &media, out);
            }
        }
    });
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
    /// Issue #1173 — how its paragraphs look.
    page: PageLook<'a>,
    /// What stands in front of its list items.
    hidden: engine::HiddenText<'a>,
    headings: engine::toc::HeadingLevels<'a>,
    blobs: &'a HashMap<String, engine::ImageBlob>,
    markers: &'a HashMap<engine::NoteAnchor, String>,
    /// The markup around the blocks being written runs from the right.
    rtl: Cell<bool>,
    /// They stand in a link, and HTML has none in another.
    in_link: Cell<bool>,
    /// Issue #1019 — the colour of the cell they stand in, or of the page.
    ground: Cell<Option<[u8; 4]>>,
    /// What the table around them gives the text (issue #836).
    cell: RefCell<Option<CellText>>,
    /// The places of the story they are in.
    places: RefCell<Places>,
    /// The bookmarks that have their place in the file: a name leads to one.
    named: RefCell<HashSet<String>>,
}

/// Issue #1090 — the bookmarks of a story by the paragraph each starts at:
/// one in front of a table, a row or a cell starts at the first of it.
#[derive(Default)]
struct Places {
    names: HashMap<BlockPath, Vec<(u32, String)>>,
    /// The paragraph being written.
    at: Vec<PathStep>,
}

impl<'a> Media<'a> {
    fn new(
        doc: &'a DocumentTree,
        markers: &'a HashMap<engine::NoteAnchor, String>,
        rtl: bool,
    ) -> Self {
        let page = PageLook::new(doc);
        let ground = Cell::new(page.ground());
        Self {
            doc,
            page,
            hidden: doc.hidden_text(),
            headings: engine::toc::HeadingLevels::of(doc),
            blobs: &doc.media,
            markers,
            rtl: Cell::new(rtl),
            in_link: Cell::new(false),
            ground,
            cell: RefCell::default(),
            places: RefCell::default(),
            named: RefCell::default(),
        }
    }

    /// Write `blocks`, the text of a story or of an object in one.
    fn story(&self, blocks: &[Block], out: &mut String) {
        self.with_places(blocks, || emit_blocks(blocks, 0, self, out));
    }

    /// `write`, which writes the story `blocks`, with its bookmarks at hand.
    fn with_places(&self, blocks: &[Block], write: impl FnOnce()) {
        let mut places = Places::default();
        for b in engine::bookmarks_of(blocks) {
            if self.named.borrow_mut().insert(b.name.clone()) {
                let here = places.names.entry(b.start.path).or_default();
                here.push((b.start.offset, b.name));
            }
        }
        let around = self.places.replace(places);
        write();
        self.places.replace(around);
    }

    /// `write` with `step` further into the story.
    fn within(&self, step: PathStep, write: impl FnOnce()) {
        self.places.borrow_mut().at.push(step);
        write();
        self.places.borrow_mut().at.pop();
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

/// Issues #226 / #279 — the headers or the footers (`tag`) a file has around
/// the section with this `index`, each a landmark `<header>` / `<footer>`
/// (the implicit `banner` / `contentinfo` role). The first section's are the
/// ones of the file; any other, and one for the first or the even pages, has
/// a name that says whose it is. A first or an even one that is declared and
/// that no page shows stays an attribute of the default one: discoverable,
/// never silently dropped.
fn emit_bands(tag: &str, index: usize, bands: &[Band<'_>], media: &Media<'_>, out: &mut String) {
    for band in bands {
        out.push('<');
        out.push_str(tag);
        let pages = match band.role {
            HeaderFooterRole::Default => "",
            HeaderFooterRole::First => "first page ",
            HeaderFooterRole::Even => "even page ",
        };
        if index > 0 {
            let name = format!("Section {}, {pages}{tag}", index + 1);
            push_attr(out, "aria-label", &name);
        } else if let Some(first) = pages.chars().next() {
            let name = format!("{}{}{tag}", first.to_ascii_uppercase(), &pages[1..]);
            push_attr(out, "aria-label", &name);
        } else if let Some(section) = media.doc.effective_sections().first() {
            let refs = match tag {
                "footer" => &section.footer_refs,
                _ => &section.header_refs,
            };
            let first = refs.first.as_ref().filter(|_| !section.title_pg);
            let two_sided = media.doc.settings.even_and_odd_headers;
            let even = refs.even.as_ref().filter(|_| !two_sided);
            for (role, rid) in [("first", first), ("even", even)] {
                if let Some(rid) = rid {
                    push_attr(out, &format!("data-{tag}-{role}-rid"), rid);
                }
            }
        }
        out.push('>');
        media.story(band.blocks, out);
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

/// Issue #226 (mirrors #203's a11y structure) — footnotes/endnotes as a
/// trailing region: each footnote an `<aside role="doc-footnote">`,
/// every endnote an `<li>` filed into one trailing
/// `<section role="doc-endnotes">` (DPUB-ARIA 1.1's replacement for the
/// deprecated `doc-endnote` role) — in the `order` they count, each once.
/// Each region opens with its visible marker (`<sup>…</sup>`,
/// from `media.markers`) since — unlike the visually-hidden a11y mirror —
/// an exported file has no on-canvas number to fall back on.
fn emit_trailing_notes(
    doc: &DocumentTree,
    order: &[engine::NoteAnchor],
    media: &Media<'_>,
    out: &mut String,
) {
    if doc.footnote_stories.is_empty() && doc.endnote_stories.is_empty() {
        return;
    }
    let mut endnotes = String::new();
    for r in doc.notes_in_order(doc.hidden_text(), order) {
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
                media.story(&story.body, out);
                out.push_str("</aside>");
            }
            engine::NoteKind::Endnote => {
                endnotes.push_str("<li id=\"");
                escape_attr_into(&dom_id, &mut endnotes);
                endnotes.push_str("\">");
                push_note_marker(&marker, &mut endnotes);
                media.story(&story.body, &mut endnotes);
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

/// `blocks`, neighbours in a story: its blocks from the one with the index
/// `first`.
fn emit_blocks(blocks: &[Block], first: usize, media: &Media<'_>, out: &mut String) {
    let mut lists = OpenLists::new(media.rtl.get());
    for (i, b) in blocks.iter().enumerate() {
        let around = [
            i.checked_sub(1).and_then(|i| blocks.get(i)),
            blocks.get(i + 1),
        ];
        media.within(PathStep::Block((first + i) as u32), || match b {
            Block::Paragraph(p) => emit_paragraph(p, around, &mut lists, media, out),
            Block::Table(t) => {
                lists.close(out);
                emit_table(t, media, out);
            }
        });
    }
    lists.close(out);
}

/* --------------------------------------------------------------------- */
/* Paragraph                                                             */
/* --------------------------------------------------------------------- */

/// A list item shows the marker the page shows: the `<ol>` says where it
/// starts for a reader that counts by itself, and the item its exact
/// marker (`2.1`, `(أ)`), which no counter style of CSS spells.
fn marker_css(marker: &str) -> String {
    if marker.is_empty() {
        return "list-style-type:none".to_owned();
    }
    let mut css = String::from("list-style-type:'");
    for c in marker.chars().filter(|c| !c.is_control()) {
        if matches!(c, '\'' | '\\') {
            css.push('\\');
        }
        css.push(c);
    }
    css.push_str(" '");
    css
}

/// Whether a browser would end a `<p>` in front of what is written for
/// `object`: it is no part of a line there.
fn is_block(object: &InlineObject) -> bool {
    match &object.kind {
        InlineKind::TextBox { .. } | InlineKind::HorizontalLine(_) => true,
        InlineKind::Image { .. } => object.stories().next().is_some(),
        _ => false,
    }
}

/// Issue #977 — a heading is `<h1>`…`<h6>`, its number (as Word's own HTML
/// has it) the first of its text; a list item is an `<li>` of nested lists.
/// Issue #1173 — its element says how it looks ([`PageLook`]). A paragraph
/// that holds a block is a `<div>`: a `<p>` would end there, and the text
/// behind the block would be in no paragraph.
fn emit_paragraph(
    p: &Paragraph,
    around: [Option<&Block>; 2],
    lists: &mut OpenLists,
    media: &Media<'_>,
    out: &mut String,
) {
    const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
    let heading = media
        .headings
        .level(p)
        .and_then(|l| HEADINGS.get(usize::from(l).checked_sub(1)?).copied());
    let marker = media.hidden.marker(p).unwrap_or_default();
    let item = p.list_item.filter(|_| heading.is_none());
    let mut element = heading.unwrap_or("p");
    let direction = paragraph_direction(p, Some(media.doc));
    let rtl = direction == Some(TextDirection::Rtl);
    if let Some(item) = item {
        let tag = list_tag(Some(media.doc), item.num_id, item.ilvl.min(8));
        let mut attributes = |own: bool, room: i32, out: &mut String| {
            if own && tag == "ol" {
                out.push_str(&number_attributes(media.doc, p, item));
            }
            if room > 0 {
                push_attr(out, "style", &list_room(room));
            }
        };
        let start = p.shown_indent().start_twips;
        lists.next_item(item, tag, rtl, start, &mut attributes, out);
        element = "";
    } else {
        lists.close(out);
        if element == "p" && p.inline_objects.iter().any(is_block) {
            element = "div";
            out.push_str("<div role=\"paragraph\" class=\"p\"");
        } else {
            out.push('<');
            out.push_str(element);
        }
    }
    match direction {
        Some(TextDirection::Rtl) => out.push_str(" dir=\"rtl\""),
        Some(TextDirection::Ltr) => out.push_str(" dir=\"ltr\""),
        None if lists.rtl() => out.push_str(" dir=\"ltr\""),
        None => {}
    }
    let cell = media.cell.borrow().clone();
    let place = PagePlace {
        around,
        cell: cell.as_ref(),
        ground: media.ground.get(),
        rtl,
        item: item.map(|_| lists.start()),
    };
    let look = media.page.paragraph(p, place);
    let mut css = String::new();
    if item.is_some() {
        css = marker_css(marker);
        if !look.css.is_empty() {
            css.push(';');
        }
    }
    css.push_str(&look.css);
    if !css.is_empty() {
        push_attr(out, "style", &css);
    }
    out.push('>');
    if heading.is_some() && !marker.is_empty() {
        escape_text_into(marker, out);
        out.push(' ');
    }
    if p.text.is_empty() {
        /* An empty line of the page is one here. */
        out.push_str("<br>");
    }
    let mut inside = Inline {
        media,
        rtl,
        text: Some(look.text),
    };
    push_inline(p, Some(media.doc), &mut inside, out);
    /* `OpenLists` closes an item: a deeper list goes inside it. */
    if !element.is_empty() {
        out.push_str("</");
        out.push_str(element);
        out.push('>');
    }
}

/// What the exported file writes for a paragraph's runs and for what is not
/// text in it.
struct Inline<'m, 'd> {
    media: &'m Media<'d>,
    /// The paragraph runs from the right.
    rtl: bool,
    text: Option<WrittenText>,
}

impl InlineWriter for Inline<'_, '_> {
    fn object(&mut self, object: &InlineObject, in_link: bool, out: &mut String) {
        let media = self.media;
        let outer = media.in_link.replace(in_link || media.in_link.get());
        let around = media.rtl.replace(self.rtl);
        emit_inline_object(object, media, out);
        media.rtl.set(around);
        media.in_link.set(outer);
    }

    fn text(&mut self) -> Option<WrittenText> {
        self.text.take()
    }

    /// Issue #918 — a link goes where it goes in the document: the web, or a
    /// place of this file ([`Self::places`]).
    fn link(&self, link: &ParagraphLink) -> Option<String> {
        if self.media.in_link.get() {
            return None;
        }
        let mut attributes = String::new();
        push_attr(&mut attributes, "href", safe_link_target(&link.address)?);
        if let Some(tip) = link.tooltip.as_deref().filter(|t| !t.is_empty()) {
            push_attr(&mut attributes, "title", tip);
        }
        Some(attributes)
    }

    /// No `<a>`: it would end the link it stands in.
    fn places(&self, _: &Paragraph) -> Vec<(u32, String)> {
        let place = |(at, name): &(u32, String)| {
            let mut open = String::from("<span");
            push_attr(&mut open, "id", name);
            open.push_str("></span>");
            (*at, open)
        };
        let places = self.media.places.borrow();
        let steps = places.at.clone();
        let here = places.names.get(&BlockPath { steps });
        here.into_iter().flatten().map(place).collect()
    }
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
                media.story(&story.body, out);
                out.push_str("</aside>");
            }
        }
        /* Issue #950 — a chart, a drawing without a text or a picture that is
        only linked (#225): its frame, with its name in it. */
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            ..
        } if rel_id.is_empty() => {
            out.push_str("<span");
            if obj.is_decorative() {
                push_attr(out, "aria-hidden", "true");
            } else {
                push_attr(out, "role", "img");
                push_attr(
                    out,
                    "aria-label",
                    &engine::html_object::description(obj, media.doc),
                );
            }
            let (w, h) = (emu_to_css_px(*width_emu), emu_to_css_px(*height_emu));
            let place = place_of(obj, media);
            out.push_str(&format!(
                " style=\"display:inline-block;box-sizing:border-box;width:{w}px;height:{h}px;\
                 border:1px solid #999;overflow:hidden{place}\">"
            ));
            engine::html_object::push_shown_text(obj, Some(media.doc), out);
            out.push_str("</span>");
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
            let key = media_key.as_deref().unwrap_or(rel_id);
            let corners = corners_of(obj, false);
            let framed =
                engine::FramedImg::new(framing, *width_emu, *height_emu, corners.as_deref());
            let emu = [*width_emu, *height_emu];
            emit_image(obj, key, emu, framed.as_ref(), media, out);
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
            let in_link = media.in_link.get();
            out.push_str("<sup>");
            if !in_link {
                out.push_str("<a role=\"doc-noteref\" href=\"#");
                escape_attr_into(&note_dom_id(anchor), out);
                out.push_str("\">");
            }
            escape_text_into(&marker, out);
            out.push_str(if in_link { "</sup>" } else { "</a></sup>" });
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
            let place = place_of(obj, media);
            out.push_str(&format!(
                "<aside style=\"display:inline-block;vertical-align:top;border:1px solid #000;\
                 padding:4px;width:{w_px}px{place}\">"
            ));
            media.story(&story.body, out);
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
        InlineKind::PositionalTab { .. } => push_text("\t", 0, 1, out),
        /* Issue #275 — a form field exports as what it shows. */
        InlineKind::FormField { field } => escape_text_into(&field.shown_text(), out),
        InlineKind::Math { formula } => engine::html_math::formula_html(formula, None, out),
        /* Issue #860 — the pages' watermark has no place in a flow of
        text; a horizontal line is an `<hr>`. */
        InlineKind::HorizontalLine(l) => out.push_str(&l.to_html(false)),
        InlineKind::Watermark(_) => {}
    }
}

/// Where a text box or a shape stands beside the text (issue #1089), behind
/// the rest of its CSS.
fn place_of(obj: &InlineObject, media: &Media<'_>) -> String {
    match picture_place(obj, Some(media.doc)).css {
        css if css.is_empty() => css,
        css => format!(";{css}"),
    }
}

/// The picture `obj`, whose bytes are `key`: an `<img>` as large as its frame.
/// A cropped or turned one (`framed`, issue #191) is an `<img>` of the whole
/// picture inside the frame that clips and turns it. Where it stands beside
/// the text and its border: issue #1089.
fn emit_image(
    obj: &InlineObject,
    key: &str,
    emu: [i64; 2],
    framed: Option<&engine::FramedImg>,
    media: &Media<'_>,
    out: &mut String,
) {
    let [w_px, h_px] = match framed {
        Some(f) => [f.width_px, f.height_px],
        None => emu.map(emu_to_css_px),
    };
    let place = picture_place(obj, Some(media.doc));
    if let Some(f) = framed {
        out.push_str(&place.open_around());
        out.push_str(&f.open);
    }
    /* Issue #896 — its description; a decorative one has none here, whatever
    text it keeps for the day the mark goes. */
    let alt = obj.alt_text().filter(|a| a.decorative != Some(true));
    out.push_str("<img");
    push_attr(out, "alt", &alt.unwrap_or_default().text);
    if let Some(align) = place.align.filter(|_| framed.is_none()) {
        push_attr(out, "align", align);
    }
    let blob = media.blobs.get(key);
    let own = match framed {
        Some(f) => f.style.as_str(),
        None => place.css.as_str(),
    };
    /* Issue #1097 — a browser turns a photo by itself; what is shown here is
    the stored picture in its frame. */
    let as_stored = blob.and_then(|blob| engine::browser_style(&blob.data));
    let style = [own, as_stored.unwrap_or_default()];
    let style: Vec<&str> = style.into_iter().filter(|css| !css.is_empty()).collect();
    if !style.is_empty() {
        push_attr(out, "style", &style.join(";"));
    }
    if w_px > 0 {
        out.push_str(&format!(" width=\"{w_px}\""));
    }
    if h_px > 0 {
        out.push_str(&format!(" height=\"{h_px}\""));
    }
    out.push_str(" src=\"");
    match blob {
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
            escape_attr_into(key, out);
        }
    }
    out.push_str("\"/>");
    if let Some(f) = framed {
        out.push_str(f.close);
        out.push_str(place.close_around());
    }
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
    let around = (media.rtl.get(), media.cell.take());
    let how = TableHtml {
        doc: Some(media.doc),
        around: around.0,
        lists: false,
    };
    let mut content = |cell: CellContent<'_>, out: &mut String| {
        media.rtl.set(cell.rtl);
        media.cell.replace(cell.text);
        let outside = media.ground.get();
        media.ground.set(cell.shading.or(outside));
        let (row, col) = (cell.at.0 as u32, cell.at.1 as u32);
        media.within(PathStep::Cell { row, col }, || {
            emit_blocks(cell.blocks, 0, media, out);
        });
        media.ground.set(outside);
    };
    push_table(t, how, &mut content, out);
    media.rtl.set(around.0);
    media.cell.replace(around.1);
}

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

/* ===================================================================== */
/* Tests                                                                 */
/* ===================================================================== */

#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod ruby_tests;
#[cfg(test)]
mod section_tests;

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
        assert!(html.contains("<body dir=\"ltr\"></body>"));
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
                "<ol style=\"padding-inline-start:36pt\">{}\
                 <ol type=\"a\" style=\"padding-inline-start:18pt\">{}</li></ol></li>{}</li></ol>",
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
            html.starts_with(
                "<ol dir=\"rtl\" style=\"padding-inline-start:36pt\"><li dir=\"rtl\" style="
            ),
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
        let heading = "<h2 style=\"margin-left:36pt;text-indent:-18pt;\">1. Aim</h2><p";
        assert!(html.starts_with(heading), "{html}");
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
            ]
            .into(),
            dirty: true,
            source_xml: None,
            body_xml: None,
            source_markup: None,
        };
        let html = to_html_fragment(&doc_with(vec![Block::Table(table)]));
        assert!(html.starts_with("<table ") && html.contains("border-collapse:collapse;"));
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
            rows: rows.into(),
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
            html.starts_with("<table dir=\"rtl\" "),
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
        assert!(
            html.starts_with("<table ") && !html.contains(" dir="),
            "{html}"
        );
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
            html.starts_with("<table cell"),
            "outer table wrongly picked up dir=\"rtl\": {html}"
        );
        assert_eq!(html.matches("<table dir=\"rtl\" ").count(), 1, "{html}");
        /* Nothing gives the paragraph a direction: it runs from the left. */
        assert!(html.contains("<p dir=\"ltr\">inner</p>"), "{html}");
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
                data: vec![0, 1, 2, 3].into(),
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
                look: None,
            }],
            ..Default::default()
        };
        let mut doc = doc_with(vec![Block::Paragraph(p)]);
        doc.media = media.into();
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
                look: None,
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

    /// Issue #950 — a chart is a frame with its name, a shape without a text
    /// an empty one; neither is a broken picture.
    #[test]
    fn a_chart_is_a_frame_with_its_name() {
        let object = |media_key: Option<&str>| InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id: String::new(),
                width_emu: 952_500,
                height_emu: 476_250,
                media_key: media_key.map(Into::into),
                framing: Default::default(),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        };
        let page = |object: InlineObject| {
            to_html_fragment(&doc_with(vec![Block::Paragraph(Paragraph {
                text: "\u{FFFC}".into(),
                inline_objects: vec![object],
                ..Default::default()
            })]))
        };
        let chart = page(object(Some("word/charts/chart1.xml")));
        assert!(chart.contains(">Chart</span>"), "{chart}");
        let shape = page(object(None));
        assert!(shape.contains("aria-label=\"Drawing\""), "{shape}");
        for html in [chart, shape] {
            assert!(html.contains("width:100px;height:50px"), "{html}");
            assert!(!html.contains("<img") && !html.contains("cid:"), "{html}");
        }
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
                look: None,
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
            ]
            .into(),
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
        assert!(html.contains("font-family:Amiri,serif;"));
        assert!(html.contains("font-family:&quot;Cambria&quot;,serif;"));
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
        /* No quote closes the attribute: not CSS's own, not the name's. */
        let family = "font-family:&quot;Times New Roman&quot;,serif;";
        assert!(html.contains(family), "{html}");
        let family = "font-family:&quot;Ev\\&quot;il&quot;,sans-serif;";
        assert!(html.contains(family), "{html}");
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
            look: None,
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
            look: None,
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
            html.contains("<sup><a role=\"doc-noteref\" href=\"#endnote-7\">i</a></sup>"),
            "endnotes number from i in document order, not the OOXML id: {html}"
        );
        assert!(
            html.contains(
                "<section role=\"doc-endnotes\" aria-label=\"Endnotes\"><ol><li id=\"endnote-7\"><sup>i</sup> <p>Endnote text</p></li></ol></section>"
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
                look: None,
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
                }]
                .into(),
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
            "<p style=\"color:#ffffff;\">",
            "<p>x</p>",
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
                look: None,
            }],
            ..Default::default()
        };
        let html = to_html_fragment(&doc_with(vec![Block::Paragraph(p)]));
        assert!(html.contains("<p dir=\"rtl\">مرحبا</p>"), "got: {html}");
    }
}

#[cfg(test)]
#[path = "alt_text_tests.rs"]
mod alt_text_tests;
#[cfg(test)]
#[path = "frame_tests.rs"]
mod frame_tests;
