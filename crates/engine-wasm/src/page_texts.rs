//! Issue #1317 — what a page says of itself that only the pages around it
//! tell: the chapter it is in (`STYLEREF` in a header or a footer), its section
//! and how many pages that has, and the number of its chapter in front of its
//! own (issue #1194: `2-14`).
//!
//! The pages are finished then, so each of them is told ([`Asked::texts_of`]).
//! One that is the last layout's has its headers laid out again only where they
//! say something else now: a letter in the text costs its own page, a letter in
//! a heading the headers of its chapter. The body does not move for a longer
//! title, as for a longer page number (`reshape_band_fields`).

use super::*;
use engine::PageTexts;
use engine::style_ref::{StyledText, StyledTexts};
use std::rc::Rc;

/// The page fields that stand somewhere.
#[derive(Clone, Copy, Default)]
struct Fields {
    /// `NUMPAGES`
    total: bool,
    /// `PAGE`
    page: bool,
    /// `SECTION` or `SECTIONPAGES`, and whether one of them counts pages.
    section: bool,
    section_pages: bool,
}

impl Fields {
    /// Those in `blocks`, `boxes` text boxes deep: what is laid out.
    fn read<'a>(&mut self, blocks: impl IntoIterator<Item = &'a engine::Block>, boxes: u32) {
        for block in blocks {
            match block {
                engine::Block::Paragraph(p) => self.read_paragraph(p, boxes),
                engine::Block::Table(t) => {
                    for p in flatten_table_paragraphs(t) {
                        self.read_paragraph(p, boxes);
                    }
                }
            }
        }
    }

    fn read_paragraph(&mut self, p: &engine::Paragraph, boxes: u32) {
        for (_, field) in p.self_updating_fields() {
            match field.keyword().as_str() {
                "NUMPAGES" => self.total = true,
                "PAGE" => self.page = true,
                "SECTION" => self.section = true,
                "SECTIONPAGES" => (self.section, self.section_pages) = (true, true),
                _ => {}
            }
        }
        if boxes > 0 {
            for story in p.inline_objects.iter().flat_map(|io| io.stories()) {
                self.read(&story.body, boxes - 1);
            }
        }
    }
}

/// What the fields of a document ask of its finished pages.
#[derive(Clone, Default)]
pub(super) struct Asked {
    /// How many pages the document has: with one more, every page may say
    /// something else.
    pub(super) total: bool,
    /// How many a section has.
    section_pages: bool,
    /// Which section it is, or how long: anywhere, and in the text or a note.
    section: bool,
    section_in_text: bool,
    /// The text or a note says which page it is on.
    page_in_text: bool,
    titles: Option<Rc<StyledTexts>>,
}

impl Asked {
    /// `last` is what a document asks that differs from `doc` in its blocks
    /// alone ([`incremental_layout::same_rules`]).
    pub(super) fn of(
        doc: &DocumentTree,
        sections: &[engine::Section],
        last: Option<(&DocumentTree, &Self)>,
    ) -> Self {
        let mut text = Fields::default();
        text.read(&doc.blocks, MAX_TEXT_BOX_LAYOUT_DEPTH);
        for notes in [&doc.footnote_stories, &doc.endnote_stories] {
            for note in notes.values() {
                text.read(&note.body, MAX_TEXT_BOX_LAYOUT_DEPTH);
            }
        }
        let mut bands = Fields::default();
        doc.for_each_referenced_story(&mut |_, _, blocks| {
            bands.read(blocks, MAX_TEXT_BOX_LAYOUT_DEPTH);
        });
        let last = last.and_then(|(then, last)| Some((then, last.titles.as_ref()?)));
        let titles = match last {
            Some((then, titles)) => {
                let ends = then.blocks.common_ends(&doc.blocks);
                titles.of_changed(doc, sections, then.blocks.len(), ends)
            }
            None => StyledTexts::of_pages(doc, sections),
        };
        Self {
            total: text.total || bands.total,
            section_pages: text.section_pages || bands.section_pages,
            section: text.section || bands.section,
            section_in_text: text.section,
            page_in_text: text.page,
            titles: titles.map(Rc::new),
        }
    }

    /// Whether the pages on screen cannot be told without all others.
    pub(super) fn needs_every_page(&self) -> bool {
        self.total || self.section_pages
    }

    /// Whether the text of a page that says `now` and said `then` may have
    /// other lines.
    pub(super) fn moves_text(&self, then: &PageTexts, now: &PageTexts) -> bool {
        (self.section_in_text && then.section != now.section)
            || (self.page_in_text && then.chapter != now.chapter)
    }

