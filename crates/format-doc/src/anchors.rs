//! What the table stream attaches to places in the text: the notes and the
//! comments, with the stories that hold their text ([MS-DOC] 2.3.2 Footnotes,
//! 2.3.4 Comments, 2.3.5 Endnotes), and the bookmarks (2.8.10 `Plcfbkf`,
//! 2.8.12 `Plcfbkl`).
//!
//! Every position here is a character position of the whole document: the
//! structures count from the first character of the part they describe
//! ([`crate::fib::Parts`]), and that is added once, when they are read. The
//! walk ([`crate::reader`]) then asks what stands at the character it reads.
//! A structure that is damaged is left out and named in the import report;
//! the text never depends on it.

use std::collections::HashMap;
use std::ops::Range;

use engine::{Bookmark, CommentAnchor, CommentAnchorKind, NoteKind, SourceMarker};

use crate::ffn::clean_name;
use crate::fib::{Fib, Parts, pair};
use crate::le::{slice, u16_at, u32_at};
use crate::plc::{Damaged, Plc, counted_units, strings};
use crate::report::{LegacyContent, Report};

/// Most characters of a bookmark's name (2.9.279 `SttbfBkmk`).
const MAX_BOOKMARK_NAME: usize = 40;
/// `ATRDPre10` (2.9.7) and `ATRDPost10` (2.9.6), in bytes.
const ATRD_PRE: usize = 30;
const ATRD_POST: usize = 18;

/// A footnote or an endnote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    /// Where the main document refers to it.
    cp: u32,
    pub(crate) kind: NoteKind,
    pub(crate) id: u32,
    /// Its mark is text of the document, not a number.
    pub(crate) custom: bool,
    /// Its own text.
    pub(crate) story: Range<u32>,
}

/// A comment. Its id is its index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Comment {
    pub(crate) story: Range<u32>,
    pub(crate) author: String,
    /// When it was made, as `w:date` spells it; empty when nothing says.
    pub(crate) date: String,
    /// The comment it answers.
    pub(crate) parent: Option<u32>,
}

/// What stands between two characters.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum What {
    /// One end of a bookmark, or of the text a comment is about.
    Marker(SourceMarker),
    /// A heading's bookmark for a table of contents: the paragraph's own.
    Heading(Bookmark),
    /// A note (by its index) whose mark is the text that follows.
    CustomNote(usize),
}

/// The order of what stands at one place: what ends, what is empty, what
/// starts, so that ranges nest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The end of a range that holds text: it belongs to the text in front.
    End,
    /// Both ends of a range that holds none.
    Empty,
    Start,
    Note,
}

/// Something that stands in front of the character at `cp`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    pub(crate) cp: u32,
    rank: Rank,
    pub(crate) what: What,
}

/// Everything the table stream puts at places in the text.
#[derive(Debug, Default)]
pub(crate) struct Anchors {
    /// Of both kinds, by where the main document refers to them.
    pub(crate) notes: Vec<Note>,
    pub(crate) comments: Vec<Comment>,
    /// By place.
    marks: Vec<Mark>,
    /// The end characters of the locked fields, by place.
    locked_fields: Vec<u32>,
}

impl Anchors {
    /// What `table` says, and in `report` what of it is damaged.
    pub(crate) fn read(table: &[u8], fib: &Fib, report: &mut Report) -> Anchors {
        let mut anchors = Anchors::default();
        for (class, read) in [
            (LegacyContent::Notes, anchors.read_notes(table, fib)),
            (LegacyContent::Comments, anchors.read_comments(table, fib)),
            (LegacyContent::Bookmarks, anchors.read_bookmarks(table, fib)),
        ] {
            report.add(class, u32::from(read.is_err()));
        }
        engine::sort::by_key(&mut anchors.marks, |m| (m.cp, m.rank));
        anchors.read_locked_fields(table, fib);
        anchors
    }

    /// The marks of the story `cps`. One that ends right where the story
    /// begins belongs to the text before it.
    pub(crate) fn marks_in(&self, cps: &Range<u32>) -> &[Mark] {
        let from = |cp: u32| {
            self.marks
                .partition_point(|m| (m.cp, m.rank) < (cp, Rank::Empty))
        };
        self.marks
            .get(from(cps.start)..from(cps.end))
            .unwrap_or_default()
    }

