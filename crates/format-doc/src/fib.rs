// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/fib.rs.
// Copyright (c) 2026 ArtCraft Team and the WordCraft contributors.
// Licensed under the MIT License or the Apache License, Version 2.0, at your
// option. Changes: re-expressed against this crate's error type; FibBase is
// a structure of its own, read before the rest is decrypted;
// only the FibRgFcLcb97 pairs this importer reads are named; a short
// RgFcLcb blob is read as far as the stream holds it; the document parts are
// ranges of character positions. See THIRD-PARTY-NOTICES.md at the
// repository root.

//! The File Information Block at the start of the `WordDocument` stream
//! ([MS-DOC] 2.5.1 Fib): `FibBase` (2.5.2), `FibRgW97` (2.5.3),
//! `FibRgLw97` (2.5.4) and the `FibRgFcLcb` blob (2.5.5 / 2.5.6).

use std::ops::Range;

use crate::error::{DocError, malformed};
use crate::le::{u16_at, u32_at};

const PART: &str = "WordDocument: FIB";

/// `FibBase.wIdent` of a Word 97-2003 document (2.5.2).
const W_IDENT_97: u16 = 0xA5EC;
/// `FibBase.wIdent` of a Word 6.0 / 95 document.
const W_IDENT_95: u16 = 0xA5DC;
/// The oldest `nFib` of the Word 97 format (2.5.2: "MUST be 0x00C1"; the
/// Word 97 betas wrote 0x00C0).
const N_FIB_97: u16 = 0x00C0;

/// Byte offsets inside the FIB (2.5.1: `FibBase` is 32 bytes, then `csw`,
/// `FibRgW97` (14 × 2 bytes), `cslw`, `FibRgLw97` (22 × 4 bytes),
/// `cbRgFcLcb` and the blob).
const OFF_N_FIB: usize = 0x02;
const OFF_FLAGS: usize = 0x0A;
const OFF_L_KEY: usize = 0x0E;
const OFF_CSW: usize = 0x20;
const OFF_CSLW: usize = 0x3E;
const OFF_RG_LW: usize = 0x40;
const OFF_CB_RG_FC_LCB: usize = 0x98;
const OFF_RG_FC_LCB: usize = 0x9A;

/// `FibBase` flag bits (2.5.2).
const F_ENCRYPTED: u16 = 0x0100;
const F_WHICH_TBL_STM: u16 = 0x0200;
const F_OBFUSCATED: u16 = 0x8000;

