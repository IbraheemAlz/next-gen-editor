//! Test support: build minimal Word 97-2003 `.doc` byte images in memory,
//! so no binary fixture is ever committed. Used by this crate's unit
//! tests, the engine's native open tests and the fuzz crate's seeds; never
//! by the reader.
//!
//! Layout of what [`build`] writes (every field per [MS-DOC]):
//!
//! - **`WordDocument` stream** — the FIB at byte 0 (`FibBase`: `wIdent`
//!   0xA5EC, `nFib` 0x00C1, the `fWhichTblStm` / `fComplex`
//!   flags; `csw` 14 + `FibRgW97` zeros; `cslw` 22 +
//!   `FibRgLw97` with `cbMac` and `ccpText`; `cbRgFcLcb` 0x5D + the
//!   `FibRgFcLcb97` pairs of the structures below; `cswNew` 0), the text
//!   from byte 1024 piece by piece in the requested physical order (a
//!   compressed piece one Windows-1252 byte per CP, an uncompressed one a
//!   UTF-16LE unit per CP), then the CHPX FKP pages and the PAPX FKP pages
//!   (each 512 bytes, 512-aligned; a `PapxInFkp` carries its paragraph's
//!   [`Para::istd`]), then each section's `Sepx`.
//! - **`1Table` stream** (`0Table` when asked) — the `Clx` (one `Prc` per
//!   [`DocSpec::prcs`] entry, then the `Pcdt` / `PlcPcd`), `PlcBteChpx`,
//!   `PlcBtePapx` and `PlcfSed`, then — when the spec has them — the
//!   style sheet (`STSH`: `LPStshi` with an 18-byte `Stshif` and `ftcBi`,
//!   one `LPStd` per [`StyleSheetSpec::styles`] slot) and the font table
//!   (`SttbfFfn`: a 1-byte `cchData` and an `FFN` per [`DocSpec::fonts`]
//!   name).
//! - **`Data` stream**, only when [`DocSpec::data`] is not empty (what a
//!   `sprmPHugePapx` points into).
//! - All inside a version-3 compound file from `format-docx`'s
//!   `opc::cfb::test_writer`.
//!
//! Tables (issue #576): a cell's last paragraph ends with
//! [`Para::cell`] (0x07 + `sprmPFInTable`), a row with [`Para::row_end`]
//! (0x07 + `sprmPFTtp` + the row's table sprms, [`sprm::def_table`] …); a
//! nested table's paragraphs carry [`sprm::itap`] and end their cells /
//! rows with [`sprm::inner_cell`] / [`sprm::inner_row_end`] on a `'\r'`
//! mark.
//!
//! What stands beside the main text (issue #578; [`stories`]) follows it in
//! the order of [MS-DOC] 2.3: footnotes, headers, comments, endnotes, text
//! boxes, header text boxes, and one more paragraph mark. A spec that uses
//! none of it, nor the document properties, is written as it always was, byte
//! for byte: the fuzz corpus holds such files. A password to open
//! ([`protect`], issue #582) puts the encryption header in front of the table
//! stream and encrypts the three streams last. With [`DocSpec::n_fib`] of a
//! later Word the FIB has 0x88 pairs and an `nFibNew`, and the text starts at
//! byte 2048.

pub mod art;
pub mod changes;
pub mod forms;
pub mod lists;
pub mod protect;
pub mod stories;

use crate::cp1252;
use protect::Protection;
use stories::{BookmarkSpec, CommentSpec, NoteSpec};

/// One run of text and the CHPX grpprl that formats it.
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub text: String,
    pub chpx: Vec<u8>,
}

/// One paragraph: its runs, its PAPX grpprl, its paragraph style and the
/// mark that ends it (`'\r'`, or `'\u{7}'` for a cell / row end, `'\u{C}'`
/// for a section mark).
#[derive(Debug, Clone)]
pub struct Para {
    pub runs: Vec<Run>,
    pub papx: Vec<u8>,
    pub mark: char,
    /// `GrpPrlAndIstd.istd`: the paragraph style (0 = Normal).
    pub istd: u16,
    /// The paragraph mark's own CHPX grpprl (`Paragraph::mark_style`).
    pub mark_chpx: Vec<u8>,
}

impl Para {
    /// A paragraph of plain runs ending in `'\r'`, in style 0 (Normal).
    pub fn new(runs: Vec<Run>, papx: Vec<u8>) -> Para {
        Para {
            runs,
            papx,
            mark: '\r',
            istd: 0,
            mark_chpx: Vec::new(),
        }
    }

    /// The same paragraph in style `istd`.
    pub fn styled(self, istd: u16) -> Para {
        Para { istd, ..self }
    }

    /// A paragraph of one unformatted run.
    pub fn plain(text: &str) -> Para {
        Para::new(vec![run(text, Vec::new())], Vec::new())
    }

    /// The last paragraph of a depth-1 table cell: `text`, a 0x07 cell
    /// mark, `sprmPFInTable` plus `papx`.
    pub fn cell(text: &str, papx: Vec<u8>) -> Para {
        let mut g = sprm::in_table(true);
        g.extend(papx);
        Para {
            runs: vec![run(text, Vec::new())],
            papx: g,
            mark: '\u{7}',
            ..Para::new(Vec::new(), Vec::new())
        }
    }

    /// A depth-1 row mark (TTP): an empty 0x07 paragraph with
    /// `sprmPFInTable`, `sprmPFTtp` and the row's table sprms `tap`.
    pub fn row_end(tap: Vec<u8>) -> Para {
        let mut g = sprm::in_table(true);
        g.extend(sprm::row_end(true));
        g.extend(tap);
        Para {
            runs: Vec::new(),
            papx: g,
            mark: '\u{7}',
            ..Para::new(Vec::new(), Vec::new())
        }
    }
}

/// One `TC80` ([MS-DOC] 2.9.316) of [`sprm::def_table`]; the default is
/// a plain, unmerged cell with no borders and no preferred width.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tc {
    /// `TCGRF.horzMerge`: 0 not merged, 1 merged into the cell before,
    /// 2 first cell of a merged set.
    pub horz_merge: u8,
    /// `TCGRF.vertMerge`: 0 not merged, 1 continues the cell above,
    /// 3 starts a vertical merge.
    pub vert_merge: u8,
    /// `TCGRF.vertAlign`: 0 top, 1 center, 2 bottom.
    pub v_align: u8,
    /// `TCGRF.ftsWidth` + `wWidth`: the preferred width (3 = twips).
    pub fts_width: u8,
    pub w_width: u16,
    /// Top, left, bottom, right `Brc80MayBeNil`s, raw.
    pub borders: [[u8; 4]; 4],
}

/// A run of `text` formatted by `chpx`.
pub fn run(text: &str, chpx: Vec<u8>) -> Run {
    Run {
        text: text.to_string(),
        chpx,
    }
}

/// How one piece stores its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// 8-bit Windows-1252, one byte per CP (`fCompressed` = 1).
    Compressed,
    /// UTF-16LE, two bytes per CP.
    Utf16,
}

/// One piece: `cps` consecutive CPs of the logical text.
#[derive(Debug, Clone, Copy)]
pub struct PieceSpec {
    pub cps: u32,
    pub encoding: Encoding,
    /// The piece's `Prm` (0 = none).
    pub prm: u16,
}