    /// The note whose number is the character at `cp`.
    pub(crate) fn note_at(&self, cp: u32) -> Option<usize> {
        let i = self.notes.partition_point(|n| n.cp < cp);
        let note = self.notes.get(i)?;
        (note.cp == cp && !note.custom).then_some(i)
    }

    /// Whether the field that ends with the character at `cp` is locked.
    pub(crate) fn ends_locked_field(&self, cp: u32) -> bool {
        self.locked_fields.binary_search(&cp).is_ok()
    }

    /// Issue #1205 — the fields that keep their result: a part's `Plcfld`
    /// (2.8.25) holds a `Fld` (2.9.88) per field character, and that of an end
    /// character says so (`grffldEnd.fLocked`). A damaged list locks nothing:
    /// the fields themselves are read off the text.
    fn read_locked_fields(&mut self, table: &[u8], fib: &Fib) {
        const END: u8 = 0x15;
        const LOCKED: u8 = 0x10;
        for (list, part) in [
            (pair::PLCF_FLD_MOM, &fib.parts.main),
            (pair::PLCF_FLD_FTN, &fib.parts.footnotes),
            (pair::PLCF_FLD_HDR, &fib.parts.headers),
            (pair::PLCF_FLD_EDN, &fib.parts.endnotes),
            (pair::PLCF_FLD_TXBX, &fib.parts.text_boxes),
            (pair::PLCF_FLD_HDR_TXBX, &fib.parts.header_text_boxes),
        ] {
            let list = Plc::read(table, fib.pair(list), 2).unwrap_or_default();
            let locked = (0..list.len()).filter_map(|i| {
                let &[character, flags] = list.data(i)? else {
                    return None;
                };
                let locks = character & 0x1F == END && flags & LOCKED != 0;
                let cp = part.start.checked_add(list.cp(i)?)?;
                (locks && part.contains(&cp)).then_some(cp)
            });
            self.locked_fields.extend(locked);
        }
        engine::sort::natural(&mut self.locked_fields);
    }

    fn mark(&mut self, cp: u32, rank: Rank, what: What) {
        self.marks.push(Mark { cp, rank, what });
    }

    /// Both ends of a range.
    fn range(&mut self, cps: &Range<u32>, start: SourceMarker, end: SourceMarker) {
        let (first, last) = if cps.is_empty() {
            (Rank::Empty, Rank::Empty)
        } else {
            (Rank::Start, Rank::End)
        };
        self.mark(cps.start, first, What::Marker(start));
        self.mark(cps.end, last, What::Marker(end));
    }

    /// The notes: 2.8.19 `PlcffndRef` / 2.8.16 `PlcfendRef` say where each
    /// is referred to (0 = by text of the document's own), 2.8.20
    /// `PlcffndTxt` / 2.8.17 `PlcfendTxt` where its text is.
    fn read_notes(&mut self, table: &[u8], fib: &Fib) -> Result<(), Damaged> {
        let mut notes = Vec::new();
        for (kind, refs, texts, part) in [
            (
                NoteKind::Footnote,
                pair::PLCF_FND_REF,
                pair::PLCF_FND_TXT,
                &fib.parts.footnotes,
            ),
            (
                NoteKind::Endnote,
                pair::PLCF_END_REF,
                pair::PLCF_END_TXT,
                &fib.parts.endnotes,
            ),
        ] {
            let refs = Plc::read(table, fib.pair(refs), 2)?;
            let texts = Plc::read(table, fib.pair(texts), 0)?;
            for i in 0..refs.len() {
                let (Some(cp), Some(auto)) = (refs.cp(i), refs.data(i)) else {
                    break;
                };
                let custom = auto == [0, 0];
                notes.push(Note {
                    cp,
                    kind,
                    id: i as u32 + 1,
                    custom,
                    story: story_of(&texts, i, part),
                });
            }
        }
        engine::sort::by_key(&mut notes, |n| n.cp);
        for (i, note) in notes.iter().enumerate().filter(|(_, n)| n.custom) {
            self.mark(note.cp, Rank::Note, What::CustomNote(i));
        }
        self.notes = notes;
        Ok(())
    }