/// Indices of the `(fc, lcb)` pairs of `FibRgFcLcb97` (2.5.6) this
/// importer reads; [`pair::ATRD_EXTRA`] is one of `FibRgFcLcb2002` (2.5.8).
pub(crate) mod pair {
    /// `fcStshf` / `lcbStshf` — the style sheet (2.9.271 STSH).
    pub(crate) const STSHF: usize = 1;
    /// `fcPlcffndRef` / `fcPlcffndTxt` — the footnotes: where each is
    /// referenced, where its text is.
    pub(crate) const PLCF_FND_REF: usize = 2;
    pub(crate) const PLCF_FND_TXT: usize = 3;
    /// `fcPlcfandRef` / `fcPlcfandTxt` — the comments.
    pub(crate) const PLCF_AND_REF: usize = 4;
    pub(crate) const PLCF_AND_TXT: usize = 5;
    /// `fcPlcfSed` — the section descriptors.
    pub(crate) const PLCF_SED: usize = 6;
    /// `fcPlcfHdd` — the header and footer stories.
    pub(crate) const PLCF_HDD: usize = 11;
    /// `fcPlcfBteChpx` — the character-formatting bin table.
    pub(crate) const PLCF_BTE_CHPX: usize = 12;
    /// `fcPlcfBtePapx` — the paragraph-formatting bin table.
    pub(crate) const PLCF_BTE_PAPX: usize = 13;
    /// `fcSttbfFfn` — the font table (2.9.293 SttbfFfn).
    pub(crate) const STTBF_FFN: usize = 15;
    /// `fcPlcfFldMom`, `fcPlcfFldHdr`, `fcPlcfFldFtn`, `fcPlcfFldEdn`,
    /// `fcPlcfFldTxbx`, `fcPlcffldHdrTxbx` — the field characters of the
    /// parts. (19 are those of the comments, which are plain text here.)
    pub(crate) const PLCF_FLD_MOM: usize = 16;
    pub(crate) const PLCF_FLD_HDR: usize = 17;
    pub(crate) const PLCF_FLD_FTN: usize = 18;
    pub(crate) const PLCF_FLD_EDN: usize = 48;
    pub(crate) const PLCF_FLD_TXBX: usize = 57;
    pub(crate) const PLCF_FLD_HDR_TXBX: usize = 59;
    /// `fcSttbfBkmk`, `fcPlcfBkf`, `fcPlcfBkl` — the bookmarks: names,
    /// starts, ends.
    pub(crate) const STTBF_BKMK: usize = 21;
    pub(crate) const PLCF_BKF: usize = 22;
    pub(crate) const PLCF_BKL: usize = 23;
    /// `fcDop` — the document properties.
    pub(crate) const DOP: usize = 31;
    /// `fcClx` — the piece table.
    pub(crate) const CLX: usize = 33;
    /// `fcGrpXstAtnOwners` — the names of the comments' authors.
    pub(crate) const GRP_XST_ATN_OWNERS: usize = 36;
    /// `fcSttbfAtnBkmk`, `fcPlcfAtnBkf`, `fcPlcfAtnBkl` — the ranges the
    /// comments are about, as bookmarks of their own.
    pub(crate) const STTBF_ATN_BKMK: usize = 37;
    pub(crate) const PLCF_ATN_BKF: usize = 42;
    pub(crate) const PLCF_ATN_BKL: usize = 43;
    /// `fcPlcfendRef` / `fcPlcfendTxt` — the endnotes.
    pub(crate) const PLCF_END_REF: usize = 46;
    pub(crate) const PLCF_END_TXT: usize = 47;
    /// `fcPlcSpaMom`, `fcPlcSpaHdr` — where the shapes of the text and of the
    /// headers stand.
    pub(crate) const PLC_SPA_MOM: usize = 40;
    pub(crate) const PLC_SPA_HDR: usize = 41;
    /// `fcDggInfo` — the drawings, and the pictures in them.
    pub(crate) const DGG_INFO: usize = 50;
    /// `fcSttbfRMark` — who made the tracked changes.
    pub(crate) const STTBF_RMARK: usize = 51;
    /// `fcPlcftxbxTxt`, `fcPlcfHdrtxbxTxt` — whose text a text box's is.
    pub(crate) const PLCF_TXBX_TXT: usize = 56;
    pub(crate) const PLCF_HDR_TXBX_TXT: usize = 58;
    /// `fcPlfLst`, `fcPlfLfo` — the lists, and what paragraphs name them by.
    pub(crate) const PLF_LST: usize = 73;
    pub(crate) const PLF_LFO: usize = 74;
    /// `fcAtrdExtra` — when each comment was made and what it answers.
    pub(crate) const ATRD_EXTRA: usize = 112;
}

/// The document's parts (2.3), each a range of character positions: the main
/// document first, then the parts its `FibRgLw97` (2.5.4) counts, in this
/// order. The structures that say where the stories of a part are count from
/// the part's first character.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    pub(crate) main: Range<u32>,
    pub(crate) footnotes: Range<u32>,
    pub(crate) headers: Range<u32>,
    pub(crate) comments: Range<u32>,
    pub(crate) endnotes: Range<u32>,
    pub(crate) text_boxes: Range<u32>,
    pub(crate) header_text_boxes: Range<u32>,
}

impl Parts {
    /// The parts of the character counts `ccp`, in the order above.
    fn of(ccp: [u32; 7]) -> Parts {
        let mut at = 0u32;
        let mut next = |ccp: u32| {
            let start = at;
            at = at.saturating_add(ccp);
            start..at
        };
        let [
            main,
            footnotes,
            headers,
            comments,
            endnotes,
            text_boxes,
            header_text_boxes,
        ] = ccp.map(&mut next);
        Parts {
            main,
            footnotes,
            headers,
            comments,
            endnotes,
            text_boxes,
            header_text_boxes,
        }
    }

    /// The parts in the order of their characters.
    pub(crate) fn all(&self) -> [&Range<u32>; 7] {
        [
            &self.main,
            &self.footnotes,
            &self.headers,
            &self.comments,
            &self.endnotes,
            &self.text_boxes,
            &self.header_text_boxes,
        ]
    }
}

/// `FibBase` (2.5.2), the head of the `WordDocument` stream, which is readable
/// in an encrypted document too.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Base {
    n_fib: u16,
    /// `fWhichTblStm`: the table stream is `1Table` (true) or `0Table`.
    /// (`fComplex`, "the last save was a fast save", is not read: a
    /// fast-saved document is just a piece table with more pieces, which
    /// the reader handles the same way.)
    pub(crate) which_tbl_stm: bool,
    /// The document has a password to open, and with `obfuscated` it is only
    /// XORed ([`crate::crypt`]).
    pub(crate) encrypted: bool,
    pub(crate) obfuscated: bool,
    /// The verifier of the password (`obfuscated`), or the size of the
    /// encryption header at the start of the table stream.
    pub(crate) l_key: u32,
}