/// What to build.
#[derive(Debug, Clone)]
pub struct DocSpec {
    pub paragraphs: Vec<Para>,
    /// How the CP sequence is cut into pieces; the lengths must sum to the
    /// text length. Empty = one piece, compressed when every character
    /// encodes in Windows-1252, else UTF-16.
    pub pieces: Vec<PieceSpec>,
    /// The order the pieces' bytes are stored in (indices into `pieces`);
    /// empty = logical order. A fast-saved document stores them out of
    /// order.
    pub physical_order: Vec<usize>,
    /// `Prc` grpprls a Prm1 can name.
    pub prcs: Vec<Vec<u8>>,
    /// Pieces the file says to have its text for behind its own end.
    pub lost_pieces: Vec<usize>,
    /// The runs and paragraphs one page of formatting holds at most; 0 = as
    /// many as fit.
    pub runs_per_page: usize,
    /// No page says anything about the run in front of its first one.
    pub gaps: bool,
    /// Sections: `(end_cp, sepx grpprl)`. Empty = no `PlcfSed`.
    pub sections: Vec<(u32, Vec<u8>)>,
    /// The `Data` stream's bytes (written only when not empty).
    pub data: Vec<u8>,
    /// `FibBase.fComplex`.
    pub fast_saved: bool,
    /// The password to open.
    pub password: Option<Protection>,
    /// Store the table as `1Table` (`fWhichTblStm` = 1), else `0Table`.
    pub one_table: bool,
    /// The style sheet (`fcStshf`); `None` writes none.
    pub styles: Option<StyleSheetSpec>,
    /// The font table (`fcSttbfFfn`) by `ftc`; empty writes none.
    pub fonts: Vec<String>,
    /// The version that wrote the file: 0x00C1 (Word 97), or a later one
    /// (0x0101: Word 2002), whose FIB is longer.
    pub n_fib: u16,
    pub footnotes: Vec<NoteSpec>,
    pub endnotes: Vec<NoteSpec>,
    /// The stories of `PlcfHdd` in its order: six note separators, then six
    /// per section (even header, odd header, even footer, odd footer, first
    /// header, first footer). An empty one is taken from the section before.
    pub headers: Vec<Vec<Para>>,
    pub comments: Vec<CommentSpec>,
    /// `GrpXstAtnOwners`.
    pub comment_authors: Vec<String>,
    /// `SttbfRMark`, the authors of the tracked changes ([`changes`]); the
    /// first one is nobody known.
    pub reviewers: Vec<String>,
    /// The stories of `PlcftxbxTxt` and of `PlcfHdrtxbxTxt`.
    pub text_boxes: Vec<Vec<Para>>,
    pub header_text_boxes: Vec<Vec<Para>>,
    /// In the order of their starts.
    pub bookmarks: Vec<BookmarkSpec>,
    /// The instructions of the locked fields. With any, every part says where
    /// its field characters are (`Plcfld`).
    pub locked_fields: Vec<String>,
    /// The document properties (2.7.1 `Dop`), raw; empty writes none.
    pub dop: Vec<u8>,
    pub lists: lists::ListsSpec,
    /// The shapes beside the text; those named like a text box
    /// ([`Self::box_shapes`]) hold its text.
    pub drawings: art::DrawingsSpec,
    /// The shape of each of [`Self::text_boxes`] and of
    /// [`Self::header_text_boxes`].
    pub box_shapes: Vec<u32>,
    pub header_box_shapes: Vec<u32>,
}

impl DocSpec {
    pub fn new(paragraphs: Vec<Para>) -> DocSpec {
        DocSpec {
            paragraphs,
            pieces: Vec::new(),
            physical_order: Vec::new(),
            prcs: Vec::new(),
            lost_pieces: Vec::new(),
            runs_per_page: 0,
            gaps: false,
            sections: Vec::new(),
            data: Vec::new(),
            fast_saved: false,
            password: None,
            one_table: true,
            styles: None,
            fonts: Vec::new(),
            n_fib: N_FIB_97,
            footnotes: Vec::new(),
            endnotes: Vec::new(),
            headers: Vec::new(),
            comments: Vec::new(),
            comment_authors: Vec::new(),
            reviewers: Vec::new(),
            text_boxes: Vec::new(),
            header_text_boxes: Vec::new(),
            bookmarks: Vec::new(),
            locked_fields: Vec::new(),
            dop: Vec::new(),
            lists: lists::ListsSpec::default(),
            drawings: art::DrawingsSpec::default(),
            box_shapes: Vec::new(),
            header_box_shapes: Vec::new(),
        }
    }

    /// The number of CPs of the main text (every UTF-16 unit of every run
    /// plus one mark per paragraph).
    pub fn ccp_text(&self) -> u32 {
        stories::cps_of(&self.paragraphs)
    }

    /// The number of CPs of the whole document: what the pieces must cover.
    pub fn ccp_total(&self) -> u32 {
        stories::cps_of(&stories::lay(self).paragraphs)
    }

    /// The CP of the first `text` in the main text.
    pub fn cp_of(&self, text: &str) -> u32 {
        let units: Vec<u16> = units(&self.paragraphs).iter().map(|u| u.0).collect();
        let wanted: Vec<u16> = text.encode_utf16().collect();
        units
            .windows(wanted.len())
            .position(|w| w == wanted)
            .expect("the main text holds it") as u32
    }

    /// The CPs of the first `text` in the main text.
    pub fn cps_of(&self, text: &str) -> std::ops::Range<u32> {
        let start = self.cp_of(text);
        start..start + text.encode_utf16().count() as u32
    }
}

/// The text of `paragraphs` as `(UTF-16 unit, its CHPX grpprl, paragraph
/// index)` — a run's grpprl for its text, the paragraph's `mark_chpx` for
/// its mark.
fn units(paragraphs: &[Para]) -> Vec<(u16, &[u8], usize)> {
    let mut out = Vec::new();
    for (pi, p) in paragraphs.iter().enumerate() {
        for r in &p.runs {
            for u in r.text.encode_utf16() {
                out.push((u, r.chpx.as_slice(), pi));
            }
        }
        let mut buf = [0u16; 2];
        for u in p.mark.encode_utf16(&mut buf) {
            out.push((*u, p.mark_chpx.as_slice(), pi));
        }
    }
    out
}

/// `istdBase` / `istdNext` "no style".
pub const ISTD_NIL: u16 = 0x0FFF;
/// `sti` of a user-defined style.
pub const STI_USER: u16 = 0x0FFE;

/// One style of a [`StyleSheetSpec`].
#[derive(Debug, Clone)]
pub struct StyleSpec {
    /// `StdfBase.sti`: 0 Normal, 1-9 heading 1-9, 65 Default Paragraph
    /// Font, [`STI_USER`] a user style.
    pub sti: u16,
    /// `StdfBase.stk`: 1 paragraph, 2 character, 3 table, 4 numbering.
    pub stk: u8,
    /// `istdBase` ([`ISTD_NIL`]: none).
    pub base: u16,
    /// `istdNext` ([`ISTD_NIL`]: none).
    pub next: u16,
    /// `xstzName` (aliases after a comma).
    pub name: String,
    /// The `UpxPapx` grpprl (paragraph styles).
    pub papx: Vec<u8>,
    /// The `UpxChpx` grpprl (paragraph and character styles).
    pub chpx: Vec<u8>,
    /// `StdfBase.grfstd`.
    pub flags: u16,
    /// `StdfPost2000`: `istdLink` and `iPriority`, written when the sheet
    /// has room for it ([`StyleSheetSpec::std_base`]).
    pub link: u16,
    pub priority: u16,
}

impl StyleSpec {
    /// A paragraph style.
    pub fn paragraph(sti: u16, name: &str, base: u16, papx: Vec<u8>, chpx: Vec<u8>) -> StyleSpec {
        StyleSpec {
            sti,
            stk: 1,
            base,
            next: ISTD_NIL,
            name: name.to_string(),
            papx,
            chpx,
            flags: 0,
            link: 0,
            priority: 0,
        }
    }

    /// A character style.
    pub fn character(sti: u16, name: &str, base: u16, chpx: Vec<u8>) -> StyleSpec {
        StyleSpec {
            sti,
            stk: 2,
            base,
            next: ISTD_NIL,
            name: name.to_string(),
            papx: Vec::new(),
            chpx,
            flags: 0,
            link: 0,
            priority: 0,
        }
    }
}

/// The style sheet ([`DocSpec::styles`]).
#[derive(Debug, Clone)]
pub struct StyleSheetSpec {
    /// The styles by `istd`; `None` writes an empty `LPStd`.
    pub styles: Vec<Option<StyleSpec>>,
    /// `Stshif.ftcAsci` / `ftcOther`: the default Latin font.
    pub ftc_ascii: u16,
    /// `STSHI.ftcBi`: the default complex-script font.
    pub ftc_bi: u16,
    /// `Stshif.cbSTDBaseInFile`: 10 (`StdfBase` only) or 18 (with
    /// `StdfPost2000`).
    pub std_base: u16,
}

impl StyleSheetSpec {
    /// A sheet of `styles` in the first font of the table.
    pub fn new(styles: Vec<Option<StyleSpec>>) -> StyleSheetSpec {
        StyleSheetSpec {
            styles,
            ftc_ascii: 0,
            ftc_bi: 0,
            std_base: 10,
        }
    }

