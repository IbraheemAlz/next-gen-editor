// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/sections.rs
// (the section sprms). Copyright (c) 2026 ArtCraft Team and the WordCraft
// contributors. Licensed under the MIT License or the Apache License, Version
// 2.0, at your option. Changes: re-expressed onto this engine's
// `SectionProps`, every measure held to Word's page bounds; the text columns
// (their own widths, the line between), the section direction and the gutter
// (issue #729); the title page, the page numbering, the line numbers, the page
// borders and the numbering of the notes (issues #578, #873); the chapter in
// front of the page number (issue #1194). See
// THIRD-PARTY-NOTICES.md at the repository root.

//! The properties of a section ([MS-DOC] 2.6.4 Section Properties): the sprms
//! of its `Sepx` over their defaults, onto the model a `.docx` `<w:sectPr>`
//! is read into, with the same bounds.

use engine::{
    ChapterSeparator, ColumnDef, ColumnSpec, InChapter, LineNumberRestart, LineNumbering,
    MAX_COLUMNS, MAX_POINT_FIELD_TWIPS, NoteNumRestart, NotePosition, PageBorderDisplay,
    PageBorderOffset, PageBorders, PageGeometry, PageNumFormat, PageNumType, PageVAlign,
    RevisionKind, SectionChange, SectionProps, SectionType, clamp_column_count,
    fit_margins_to_text_area,
};

use crate::borders::{page_brc, page_brc80};
use crate::le::u32_at;
use crate::nfc;
use crate::props::{bool8, i16_of, u16_of};
use crate::revisions::{Authors, Change};
use crate::sprm::Prl;

const S_CNS_PGN: u16 = 0x3000;
const S_HEADING_PGN: u16 = 0x3001;
const S_BKC: u16 = 0x3009;
const S_DYA_HDR_TOP: u16 = 0xB017;
const S_DYA_HDR_BOTTOM: u16 = 0xB018;
const S_XA_PAGE: u16 = 0xB01F;
const S_YA_PAGE: u16 = 0xB020;
const S_DXA_LEFT: u16 = 0xB021;
const S_DXA_RIGHT: u16 = 0xB022;
const S_DYA_TOP: u16 = 0x9023;
const S_DYA_BOTTOM: u16 = 0x9024;
const S_DZA_GUTTER: u16 = 0xB025;
const S_F_RTL_GUTTER: u16 = 0x322A;
const S_C_COLUMNS: u16 = 0x500B;
const S_DXA_COLUMNS: u16 = 0x900C;
const S_F_EVENLY_SPACED: u16 = 0x3005;
const S_F_PROTECTED: u16 = 0x3006;
const S_DXA_COL_WIDTH: u16 = 0xF203;
const S_DXA_COL_SPACING: u16 = 0xF204;
const S_L_BETWEEN: u16 = 0x3019;
const S_F_BIDI: u16 = 0x3228;
const S_F_TITLE_PAGE: u16 = 0x300A;
const S_NFC_PGN: u16 = 0x300E;
const S_F_PGN_RESTART: u16 = 0x3011;
const S_PGN_START97: u16 = 0x501C;
const S_PGN_START: u16 = 0x7044;
const S_LNC: u16 = 0x3013;
const S_N_LNN_MOD: u16 = 0x5015;
const S_DXA_LNN: u16 = 0x9016;
const S_LNN_MIN: u16 = 0x501B;
const S_VJC: u16 = 0x301A;
const S_PGB_PROP: u16 = 0x522F;
const S_BRC_TOP80: u16 = 0x702B;
const S_BRC_LEFT80: u16 = 0x702C;
const S_BRC_BOTTOM80: u16 = 0x702D;
const S_BRC_RIGHT80: u16 = 0x702E;
const S_BRC_TOP: u16 = 0xD234;
const S_BRC_LEFT: u16 = 0xD235;
const S_BRC_BOTTOM: u16 = 0xD236;
const S_BRC_RIGHT: u16 = 0xD237;
const S_FPC: u16 = 0x303B;
const S_RNC_FTN: u16 = 0x303C;
const S_RNC_EDN: u16 = 0x303E;
const S_N_FTN: u16 = 0x503F;
const S_NFC_FTN_REF: u16 = 0x5040;
const S_N_EDN: u16 = 0x5041;
const S_NFC_EDN_REF: u16 = 0x5042;
const S_WALL: u16 = 0x3239;
const S_PROP_RMARK: u16 = 0xD243;

