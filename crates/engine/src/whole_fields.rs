//! Issue #1177 — a field over several paragraphs is whole, or it is text.
//!
//! Its ends stand in different paragraphs, so an edit can take one of them and
//! leave the other. In a file everything behind a `begin` without an `end` is
//! the result of that field, and the next update there replaces it: the
//! user's text. [`DocumentTree::with_whole_fields`] is the one rule, and every
//! edit goes through it on its way to the undo stack: what is left of a field
//! that lost an end is text, with the links and page numbers in it. A field of
//! which only the two ends are left goes too: nobody sees it, and the next
//! update would bring its text back (issue #1002).
//!
//! An end is one the model reads ([`FieldSpan`]) or a run of field characters
//! that only travels along as markup: those of a field over several paragraphs
//! of a table cell. What was half before the edit stays as it is: a file may
//! hold a lone field character.

use std::collections::HashMap;

use crate::content_control::Head;
use crate::control_split::ControlCut;
use crate::nesting::for_each_paragraph_nested;
use crate::{
    Block, BlockPath, DocumentTree, Field, FieldInstruction, FieldSpan, InlineKind,
    MAX_TABLE_NESTING, Paragraph, SourceMarker, StoryRef, Vector, mutate_paragraph_in_top,
    mutate_paragraph_in_vec,
};

/// What a piece of a field is to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Begin,
    /// Its code, and the character that ends the code.
    Code,
    End,
}

/// Where a paragraph holds a piece: among its fields, or its markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Field(usize),
    Marker(usize),
}

/// A piece of a field over several paragraphs.
struct Piece<'a> {
    at: u32,
    place: Place,
    /// More than one where one run holds several characters.
    parts: Vec<Part>,
    /// The code, or the markup.
    says: &'a [u8],
}

/// The pieces `p` holds, in document order.
fn pieces(p: &Paragraph) -> Vec<Piece<'_>> {
    let ends = p.fields.iter().enumerate().filter_map(|(i, f)| {
        let parts = match f.span? {
            FieldSpan::Head => vec![Part::Begin, Part::Code],
            FieldSpan::Tail => vec![Part::End],
        };
        Some(Piece {
            at: f.place()?,
            place: Place::Field(i),
            parts,
            says: f.instruction.as_bytes(),
        })
    });
    let markup = p.source_markup.as_deref();
    let markup = markup.filter(|m| m.offsets_valid(p.text.len()));
    let markers = markup.map_or(&[][..], |m| &m.markers);
    let runs = markers.iter().enumerate().filter_map(|(i, m)| {
        let parts = parts_of(m);
        (!parts.is_empty()).then_some(Piece {
            at: m.at,
            place: Place::Marker(i),
            parts,
            says: &m.xml,
        })
    });
    let mut out: Vec<Piece<'_>> = ends.chain(runs).collect();
    crate::sort::by_key(&mut out, |piece| piece.at);
    out
}

/// The field characters and codes in the markup of `marker`.
fn parts_of(marker: &SourceMarker) -> Vec<Part> {
    let has = |name: &[u8]| marker.xml.windows(name.len()).any(|at| at == name);
    if !(has(b"fldChar") || has(b"nstrText")) {
        return Vec::new();
    }
    let markup = Head::of_field(&marker.xml);
    let part = |i: usize| match markup.name(i) {
        b"instrText" | b"delInstrText" => Some(Part::Code),
        b"fldChar" => match markup.attr(i, b"fldCharType")?.trim() {
            "begin" => Some(Part::Begin),
            "separate" => Some(Part::Code),
            "end" => Some(Part::End),
            _ => None,
        },
        _ => None,
    };
    (0..markup.nodes.len()).filter_map(part).collect()
}

/// What the runs of `marker` say of the code of a field.
fn code_in(marker: &SourceMarker) -> String {
    let markup = Head::of_field(&marker.xml);
    let texts = (0..markup.nodes.len()).filter(|i| markup.name(*i) == b"instrText");
    texts.map(|i| markup.text(i)).collect()
}

