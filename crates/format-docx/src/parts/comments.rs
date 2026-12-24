//! `word/comments.xml` and `word/commentsExtended.xml`, read: who said what,
//! which comment is resolved and whose reply it is.
//!
//! A comment is held as plain text ([`CommentDef`]); its formatting stays in
//! the part it came with. A save changes that part in place
//! (`writer_comments.rs`) and reads it with the same [`scan`] first: what a
//! save changes is what differs from what the part READS as, nothing else.

use crate::error::DocxError;
use crate::parts::document::strip_utf8_bom;
use engine::CommentDef;
use engine::text_input::{LINE_BREAK, is_break};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::collections::{HashMap, HashSet};

/// A `<w:p>` of a comment, as its part has it.
#[derive(Debug, Default)]
pub(crate) struct SourceParagraph {
    /// Byte range of the element.
    pub start: usize,
    pub end: usize,
    pub para_id: Option<String>,
    /// What the comment's card shows of it.
    pub text: String,
    /// Something stands in it that the card does not show (a picture, a
    /// symbol, a formula), or it is the content of a table cell: it is
    /// emptied, never taken out.
    pub stays: bool,
}

/// A `<w:comment>`, as its part has it.
#[derive(Debug, Default)]
pub(crate) struct SourceComment {
    pub id: Option<u32>,
    pub author: String,
    pub date: String,
    /// Byte range of the element.
    pub start: usize,
    pub end: usize,
    pub paragraphs: Vec<SourceParagraph>,
}

impl SourceComment {
    /// The ids of its paragraphs, in order.
    pub fn para_ids(&self) -> impl DoubleEndedIterator<Item = &str> {
        let ids = self.paragraphs.iter();
        ids.filter_map(|p| p.para_id.as_deref())
    }
}

/// An attribute's value, its entities resolved.
fn value(e: &BytesStart, name: &[u8]) -> Option<String> {
    let mut attrs = e.attributes().flatten();
    let found = attrs.find(|a| a.key.as_ref() == name)?;
    Some(found.unescape_value().ok()?.into_owned())
}

