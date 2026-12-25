//! Issue #1452 — the paragraph behind a table that is the last thing in a story
//! or in a cell.
//!
//! What Word writes ends the body, a header, a footer, a note, a text box and a
//! cell with a paragraph. Other programs write files where one of them ends with a
//! table. Word puts an empty paragraph in the default style there when it opens
//! such a file: a line below the table to click into and to type in, and its height
//! on the page. So does the `.docx` reader
//! ([`DocumentTree::add_paragraphs_behind_tables`]).
//!
//! The file has no such paragraph, and that is what it is written as: its source
//! bytes are none ([`Paragraph::is_added`]). It is saved from the moment something
//! is typed into it or changed on it, like any paragraph whose bytes no longer say
//! what it is, so a save without an edit is the file as it was.

use crate::{Block, DocumentTree, InlineKind, Paragraph};

impl Paragraph {
    /// Whether the file has no such paragraph and nothing in it has changed. The
    /// writer leaves it out as long as it stands where it was added.
    pub fn is_added(&self) -> bool {
        !self.dirty && self.source_xml.as_deref().is_some_and(<[u8]>::is_empty)
    }
}

/// Whether `blocks` ends in a table, or a cell or a text box in it does.
fn is_open<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> bool {
    let mut last = None;
    let inside = blocks.into_iter().any(|block| {
        last = Some(block);
        open_inside(block)
    });
    inside || matches!(last, Some(Block::Table(_)))
}

fn open_inside(block: &Block) -> bool {
    match block {
        Block::Paragraph(p) => p.inline_objects.iter().any(|object| match &object.kind {
            InlineKind::TextBox { story, .. } => is_open(&story.body),
            _ => false,
        }),
        Block::Table(t) => {
            let mut cells = t.rows.iter().flat_map(|row| &row.cells);
            cells.any(|cell| is_open(&cell.blocks))
        }
    }
}

/// `added` behind each table that ends a list of blocks, `blocks` itself and
/// those inside. As deep as the reader nests them (`nesting.rs`).
fn close(blocks: &mut Vec<Block>, added: &Block) {
    for block in blocks.iter_mut() {
        close_inside(block, added);
    }
    if let Some(Block::Table(_)) = blocks.last() {
        blocks.push(added.clone());
    }
}

fn close_inside(block: &mut Block, added: &Block) {
    match block {
        Block::Paragraph(p) => {
            for object in &mut p.inline_objects {
                if let InlineKind::TextBox { story, .. } = &mut object.kind {
                    close(&mut story.body, added);
                }
            }
        }
        Block::Table(t) => {
            for at in 0..t.rows.len() {
                let open = t.rows[at].cells.iter().any(|cell| is_open(&cell.blocks));
                let Some(row) = t.rows.get_mut(at).filter(|_| open) else {
                    continue;
                };
                for cell in &mut row.cells {
                    close(&mut cell.blocks, added);
                }
            }
        }
    }
}

impl DocumentTree {
    /// See the head of this module. For whoever has read a file, before anything
    /// is counted or laid out: every other door gives a table its paragraph.
    pub fn add_paragraphs_behind_tables(&mut self) {
        let beside_the_body = self.is_open_beside_the_body();
        if !beside_the_body && !is_open(self.blocks.iter()) {
            return;
        }
        let paragraph = Paragraph {
            source_xml: Some(Vec::new()),
            ..self.new_paragraph()
        };
        let counts = paragraph.list_item.is_some();
        let added = Block::Paragraph(paragraph);
        for at in 0..self.blocks.len() {
            let open = open_inside(&self.blocks[at]);
            if let Some(block) = self.blocks.get_mut(at).filter(|_| open) {
                close_inside(block, &added);
            }
        }
        if let Some(Block::Table(_)) = self.blocks.last() {
            self.blocks.push(added.clone());
        }
        if beside_the_body {
            let bands = self.headers.values_mut().chain(self.footers.values_mut());
            let notes = self.footnote_stories.values_mut();
            let notes = notes.chain(self.endnote_stories.values_mut());
            for story in bands.chain(notes.map(|note| &mut note.body)) {
                close(story, &added);
            }
        }
        if counts {
            self.restamp_lists();
        }
    }

    fn is_open_beside_the_body(&self) -> bool {
        let bands = self.headers.values().chain(self.footers.values());
        let notes = self.footnote_stories.values();
        let notes = notes.chain(self.endnote_stories.values());
        let mut stories = bands.chain(notes.map(|note| &note.body));
        stories.any(is_open)
    }
}
