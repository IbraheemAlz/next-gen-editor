//! Issue #360 — the document-model side table `format_pdf::
//! export_pdf_document` consumes: what the PDF needs (headings for the
//! outline, hyperlinks and bookmarks for link annotations, core
//! properties for `/Info` + XMP; list membership, enclosing table cells,
//! paragraph languages and picture alt text for the tagged export) that
//! the layout box tree does not carry.
//!
//! The table is indexed like `do_export_pdf`'s `para_texts` — by
//! `ParagraphBox::source_paragraph_id` — so every walk here mirrors the
//! `walk_block_texts` call it sits beside, entry for entry.

use std::collections::HashMap;

use format_pdf::{
    CellSemantics, LinkSpan, LinkTarget, ListSemantics, ObjectSemantics, ParagraphSemantics,
};
use layout::LayoutBlock;

/// Which document facts a story contributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Story {
    /// The main body: headings feed the outline.
    Body,
    /// A footnote / endnote story: links and bookmarks only (a heading
    /// style inside a note is not a document heading — the TOC agrees).
    Note,
}

/// One entry per paragraph of `block`, in `walk_block_texts` order (table
/// rows × cells × cell blocks, `VMergeRole::Continue` cells skipped).
/// `hidden` is what `doc` hides (issue #857).
pub(crate) fn walk_block_semantics(
    doc: &engine::DocumentTree,
    hidden: &engine::HiddenText<'_>,
    block: &engine::Block,
    story: Story,
    out: &mut Vec<ParagraphSemantics>,
) {
    walk_in_cells(doc, hidden, block, story, &mut Vec::new(), out);
}

/// [`walk_block_semantics`] with the stack of table cells enclosing
/// `block` (outermost first) — every paragraph records it for tagging.
fn walk_in_cells(
    doc: &engine::DocumentTree,
    hidden: &engine::HiddenText<'_>,
    block: &engine::Block,
    story: Story,
    cells: &mut Vec<CellSemantics>,
    out: &mut Vec<ParagraphSemantics>,
) {
    match block {
        engine::Block::Paragraph(p) => {
            let mut sem = paragraph_semantics(doc, hidden, p, story);
            sem.cells = cells.clone();
            out.push(sem);
        }
        engine::Block::Table(t) => {
            /* Any value unique among sibling tables at this depth: the
            side-table index of the table's first paragraph. */
            let table = out.len() as u32;
            /* Issue #716 — the ONE reading of a vertical merge. */
            let row_spans = t.row_spans();
            let layers = hidden.table_layers(t);
            let format = doc.table_format(t);
            for (r, row) in t.rows.iter().enumerate() {
                let own = |c: &engine::TableCell| c.props.v_merge != engine::VMergeRole::Continue;
                let (first, last) = (
                    row.cells.iter().position(own),
                    row.cells.iter().rposition(own),
                );
                for (c, cell) in row.cells.iter().enumerate() {
                    if !own(cell) {
                        continue;
                    }
                    let skipped =
                        |at: Option<usize>, n: u8| if at == Some(c) { n.into() } else { 0 };
                    cells.push(CellSemantics {
                        table,
                        row: r as u32,
                        cell: c as u32,
                        header: format.row(r).header,
                        col_span: u32::from(cell.props.grid_span.max(1)),
                        row_span: row_spans[r][c],
                        skipped_before: skipped(first, row.props.grid_before),
                        skipped_after: skipped(last, row.props.grid_after),
                    });
                    let layer = layers.as_ref().and_then(|f| f.layer(r, c));
                    let hidden = (*hidden).in_table_cell(layer);
                    for b in &cell.blocks {
                        walk_in_cells(doc, &hidden, b, story, cells, out);
                    }
                    cells.pop();
                }
            }
        }
    }
}

/// How many paragraphs `walk_block_texts` lists for `block`.
fn texts_in(block: &engine::Block) -> u32 {
    let mut texts = Vec::new();
    crate::walk_block_texts(block, &mut texts);
    texts.len() as u32
}