    /// The comments: 2.8.7 `PlcfandRef` says where each stands, 2.8.8
    /// `PlcfandTxt` where its text is.
    fn read_comments(&mut self, table: &[u8], fib: &Fib) -> Result<(), Damaged> {
        let refs = Plc::read(table, fib.pair(pair::PLCF_AND_REF), ATRD_PRE)?;
        let texts = Plc::read(table, fib.pair(pair::PLCF_AND_TXT), 0)?;
        let bytes = |i: usize| {
            let (fc, lcb) = fib.pair(i);
            slice(table, fc, lcb).unwrap_or_default()
        };
        let authors = authors(bytes(pair::GRP_XST_ATN_OWNERS));
        let extra = bytes(pair::ATRD_EXTRA);
        let about = commented_text(table, fib);
        for i in 0..refs.len() {
            let (Some(cp), Some(atrd)) = (refs.cp(i), refs.data(i)) else {
                break;
            };
            /* ATRDPre10: initials (20 bytes), the author's index, 4 unused
            bytes, the tag of the bookmark over the text it is about. */
            let author = u16_at(atrd, 20).and_then(|i| authors.get(usize::from(i)));
            let cps = u32_at(atrd, 26)
                .and_then(|tag| about.as_ref().ok()?.get(&tag))
                .cloned()
                .unwrap_or(cp..cp);
            /* A comment is about the main text. */
            let end = fib.parts.main.end;
            let cps = cps.start.min(end)..cps.end.min(end);
            let id = i as u32;
            let anchor = |kind| SourceMarker {
                comment: Some(CommentAnchor { kind, id }),
                ..SourceMarker::default()
            };
            self.range(
                &cps,
                anchor(CommentAnchorKind::RangeStart),
                anchor(CommentAnchorKind::RangeEnd),
            );
            let post = extra.get(ATRD_POST * i..).unwrap_or_default();
            self.comments.push(Comment {
                story: story_of(&texts, i, &fib.parts.comments),
                author: author.cloned().unwrap_or_default(),
                date: u32_at(post, 0).and_then(date).unwrap_or_default(),
                /* `diatrdParent`, counted from this comment. A comment
                comes before what answers it, so nothing answers itself. */
                parent: u32_at(post, 10)
                    .map(|d| d as i32)
                    .filter(|&d| d < 0)
                    .and_then(|d| id.checked_add_signed(d)),
            });
        }
        about.map(|_| ())
    }

    /// The bookmarks: their names (2.9.279 `SttbfBkmk`), and where each
    /// starts and ends.
    fn read_bookmarks(&mut self, table: &[u8], fib: &Fib) -> Result<(), Damaged> {
        let names = strings(table, fib.pair(pair::STTBF_BKMK))?;
        let places = bookmarked(table, fib.pair(pair::PLCF_BKF), fib.pair(pair::PLCF_BKL))?;
        let mut lost = names.len() > places.len();
        for (i, (name, place)) in names.iter().zip(places).enumerate() {
            let units = &name.units;
            let name = clean_name(units.get(..MAX_BOOKMARK_NAME).unwrap_or(units));
            let place = place.filter(|p| in_one_part(&fib.parts, &p.cps));
            let (Some(name), Some(place)) = (name, place) else {
                lost = true;
                continue;
            };
            let id = i as u32 + 1;
            if engine::toc::is_toc_bookmark(&name) {
                let own = Bookmark { name, id: Some(id) };
                self.mark(place.cps.start, Rank::Start, What::Heading(own));
                continue;
            }
            let mut start = format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"");
            engine::html::escape_attr_into(&name, &mut start);
            start.push('"');
            if let Some(columns) = place.columns {
                let (first, last) = (columns.start, columns.end - 1);
                start.push_str(&format!(" w:colFirst=\"{first}\" w:colLast=\"{last}\""));
            }
            start.push_str("/>");
            let end = format!("<w:bookmarkEnd w:id=\"{id}\"/>");
            self.range(
                &place.cps,
                SourceMarker::verbatim(0, start.into_bytes()),
                SourceMarker::verbatim(0, end.into_bytes()),
            );
        }
        if lost { Err(Damaged) } else { Ok(()) }
    }
}