/// A section while its sprms are read.
#[derive(Debug, Clone)]
pub(crate) struct Sep {
    /// What a sprm sets by itself. `columns.cols` holds the widths by
    /// column index until [`Self::finish`] settles which of them count.
    props: SectionProps,
    page_restart: bool,
    /// The first page number, used when the section restarts.
    page_start: u32,
    page_format: PageNumFormat,
    /// Issue #1194 — the heading its chapters begin with, 0 for none, and what
    /// stands behind their number.
    chapter_level: u8,
    chapter_sep: ChapterSeparator,
    /// Every how many lines a number stands; 0 is no line numbers.
    line_mod: u16,
    lines: LineNumbering,
    borders: PageBorders,
    /// The page setup got changed.
    change: Change<Sep>,
}

impl Default for Sep {
    /// The defaults a `Sepx` modifies (2.6.4): US Letter, 1.25 in left and
    /// right margins, 1 in top and bottom, header and footer 0.5 in, no
    /// gutter, a new page, one left-to-right column (evenly spaced ones are
    /// half an inch apart, the English default of `sprmSDxaColumns`).
    fn default() -> Self {
        Sep {
            props: SectionProps {
                geometry: PageGeometry::from_twips(12240, 15840, 1440, 1800, 1440, 1800, 720, 720),
                section_type: SectionType::NextPage,
                columns: ColumnSpec::single(),
                ..SectionProps::default()
            },
            page_restart: false,
            page_start: 0,
            page_format: PageNumFormat::default(),
            chapter_level: 0,
            chapter_sep: ChapterSeparator::default(),
            line_mod: 0,
            lines: LineNumbering {
                count_by: 1,
                start: 0,
                distance_pt: None,
                restart: LineNumberRestart::NewPage,
            },
            borders: PageBorders::default(),
            change: Change::default(),
        }
    }
}

/// An unsigned measure (`XAS_nonNeg`): 0..=22 in, in points.
fn extent(twips: u16) -> f32 {
    f32::from(twips.min(MAX_POINT_FIELD_TWIPS as u16)) / 20.0
}

/// A signed measure of at most 22 in, in points.
fn signed(p: &Prl) -> Option<f32> {
    let bound = MAX_POINT_FIELD_TWIPS;
    i16_of(p).map(|v| i32::from(v).clamp(-bound, bound) as f32 / 20.0)
}

/// How a note numbering restarts (2.9.231 `Rnc`).
pub(crate) fn note_restart(rnc: u8) -> Option<NoteNumRestart> {
    match rnc {
        1 => Some(NoteNumRestart::EachSect),
        2 => Some(NoteNumRestart::EachPage),
        _ => None,
    }
}

/// A numbering format of the notes, unless it is the one they have anyway.
pub(crate) fn note_format(nfc: u16, usual: PageNumFormat) -> Option<PageNumFormat> {
    let format = PageNumFormat::from_token(nfc::token(u8::try_from(nfc).unwrap_or(0)));
    (format != usual).then_some(format)
}

/// The first number of the notes, unless it is 1.
pub(crate) fn note_start(n: u16) -> Option<u32> {
    (n > 1).then_some(u32::from(n))
}