/// Issue #1147 — the first and the last paragraph of every table of contents
/// among `blocks` whose ends are markup still, as those of a table cell are
/// when a file is read. Two that share a paragraph count as one.
pub fn tocs_in_markup(blocks: &[Block]) -> Vec<(usize, usize)> {
    /* Of every field that has begun: where, and its code so far. */
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (b, block) in blocks.iter().enumerate() {
        let Some(p) = block.as_paragraph() else {
            /* No table stands in the result of one. */
            open.clear();
            continue;
        };
        for marker in p.source_markup.iter().flat_map(|m| &m.markers) {
            let parts = parts_of(marker);
            for part in &parts {
                match part {
                    Part::Begin => open.push((b, String::new())),
                    Part::Code => {}
                    Part::End => {
                        let Some((mut first, code)) = open.pop() else {
                            continue;
                        };
                        if first == b || FieldInstruction::parse(&code).keyword != "TOC" {
                            continue;
                        }
                        while let Some(&(from, to)) = found.last()
                            && to >= first
                        {
                            first = first.min(from);
                            found.pop();
                        }
                        found.push((first, b));
                    }
                }
            }
            if parts.contains(&Part::Code)
                && let Some((_, code)) = open.last_mut()
            {
                code.push_str(&code_in(marker));
            }
        }
    }
    found
}

/// What is left of the field a piece belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Left {
    /// One end, or a piece no field has.
    Half,
    /// Its two ends, with nothing between them. The piece that begins it.
    Ends(usize),
    Whole,
}

/// A piece where it stands.
struct Found<'a> {
    story: usize,
    path: BlockPath,
    piece: Piece<'a>,
    left: Left,
}

impl Found<'_> {
    /// Two pieces with one key say the same.
    fn key(&self) -> (&[Part], &[u8]) {
        (&self.piece.parts, self.piece.says)
    }
}

/// The pieces in the paragraphs of `stories`, in document order.
fn find<'a>(stories: impl IntoIterator<Item = Vec<&'a Block>>) -> Vec<Found<'a>> {
    let mut all: Vec<Found<'a>> = Vec::new();
    for (story, blocks) in stories.into_iter().enumerate() {
        let first = all.len();
        for_each_paragraph_nested(blocks, &mut |path, p| {
            all.extend(pieces(p).into_iter().map(|piece| Found {
                story,
                path: path.clone(),
                piece,
                left: Left::Half,
            }));
        });
        let mut open: Vec<Vec<usize>> = Vec::new();
        for n in first..all.len() {
            for part in all[n].piece.parts.clone() {
                match part {
                    Part::Begin => open.push(vec![n]),
                    Part::Code => open.iter_mut().rev().take(1).for_each(|f| f.push(n)),
                    Part::End => {
                        let Some(field) = open.pop() else {
                            continue;
                        };
                        let place = |k: usize| (&all[k].path, all[k].piece.at);
                        let left = match place(field[0]) == place(n) {
                            true => Left::Ends(field[0]),
                            false => Left::Whole,
                        };
                        for k in field.into_iter().chain([n]) {
                            all[k].left = all[k].left.max(left);
                        }
                    }
                }
            }
        }
    }
    all
}

/// The parts in `blocks`, in document order. `None` stands for all else: the
/// text between two pieces, the end of a paragraph, the edge of a text box.
fn outline<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<Option<Part>> {
    fn add(block: &Block, tables: u32, out: &mut Vec<Option<Part>>) {
        let p = match block {
            Block::Paragraph(p) => p,
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|row| &row.cells);
                let inside = cells.flat_map(|cell| &cell.blocks);
                if tables < MAX_TABLE_NESTING {
                    inside.for_each(|block| add(block, tables + 1, out));
                }
                return;
            }
        };
        let mut place = None;
        for piece in pieces(p) {
            if place != Some(piece.at) {
                out.push(None);
            }
            place = Some(piece.at);
            out.extend(piece.parts.into_iter().map(Some));
        }
        for object in &p.inline_objects {
            if let InlineKind::TextBox { story, .. } = &object.kind {
                let inside = outline(&story.body);
                if !inside.is_empty() {
                    out.extend(inside);
                    out.push(None);
                }
            }
        }
    }
    let mut out = Vec::new();
    blocks.into_iter().for_each(|block| add(block, 0, &mut out));
    out
}