/// `blocks` with the id of the first paragraph of each, when their texts are
/// listed from `base` on.
pub(crate) fn numbered_blocks(
    blocks: &[engine::Block],
    base: u32,
) -> impl Iterator<Item = (&engine::Block, u32)> {
    let mut next = base;
    blocks.iter().map(move |b| {
        let id = next;
        next += texts_in(b);
        (b, id)
    })
}

/// Give the paragraphs of a laid-out block the ids of the ones of `source`
/// they render, whose texts are listed from `base` on. A part of a table that
/// a page break cut shows some of its rows only, and the rest of a merged
/// cell beside them (issue #1053): every cell says which one it is.
pub(crate) fn stamp_source_ids(block: &mut LayoutBlock, source: &engine::Block, base: u32) {
    match (block, source) {
        (LayoutBlock::Paragraph(p), engine::Block::Paragraph(_)) => p.source_paragraph_id = base,
        (LayoutBlock::Table(t), engine::Block::Table(model)) => {
            let mut next = base;
            let mut cells: HashMap<(u32, u32), (&engine::TableCell, u32)> = HashMap::new();
            for (r, row) in model.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    if cell.props.v_merge != engine::VMergeRole::Continue {
                        cells.insert((r as u32, c as u32), (cell, next));
                        next += cell.blocks.iter().map(texts_in).sum::<u32>();
                    }
                }
            }
            for row in &mut t.rows {
                for i in 0..row.cells.len() {
                    let Some(&(from, id)) = cells.get(&row.source_cell(i)) else {
                        continue;
                    };
                    let cell = &mut row.cells[i];
                    let shown =
                        numbered_blocks(&from.blocks, id).skip(cell.content_offset as usize);
                    for (inner, (source, id)) in cell.content.iter_mut().zip(shown) {
                        stamp_source_ids(inner, source, id);
                    }
                }
            }
        }
        _ => {}
    }
}

/// A heading's title in the PDF outline: its number (issue #973), then its
/// text.
fn outline_title(
    doc: &engine::DocumentTree,
    hidden: &engine::HiddenText<'_>,
    p: &engine::Paragraph,
) -> String {
    let text = engine::toc::entry_text(p, hidden);
    match doc.heading_number(p) {
        Some(number) if !text.is_empty() => format!("{number} {text}"),
        _ => text,
    }
}

/// The semantics of one paragraph.
fn paragraph_semantics(
    doc: &engine::DocumentTree,
    hidden: &engine::HiddenText<'_>,
    p: &engine::Paragraph,
    story: Story,
) -> ParagraphSemantics {
    let heading = match story {
        Story::Body => doc.outline_heading_level(p),
        Story::Note => None,
    };
    ParagraphSemantics {
        heading,
        title: heading
            .map(|_| outline_title(doc, hidden, p))
            .unwrap_or_default(),
        links: p
            .links()
            .into_iter()
            .map(|l| LinkSpan {
                start: l.start,
                end: l.end,
                target: match l.address.strip_prefix('#') {
                    Some(name) => LinkTarget::Bookmark(name.to_string()),
                    None => LinkTarget::Uri(l.address),
                },
            })
            .collect(),
        bookmarks: bookmark_names(p),
        list: p.list_item.as_ref().map(|li| ListSemantics {
            level: li.ilvl,
            marker: p.resolved_marker.clone().unwrap_or_default(),
        }),
        cells: Vec::new(),
        lang: paragraph_lang(doc, p),
        objects: p
            .inline_objects
            .iter()
            .filter_map(|o| {
                /* Issue #860 — a horizontal line is decoration, no figure. */
                if let engine::InlineKind::HorizontalLine(_) = o.kind {
                    return Some(ObjectSemantics {
                        at: o.at,
                        alt: None,
                        decorative: true,
                    });
                }
                let (name, descr) = o.image_label()?;
                /* Issue #859 — a chart nobody described: kind and title. */
                let name = crate::chart::chart_description(&o.kind, doc.charts.as_deref()).or(name);
                Some(ObjectSemantics {
                    at: o.at,
                    alt: descr.or(name),
                    decorative: is_decorative(o),
                })
            })
            .collect(),
        hidden: hidden.ranges(p),
    }
}

