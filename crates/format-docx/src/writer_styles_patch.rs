//! Issue #371 — `word/styles.xml` edited like `document.xml`.
//!
//! `ModifyStyle` used to regenerate the whole part from the engine's
//! paragraph-style table, dropping every character / table / numbering
//! style, `<w:latentStyles>`, unmodeled `<w:docDefaults>` children and
//! every unmodeled child of the styles it kept. Now the SOURCE part is
//! patched: each top-level `<w:style>` is located by its `w:styleId`, a
//! paragraph or (issue #801) character style whose model (name, `basedOn`,
//! `next`, `link`, pPr, rPr) still equals what the source element produced
//! keeps its bytes, an edited one is spliced child by child
//! ([`super::ppr_splice::splice_style`]), a new one is appended before
//! `</w:styles>`, and `<w:docDefaults>` is regenerated only when the
//! defaults changed. Every other byte — the prolog, the root,
//! `<w:latentStyles>`, the source's table and numbering styles — is copied.
//! A paragraph or character style the document deleted (issue #1300) is not:
//! the reader keeps every one of them, so one the model lacks was deleted.
//!
//! Issue #1301 — a style that a paste brought keeps the element it came with
//! ([`engine::ParagraphStyle::source_xml`]) and is written in the same way:
//! that element, with what is another here or was changed since spliced in.

use super::ppr_splice::{StyleParts, splice_style};
use super::{
    StyleHead, definition_run, emit_builtin_table_style, emit_character_style, emit_doc_defaults,
    emit_new_table_styles, emit_paragraph_style, emit_ppr, emit_rpr, emit_style_open, ppr_children,
    push_escaped_attr, rpr_children, styles_root,
};
use crate::parts::styles::{StyleDef, StyleKind, StyleTable, parse_styles_xml};
use crate::schema::NsFamily;
use engine::{CharacterStyle, DocumentTree, ParagraphStyle, StyleGallery, TableStyle};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::collections::{BTreeSet, HashMap};

/// One top-level `<w:style>` of the source part.
struct StyleSlot {
    id: Option<String>,
    start: usize,
    end: usize,
}

/// Where things sit in the source part (byte offsets into it).
struct StylesLayout {
    /// End of the `<w:styles …>` start tag.
    root_open_end: usize,
    doc_defaults: Option<(usize, usize)>,
    styles: Vec<StyleSlot>,
    /// Start of `</w:styles>`.
    close: usize,
}