    /// The `STSH` bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        /* LPStshi: cbStshi, Stshif (18 bytes), ftcBi. */
        v.extend_from_slice(&20u16.to_le_bytes());
        v.extend_from_slice(&(self.styles.len() as u16).to_le_bytes()); // cstd
        v.extend_from_slice(&self.std_base.to_le_bytes()); // cbSTDBaseInFile
        v.extend_from_slice(&1u16.to_le_bytes()); // fStdStylenamesWritten
        v.extend_from_slice(&0x005Bu16.to_le_bytes()); // stiMaxWhenSaved
        v.extend_from_slice(&0x000Fu16.to_le_bytes()); // istdMaxFixedWhenSaved
        v.extend_from_slice(&0u16.to_le_bytes()); // nVerBuiltInNamesWhenSaved
        v.extend_from_slice(&self.ftc_ascii.to_le_bytes()); // ftcAsci
        v.extend_from_slice(&self.ftc_ascii.to_le_bytes()); // ftcFE
        v.extend_from_slice(&self.ftc_ascii.to_le_bytes()); // ftcOther
        v.extend_from_slice(&self.ftc_bi.to_le_bytes()); // ftcBi
        for s in &self.styles {
            let Some(s) = s else {
                v.extend_from_slice(&0u16.to_le_bytes());
                continue;
            };
            let mut std = Vec::new();
            let cupx: u16 = match s.stk {
                1 => 2,
                2 => 1,
                _ => 0,
            };
            /* StdfBase: sti | flags, stk | istdBase, cupx | istdNext,
            bchUpe (patched below), grfstd; then StdfPost2000 (istdLink,
            rsid, iftcHtml + iPriority) when the sheet says so. */
            std.extend_from_slice(&(s.sti & 0x0FFF).to_le_bytes());
            std.extend_from_slice(&(u16::from(s.stk & 0x0F) | (s.base << 4)).to_le_bytes());
            std.extend_from_slice(&(cupx | (s.next << 4)).to_le_bytes());
            std.extend_from_slice(&[0, 0]);
            std.extend_from_slice(&s.flags.to_le_bytes());
            std.resize(usize::from(self.std_base.max(10)), 0);
            if self.std_base >= 18 {
                std[10..12].copy_from_slice(&s.link.to_le_bytes());
                std[16..18].copy_from_slice(&(s.priority << 4).to_le_bytes());
            }
            /* xstzName. */
            let name: Vec<u16> = s.name.encode_utf16().collect();
            std.extend_from_slice(&(name.len() as u16).to_le_bytes());
            for u in name.iter().chain(&[0]) {
                std.extend_from_slice(&u.to_le_bytes());
            }
            let upx = |std: &mut Vec<u8>, data: &[u8]| {
                std.extend_from_slice(&(data.len() as u16).to_le_bytes());
                std.extend_from_slice(data);
                if data.len() % 2 == 1 {
                    std.push(0);
                }
            };
            match s.stk {
                1 => {
                    /* UpxPapx: this style's istd (unused) + grpprl. */
                    let mut papx = 0u16.to_le_bytes().to_vec();
                    papx.extend_from_slice(&s.papx);
                    upx(&mut std, &papx);
                    upx(&mut std, &s.chpx);
                }
                2 => upx(&mut std, &s.chpx),
                _ => {}
            }
            let len = std.len() as u16;
            std[6..8].copy_from_slice(&len.to_le_bytes());
            v.extend_from_slice(&len.to_le_bytes());
            v.extend_from_slice(&std);
        }
        v
    }
}

/// The `SttbfFfn` of `fonts`: a non-extended STTB whose entries are FFNs
/// (a TrueType face of the swiss family, weight 400, then the name).
pub fn font_table(fonts: &[String]) -> Vec<u8> {
    let mut v = (fonts.len() as u16).to_le_bytes().to_vec();
    v.extend_from_slice(&0u16.to_le_bytes()); // cbExtra
    for f in fonts {
        let mut ffn = vec![0u8; 39];
        ffn[0] = 0x26; // prq 2, fTrueType, ff 2
        ffn[1..3].copy_from_slice(&400u16.to_le_bytes());
        for u in f.encode_utf16().chain([0]) {
            ffn.extend_from_slice(&u.to_le_bytes());
        }
        v.push(ffn.len() as u8);
        v.extend_from_slice(&ffn);
    }
    v
}

