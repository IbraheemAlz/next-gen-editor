// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/lib.rs
// (the `walk` over the main document and its paragraph / run assembly).
// Copyright (c) 2026 ArtCraft Team and the WordCraft contributors.
// Licensed under the MIT License or the Apache License, Version 2.0, at your
// option. Changes: walks the pieces in CP order (no per-character search);
// one FKP run's character formatting is cached; the piece Prm applies to the
// paragraph mark's properties too (2.4.6.2); fields keep their cached result
// as plain text; special characters map onto this engine's model through the
// `engine::text_input` rules (line break U+2028, page break U+000C, nothing
// XML 1.0 cannot carry); inline objects, notes and lists are counted for the
// import report instead of modelled; every paragraph mark records its table
// structure (issue #576, `table.rs`); bounded by a character budget and a
// paragraph cap; each paragraph is formatted through its style
// (`PapxInFkp.istd`) and the engine's one style cascade, each run through its
// character style (issue #575). See THIRD-PARTY-NOTICES.md at the
// repository root.

//! The main-document walk: characters of CPs `[0, ccpText)` in order,
//! split into paragraphs at their marks, each character carrying its direct
//! formatting ([MS-DOC] 2.4.1 Retrieving Text, 2.4.2 Determining Paragraph
//! Boundaries, 2.4.6.1 Direct Character Formatting, 2.4.6.2 Direct
//! Paragraph Formatting), on top of the paragraph and character styles
//! ([`crate::styles`]): a paragraph keeps its style id and its direct
//! formatting (`direct_overrides`), its `props` are the engine's cascade of
//! the two (`engine::StyleCascade`, as for a `.docx` paragraph); a run's
//! span is its character style chain plus its direct formatting.

use engine::text_input::{LINE_BREAK, PAGE_BREAK, REPLACEMENT};
use engine::{Paragraph, SpanStyle, StyleCascade, StyleRun, TextDirection};

use crate::error::DocError;
use crate::fkp::Bins;
use crate::le::{u16_at, u32_at};
use crate::piece::{Piece, PieceTable, PrmRef, char_in_piece};
use crate::props::{CharProps, ParaProps};
use crate::sprm::{Prl, SGC_CHARACTER, SGC_PARAGRAPH, SGC_TABLE, prls, sprm_of_isprm};
use crate::styles::StyleSheet;
use crate::table::{MarkKind, TableMark};
use crate::tap::Tap;

/// Most characters materialised from one document, whatever its stream
/// claims: well above any real document (Word's own text limit for a .doc
/// is far lower in practice), small enough for the worker's memory budget.
pub const MAX_TEXT_CHARS: u64 = 32 << 20;
/// Most paragraphs one import creates (each one costs a model paragraph;
/// a 500-page document has about ten thousand).
pub const MAX_PARAGRAPHS: usize = 200_000;
/// Fields nest at most this deep before the extra levels are only counted.
const MAX_FIELD_DEPTH: usize = 64;
/// `sprmPHugePapx` (2.6.2): the paragraph's properties live in the Data
/// stream.
const P_HUGE_PAPX: u16 = 0x6646;
/// A chain of `sprmPHugePapx` is followed at most this many times (the
/// specification requires it to end; a hostile file need not).
const MAX_HUGE_PAPX_HOPS: usize = 4;

/// Everything the walk reads.
pub(crate) struct Walk<'a> {
    pub(crate) word: &'a [u8],
    pub(crate) pieces: &'a PieceTable,
    pub(crate) chpx: &'a Bins,
    pub(crate) papx: &'a Bins,
    /// The `Data` stream (empty when the file has none): where a
    /// `sprmPHugePapx` keeps a paragraph's properties.
    pub(crate) data: &'a [u8],
    /// The CPs at which sections end, ascending: the section mark (0x0C)
    /// just before each is a paragraph mark, not a page break.
    pub(crate) sect_ends: &'a [u32],
    /// The paragraph / character styles and the font table.
    pub(crate) styles: &'a StyleSheet,
}

/// What the walk could not model, counted for the import report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Skipped {
    pub(crate) list_paragraphs: u32,
    pub(crate) objects: u32,
    pub(crate) fields: u32,
}

/// A paragraph and the CP just past its mark.
pub(crate) struct ParaOut {
    pub(crate) paragraph: Paragraph,
    pub(crate) end_cp: u32,
    /// Its table depth and what its mark ends ([`crate::table`]).
    pub(crate) mark: TableMark,
    /// A row mark's table properties.
    pub(crate) tap: Option<Box<Tap>>,
}