/// Whether the edit that made `now` of `before` took, brought or emptied one
/// of these fields. Only the parts and the blocks that differ are read: a key
/// comes by here.
fn reaches_a_field(before: &DocumentTree, now: &DocumentTree) -> bool {
    let differ = |was: Option<&Vec<Block>>, now: &Vec<Block>| {
        outline(was.map_or(&[][..], Vec::as_slice)) != outline(now)
    };
    let body = || {
        let (is, was) = now.blocks.changed_since(&before.blocks);
        let was = before.blocks.iter_from(was.start).take(was.len());
        outline(was) != outline(now.blocks.iter_from(is.start).take(is.len()))
    };
    let bands = [
        (&before.headers, &now.headers),
        (&before.footers, &now.footers),
    ];
    let notes = [
        (&before.footnote_stories, &now.footnote_stories),
        (&before.endnote_stories, &now.endnote_stories),
    ];
    bands.iter().any(|(was, now)| {
        let mut written = now.written_since(was);
        written.any(|(_, was, now)| differ(was, now))
    }) || notes.iter().any(|(was, now)| {
        let mut written = now.written_since(was);
        written.any(|(_, was, now)| differ(was.map(|note| &note.body), &now.body))
    }) || body()
}

/// A piece that goes: its story, its paragraph and its place there.
pub(crate) type Gone = (usize, BlockPath, Place);

/// `p` without the pieces `gone`.
fn without(p: &mut Paragraph, gone: &[Gone]) {
    let gone = |place: Place| gone.iter().any(|(_, _, piece)| *piece == place);
    let mut fields = (0..).map(Place::Field);
    p.fields.retain(|_| !fields.next().is_some_and(gone));
    if let Some(markup) = p.source_markup.as_deref_mut() {
        let mut markers = (0..).map(Place::Marker);
        markup.markers.retain(|_| !markers.next().is_some_and(gone));
    }
}

/// `blocks`, one story, without the pieces `gone`, which are in document order.
fn take_out(blocks: &mut Vec<Block>, gone: &[Gone]) {
    for here in gone.chunk_by(|a, b| a.1 == b.1) {
        mutate_paragraph_in_vec(blocks, &here[0].1.steps, |p| without(p, here));
    }
}

/// `blocks`, cut out of a story: a field of which they hold one end is text.
pub(crate) fn drop_halves(blocks: &mut Vec<Block>) {
    let found = find([blocks.iter().collect()]).into_iter();
    let half = found.filter(|piece| piece.left == Left::Half);
    let half: Vec<Gone> = half.map(|f| (f.story, f.path, f.piece.place)).collect();
    take_out(blocks, &half);
}

/// [`take_out`] of a body, in place: every other block stays the one it was.
pub(crate) fn take_out_of_body(blocks: &mut Vector<Block>, gone: &[Gone]) {
    for here in gone.chunk_by(|a, b| a.1 == b.1) {
        mutate_paragraph_in_top(blocks, &here[0].1, |p| without(p, here));
    }
}

/// The pieces of `p`, the paragraph at `path`, inside a gap a decided change
/// leaves over several paragraphs. `cuts` are the stretches of its text that
/// go, `marks` whether the marks in front of the paragraph and behind its text
/// do. As in a plain deletion, a piece right at the edge stays
/// ([`beside_gap`]), and so does one in a gap within the paragraph
/// ([`Paragraph::delete_text`]).
pub(crate) fn pieces_inside(
    path: &BlockPath,
    p: &Paragraph,
    cuts: &[(u32, u32)],
    marks: (bool, bool),
) -> Vec<Gone> {
    let goes = |at: u32| {
        let gap = cuts.iter().find(|(from, to)| (*from..=*to).contains(&at));
        let (from, to) = *gap.unwrap_or(&(at, at));
        let front = from == 0 && marks.0;
        let back = to as usize == p.text.len() && marks.1;
        match (front, back) {
            (true, true) => true,
            (true, false) => at < to,
            (false, true) => from < at,
            (false, false) => false,
        }
    };
    let inside = pieces(p).into_iter().filter(|piece| goes(piece.at));
    inside.map(|piece| (0, path.clone(), piece.place)).collect()
}

