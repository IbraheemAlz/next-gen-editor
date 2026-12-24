//! The stories beside the main text ([MS-DOC] 2.3): the headers and footers
//! of each section (2.3.3, 2.8.22 `Plcfhdd`), the notes and the comments
//! (2.3.2, 2.3.5, 2.3.4), each read by the same walk as the main text and
//! put where the `.docx` reader puts it.

use std::collections::HashMap;
use std::ops::Range;

use engine::numbering::resolve_story_markers;
use engine::{
    Block, BlockPath, CommentDef, CommentRange, DateLanguage, DocumentTree, HeaderFooterRefs,
    LogicalPos, NoteKind, NoteStory, NoteType, Paragraph, PathStep, SectionProps,
};

use crate::error::DocError;
use crate::fib::{Fib, pair};
use crate::plc::Plc;
use crate::reader::{ParaOut, Part, Walk};
use crate::report::LegacyContent;
use crate::table::{MAX_TABLE_DEPTH, assemble};

/// The stories in front of the first section's headers: what stands between
/// the text and its notes, three for each kind of note.
const NOTE_SEPARATORS: usize = 6;
/// The stories of one section.
const PER_SECTION: usize = 6;

impl Walk<'_> {
    /// The paragraphs of a story as the blocks of a container: tables
    /// assembled, a paragraph last, everything formatted by the styles, the
    /// lists counted.
    pub(crate) fn blocks(&mut self, paragraphs: Vec<ParaOut>) -> Vec<Block> {
        let assembled = assemble(paragraphs);
        self.report.add(LegacyContent::Tables, assembled.flattened);
        self.report
            .add(LegacyContent::TrackedChanges, assembled.changed);
        let mut blocks = assembled.blocks;
        if !matches!(blocks.last(), Some(Block::Paragraph(_))) {
            blocks.push(Block::Paragraph(Paragraph::default()));
        }
        self.styles().recompute_all(&mut blocks);
        resolve_story_markers(&mut blocks, self.lists(), |_| DateLanguage::default());
        blocks
    }

    /// The blocks of a text box. The mark that closes the text of a box is
    /// a paragraph of its own only when nothing else ends the text.
    pub(crate) fn box_blocks(&mut self, cps: Range<u32>) -> Result<Vec<Block>, DocError> {
        let mut paragraphs = self.story(cps, Part::TextBox)?;
        if let [.., before, last] = &paragraphs[..]
            && last.paragraph.text.is_empty()
            && before.mark.depth == 0
        {
            paragraphs.pop();
        }
        Ok(self.blocks(paragraphs))
    }

    /// The blocks of the story `cps`.
    fn story_blocks(&mut self, cps: Range<u32>, part: Part) -> Result<Vec<Block>, DocError> {
        let paragraphs = self.story(cps, part)?;
        Ok(self.blocks(paragraphs))
    }
}

/// The headers and footers of a document, by the relationship id a section
/// names them with.
#[derive(Default)]
pub(crate) struct Bands {
    headers: HashMap<String, Vec<Block>>,
    footers: HashMap<String, Vec<Block>>,
}

impl Bands {
    /// Read the stories of all `sections` and let each name its own. What a
    /// section has no story for it takes from the section before it, as in a
    /// `.docx`.
    pub(crate) fn read<'s>(
        walk: &mut Walk<'_>,
        table: &[u8],
        fib: &Fib,
        sections: impl Iterator<Item = &'s mut SectionProps>,
    ) -> Result<Bands, DocError> {
        let mut bands = Bands::default();
        let part = &fib.parts.headers;
        if part.is_empty() {
            return Ok(bands);
        }
        let Ok(plc) = Plc::read(table, fib.pair(pair::PLCF_HDD), 0) else {
            walk.report.add(LegacyContent::HeadersFooters, 1);
            return Ok(bands);
        };
        /* The last position only closes the part. */
        let stories = plc.len().saturating_sub(1);
        for (i, section) in sections.enumerate() {
            for k in 0..PER_SECTION {
                let story = NOTE_SEPARATORS + PER_SECTION * i + k;
                if story >= stories {
                    return Ok(bands);
                }
                let Some(cps) = plc.range(story).filter(|cps| !cps.is_empty()) else {
                    continue;
                };
                /* A story ends with a paragraph mark of its own that is
                none of the header's. */
                let at = |cp: u32| part.start.saturating_add(cp).min(part.end);
                let blocks = walk.story_blocks(at(cps.start)..at(cps.end - 1), Part::Header)?;
                let rid = bands.next_rid();
                let (refs, bodies) = match k {
                    2 | 3 | 5 => (&mut section.footer_refs, &mut bands.footers),
                    _ => (&mut section.header_refs, &mut bands.headers),
                };
                *slot(refs, k) = Some(rid.clone());
                bodies.insert(rid, blocks);
            }
        }
        Ok(bands)
    }

    /// An id like the ones the editor mints.
    fn next_rid(&self) -> String {
        format!("ngeHf{}", self.headers.len() + self.footers.len() + 1)
    }

    /// Put the stories into `document`, to be written with it.
    pub(crate) fn install(self, document: &mut DocumentTree) {
        document
            .hf_dirty
            .headers
            .extend(self.headers.keys().cloned());
        document
            .hf_dirty
            .footers
            .extend(self.footers.keys().cloned());
        document.headers = self.headers.into();
        document.footers = self.footers.into();
    }
}