    /// What each of `pages` says; nothing at all when nothing is asked.
    pub(super) fn texts_of(
        &self,
        doc: &DocumentTree,
        sections: &[engine::Section],
        pages: &[PageBox],
        paths: &[Vec<EngineBlockPath>],
    ) -> Vec<PageTexts> {
        if !self.section && self.titles.is_none() {
            return Vec::new();
        }
        let blocks: Vec<Blocks> = (0..pages.len())
            .map(|p| {
                let own = paths.get(p)?;
                Some((
                    own.first()?.top_block_index(),
                    own.last()?.top_block_index(),
                ))
            })
            .collect();
        let mut out = vec![PageTexts::default(); pages.len()];
        let of = sections_of(sections, &blocks);
        if self.section {
            for (text, &section) in out.iter_mut().zip(&of) {
                let pages = of.iter().filter(|&&s| s == section).count();
                text.section = Some((section as u32 + 1, pages as u32));
            }
        }
        let Some(titles) = &self.titles else {
            return out;
        };
        for (level, headings) in titles.chapters() {
            let placed = placed_on(doc, headings, pages, paths, &blocks);
            let mut in_front = None;
            for ((text, section), placed) in out.iter_mut().zip(&of).zip(placed) {
                let at = placed.map(|(first, _)| first).or(in_front);
                in_front = placed.map(|(_, last)| last).or(in_front);
                let counted = sections.get(*section).and_then(|s| s.page_num.chapter);
                if let Some(chapter) = counted.filter(|c| c.level == level) {
                    let number = at.and_then(|i| headings[i].number());
                    let sign = chapter.separator.sign();
                    text.chapter = number.map(|n| format!("{n}{sign}").into());
                }
            }
        }
        let mut on: Vec<(&str, Vec<Placed>)> = Vec::new();
        for code in titles.codes() {
            let texts = titles.texts(code);
            if !on.iter().any(|(style, _)| *style == code.style) {
                let placed = placed_on(doc, texts, pages, paths, &blocks);
                on.push((&code.style, placed));
            }
            let Some((_, placed)) = on.iter().find(|(style, _)| *style == code.style) else {
                continue;
            };
            /* Nothing on a page and nothing in front of it: the first one
            stands behind it. */
            let mut in_front = (!texts.is_empty()).then_some(0);
            let mut said: Option<(Option<usize>, Arc<str>)> = None;
            for (text, placed) in out.iter_mut().zip(placed) {
                let here = placed.map(|(first, last)| if code.last { last } else { first });
                let at = here.or(in_front);
                let value = match said.take() {
                    Some((then, value)) if then == at => value,
                    _ => titles.value(code, at, doc),
                };
                text.styled.push((Arc::clone(code), Arc::clone(&value)));
                said = Some((at, value));
                in_front = placed.map(|(_, last)| last).or(in_front);
            }
        }
        out
    }
}

/// The first and the last block of the body on a page.
type Blocks = Option<(u32, u32)>;

/// The first and the last text of a style on a page.
type Placed = Option<(usize, usize)>;

/// The section each page is in: that of the first text on it. An empty side
/// of a sheet, and a page of notes alone, go with the page in front.
fn sections_of(sections: &[engine::Section], blocks: &[Blocks]) -> Vec<usize> {
    let mut at = 0;
    let of = |blocks: &Blocks| {
        if let Some((first, _)) = blocks {
            let behind = sections.partition_point(|s| s.end_block <= *first);
            at = behind.min(sections.len().saturating_sub(1));
        }
        at
    };
    blocks.iter().map(of).collect()
}

/// Where `texts`, in the order of the document, stand.
fn placed_on(
    doc: &DocumentTree,
    texts: &[StyledText],
    pages: &[PageBox],
    paths: &[Vec<EngineBlockPath>],
    blocks: &[Blocks],
) -> Vec<Placed> {
    let mut on: Vec<Placed> = vec![None; pages.len()];
    let mut put = |page: usize, text: usize| {
        let (first, last) = on[page].get_or_insert((text, text));
        *first = text.min(*first);
        *last = text.max(*last);
    };
    let (mut page, mut next) = (0, 0);
    while let Some(text) = texts.get(next) {
        let block = text.path.top_block_index();
        let own = texts[next..].partition_point(|t| t.path.top_block_index() <= block);
        let own = next..next + own;
        while page < pages.len() && blocks[page].is_none_or(|(_, last)| last < block) {
            page += 1;
        }
        let ends = |p: &usize| blocks[*p].is_some_and(|(first, _)| first > block);
        let end = (page..pages.len()).find(ends).unwrap_or(pages.len());
        let holds: Vec<usize> = (page..end).filter(|p| blocks[*p].is_some()).collect();
        match holds.as_slice() {
            /* Not laid out yet. */
            [] => {}
            [whole] => own.clone().for_each(|text| put(*whole, text)),
            several => {
                let Some(source) = doc.blocks.get(block as usize) else {
                    break;
                };
                for &p in several {
                    let parts = pages[p].blocks.iter().zip(&paths[p]);
                    for (shown, path) in parts.filter(|(_, at)| at.top_block_index() == block) {
                        let mut part =
                            |at: &EngineBlockPath,
                             source: &engine::Paragraph,
                             shown: &ParagraphBox| {
                                let own = &texts[own.clone()];
                                let from =
                                    own.partition_point(|t| t.path.cmp_doc_order(at).is_lt());
                                let here = field_layout::shown_bytes(shown, source);
                                let own = own[from..].iter().zip(next + from..);
                                for (text, i) in own.take_while(|(t, _)| t.path == *at) {
                                    if text.part.is_none_or(|(start, _)| here.contains(&start)) {
                                        put(p, i);
                                    }
                                }
                            };
                        field_layout::for_each_placed_paragraph(shown, source, path, &mut part);
                    }
                }
            }
        }
        next = own.end;
    }
    on
}

#[cfg(test)]
#[path = "chapter_page_tests.rs"]
mod chapter_tests;
#[cfg(test)]
#[path = "page_texts_tests.rs"]
mod tests;