/// The characters of story `i` of `part`. The last two positions of `texts`
/// only end the last story and the part.
fn story_of(texts: &Plc<'_>, i: usize, part: &Range<u32>) -> Range<u32> {
    let cps = if i + 1 < texts.len() {
        texts.range(i).unwrap_or_default()
    } else {
        0..0
    };
    let at = |cp: u32| part.start.saturating_add(cp).min(part.end);
    at(cps.start)..at(cps.end)
}

/// `true` when `cps` lies in one part of the document.
fn in_one_part(parts: &Parts, cps: &Range<u32>) -> bool {
    parts
        .all()
        .into_iter()
        .any(|p| p.start <= cps.start && cps.end <= p.end)
}

/// `GrpXstAtnOwners`: one string after another.
fn authors(group: &[u8]) -> Vec<String> {
    let mut at = 0;
    std::iter::from_fn(|| {
        let (units, next) = counted_units(group, at)?;
        at = next;
        Some(clean_name(&units).unwrap_or_default())
    })
    .collect()
}

/// A bookmark's text, and the columns of the table when it covers only some.
struct Place {
    cps: Range<u32>,
    columns: Option<Range<u16>>,
}

/// Where the bookmarks are: 2.8.10 `Plcfbkf` holds the starts, each naming
/// the entry of 2.8.12 `Plcfbkl` that ends it. `None` for one whose end is
/// missing or in front of its start.
fn bookmarked(
    table: &[u8],
    starts: (u32, u32),
    ends: (u32, u32),
) -> Result<Vec<Option<Place>>, Damaged> {
    let starts = Plc::read(table, starts, 4)?;
    let ends = Plc::read(table, ends, 0)?;
    let place = |i: usize| {
        /* FBKF (2.9.70): ibkl, then a BKC (2.9.8): itcFirst (7 bits), fPub,
        itcLim (6 bits), fNative, fCol. */
        let fbkf = starts.data(i)?;
        let (ibkl, bkc) = (u16_at(fbkf, 0)?, u16_at(fbkf, 2)?);
        let columns = (bkc & 0x7F)..(bkc >> 8 & 0x3F);
        let (start, end) = (starts.cp(i)?, ends.cp(usize::from(ibkl))?);
        (start <= end).then(|| Place {
            cps: start..end,
            columns: (bkc & 0x8000 != 0 && !columns.is_empty()).then_some(columns),
        })
    };
    Ok((0..starts.len()).map(place).collect())
}

/// The text each comment is about, by the tag its `ATRDPre10` names: 2.9.277
/// `SttbfAtnBkmk`, whose strings are empty and carry an `ATNBE` (2.9.4: bmc,
/// lTag, lTagOld).
fn commented_text(table: &[u8], fib: &Fib) -> Result<HashMap<u32, Range<u32>>, Damaged> {
    let tags = strings(table, fib.pair(pair::STTBF_ATN_BKMK))?;
    let places = bookmarked(
        table,
        fib.pair(pair::PLCF_ATN_BKF),
        fib.pair(pair::PLCF_ATN_BKL),
    )?;
    Ok(tags
        .iter()
        .zip(places)
        .filter_map(|(tag, place)| Some((u32_at(tag.extra, 2)?, place?.cps)))
        .collect())
}

/// A `DTTM` (2.9.65) as `w:date` spells it; `None` when it says nothing.
pub(crate) fn date(dttm: u32) -> Option<String> {
    let bits = |from: u32, n: u32| dttm >> from & ((1 << n) - 1);
    let (minute, hour, day, month) = (bits(0, 6), bits(6, 5), bits(11, 5), bits(16, 4));
    let year = 1900 + bits(20, 9);
    let valid = minute < 60 && hour < 24 && day > 0 && (1..=12).contains(&month);
    valid.then(|| format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_read_from_its_bits() {
        /* 24 December 2026, 6:18 AM, a Thursday. */
        let dttm = 18 | 6 << 6 | 24 << 11 | 12 << 16 | 126 << 20 | 4 << 29;
        assert_eq!(date(dttm).as_deref(), Some("2026-12-24T06:18:00Z"));
        assert_eq!(date(0), None, "no day");
        assert_eq!(date(dttm | 0x3F), None, "minute 63");
    }
}
