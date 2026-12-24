//! The stories beside the main text of a [`DocSpec`], and what the table
//! stream attaches to places in the text: the notes, the headers and footers,
//! the comments, the text boxes, the bookmarks ([MS-DOC] 2.3, 2.8).

use std::ops::Range;

use super::{DocSpec, Para, sprm};

/// A footnote or an endnote.
#[derive(Debug, Clone)]
pub struct NoteSpec {
    /// The character of the main text that refers to it (0x02 with
    /// [`sprm::special`] for a numbered one).
    pub cp: u32,
    /// Its mark is a number, not text of the document's own.
    pub numbered: bool,
    pub paragraphs: Vec<Para>,
}

/// A comment. Its author is named in [`DocSpec::comment_authors`]; when it
/// was made and what it answers is written only by Word 2002 and later
/// ([`DocSpec::n_fib`]).
#[derive(Debug, Clone, Default)]
pub struct CommentSpec {
    /// The 0x05 of the main text it stands at.
    pub cp: u32,
    pub author: u16,
    /// The text it is about.
    pub about: Option<Range<u32>>,
    pub paragraphs: Vec<Para>,
    /// `ATRDPost10.dttm` (0: none).
    pub dttm: u32,
    /// `ATRDPost10.diatrdParent`: the comment it answers, counted from this
    /// one (0: none).
    pub parent: i32,
}

/// A bookmark over characters of the whole document.
#[derive(Debug, Clone)]
pub struct BookmarkSpec {
    pub name: String,
    pub cps: Range<u32>,
    /// `BKC`: the first and the last-but-one column when it covers columns
    /// of a table.
    pub columns: Option<(u8, u8)>,
}

/// The paragraphs of the whole document in the order of their characters,
/// and where the stories are.
pub(super) struct Laid {
    pub(super) paragraphs: Vec<Para>,
    /// The character counts of `FibRgLw97`, main text first.
    pub(super) ccp: [u32; 7],
    /// `PlcffndTxt`, `PlcfHdd`, `PlcfandTxt`, `PlcfendTxt`: positions only.
    pub(super) footnotes: Vec<u32>,
    pub(super) headers: Vec<u32>,
    pub(super) comments: Vec<u32>,
    pub(super) endnotes: Vec<u32>,
    /// The positions of `PlcftxbxTxt` and `PlcfHdrtxbxTxt`.
    pub(super) text_boxes: Vec<u32>,
    pub(super) header_text_boxes: Vec<u32>,
}

/// How many characters `paragraphs` take.
pub(super) fn cps_of(paragraphs: &[Para]) -> u32 {
    let runs = |p: &Para| -> usize { p.runs.iter().map(|r| r.text.encode_utf16().count()).sum() };
    paragraphs.iter().map(|p| runs(p) as u32 + 1).sum()
}

/// The stories `parts` one after another behind `all`, `guard` marks after
/// each that holds something; their positions with the end of the last one,
/// then of the mark that closes the part. A part without stories is empty.
fn part<'p>(
    all: &mut Vec<Para>,
    parts: impl ExactSizeIterator<Item = &'p Vec<Para>>,
    guard: usize,
) -> (Vec<u32>, u32) {
    if parts.len() == 0 {
        return (Vec::new(), 0);
    }
    let mut at = 0u32;
    let mut cps = vec![0u32];
    for story in parts {
        let guard = if story.is_empty() { 0 } else { guard };
        all.extend(story.iter().cloned());
        all.extend(std::iter::repeat_n(Para::plain(""), guard));
        at += cps_of(story) + guard as u32;
        cps.push(at);
    }
    all.push(Para::plain(""));
    cps.push(at + 1);
    (cps, at + 1)
}

/// Lay the stories of `spec` out behind its main text. A document with any
/// ends with one more paragraph mark (2.4.1 `PlcPcd`).
pub(super) fn lay(spec: &DocSpec) -> Laid {
    let mut all = spec.paragraphs.clone();
    let main = cps_of(&all);
    let (footnotes, c1) = part(&mut all, spec.footnotes.iter().map(|n| &n.paragraphs), 0);
    let (headers, c2) = part(&mut all, spec.headers.iter(), 1);
    let (comments, c3) = part(&mut all, spec.comments.iter().map(|c| &c.paragraphs), 0);
    let (endnotes, c4) = part(&mut all, spec.endnotes.iter().map(|n| &n.paragraphs), 0);
    let (text_boxes, c5) = part(&mut all, spec.text_boxes.iter(), 0);
    let (header_text_boxes, c6) = part(&mut all, spec.header_text_boxes.iter(), 0);
    let ccp = [main, c1, c2, c3, c4, c5, c6];
    if ccp[1..].iter().any(|&c| c > 0) {
        all.push(Para::plain(""));
    }
    Laid {
        paragraphs: all,
        ccp,
        footnotes,
        headers,
        comments,
        endnotes,
        text_boxes,
        header_text_boxes,
    }
}

