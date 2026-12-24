// Modified from WordCraft (https://github.com/storytold/wordcraft) at commit
// 3a4770ef8ce037d2650c93e2d5764536549357c7, file crates/docbin/src/lib.rs
// (the `walk` over the main document and its paragraph / run assembly).
// Copyright (c) 2026 ArtCraft Team and the WordCraft contributors.
// Licensed under the MIT License or the Apache License, Version 2.0, at your
// option. Changes: walks the pieces in CP order (no per-character search);
// one FKP run's character formatting is cached; the piece Prm applies to the
// paragraph mark's properties too (2.4.6.2); special characters map onto this
// engine's model through the `engine::text_input` rules (line break U+2028,
// page break U+000C, nothing XML 1.0 cannot carry); every paragraph mark
// records its table structure (issue #576, `table.rs`); each paragraph is
// formatted through its style (`PapxInFkp.istd`) and the engine's one style
// cascade, each run through its character style (issue #575); any story of
// the document is walked, not only the main text, and fields, notes,
// bookmarks and comment ranges become the engine's own (issues #577, #578);
// what one import may cost is bounded in `budget.rs`. See
// THIRD-PARTY-NOTICES.md at the repository root.

//! The walk over a story: a range of character positions (the main text, a
//! header, a note) in order, split into paragraphs at their marks, each
//! character carrying its direct formatting ([MS-DOC] 2.4.1 Retrieving Text,
//! 2.4.2 Determining Paragraph Boundaries, 2.4.6.1 Direct Character
//! Formatting, 2.4.6.2 Direct Paragraph Formatting), on top of the paragraph
//! and character styles ([`crate::styles`]): a paragraph keeps its style id
//! and its direct formatting (`direct_overrides`), its `props` are the
//! engine's cascade of the two (`engine::StyleCascade`, as for a `.docx`
//! paragraph); a run's span is its own formatting and the name of its
//! character style.
//!
//! What is no text of its own (a field's characters, a note's number, a
//! bookmark's end, a picture) comes from [`crate::fields`],
//! [`crate::anchors`] and [`crate::art`]; what was changed while changes were
//! tracked is recorded beside the text ([`crate::revisions`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use engine::drawing::{Drawing, Shape, ShapeLine};
use engine::media::mint_media_key;
use engine::numbering::NumberingDefinitions;
use engine::text_input::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK, REPLACEMENT};
use engine::{
    Bookmark, FloatAnchor, ImageBlob, InlineKind, InlineObject, MarkerRole, NoteKind,
    ParaProperties, ParaPropsChange, Paragraph, Revision, RevisionKind, SourceMarker, SourceMarkup,
    SpanStyle, StyleCascade, StyleRun,
};

use format_docx::run_properties_xml;

use crate::anchors::{Anchors, What};
use crate::art::{Art, Inline};
use crate::budget::Budget;
use crate::drawing::line;
use crate::error::DocError;
use crate::fields::{Closed, OpenFields, Overlays, overlays};
use crate::fkp::{Bins, Run};
use crate::forms::{self, Form};
use crate::frames::Frame;
use crate::le::{u16_at, u32_at};
use crate::officeart::Blip;
use crate::piece::{Piece, PieceTable, PrmRef, char_in_piece};
use crate::props::{CharProps, ParaProps};
use crate::report::{LegacyContent, NotImported, Report};
use crate::revisions::{Authors, By, over_text};
use crate::sprm::{Prl, SGC_CHARACTER, SGC_PARAGRAPH, SGC_TABLE, prls, sprm_of_isprm};
use crate::styles::StyleSheet;
use crate::table::{MarkKind, TableMark};
use crate::tap::Tap;

/// `sprmPHugePapx` (2.6.2): the paragraph's properties live in the Data
/// stream.
const P_HUGE_PAPX: u16 = 0x6646;
/// A chain of `sprmPHugePapx` is followed at most this many times (the
/// specification requires it to end; a hostile file need not).
const MAX_HUGE_PAPX_HOPS: usize = 4;

/// What stands for an inline object in the text of a paragraph.
const OBJECT: char = '\u{FFFC}';

