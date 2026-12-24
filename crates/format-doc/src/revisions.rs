//! Tracked changes (issue #1081): what text, a paragraph and a section say
//! about theirs ([MS-DOC] 2.6.1, 2.6.2, 2.6.4) and who made them (2.9.290
//! `SttbfRMark`), as the records a `.docx` is read into.
//!
//! Inserted and deleted characters carry a mark each; that of a paragraph's
//! or a table row's own mark is about the paragraph or the row. A change of
//! formatting is a wall between the modifiers: those in front of it say how
//! the formatting was, those behind it what became of it.

use engine::{Revision, RevisionKind};

use crate::anchors::date;
use crate::ffn::clean_name;
use crate::le::{u16_at, u32_at};
use crate::plc::{Damaged, strings};
use crate::sprm::Prl;

/// Who made a change that names nobody: the first entry of `SttbfRMark`.
const UNKNOWN: &str = "Unknown";
/// The longest name of an author, as Word holds it in a `.docx`.
const MAX_AUTHOR_UNITS: usize = 255;
/// How often one list of modifiers may start its changes anew: each time what
/// it said so far is copied. Word writes one wall.
const MAX_WALLS: u8 = 8;

/// Who made a change (an index into `SttbfRMark`), and when (a `DTTM`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct By {
    pub(crate) author: u16,
    pub(crate) when: u32,
}

impl By {
    /// Who made the change of a `PropRMarkOperand` (2.9.218): its size, then
    /// whether there is one, by whom and when (2.9.219 `PropRMark`).
    fn of_mark(p: &Prl) -> Option<By> {
        let mark = p.operand.get(1..)?;
        let by = By {
            author: u16_at(mark, 1)?,
            when: u32_at(mark, 3)?,
        };
        (mark[0] != 0).then_some(by)
    }
}

/// Whether characters were inserted, or deleted, while changes were tracked.
/// Three sprms say it: whether, who and when.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) on: bool,
    pub(crate) by: By,
}

impl Mark {
    pub(crate) fn made(self) -> Option<By> {
        self.on.then_some(self.by)
    }
}

/// The tracked change of a formatting `T`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Change<T> {
    /// How it was, once a wall stands behind that.
    before: Option<Box<T>>,
    by: Option<By>,
    walls: u8,
}

impl<T> Change<T> {
    /// A wall (`sprmCWall`, `sprmPWall`, `sprmSWall`) behind what is `now`
    /// said, or with 0 the word that nothing is kept. A second wall changes
    /// nothing: there is one record, of how it was at first.
    pub(crate) fn wall(&mut self, on: Option<bool>, now: impl FnOnce() -> T) {
        match on {
            Some(true) if self.before.is_none() && self.walls < MAX_WALLS => {
                self.walls += 1;
                self.before = Some(Box::new(now()));
            }
            Some(false) => self.before = None,
            _ => {}
        }
    }

    /// The last word on whether it is a change, and whose (`sprmCPropRMark`,
    /// `sprmPPropRMark`, `sprmSPropRMark`).
    pub(crate) fn mark(&mut self, p: &Prl) {
        self.by = By::of_mark(p);
    }

    /// The change. One without a wall says that there was one and not what
    /// it changed, which is nothing to take back.
    pub(crate) fn made(&self) -> Option<(&T, By)> {
        self.before.as_deref().zip(self.by)
    }
}

/// The authors of the document's changes.
#[derive(Debug, Default)]
pub(crate) struct Authors(Vec<String>);

impl Authors {
    pub(crate) fn read(table: &[u8], place: (u32, u32)) -> Result<Authors, Damaged> {
        let names = strings(table, place)?;
        let name = |units: &[u16]| {
            let units = units.get(..MAX_AUTHOR_UNITS).unwrap_or(units);
            clean_name(units).unwrap_or_default()
        };
        Ok(Authors(names.iter().map(|n| name(&n.units)).collect()))
    }

