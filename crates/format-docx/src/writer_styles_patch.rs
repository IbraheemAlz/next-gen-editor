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

use super::ppr_splice::{StyleParts, splice_style};
use super::{
    definition_run, emit_builtin_table_styles, emit_character_style, emit_doc_defaults,
    emit_paragraph_style, emit_ppr, emit_rpr, ppr_children, rpr_children,
};
use crate::parts::styles::{StyleDef, StyleKind, parse_styles_xml};
use engine::{CharacterStyle, DocumentTree, ParagraphStyle};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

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
        && rec.para == live.para
        && rec.run == live.run
}

/// [`unchanged`] for a character style.
fn character_unchanged(rec: &StyleDef, live: &CharacterStyle) -> bool {
    rec.name.as_deref().unwrap_or_default() == live.name
        && rec.based_on == live.based_on
        && rec.link == live.link
        && rec.run == live.run
}

fn parts<'a>(
    name: Option<&'a str>,
    based_on: Option<&'a str>,
    next: Option<&'a str>,
    link: Option<&'a str>,
    para: &engine::ParaProperties,
    run: &engine::SpanStyle,
) -> StyleParts<'a> {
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
            parts(
                Some(live.name.as_str()),
                live.based_on.as_deref(),
                live.next.as_deref(),
                live.link.as_deref(),
                &live.para,
                &live.run,
            )
        }
        StyleKind::Character => {
            let live = doc
                .char_styles
                .get(id)
                .filter(|live| !character_unchanged(rec, live))?;
            emit_character_style(live, &mut whole);
            /* A character style says nothing about paragraphs: whatever the
            source spells of it stays. */
            parts(
                Some(live.name.as_str()),
                live.based_on.as_deref(),
                rec.next.as_deref(),
                live.link.as_deref(),
                &rec.para,
                &live.run,
            )
        }
        StyleKind::Table | StyleKind::Numbering => return None,
    };
    let rec_parts = parts(
        rec.name.as_deref(),
        rec.based_on.as_deref(),
        rec.next.as_deref(),
        rec.link.as_deref(),
        &rec.para,
        &rec.run,
    );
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
    for id in fresh {
        emit_paragraph_style(id, &doc.styles[id], &mut appended);
    }
    for id in fresh_character {
        emit_character_style(&doc.char_styles[id], &mut appended);
    }
    emit_builtin_table_styles(doc, |id| last_of(id).is_some(), &mut appended);
    replace(&mut out, &mut copied, layout.close, layout.close, &appended);
    out.push_str(&text[copied..]);
    /* The root is as it was up to here. */
    let mut styles = out.split_off(layout.root_open_end);
    let tag = out.split_off(out.rfind('<')?);
    out.push_str(&super::roots::share_ligatures(&tag, &mut styles));
    out.push_str(&styles);
    Some(out.into_bytes())
}