/// What is left beside a gap from a byte of one paragraph to a byte of a later
/// one. An end of a field right at the edge is not in the gap, as in
/// [`Paragraph::delete_text`]: a list loses its first or its last entries and
/// stays a list. [`Paragraph::split_at`] cuts between the ends at the edge; the
/// markup there is in the half that is left ([`ControlCut`]).
pub(crate) fn beside_gap(
    (first, from): (&Paragraph, u32),
    (last, to): (&Paragraph, u32),
) -> (Paragraph, Paragraph) {
    let (mut head, behind) = first.split_controls_too(from, ControlCut::Closed);
    let (before, mut tail) = last.split_controls_too(to, ControlCut::Rest);
    let (from, to) = (head.text.len() as u32, before.text.len() as u32);

    let ends = |p: &Paragraph, at: u32, place: u32| -> Vec<Field> {
        let here = p.fields.iter().filter(|f| f.place() == Some(at));
        here.map(|f| f.clone().moved_to(place)).collect()
    };
    head.fields.extend(ends(&behind, 0, from));
    tail.fields.splice(0..0, ends(&before, to, 0));
    (head, tail)
}

impl DocumentTree {
    /// This tree, an edit of `before`: a field over several paragraphs that
    /// lost one of its ends, or all between them, is text from now on (module
    /// docs), in every story.
    pub fn with_whole_fields(self, before: &DocumentTree) -> DocumentTree {
        if !reaches_a_field(before, &self) {
            return self;
        }
        let was = find(before.stories().into_iter().map(|(_, blocks)| blocks));
        let now = find(self.stories().into_iter().map(|(_, blocks)| blocks));
        /* The pieces in front of the edit and behind it are the old ones. */
        let same = |(a, b): &(&Found<'_>, &Found<'_>)| a.key() == b.key();
        let front = was.iter().zip(&now).take_while(same).count();
        let back = was.iter().rev().zip(now.iter().rev());
        let back = back.take(was.len().min(now.len()) - front);
        let back = back.take_while(same).count();
        let old = |n: usize| {
            let behind = n + back >= now.len();
            let was = match n < front {
                true => was.get(n),
                false => behind.then(|| &was[n + was.len() - now.len()]),
            };
            was.map(|piece| piece.left)
        };
        /* A list that was empty until review mode filled it is that again. */
        let was_empty = |n: usize| {
            let piece = match n < front {
                true => was.get(n),
                false => (n + back >= now.len()).then(|| &was[n + was.len() - now.len()]),
            };
            piece.is_some_and(|f| match (f.story, f.piece.place) {
                (0, Place::Field(i)) => before.toc_came_empty(&f.path, i),
                _ => false,
            })
        };
        let mut known: HashMap<(&[Part], &[u8]), usize> = HashMap::new();
        for piece in &was[front..was.len() - back] {
            if piece.left == Left::Half {
                *known.entry(piece.key()).or_default() += 1;
            }
        }
        let mut gone: Vec<Gone> = Vec::new();
        for (n, piece) in now.iter().enumerate() {
            let stays = match (piece.left, old(n)) {
                (Left::Whole, _) => true,
                (Left::Ends(begin), _) => old(begin) != Some(Left::Whole) || was_empty(begin),
                (Left::Half, Some(left)) => left == Left::Half,
                (Left::Half, None) => known.get_mut(&piece.key()).is_some_and(|n| {
                    let known = *n > 0;
                    *n -= usize::from(known);
                    known
                }),
            };
            if !stays {
                gone.push((piece.story, piece.path.clone(), piece.piece.place));
            }
        }
        drop(now);

        let stories: Vec<StoryRef> = self.story_refs();
        let mut doc = self;
        /* A text box before the paragraph that holds it. */
        for gone in gone.chunk_by(|a, b| a.0 == b.0).rev() {
            let at = &stories[gone[0].0];
            if at.is_body() {
                take_out_of_body(&mut doc.blocks, gone);
            } else if let Some(mut blocks) = doc.story_blocks(at) {
                take_out(&mut blocks, gone);
                doc = doc.with_story_blocks(at, blocks).unwrap_or(doc);
            }
        }
        doc
    }
}

#[cfg(test)]
#[path = "whole_fields_tests.rs"]
mod tests;