impl Base {
    pub(crate) fn parse(word: &[u8]) -> Result<Base, DocError> {
        let (Some(w_ident), Some(n_fib), Some(flags), Some(l_key)) = (
            u16_at(word, 0),
            u16_at(word, OFF_N_FIB),
            u16_at(word, OFF_FLAGS),
            u32_at(word, OFF_L_KEY),
        ) else {
            return Err(malformed(PART, "the stream is shorter than FibBase"));
        };
        if w_ident == W_IDENT_95 || (w_ident == W_IDENT_97 && n_fib < N_FIB_97) {
            return Err(DocError::UnsupportedVersion { w_ident, n_fib });
        }
        if w_ident != W_IDENT_97 {
            return Err(malformed(
                PART,
                format!("wIdent is 0x{w_ident:04X}, not a Word document"),
            ));
        }
        Ok(Base {
            n_fib,
            which_tbl_stm: flags & F_WHICH_TBL_STM != 0,
            encrypted: flags & F_ENCRYPTED != 0,
            obfuscated: flags & F_OBFUSCATED != 0,
            l_key,
        })
    }
}

/// What stands behind [`Base`].
#[derive(Debug, Clone)]
pub(crate) struct Fib {
    /// The version of the format: `nFibNew` (2.5.15 `FibRgCswNew`) in a file
    /// that has one, else `nFib`.
    pub(crate) version: u16,
    pub(crate) parts: Parts,
    /// The `FibRgFcLcb` blob as `fc0, lcb0, fc1, lcb1, …`.
    pairs: Vec<u32>,
}

impl Fib {
    /// The `(fc, lcb)` pair at `FibRgFcLcb97` index `i`: `(0, 0)`, nothing
    /// there, when the blob is shorter.
    pub(crate) fn pair(&self, i: usize) -> (u32, u32) {
        match self.pairs.get(2 * i..2 * i + 2) {
            Some(p) => (p[0], p[1]),
            None => (0, 0),
        }
    }

    /// Parse the FIB at the head of the `WordDocument` stream, which is in
    /// the clear.
    pub(crate) fn parse(word: &[u8]) -> Result<Fib, DocError> {
        let base = Base::parse(word)?;
        if word.len() < OFF_RG_FC_LCB {
            return Err(malformed(
                PART,
                format!("the stream is {} bytes, shorter than the FIB", word.len()),
            ));
        }
        /* `csw` and `cslw` are fixed by 2.5.1 ("MUST be 0x000E" /
        "MUST be 0x0016"); anything else means the offsets below are not
        where the spec puts them. */
        let csw = u16_at(word, OFF_CSW).unwrap_or(0);
        let cslw = u16_at(word, OFF_CSLW).unwrap_or(0);
        if csw != 0x000E || cslw != 0x0016 {
            return Err(malformed(
                PART,
                format!("csw 0x{csw:04X} / cslw 0x{cslw:04X} are not the Word 97 values"),
            ));
        }
        /* FibRgLw97 (2.5.4): cbMac, reserved1, reserved2, ccpText, ccpFtn,
        ccpHdd, reserved3, ccpAtn, ccpEdn, ccpTxbx, ccpHdrTxbx, … The ccp
        fields are signed and "MUST be 0 or greater": a negative one is
        read as 0. */
        let ccp_at = |i: usize| -> u32 {
            let v = u32_at(word, OFF_RG_LW + 4 * i).unwrap_or(0) as i32;
            v.max(0) as u32
        };
        let parts = Parts::of([3, 4, 5, 7, 8, 9, 10].map(ccp_at));
        /* The blob: `cbRgFcLcb` 8-byte pairs. A writer newer than Word 97
        writes more pairs (fine, the first 93 keep their meaning); a blob
        cut short by the stream end is read as far as it goes, and a
        missing pair simply reads as absent. */
        let cb = usize::from(u16_at(word, OFF_CB_RG_FC_LCB).unwrap_or(0));
        let available = (word.len() - OFF_RG_FC_LCB) / 8;
        let n = cb.min(available);
        let mut pairs = Vec::with_capacity(2 * n);
        for i in 0..2 * n {
            pairs.push(u32_at(word, OFF_RG_FC_LCB + 4 * i).unwrap_or(0));
        }
        /* Behind the blob: cswNew, and the newer version when it is not 0. */
        let new = OFF_RG_FC_LCB + 8 * cb;
        let version = u16_at(word, new)
            .filter(|&csw_new| csw_new > 0)
            .and_then(|_| u16_at(word, new + 2))
            .unwrap_or(base.n_fib);
        Ok(Fib {
            version,
            parts,
            pairs,
        })
    }
}
