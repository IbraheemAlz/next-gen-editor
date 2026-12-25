//! `word/styles.xml` — read-only typed view (Phase 3).
//!
//! Parses three things:
//!
//! - `<w:docDefaults>` — the document-wide `<w:rPrDefault>` + `<w:pPrDefault>`
//!   that sit at the *bottom* of every style cascade.
//! - `<w:style w:type="paragraph">` and `<w:style w:type="character">` —
//!   each becomes a [`StyleDef`] with its `<w:basedOn>` parent id (if any),
//!   plus the `<w:pPr>` and `<w:rPr>` overrides it carries.
//! - `<w:style w:type="numbering">` — captured by id so a
//!   [`StyleDef::kind`] consumer can tell it apart; its properties are not
//!   folded into the engine model.
//! - Issue #356 — `<w:style w:type="table">`: the style-level `<w:pPr>` /
//!   `<w:rPr>` / `<w:tcPr>` (shading, `<w:tcBorders>`) and `<w:tblPr>`
//!   (`<w:tblBorders>`, the band sizes), plus every
//!   `<w:tblStylePr w:type>` conditional part's `<w:pPr>` / `<w:rPr>` /
//!   `<w:tcPr>`, into [`StyleDef::table`] (`engine::TableStyle`), which the
//!   reader mirrors into `DocumentTree::table_styles` for the table-style
//!   resolver. A part's children never leak into the style-level
//!   properties.
//!
//! Issue #395 — a style's (and the docDefaults') `<w:pPr><w:pBdr>` is
//! read into its paragraph properties like a paragraph's own: physical
//! edges as read, an explicit `nil` / `none` edge as a set "no border"
//! edge (so it can remove an inherited one), and the logical
//! `<w:start>` / `<w:end>` edges folded by the style's OWN `<w:bidi>`
//! once the style ends — the cascade turns them to the paragraph's
//! final direction (`engine::ParaProperties::cascade`).
//!
//! The pass-through invariant is preserved: `word/styles.xml` rides
//! [`crate::opc::archive::DocxArchive::other_entries`] verbatim. This module
//! never serialises.