/// Whether `c` is an Arabic-script letter (Arabic, Arabic Supplement,
/// Arabic Extended-A/B and the presentation forms).
fn is_arabic(c: char) -> bool {
    matches!(c,
        '\u{0600}'..='\u{06FF}'
        | '\u{0750}'..='\u{077F}'
        | '\u{0870}'..='\u{08FF}'
        | '\u{FB50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFF}')
        && c.is_alphabetic()
}

/// The paragraph's natural language for a tagged export's `/Lang`: the
/// explicit run language (`<w:lang>`, an unmodeled grab-bag child — see
/// issue #344) covering most of the paragraph's dominant script — its
/// `w:bidi` attribute for Arabic-script text, `w:val` otherwise — else,
/// for an Arabic paragraph, the document default's `w:bidi`, else `ar`.
/// `None` (inherit the document's) for anything else; `format_pdf` also
/// drops a value equal to the document's.
pub(crate) fn paragraph_lang(doc: &engine::DocumentTree, p: &engine::Paragraph) -> Option<String> {
    let letters = |range: std::ops::Range<usize>, arabic: bool| {
        p.text
            .get(range)
            .unwrap_or("")
            .chars()
            .filter(|&c| c.is_alphabetic() && is_arabic(c) == arabic)
            .count()
    };
    let arabic_n = letters(0..p.text.len(), true);
    let other_n = letters(0..p.text.len(), false);
    if arabic_n == 0 && other_n == 0 {
        return None;
    }
    let arabic = arabic_n > other_n;
    let key = if arabic { "w:bidi" } else { "w:val" };
    let mut weights: Vec<(String, usize)> = Vec::new();
    for span in &p.spans {
        let Some(lang) = run_lang(&span.style.grab_bag, key) else {
            continue;
        };
        let n = letters(span.start as usize..span.end as usize, arabic);
        match weights.iter_mut().find(|(l, _)| *l == lang) {
            Some((_, w)) => *w += n,
            None => weights.push((lang, n)),
        }
    }
    let explicit = weights
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(l, _)| l);
    explicit
        .or_else(|| arabic.then(|| default_lang(doc, "w:bidi").unwrap_or_else(|| "ar".to_string())))
}

/// Attribute `key` of the `<w:lang>` child in a run-properties grab bag.
fn run_lang(bag: &Option<Box<engine::GrabBag>>, key: &str) -> Option<String> {
    engine::GrabBag::fragments_of(bag).iter().find_map(|frag| {
        let xml = String::from_utf8_lossy(frag);
        let tag = xml.trim_start().strip_prefix("<w:lang")?;
        if !tag.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            return None;
        }
        let end = tag.find('>').unwrap_or(tag.len());
        attr(&tag[..end], key).filter(|v| !v.trim().is_empty())
    })
}

/// Whether a picture is marked decorative (`<wp:docPr>`'s
/// `<adec:decorative val="1"/>` extension, Office 2019+): such a picture
/// is an artifact in a tagged export, not a `Figure`.
fn is_decorative(o: &engine::InlineObject) -> bool {
    let from_anchor = o.anchor.as_deref().and_then(|a| a.doc_pr_xml.as_deref());
    let source = o
        .source_xml
        .as_deref()
        .and_then(|b| core::str::from_utf8(b).ok());
    from_anchor
        .into_iter()
        .chain(source)
        .find_map(doc_pr_element)
        .is_some_and(|el| {
            let mut rest = el;
            while let Some(at) = rest.find(":decorative") {
                let tag = &rest[at + ":decorative".len()..];
                let end = tag.find('>').unwrap_or(tag.len());
                if tag.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>')
                    && attr(&tag[..end], "val").is_some_and(|v| v == "1" || v == "true")
                {
                    return true;
                }
                rest = &tag[end..];
            }
            false
        })
}