impl Sep {
    /// Apply one section sprm (any other sprm is ignored).
    pub(crate) fn apply(&mut self, p: &Prl) {
        let g = &mut self.props.geometry;
        let side = |p: &Prl| {
            u16_of(p).map(|v| f32::from(v.clamp(144, MAX_POINT_FIELD_TWIPS as u16)) / 20.0)
        };
        /* Margins are held to 0..=22 in. A negative top / bottom one is
        exact (the body does not move for the header) and keeps its sign, as
        in a `.docx` (issue #872). */
        let margin = |p: &Prl| signed(p).map(f32::abs);
        let byte = || p.operand.first().copied();
        match p.op {
            S_XA_PAGE => g.width = side(p).unwrap_or(g.width),
            S_YA_PAGE => g.height = side(p).unwrap_or(g.height),
            S_DXA_LEFT => g.margin_left = margin(p).unwrap_or(g.margin_left),
            S_DXA_RIGHT => g.margin_right = margin(p).unwrap_or(g.margin_right),
            S_DYA_TOP => g.margin_top = signed(p).unwrap_or(g.margin_top),
            S_DYA_BOTTOM => g.margin_bottom = signed(p).unwrap_or(g.margin_bottom),
            S_DYA_HDR_TOP => g.header_offset = margin(p).unwrap_or(g.header_offset),
            S_DYA_HDR_BOTTOM => g.footer_offset = margin(p).unwrap_or(g.footer_offset),
            S_DZA_GUTTER => g.gutter = u16_of(p).map_or(g.gutter, extent),
            /* In a protected form this section is free (issue #1083): the
            model reads it from the section's bytes. */
            S_F_PROTECTED => {
                self.props.source_xml = (byte() == Some(1))
                    .then(|| b"<w:sectPr><w:formProt w:val=\"0\"/></w:sectPr>".to_vec());
            }
            S_F_RTL_GUTTER => g.rtl_gutter = bool8(p).unwrap_or(g.rtl_gutter),
            S_F_BIDI => self.props.bidi = bool8(p).unwrap_or(self.props.bidi),
            S_F_TITLE_PAGE => self.props.title_pg = bool8(p).unwrap_or(self.props.title_pg),
            /* SBkcOperand (2.9.235): 0 continuous, 1 new column, 2 new
            page, 3 even page, 4 odd page. A new column has no model
            equivalent: it starts a new page. */
            S_BKC => {
                self.props.section_type = match byte() {
                    Some(0) => SectionType::Continuous,
                    Some(3) => SectionType::EvenPage,
                    Some(4) => SectionType::OddPage,
                    _ => SectionType::NextPage,
                };
            }
            S_C_COLUMNS | S_DXA_COLUMNS | S_F_EVENLY_SPACED | S_L_BETWEEN | S_DXA_COL_WIDTH
            | S_DXA_COL_SPACING => self.column_sprm(p),
            S_NFC_PGN => {
                self.page_format = PageNumFormat::from_token(nfc::token(byte().unwrap_or(0)));
            }
            S_HEADING_PGN => self.chapter_level = byte().unwrap_or(0),
            /* CNS (2.9.34). */
            S_CNS_PGN => {
                self.chapter_sep = match byte() {
                    Some(1) => ChapterSeparator::Period,
                    Some(2) => ChapterSeparator::Colon,
                    Some(3) => ChapterSeparator::EmDash,
                    Some(4) => ChapterSeparator::EnDash,
                    _ => ChapterSeparator::Hyphen,
                };
            }
            S_F_PGN_RESTART => self.page_restart = bool8(p).unwrap_or(self.page_restart),
            S_PGN_START97 => self.page_start = u16_of(p).map_or(self.page_start, u32::from),
            S_PGN_START => self.page_start = u32_at(p.operand, 0).unwrap_or(self.page_start),
            S_LNC => {
                self.lines.restart = match byte() {
                    Some(1) => LineNumberRestart::NewSection,
                    Some(2) => LineNumberRestart::Continuous,
                    _ => LineNumberRestart::NewPage,
                };
            }
            S_N_LNN_MOD => self.line_mod = u16_of(p).unwrap_or(self.line_mod),
            /* 0 is the distance Word chooses. */
            S_DXA_LNN => self.lines.distance_pt = u16_of(p).filter(|&v| v > 0).map(extent),
            S_LNN_MIN => {
                self.lines.start =
                    u16_of(p).map_or(0, |v| u32::from(v).min(LineNumbering::MAX_START_AT));
            }
            /* Issue #1080 — Vjc (2.9.344). */
            S_VJC => {
                self.props.v_align = match p.operand.first() {
                    Some(1) => PageVAlign::Center,
                    Some(2) => PageVAlign::Both,
                    Some(3) => PageVAlign::Bottom,
                    _ => PageVAlign::Top,
                };
            }
            S_PGB_PROP | S_BRC_TOP80 | S_BRC_LEFT80 | S_BRC_BOTTOM80 | S_BRC_RIGHT80
            | S_BRC_TOP | S_BRC_LEFT | S_BRC_BOTTOM | S_BRC_RIGHT => self.border_sprm(p),
            S_WALL => {
                let mut change = std::mem::take(&mut self.change);
                change.wall(bool8(p), || self.clone());
                self.change = change;
            }
            S_PROP_RMARK => self.change.mark(p),
            _ => self.note_sprm(p),
        }
    }