use crate::error::DocxError;
use crate::parts::table::{LooseProps, parse_border_stroke};
use crate::schema::ct_pbdr::{PbdrLogical, apply_pbdr_edge};
use crate::schema::ct_ppr::apply_ppr;
use crate::schema::ct_rpr::{apply_rpr, attr_val, toggle_on};
use crate::schema::ct_shd::read_shd;
use crate::schema::ct_tabs::TabsReader;
use crate::schema::ct_tbl;
use engine::char_styles::{CharacterStyle, CharacterStyles};
use engine::{
    CellBorders, CellMargins, ParaProperties, SpanStyle, StyledTableProps, TableRegion,
    TableStylePart,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::collections::{BTreeMap, HashMap};

/// Top of the cascade — every paragraph / run merges these first. Issue
/// #932 — with Word's own font and size where the part names none
/// ([`engine::word_defaults`]).
#[derive(Debug, Clone, Default)]
pub struct DocDefaults {
    pub para: ParaProperties,
    pub run: SpanStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKind {
    Paragraph,
    Character,
    /// Parsed but not consumed by the resolver in Phase 3.
    Table,
    /// Parsed but not consumed by the resolver in Phase 3 (handled in Phase 4).
    Numbering,
}

/// One `<w:style>` entry.
#[derive(Debug, Clone)]
pub struct StyleDef {
    pub id: String,
    /// Issue #297 — `<w:name w:val="…"/>`: the style's display name
    /// (`heading 1`, a localized or custom name), distinct from the
    /// `w:styleId` (`Heading1`). `None` when the source omits it.
    pub name: Option<String>,
    pub kind: StyleKind,
    /// `<w:basedOn w:val="…"/>` — the parent style id. The resolver folds
    /// the cascade root-first along this chain.
    pub based_on: Option<String>,
    /// Issue #277 — `<w:next w:val="…"/>`: the style of the paragraph
    /// Enter creates at the end of one in this style.
    pub next: Option<String>,
    /// Issue #801 — `<w:link w:val="…"/>`: the other half of a linked style
    /// (a paragraph style's character style and back).
    pub link: Option<String>,
    pub para: ParaProperties,
    pub run: SpanStyle,
    /// Issue #658 — `<w:uiPriority>` / `<w:qFormat>` / `<w:semiHidden>` /
    /// `<w:unhideWhenUsed>` / `<w:hidden>`: where a style menu lists the
    /// style (`engine::DocumentTree::style_gallery`,
    /// `engine::DocumentTree::character_gallery`). Read for every style type.
    pub gallery: engine::StyleGallery,
    /// Issue #356 — a TABLE style's whole-table and conditional
    /// formatting (`None` for every other kind). `para` / `run` above stay
    /// the style-level `<w:pPr>` / `<w:rPr>` alone.
    pub table: Option<Box<engine::TableStyle>>,
}

#[derive(Debug, Clone, Default)]
pub struct StyleTable {
    pub defaults: DocDefaults,
    /// `style id → definition`. Lookup feeds [`crate::style_resolver`].
    pub by_id: HashMap<String, StyleDef>,
    /// Issue #556 — the id of the DEFAULT paragraph style
    /// (`<w:style w:type="paragraph" w:default="1">`: `Normal` in Word's
    /// English files, `a` / `Standard` / … in localized ones), the style
    /// every paragraph that names none is formatted with (ECMA-376
    /// §17.7.4.17). Resolved once per part by the spec's rule: when
    /// several paragraph styles claim it, the LAST one in the part wins.
    /// `None` when no paragraph style claims it.
    pub default_paragraph: Option<String>,
    /// Issue #556 — the id of the default CHARACTER style
    /// (`w:type="character" w:default="1"`, Word's `DefaultParagraphFont`),
    /// same last-wins rule. Issue #558 — its folded formatting
    /// (`StyleResolver::default_character_style`) is mirrored into the
    /// engine (`DocumentTree::default_char_style`) and applied at
    /// span-materialize time to every run naming no character style;
    /// it never enters a span (no character style does, issue #801), so
    /// the writer never spells it.
    pub default_character: Option<String>,
    /// Issue #356 — the id of the default TABLE style (`TableNormal` in
    /// Word's files), same last-wins rule: the style of every table that
    /// names none.
    pub default_table: Option<String>,
}

impl StyleTable {
    /// Issue #932 — the table of a package without a styles part: no style,
    /// and the defaults Word gives such a document.
    pub fn of_no_part() -> Self {
        let (para, run) = engine::word_defaults::without_a_styles_part();
        Self {
            defaults: DocDefaults { para, run },
            ..Self::default()
        }
    }

    /// Issue #556 — the paragraph style a paragraph whose `<w:pStyle>` is
    /// `p_style` is formatted with: that style when this part defines it
    /// as a PARAGRAPH style, else the default paragraph style — a
    /// paragraph naming no style, or one this part does not define as a
    /// paragraph style, takes `Normal`, as in Word. `None` when neither
    /// exists (the cascade is then the docDefaults alone). The engine's
    /// `StyleCascade::applied_style` is the same rule over the mirrored
    /// table.
    pub fn applied_paragraph_style<'s>(&'s self, p_style: Option<&'s str>) -> Option<&'s str> {
        p_style
            .filter(|id| {
                self.by_id
                    .get(*id)
                    .is_some_and(|d| d.kind == StyleKind::Paragraph)
            })
            .or(self.default_paragraph.as_deref())
    }

    /// The part's character styles, as a document holds them.
    pub fn character_styles(&self) -> CharacterStyles {
        let of = |(id, def): (&String, &StyleDef)| {
            let style = CharacterStyle {
                id: id.clone(),
                name: def.name.clone().unwrap_or_default(),
                based_on: def.based_on.clone(),
                run: def.run.clone(),
                link: def.link.clone(),
                is_default: self.default_character.as_ref() == Some(id),
                gallery: def.gallery,
                source_xml: None,
            };
            (id.clone(), style)
        };
        let all = self.by_id.iter();
        all.filter(|(_, def)| def.kind == StyleKind::Character)
            .map(of)
            .collect()
    }
}

/* ------------------------------------------------------------ helpers --- */

/// Issue #556 — `<w:style w:default>` is an `ST_OnOff`: `1` / `true` /
/// `on` claim the default, anything else (or no attribute) does not.
fn default_attr_on(e: &BytesStart) -> bool {
    attr_val(e, b"w:default")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on"))
}

fn parse_kind(v: &str) -> Option<StyleKind> {
    match v.trim().to_ascii_lowercase().as_str() {
        "paragraph" => Some(StyleKind::Paragraph),
        "character" => Some(StyleKind::Character),
        "table" => Some(StyleKind::Table),
        "numbering" => Some(StyleKind::Numbering),
        _ => None,
    }
}

/// Single-pass parser. We do not split helpers across borrowed `buf` — keeping
/// everything in one driver lets quick-xml's event references coexist with
/// our accumulators without the lifetime gymnastics that splitting `read_*`
/// helpers across nested `&mut buf` borrows would force.
pub fn parse_styles_xml(xml: &[u8]) -> Result<StyleTable, DocxError> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut table = StyleTable::default();

    // Stack of open elements — push on Start, pop on End. Lets us decide
    // whether the current child belongs to <w:rPr>, <w:pPr>, etc., without
    // borrowed-event lifetime issues.
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut cur_style: Option<StyleScratch> = None;
    let mut in_doc_defaults = false;
    /* Issue #395 — the docDefaults' logical `<w:pBdr>` edges, folded by
    the defaults' own direction when `<w:docDefaults>` ends. */
    let mut defaults_pbdr = PbdrLogical::default();
    // True when the current `<w:rPr>` is a paragraph-mark `<w:pPr>/<w:rPr>` —
    // there's a `<w:pPr>` somewhere above on the stack. Phase 4+ may model
    // paragraph-mark run formatting; today we skip it.
    let pmark_rpr = |stack: &[Vec<u8>]| -> bool {
        stack.iter().rev().skip(1).any(|n| n.as_slice() == b"w:pPr")
    };
    // True when the current event is inside `<w:rPr>`.
    let in_rpr = |stack: &[Vec<u8>]| -> bool {
        stack
            .last()
            .map(|n| n.as_slice() == b"w:rPr")
            .unwrap_or(false)
    };
    // True when the current event is inside `<w:pPr>` (but not its nested
    // `<w:rPr>`).
    let in_ppr = |stack: &[Vec<u8>]| -> bool {
        stack
            .last()
            .map(|n| n.as_slice() == b"w:pPr")
            .unwrap_or(false)
    };
    /* Issue #297 — a direct child of `<w:style>` (its `<w:name>`). */
    let in_style = |stack: &[Vec<u8>]| -> bool {
        stack
            .last()
            .map(|n| n.as_slice() == b"w:style")
            .unwrap_or(false)
    };
    /* Issue #395 — `<w:pPr>/<w:pBdr>` (a style's or the docDefaults'). */
    let in_pbdr = |stack: &[Vec<u8>]| -> bool {
        matches!(
            stack,
            [.., parent, last] if last.as_slice() == b"w:pBdr" && parent.as_slice() == b"w:pPr"
        )
    };
    /* Issue #1073 — `<w:pPr>/<w:tabs>`, never those a tracked change of the
    style recorded: tab stops add up. */
    let mut tab_list = TabsReader::default();
    let in_tabs = |stack: &[Vec<u8>]| -> bool {
        matches!(
            stack,
            [before @ .., parent, last]
                if last.as_slice() == b"w:tabs"
                    && parent.as_slice() == b"w:pPr"
                    && before.iter().all(|n| n.as_slice() != b"w:pPrChange")
        )
    };
    /* Audit gap A.M17 — `<w:style>/<w:pPr>/<w:numPr>`. */
    let in_numpr = |stack: &[Vec<u8>]| -> bool {
        stack
            .last()
            .map(|n| n.as_slice() == b"w:numPr")
            .unwrap_or(false)
    };

    loop {
        match reader.read_event_into(&mut buf)? {
            /* Issue #356 — a table style's own elements (`<w:tblStylePr>`,
            the `<w:tblPr>` / `<w:tcPr>` properties) first. */
            Event::Start(e)
                if cur_style
                    .as_mut()
                    .is_some_and(|s| s.table_child(e.name().as_ref(), &e, &stack)) =>
            {
                stack.push(e.name().as_ref().to_owned());
            }
            Event::Empty(e)
                if cur_style
                    .as_mut()
                    .is_some_and(|s| s.table_child(e.name().as_ref(), &e, &stack)) => {}
            Event::Start(e) => {
                let name = e.name().as_ref().to_owned();
                match name.as_slice() {
                    b"w:docDefaults" => in_doc_defaults = true,
                    b"w:style" => {
                        cur_style = Some(StyleScratch::from_start(&e));
                    }
                    b"w:basedOn" => {
                        if let Some(s) = cur_style.as_mut() {
                            s.based_on = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:next" => {
                        if let Some(s) = cur_style.as_mut() {
                            s.next = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:link" if in_style(&stack) => {
                        if let Some(s) = cur_style.as_mut() {
                            s.link = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:name" if in_style(&stack) => {
                        if let Some(s) = cur_style.as_mut() {
                            s.name = attr_val(&e, b"w:val");
                        }
                    }
                    n if in_style(&stack) && apply_gallery_child(n, &e, &mut cur_style) => {}
                    n if in_rpr(&stack) && !pmark_rpr(&stack) => {
                        apply_to_rpr(n, &e, &mut table, &mut cur_style, in_doc_defaults);
                    }
                    n if in_numpr(&stack) => {
                        apply_to_numpr_style(
                            n,
                            &e,
                            &mut cur_style,
                            &mut table.defaults.para,
                            in_doc_defaults,
                        );
                    }
                    b"w:tab" if in_tabs(&stack) => {
                        if let Some(para) = ppr_target(&mut table, &mut cur_style, in_doc_defaults)
                        {
                            tab_list.tab(&e, &mut para.tab_stops);
                        }
                    }
                    n if in_pbdr(&stack) => apply_to_pbdr(
                        n,
                        &e,
                        &mut table,
                        &mut cur_style,
                        &mut defaults_pbdr,
                        in_doc_defaults,
                    ),
                    n if in_ppr(&stack) => {
                        apply_to_ppr(n, &e, &mut table, &mut cur_style, in_doc_defaults);
                    }
                    _ => {}
                }
                stack.push(name);
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_owned();
                match name.as_slice() {
                    /* Issue #556 — a self-closing `<w:style …/>` defines
                    a style with no properties (`DefaultParagraphFont`):
                    it exists, so a `pStyle` naming it is not undefined
                    (which would take the default paragraph style). */
                    b"w:style" => {
                        finish_style(StyleScratch::from_start(&e), &mut table);
                    }
                    b"w:basedOn" => {
                        if let Some(s) = cur_style.as_mut() {
                            s.based_on = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:next" => {
                        if let Some(s) = cur_style.as_mut() {
                            s.next = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:link" if in_style(&stack) => {
                        if let Some(s) = cur_style.as_mut() {
                            s.link = attr_val(&e, b"w:val");
                        }
                    }
                    b"w:name" if in_style(&stack) => {
                        if let Some(s) = cur_style.as_mut() {
                            s.name = attr_val(&e, b"w:val");
                        }
                    }
                    n if in_style(&stack) && apply_gallery_child(n, &e, &mut cur_style) => {}
                    n if in_rpr(&stack) && !pmark_rpr(&stack) => {
                        apply_to_rpr(n, &e, &mut table, &mut cur_style, in_doc_defaults);
                    }
                    n if in_numpr(&stack) => {
                        apply_to_numpr_style(
                            n,
                            &e,
                            &mut cur_style,
                            &mut table.defaults.para,
                            in_doc_defaults,
                        );
                    }
                    b"w:tab" if in_tabs(&stack) => {
                        if let Some(para) = ppr_target(&mut table, &mut cur_style, in_doc_defaults)
                        {
                            tab_list.tab(&e, &mut para.tab_stops);
                        }
                    }
                    n if in_pbdr(&stack) => apply_to_pbdr(
                        n,
                        &e,
                        &mut table,
                        &mut cur_style,
                        &mut defaults_pbdr,
                        in_doc_defaults,
                    ),
                    n if in_ppr(&stack) => {
                        apply_to_ppr(n, &e, &mut table, &mut cur_style, in_doc_defaults);
                    }
                    _ => {}
                }
            }
            Event::End(e) => {
                let name = e.name().as_ref().to_owned();
                match name.as_slice() {
                    b"w:tabs" => tab_list.end(),
                    b"w:docDefaults" => {
                        in_doc_defaults = false;
                        std::mem::take(&mut defaults_pbdr).fold_into(&mut table.defaults.para);
                    }
                    b"w:style" => {
                        if let Some(s) = cur_style.take() {
                            finish_style(s, &mut table);
                        }
                    }
                    /* Issue #356 — back to the style-level properties. */
                    b"w:tblStylePr" => {
                        if let Some(s) = cur_style.as_mut() {
                            s.table.slot = PartSlot::Style;
                        }
                    }
                    _ => {}
                }
                if stack.last().map(|n| n.as_slice()) == Some(name.as_slice()) {
                    stack.pop();
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    engine::word_defaults::complete_run_defaults(&mut table.defaults.run);
    Ok(table)
}

/// A finished `<w:style>` joins the table (the last element of an id
/// wins). Issue #556 — the LAST style of a type claiming `w:default` is
/// that type's default (§17.7.4.17).
fn finish_style(s: StyleScratch, table: &mut StyleTable) {
    let claims_default = s.is_default;
    let Some(def) = s.into_def() else {
        return;
    };
    /* Issue #640 — what an earlier element of this id claimed went with it. */
    for default in [
        &mut table.default_paragraph,
        &mut table.default_character,
        &mut table.default_table,
    ] {
        default.take_if(|id| *id == def.id);
    }
    if claims_default {
        match def.kind {
            StyleKind::Paragraph => table.default_paragraph = Some(def.id.clone()),
            StyleKind::Character => table.default_character = Some(def.id.clone()),
            StyleKind::Table => table.default_table = Some(def.id.clone()),
            StyleKind::Numbering => {}
        }
    }
    table.by_id.insert(def.id.clone(), def);
}

/// Issue #356 — where a table style's `<w:pPr>` / `<w:rPr>` /
/// `<w:tcPr>` children land: the style level, one conditional part, or
/// nowhere (a `<w:tblStylePr>` whose `w:type` is no region).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum PartSlot {
    #[default]
    Style,
    Part(TableRegion),
    Ignored,
}

/// Issue #356 — a table style's properties while it is parsed.
#[derive(Debug, Default)]
struct TableScratch {
    slot: PartSlot,
    /// The style-level `<w:tblPr><w:tblBorders>`.
    table_borders: Option<CellBorders>,
    row_band_size: Option<u32>,
    col_band_size: Option<u32>,
    /// Issue #786 — the style-level `<w:tblPr><w:bidiVisual>`.
    bidi_visual: Option<bool>,
    /// The style-level `<w:tcPr>` (shading, `<w:tcBorders>`) and
    /// [`TablePartScratch::props`].
    own: TablePartScratch,
    /// Each `<w:tblStylePr>`.
    parts: BTreeMap<TableRegion, TablePartScratch>,
}

#[derive(Debug, Default)]
struct TablePartScratch {
    part: TableStylePart,
    /// Its logical `<w:pBdr>` edges, folded by its own direction at the end.
    pbdr_logical: PbdrLogical,
    /// Issue #726 — what else its `<w:tblPr>`, `<w:trPr>` and `<w:tcPr>`
    /// say, read as a table's own are.
    props: LooseProps,
}

impl TablePartScratch {
    /// The finished part, and what its `<w:tblPr>` gives the whole table.
    fn finish(self) -> (TableStylePart, StyledTableProps) {
        let Self {
            mut part,
            pbdr_logical,
            props,
        } = self;
        pbdr_logical.fold_into(&mut part.para);
        let (table, row, cell) = props.into_parts();
        part.cell_margins = cell.cell_margins;
        part.v_align = cell.own_v_align();
        part.text = cell.text;
        part.row = row.own_styled();
        (part, table.own_styled())
    }
}

impl TableScratch {
    /// Where a `<w:tblPr>` / `<w:trPr>` / `<w:tcPr>` child lands: the style
    /// itself or the current `<w:tblStylePr>`.
    fn target(&mut self) -> Option<&mut TablePartScratch> {
        match self.slot {
            PartSlot::Style => Some(&mut self.own),
            PartSlot::Part(region) => Some(self.parts.entry(region).or_default()),
            PartSlot::Ignored => None,
        }
    }
}

#[derive(Debug)]
struct StyleScratch {
    id: Option<String>,
    name: Option<String>,
    kind: Option<StyleKind>,
    based_on: Option<String>,
    next: Option<String>,
    link: Option<String>,
    para: ParaProperties,
    run: SpanStyle,
    /// Issue #395 — the style's logical `<w:pBdr>` edges, folded by its
    /// own direction in [`Self::into_def`].
    pbdr_logical: PbdrLogical,
    /// Issue #556 — the start tag's `w:default` claim.
    is_default: bool,
    /// Issue #658 — the style's user-interface children.
    gallery: engine::StyleGallery,
    /// Issue #356 — a table style's own properties.
    table: TableScratch,
}

impl StyleScratch {
    fn from_start(e: &BytesStart) -> Self {
        Self {
            id: attr_val(e, b"w:styleId"),
            name: None,
            /* Issue #640 — a style that names no type is a paragraph's. */
            kind: attr_val(e, b"w:type")
                .as_deref()
                .map_or(Some(StyleKind::Paragraph), parse_kind),
            based_on: None,
            next: None,
            link: None,
            para: ParaProperties::default(),
            run: SpanStyle::default(),
            pbdr_logical: PbdrLogical::default(),
            is_default: default_attr_on(e),
            gallery: engine::StyleGallery::default(),
            table: TableScratch::default(),
        }
    }

    /// The paragraph properties (and their logical `<w:pBdr>` edges) a
    /// `<w:pPr>` child of this style lands in: the style's own, or — in a
    /// table style's `<w:tblStylePr>` — that part's. `None` inside a part
    /// of no known region.
    fn para_target(&mut self) -> Option<(&mut ParaProperties, &mut PbdrLogical)> {
        match self.table.slot {
            PartSlot::Style => Some((&mut self.para, &mut self.pbdr_logical)),
            PartSlot::Part(region) => {
                let target = self.table.parts.entry(region).or_default();
                Some((&mut target.part.para, &mut target.pbdr_logical))
            }
            PartSlot::Ignored => None,
        }
    }

    /// The run properties a `<w:rPr>` child of this style lands in (see
    /// [`Self::para_target`]).
    fn run_target(&mut self) -> Option<&mut SpanStyle> {
        match self.table.slot {
            PartSlot::Style => Some(&mut self.run),
            PartSlot::Part(region) => {
                Some(&mut self.table.parts.entry(region).or_default().part.run)
            }
            PartSlot::Ignored => None,
        }
    }

    /// Issue #356 — one start / empty element of a TABLE style that the
    /// generic paragraph / run routing does not handle: `<w:tblStylePr>`
    /// (switches the slot), the band sizes, `<w:bidiVisual>` and
    /// `<w:tblBorders>` edges of `<w:tblPr>`, the `<w:shd>` and
    /// `<w:tcBorders>` edges of `<w:tcPr>`, and every other table, row and
    /// cell property as the table walk reads it (issue #726).
    /// `true` when consumed. `stack` is the open-element stack (the
    /// element itself not yet pushed).
    fn table_child(&mut self, name: &[u8], e: &BytesStart, stack: &[Vec<u8>]) -> bool {
        if self.kind != Some(StyleKind::Table) {
            return false;
        }
        let parent = stack.last().map(Vec::as_slice);
        let grand = stack.len().checked_sub(2).map(|i| stack[i].as_slice());
        let slot = self.table.slot;
        let table = &mut self.table;
        match (name, parent, grand) {
            (b"w:tblStylePr", _, _) => {
                table.slot = attr_val(e, b"w:type")
                    .as_deref()
                    .and_then(TableRegion::from_ooxml)
                    .map_or(PartSlot::Ignored, PartSlot::Part);
                true
            }
            (b"w:tblStyleRowBandSize", Some(b"w:tblPr"), _) => {
                if slot == PartSlot::Style {
                    table.row_band_size = ct_tbl::parse_band_size(e);
                }
                true
            }
            (b"w:tblStyleColBandSize", Some(b"w:tblPr"), _) => {
                if slot == PartSlot::Style {
                    table.col_band_size = ct_tbl::parse_band_size(e);
                }
                true
            }
            (b"w:bidiVisual", Some(b"w:tblPr"), _) => {
                if slot == PartSlot::Style {
                    table.bidi_visual = Some(toggle_on(e));
                }
                true
            }
            /* The style-level `<w:tblBorders>` are the table borders; a
            part's (rare) sit under its `<w:tcBorders>`, which follow
            them in schema order. */
            (edge, Some(b"w:tblBorders"), Some(b"w:tblPr")) => {
                let slot_borders = match slot {
                    PartSlot::Style => Some(&mut table.table_borders),
                    _ => table.target().map(|t| &mut t.part.borders),
                };
                if let Some(borders) = slot_borders {
                    set_border_edge(borders, edge, e);
                }
                true
            }
            (edge, Some(b"w:tcBorders"), Some(b"w:tcPr")) => {
                if let Some(t) = table.target() {
                    set_border_edge(&mut t.part.borders, edge, e);
                }
                true
            }
            (b"w:shd", Some(b"w:tcPr"), _) => {
                if let Some(t) = table.target() {
                    let (fill, pattern) = read_shd(e);
                    t.part.shading = fill;
                    t.part.shading_pattern = pattern.map(Box::new);
                }
                true
            }
            (
                _,
                Some(
                    container @ (b"w:tblPr" | b"w:tblCellMar" | b"w:trPr" | b"w:tcPr" | b"w:tcMar"),
                ),
                _,
            ) => {
                if let Some(t) = table.target() {
                    t.props.read(name, e, container);
                }
                true
            }
            _ => false,
        }
    }

    fn into_def(self) -> Option<StyleDef> {
        let id = self.id?;
        let kind = self.kind?;
        let mut para = self.para;
        self.pbdr_logical.fold_into(&mut para);
        /* Issue #356 — the whole-table part is the style-level formatting
        with `<w:tblStylePr w:type="wholeTable">` on top. */
        let table = (kind == StyleKind::Table).then(|| {
            let scratch = self.table;
            let (style_level, mut props) = scratch.own.finish();
            let mut parts = BTreeMap::new();
            for (region, part) in scratch.parts {
                let (mut part, table) = part.finish();
                if region == TableRegion::WholeTable {
                    props = table.over(props);
                } else if table.cell_margins != CellMargins::default() {
                    let own = part.cell_margins.unwrap_or_default();
                    part.cell_margins = Some(own.over(table.cell_margins));
                }
                parts.insert(region, part);
            }
            let style_level = TableStylePart {
                para: para.clone(),
                run: self.run.clone(),
                ..style_level
            };
            let whole = TableStylePart::fold(
                std::iter::once(&style_level).chain(parts.get(&TableRegion::WholeTable)),
            );
            parts.insert(TableRegion::WholeTable, whole);
            parts.retain(|_, p| !p.is_empty());
            Box::new(engine::TableStyle {
                id: id.clone(),
                name: self.name.clone().unwrap_or_default(),
                based_on: self.based_on.clone(),
                is_default: false,
                table_borders: scratch.table_borders,
                row_band_size: scratch.row_band_size,
                col_band_size: scratch.col_band_size,
                bidi_visual: scratch.bidi_visual,
                props,
                parts,
                source_xml: None,
            })
        });
        Some(StyleDef {
            id,
            name: self.name,
            kind,
            based_on: self.based_on,
            next: self.next,
            link: self.link,
            para,
            run: self.run,
            gallery: self.gallery,
            table,
        })
    }
}

/// Issue #658 — fold one user-interface child of `<w:style>`
/// (`<w:uiPriority w:val>`, and the `ST_OnOff` flags `<w:qFormat>`,
/// `<w:semiHidden>`, `<w:unhideWhenUsed>`, `<w:hidden>`) into the style
/// being read. `false` for any other element. A `w:uiPriority` that is no
/// integer is ignored (the style keeps its built-in / default priority).
fn apply_gallery_child(name: &[u8], e: &BytesStart, cur_style: &mut Option<StyleScratch>) -> bool {
    let Some(s) = cur_style.as_mut() else {
        return false;
    };
    let g = &mut s.gallery;
    match name {
        b"w:uiPriority" => {
            g.ui_priority = attr_val(e, b"w:val").and_then(|v| v.trim().parse::<i32>().ok());
        }
        b"w:qFormat" => g.q_format = toggle_on(e),
        b"w:semiHidden" => g.semi_hidden = toggle_on(e),
        b"w:unhideWhenUsed" => g.unhide_when_used = toggle_on(e),
        b"w:hidden" => g.hidden = toggle_on(e),
        _ => return false,
    }
    true
}

/// Issue #356 — one `<w:tblBorders>` / `<w:tcBorders>` edge child, of a
/// table style, a table or a cell, into `borders` (logical `start` / `end` =
/// left / right).
pub(crate) fn set_border_edge(borders: &mut Option<CellBorders>, edge: &[u8], e: &BytesStart) {
    let b = borders.get_or_insert_with(CellBorders::default);
    let slot = match edge {
        b"w:top" => &mut b.top,
        b"w:left" | b"w:start" => &mut b.left,
        b"w:bottom" => &mut b.bottom,
        b"w:right" | b"w:end" => &mut b.right,
        b"w:insideH" => &mut b.inside_h,
        b"w:insideV" => &mut b.inside_v,
        b"w:tl2br" => &mut b.tl2br,
        b"w:tr2bl" => &mut b.tr2bl,
        _ => return,
    };
    *slot = Some(parse_border_stroke(e));
}

fn apply_to_rpr(
    name: &[u8],
    e: &BytesStart,
    table: &mut StyleTable,
    cur_style: &mut Option<StyleScratch>,
    in_doc_defaults: bool,
) {
    if in_doc_defaults && cur_style.is_none() {
        apply_rpr(name, e, &mut table.defaults.run);
    } else if let Some(run) = cur_style.as_mut().and_then(StyleScratch::run_target) {
        apply_rpr(name, e, run);
    }
}

fn apply_to_ppr(
    name: &[u8],
    e: &BytesStart,
    table: &mut StyleTable,
    cur_style: &mut Option<StyleScratch>,
    in_doc_defaults: bool,
) {
    if let Some(para) = ppr_target(table, cur_style, in_doc_defaults) {
        apply_ppr(name, e, para);
    }
}

/// The paragraph properties a child of the open `<w:pPr>` lands in: the
/// document defaults', the open style's or its conditional part's.
fn ppr_target<'t>(
    table: &'t mut StyleTable,
    cur_style: &'t mut Option<StyleScratch>,
    in_doc_defaults: bool,
) -> Option<&'t mut ParaProperties> {
    match cur_style.as_mut() {
        Some(style) => style.para_target().map(|(para, _)| para),
        None => in_doc_defaults.then_some(&mut table.defaults.para),
    }
}

/// Issue #395 — one `<w:pBdr>` edge child of a style's (or the
/// docDefaults') `<w:pPr>`: a logical edge is held until the owner's
/// direction is known, a physical one lands in its slot.
fn apply_to_pbdr(
    name: &[u8],
    e: &BytesStart,
    table: &mut StyleTable,
    cur_style: &mut Option<StyleScratch>,
    defaults_pbdr: &mut PbdrLogical,
    in_doc_defaults: bool,
) {
    let (para, logical) = if in_doc_defaults && cur_style.is_none() {
        (&mut table.defaults.para, defaults_pbdr)
    } else if let Some(target) = cur_style.as_mut().and_then(StyleScratch::para_target) {
        target
    } else {
        return;
    };
    if !logical.accept(name, e) {
        apply_pbdr_edge(name, e, para);
    }
}

/// Audit gap A.M17 — fold `<w:numPr>` children inside a style's `<w:pPr>`
/// into the style's `para.list_item`. The style cascade then propagates
/// the binding to any paragraph referencing this style by `<w:pStyle>`.
/// Called from the styles parser when the event stack carries
/// `<w:style>/<w:pPr>/<w:numPr>`. Issue #651 — each half as spelled: a style
/// holding only `<w:ilvl>` moves within the list its parent names (it used to
/// read as `numId` 0, Word's "no list").
fn apply_to_numpr_style(
    name: &[u8],
    e: &BytesStart,
    cur_style: &mut Option<StyleScratch>,
    defaults_para: &mut ParaProperties,
    in_doc_defaults: bool,
) {
    let target = if in_doc_defaults && cur_style.is_none() {
        &mut defaults_para.list_item
    } else if let Some((para, _)) = cur_style.as_mut().and_then(StyleScratch::para_target) {
        &mut para.list_item
    } else {
        return;
    };
    let val = attr_val(e, b"w:val");
    let val = val.as_deref().map(str::trim);
    match name {
        b"w:numId" => {
            if let Some(v) = val.and_then(|v| v.parse().ok()) {
                target.get_or_insert_default().num_id = Some(v);
            }
        }
        b"w:ilvl" => {
            if let Some(v) = val.and_then(|v| v.parse().ok()) {
                target.get_or_insert_default().ilvl = Some(v);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::Alignment;

    const SAMPLE: &[u8] = br#"<?xml version="1.0"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults>
    <w:rPrDefault><w:rPr><w:rFonts w:ascii="Liberation Sans"/></w:rPr></w:rPrDefault>
    <w:pPrDefault><w:pPr><w:jc w:val="start"/></w:pPr></w:pPrDefault>
  </w:docDefaults>
  <w:style w:type="paragraph" w:styleId="BaseStyle">
    <w:name w:val="Base Style"/>
    <w:rPr><w:b/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="ChildStyle">
    <w:name w:val="Child Style"/>
    <w:basedOn w:val="BaseStyle"/>
    <w:next w:val="BaseStyle"/>
    <w:rPr><w:i/></w:rPr>
    <w:pPr><w:jc w:val="center"/></w:pPr>
  </w:style>
  <w:style w:type="character" w:styleId="Emphasis">
    <w:rPr><w:i/></w:rPr>
  </w:style>
</w:styles>"#;

    #[test]
    fn parses_doc_defaults() {
        let t = parse_styles_xml(SAMPLE).expect("parse");
        assert_eq!(t.defaults.para.alignment, Some(Alignment::Start));
        assert!(t.defaults.run.font_family.is_some());
    }

    #[test]
    fn parses_styles_and_kinds() {
        let t = parse_styles_xml(SAMPLE).expect("parse");
        assert_eq!(t.by_id.len(), 3);
        let base = t.by_id.get("BaseStyle").unwrap();
        assert_eq!(base.kind, StyleKind::Paragraph);
        assert_eq!(base.based_on, None);
        assert_eq!(base.next, None);
        assert_eq!(base.run.bold, Some(true));
        /* Issue #297 — the display name, not the id. */
        assert_eq!(base.name.as_deref(), Some("Base Style"));
        assert_eq!(t.by_id["Emphasis"].name, None, "no <w:name>");

        let child = t.by_id.get("ChildStyle").unwrap();
        assert_eq!(child.based_on.as_deref(), Some("BaseStyle"));
        /* Issue #277 — `<w:next>` drives Enter-at-end. */
        assert_eq!(child.next.as_deref(), Some("BaseStyle"));
        assert_eq!(child.run.italic, Some(true));
        assert_eq!(child.para.alignment, Some(Alignment::Center));

        let emphasis = t.by_id.get("Emphasis").unwrap();
        assert_eq!(emphasis.kind, StyleKind::Character);
    }

    /// Issue #395 — `<w:pPr><w:pBdr>` on a style and on the docDefaults:
    /// physical edges as read, `nil` as a set "no border" edge, logical
    /// edges by the owner's OWN direction (`<w:bidi>` after `<w:pBdr>`),
    /// table-border children never mistaken for paragraph borders.
    #[test]
    fn parses_paragraph_borders_on_styles_and_doc_defaults() {
        let xml = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults><w:pPrDefault><w:pPr><w:pBdr><w:between w:val="single" w:sz="4"/></w:pBdr></w:pPr></w:pPrDefault></w:docDefaults>
  <w:style w:type="paragraph" w:styleId="Title"><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="8" w:space="4" w:color="4F81BD"/></w:pBdr></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="NoTop"><w:pPr><w:pBdr><w:top w:val="nil"/></w:pBdr></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="Rtl"><w:pPr><w:pBdr><w:start w:val="single"/><w:end w:val="double"/></w:pBdr><w:bidi/></w:pPr></w:style>
  <w:style w:type="table" w:styleId="Grid"><w:tblPr><w:tblBorders><w:top w:val="single"/></w:tblBorders></w:tblPr></w:style>
</w:styles>"#;
        let t = parse_styles_xml(xml).expect("parse");
        let between = t.defaults.para.borders.clone().expect("defaults pBdr");
        assert!(between.inside_h.is_some() && between.top.is_none());

        let title = t.by_id["Title"].para.borders.clone().expect("Title pBdr");
        let bottom = title.bottom.expect("bottom");
        assert_eq!(bottom.size_eighth_pt, 8);
        assert_eq!(bottom.color, Some([0x4F, 0x81, 0xBD, 255]));

        let no_top = t.by_id["NoTop"].para.borders.clone().expect("NoTop pBdr");
        assert_eq!(no_top.top.map(|s| s.style), Some(engine::BorderStyle::None));

        let rtl = &t.by_id["Rtl"].para;
        let b = rtl.borders.clone().expect("Rtl pBdr");
        assert_eq!(
            b.right.map(|s| s.style),
            Some(engine::BorderStyle::Single),
            "start = right in the style's own RTL"
        );
        assert_eq!(b.left.map(|s| s.style), Some(engine::BorderStyle::Double));
        assert!(rtl.border_spelling.start && rtl.border_spelling.end);

        assert!(
            t.by_id["Grid"].para.borders.is_none(),
            "a table style's tblBorders are not paragraph borders"
        );
    }

    /// Issue #556 — `w:default` per style type, the LAST claimant of a
    /// type winning (§17.7.4.17); `0` / `false` / `off` claim nothing; a
    /// table / numbering default is not a paragraph or character one.
    #[test]
    fn the_last_default_claimant_of_each_type_wins() {
        let xml =
            br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:default="1" w:styleId="First"/>
  <w:style w:type="paragraph" w:default="true" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
  <w:style w:type="paragraph" w:default="0" w:styleId="NotIt"/>
  <w:style w:type="paragraph" w:default="off" w:styleId="NorThis"/>
  <w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"/>
  <w:style w:type="table" w:default="1" w:styleId="TableNormal"/>
  <w:style w:type="numbering" w:default="1" w:styleId="NoList"/>
</w:styles>"#;
        let t = parse_styles_xml(xml).expect("parse");
        assert_eq!(t.default_paragraph.as_deref(), Some("Normal"));
        assert_eq!(t.default_character.as_deref(), Some("DefaultParagraphFont"));
        assert_eq!(t.applied_paragraph_style(None), Some("Normal"));
        assert_eq!(t.applied_paragraph_style(Some("First")), Some("First"));
        assert_eq!(
            t.applied_paragraph_style(Some("Missing")),
            Some("Normal"),
            "an undefined pStyle takes the default"
        );
        assert_eq!(
            t.applied_paragraph_style(Some("DefaultParagraphFont")),
            Some("Normal"),
            "a character style is no paragraph style"
        );

        let none = parse_styles_xml(SAMPLE).expect("parse");
        assert_eq!(none.default_paragraph, None, "no claimant");
        assert_eq!(none.applied_paragraph_style(None), None);
        assert_eq!(none.applied_paragraph_style(Some("Missing")), None);
    }

    /// Issue #356 — a table style's whole-table formatting (style-level
    /// pPr / rPr / tcPr, tblPr borders + band sizes, wholeTable part) and
    /// its conditional parts each land in their own slot; a part's rPr
    /// never leaks into the style-level run; an unknown part type is
    /// dropped; the last `w:default` table style is recorded.
    #[test]
    fn parses_table_style_parts() {
        let xml = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:tblPr><w:tblCellMar><w:left w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
  <w:style w:type="table" w:styleId="GridTable4">
    <w:name w:val="Grid Table 4"/>
    <w:basedOn w:val="TableNormal"/>
    <w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>
    <w:rPr><w:sz w:val="20"/></w:rPr>
    <w:tblPr>
      <w:tblStyleRowBandSize w:val="1"/><w:tblStyleColBandSize w:val="2"/>
      <w:tblBorders><w:top w:val="single" w:sz="4" w:color="8EAADB"/><w:insideH w:val="single" w:sz="4" w:color="8EAADB"/></w:tblBorders>
    </w:tblPr>
    <w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="F2F2F2"/></w:tcPr>
    <w:tblStylePr w:type="firstRow">
      <w:rPr><w:b/><w:bCs/><w:color w:val="FFFFFF"/></w:rPr>
      <w:tcPr><w:tcBorders><w:top w:val="single" w:sz="4" w:color="4472C4"/><w:insideV w:val="nil"/></w:tcBorders><w:shd w:val="clear" w:color="auto" w:fill="4472C4"/></w:tcPr>
    </w:tblStylePr>
    <w:tblStylePr w:type="band1Horz"><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="D9E2F3"/></w:tcPr></w:tblStylePr>
    <w:tblStylePr w:type="wholeTable"><w:pPr><w:jc w:val="center"/></w:pPr></w:tblStylePr>
    <w:tblStylePr w:type="bogus"><w:rPr><w:i/></w:rPr></w:tblStylePr>
  </w:style>
</w:styles>"#;
        let t = parse_styles_xml(xml).expect("parse");
        assert_eq!(t.default_table.as_deref(), Some("TableNormal"));
        let def = &t.by_id["GridTable4"];
        assert_eq!(def.kind, StyleKind::Table);
        assert_eq!(def.run.bold, None, "the firstRow rPr stays in its part");
        assert_eq!(def.run.italic, None, "an unknown part is dropped");
        let style = def.table.as_deref().expect("a table style");
        assert_eq!(style.based_on.as_deref(), Some("TableNormal"));
        assert_eq!(
            (style.row_band_size, style.col_band_size),
            (Some(1), Some(2))
        );
        let tb = style.table_borders.as_ref().expect("tblBorders");
        assert_eq!(
            tb.top.as_ref().unwrap().color,
            Some([0x8E, 0xAA, 0xDB, 255])
        );
        assert!(tb.inside_h.is_some() && tb.left.is_none());
        let whole = &style.parts[&TableRegion::WholeTable];
        assert_eq!(whole.run.font_size, Some(10.0));
        assert_eq!(whole.shading, Some([0xF2, 0xF2, 0xF2, 255]));
        assert_eq!(
            whole.para.alignment,
            Some(Alignment::Center),
            "wholeTable part"
        );
        assert_eq!(
            whole.para.line_height,
            Some(engine::LineHeight::Auto { twips: 240 }),
            "style-level pPr"
        );
        let first = &style.parts[&TableRegion::FirstRow];
        assert_eq!(first.run.bold, Some(true));
        assert_eq!(first.run.color, Some([255, 255, 255, 255]));
        assert_eq!(first.shading, Some([0x44, 0x72, 0xC4, 255]));
        let fb = first.borders.as_ref().expect("tcBorders");
        assert_eq!(
            fb.top.as_ref().unwrap().color,
            Some([0x44, 0x72, 0xC4, 255])
        );
        assert_eq!(
            fb.inside_v.as_ref().map(|s| s.style.clone()),
            Some(engine::BorderStyle::None)
        );
        assert_eq!(
            style.parts[&TableRegion::Band1Horz].shading,
            Some([0xD9, 0xE2, 0xF3, 255])
        );
        assert_eq!(style.parts.len(), 3, "whole table, first row, band 1");
        assert!(
            t.by_id["TableNormal"]
                .table
                .as_ref()
                .unwrap()
                .parts
                .is_empty()
        );
        assert!(t.by_id["GridTable4"].para.borders.is_none());
        let other_kinds = parse_styles_xml(SAMPLE).expect("parse");
        assert!(other_kinds.by_id.values().all(|d| d.table.is_none()));
    }
}