/// Property-modifier builders ([MS-DOC] 2.6): each returns one `Prl`.
pub mod sprm {
    pub(super) fn prl(op: u16, operand: &[u8]) -> Vec<u8> {
        let mut v = op.to_le_bytes().to_vec();
        v.extend_from_slice(operand);
        v
    }
    /// The character property `op`, on, off or as the style says.
    pub fn toggle(op: u16, value: u8) -> Vec<u8> {
        prl(op, &[value])
    }
    pub fn bold(on: bool) -> Vec<u8> {
        prl(0x0835, &[u8::from(on)])
    }
    pub fn italic(on: bool) -> Vec<u8> {
        prl(0x0836, &[u8::from(on)])
    }
    pub fn strike(on: bool) -> Vec<u8> {
        prl(0x0837, &[u8::from(on)])
    }
    /// `sprmCKul`: 1 single, 3 double, 4 dotted, 11 wave, …
    pub fn underline(kul: u8) -> Vec<u8> {
        prl(0x2A3E, &[kul])
    }
    /// `sprmCHps`: the size in half-points.
    pub fn size_half_points(hps: u16) -> Vec<u8> {
        prl(0x4A43, &hps.to_le_bytes())
    }
    /// `sprmCHpsBi`: the complex-script size in half-points.
    pub fn size_cs_half_points(hps: u16) -> Vec<u8> {
        prl(0x4A61, &hps.to_le_bytes())
    }
    /// `sprmCIco`: a palette colour (6 = red).
    pub fn ico(i: u8) -> Vec<u8> {
        prl(0x2A42, &[i])
    }
    /// `sprmCCv`: an RGB colour.
    pub fn color(r: u8, g: u8, b: u8) -> Vec<u8> {
        prl(0x6870, &[r, g, b, 0])
    }
    /// `sprmCFBiDi`: a right-to-left run.
    pub fn rtl_run(on: bool) -> Vec<u8> {
        prl(0x085A, &[u8::from(on)])
    }
    /// `sprmCFBoldBi`.
    pub fn bold_cs(on: bool) -> Vec<u8> {
        prl(0x085C, &[u8::from(on)])
    }
    /// `sprmPJc` (logical): 0 start, 1 center, 2 end, 3 justify.
    pub fn jc(v: u8) -> Vec<u8> {
        prl(0x2461, &[v])
    }
    /// `sprmPJc80` (physical): 0 left, 1 center, 2 right, 3 justify.
    pub fn jc80(v: u8) -> Vec<u8> {
        prl(0x2403, &[v])
    }
    /// `sprmPFBiDi`: a right-to-left paragraph.
    pub fn rtl_paragraph(on: bool) -> Vec<u8> {
        prl(0x2441, &[u8::from(on)])
    }
    /// `sprmPPc`: what the place of a frame is counted from (0 to 3 each).
    pub fn frame_from(x: u8, y: u8) -> Vec<u8> {
        prl(0x261B, &[x << 6 | y << 4])
    }
    /// `sprmPDxaAbs` and `sprmPDyaAbs`.
    pub fn frame_at(x: i16, y: i16) -> Vec<u8> {
        [prl(0x8418, &x.to_le_bytes()), prl(0x8419, &y.to_le_bytes())].concat()
    }
    /// `sprmPDxaWidth` and `sprmPWHeightAbs`.
    pub fn frame_size(width: u16, height: u16) -> Vec<u8> {
        let height = prl(0x442B, &height.to_le_bytes());
        [prl(0x841A, &width.to_le_bytes()), height].concat()
    }
    /// `sprmPWr`, `sprmPDxaFromText` and `sprmPDyaFromText`.
    pub fn frame_wrap(wr: u8, beside: u16, above: u16) -> Vec<u8> {
        let gaps = [
            prl(0x842F, &beside.to_le_bytes()),
            prl(0x842E, &above.to_le_bytes()),
        ];
        [prl(0x2423, &[wr]), gaps.concat()].concat()
    }
    /// `sprmPDcs`: a drop cap in the text (1) or in the margin (2).
    pub fn drop_cap(kind: u16, lines: u16) -> Vec<u8> {
        prl(0x442C, &(kind | lines << 3).to_le_bytes())
    }
    /// `sprmPDxaLeft` (twips, signed).
    pub fn indent_start(tw: i16) -> Vec<u8> {
        prl(0x845E, &tw.to_le_bytes())
    }
    /// `sprmPDxaRight` (twips, signed).
    pub fn indent_end(tw: i16) -> Vec<u8> {
        prl(0x845D, &tw.to_le_bytes())
    }
    /// `sprmPDxaLeft1` (twips; negative = hanging).
    pub fn indent_first_line(tw: i16) -> Vec<u8> {
        prl(0x8460, &tw.to_le_bytes())
    }
    /// `sprmPDyaBefore` (twips).
    pub fn space_before(tw: u16) -> Vec<u8> {
        prl(0xA413, &tw.to_le_bytes())
    }
    /// `sprmPDyaAfter` (twips).
    pub fn space_after(tw: u16) -> Vec<u8> {
        prl(0xA414, &tw.to_le_bytes())
    }
    /// `sprmPDyaLine`: an LSPD (`dyaLine`, `fMultLinespace`).
    pub fn line_spacing(dya_line: i16, multiple: bool) -> Vec<u8> {
        let mut op = dya_line.to_le_bytes().to_vec();
        op.extend_from_slice(&u16::from(multiple).to_le_bytes());
        prl(0x6412, &op)
    }
    /// `sprmPFInTable`.
    pub fn in_table(on: bool) -> Vec<u8> {
        prl(0x2416, &[u8::from(on)])
    }
    /// `sprmPFTtp`: a table row's end mark.
    pub fn row_end(on: bool) -> Vec<u8> {
        prl(0x2417, &[u8::from(on)])
    }
    /// `sprmPItap`: the table depth.
    pub fn itap(depth: i32) -> Vec<u8> {
        prl(0x6649, &depth.to_le_bytes())
    }
    /// `sprmPFInnerTableCell`: this paragraph mark ends a nested cell.
    pub fn inner_cell(on: bool) -> Vec<u8> {
        prl(0x244B, &[u8::from(on)])
    }
    /// `sprmPFInnerTtp`: this paragraph mark ends a nested row.
    pub fn inner_row_end(on: bool) -> Vec<u8> {
        prl(0x244C, &[u8::from(on)])
    }
    /// `sprmPHugePapx`: the paragraph's properties are the `PrcData` at
    /// `offset` of the Data stream (see [`super::prc_data`]).
    pub fn huge_papx(offset: u32) -> Vec<u8> {
        prl(0x6646, &offset.to_le_bytes())
    }
    /// `sprmTDefTable`: the cell edges (twips from the left margin, one
    /// more than the cells) and one `TC80` per cell (missing ones are the
    /// default).
    pub fn def_table(edges: &[i16], tcs: &[super::Tc]) -> Vec<u8> {
        let cells = edges.len().saturating_sub(1);
        let mut body = vec![cells as u8];
        for e in edges {
            body.extend_from_slice(&e.to_le_bytes());
        }
        for tc in tcs {
            let grf = u16::from(tc.horz_merge & 3)
                | (u16::from(tc.vert_merge & 3) << 5)
                | (u16::from(tc.v_align & 3) << 7)
                | (u16::from(tc.fts_width & 7) << 9);
            body.extend_from_slice(&grf.to_le_bytes());
            body.extend_from_slice(&tc.w_width.to_le_bytes());
            for b in tc.borders {
                body.extend_from_slice(&b);
            }
        }
        let mut operand = ((body.len() + 1) as u16).to_le_bytes().to_vec();
        operand.extend(body);
        prl(0xD608, &operand)
    }
    /// `sprmTTableBorders80`: the same `Brc80` on all six table edges.
    pub fn table_borders80(brc: [u8; 4]) -> Vec<u8> {
        let mut operand = vec![0x18];
        for _ in 0..6 {
            operand.extend_from_slice(&brc);
        }
        prl(0xD605, &operand)
    }
    /// A `Brc80`: width in eighths of a point, `BrcType`, `Ico`.
    pub fn brc80(width: u8, brc_type: u8, ico: u8) -> [u8; 4] {
        [width, brc_type, ico, 0]
    }
    /// `sprmTSetBrc`: `sides` of the cells `first .. lim` get a line of `rgb`,
    /// `width` eighths of a point thick.
    pub fn set_brc(first: u8, lim: u8, sides: u8, width: u8, rgb: [u8; 3]) -> Vec<u8> {
        let [r, g, b] = rgb;
        prl(
            0xD62F,
            &[11, first, lim, sides, r, g, b, 0, width, 0x01, 0, 0],
        )
    }
    /// `sprmTSetShd`: cells `first .. lim` shaded with a solid RGB fill.
    pub fn set_shd(first: u8, lim: u8, rgb: [u8; 3]) -> Vec<u8> {
        let mut operand = vec![12, first, lim];
        operand.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 0]);
        operand.extend_from_slice(&[0, 0, 0, 0xFF]);
        operand.extend_from_slice(&1u16.to_le_bytes());
        prl(0xD62D, &operand)
    }
    /// `sprmTVertMerge`: cell `itc` of the row — 1 continues the cell
    /// above, 3 starts a merge.
    pub fn vert_merge(itc: u8, flag: u8) -> Vec<u8> {
        prl(0xD62B, &[2, itc, flag])
    }
    /// `sprmTJc` (logical): 0 leading edge, 1 centered, 2 trailing edge.
    /// `sprmTCellSpacingDefault` of a row.
    pub fn cell_spacing(tw: u16) -> Vec<u8> {
        let [low, high] = tw.to_le_bytes();
        prl(0xD633, &[6, 0, 1, 0x0F, 3, low, high])
    }
    /// `sprmTTextFlow` of cells `first .. lim`.
    pub fn text_flow(first: u8, lim: u8, flow: u16) -> Vec<u8> {
        let [low, high] = flow.to_le_bytes();
        prl(0x7629, &[first, lim, low, high])
    }
    /// `sprmTFitText` and `sprmTFCellNoWrap` of cell `itc`.
    pub fn fit_in_one_line(itc: u8) -> Vec<u8> {
        let no_wrap = prl(0xD639, &[3, itc, itc + 1, 1]);
        [prl(0xF636, &[itc, itc + 1, 1]), no_wrap].concat()
    }
    /// `sprmTCellFHideMark` of cell `itc`.
    pub fn hide_mark(itc: u8) -> Vec<u8> {
        prl(0xD642, &[3, itc, itc + 1, 1])
    }
    pub fn table_jc(jc: u16) -> Vec<u8> {
        prl(0x548A, &jc.to_le_bytes())
    }
    /// `sprmTFBiDi`: a right-to-left table.
    pub fn table_rtl(on: bool) -> Vec<u8> {
        prl(0x560B, &u16::from(on).to_le_bytes())
    }
    /// `sprmTPc`, `sprmTDxaAbs`, `sprmTDyaAbs`: a table beside the text, `x`
    /// and `y` from what the bits of `from` say.
    pub fn table_place(from: u8, x: i16, y: i16) -> Vec<u8> {
        let (x, y) = (prl(0x940E, &x.to_le_bytes()), prl(0x940F, &y.to_le_bytes()));
        [prl(0x360D, &[from]), x, y].concat()
    }
    /// How far the text stays away on the left, the right, above and below, and
    /// `sprmTFNoAllowOverlap`.
    pub fn table_room(room: [u16; 4]) -> Vec<u8> {
        let codes = [0x9410, 0x941E, 0x9411, 0x941F].into_iter().zip(room);
        let mut v = prl(0x3465, &[1]);
        v.extend(codes.flat_map(|(code, tw)| prl(code, &tw.to_le_bytes())));
        v
    }
    /// `sprmTDyaRowHeight`: positive "at least", negative "exact" (twips).
    pub fn row_height(dya: i16) -> Vec<u8> {
        prl(0x9407, &dya.to_le_bytes())
    }
    /// `sprmTTableHeader`: a header row.
    pub fn header_row(on: bool) -> Vec<u8> {
        prl(0x3404, &[u8::from(on)])
    }
    /// `sprmCFSpec`: the character stands for something else.
    pub fn special(on: bool) -> Vec<u8> {
        prl(0x0855, &[u8::from(on)])
    }
    /// `sprmCFSpec` and `sprmCPicLocation`: the picture at `at` in the Data
    /// stream.
    pub fn picture(at: u32) -> Vec<u8> {
        let mut v = special(true);
        v.extend(prl(0x6A03, &at.to_le_bytes()));
        v
    }
    /// `sprmCFSpec`, `sprmCFData` and `sprmCPicLocation`: what a field keeps at
    /// `at` in the Data stream.
    pub fn field_data(at: u32) -> Vec<u8> {
        [picture(at), prl(0x0806, &[1])].concat()
    }
    /// `sprmCSymbol`: character `xchar` of font `ftc`.
    pub fn symbol(ftc: u16, xchar: u16) -> Vec<u8> {
        prl(0x6A09, &[ftc.to_le_bytes(), xchar.to_le_bytes()].concat())
    }
    /// `sprmPIlfo`: list membership.
    pub fn list(ilfo: i16) -> Vec<u8> {
        prl(0x460B, &ilfo.to_le_bytes())
    }
    /// `sprmPIlvl`: the level (from 0; 12 = no number).
    pub fn list_level(ilvl: u8) -> Vec<u8> {
        prl(0x260A, &[ilvl])
    }
    /// `sprmPBrcTop80` (0), leading, bottom, trailing, `sprmPBrcBetween80`
    /// (4): a paragraph border as Word 97 wrote it.
    pub fn paragraph_border80(edge: u16, brc: [u8; 4]) -> Vec<u8> {
        prl(0x6424 + edge, &brc)
    }
    /// `sprmPBrcTop` … `sprmPBrcBetween`: the same with an RGB colour.
    pub fn paragraph_border(edge: u16, brc: [u8; 8]) -> Vec<u8> {
        prl(0xC64E + edge, &[&[8u8][..], &brc].concat())
    }
    /// `sprmPShd`: clear shading in `rgb`.
    pub fn paragraph_shading([r, g, b]: [u8; 3]) -> Vec<u8> {
        prl(0xC64D, &[10, 0, 0, 0, 0xFF, r, g, b, 0, 0, 0])
    }
    /// `sprmPShd80`.
    pub fn paragraph_shading80(shd: u16) -> Vec<u8> {
        prl(0x442D, &shd.to_le_bytes())
    }
    /// `sprmCShd`: clear shading in `rgb` behind text.
    pub fn char_shading([r, g, b]: [u8; 3]) -> Vec<u8> {
        prl(0xCA71, &[10, 0, 0, 0, 0xFF, r, g, b, 0, 0, 0])
    }
    /// The `PChgTabsAdd` of `stops` (position, `TBD`).
    fn added_tabs(stops: &[(i16, u8)]) -> Vec<u8> {
        let mut v = vec![stops.len() as u8];
        v.extend(stops.iter().flat_map(|(at, _)| at.to_le_bytes()));
        v.extend(stops.iter().map(|(_, tbd)| tbd));
        v
    }
    /// `sprmPChgTabsPapx`: take away the stops at `gone`, add `stops`.
    pub fn tabs_papx(gone: &[i16], stops: &[(i16, u8)]) -> Vec<u8> {
        let mut v = vec![gone.len() as u8];
        v.extend(gone.iter().flat_map(|at| at.to_le_bytes()));
        v.extend(added_tabs(stops));
        v.insert(0, v.len() as u8);
        prl(0xC60D, &v)
    }
    /// `sprmPChgTabs`: take away the stops near `gone` (position, reach),
    /// add `stops`; its size byte is `cb`, or the real size.
    pub fn tabs(gone: &[(i16, i16)], stops: &[(i16, u8)], cb: Option<u8>) -> Vec<u8> {
        let mut v = vec![gone.len() as u8];
        v.extend(gone.iter().flat_map(|(at, _)| at.to_le_bytes()));
        v.extend(gone.iter().flat_map(|(_, reach)| reach.to_le_bytes()));
        v.extend(added_tabs(stops));
        v.insert(0, cb.unwrap_or(v.len() as u8));
        prl(0xC615, &v)
    }
    /// `sprmPFDyaBeforeAuto`, `sprmPFDyaAfterAuto`.
    pub fn auto_spacing(before: bool, after: bool) -> Vec<u8> {
        let mut v = prl(0x245B, &[u8::from(before)]);
        v.extend(prl(0x245C, &[u8::from(after)]));
        v
    }
    /// `sprmPFContextualSpacing`.
    pub fn contextual_spacing(on: bool) -> Vec<u8> {
        prl(0x246D, &[u8::from(on)])
    }
    /// `sprmPFNoLineNumb`, `sprmPFNoAutoHyph`.
    pub fn no_line_number_no_hyphens() -> Vec<u8> {
        let mut v = prl(0x240C, &[1]);
        v.extend(prl(0x242A, &[1]));
        v
    }
    /// `sprmSXaPage` / `sprmSYaPage` (twips).
    pub fn page_size(w: u16, h: u16) -> Vec<u8> {
        let mut v = prl(0xB01F, &w.to_le_bytes());
        v.extend(prl(0xB020, &h.to_le_bytes()));
        v
    }
    /// `sprmSDxaLeft` / `Right`, `sprmSDyaTop` / `Bottom` (twips).
    pub fn margins(left: u16, right: u16, top: i16, bottom: i16) -> Vec<u8> {
        let mut v = prl(0xB021, &left.to_le_bytes());
        v.extend(prl(0xB022, &right.to_le_bytes()));
        v.extend(prl(0x9023, &top.to_le_bytes()));
        v.extend(prl(0x9024, &bottom.to_le_bytes()));
        v
    }
    /// `sprmSDzaGutter` (twips) and `sprmSFRTLGutter`.
    pub fn gutter(tw: u16, on_the_right: bool) -> Vec<u8> {
        let mut v = prl(0xB025, &tw.to_le_bytes());
        v.extend(prl(0x322A, &[u8::from(on_the_right)]));
        v
    }
    /// `sprmSCcolumns` with its raw operand: ONE LESS than the columns.
    pub fn columns(count_less_one: u16) -> Vec<u8> {
        prl(0x500B, &count_less_one.to_le_bytes())
    }
    /// `sprmSDxaColumns`: the space between evenly spaced columns.
    pub fn column_gap(tw: u16) -> Vec<u8> {
        prl(0x900C, &tw.to_le_bytes())
    }
    /// `sprmSFEvenlySpaced`.
    pub fn evenly_spaced(on: bool) -> Vec<u8> {
        prl(0x3005, &[u8::from(on)])
    }
    /// `sprmSDxaColWidth`: column `i` (from 0) is `tw` wide.
    pub fn column_width(i: u8, tw: u16) -> Vec<u8> {
        let [a, b] = tw.to_le_bytes();
        prl(0xF203, &[i, a, b])
    }
    /// `sprmSDxaColSpacing`: `tw` between column `i` and the next.
    pub fn column_space(i: u8, tw: u16) -> Vec<u8> {
        let [a, b] = tw.to_le_bytes();
        prl(0xF204, &[i, a, b])
    }
    /// `sprmSLBetween`: the line between the columns.
    pub fn line_between(on: bool) -> Vec<u8> {
        prl(0x3019, &[u8::from(on)])
    }
    /// `sprmSFBiDi`: a right-to-left section.
    pub fn rtl_section(on: bool) -> Vec<u8> {
        prl(0x3228, &[u8::from(on)])
    }
    /// `sprmSBkc`: 0 continuous, 2 new page, 3 even, 4 odd.
    pub fn section_start(bkc: u8) -> Vec<u8> {
        prl(0x3009, &[bkc])
    }
    /// `sprmSVjc`: 0 top, 1 centre, 2 justified, 3 bottom.
    pub fn vertical_alignment(vjc: u8) -> Vec<u8> {
        prl(0x301A, &[vjc])
    }
    /// `sprmSFTitlePage`.
    pub fn free_in_a_form(on: bool) -> Vec<u8> {
        prl(0x3006, &[u8::from(on)])
    }
    pub fn title_page(on: bool) -> Vec<u8> {
        prl(0x300A, &[u8::from(on)])
    }
    /// `sprmSNfcPgn` (an MSONFC: 1 upper roman, 2 lower roman …), and the
    /// number the section starts at, when it does (`sprmSFPgnRestart`,
    /// `sprmSPgnStart97`).
    pub fn page_numbers(nfc: u8, start: Option<u16>) -> Vec<u8> {
        let mut v = prl(0x300E, &[nfc]);
        if let Some(start) = start {
            v.extend(prl(0x3011, &[1]));
            v.extend(prl(0x501C, &start.to_le_bytes()));
        }
        v
    }
    /// `sprmSiHeadingPgn`, the heading the chapters begin with, and
    /// `sprmScnsPgn` (a CNS: 0 hyphen, 1 period, 2 colon, 3 em, 4 en dash).
    pub fn page_chapters(level: u8, sign: Option<u8>) -> Vec<u8> {
        let mut v = prl(0x3001, &[level]);
        if let Some(sign) = sign {
            v.extend(prl(0x3000, &[sign]));
        }
        v
    }
    /// `sprmSNLnnMod` (a number every so many lines), `sprmSLnc` (0 each
    /// page, 1 each section, 2 continuous), `sprmSDxaLnn` (twips) and
    /// `sprmSLnnMin` (ONE LESS than the first number).
    pub fn line_numbers(every: u16, lnc: u8, distance: i16, first_less_one: u16) -> Vec<u8> {
        let mut v = prl(0x5015, &every.to_le_bytes());
        v.extend(prl(0x3013, &[lnc]));
        v.extend(prl(0x9016, &distance.to_le_bytes()));
        v.extend(prl(0x501B, &first_less_one.to_le_bytes()));
        v
    }
    /// `sprmSBrcTop80` (0) … `sprmSBrcRight80` (3): a page border.
    pub fn page_border80(edge: u16, brc: [u8; 4]) -> Vec<u8> {
        prl(0x702B + edge, &brc)
    }
    /// `sprmSPgbProp`: pages (3 bits), depth (2), offset from (3).
    pub fn page_border_properties(operand: u16) -> Vec<u8> {
        prl(0x522F, &operand.to_le_bytes())
    }
    /// `sprmCFBold` with a raw ToggleOperand (0x80 "the style's value",
    /// 0x81 "the opposite of the style's value").
    pub fn bold_operand(operand: u8) -> Vec<u8> {
        prl(0x0835, &[operand])
    }
    /// `sprmCFItalic` with a raw ToggleOperand.
    pub fn italic_operand(operand: u8) -> Vec<u8> {
        prl(0x0836, &[operand])
    }
    /// `sprmCFCaps`.
    pub fn caps(on: bool) -> Vec<u8> {
        prl(0x083B, &[u8::from(on)])
    }
    /// `sprmCFSmallCaps`.
    pub fn small_caps(on: bool) -> Vec<u8> {
        prl(0x083A, &[u8::from(on)])
    }
    /// `sprmCFVanish` with a raw ToggleOperand.
    pub fn hidden_operand(operand: u8) -> Vec<u8> {
        prl(0x083C, &[operand])
    }
    /// `sprmCDxaSpace`: character spacing in twips.
    pub fn char_spacing(twips: i16) -> Vec<u8> {
        prl(0x8840, &twips.to_le_bytes())
    }
    /// `sprmCCharScale`: percent.
    pub fn char_scale(percent: u16) -> Vec<u8> {
        prl(0x4852, &percent.to_le_bytes())
    }
    /// `sprmCHpsPos`: half-points above the baseline.
    pub fn char_position(half_points: i16) -> Vec<u8> {
        prl(0x4845, &half_points.to_le_bytes())
    }
    /// `sprmCIss`: 0 normal, 1 superscript, 2 subscript.
    pub fn vert_align(iss: u8) -> Vec<u8> {
        prl(0x2A48, &[iss])
    }
    /// `sprmCHighlight`: an Ico (7 = yellow).
    pub fn highlight(ico: u8) -> Vec<u8> {
        prl(0x2A0C, &[ico])
    }
    /// `sprmCIstd`: the run's character style.
    pub fn char_style(istd: u16) -> Vec<u8> {
        prl(0x4A30, &istd.to_le_bytes())
    }
    /// `sprmCRgFtc0`: the ASCII font (an index into the font table).
    pub fn font(ftc: u16) -> Vec<u8> {
        prl(0x4A4F, &ftc.to_le_bytes())
    }
    /// `sprmCFtcBi`: the complex-script font.
    pub fn font_cs(ftc: u16) -> Vec<u8> {
        prl(0x4A5E, &ftc.to_le_bytes())
    }
    /// `sprmPIstd`: the paragraph style (overrides the PAPX's istd).
    pub fn paragraph_style(istd: u16) -> Vec<u8> {
        prl(0x4600, &istd.to_le_bytes())
    }
    /// `sprmPFKeep`.
    pub fn keep_lines(on: bool) -> Vec<u8> {
        prl(0x2405, &[u8::from(on)])
    }
    /// `sprmPFKeepFollow`.
    pub fn keep_next(on: bool) -> Vec<u8> {
        prl(0x2406, &[u8::from(on)])
    }
    /// `sprmPFPageBreakBefore`.
    pub fn page_break_before(on: bool) -> Vec<u8> {
        prl(0x2407, &[u8::from(on)])
    }
    /// `sprmPFWidowControl`.
    pub fn widow_control(on: bool) -> Vec<u8> {
        prl(0x2431, &[u8::from(on)])
    }
    /// `sprmPOutLvl`: 0-8, 9 body text.
    pub fn outline_level(lvl: u8) -> Vec<u8> {
        prl(0x2640, &[lvl])
    }
}