/// One paragraph being assembled.
#[derive(Default)]
struct ParaBuild {
    text: String,
    /// `(start, end, props)` byte ranges in `text`, in order, adjacent
    /// equal ones merged.
    runs: Vec<(u32, u32, CharProps)>,
}

impl ParaBuild {
    fn push(&mut self, c: char, props: &CharProps) {
        let start = self.text.len() as u32;
        self.text.push(c);
        let end = self.text.len() as u32;
        match self.runs.last_mut() {
            Some((_, e, p)) if *e == start && p == props => *e = end,
            _ => self.runs.push((start, end, props.clone())),
        }
    }

    /// The paragraph, formatted by `pp` (its direct formatting, not yet
    /// finished) on its style, its runs by their character formatting and
    /// `mark` (the paragraph mark's own, `Paragraph::mark_style`).
    fn finish(
        self,
        pp: ParaProps,
        mark: &CharProps,
        styles: &StyleSheet,
        cascade: &StyleCascade<'_>,
    ) -> Paragraph {
        let style_id = styles.paragraph_style_id(pp.istd);
        /* The direction the style gives decides a physical
        justification's side (`ParaProps::finish`). */
        let inherited = cascade.para(&styles.para_defaults, style_id.as_deref());
        let direct = pp
            .finish(inherited.direction == Some(TextDirection::Rtl))
            .props;
        /* What a run shows without its own formatting: the document
        defaults, the paragraph style chain and its character style (0x81
        turns it around). */
        let para_run = cascade.run(&styles.run_defaults, style_id.as_deref());
        let span_of = |p: &CharProps| {
            let base = styles.character_base(p.istd);
            let shown = cascade.text_style(&para_run, Some(&base));
            p.resolve(&base, &shown, &styles.fonts)
        };
        let mut spans: Vec<StyleRun> = Vec::new();
        for (start, end, p) in self.runs {
            let style = span_of(&p);
            if style == SpanStyle::default() {
                continue;
            }
            match spans.last_mut() {
                Some(last) if last.end == start && last.style == style => last.end = end,
                _ => spans.push(StyleRun { start, end, style }),
            }
        }
        let mark_style = span_of(mark);
        let mut paragraph = Paragraph {
            text: self.text,
            spans,
            style_id,
            direct_overrides: direct,
            mark_style: (mark_style != SpanStyle::default()).then(|| Box::new(mark_style)),
            ..Paragraph::default()
        };
        cascade.recompute(&mut paragraph, &styles.para_defaults);
        paragraph
    }
}

/// Apply a piece's `Prm` sprms of group `sgc` through `f`.
pub(crate) fn for_prm_sprms(prm: PrmRef<'_>, sgc: u8, mut f: impl FnMut(&Prl)) {
    match prm {
        PrmRef::None => {}
        PrmRef::Short { isprm, val } => {
            if let Some(op) = sprm_of_isprm(isprm) {
                let operand = [val];
                let p = Prl {
                    op,
                    operand: &operand,
                };
                if p.sgc() == sgc {
                    f(&p);
                }
            }
        }
        PrmRef::Grpprl(g) => prls(g).filter(|p| p.sgc() == sgc).for_each(|p| f(&p)),
    }
}

/// The character formatting of one FKP run inside one piece, cached while
/// consecutive characters stay inside it.
struct CharCache {
    piece: usize,
    fc_start: u32,
    fc_end: u32,
    props: CharProps,
}