/// Locate the root's children. `None` for a part the scan cannot follow
/// (the caller regenerates the part as before).
fn scan(xml: &[u8]) -> Option<StylesLayout> {
    /* quick-xml strips a BOM without counting it in its positions. */
    let bom = if xml.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let mut reader = Reader::from_reader(&xml[bom..]);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0usize;
    let mut root_open_end = None;
    let mut doc_defaults = None;
    let mut styles = Vec::new();
    let mut open: Option<(usize, Vec<u8>, Option<String>)> = None;
    let mut close = None;
    loop {
        let ev = reader.read_event_into(&mut buf).ok()?;
        let end = reader.buffer_position() as usize;
        let attr =
            |e: &quick_xml::events::BytesStart, k: &[u8]| crate::schema::ct_rpr::attr_val(e, k);
        match ev {
            Event::Eof => break,
            Event::Start(e) => {
                match depth {
                    /* Only the canonical spelling is patched (the reader
                    re-prefixes any other, issue #394). */
                    0 if e.name().as_ref() != b"w:styles" => return None,
                    0 => root_open_end = Some(bom + end),
                    1 => {
                        let name = e.name().as_ref().to_vec();
                        open = Some((bom + pos, name, attr(&e, b"w:styleId")));
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 && e.name().as_ref() == b"w:docDefaults" => {
                doc_defaults = Some((bom + pos, bom + end));
            }
            Event::Empty(e) if depth == 1 && e.name().as_ref() == b"w:style" => {
                styles.push(StyleSlot {
                    id: attr(&e, b"w:styleId"),
                    start: bom + pos,
                    end: bom + end,
                });
            }
            Event::End(e) => {
                depth = depth.checked_sub(1)?;
                match depth {
                    0 => close = Some(bom + pos),
                    1 => {
                        let (start, name, id) = open.take()?;
                        if name.as_slice() != e.name().as_ref() {
                            return None;
                        }
                        match name.as_slice() {
                            b"w:docDefaults" => doc_defaults = Some((start, bom + end)),
                            b"w:style" => styles.push(StyleSlot {
                                id,
                                start,
                                end: bom + end,
                            }),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        pos = end;
        buf.clear();
    }
    Some(StylesLayout {
        root_open_end: root_open_end?,
        doc_defaults,
        styles,
        close: close?,
    })
}

/// The source style still describes the live one: everything the writer
/// would emit for it is equal.
fn unchanged(rec: &StyleDef, live: &ParagraphStyle) -> bool {
    rec.name.as_deref().unwrap_or_default() == live.name
        && rec.based_on == live.based_on
        && rec.next == live.next
        && rec.link == live.link
        && rec.gallery == live.gallery
        && rec.para == live.para
        && rec.run == live.run
}

/// [`unchanged`] for a character style.
fn character_unchanged(rec: &StyleDef, live: &CharacterStyle) -> bool {
    rec.name.as_deref().unwrap_or_default() == live.name
        && rec.based_on == live.based_on
        && rec.link == live.link
        && rec.gallery == live.gallery
        && rec.run == live.run
}

/// [`unchanged`] for a table style: only its place among the others changes.
fn table_unchanged(rec: &StyleDef, live: &TableStyle) -> bool {
    rec.name.as_deref().unwrap_or_default() == live.name && rec.based_on == live.based_on
}

/// The names in a style: its own, and of the ones it leans on.
struct Names<'a> {
    name: Option<&'a str>,
    based_on: Option<&'a str>,
    next: Option<&'a str>,
    link: Option<&'a str>,
}

fn parts<'a>(
    names: Names<'a>,
    gallery: StyleGallery,
    para: &engine::ParaProperties,
    run: &engine::SpanStyle,
) -> StyleParts<'a> {
    let Names {
        name,
        based_on,
        next,
        link,
    } = names;
    /* Issue #451 — a style's list binding is its `<w:numPr>`: written
    (and compared, child by child) like every other pPr child, so a
    changed binding is re-written and an unchanged one keeps its source
    bytes. */
    let mut ppr = String::new();
    emit_ppr(para, None, para.list_item, None, None, &mut ppr);
    let run = &definition_run(run);
    let mut rpr = String::new();
    emit_rpr(run, &mut rpr);
    StyleParts {
        name,
        based_on,
        next,
        link,
        gallery,
        ppr,
        ppr_children: ppr_children(para, None, para.list_item, None).items,
        rpr,
        rpr_children: rpr_children(run).items,
    }
}

/// The document has no such style any more (issue #1300).
fn deleted(rec: &StyleDef, id: &str, doc: &DocumentTree) -> bool {
    match rec.kind {
        StyleKind::Paragraph => !doc.styles.contains_key(id),
        StyleKind::Character => !doc.char_styles.contains_key(id),
        StyleKind::Table | StyleKind::Numbering => false,
    }
}

/// The source `element` of a style whose model changed, re-written; `None`
/// when it did not change.
fn rewritten(element: &str, rec: &StyleDef, id: &str, doc: &DocumentTree) -> Option<String> {
    let mut whole = String::new();
    let live_parts = match rec.kind {
        StyleKind::Paragraph => {
            let live = doc.styles.get(id).filter(|live| !unchanged(rec, live))?;
            emit_paragraph_style(id, live, &mut whole);
            let names = Names {
                name: Some(&live.name),
                based_on: live.based_on.as_deref(),
                next: live.next.as_deref(),
                link: live.link.as_deref(),
            };
            parts(names, live.gallery, &live.para, &live.run)
        }
        StyleKind::Character => {
            let live = doc
                .char_styles
                .get(id)
                .filter(|live| !character_unchanged(rec, live))?;
            emit_character_style(live, &mut whole);
            /* A character style says nothing about paragraphs: whatever the
            source spells of it stays. */
            let names = Names {
                name: Some(&live.name),
                based_on: live.based_on.as_deref(),
                next: rec.next.as_deref(),
                link: live.link.as_deref(),
            };
            parts(names, live.gallery, &rec.para, &live.run)
        }
        StyleKind::Table => {
            let live = doc.table_styles.get(id);
            let live = live.filter(|live| !table_unchanged(rec, live))?;
            whole.push_str(element);
            let names = Names {
                name: Some(&live.name),
                based_on: live.based_on.as_deref(),
                next: rec.next.as_deref(),
                link: rec.link.as_deref(),
            };
            parts(names, rec.gallery, &rec.para, &rec.run)
        }
        StyleKind::Numbering => return None,
    };
    let names = Names {
        name: rec.name.as_deref(),
        based_on: rec.based_on.as_deref(),
        next: rec.next.as_deref(),
        link: rec.link.as_deref(),
    };
    let rec_parts = parts(names, rec.gallery, &rec.para, &rec.run);
    /* The splice takes elements only: a comment among the children goes, not
    the children this editor does not know (issue #659). */
    let splice = |element: &str| splice_style(element, &rec_parts, &live_parts);
    let spliced = splice(element).or_else(|| splice(&without_remarks(element)?));
    Some(spliced.unwrap_or(whole))
}

/// `element` without what stands between its children and is no element.
fn without_remarks(element: &str) -> Option<String> {
    let mut reader = Reader::from_str(element);
    let mut out = String::with_capacity(element.len());
    let (mut depth, mut from) = (0, 0);
    loop {
        let event = reader.read_event().ok()?;
        let to = reader.buffer_position() as usize;
        let piece = &element[from..to];
        from = to;
        match event {
            Event::Eof => return Some(out),
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            Event::Empty(_) => {}
            _ if depth == 1 && !piece.trim().is_empty() => continue,
            _ => {}
        }
        out.push_str(piece);
    }
}

/// Issue #371 — `source` (the package's `styles.xml`) with only what
/// `doc`'s style model changed re-written. `None` when the part cannot be
/// scanned or parsed (the caller regenerates it from the model).
pub(super) fn patch_styles_xml(source: &[u8], doc: &DocumentTree) -> Option<Vec<u8>> {
    let table = parse_styles_xml(source).ok()?;
    let layout = scan(source)?;
    let text = std::str::from_utf8(source).ok()?;
    let mut out = String::with_capacity(source.len() + 256);
    let mut copied = 0usize;
    let replace = |out: &mut String, copied: &mut usize, start: usize, end: usize, with: &str| {
        out.push_str(&text[*copied..start]);
        out.push_str(with);
        *copied = end;
    };

    /* `<w:docDefaults>` — regenerated only when the defaults changed. */
    if table.defaults.para != doc.style_defaults || table.defaults.run != doc.style_run_defaults {
        let mut defaults = String::new();
        emit_doc_defaults(doc, &mut defaults);
        match layout.doc_defaults {
            Some((s, e)) => replace(&mut out, &mut copied, s, e, &defaults),
            None => replace(
                &mut out,
                &mut copied,
                layout.root_open_end,
                layout.root_open_end,
                &defaults,
            ),
        }
    }

    /* The styles the model holds, each at its LAST source occurrence (the
    one the parsed table describes). */
    let last_of = |id: &str| {
        layout
            .styles
            .iter()
            .rposition(|s| s.id.as_deref() == Some(id))
    };
    for (i, slot) in layout.styles.iter().enumerate() {
        let Some(id) = slot.id.as_deref() else {
            continue;
        };
        let Some(rec) = table.by_id.get(id) else {
            continue;
        };
        if deleted(rec, id, doc) {
            replace(&mut out, &mut copied, slot.start, slot.end, "");
            continue;
        }
        if last_of(id) != Some(i) {
            continue;
        }
        if let Some(new) = rewritten(&text[slot.start..slot.end], rec, id, doc) {
            replace(&mut out, &mut copied, slot.start, slot.end, &new);
        }
    }

    /* Styles the source does not have (engine-authored: the TOC levels a
    regenerated TOC needs, a Word built-in the user applied), before
    `</w:styles>`. */
    let missing = |id: &&String| last_of(id.as_str()).is_none();
    let mut fresh: Vec<&String> = doc.styles.keys().filter(missing).collect();
    engine::sort::natural(&mut fresh);
    let mut fresh_character: Vec<&String> = doc.char_styles.keys().filter(missing).collect();
    engine::sort::natural(&mut fresh_character);
    let mut appended = String::new();
    for id in fresh.into_iter().chain(fresh_character) {
        emit_new(id, doc, &mut appended);
    }
    emit_new_table_styles(doc, |id| last_of(id).is_some(), &mut appended);
    replace(&mut out, &mut copied, layout.close, layout.close, &appended);
    out.push_str(&text[copied..]);
    /* The root is as it was up to here. */
    let mut styles = out.split_off(layout.root_open_end);
    let tag = out.split_off(out.rfind('<')?);
    out.push_str(&super::roots::share_ligatures(&tag, &mut styles));
    out.push_str(&styles);
    Some(out.into_bytes())
}

/* ---- styles that came along (issue #1301) ------------------------------ */

/// The definition of the style `id` that the source part does not have.
pub(super) fn emit_new(id: &str, doc: &DocumentTree, out: &mut String) {
    let brought = |xml: &Option<String>| brought(xml.as_deref()?, id, doc);
    if let Some(style) = doc.styles.get(id) {
        match brought(&style.source_xml) {
            Some(xml) => out.push_str(&xml),
            None => emit_paragraph_style(id, style, out),
        }
    } else if let Some(style) = doc.char_styles.get(id) {
        match brought(&style.source_xml) {
            Some(xml) => out.push_str(&xml),
            None => emit_character_style(style, out),
        }
    } else if let Some(style) = doc.table_styles.get(id) {
        match brought(&style.source_xml) {
            Some(xml) => out.push_str(&xml),
            None => emit_builtin_table_style(id, doc, out),
        }
    }
}

/// `element`, which a paste brought for the style `id`, as that is now.
/// `None`: it is not one definition.
fn brought(element: &str, id: &str, doc: &DocumentTree) -> Option<String> {
    let root = styles_root(NsFamily::Transitional);
    let sheet = [&root, element, "</w:styles>"].concat();
    let table = parse_styles_xml(sheet.as_bytes()).ok()?;
    let layout = scan(sheet.as_bytes())?;
    let [slot] = layout.styles.as_slice() else {
        return None;
    };
    if &sheet[slot.start..slot.end] != element {
        return None;
    }
    let rec = table.by_id.get(slot.id.as_deref()?)?;
    let now = rewritten(element, rec, id, doc);
    /* The attributes of its start tag are escaped: it ends at the first `>`. */
    let now = now.as_deref().unwrap_or(element);
    let (start, rest) = now.split_at(now.find('>')?);
    let mut out = String::from("<w:style");
    for attribute in attributes_of(start)? {
        match attribute.split_once('=') {
            Some(("w:styleId", _)) => {
                out.push_str(" w:styleId=\"");
                push_escaped_attr(id, &mut out);
                out.push('"');
            }
            /* The document has a default style of its own. */
            Some(("w:default", _)) => {}
            _ => {
                out.push(' ');
                out.push_str(attribute);
            }
        }
    }
    Some(out + rest)
}

/// The attributes in the start tag `<w:style a="b" c="d"` as they are written.
fn attributes_of(start: &str) -> Option<Vec<&str>> {
    let mut rest = start.strip_prefix("<w:style")?.trim_start();
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (_, value) = rest.split_once("=\"")?;
        let end = rest.len() - value.len() + value.find('"')? + 1;
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Some(out)
}

/// The definitions of the styles `ids` of `doc`, as a save writes them, behind
/// the start tag of `source`, the part it has: a part of its own. The default
/// style of each kind is in it by name, so that whoever reads it can tell.
pub(crate) fn definitions(
    source: Option<&[u8]>,
    doc: &DocumentTree,
    ids: &BTreeSet<&str>,
) -> String {
    let source = source.and_then(|xml| Some((std::str::from_utf8(xml).ok()?, scan(xml)?)));
    let (xml, layout) = match &source {
        Some((xml, layout)) => (*xml, Some(layout)),
        None => ("", None),
    };
    /* What a changed style was is read only where one was changed. */
    let table = match doc.styles_dirty && layout.is_some() {
        true => parse_styles_xml(xml.as_bytes()).unwrap_or_default(),
        false => StyleTable::default(),
    };
    let mut out = match layout {
        Some(layout) => xml[..layout.root_open_end].to_owned(),
        None => styles_root(super::doc_family(doc)).into_owned(),
    };
    default_styles(doc, &mut out);
    for &id in ids {
        let styles = layout.map_or(&[][..], |layout| &layout.styles);
        let slot = styles.iter().rfind(|s| s.id.as_deref() == Some(id));
        let Some(element) = slot.map(|slot| &xml[slot.start..slot.end]) else {
            emit_new(id, doc, &mut out);
            continue;
        };
        let changed = table.by_id.get(id);
        let changed = changed.and_then(|rec| rewritten(element, rec, id, doc));
        out.push_str(changed.as_deref().unwrap_or(element));
    }
    out.push_str("</w:styles>");
    out
}

/// The default style of each kind by its name alone.
fn default_styles(doc: &DocumentTree, out: &mut String) {
    let paragraph = doc.styles.values().find(|s| s.is_default);
    let paragraph = paragraph.map(|s| ("paragraph", &s.id, &s.name));
    let character = doc.char_styles.values().find(|s| s.is_default);
    let character = character.map(|s| ("character", &s.id, &s.name));
    let table = doc.table_styles.values().find(|s| s.is_default);
    let table = table.map(|s| ("table", &s.id, &s.name));
    for (kind, id, name) in [paragraph, character, table].into_iter().flatten() {
        let head = StyleHead {
            kind,
            id,
            is_default: true,
            name,
            based_on: None,
            next: None,
            link: None,
            gallery: &StyleGallery::default(),
        };
        emit_style_open(&head, out);
        out.push_str("</w:style>");
    }
}

/// Every definition of the part `xml` by its id, the last one of several.
pub(crate) fn elements(xml: &[u8]) -> HashMap<String, String> {
    let text = std::str::from_utf8(xml).unwrap_or_default();
    let styles = scan(xml).map(|layout| layout.styles).unwrap_or_default();
    let element = |slot: StyleSlot| Some((slot.id?, text.get(slot.start..slot.end)?.to_owned()));
    styles.into_iter().filter_map(element).collect()
}