/// The comments of a `word/comments.xml`, in its order.
pub(crate) fn scan(part: &[u8]) -> Result<Vec<SourceComment>, DocxError> {
    let xml = strip_utf8_bom(part);
    /* quick-xml does not count a BOM in its positions (issue #110). */
    let bom = part.len() - xml.len();
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut out: Vec<SourceComment> = Vec::new();
    let mut comment: Option<SourceComment> = None;
    let mut paragraph: Option<SourceParagraph> = None;
    /* How many open elements are around what is read, of the kinds that
    decide whether a text shows: cells, texts in a drawing (or the fallback of
    one), text that was deleted, properties, runs. */
    let (mut cells, mut inner, mut gone, mut props, mut runs) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut in_text = false;
    let mut prev = bom;
    loop {
        let event = reader.read_event_into(&mut buf)?;
        let pos = bom + reader.buffer_position() as usize;
        let (tag, empty) = match &event {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = tag {
            let name = e.name();
            let deeper = match name.as_ref() {
                b"w:tc" => Some(&mut cells),
                b"w:txbxContent" | b"mc:Fallback" => Some(&mut inner),
                b"w:del" | b"w:moveFrom" => Some(&mut gone),
                b"w:pPr" | b"w:rPr" => Some(&mut props),
                b"w:r" => Some(&mut runs),
                _ => None,
            };
            if let Some(depth) = deeper
                && !empty
            {
                *depth += 1;
            }
            /* A character of the text that has an element of its own. A
            comment has no pages and no columns: every break ends a line. */
            let character = match name.as_ref() {
                b"w:tab" => Some('\t'),
                b"w:br" | b"w:cr" => Some(LINE_BREAK),
                b"w:noBreakHyphen" => Some('\u{2011}'),
                b"w:softHyphen" => Some('\u{AD}'),
                _ => None,
            };
            if inner == 0
                && gone == 0
                && props == 0
                && runs > 0
                && let Some(p) = paragraph.as_mut()
            {
                p.text.extend(character);
            }
            match name.as_ref() {
                b"w:comment" => {
                    let c = SourceComment {
                        id: value(e, b"w:id").and_then(|v| v.trim().parse().ok()),
                        author: value(e, b"w:author").unwrap_or_default(),
                        date: value(e, b"w:date").unwrap_or_default(),
                        start: prev,
                        end: pos,
                        paragraphs: Vec::new(),
                    };
                    if empty {
                        out.push(c);
                    } else {
                        comment = Some(c);
                    }
                }
                b"w:p" if inner == 0 && paragraph.is_none() => {
                    let p = SourceParagraph {
                        start: prev,
                        end: pos,
                        para_id: value(e, b"w14:paraId"),
                        text: String::new(),
                        stays: cells > 0,
                    };
                    if !empty {
                        paragraph = Some(p);
                    } else if let Some(c) = comment.as_mut() {
                        c.paragraphs.push(p);
                    }
                }
                b"w:t" => in_text = !empty,
                b"w:drawing" | b"w:pict" | b"w:object" | b"w:sym" | b"m:oMath" => {
                    if let Some(p) = paragraph.as_mut() {
                        p.stays = true;
                    }
                }
                _ => {}
            }
        }
        match &event {
            Event::Text(t) if in_text && inner == 0 && gone == 0 => {
                /* A line feed in the markup is a space on the page. */
                let space = |c: char| {
                    if is_break(c) && c != LINE_BREAK {
                        ' '
                    } else {
                        c
                    }
                };
                if let Some(p) = paragraph.as_mut() {
                    p.text.extend(t.unescape()?.chars().map(space));
                }
            }
            Event::End(e) => match e.name().as_ref() {
                b"w:comment" => {
                    if let Some(mut c) = comment.take() {
                        c.end = pos;
                        out.push(c);
                    }
                }
                b"w:p" if inner == 0 => {
                    if let (Some(mut p), Some(c)) = (paragraph.take(), comment.as_mut()) {
                        p.end = pos;
                        c.paragraphs.push(p);
                    }
                }
                b"w:t" => in_text = false,
                b"w:tc" => cells = cells.saturating_sub(1),
                b"w:txbxContent" | b"mc:Fallback" => inner = inner.saturating_sub(1),
                b"w:del" | b"w:moveFrom" => gone = gone.saturating_sub(1),
                b"w:pPr" | b"w:rPr" => props = props.saturating_sub(1),
                b"w:r" => runs = runs.saturating_sub(1),
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        prev = pos;
        buf.clear();
    }
    Ok(out)
}

/// The comments of a document by id: `comments` as [`scan`] found them (of two
/// with one id the later one), `rows` those of its `commentsExtended.xml`.
pub(crate) fn definitions(
    comments: &[SourceComment],
    rows: &[ExtendedRow],
) -> HashMap<u32, CommentDef> {
    let sides = sides(comments, rows);
    let mut out = HashMap::new();
    for c in comments {
        let Some(id) = c.id else { continue };
        let side = sides.get(&id);
        let def = CommentDef {
            author: c.author.clone(),
            date: c.date.clone(),
            paragraphs: c.paragraphs.iter().map(|p| p.text.clone()).collect(),
            resolved: side.is_some_and(|s| s.resolved),
            parent_id: side.and_then(|s| s.parent),
            edited: false,
            placed: false,
        };
        out.insert(id, def);
    }
    out
}

/// One `<w15:commentEx>` of `word/commentsExtended.xml` ([MS-DOCX] 2.5.3.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ExtendedRow {
    /// Byte range of its start tag.
    pub start: usize,
    pub end: usize,
    /// `w15:paraId`: the LAST paragraph of the comment it is about.
    pub para_id: String,
    /// `w15:done`: the comment is resolved.
    pub done: bool,
    /// `w15:paraIdParent`: the last paragraph of the comment it answers.
    pub parent: Option<String>,
}

/// The rows of a `word/commentsExtended.xml`; one that names no paragraph is
/// none.
pub(crate) fn extended_rows(part: &[u8]) -> Result<Vec<ExtendedRow>, DocxError> {
    let xml = strip_utf8_bom(part);
    let bom = part.len() - xml.len();
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut prev = bom;
    loop {
        let event = reader.read_event_into(&mut buf)?;
        let pos = bom + reader.buffer_position() as usize;
        match &event {
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w15:commentEx" => {
                if let Some(para_id) = value(e, b"w15:paraId") {
                    let done = value(e, b"w15:done");
                    out.push(ExtendedRow {
                        start: prev,
                        end: pos,
                        para_id,
                        done: matches!(done.as_deref(), Some("1" | "true" | "on")),
                        parent: value(e, b"w15:paraIdParent"),
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
        prev = pos;
        buf.clear();
    }
    Ok(out)
}

/// What `commentsExtended.xml` says of a comment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Side {
    /// Its row, by position.
    pub row: usize,
    pub resolved: bool,
    pub parent: Option<u32>,
}

/// Which row is whose. A row names the last paragraph of its comment; a file
/// that names another one of them means the same comment (issue #1141), and
/// where several do the one nearest to the end counts. A parent no comment has
/// is none, and one that leads back to its own reply neither.
pub(crate) fn sides(comments: &[SourceComment], rows: &[ExtendedRow]) -> HashMap<u32, Side> {
    let numbered = || comments.iter().filter_map(|c| Some((c.id?, c)));
    let mut of_paragraph: HashMap<&str, u32> = HashMap::new();
    for (id, c) in numbered() {
        of_paragraph.extend(c.para_ids().map(|p| (p, id)));
    }
    let by_id: HashMap<&str, usize> = (rows.iter().enumerate())
        .map(|(i, r)| (r.para_id.as_str(), i))
        .collect();
    let mut out: HashMap<u32, Side> = HashMap::new();
    for (id, c) in numbered() {
        let mut named = c.para_ids().rev().filter_map(|p| by_id.get(p));
        let Some(&row) = named.next() else { continue };
        let parent = rows[row].parent.as_deref();
        let side = Side {
            row,
            resolved: rows[row].done,
            parent: parent.and_then(|p| of_paragraph.get(p).copied()),
        };
        out.insert(id, side);
    }
    /* A chain of answers that never ends is cut where it closes. */
    let mut settled: HashSet<u32> = HashSet::new();
    for (id, _) in numbered() {
        let mut chain: HashSet<u32> = HashSet::new();
        let mut at = Some(id);
        while let Some(id) = at.filter(|id| !settled.contains(id)) {
            if !chain.insert(id) {
                if let Some(side) = out.get_mut(&id) {
                    side.parent = None;
                }
                break;
            }
            at = out.get(&id).and_then(|side| side.parent);
        }
        settled.extend(chain);
    }
    out
}