impl Walk<'_> {
    /// The direct character formatting at byte `fc` of piece `pi`: the
    /// FKP's Chpx, then the piece's Prm (2.4.6.1).
    fn char_props(
        &self,
        cache: &mut Option<CharCache>,
        pi: usize,
        piece: &Piece,
        fc: u32,
    ) -> CharProps {
        if let Some(c) = cache
            && c.piece == pi
            && (c.fc_start..c.fc_end).contains(&fc)
        {
            return c.props.clone();
        }
        let mut props = CharProps::default();
        let run = self.chpx.lookup(self.word, fc);
        if let Some(run) = run {
            for p in prls(run.grpprl).filter(|p| p.sgc() == SGC_CHARACTER) {
                props.apply(&p);
            }
        }
        for_prm_sprms(self.pieces.prm(piece), SGC_CHARACTER, |p| props.apply(p));
        let (fc_start, fc_end) = run.map_or((fc, fc + 1), |r| (r.fc_start, r.fc_end));
        *cache = Some(CharCache {
            piece: pi,
            fc_start,
            fc_end,
            props: props.clone(),
        });
        props
    }

    /// The grpprl of a PapxInFkp. When its first Prl is
    /// `sprmPHugePapx` (2.6.2), the paragraph's properties are the grpprl
    /// of the `PrcData` (2.9.209: `cbGrpprl`, a signed size, then the
    /// grpprl) at that offset of the Data stream — the rest of the
    /// in-page grpprl is not processed; a Huge PAPX anywhere else is
    /// ignored. A row mark of a wide table needs this: its cell
    /// definitions do not fit an FKP page. What cannot be read leaves the
    /// in-page grpprl.
    pub(crate) fn papx_grpprl<'w>(&'w self, grpprl: &'w [u8]) -> &'w [u8] {
        let mut g = grpprl;
        for _ in 0..MAX_HUGE_PAPX_HOPS {
            let Some(p) = prls(g).next() else { break };
            if p.op != P_HUGE_PAPX {
                break;
            }
            let Some(at) = u32_at(p.operand, 0).map(|v| v as usize) else {
                break;
            };
            let Some(cb) = u16_at(self.data, at).and_then(|v| usize::try_from(v as i16).ok())
            else {
                break;
            };
            let Some(next) = at
                .checked_add(2)
                .and_then(|from| self.data.get(from..from.checked_add(cb)?))
            else {
                break;
            };
            g = next;
        }
        g
    }

    /// The direct paragraph formatting of the paragraph whose mark is the
    /// byte at `fc_mark` in `piece`: the FKP's PapxInFkp (its style, then
    /// its sprms), then the piece's Prm (2.4.6.2). Not finished: the
    /// justification waits for the style's direction.
    fn para_props(&self, piece: &Piece, fc_mark: u32) -> ParaProps {
        let mut pp = ParaProps::default();
        if let Some(run) = self.papx.lookup(self.word, fc_mark) {
            pp.istd = run.istd;
            for p in prls(self.papx_grpprl(run.grpprl)).filter(|p| p.sgc() == SGC_PARAGRAPH) {
                pp.apply(&p);
            }
        }
        for_prm_sprms(self.pieces.prm(piece), SGC_PARAGRAPH, |p| pp.apply(p));
        pp
    }

    /// The table properties a row mark at byte `fc_mark` of `piece`
    /// carries: the table sprms of its PapxInFkp, then of the piece's
    /// Prm (2.4.3: "the properties of each row mark MUST define the cells
    /// for that table row").
    fn tap(&self, piece: &Piece, fc_mark: u32) -> Tap {
        let mut tap = Tap::default();
        if let Some(run) = self.papx.lookup(self.word, fc_mark) {
            for p in prls(self.papx_grpprl(run.grpprl)).filter(|p| p.sgc() == SGC_TABLE) {
                tap.apply(&p);
            }
        }
        for_prm_sprms(self.pieces.prm(piece), SGC_TABLE, |p| tap.apply(p));
        tap
    }

    /// Walk CPs `[0, ccp_text)`.
    pub(crate) fn run(&self, ccp_text: u32) -> Result<(Vec<ParaOut>, Skipped), DocError> {
        let budget_max = (self.word.len() as u64).min(MAX_TEXT_CHARS);
        let mut budget = budget_max;
        let mut out: Vec<ParaOut> = Vec::new();
        let mut skipped = Skipped::default();
        let mut pb = ParaBuild::default();
        let mut cache: Option<CharCache> = None;
        /* The engine's cascade over the imported styles, built once. */
        let cascade = self.styles.cascade();
        /* One entry per open field: `true` once its separator was seen
        (the cached result shows), `false` in its instruction part. */
        let mut fields: Vec<bool> = Vec::new();
        let mut overflow_depth = 0usize;
        let mut cp_reached = 0u32;
        for (pi, piece) in self.pieces.pieces().iter().enumerate() {
            if piece.cp_start >= ccp_text {
                break;
            }
            let end = piece.cp_end.min(ccp_text);
            let mut cp = piece.cp_start;
            while cp < end {
                /* A piece whose bytes run past the stream end ends here:
                the rest of it is not in the file. */
                let Some((c, units)) = char_in_piece(self.word, piece, cp - piece.cp_start) else {
                    break;
                };
                if budget == 0 {
                    return Err(DocError::TooLarge {
                        what: "the document text (characters, bounded by the WordDocument stream)",
                        max: budget_max,
                    });
                }
                budget -= 1;
                let fc = piece.fc_of(cp).unwrap_or(0);
                let section_mark =
                    c == '\u{C}' && self.sect_ends.binary_search(&cp.saturating_add(1)).is_ok();
                if c == '\r' || c == '\u{7}' || section_mark {
                    /* 0x0D ends a paragraph, 0x07 a table cell or row, a
                    section mark the section's last paragraph. Every mark
                    records what it ends in the table structure; a row
                    mark its row's table properties (`table.rs` assembles
                    them). */
                    let pp = self.para_props(piece, fc);
                    let mark = pp.table.mark(c);
                    let tap =
                        (mark.kind == MarkKind::RowEnd).then(|| Box::new(self.tap(piece, fc)));
                    if pp.list.or(self.styles.paragraph_list(pp.istd)) == Some(true) {
                        skipped.list_paragraphs = skipped.list_paragraphs.saturating_add(1);
                    }
                    /* A field still in its instruction at the paragraph end
                    is closed here (the .docx reader's #350 rule): a stray
                    begin character must not hide every later paragraph. */
                    if let Some(i) = fields.iter().position(|shown| !shown) {
                        fields.truncate(i);
                        overflow_depth = 0;
                    }
                    let built = std::mem::take(&mut pb);
                    if out.len() >= MAX_PARAGRAPHS {
                        return Err(DocError::TooLarge {
                            what: "the number of paragraphs",
                            max: MAX_PARAGRAPHS as u64,
                        });
                    }
                    /* The mark's own character formatting (`mark_style`);
                    a cell / row mark's paragraph goes through the same
                    style cascade as a body paragraph. */
                    let mark_chp = self.char_props(&mut cache, pi, piece, fc);
                    out.push(ParaOut {
                        paragraph: built.finish(pp, &mark_chp, self.styles, &cascade),
                        end_cp: cp + 1,
                        mark,
                        tap,
                    });
                    cp += units;
                    cp_reached = cp;
                    continue;
                }
                /* Fields (2.8.25 Plcfld): 0x13 begin, 0x14 separator, 0x15
                end. The instruction is hidden, the cached result kept as
                plain text. */
                match c {
                    '\u{13}' => {
                        skipped.fields = skipped.fields.saturating_add(1);
                        if fields.len() < MAX_FIELD_DEPTH {
                            fields.push(false);
                        } else {
                            overflow_depth += 1;
                        }
                    }
                    '\u{14}' => {
                        if overflow_depth == 0
                            && let Some(f) = fields.last_mut()
                        {
                            *f = true;
                        }
                    }
                    '\u{15}' => {
                        if overflow_depth > 0 {
                            overflow_depth -= 1;
                        } else {
                            fields.pop();
                        }
                    }
                    _ if overflow_depth > 0 || fields.iter().any(|shown| !shown) => {}
                    /* Pictures (0x01) and drawn objects (0x08) are not
                    imported; note (0x02) and comment (0x05) references
                    belong to stories that are not imported either. */
                    '\u{1}' | '\u{8}' => skipped.objects = skipped.objects.saturating_add(1),
                    c => {
                        let mapped = match c {
                            '\t' => Some('\t'),
                            '\u{B}' | '\n' => Some(LINE_BREAK),
                            '\u{C}' => Some(PAGE_BREAK),
                            /* A column break: a line break in the model,
                            like the `.docx` reader's (`w:type="column"`). */
                            '\u{E}' => Some(LINE_BREAK),
                            '\u{1E}' => Some('\u{2011}'),
                            '\u{1F}' => Some('\u{AD}'),
                            '\u{FFFE}' | '\u{FFFF}' => Some(REPLACEMENT),
                            c if (c as u32) < 0x20 => None,
                            c => Some(c),
                        };
                        if let Some(m) = mapped {
                            let props = self.char_props(&mut cache, pi, piece, fc);
                            pb.push(m, &props);
                        }
                    }
                }
                cp += units;
                cp_reached = cp;
            }
        }
        /* Text after the last mark (a damaged document: the main text
        always ends with one) still becomes a paragraph. */
        if !pb.text.is_empty() {
            out.push(ParaOut {
                paragraph: pb.finish(
                    ParaProps::default(),
                    &CharProps::default(),
                    self.styles,
                    &cascade,
                ),
                end_cp: cp_reached,
                mark: TableMark::default(),
                tap: None,
            });
        }
        Ok((out, skipped))
    }
}