    fn column_sprm(&mut self, p: &Prl) {
        let columns = &mut self.props.columns;
        match p.op {
            /* The operand is one less than the number of columns (at most
            43); whatever it says is held to the model's limit. */
            S_C_COLUMNS => {
                if let Some(v) = u16_of(p) {
                    columns.count = clamp_column_count(u64::from(v) + 1);
                }
            }
            S_DXA_COLUMNS => columns.gutter_pt = u16_of(p).map_or(columns.gutter_pt, extent),
            S_F_EVENLY_SPACED => columns.equal_width = bool8(p).unwrap_or(columns.equal_width),
            S_L_BETWEEN => columns.separator = bool8(p).unwrap_or(columns.separator),
            /* SDxaColWidthOperand / SDxaColSpacingOperand: the column's
            index (u8), then its width / the space after it (twips). */
            _ => {
                let index = p.operand.first().copied().map(usize::from);
                let (Some(i), Some(v)) = (index, crate::le::u16_at(p.operand, 1)) else {
                    return;
                };
                if i >= MAX_COLUMNS {
                    return;
                }
                let cols = &mut columns.cols;
                if cols.len() <= i {
                    cols.resize(i + 1, ColumnDef::default());
                }
                if p.op == S_DXA_COL_WIDTH {
                    cols[i].width_pt = extent(v);
                } else {
                    cols[i].space_pt = extent(v);
                }
            }
        }
    }

    /// Issue #873 — the page borders: an edge is a `Brc80`, or a `Brc`
    /// behind its size.
    fn border_sprm(&mut self, p: &Prl) {
        let new = || page_brc(p.operand.get(1..)?);
        let old = || page_brc80(p.operand);
        let b = &mut self.borders;
        let (slot, edge) = match p.op {
            S_BRC_TOP80 => (&mut b.top, old()),
            S_BRC_LEFT80 => (&mut b.left, old()),
            S_BRC_BOTTOM80 => (&mut b.bottom, old()),
            S_BRC_RIGHT80 => (&mut b.right, old()),
            S_BRC_TOP => (&mut b.top, new()),
            S_BRC_LEFT => (&mut b.left, new()),
            S_BRC_BOTTOM => (&mut b.bottom, new()),
            S_BRC_RIGHT => (&mut b.right, new()),
            /* SPgbPropOperand (2.9.255): pgbApplyTo (3 bits), pgbPageDepth
            (2), pgbOffsetFrom (3). */
            _ => {
                let v = p.operand.first().copied().unwrap_or(0);
                b.display = match v & 0x07 {
                    1 => PageBorderDisplay::FirstPage,
                    2 => PageBorderDisplay::NotFirstPage,
                    _ => PageBorderDisplay::AllPages,
                };
                b.z_back = v >> 3 & 0x03 == 1;
                b.offset_from = match v >> 5 {
                    1 => PageBorderOffset::Page,
                    _ => PageBorderOffset::Text,
                };
                return;
            }
        };
        b.has_art |= edge.as_ref().is_some_and(|(_, art)| *art);
        *slot = edge.map(|(stroke, _)| stroke);
    }