/// The fonts of [`styled_sample`], by `ftc`.
pub const SAMPLE_FONTS: [&str; 3] = ["Times New Roman", "Arial", "Simplified Arabic"];
/// The paragraph texts of [`styled_sample`].
pub const SAMPLE_TEXTS: [&str; 4] = [
    "Plain body text",
    "Chapter One",
    "Before quoted after",
    "Left to right",
];

/// A styled document (issue #575): Normal (`istd` 0) is right-to-left
/// with 8 pt after and 1.15-line spacing, in 12 pt Arial (14 pt
/// Simplified Arabic for complex script); heading 1 (`istd` 1, based on
/// Normal, followed by Normal) keeps with the next paragraph, has 12 pt
/// before and an outline level, in bold 16 pt; "Quote Char" (`istd` 15, a
/// user character style based on Default Paragraph Font, `istd` 10) is
/// italic dark red. The document defaults are Times New Roman / Simplified
/// Arabic. Paragraphs ([`SAMPLE_TEXTS`]): an unformatted Normal one, a
/// heading, a Normal one whose middle word is in "Quote Char", and a
/// Normal one made left-to-right by direct formatting.
pub fn styled_sample() -> DocSpec {
    let cat = |v: &[Vec<u8>]| v.concat();
    let mut styles: Vec<Option<StyleSpec>> = vec![None; 16];
    styles[0] = Some(StyleSpec::paragraph(
        0,
        "Normal",
        ISTD_NIL,
        cat(&[
            sprm::rtl_paragraph(true),
            sprm::space_after(160),
            sprm::line_spacing(276, true),
        ]),
        cat(&[
            sprm::font(1),
            sprm::size_half_points(24),
            sprm::font_cs(2),
            sprm::size_cs_half_points(28),
        ]),
    ));
    styles[1] = Some(StyleSpec {
        next: 0,
        ..StyleSpec::paragraph(
            1,
            "heading 1,h1",
            0,
            cat(&[
                sprm::keep_next(true),
                sprm::space_before(240),
                sprm::outline_level(0),
            ]),
            cat(&[
                sprm::bold(true),
                sprm::bold_cs(true),
                sprm::size_half_points(32),
            ]),
        )
    });
    styles[10] = Some(StyleSpec::character(
        65,
        "Default Paragraph Font",
        ISTD_NIL,
        Vec::new(),
    ));
    styles[15] = Some(StyleSpec::character(
        STI_USER,
        "Quote Char",
        10,
        cat(&[sprm::italic(true), sprm::color(0x80, 0, 0)]),
    ));
    DocSpec {
        styles: Some(StyleSheetSpec {
            ftc_ascii: 0,
            ftc_bi: 2,
            ..StyleSheetSpec::new(styles)
        }),
        fonts: SAMPLE_FONTS.iter().map(|f| f.to_string()).collect(),
        ..DocSpec::new(vec![
            Para::plain(SAMPLE_TEXTS[0]),
            Para::plain(SAMPLE_TEXTS[1]).styled(1),
            Para::new(
                vec![
                    run("Before ", Vec::new()),
                    run("quoted", sprm::char_style(15)),
                    run(" after", Vec::new()),
                ],
                Vec::new(),
            ),
            Para::new(
                vec![run(SAMPLE_TEXTS[3], Vec::new())],
                sprm::rtl_paragraph(false),
            ),
        ])
    }
}