/// Which pages story `k` of a section is for: even header, odd header, even
/// footer, odd footer, first header, first footer. The odd one is every
/// page's while the document does not tell odd and even pages apart.
fn slot(refs: &mut HeaderFooterRefs, k: usize) -> &mut Option<String> {
    match k {
        0 | 2 => &mut refs.even,
        1 | 3 => &mut refs.default,
        _ => &mut refs.first,
    }
}

/// Read the notes the main text refers to into `document`, and the comments
/// with the text they are about.
pub(crate) fn notes_and_comments(
    walk: &mut Walk<'_>,
    document: &mut DocumentTree,
) -> Result<(), DocError> {
    let anchors = walk.anchors();
    for i in std::mem::take(&mut walk.referred) {
        let note = &anchors.notes[i];
        let (stories, dirty) = match note.kind {
            NoteKind::Footnote => (
                &mut document.footnote_stories,
                &mut document.notes_dirty.footnotes,
            ),
            NoteKind::Endnote => (
                &mut document.endnote_stories,
                &mut document.notes_dirty.endnotes,
            ),
        };
        let id = note.id as i32;
        if stories.contains_key(&id) {
            continue;
        }
        let story = NoteStory {
            id,
            kind: note.kind,
            note_type: NoteType::Normal,
            body: walk.story_blocks(note.story.clone(), Part::Note(note.kind))?,
            source_xml: None,
            dirty: true,
        };
        stories.insert(id, story);
        *dirty = true;
    }
    for (id, comment) in anchors.comments.iter().enumerate() {
        let paragraphs = walk.story(comment.story.clone(), Part::Comment)?;
        let paragraphs = paragraphs
            .into_iter()
            .map(|p| Block::Paragraph(p.paragraph));
        let mut said = DocumentTree::from_blocks(paragraphs);
        /* Plain text holds no changes: it is what their acceptance leaves. */
        if said.has_revisions() {
            said = said.resolve_all_revisions(true);
        }
        let texts = said.blocks.iter().filter_map(Block::as_paragraph);
        let def = CommentDef {
            author: comment.author.clone(),
            date: comment.date.clone(),
            paragraphs: texts.map(|p| plain(&p.text)).collect(),
            parent_id: comment.parent,
            ..CommentDef::default()
        };
        document.comment_defs.insert(id as u32, def);
    }
    Ok(())
}

/// A paragraph of a comment, which is one line of plain text.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|&c| c != '\u{FFFC}')
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect()
}

/// Take the ends of the commented ranges out of the paragraphs of the main
/// text, and answer with the ranges.
pub(crate) fn take_comment_ranges(blocks: &mut [Block]) -> Vec<CommentRange> {
    let mut ends = Vec::new();
    take_ends(blocks, &BlockPath::root(), 0, &mut ends);
    /* In document order; the first end of a comment starts its range, even
    where a merged table cell turned the two around. */
    let mut open: HashMap<u32, LogicalPos> = HashMap::new();
    let mut ranges = Vec::new();
    for (id, at) in ends {
        match open.remove(&id) {
            None => {
                open.insert(id, at);
            }
            Some(start) => ranges.push(CommentRange { id, start, end: at }),
        }
    }
    ranges
}

/// The ends of commented ranges in `blocks`, by comment.
fn take_ends(
    blocks: &mut [Block],
    container: &BlockPath,
    depth: u32,
    ends: &mut Vec<(u32, LogicalPos)>,
) {
    for (i, block) in blocks.iter_mut().enumerate() {
        let path = container.clone().push(PathStep::Block(i as u32));
        match block {
            Block::Paragraph(p) => {
                let Some(markup) = p.source_markup.as_mut() else {
                    continue;
                };
                let mut rest = Vec::with_capacity(markup.markers.len());
                for m in std::mem::take(&mut markup.markers) {
                    match &m.comment {
                        Some(anchor) => {
                            ends.push((anchor.id, LogicalPos::new(path.clone(), m.at)));
                        }
                        None => rest.push(m),
                    }
                }
                if rest.is_empty() {
                    p.source_markup = None;
                } else {
                    markup.markers = rest;
                }
            }
            Block::Table(t) if depth <= MAX_TABLE_DEPTH => {
                for (row, r) in t.rows.iter_mut().enumerate() {
                    for (col, cell) in r.cells.iter_mut().enumerate() {
                        let step = PathStep::Cell {
                            row: row as u32,
                            col: col as u32,
                        };
                        let cell_path = path.clone().push(step);
                        take_ends(&mut cell.blocks, &cell_path, depth + 1, ends);
                    }
                }
            }
            _ => {}
        }
    }
}