/// Everything a story is read from.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub(crate) word: &'a [u8],
    /// The `Data` stream (empty when the file has none): where a
    /// `sprmPHugePapx` keeps a paragraph's properties.
    pub(crate) data: &'a [u8],
    pub(crate) pieces: &'a PieceTable,
    pub(crate) chpx: &'a Bins,
    pub(crate) papx: &'a Bins,
    /// The CPs at which sections end, ascending: the section mark (0x0C)
    /// just before each is a paragraph mark, not a page break.
    pub(crate) sect_ends: &'a [u32],
    /// The paragraph / character styles and the font table.
    pub(crate) styles: &'a StyleSheet,
    /// The lists.
    pub(crate) lists: &'a NumberingDefinitions,
    /// The notes, the comments and the bookmarks.
    pub(crate) anchors: &'a Anchors,
    /// Who made the tracked changes.
    pub(crate) authors: &'a Authors,
    /// The pictures and the text boxes.
    pub(crate) art: &'a Art<'a>,
}

/// Which part of the document a story belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// The main text. Only this one has sections, and only this one refers
    /// to notes.
    Main,
    Header,
    Note(NoteKind),
    Comment,
    TextBox,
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
    runs: Vec<(u32, u32, Rc<CharProps>)>,
    objects: Vec<InlineObject>,
    markers: Vec<SourceMarker>,
    bookmarks: Vec<Bookmark>,
    /// The fields that ended here.
    closed: Vec<Closed>,
}

impl ParaBuild {
    /// The next byte of the text.
    fn at(&self) -> u32 {
        self.text.len() as u32
    }

    /// Add `c`; `true` when it begins a run.
    fn push(&mut self, c: char, props: &Rc<CharProps>) -> bool {
        let start = self.at();
        self.text.push(c);
        let end = self.at();
        if let Some((_, e, p)) = self.runs.last_mut()
            && (Rc::ptr_eq(p, props) || p == props)
        {
            *e = end;
            /* The next character is compared with the run it came with. */
            *p = Rc::clone(props);
            return false;
        }
        self.runs.push((start, end, Rc::clone(props)));
        true
    }

    fn marker(&mut self, marker: &SourceMarker) {
        self.markers.push(SourceMarker {
            at: self.at(),
            ..marker.clone()
        });
    }

    /// Give the next paragraph what stands in this one, which has no text
    /// and is none of the document's.
    fn hand_on(&mut self) -> ParaBuild {
        ParaBuild {
            markers: std::mem::take(&mut self.markers),
            bookmarks: std::mem::take(&mut self.bookmarks),
            ..ParaBuild::default()
        }
    }
}

/// One story being read.
struct Story {
    part: Part,
    out: Vec<ParaOut>,
    build: ParaBuild,
    fields: OpenFields,
}

/// Where a character is: its piece, its position and its first byte.
#[derive(Clone, Copy)]
struct Place<'a> {
    piece: &'a Piece,
    cp: u32,
    fc: u32,
}

/// The formatting of the characters whose bytes are `[fc_start, fc_end)`, in
/// a piece modified by `prm`.
struct CharCache {
    prm: u16,
    fc_start: u32,
    fc_end: u32,
    props: Rc<CharProps>,
}

/// What a paragraph style gives, before the paragraph's own formatting.
struct StyleView {
    id: Option<String>,
    para: ParaProperties,
    /// What its runs show: the document defaults and the style chain.
    run: SpanStyle,
    frame: Frame,
}