/// A `PrcData` (2.9.209): `cbGrpprl` then the grpprl — what a
/// `sprmPHugePapx` points at in the Data stream.
pub fn prc_data(grpprl: &[u8]) -> Vec<u8> {
    let mut v = (grpprl.len() as u16).to_le_bytes().to_vec();
    v.extend_from_slice(grpprl);
    v
}

/// A `Prm0` (2.9.215): `isprm` with a one-byte operand.
pub fn prm0(isprm: u8, val: u8) -> u16 {
    (u16::from(isprm & 0x7F) << 1) | (u16::from(val) << 8)
}

/// A `Prm1` (2.9.216): the index of a `Prc`.
pub fn prm1(prc: u16) -> u16 {
    (prc << 1) | 1
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn align(v: &mut Vec<u8>, to: usize) {
    while v.len() % to != 0 {
        v.push(0);
    }
}

/// One FKP entry: bytes `[fc_start, fc_end)` formatted by `grpprl`
/// (`None` = no properties).
struct Entry<'a> {
    fc_start: u32,
    fc_end: u32,
    grpprl: Option<&'a [u8]>,
}

/// Merge per-CP byte ranges (sorted by FC) into FKP entries, filling the
/// gaps between pieces with unformatted entries so the FCs stay
/// contiguous, as an FKP's `rgfc` requires.
fn entries<'a>(mut ranges: Vec<(u32, u32, Option<&'a [u8]>)>) -> Vec<Entry<'a>> {
    ranges.sort_by_key(|r| r.0);
    let mut out: Vec<Entry<'a>> = Vec::new();
    for (s, e, g) in ranges {
        if let Some(last) = out.last_mut() {
            if last.fc_end == s && last.grpprl == g {
                last.fc_end = e;
                continue;
            }
            let gap_from = last.fc_end;
            if gap_from < s {
                out.push(Entry {
                    fc_start: gap_from,
                    fc_end: s,
                    grpprl: None,
                });
            }
        }
        out.push(Entry {
            fc_start: s,
            fc_end: e,
            grpprl: g,
        });
    }
    out
}

