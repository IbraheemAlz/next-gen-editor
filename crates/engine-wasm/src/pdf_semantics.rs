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

use engine::{BlockPath, PathStep};
use format_pdf::{
    CellSemantics, LinkSpan, LinkTarget, ListSemantics, ObjectSemantics, ParagraphSemantics,
};
use layout::{LayoutBlock, TableBox};

/// Which document facts a story contributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Story {
    /// The main body: headings feed the outline.
    Body,
    /// A header, a footer, a note, a text box: links and bookmarks only (a
    /// heading style in one is not a document heading — the TOC agrees).
    Aside,
}

/// One entry per paragraph of the story `blocks`, in `walk_block_texts` order
/// (table rows × cells × cell blocks, `VMergeRole::Continue` cells skipped).
/// `hidden` is what `doc` hides (issue #857).
pub(crate) fn walk_story_semantics<'b>(
    doc: &engine::DocumentTree,
    hidden: &engine::HiddenText<'_>,
    blocks: impl IntoIterator<Item = &'b engine::Block> + Copy,
    story: Story,
    out: &mut Vec<ParagraphSemantics>,
) {
    /* A bookmark that opens mid-paragraph still resolves to the paragraph's
    top: a PDF `/Dest` is a page position, and that is where a reader jumping
    to it wants to land. */
    let mut bookmarks: HashMap<BlockPath, Vec<String>> = HashMap::new();
    for b in engine::bookmarks_of(blocks) {
        bookmarks.entry(b.start.path).or_default().push(b.name);
    }
    let mut walk = Walk {
        doc,
        story,
        bookmarks,
        steps: Vec::new(),
        cells: Vec::new(),
        out,
    };
    walk.blocks(hidden, blocks);
}

/// Where [`walk_story_semantics`] is in its story.
struct Walk<'a> {
    doc: &'a engine::DocumentTree,
    story: Story,
    /// The names of the bookmarks that start in a paragraph, by its place.
    bookmarks: HashMap<BlockPath, Vec<String>>,
    steps: Vec<PathStep>,
    /// The table cells around, outermost first: every paragraph records them
    /// for tagging.
    cells: Vec<CellSemantics>,
    out: &'a mut Vec<ParagraphSemantics>,
}

impl Walk<'_> {
    fn blocks<'b>(
        &mut self,
        hidden: &engine::HiddenText<'_>,
        blocks: impl IntoIterator<Item = &'b engine::Block>,
    ) {
        for (i, block) in blocks.into_iter().enumerate() {
            self.steps.push(PathStep::Block(i as u32));
            match block {
                engine::Block::Paragraph(p) => {
                    let mut sem = paragraph_semantics(self.doc, hidden, p, self.story);
                    sem.cells = self.cells.clone();
                    let here = BlockPath {
                        steps: self.steps.clone(),
                    };
                    sem.bookmarks = self.bookmarks.remove(&here).unwrap_or_default();
                    self.out.push(sem);
                }
                engine::Block::Table(t) => self.table(hidden, t),
            }
            self.steps.pop();
        }
    }

    fn table(&mut self, hidden: &engine::HiddenText<'_>, t: &engine::Table) {
        /* Any value unique among sibling tables at this depth: the
        side-table index of the table's first paragraph. */
        let table = self.out.len() as u32;
        /* Issue #716 — the ONE reading of a vertical merge. */
        let row_spans = t.row_spans();
        let layers = hidden.table_layers(t);
        let format = self.doc.table_format(t);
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
                let skipped = |at: Option<usize>, n: u8| if at == Some(c) { n.into() } else { 0 };
                self.cells.push(CellSemantics {
                    table,
                    row: r as u32,
                    cell: c as u32,
                    header: format.row(r).header,
                    col_span: u32::from(cell.props.grid_span.max(1)),
                    row_span: row_spans[r][c],
                    skipped_before: skipped(first, row.props.grid_before),
                    skipped_after: skipped(last, row.props.grid_after),
                });
                self.steps.push(PathStep::Cell {
                    row: r as u32,
                    col: c as u32,
                });
                let layer = layers.as_ref().and_then(|f| f.layer(r, c));
                self.blocks(&(*hidden).in_table_cell(layer), &cell.blocks);
                self.steps.pop();
                self.cells.pop();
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

/// Number the paragraphs of `laid`, the layout of the whole of `source`, from
/// `next` on, as `walk_block_texts` lists their texts.
pub(crate) fn number_blocks(laid: &mut [LayoutBlock], source: &[engine::Block], next: &mut u32) {
    /* A table nested too deep is laid out paragraph by paragraph; then none
    of its cell has a box. */
    let mut tables = source.iter().filter_map(engine::Block::as_table);
    for block in laid {
        match block {
            LayoutBlock::Paragraph(p) => {
                p.source_paragraph_id = *next;
                *next += 1;
            }
            LayoutBlock::Table(t) => {
                if let Some(table) = tables.next() {
                    number_table(t, table, next);
                }
            }
        }
    }
}

/// [`number_blocks`] for a table. Issue #1433 — a row nothing of which shows
/// (#915) has no box, but its texts are in the list.
pub(crate) fn number_table(laid: &mut TableBox, table: &engine::Table, next: &mut u32) {
    let texts_of = |rows: std::ops::Range<usize>| -> u32 {
        let cells = rows
            .filter_map(|r| table.rows.get(r))
            .flat_map(|r| &r.cells);
        let cells = cells.filter(|c| c.props.v_merge != engine::VMergeRole::Continue);
        cells.flat_map(|c| &c.blocks).map(texts_in).sum()
    };
    let mut behind = 0;
    for row in &mut laid.rows {
        let at = row.source_row as usize;
        *next += texts_of(behind..at);
        behind = at + 1;
        let source = table.rows.get(at).map_or(&[][..], |r| &r.cells);
        for (cell, source) in row.cells.iter_mut().zip(source) {
            if !matches!(cell.v_merge, engine::VMergeRole::Continue) {
                number_blocks(&mut cell.content, &source.blocks, next);
            }
        }
    }
    *next += texts_of(behind..table.rows.len());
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
    match doc.heading_number(p, hidden) {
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
        Story::Aside => None,
    };
    ParagraphSemantics {
        heading,
        title: heading
            .map(|_| outline_title(doc, hidden, p))
            .unwrap_or_default(),
        links: p
            .followed_links()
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
        bookmarks: Vec::new(),
        list: p.list_item.as_ref().map(|li| ListSemantics {
            level: li.ilvl,
            marker: hidden.marker(p).unwrap_or_default().to_string(),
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
                let name = crate::chart::chart_description(&o.kind, doc.charts.as_deref())
                    .or_else(|| o.external_picture())
                    .or(name);
                Some(ObjectSemantics {
                    at: o.at,
                    alt: descr.or(name),
                    decorative: o.is_decorative(),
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
        .map(|xml| format_docx::parts::bound_data::core_part(xml, &doc.settings.bound.changed))
        .and_then(|xml| format_docx::parts::core_props::parse_core_props_xml(&xml).ok())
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
