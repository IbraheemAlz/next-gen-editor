//! The two table shapes the table stream is made of.
//!
//! A PLC ([MS-DOC] 2.2.2) is an array of `n + 1` ascending character
//! positions followed by `n` data elements of one fixed size: element `i`
//! belongs to the characters from position `i` up to position `i + 1`, or to
//! the one character at position `i`. An STTB (2.2.4) is a counted list of
//! counted strings, each followed by a fixed number of extra bytes.
//!
//! Both are views over the stream, so neither allocates for what a hostile
//! size claims: the number of elements is what the bytes hold, and an element
//! that is not there is `None`.

use std::ops::Range;

use crate::le::{slice, u16_at, u32_at};

/// A table the document names but the stream does not hold (it lies outside,
/// or its size fits no whole number of elements). The document opens without
/// what it lists, and the import report says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Damaged;

/// A PLC whose data elements are `cb` bytes each.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Plc<'t> {
    /// `aCP`: `n + 1` positions, 4 bytes each.
    cps: &'t [u8],
    /// `aData`: `n` elements.
    data: &'t [u8],
    cb: usize,
    n: usize,
}

impl<'t> Plc<'t> {
    /// The PLC at `table[fc .. fc + lcb]`; empty when `lcb` is 0.
    pub(crate) fn read(
        table: &'t [u8],
        (fc, lcb): (u32, u32),
        cb: usize,
    ) -> Result<Plc<'t>, Damaged> {
        if lcb == 0 {
            return Ok(Plc::default());
        }
        let plc = slice(table, fc, lcb).ok_or(Damaged)?;
        let rest = plc.len().checked_sub(4).ok_or(Damaged)?;
        if rest % (4 + cb) != 0 {
            return Err(Damaged);
        }
        let n = rest / (4 + cb);
        let (cps, data) = plc.split_at(4 * (n + 1));
        Ok(Plc { cps, data, cb, n })
    }

    /// How many data elements there are.
    pub(crate) fn len(&self) -> usize {
        self.n
    }

    /// Position `i`, for `i` up to and including [`Self::len`].
    pub(crate) fn cp(&self, i: usize) -> Option<u32> {
        u32_at(self.cps, i.checked_mul(4)?)
    }

    /// Data element `i`.
    pub(crate) fn data(&self, i: usize) -> Option<&'t [u8]> {
        let at = i.checked_mul(self.cb)?;
        self.data.get(at..at.checked_add(self.cb)?)
    }

    /// The characters from position `i` up to position `i + 1`; `None` when
    /// the two are not in order.
    pub(crate) fn range(&self, i: usize) -> Option<Range<u32>> {
        let (start, end) = (self.cp(i)?, self.cp(i.checked_add(1)?)?);
        (start <= end).then_some(start..end)
    }
}

/// A string of an STTB.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry<'t> {
    /// Its UTF-16 units.
    pub(crate) units: Vec<u16>,
    /// The bytes that go with it.
    pub(crate) extra: &'t [u8],
}

/// The strings of the STTB at `table[fc .. fc + lcb]` whose characters are
/// two bytes wide and whose count is a 16-bit one, each with its `cbExtra`
/// bytes. A list cut short ends where its bytes do.
pub(crate) fn strings(table: &[u8], (fc, lcb): (u32, u32)) -> Result<Vec<Entry<'_>>, Damaged> {
    if lcb == 0 {
        return Ok(Vec::new());
    }
    let sttb = slice(table, fc, lcb).ok_or(Damaged)?;
    /* fExtend 0xFFFF: two-byte characters. */
    if u16_at(sttb, 0) != Some(0xFFFF) {
        return Err(Damaged);
    }
    let count = u16_at(sttb, 2).ok_or(Damaged)?;
    let cb_extra = usize::from(u16_at(sttb, 4).ok_or(Damaged)?);
    let mut at = 6;
    let mut out = Vec::new();
    for _ in 0..count {
        let Some((units, next)) = counted_units(sttb, at) else {
            break;
        };
        let Some(extra) = sttb.get(next..next + cb_extra) else {
            break;
        };
        out.push(Entry { units, extra });
        at = next + cb_extra;
    }
    Ok(out)
}

/// The UTF-16 units of the string at byte `at` (a 16-bit count, then the
/// units) and the byte just past it.
pub(crate) fn counted_units(b: &[u8], at: usize) -> Option<(Vec<u16>, usize)> {
    let cch = usize::from(u16_at(b, at)?);
    let from = at.checked_add(2)?;
    let bytes = b.get(from..from.checked_add(2 * cch)?)?;
    let units = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some((units, from + 2 * cch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plc_gives_its_positions_and_elements() {
        let mut t = vec![0xEE; 3];
        for cp in [0u32, 5, 9] {
            t.extend(cp.to_le_bytes());
        }
        t.extend([1, 2, 3, 4]);
        let plc = Plc::read(&t, (3, 16), 2).expect("whole");
        assert_eq!(plc.len(), 2);
        assert_eq!(plc.range(0), Some(0..5));
        assert_eq!(plc.range(1), Some(5..9));
        assert_eq!(plc.range(2), None);
        assert_eq!(plc.data(1), Some(&[3, 4][..]));
        assert_eq!(plc.data(2), None);
        assert_eq!(plc.cp(2), Some(9));
    }

    #[test]
    fn a_plc_that_is_not_there_is_damaged_and_an_absent_one_is_empty() {
        assert_eq!(Plc::read(&[], (9, 0), 4).map(|p| p.len()), Ok(0));
        assert_eq!(Plc::read(&[0; 8], (4, 8), 0).err(), Some(Damaged));
        assert_eq!(Plc::read(&[0; 20], (0, 13), 4).err(), Some(Damaged));
        assert_eq!(Plc::read(&[0; 20], (u32::MAX, 8), 4).err(), Some(Damaged));
        assert_eq!(Plc::read(&[0; 20], (0, 2), 4).err(), Some(Damaged));
        /* Positions that go back make no range. */
        let t: Vec<u8> = [7u32, 3].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(Plc::read(&t, (0, 8), 0).expect("whole").range(0), None);
    }

    #[test]
    fn an_sttb_gives_its_strings_as_far_as_its_bytes_reach() {
        let mut t = vec![0xFF, 0xFF, 3, 0, 1, 0];
        t.extend([2, 0, b'a', 0, b'b', 0, 9]);
        t.extend([0, 0, 8]);
        t.extend([5, 0, b'c', 0]);
        let got = strings(&t, (0, t.len() as u32)).expect("read");
        let got: Vec<_> = got.iter().map(|e| (&e.units[..], e.extra)).collect();
        assert_eq!(got, vec![(&[97, 98][..], &[9][..]), (&[][..], &[8][..])]);
        assert_eq!(strings(&t, (0, 0)), Ok(Vec::new()));
        assert_eq!(strings(&t, (1, 6)), Err(Damaged));
    }
}
