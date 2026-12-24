// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/fkp.rs.
// Copyright (c) 2026 ArtCraft Team and the WordCraft contributors.
// Licensed under the MIT License or the Apache License, Version 2.0, at your
// option. Changes: a lookup also returns the byte range its answer holds
// for, a run or a stretch without one (the reader caches the formatting
// instead of searching per character, issue #655), and a PAPX entry's
// paragraph style (`istd`, issue #575); a bin table that is not 4 + 8n bytes
// is a typed error; the `crun` caps are the spec's (0x65 / 0x1D). See
// THIRD-PARTY-NOTICES.md at the repository root.

//! Direct formatting lookup ([MS-DOC] 2.4.6.1 Direct Character Formatting,
//! 2.4.6.2 Direct Paragraph Formatting): a bin table in the table stream
//! (2.8.12 PlcBteChpx, 2.8.13 PlcBtePapx) maps byte ranges of the
//! `WordDocument` stream to 512-byte FKP pages in that same stream; a page
//! (2.9.33 ChpxFkp, 2.9.175 PapxFkp) maps finer byte ranges ("runs") to a
//! `Chpx` (2.9.32) or a `PapxInFkp` (2.9.179) — the grpprls of property
//! modifiers that apply to the text stored in that range.

use crate::error::{DocError, malformed};
use crate::le::{slice, u32_at};

/// Size of an FKP page (2.9.33 / 2.9.175).
const PAGE: usize = 512;
/// `ChpxFkp.crun` is at most 0x65 (2.9.33).
const MAX_CHPX_RUNS: usize = 0x65;
/// `PapxFkp.cpara` is at most 0x1D (2.9.175).
const MAX_PAPX_RUNS: usize = 0x1D;
/// `BxPap` is 13 bytes: `bOffset` + a 12-byte `PHE` (2.9.23).
const BX_PAP: usize = 13;
/// Most bin-table entries accepted (each names a 512-byte page, so a real
/// document needs one per 512 bytes of its WordDocument stream at most).
const MAX_BINS: usize = 1 << 20;

/// Which bin table: the page layouts differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinKind {
    Chpx,
    Papx,
}

/// A parsed `PlcBteChpx` / `PlcBtePapx`.
#[derive(Debug)]
pub(crate) struct Bins {
    kind: BinKind,
    /// `aFc[n + 1]`: the byte ranges each page covers.
    fcs: Vec<u32>,
    /// `aPnBte*[n]`: the page numbers (× 512 = byte offset).
    pns: Vec<u32>,
}

/// The formatting a lookup found: the grpprl (empty = no direct
/// formatting), the paragraph style of a `PapxInFkp` and the bytes the
/// answer holds for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Run<'w> {
    pub(crate) grpprl: &'w [u8],
    /// `GrpPrlAndIstd.istd` (2.9.112): the paragraph style (`None` for a
    /// CHPX run, and for a PAPX entry with no properties at all).
    pub(crate) istd: Option<u16>,
    /// Every byte of `[fc_start, fc_end)` has this formatting.
    pub(crate) fc_start: u32,
    pub(crate) fc_end: u32,
}

impl Bins {
    /// An empty table (the FIB names none): every lookup finds nothing.
    pub(crate) fn empty(kind: BinKind) -> Bins {
        Bins {
            kind,
            fcs: Vec::new(),
            pns: Vec::new(),
        }
    }

    /// Parse the bin table at `table[fc .. fc + lcb]` (aFc[n + 1] u32s,
    /// then aPnBte[n] u32s).
    pub(crate) fn parse(
        kind: BinKind,
        part: &'static str,
        table: &[u8],
        (fc, lcb): (u32, u32),
    ) -> Result<Bins, DocError> {
        if lcb == 0 {
            return Ok(Bins::empty(kind));
        }
        let plc = slice(table, fc, lcb)
            .ok_or_else(|| malformed(part, "the bin table lies outside the table stream"))?;
        if plc.len() < 4 || (plc.len() - 4) % 8 != 0 {
            return Err(malformed(
                part,
                format!("the bin table is {} bytes, not 4 + 8n", plc.len()),
            ));
        }
        let n = (plc.len() - 4) / 8;
        if n > MAX_BINS {
            return Err(DocError::TooLarge {
                what: "the number of formatting pages",
                max: MAX_BINS as u64,
            });
        }
        let at = |i: usize| u32_at(plc, 4 * i).unwrap_or(0);
        /* The positions ascend; one that goes back (a damaged table) is
        read as the one before it, so a search always finds its page. */
        let mut reached = 0;
        let fcs = (0..=n)
            .map(|i| {
                reached = at(i).max(reached);
                reached
            })
            .collect();
        /* PnFkpChpx / PnFkpPapx (2.9.198 / 2.9.199): the page number is the
        low 22 bits; the rest is unused. */
        let pns = (0..n).map(|i| at(n + 1 + i) & 0x003F_FFFF).collect();
        Ok(Bins { kind, fcs, pns })
    }