/// Pack `entries` into FKP pages appended to `word`; returns the bin
/// table (aFc[n + 1] + aPn[n]).
fn write_fkps(spec: &DocSpec, word: &mut Vec<u8>, entries: &[Entry<'_>], papx: bool) -> Vec<u8> {
    let max_runs = match spec.runs_per_page {
        0 if papx => 0x1D,
        0 => 0x65,
        n => n,
    };
    let per_run = if papx { 13 } else { 1 };
    let mut fcs: Vec<u32> = Vec::new();
    let mut pns: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        align(word, 512);
        let page_at = word.len();
        let mut page = vec![0u8; 512];
        /* Property data grows down from byte 511 (the crun byte). */
        let mut top = 511usize;
        let mut offsets: Vec<u8> = Vec::new();
        i += usize::from(spec.gaps && i > 0 && i + 1 < entries.len());
        let first = i;
        while i < entries.len() && offsets.len() < max_runs {
            let crun = offsets.len() + 1;
            let head = 4 * (crun + 1) + per_run * crun;
            let data: Vec<u8> = match entries[i].grpprl {
                None if !papx => Vec::new(),
                g => {
                    if papx {
                        /* PapxInFkp: cb, [cb'], GrpPrlAndIstd (a gap
                        between pieces: istd 0, no sprms). */
                        let g = g.unwrap_or(&[0, 0]);
                        let len = g.len();
                        let mut d = Vec::new();
                        if len % 2 == 1 {
                            d.push(len.div_ceil(2) as u8);
                        } else {
                            d.push(0);
                            d.push((len / 2) as u8);
                        }
                        d.extend_from_slice(g);
                        d
                    } else {
                        let g = g.unwrap_or(&[]);
                        let mut d = vec![g.len() as u8];
                        d.extend_from_slice(g);
                        d
                    }
                }
            };
            let need_top = if data.is_empty() {
                top
            } else {
                top.checked_sub(data.len()).map_or(0, |t| t & !1)
            };
            if need_top < head {
                break;
            }
            if data.is_empty() {
                offsets.push(0);
            } else {
                page[need_top..need_top + data.len()].copy_from_slice(&data);
                offsets.push((need_top / 2) as u8);
                top = need_top;
            }
            i += 1;
        }
        assert!(i > first, "an FKP entry does not fit a page");
        let crun = offsets.len();
        for (k, e) in entries[first..i].iter().enumerate() {
            put_u32(&mut page, 4 * k, e.fc_start);
        }
        put_u32(&mut page, 4 * crun, entries[i - 1].fc_end);
        for (k, off) in offsets.iter().enumerate() {
            page[4 * (crun + 1) + per_run * k] = *off;
        }
        page[511] = crun as u8;
        word.extend_from_slice(&page);
        fcs.push(entries[first].fc_start);
        pns.push((page_at / 512) as u32);
    }
    if let Some(last) = entries.last() {
        fcs.push(last.fc_end);
    }
    let mut plc = Vec::new();
    for fc in &fcs {
        plc.extend_from_slice(&fc.to_le_bytes());
    }
    for pn in &pns {
        plc.extend_from_slice(&pn.to_le_bytes());
    }
    plc
}

/// `nFib` of Word 97.
const N_FIB_97: u16 = 0x00C1;

/// Byte offset of the text in the `WordDocument` stream, and the count of
/// `FibRgFcLcb` pairs (`cbRgFcLcb`), of a file of version `n_fib`.
fn fib_shape(n_fib: u16) -> (usize, usize) {
    if n_fib == N_FIB_97 {
        (1024, 0x5D)
    } else {
        (2048, 0x88)
    }
}