/// A PLC (2.2.2): the positions, then the elements.
pub(super) fn plc(cps: &[u32], elements: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    let mut v: Vec<u8> = cps.iter().flat_map(|cp| cp.to_le_bytes()).collect();
    for e in elements {
        v.extend(e);
    }
    v
}

/// `PlcffndRef` / `PlcfendRef` (2.8.19, 2.8.16): an element of 0 for a note
/// whose mark is text, else its number.
pub(super) fn note_refs(notes: &[NoteSpec], end: u32) -> Vec<u8> {
    let cps: Vec<u32> = notes.iter().map(|n| n.cp).chain([end]).collect();
    let number = |(i, n): (usize, &NoteSpec)| if n.numbered { i as u16 + 1 } else { 0 };
    let numbers = notes.iter().enumerate().map(number);
    plc(&cps, numbers.map(|n| n.to_le_bytes().to_vec()))
}

/// `PlcfandRef` (2.8.7) with its `ATRDPre10`s (2.9.7).
pub(super) fn comment_refs(comments: &[CommentSpec], end: u32) -> Vec<u8> {
    let cps: Vec<u32> = comments.iter().map(|c| c.cp).chain([end]).collect();
    let atrd = |(i, c): (usize, &CommentSpec)| {
        let mut v = vec![0u8; 20];
        v.extend(c.author.to_le_bytes());
        v.extend([0; 4]);
        let tag = c.about.as_ref().map_or(-1, |_| i as i32);
        v.extend(tag.to_le_bytes());
        v
    };
    plc(&cps, comments.iter().enumerate().map(atrd))
}

/// `AtrdExtra` (2.9.5): an `ATRDPost10` (2.9.6) per comment.
pub(super) fn comment_extra(comments: &[CommentSpec]) -> Vec<u8> {
    let post = |c: &CommentSpec| {
        let mut v = c.dttm.to_le_bytes().to_vec();
        v.extend([0; 2]);
        v.extend(u32::from(c.parent != 0).to_le_bytes());
        v.extend(c.parent.to_le_bytes());
        v.extend([0; 4]);
        v
    };
    comments.iter().flat_map(post).collect()
}

/// `GrpXstAtnOwners`: the names one after another.
pub(super) fn authors(names: &[String]) -> Vec<u8> {
    let mut v = Vec::new();
    for name in names {
        xst(name, &mut v);
    }
    v
}

/// An `Xst` (2.9.353): the count of its UTF-16 units, then the units.
pub(super) fn xst(s: &str, out: &mut Vec<u8>) {
    out.extend((s.encode_utf16().count() as u16).to_le_bytes());
    out.extend(s.encode_utf16().flat_map(|u| u.to_le_bytes()));
}

/// An `STTB` of two-byte characters (2.2.4), each string with `extra` bytes.
pub(super) fn sttb(strings: &[(&str, Vec<u8>)], extra: u16) -> Vec<u8> {
    let mut v = 0xFFFFu16.to_le_bytes().to_vec();
    v.extend((strings.len() as u16).to_le_bytes());
    v.extend(extra.to_le_bytes());
    for (s, e) in strings {
        xst(s, &mut v);
        v.extend(e);
    }
    v
}

/// What a bookmark covers: its characters, and its columns if only some.
pub(super) type Covered = (Range<u32>, Option<(u8, u8)>);

/// `Plcfbkf` and `Plcfbkl` (2.8.10, 2.8.12) over `ranges`, both closed by
/// `end`.
pub(super) fn bookmark_places(ranges: &[Covered], end: u32) -> (Vec<u8>, Vec<u8>) {
    /* Both lists ascend, so a start names its end by index. */
    let mut starts: Vec<usize> = (0..ranges.len()).collect();
    starts.sort_by_key(|&i| ranges[i].0.start);
    assert!(
        starts.is_sorted(),
        "the bookmarks must be in the order of their starts"
    );
    let mut ends: Vec<usize> = (0..ranges.len()).collect();
    ends.sort_by_key(|&i| ranges[i].0.end);
    let first: Vec<u32> = ranges.iter().map(|r| r.0.start).chain([end]).collect();
    let last: Vec<u32> = ends.iter().map(|&i| ranges[i].0.end).chain([end]).collect();
    let fbkf = ranges.iter().enumerate().map(|(i, (_, columns))| {
        let ibkl = ends.iter().position(|&e| e == i).unwrap_or(0) as u16;
        let bkc = columns.map_or(0, |(a, b)| 0x8000 | u16::from(b) << 8 | u16::from(a));
        [ibkl.to_le_bytes(), bkc.to_le_bytes()].concat()
    });
    (plc(&first, fbkf), plc(&last, []))
}