    /// The record of a change of `kind`, which covers nothing yet.
    pub(crate) fn record(&self, kind: RevisionKind, by: By) -> Revision {
        let name = self.0.get(usize::from(by.author));
        Revision {
            start: 0,
            end: 0,
            kind,
            author: match name {
                Some(name) if !name.is_empty() => name.clone(),
                _ => UNKNOWN.to_owned(),
            },
            date: date(by.when).unwrap_or_default(),
            id: None,
            prev_attrs: None,
            move_name: None,
        }
    }
}

/// The changes of `runs` of text, each run with its own: the same change of
/// neighbouring runs is one.
pub(crate) fn over_text(runs: impl Iterator<Item = (u32, u32, Vec<Revision>)>) -> Vec<Revision> {
    let mut out: Vec<Revision> = Vec::new();
    /* Of each kind the last one, by its place in `out`. */
    let mut last: Vec<usize> = Vec::new();
    for (start, end, changes) in runs {
        for change in changes {
            let known = last.iter().position(|&i| out[i].kind == change.kind);
            if let Some(i) = known.map(|k| last[k])
                && out[i].end == start
                && (&out[i].author, &out[i].date) == (&change.author, &change.date)
                && out[i].prev_attrs == change.prev_attrs
            {
                out[i].end = end;
                continue;
            }
            match known {
                Some(k) => last[k] = out.len(),
                None => last.push(out.len()),
            }
            out.push(Revision {
                start,
                end,
                ..change
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn property_mark(on: u8) -> Vec<u8> {
        vec![7, on, 2, 0, 0x12, 0x33, 0x9C, 0x67]
    }

    #[test]
    fn a_change_needs_a_wall_and_an_author_and_keeps_the_first_state() {
        let marked = |change: &mut Change<u32>, on: u8| {
            let operand = property_mark(on);
            let op = 0xCA89;
            change.mark(&Prl {
                op,
                operand: &operand,
            });
        };
        let mut change = Change::default();
        change.wall(Some(true), || 1u32);
        assert_eq!(change.made(), None, "nobody made it");
        marked(&mut change, 1);
        let by = By {
            author: 2,
            when: 0x679C_3312,
        };
        assert_eq!(change.made(), Some((&1, by)));
        change.wall(Some(true), || 2);
        assert_eq!(change.made(), Some((&1, by)), "one record, of the first");
        marked(&mut change, 0);
        assert_eq!(change.made(), None, "it was decided");
        marked(&mut change, 1);
        change.wall(Some(false), || 3);
        assert_eq!(change.made(), None, "nothing is kept");
        let cut = Prl {
            op: 0xCA89,
            operand: &[7, 1, 2],
        };
        change.mark(&cut);
        change.wall(Some(true), || 4);
        assert_eq!(change.made(), None, "an operand cut short names nobody");
    }

    #[test]
    fn a_wall_built_and_torn_down_again_and_again_copies_a_bounded_number_of_times() {
        let mut change = Change::default();
        let mut copies = 0;
        for _ in 0..10_000 {
            change.wall(Some(true), || copies += 1);
            change.wall(Some(false), || copies += 1);
        }
        assert_eq!(copies, MAX_WALLS);
    }

    #[test]
    fn the_name_of_an_author_is_held_to_words_length() {
        let mut table = [0xFF, 0xFF, 2, 0, 0, 0, 0, 0].to_vec();
        table.extend(1000u16.to_le_bytes());
        table.extend([b'x', 0].repeat(1000));
        let authors = Authors::read(&table, (0, table.len() as u32)).expect("whole");
        let name = |author| {
            let by = By { author, when: 0 };
            authors.record(RevisionKind::Insert, by).author
        };
        assert_eq!(name(1).len(), MAX_AUTHOR_UNITS);
        assert_eq!(name(0), UNKNOWN, "an empty name");
        assert_eq!(name(2), UNKNOWN, "past the list");
    }
}