/// The two streams of `spec`: `(WordDocument, table stream)`.
pub fn streams(spec: &DocSpec) -> (Vec<u8>, Vec<u8>) {
    let laid = stories::lay(spec);
    let units = units(&laid.paragraphs);
    let total = units.len() as u32;
    let (text_at, pairs) = fib_shape(spec.n_fib);
    let encodable = |u: u16| {
        char::from_u32(u32::from(u))
            .and_then(cp1252::encode)
            .is_some()
    };
    let pieces: Vec<PieceSpec> = if spec.pieces.is_empty() {
        vec![PieceSpec {
            cps: total,
            encoding: if units.iter().all(|(u, _, _)| encodable(*u)) {
                Encoding::Compressed
            } else {
                Encoding::Utf16
            },
            prm: 0,
        }]
    } else {
        spec.pieces.clone()
    };
    assert_eq!(
        pieces.iter().map(|p| p.cps).sum::<u32>(),
        total,
        "the pieces must cover the text exactly"
    );
    let order: Vec<usize> = if spec.physical_order.is_empty() {
        (0..pieces.len()).collect()
    } else {
        spec.physical_order.clone()
    };

    /* The text, piece by piece in physical order. */
    let mut word = vec![0u8; text_at];
    let mut cp_starts = Vec::with_capacity(pieces.len());
    let mut acc = 0u32;
    for p in &pieces {
        cp_starts.push(acc);
        acc += p.cps;
    }
    let mut piece_byte = vec![0u32; pieces.len()];
    /* Per CP: (byte fc, byte length). */
    let mut cp_fc = vec![(0u32, 0u32); units.len()];
    for &pi in &order {
        let p = pieces[pi];
        align(&mut word, 2);
        piece_byte[pi] = word.len() as u32;
        for k in 0..p.cps {
            let cp = (cp_starts[pi] + k) as usize;
            let u = units[cp].0;
            let at = word.len() as u32;
            match p.encoding {
                Encoding::Compressed => {
                    let b = char::from_u32(u32::from(u))
                        .and_then(cp1252::encode)
                        .expect("a compressed piece holds only Windows-1252 characters");
                    word.push(b);
                    cp_fc[cp] = (at, 1);
                }
                Encoding::Utf16 => {
                    word.extend_from_slice(&u.to_le_bytes());
                    cp_fc[cp] = (at, 2);
                }
            }
        }
    }

    /* FKPs: one range per CP, merged. */
    let chpx_ranges = units
        .iter()
        .enumerate()
        .map(|(cp, (_, g, _))| {
            let (fc, len) = cp_fc[cp];
            (fc, fc + len, Some(*g).filter(|g| !g.is_empty()))
        })
        .collect();
    /* GrpPrlAndIstd per paragraph: its istd, then its grpprl. */
    let grpprl_and_istd: Vec<Vec<u8>> = laid
        .paragraphs
        .iter()
        .map(|p| {
            let mut d = p.istd.to_le_bytes().to_vec();
            d.extend_from_slice(&p.papx);
            d
        })
        .collect();
    let papx_ranges = units
        .iter()
        .enumerate()
        .map(|(cp, (_, _, pi))| {
            let (fc, len) = cp_fc[cp];
            (fc, fc + len, Some(grpprl_and_istd[*pi].as_slice()))
        })
        .collect();
    let plc_chpx = write_fkps(spec, &mut word, &entries(chpx_ranges), false);
    let plc_papx = write_fkps(spec, &mut word, &entries(papx_ranges), true);

    /* Sepx: cb + grpprl, at even offsets. */
    let mut sepx_at = Vec::new();
    for (_, g) in &spec.sections {
        align(&mut word, 2);
        sepx_at.push(word.len() as u32);
        word.extend_from_slice(&(g.len() as u16).to_le_bytes());
        word.extend_from_slice(g);
    }

    /* The table stream. */
    let sealed = spec.password.as_ref().map(Protection::seal);
    let mut table = sealed.as_ref().map_or(Vec::new(), |s| s.header.clone());
    let clx_at = table.len();
    for g in &spec.prcs {
        table.push(0x01);
        table.extend_from_slice(&(g.len() as u16).to_le_bytes());
        table.extend_from_slice(g);
    }
    let mut plc_pcd = Vec::new();
    for s in cp_starts.iter().chain(std::iter::once(&total)) {
        plc_pcd.extend_from_slice(&s.to_le_bytes());
    }
    for (pi, p) in pieces.iter().enumerate() {
        let fc = match p.encoding {
            Encoding::Compressed => (piece_byte[pi] * 2) | 0x4000_0000,
            Encoding::Utf16 => piece_byte[pi],
        };
        let fc = fc
            + if spec.lost_pieces.contains(&pi) {
                1 << 24
            } else {
                0
            };
        plc_pcd.extend_from_slice(&0u16.to_le_bytes());
        plc_pcd.extend_from_slice(&fc.to_le_bytes());
        plc_pcd.extend_from_slice(&p.prm.to_le_bytes());
    }
    table.push(0x02);
    table.extend_from_slice(&(plc_pcd.len() as u32).to_le_bytes());
    table.extend_from_slice(&plc_pcd);
    let clx = (clx_at as u32, (table.len() - clx_at) as u32);
    let place = |table: &mut Vec<u8>, bytes: &[u8]| -> (u32, u32) {
        align(table, 2);
        let at = table.len() as u32;
        table.extend_from_slice(bytes);
        (at, bytes.len() as u32)
    };
    let bte_chpx = place(&mut table, &plc_chpx);
    let bte_papx = place(&mut table, &plc_papx);
    let sed = if spec.sections.is_empty() {
        (0, 0)
    } else {
        let mut plc = 0u32.to_le_bytes().to_vec();
        for (end, _) in &spec.sections {
            plc.extend_from_slice(&end.to_le_bytes());
        }
        for at in &sepx_at {
            plc.extend_from_slice(&0u16.to_le_bytes()); // fn
            plc.extend_from_slice(&at.to_le_bytes()); // fcSepx
            plc.extend_from_slice(&0u16.to_le_bytes()); // fnMpr
            plc.extend_from_slice(&u32::MAX.to_le_bytes()); // fcMpr
        }
        place(&mut table, &plc)
    };
    let stsh = spec
        .styles
        .as_ref()
        .map_or((0, 0), |s| place(&mut table, &s.bytes()));
    let ffn = if spec.fonts.is_empty() {
        (0, 0)
    } else {
        place(&mut table, &font_table(&spec.fonts))
    };

    /* What stands beside the main text, and the document properties: each
    written only when the spec has it. The positions that close a list of
    places in the main text lie past its end. */
    let end = laid.ccp[0] + 1;
    let mut found: Vec<(usize, (u32, u32))> = Vec::new();
    let mut put = |i: usize, bytes: Vec<u8>| {
        if !bytes.is_empty() {
            found.push((i, place(&mut table, &bytes)));
        }
    };
    if !spec.footnotes.is_empty() {
        put(2, stories::note_refs(&spec.footnotes, end));
        put(3, stories::plc(&laid.footnotes, []));
    }
    if !spec.endnotes.is_empty() {
        put(46, stories::note_refs(&spec.endnotes, end));
        put(47, stories::plc(&laid.endnotes, []));
    }
    put(11, stories::plc(&laid.headers, []));
    put(56, stories::box_texts(&laid.text_boxes, &spec.box_shapes));
    let of_headers = &spec.header_box_shapes;
    put(58, stories::box_texts(&laid.header_text_boxes, of_headers));
    let shapes = &spec.drawings;
    let anchors = [&shapes.shapes[..], &shapes.more_anchors].concat();
    put(40, art::DrawingsSpec::places(&anchors, end));
    let end_of_headers = laid.headers.last().copied().unwrap_or(0);
    let places = art::DrawingsSpec::places(&shapes.header_shapes, end_of_headers);
    put(41, places);
    put(50, shapes.content());
    if !spec.comments.is_empty() {
        put(4, stories::comment_refs(&spec.comments, end));
        put(5, stories::plc(&laid.comments, []));
        put(36, stories::authors(&spec.comment_authors));
        put(37, stories::comment_tags(&spec.comments));
        let about = spec.comments.iter().filter_map(|c| c.about.clone());
        let about: Vec<_> = about.map(|cps| (cps, None)).collect();
        let (starts, ends) = stories::bookmark_places(&about, end);
        put(42, starts);
        put(43, ends);
        if spec.n_fib != N_FIB_97 {
            put(112, stories::comment_extra(&spec.comments));
        }
    }
    if !spec.bookmarks.is_empty() {
        let names = spec.bookmarks.iter().map(|b| (b.name.as_str(), Vec::new()));
        put(21, stories::sttb(&names.collect::<Vec<_>>(), 0));
        let places = spec.bookmarks.iter().map(|b| (b.cps.clone(), b.columns));
        let (starts, ends) = stories::bookmark_places(&places.collect::<Vec<_>>(), total);
        put(22, starts);
        put(23, ends);
    }
    if !spec.reviewers.is_empty() {
        let names = spec.reviewers.iter().map(|n| (n.as_str(), Vec::new()));
        put(51, stories::sttb(&names.collect::<Vec<_>>(), 0));
    }
    if !spec.locked_fields.is_empty() {
        let text: Vec<u16> = units.iter().map(|u| u.0).collect();
        let mut from = 0;
        for (list, ccp) in [16, 18, 17, 19, 48, 57, 59].into_iter().zip(laid.ccp) {
            let part = &text[from..from + ccp as usize];
            put(list, stories::field_places(part, &spec.locked_fields));
            from += ccp as usize;
        }
    }
    put(31, spec.dop.clone());
    if !spec.lists.lists.is_empty() {
        let (lists, cb) = spec.lists.plf_lst();
        put(73, lists);
        put(74, spec.lists.plf_lfo());
        let lst = found.iter_mut().find(|(i, _)| *i == 73).expect("put");
        lst.1.1 = cb as u32;
    }

    /* The FIB. */
    put_u16(&mut word, 0x00, 0xA5EC); // wIdent
    put_u16(&mut word, 0x02, N_FIB_97); // nFib
    put_u16(&mut word, 0x06, 0x0409); // lid
    let mut flags = 0u16;
    if spec.one_table {
        flags |= 0x0200;
    }
    if spec.fast_saved {
        flags |= 0x0004;
    }
    if let Some(sealed) = &sealed {
        flags |= sealed.flags;
        put_u32(&mut word, 0x0E, sealed.l_key);
    }
    put_u16(&mut word, 0x0A, flags);
    put_u16(&mut word, 0x0C, 0x00BF); // nFibBack
    put_u16(&mut word, 0x20, 0x000E); // csw
    put_u16(&mut word, 0x3E, 0x0016); // cslw
    let len = word.len() as u32;
    put_u32(&mut word, 0x40, len); // cbMac
    // ccpText, ccpFtn, ccpHdd, ccpAtn, ccpEdn, ccpTxbx, ccpHdrTxbx.
    for (dword, ccp) in [3, 4, 5, 7, 8, 9, 10].into_iter().zip(laid.ccp) {
        put_u32(&mut word, 0x40 + dword * 4, ccp);
    }
    put_u16(&mut word, 0x98, pairs as u16);
    let known = [
        (6, sed),
        (12, bte_chpx),
        (13, bte_papx),
        (1, stsh),
        (15, ffn),
        (33, clx),
    ];
    for (i, (fc, lcb)) in known.into_iter().chain(found) {
        put_u32(&mut word, 0x9A + 8 * i, fc);
        put_u32(&mut word, 0x9A + 8 * i + 4, lcb);
    }
    /* cswNew right after the blob: nothing for Word 97, else nFibNew and
    cQuickSavesNew. */
    if spec.n_fib != N_FIB_97 {
        put_u16(&mut word, 0x9A + 8 * pairs, 2);
        put_u16(&mut word, 0x9A + 8 * pairs + 2, spec.n_fib);
    }
    if let Some(sealed) = &sealed {
        sealed.turn(&mut word, &mut table);
    }
    (word, table)
}

/// The `.doc` file of `spec`.
pub fn build(spec: &DocSpec) -> Vec<u8> {
    let (word, table) = streams(spec);
    let table_name = if spec.one_table { "1Table" } else { "0Table" };
    let mut entries: Vec<(&str, &[u8])> = vec![("WordDocument", &word), (table_name, &table)];
    let mut data = spec.data.clone();
    if let Some(password) = &spec.password {
        password.seal().cipher.apply(&mut data, 0);
    }
    if !data.is_empty() {
        entries.push(("Data", &data));
    }
    format_docx::opc::cfb::test_writer::build(&entries)
}