    /// Issue #578 — how this section numbers its notes. What Word does
    /// anyway stays unsaid.
    fn note_sprm(&mut self, p: &Prl) {
        let byte = p.operand.first().copied().unwrap_or(0);
        let (footnotes, endnotes) = (
            &mut self.props.footnote_props,
            &mut self.props.endnote_props,
        );
        match p.op {
            /* SFpcOperand (2.9.246): 2 is beneath the text. */
            S_FPC => footnotes.position = (byte == 2).then_some(NotePosition::BeneathText),
            S_RNC_FTN => footnotes.num_restart = note_restart(byte),
            S_RNC_EDN => endnotes.num_restart = note_restart(byte),
            S_N_FTN => footnotes.num_start = u16_of(p).and_then(note_start),
            S_N_EDN => endnotes.num_start = u16_of(p).and_then(note_start),
            S_NFC_FTN_REF => {
                footnotes.num_format =
                    u16_of(p).and_then(|nfc| note_format(nfc, PageNumFormat::Decimal));
            }
            S_NFC_EDN_REF => {
                endnotes.num_format =
                    u16_of(p).and_then(|nfc| note_format(nfc, PageNumFormat::LowerRoman));
            }
            _ => {}
        }
    }

    /// The section. Margins that leave no text area are scaled back, the
    /// repair the `.docx` reader makes (`fit_margins_to_text_area`), and the
    /// columns become the model's: explicit widths only while the columns
    /// are not evenly spaced and every one of them has its width (the format
    /// requires it; with one missing the columns are equal).
    pub(crate) fn finish(self, authors: &Authors) -> SectionProps {
        let mut props = self.props;
        /* What stands in front of the wall holds no wall of its own. */
        props.change = self.change.made().map(|(was, by)| {
            Box::new(SectionChange {
                revision: authors.record(RevisionKind::FormatChange, by),
                before: was.clone().finish(authors),
            })
        });
        fit_margins_to_text_area(&mut props.geometry);
        let read = std::mem::take(&mut props.columns);
        let explicit = read
            .cols
            .get(..usize::from(read.count))
            .filter(|cols| !read.equal_width && cols.iter().all(|c| c.width_pt > 0.0));
        let settled = match explicit {
            Some(cols) => ColumnSpec::uneven(cols.to_vec(), read.gutter_pt),
            None => ColumnSpec::equal(read.count, read.gutter_pt),
        };
        props.columns = ColumnSpec {
            separator: read.separator,
            ..settled
        };
        props.page_num = PageNumType {
            start: self.page_restart.then_some(self.page_start),
            format: self.page_format,
            chapter: (1..=9).contains(&self.chapter_level).then_some(InChapter {
                level: self.chapter_level,
                separator: self.chapter_sep,
            }),
        };
        props.line_numbering = (self.line_mod > 0).then(|| LineNumbering {
            count_by: u32::from(self.line_mod).min(LineNumbering::MAX_COUNT_BY),
            ..self.lines
        });
        props.page_borders = self.borders.is_visible().then_some(self.borders);
        for notes in [&mut props.footnote_props, &mut props.endnote_props] {
            /* A numbering that starts anew starts with 1 (2.6.4 sprmSNFtn:
            the first number counts for a continuous one). */
            if notes.num_restart.is_some() {
                notes.num_start = None;
            }
        }
        props
    }
}