/// The whole `<wp:docPr …>…</wp:docPr>` element (or the self-closing tag)
/// in `xml`.
fn doc_pr_element(xml: &str) -> Option<&str> {
    const OPEN: &str = "<wp:docPr";
    let mut from = 0;
    while let Some(rel) = xml[from..].find(OPEN) {
        let start = from + rel;
        let after = start + OPEN.len();
        if xml[after..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            let close = after + xml[after..].find('>')?;
            if xml[..close].ends_with('/') {
                return Some(&xml[start..=close]);
            }
            let end = xml[close..]
                .find("</wp:docPr>")
                .map_or(xml.len(), |e| close + e + "</wp:docPr>".len());
            return Some(&xml[start..end]);
        }
        from = after;
    }
    None
}

/// The document information `format_pdf` writes as `/Info` + XMP: the
/// source package's core-properties part (`docProps/core.xml`, located
/// through the package-root relationship — the part itself rides the OPC
/// passthrough verbatim; this only reads it), with the modeled
/// `settings.author` as the author fallback (a document whose package was
/// detached). The language is `dc:language`, else the `<w:docDefaults>`
/// run properties' `<w:lang w:val>` (an unmodeled grab-bag child — see
/// issue #344).
pub(crate) fn document_metadata(doc: &engine::DocumentTree) -> format_pdf::DocumentMetadata {
    let core = doc
        .source_package
        .as_deref()
        .and_then(|pkg| {
            let get = |name: &str| pkg.entry(name);
            let name = format_docx::opc::part_names::PartNames::core_props_name(&get);
            pkg.entry(&name)
        })
        .and_then(|xml| format_docx::parts::core_props::parse_core_props_xml(xml).ok())
        .unwrap_or_default();
    format_pdf::DocumentMetadata {
        title: core.title,
        author: core.creator.or_else(|| doc.settings.author.clone()),
        subject: core.subject,
        keywords: core.keywords,
        lang: core.language.or_else(|| default_lang(doc, "w:val")),
    }
}

/// An attribute (`w:val` / `w:bidi` / `w:eastAsia`) of the `<w:lang>`
/// element in the document's default run properties, when present.
pub(crate) fn default_lang(doc: &engine::DocumentTree, key: &str) -> Option<String> {
    run_lang(&doc.style_run_defaults.grab_bag, key)
}

/// Every bookmark name anchored in `p` ([`engine::Paragraph::bookmarks_at`]).
/// A bookmark that opens mid-paragraph still resolves to the paragraph's
/// top — a PDF `/Dest` is a page position, and the paragraph top is where a
/// reader jumping to it wants to land.
pub(crate) fn bookmark_names(p: &engine::Paragraph) -> Vec<String> {
    p.bookmarks_at().into_iter().map(|(name, _)| name).collect()
}

/// The unescaped value of attribute `key` in a start tag's attribute text.
fn attr(tag: &str, key: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(at) = rest.find(key) {
        let before_ok = at == 0 || rest[..at].ends_with(char::is_whitespace);
        let after = rest[at + key.len()..].trim_start();
        if before_ok && let Some(after) = after.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next()?;
            if quote == '"' || quote == '\'' {
                let body = &after[1..];
                let end = body.find(quote)?;
                return Some(unescape(&body[..end]));
            }
        }
        rest = &rest[at + key.len()..];
    }
    None
}

/// The five predefined XML entities (attribute values).
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmark_names_come_from_model_markers_and_block_fragments() {
        let mut p = engine::Paragraph {
            text: "Body".into(),
            bookmarks: vec![engine::Bookmark {
                name: "_Toc1".into(),
                id: Some(1),
            }],
            ..Default::default()
        };
        p.source_markup = Some(Box::new(engine::SourceMarkup {
            text_len: 4,
            markers: vec![engine::SourceMarker::verbatim(
                2,
                br#"<w:bookmarkStart w:id="7" w:name="Mid&amp;Way"/>"#.to_vec(),
            )],
            ..Default::default()
        }));
        p.body_xml = Some(Box::new(engine::BodyPassthrough {
            before: vec![engine::BodyFragment::Verbatim {
                xml: br#"<w:bookmarkStart w:name='Before' w:id="3"/><w:bookmarkEnd w:id="3"/>"#
                    .to_vec(),
            }],
            ..Default::default()
        }));
        assert_eq!(bookmark_names(&p), ["Before", "_Toc1", "Mid&Way"]);
    }
}