/// `Plcfld` (2.8.25) of a part whose text is `units`: a `Fld` (2.9.88) per
/// field character. A field whose instruction is one of `locked` is.
pub(super) fn field_places(units: &[u16], locked: &[String]) -> Vec<u8> {
    let mut cps = Vec::new();
    let mut flds = Vec::new();
    /* The instructions of the open fields, and whether they are over. */
    let mut open: Vec<(Vec<u16>, bool)> = Vec::new();
    for (cp, &unit) in units.iter().enumerate() {
        let flags = match unit {
            0x13 => {
                open.push((Vec::new(), false));
                0
            }
            0x14 => {
                if let Some(field) = open.last_mut() {
                    field.1 = true;
                }
                0xFF
            }
            0x15 => {
                let (code, separated) = open.pop().unwrap_or_default();
                let is_locked = locked.contains(&String::from_utf16_lossy(&code));
                u8::from(is_locked) << 4
                    | u8::from(!open.is_empty()) << 6
                    | u8::from(separated) << 7
            }
            _ => {
                if let Some((code, false)) = open.last_mut() {
                    code.push(unit);
                }
                continue;
            }
        };
        cps.push(cp as u32);
        flds.push(vec![unit as u8, flags]);
    }
    if cps.is_empty() {
        return Vec::new();
    }
    cps.push(units.len() as u32);
    plc(&cps, flds)
}

/// `PlcftxbxTxt` / `PlcfHdrtxbxTxt` (2.8.32): an `FTXBXS` (2.9.106) per text
/// box (the one of the shape at its place in `shapes`), and a spare one for
/// the mark that closes the part.
pub(super) fn box_texts(cps: &[u32], shapes: &[u32]) -> Vec<u8> {
    let ftxbxs = |i: usize| {
        let used = i32::from(i + 2 < cps.len());
        let mut v = used.to_le_bytes().to_vec();
        v.resize(14, 0);
        v.extend(shapes.get(i).unwrap_or(&0).to_le_bytes());
        v.resize(22, 0);
        v
    };
    plc(cps, (0..cps.len().saturating_sub(1)).map(ftxbxs))
}

/// The end of a comment's text as `SttbfAtnBkmk` (2.9.277) names it: empty
/// strings with an `ATNBE` (2.9.4) each.
pub(super) fn comment_tags(comments: &[CommentSpec]) -> Vec<u8> {
    let atnbe = |i: usize| {
        let mut v = 0x0100u16.to_le_bytes().to_vec();
        v.extend((i as i32).to_le_bytes());
        v.extend((-1i32).to_le_bytes());
        ("", v)
    };
    let about = comments.iter().enumerate();
    let tagged = about.filter(|(_, c)| c.about.is_some());
    sttb(&tagged.map(|(i, _)| atnbe(i)).collect::<Vec<_>>(), 10)
}

/// A `DTTM` (2.9.65).
pub fn dttm(year: u32, month: u32, day: u32, hour: u32, minute: u32) -> u32 {
    minute | hour << 6 | day << 11 | month << 16 | (year - 1900) << 20
}

/// A story of a note: the paragraphs `texts`, the first one starting with
/// the note's raised number and a space.
pub fn note_story(texts: &[&str]) -> Vec<Para> {
    let mut story: Vec<Para> = texts.iter().map(|text| Para::plain(text)).collect();
    if let Some(first) = story.first_mut() {
        let raised = [sprm::special(true), sprm::vert_align(1)].concat();
        first.runs[0].text.insert(0, ' ');
        first.runs.insert(0, super::run("\u{2}", raised));
    }
    story
}

/// A story of a comment.
pub fn comment_story(texts: &[&str]) -> Vec<Para> {
    let mut story: Vec<Para> = texts.iter().map(|text| Para::plain(text)).collect();
    if let Some(first) = story.first_mut() {
        first
            .runs
            .insert(0, super::run("\u{5}", sprm::special(true)));
    }
    story
}