/// Apply a piece's `Prm` sprms of group `sgc` through `f`.
fn for_prm_sprms(prm: PrmRef<'_>, sgc: u8, mut f: impl FnMut(&Prl)) {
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

/// The character a reader sees for `c`, `None` for a control character that
/// shows nothing.
fn shown(c: char) -> Option<char> {
    match c {
        '\u{B}' | '\n' => Some(LINE_BREAK),
        '\u{C}' => Some(PAGE_BREAK),
        '\u{E}' => Some(COLUMN_BREAK),
        '\u{1E}' => Some('\u{2011}'),
        '\u{1F}' => Some('\u{AD}'),
        '\u{FFFE}' | '\u{FFFF}' => Some(REPLACEMENT),
        '\t' => Some('\t'),
        c if (c as u32) < 0x20 => None,
        /* Issue #619 — in the model this one stands for an object, and none
        is there (`special` reads those). */
        OBJECT => None,
        c => Some(c),
    }
}

/// `c` inside a field's instruction, which is one line of text.
fn in_instruction(c: char) -> Option<char> {
    shown(c).map(|c| match c {
        LINE_BREAK | PAGE_BREAK | COLUMN_BREAK | '\t' => ' ',
        c => c,
    })
}

/// Reads the stories of one document.
pub(crate) struct Walk<'a> {
    pub(crate) src: Source<'a>,
    /// The engine's cascade over the imported styles, built once.
    cascade: StyleCascade<'a>,
    pub(crate) budget: Budget,
    cache: Option<CharCache>,
    views: HashMap<Option<u16>, Rc<StyleView>>,
    pub(crate) report: Report,
    /// The notes the main text refers to, in its order: the only ones that
    /// are read.
    pub(crate) referred: Vec<usize>,
    /// The pictures shown so far by their key, and the key of each by where
    /// its bytes are.
    pub(crate) media: HashMap<String, ImageBlob>,
    media_keys: HashMap<(usize, usize), Option<String>>,
    /// The pictures in the line, by where they stand in the Data stream.
    inlines: HashMap<u32, Inline<'a>>,
    /// The shapes whose text is shown, by the first character of it.
    pub(crate) boxes: HashSet<u32>,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(src: Source<'a>, budget: Budget, report: Report) -> Walk<'a> {
        Walk {
            src,
            cascade: src.styles.cascade(),
            budget,
            cache: None,
            views: HashMap::new(),
            report,
            referred: Vec::new(),
            media: HashMap::new(),
            media_keys: HashMap::new(),
            inlines: HashMap::new(),
            boxes: HashSet::new(),
        }
    }

    /// What was left out.
    pub(crate) fn finish(mut self) -> Vec<NotImported> {
        let hidden = self.src.art.texts().saturating_sub(self.boxes.len());
        self.report.add(LegacyContent::TextBoxes, hidden as u32);
        self.report.entries()
    }

    pub(crate) fn styles(&self) -> &'a StyleSheet {
        self.src.styles
    }

    pub(crate) fn lists(&self) -> &'a NumberingDefinitions {
        self.src.lists
    }

    pub(crate) fn anchors(&self) -> &'a Anchors {
        self.src.anchors
    }

    /// The direct character formatting of the character at `at`: the FKP's
    /// Chpx, then the piece's Prm (2.4.6.1).
    fn char_props(&mut self, at: Place<'_>) -> Result<Rc<CharProps>, DocError> {
        let prm = at.piece.prm;
        if let Some(c) = &self.cache
            && c.prm == prm
            && (c.fc_start..c.fc_end).contains(&at.fc)
        {
            return Ok(Rc::clone(&c.props));
        }
        let mut props = CharProps::default();
        let run = self.src.chpx.lookup(self.src.word, at.fc);
        self.budget.decode(run.grpprl)?;
        for p in prls(run.grpprl).filter(|p| p.sgc() == SGC_CHARACTER) {
            props.apply(&p);
        }
        self.prm_sprms(at.piece, SGC_CHARACTER, |p| props.apply(p))?;
        let props = Rc::new(props);
        self.cache = Some(CharCache {
            prm,
            fc_start: run.fc_start,
            fc_end: run.fc_end,
            props: Rc::clone(&props),
        });
        Ok(props)
    }

    /// Apply what `piece` changes on top of the formatting of its text.
    fn prm_sprms(&mut self, piece: &Piece, sgc: u8, f: impl FnMut(&Prl)) -> Result<(), DocError> {
        let prm = self.src.pieces.prm(piece);
        if let PrmRef::Grpprl(g) = prm {
            self.budget.decode(g)?;
        }
        for_prm_sprms(prm, sgc, f);
        Ok(())
    }

    /// The grpprl of a PapxInFkp. When its first Prl is
    /// `sprmPHugePapx` (2.6.2), the paragraph's properties are the grpprl
    /// of the `PrcData` (2.9.209: `cbGrpprl`, a signed size, then the
    /// grpprl) at that offset of the Data stream — the rest of the
    /// in-page grpprl is not processed; a Huge PAPX anywhere else is
    /// ignored. A row mark of a wide table needs this: its cell
    /// definitions do not fit an FKP page. What cannot be read leaves the
    /// in-page grpprl.
    fn papx_grpprl(&self, grpprl: &'a [u8]) -> &'a [u8] {
        let mut g = grpprl;
        for _ in 0..MAX_HUGE_PAPX_HOPS {
            let next = prls(g)
                .next()
                .filter(|p| p.op == P_HUGE_PAPX)
                .and_then(|p| {
                    let at = u32_at(p.operand, 0)? as usize;
                    let cb = usize::try_from(u16_at(self.src.data, at)? as i16).ok()?;
                    let from = at.checked_add(2)?;
                    self.src.data.get(from..from.checked_add(cb)?)
                });
            let Some(next) = next else { break };
            g = next;
        }
        g
    }

    /// The PAPX of the paragraph whose mark is at `at`, its properties found
    /// wherever they are.
    fn papx(&mut self, at: Place<'_>) -> Result<Run<'a>, DocError> {
        let run = self.src.papx.lookup(self.src.word, at.fc);
        let grpprl = self.papx_grpprl(run.grpprl);
        self.budget.decode(grpprl)?;
        Ok(Run { grpprl, ..run })
    }

    /// The direct paragraph formatting of the paragraph whose mark is at
    /// `at`: the FKP's PapxInFkp (its style, then its sprms), then the
    /// piece's Prm (2.4.6.2). Not finished: the justification waits for the
    /// style's direction.
    fn para_props(&mut self, at: Place<'_>) -> Result<ParaProps, DocError> {
        let run = self.papx(at)?;
        let mut pp = ParaProps::of_style(run.istd);
        for p in prls(run.grpprl).filter(|p| p.sgc() == SGC_PARAGRAPH) {
            pp.apply(&p);
        }
        self.prm_sprms(at.piece, SGC_PARAGRAPH, |p| pp.apply(p))?;
        Ok(pp)
    }

    /// The table properties the row mark at `at` carries: the table sprms
    /// of its PapxInFkp, then of the piece's Prm (2.4.3: "the properties of
    /// each row mark MUST define the cells for that table row").
    fn tap(&mut self, at: Place<'_>) -> Result<Tap, DocError> {
        let mut tap = Tap::default();
        let run = self.papx(at)?;
        for p in prls(run.grpprl).filter(|p| p.sgc() == SGC_TABLE) {
            tap.apply(&p);
        }
        self.prm_sprms(at.piece, SGC_TABLE, |p| tap.apply(p))?;
        Ok(tap)
    }

    /// What style `istd` gives a paragraph.
    fn view(&mut self, istd: Option<u16>) -> Rc<StyleView> {
        let (styles, cascade) = (self.src.styles, &self.cascade);
        let view = self.views.entry(istd).or_insert_with(|| {
            let id = styles.paragraph_style_id(istd);
            Rc::new(StyleView {
                para: cascade.para(&styles.para_defaults, id.as_deref()),
                run: cascade.run(&styles.run_defaults, id.as_deref()),
                frame: styles.frame(istd),
                id,
            })
        });
        Rc::clone(view)
    }

    /// The span of text formatted by `p` in a paragraph whose style shows
    /// `para_run`.
    fn span(&self, p: &CharProps, para_run: &SpanStyle) -> SpanStyle {
        let styles = self.src.styles;
        /* What the run shows without its own formatting: the document
        defaults, the paragraph style chain and its character style (0x81
        turns it around). */
        let base = styles.character_base(p.istd);
        let shown = self.cascade.text_style(para_run, Some(&base));
        p.resolve(&base, &shown, &styles.fonts)
    }

    /// The tracked changes of a character with `p`, in a paragraph whose
    /// style shows `para_run`: that it was inserted, that it was deleted, and
    /// how it was formatted before.
    fn changes(&mut self, p: &CharProps, para_run: &SpanStyle) -> Result<Vec<Revision>, DocError> {
        let marks = [
            (RevisionKind::Insert, p.inserted.made(), None),
            (RevisionKind::Delete, p.deleted.made(), None),
            match p.change.made() {
                Some((was, by)) => (RevisionKind::FormatChange, Some(by), Some(was)),
                None => (RevisionKind::FormatChange, None, None),
            },
        ];
        let mut out = Vec::new();
        for (kind, by, was) in marks {
            let Some(by) = by else { continue };
            let record = self.record(kind, by)?;
            out.push(Revision {
                prev_attrs: was.map(|was| self.span(was, para_run)),
                ..record
            });
        }
        Ok(out)
    }

    /// The record of a change of `kind`, paid for.
    fn record(&mut self, kind: RevisionKind, by: By) -> Result<Revision, DocError> {
        let record = self.src.authors.record(kind, by);
        self.budget.change(&record.author)?;
        Ok(record)
    }

    /// What a paragraph formatted by `pp` in the style of `view` says itself.
    /// The model's styles know no frame, so it says its style's too.
    fn own(&self, mut pp: ParaProps, view: &StyleView) -> ParaProperties {
        pp.frame = pp.frame.over(view.frame);
        pp.finish(&view.para, self.src.lists).direct()
    }

    /// The record that the paragraph was formatted as `was`.
    fn para_change(&mut self, was: ParaProps, by: By) -> Result<ParaPropsChange, DocError> {
        let revision = self.record(RevisionKind::FormatChange, by)?;
        let view = self.view(was.istd);
        let mut before = Paragraph {
            style_id: view.id.clone(),
            direct_overrides: self.own(was, &view),
            ..Paragraph::default()
        };
        /* Which list it was in may be its style's word. */
        self.cascade
            .recompute(&mut before, &self.src.styles.para_defaults);
        Ok(ParaPropsChange {
            revision,
            style_id: before.style_id,
            props: before.direct_overrides,
            list_item: before.list_item,
        })
    }

    /// The paragraph `build`, formatted by `pp` (its direct formatting, not
    /// yet finished) on its style, its runs by their character formatting
    /// and `mark` (the paragraph mark's own, `Paragraph::mark_style`).
    fn paragraph(
        &mut self,
        mut build: ParaBuild,
        pp: ParaProps,
        mark: &CharProps,
        mut found: Overlays,
    ) -> Result<Paragraph, DocError> {
        let view = self.view(pp.istd);
        let change = match pp.change.made() {
            Some((was, by)) => Some(Box::new(self.para_change(was.clone(), by)?)),
            None => None,
        };
        let mut direct_overrides = self.own(pp, &view);
        direct_overrides.change = change;
        let mut spans: Vec<StyleRun> = Vec::new();
        for (start, end, p) in &build.runs {
            let (start, end) = (*start, *end);
            let style = self.span(p, &view.run);
            if style == SpanStyle::default() {
                continue;
            }
            match spans.last_mut() {
                Some(last) if last.end == start && last.style == style => last.end = end,
                _ => spans.push(StyleRun { start, end, style }),
            }
        }
        /* The runs a form field is kept as look like its text. */
        let look = |at: u32| {
            let span = spans.get(spans.partition_point(|s| s.end <= at));
            let span = span.filter(|s| s.start <= at);
            span.map_or(String::new(), |s| run_properties_xml(&s.style))
        };
        for object in &mut build.objects {
            if let (InlineKind::FormField { .. }, Some(runs)) =
                (&object.kind, &mut object.source_xml)
            {
                *runs = forms::formatted(runs, &look(object.at));
            }
        }
        for field in &mut found.fields {
            if let Some(source) = field.source.as_deref_mut().filter(|s| !s.open.is_empty()) {
                let rpr = look(field.start);
                source.open = forms::formatted(&source.open, &rpr);
                source.close = forms::formatted(&source.close, &rpr);
            }
        }
        let mark_style = self.span(mark, &view.run);
        let mark_revisions = self.changes(mark, &view.run)?;
        let mut changes = Vec::new();
        for (start, end, p) in &build.runs {
            changes.push((*start, *end, self.changes(p, &view.run)?));
        }
        let source_markup = (!build.markers.is_empty()).then(|| {
            Box::new(SourceMarkup {
                text_len: build.text.len() as u32,
                markers: build.markers,
                ..SourceMarkup::default()
            })
        });
        let mut paragraph = Paragraph {
            text: build.text,
            spans,
            style_id: view.id.clone(),
            direct_overrides,
            mark_style: (mark_style != SpanStyle::default()).then(|| Box::new(mark_style)),
            inline_objects: build.objects,
            bookmarks: build.bookmarks,
            fields: found.fields,
            hyperlinks: found.hyperlinks,
            source_markup,
            revisions: over_text(changes.into_iter()),
            mark_revisions,
            ..Paragraph::default()
        };
        self.cascade
            .recompute(&mut paragraph, &self.src.styles.para_defaults);
        Ok(paragraph)
    }

    /// Add the character `c` to `build`.
    fn put(
        &mut self,
        build: &mut ParaBuild,
        c: char,
        props: &Rc<CharProps>,
    ) -> Result<(), DocError> {
        if build.push(c, props) {
            self.budget.run()?;
        }
        Ok(())
    }

    /// Add an inline object to `build`.
    fn object(
        &mut self,
        build: &mut ParaBuild,
        kind: InlineKind,
        props: &Rc<CharProps>,
    ) -> Result<(), DocError> {
        self.placed(build, kind, (None, None), None, props)
    }

    /// Add an object that stands at `anchor`, or in the line, with what is
    /// painted for it and, of a picture, the line around it (issue #1376).
    fn placed(
        &mut self,
        build: &mut ParaBuild,
        kind: InlineKind,
        (drawing, border): (Option<Drawing>, Option<ShapeLine>),
        anchor: Option<FloatAnchor>,
        props: &Rc<CharProps>,
    ) -> Result<(), DocError> {
        self.budget.object()?;
        build.objects.push(InlineObject {
            at: build.at(),
            kind,
            anchor: anchor.map(Box::new),
            source_xml: None,
            drawing: drawing.map(Arc::new),
            look: border.map(|line| {
                Arc::new(Shape {
                    line: Some(line),
                    ..Shape::default()
                })
            }),
        });
        self.put(build, OBJECT, props)
    }

    /// The key of `blip` among the document's pictures.
    pub(crate) fn media_key(&mut self, blip: &Blip<'_>) -> Result<Option<String>, DocError> {
        let bytes = blip.bytes();
        let place = (bytes.as_ptr() as usize, bytes.len());
        if let Some(key) = self.media_keys.get(&place) {
            return Ok(key.clone());
        }
        self.budget.picture(blip.size())?;
        let key = blip.file().map(|data| {
            let taken = |key: &str| self.media.contains_key(key);
            let key = mint_media_key(self.media.len(), taken);
            let blob = ImageBlob {
                content_type: blip.content_type.to_owned(),
                data: data.into(),
            };
            self.media.insert(key.clone(), blob);
            key
        });
        self.media_keys.insert(place, key.clone());
        Ok(key)
    }

    /// The picture at `at` in the Data stream, read once.
    fn inline(&mut self, at: u32) -> Result<Inline<'a>, DocError> {
        if let Some(found) = self.inlines.get(&at) {
            return Ok(found.clone());
        }
        let found = self.src.art.inline(at, &mut self.budget)?;
        self.inlines.insert(at, found.clone());
        Ok(found)
    }

    /// The picture character with `props`, in the line of the text.
    fn picture(&mut self, build: &mut ParaBuild, props: &Rc<CharProps>) -> Result<(), DocError> {
        let at = props.special.picture.filter(|_| props.special.on);
        let found = match at {
            Some(at) => self.inline(at)?,
            None => Inline::Unknown,
        };
        match found {
            Inline::Picture {
                blip,
                size: (width_emu, height_emu),
                framing,
                border,
                open_border,
            } => {
                if let Some(rel_id) = self.media_key(&blip)? {
                    let open = u32::from(open_border);
                    self.report.add(LegacyContent::PictureBorders, open);
                    let kind = InlineKind::Image {
                        rel_id,
                        width_emu,
                        height_emu,
                        media_key: None,
                        framing,
                    };
                    return self.placed(build, kind, (None, border), None, props);
                }
            }
            Inline::Twin => return Ok(()),
            Inline::Unknown => {}
        }
        self.report.add(LegacyContent::Pictures, 1);
        Ok(())
    }

    /// The character at `cp` that anchors a shape: a picture or a text box.
    fn shape(&mut self, story: &mut Story, cp: u32, props: &Rc<CharProps>) -> Result<(), DocError> {
        let art = self.src.art;
        let found = art.floating(cp, story.part, &mut self.budget)?;
        let object = match &found {
            Some(found) => self.drawn_object(found, story.part)?,
            None => None,
        };
        let (Some(found), Some((kind, drawing))) = (found, object) else {
            self.report.add(LegacyContent::Pictures, 1);
            return Ok(());
        };
        let border = found.picture.and_then(|_| line(found.shape));
        let shown = (drawing, border);
        self.placed(&mut story.build, kind, shown, found.anchor, props)
    }

    /// The paragraph that the mark `c` at `at` ends: 0x0D ends a paragraph,
    /// 0x07 a table cell or row, a section mark the section's last
    /// paragraph. Every mark records what it ends in the table structure; a
    /// row mark its row's table properties and whether the row was inserted
    /// or deleted (`table.rs` assembles them).
    fn end_paragraph(&mut self, story: &mut Story, at: Place<'_>, c: char) -> Result<(), DocError> {
        self.budget.paragraph()?;
        let pp = self.para_props(at)?;
        let mark = pp.table.mark(c);
        let is_row = mark.kind == MarkKind::RowEnd;
        let tap = match is_row {
            true => Some(Box::new(self.tap(at)?)),
            false => None,
        };
        let lost = pp.has_lost_list(self.src.lists);
        self.report.add(LegacyContent::Lists, u32::from(lost));
        story.fields.paragraph_ends();
        let mut build = std::mem::take(&mut story.build);
        if is_row && build.text.is_empty() {
            /* No paragraph of the document: what stands here stands in
            front of what follows the row. */
            story.build = build.hand_on();
        }
        let closed = std::mem::take(&mut build.closed);
        let found = overlays(closed, mark.depth > 0, &mut story.out);
        /* The mark's own character formatting (`mark_style`); a cell / row
        mark's paragraph goes through the same style cascade as a body
        paragraph. */
        let mark_props = self.char_props(at)?;
        story.out.push(ParaOut {
            paragraph: self.paragraph(build, pp, &mark_props, found)?,
            end_cp: at.cp + 1,
            mark,
            tap,
        });
        Ok(())
    }

    /// The character `c` at `at`, which is no mark.
    fn character(&mut self, story: &mut Story, at: Place<'_>, c: char) -> Result<(), DocError> {
        let Story { build, fields, .. } = story;
        match c {
            '\u{13}' => fields.begin(),
            '\u{14}' => fields.separate(story.out.len(), build.at()),
            '\u{15}' => {
                let locked = self.src.anchors.ends_locked_field(at.cp);
                let end = (story.out.len(), build.at());
                if let Some(closed) = fields.end(end, locked) {
                    self.field(story, at, closed)?;
                }
            }
            '\u{1}' if fields.hides_text() => self.form(fields, at)?,
            _ if fields.hides_text() => {
                if let Some(c) = in_instruction(c) {
                    fields.hidden_char(c);
                }
            }
            _ => {
                let props = self.char_props(at)?;
                if props.special.on || c < ' ' {
                    self.special(story, at, c, &props)?;
                } else if let Some(c) = shown(c) {
                    self.put(build, c, &props)?;
                }
            }
        }
        Ok(())
    }

    /// A character in an instruction (`sprmCFData`, 2.6.1) that names the data
    /// of a form field.
    fn form(&mut self, fields: &mut OpenFields, at: Place<'_>) -> Result<(), DocError> {
        let props = self.char_props(at)?;
        let there = props.special.picture;
        let there = there.filter(|_| props.special.on && props.special.data);
        if let Some((code, there)) = fields.code().zip(there)
            && let Some(bytes) = forms::bytes(self.src.data, there, code)
        {
            self.budget.copied(bytes.len())?;
            let form = Form::read(bytes, code);
            self.budget.copied(form.as_ref().map_or(0, Form::len))?;
            fields.is_form(form);
        }
        Ok(())
    }

    /// A field that has ended at `at`: a box to tick and a list are objects of
    /// the text, any other lies around its result.
    fn field(&mut self, story: &mut Story, at: Place<'_>, closed: Closed) -> Result<(), DocError> {
        let empty = closed.is_empty(story.out.len());
        let (build, code) = (&mut story.build, &closed.instruction);
        match &closed.form {
            Some(form) if empty && form.is_text() => {
                let mut runs = form.source(code, closed.locked);
                runs.open.extend(runs.close);
                build.marker(&SourceMarker {
                    xml: runs.open,
                    role: MarkerRole::Content,
                    ..SourceMarker::default()
                });
            }
            Some(form) if empty => {
                let props = self.char_props(at)?;
                if let Some((field, runs)) = form.object(code, closed.locked) {
                    self.object(build, InlineKind::FormField { field }, &props)?;
                    if let Some(object) = build.objects.last_mut() {
                        object.source_xml = Some(runs);
                    }
                }
            }
            None if empty && forms::needs_data(code) => {
                self.report.add(LegacyContent::Forms, 1);
            }
            _ => build.closed.push(closed),
        }
        Ok(())
    }

    /// A character that stands for something else, or may (`sprmCFSpec`,
    /// 2.6.1, says which do).
    fn special(
        &mut self,
        story: &mut Story,
        at: Place<'_>,
        c: char,
        props: &Rc<CharProps>,
    ) -> Result<(), DocError> {
        let build = &mut story.build;
        if let Some((font, char)) = self.symbol(props) {
            return self.object(build, InlineKind::Symbol { font, char }, props);
        }
        match (c, story.part) {
            /* The number of a note: in its own text, and in the main text
            where the note is referred to. */
            ('\u{2}', Part::Note(kind)) => {
                self.object(build, InlineKind::NoteSelfRef { kind }, props)?;
            }
            ('\u{2}', Part::Main) => match self.src.anchors.note_at(at.cp) {
                Some(i) => self.note(build, i, props)?,
                None => self.report.add(LegacyContent::Notes, 1),
            },
            /* A picture (or, with `sprmCFData`, what a field keeps: that of
            a form field stands in the instruction, [`Self::form`]) and a
            drawn object. */
            ('\u{1}', _) if props.special.data => {}
            ('\u{1}', _) => self.picture(build, props)?,
            ('\u{8}', _) => self.shape(story, at.cp, props)?,
            /* The ends of a structured document tag; its content stays. */
            ('<' | '>', _) => {}
            _ => {
                if let Some(c) = shown(c) {
                    self.put(build, c, props)?;
                }
            }
        }
        Ok(())
    }

    /// The symbol a character with `props` stands for: its font, and the
    /// character of that font as `w:char` spells it.
    fn symbol(&self, props: &CharProps) -> Option<(String, String)> {
        let (ftc, xchar) = props.special.symbol.filter(|_| props.special.on)?;
        let font = self.src.styles.fonts.name(ftc)?;
        Some((font.to_owned(), format!("{xchar:04X}")))
    }

    /// A reference to note `i`.
    fn note(
        &mut self,
        build: &mut ParaBuild,
        i: usize,
        props: &Rc<CharProps>,
    ) -> Result<(), DocError> {
        let note = &self.src.anchors.notes[i];
        let (id, custom_mark_follows) = (note.id, note.custom);
        let kind = match note.kind {
            NoteKind::Footnote => InlineKind::FootnoteRef {
                id,
                custom_mark_follows,
            },
            NoteKind::Endnote => InlineKind::EndnoteRef {
                id,
                custom_mark_follows,
            },
        };
        self.referred.push(i);
        self.object(build, kind, props)
    }

    /// What stands in front of the character at `at`.
    fn mark(&mut self, story: &mut Story, at: Place<'_>, what: &What) -> Result<(), DocError> {
        match what {
            What::Marker(m) => story.build.marker(m),
            What::Heading(b) => story.build.bookmarks.push(b.clone()),
            What::CustomNote(i) if story.part == Part::Main && !story.fields.hides_text() => {
                let props = self.char_props(at)?;
                self.note(&mut story.build, *i, &props)?;
            }
            What::CustomNote(_) => {}
        }
        Ok(())
    }

    /// The paragraphs of the story `cps`.
    pub(crate) fn story(&mut self, cps: Range<u32>, part: Part) -> Result<Vec<ParaOut>, DocError> {
        let src = self.src;
        let mut story = Story {
            part,
            out: Vec::new(),
            build: ParaBuild::default(),
            fields: OpenFields::default(),
        };
        let mut marks = src.anchors.marks_in(&cps).iter().peekable();
        let mut reached = cps.start;
        let pieces = src.pieces.pieces();
        let first = pieces.partition_point(|p| p.cp_end <= cps.start);
        for piece in &pieces[first..] {
            if piece.cp_start >= cps.end {
                break;
            }
            let end = piece.cp_end.min(cps.end);
            let mut cp = piece.cp_start.max(cps.start);
            while cp < end {
                /* A piece whose bytes run past the stream end ends here:
                the rest of it is not in the file. */
                let Some((c, units)) = char_in_piece(src.word, piece, cp - piece.cp_start) else {
                    break;
                };
                self.budget.character()?;
                let at = Place {
                    piece,
                    cp,
                    fc: piece.fc_of(cp).unwrap_or(0),
                };
                while let Some(m) = marks.next_if(|m| m.cp <= cp) {
                    self.mark(&mut story, at, &m.what)?;
                }
                let section_mark = c == '\u{C}'
                    && part == Part::Main
                    && src.sect_ends.binary_search(&cp.saturating_add(1)).is_ok();
                if c == '\r' || c == '\u{7}' || section_mark {
                    self.end_paragraph(&mut story, at, c)?;
                } else {
                    self.character(&mut story, at, c)?;
                }
                cp += units;
                reached = cp;
            }
        }
        let Story {
            mut out, mut build, ..
        } = story;
        /* What ends with the story ends behind its last character. */
        for m in marks {
            if let What::Marker(m) = &m.what {
                build.marker(m);
            }
        }
        if !build.text.is_empty() {
            /* Text after the last mark (a damaged document: every story
            ends with one) still becomes a paragraph. */
            let (pp, mark) = (ParaProps::default(), CharProps::default());
            let closed = std::mem::take(&mut build.closed);
            let found = overlays(closed, false, &mut out);
            out.push(ParaOut {
                paragraph: self.paragraph(build, pp, &mark, found)?,
                end_cp: reached,
                mark: TableMark::default(),
                tap: None,
            });
        } else if let Some(last) = out.last_mut() {
            append_markers(&mut last.paragraph, build.markers);
        }
        Ok(out)
    }
}

/// Put `markers` at the end of `p`, in order.
pub(crate) fn append_markers(p: &mut Paragraph, markers: Vec<SourceMarker>) {
    if markers.is_empty() {
        return;
    }
    let at = p.text.len() as u32;
    let markup = p.source_markup.get_or_insert_with(|| {
        Box::new(SourceMarkup {
            text_len: at,
            ..SourceMarkup::default()
        })
    });
    markup
        .markers
        .extend(markers.into_iter().map(|m| SourceMarker { at, ..m }));
}