    /// The direct formatting of the byte at `fc`: an empty property list
    /// where no page covers it.
    pub(crate) fn lookup<'w>(&self, word: &'w [u8], fc: u32) -> Run<'w> {
        let after = self.fcs.partition_point(|&f| f <= fc);
        let bin = after.checked_sub(1);
        let bin_end = self.fcs.get(after).copied().unwrap_or(u32::MAX);
        let none = Run {
            grpprl: &[],
            istd: None,
            fc_start: bin.map_or(0, |i| self.fcs[i]),
            fc_end: bin_end,
        };
        /* The last position only ends the last page. */
        let page = bin.and_then(|i| {
            let at = (*self.pns.get(i)? as usize).checked_mul(PAGE)?;
            word.get(at..at.checked_add(PAGE)?)
        });
        let Some(page) = page else {
            return none;
        };
        let crun = usize::from(page[PAGE - 1]);
        let (crun, entry) = match self.kind {
            BinKind::Chpx => (crun.min(MAX_CHPX_RUNS), 1),
            BinKind::Papx => (crun.min(MAX_PAPX_RUNS), BX_PAP),
        };
        /* rgfc[crun + 1] (u32) opens the page; the per-run entries
        (rgb / rgbx) follow it. */
        let rgfc = |j: usize| u32_at(page, 4 * j).unwrap_or(0);
        let found = (0..crun)
            .rev()
            .find(|&j| rgfc(j) <= fc)
            .filter(|&j| fc < rgfc(j + 1));
        let Some(j) = found else {
            let next = (0..=crun).map(rgfc).filter(|&f| f > fc).min();
            return Run {
                fc_start: fc,
                fc_end: next.map_or(bin_end, |f| f.min(bin_end)),
                ..none
            };
        };
        let run = Run {
            fc_start: rgfc(j).max(none.fc_start),
            fc_end: rgfc(j + 1).min(bin_end),
            ..none
        };
        self.entry(page, 4 * (crun + 1) + j * entry)
            .map_or(run, |(grpprl, istd)| Run {
                grpprl,
                istd,
                ..run
            })
    }

    /// The property list (and paragraph style) of the run whose entry is at
    /// `at` in `page`; `None` when it has no properties.
    fn entry<'w>(&self, page: &'w [u8], at: usize) -> Option<(&'w [u8], Option<u16>)> {
        /* The first byte of an entry is a word offset into the page; 0
        means "no properties". */
        let off = usize::from(*page.get(at)?) * 2;
        if off == 0 {
            return None;
        }
        let cb = usize::from(*page.get(off)?);
        match self.kind {
            /* Chpx (2.9.32): cb (1 byte) then a grpprl of cb bytes. */
            BinKind::Chpx => Some((page.get(off + 1..off + 1 + cb)?, None)),
            BinKind::Papx => {
                /* PapxInFkp (2.9.179): cb; when nonzero the GrpPrlAndIstd is
                2 × cb − 1 bytes, when zero the next byte cb' gives 2 × cb'
                bytes. GrpPrlAndIstd (2.9.112): istd (u16, the paragraph
                style) + grpprl. */
                let (data_at, len) = if cb != 0 {
                    (off + 1, 2 * cb - 1)
                } else {
                    (off + 2, 2 * usize::from(*page.get(off + 1)?))
                };
                if len < 2 {
                    return None;
                }
                let istd = crate::le::u16_at(page, data_at);
                let grpprl = page.get(data_at + 2..data_at + len).unwrap_or(&[]);
                Some((grpprl, istd))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pages for the bytes 100..300 and 300..400; the first holds one
    /// run, 120..200.
    fn bins() -> (Vec<u8>, Bins) {
        let mut word = vec![0u8; 3 * PAGE];
        let page = &mut word[PAGE..2 * PAGE];
        page[0..4].copy_from_slice(&120u32.to_le_bytes());
        page[4..8].copy_from_slice(&200u32.to_le_bytes());
        page[8] = 100;
        page[200..204].copy_from_slice(&[3, 0x35, 0x08, 1]);
        page[PAGE - 1] = 1;
        let table: Vec<u8> = [100u32, 300, 400, 1, 2]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let bins = Bins::parse(BinKind::Chpx, "t", &table, (0, 20)).expect("a bin table");
        (word, bins)
    }

    /// Issue #655 — a stretch without formatting is one answer, not one per
    /// character.
    #[test]
    fn a_lookup_says_how_far_its_answer_holds() {
        let (word, bins) = bins();
        let at = |fc| {
            let r = bins.lookup(&word, fc);
            (r.grpprl.len(), r.fc_start, r.fc_end)
        };
        assert_eq!(at(0), (0, 0, 100), "before the first page");
        assert_eq!(at(100), (0, 100, 120), "before the page's run");
        assert_eq!(at(150), (3, 120, 200), "the run");
        assert_eq!(at(210), (0, 210, 300), "behind it, up to the next page");
        assert_eq!(at(300), (0, 300, 400), "a page without runs");
        assert_eq!(at(400), (0, 400, u32::MAX), "past the last page");
        let none = Bins::empty(BinKind::Papx).lookup(&word, 7);
        assert_eq!((none.fc_start, none.fc_end), (0, u32::MAX));
    }

    #[test]
    fn a_bin_table_that_goes_back_still_finds_a_page_for_every_byte() {
        let table: Vec<u8> = [100u32, 50, 400, 0, 0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let bins = Bins::parse(BinKind::Chpx, "t", &table, (0, 20)).expect("read");
        assert_eq!(bins.fcs, vec![100, 100, 400]);
        let r = bins.lookup(&[], 300);
        assert_eq!(
            (r.fc_start, r.fc_end),
            (100, 400),
            "a page that is not there"
        );
    }
}
