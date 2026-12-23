//! `engine::numbering` — Sprint 13 (#11 → #12).
//!
//! In-memory mirror of OOXML's tripartite numbering graph
//! (`<w:numbering>` ↦ `<w:abstractNum>` ↦ `<w:lvl>`):
//!
//! ```text
//! Paragraph<w:pPr><w:numPr><w:numId N>  ──> NumInstance.num_id = N
//!                                              │
//!                                              ▼
//!                              NumInstance.abstract_num_id = A
//!                                              │
//!                                              ▼
//!                                  AbstractNum.levels[ilvl]
//! ```
//!
//! Sprint 13 owns the **synthesis** path. Issue #689 — a list toggle
//! (`DocumentTree::toggle_list_on_range`) continues the list of an
//! adjacent paragraph of the same kind, and otherwise starts a NEW list:
//! [`NumberingDefinitions::start_new_list`] mints a fresh `<w:num>` over
//! the stock `<w:abstractNum>` (appended once, then reused — repeated
//! toggles never inflate the abstract definitions). Every choice is made
//! in sorted-id order, never `HashMap` order, so a replay picks the same
//! ids.
//!
//! Reader-side parsing lives in `crates/format-docx/src/parts/numbering.rs`;
//! that crate converts its `NumberingDefinitions` into this engine
//! mirror at archive-open time. The format-docx counterpart is the
//! source of truth for parse semantics; this module is the source of
//! truth for editing + synthesis.

use crate::Indent;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use text_pipeline::SymbolFont;

/// `<w:numFmt w:val>` — number/marker format. Engine ships the common
/// formats; `Other` preserves the source token so a round-trip stays
/// lossless.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum NumFmt {
    Decimal,
    DecimalZero,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    Bullet,
    None,
    Other(String),
}

/// One `<w:lvl>` entry inside an `<w:abstractNum>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct LvlDef {
    pub ilvl: u8,
    pub start: i32,
    pub num_fmt: NumFmt,
    /// `<w:lvlText>` — marker template with `%1`..`%9` counter refs.
    pub lvl_text: String,
    pub lvl_restart: Option<u8>,
    pub indent: Indent,
    /// Issue #730 — the face the level's marker is set in
    /// (`<w:lvl><w:rPr><w:rFonts>`: `w:ascii`, else `w:hAnsi` / `w:cs` /
    /// `w:eastAsia`). Word's default bullet is `lvlText` U+F0B7 with
    /// `Symbol`: the code means a bullet only through that face's code
    /// page, so [`marker_in_font`] reads it through the symbol-font table
    /// when the marker is stamped. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker_font: Option<String>,
}

impl Default for LvlDef {
    fn default() -> Self {
        Self {
            ilvl: 0,
            start: 1,
            num_fmt: NumFmt::Decimal,
            lvl_text: String::new(),
            lvl_restart: None,
            indent: Indent::default(),
            marker_font: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct AbstractNum {
    pub id: u32,
    pub levels: Vec<LvlDef>,
}

impl AbstractNum {
    pub fn level(&self, ilvl: u8) -> Option<&LvlDef> {
        self.levels.iter().find(|l| l.ilvl == ilvl)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LvlOverride {
    pub ilvl: u8,
    pub start_override: Option<i32>,
    pub lvl: Option<LvlDef>,
}

/// `<w:num w:numId>` — paragraph-referenced instance binding a numId
/// to an abstractNumId (plus optional per-level overrides).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct NumInstance {
    pub num_id: u32,
    pub abstract_num_id: u32,
    pub overrides: Vec<LvlOverride>,
}

impl NumInstance {
    pub fn lvl_override(&self, ilvl: u8) -> Option<&LvlOverride> {
        self.overrides.iter().find(|o| o.ilvl == ilvl)
    }
}

/// Sprint 13 (#12) — discriminator used by
/// [`NumberingDefinitions::start_new_list`] to pick which stock
/// hierarchy to reuse or append. `Off` is handled by the caller; this
/// enum covers only the two synthesisable kinds.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSynthesisKind {
    Bullet,
    Number,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct NumberingDefinitions {
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub abstract_nums: HashMap<u32, AbstractNum>,
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub num_instances: HashMap<u32, NumInstance>,
    /// Sprint 13 (#12) — flips to `true` when the engine appends a
    /// definition ([`Self::start_new_list`]: a fresh `Num`, and an
    /// `AbstractNum` when no stock one exists). When `false` the writer
    /// keeps the OPC passthrough byte-identical; a toggle that joins an
    /// existing list leaves the store (and this flag) untouched.
    pub dirty: bool,
}

impl NumberingDefinitions {
    /// Issue #679 — every level definition the store holds: the abstract
    /// numberings' levels and the instances' override levels.
    pub fn levels(&self) -> impl Iterator<Item = &LvlDef> {
        self.abstract_nums
            .values()
            .flat_map(|a| a.levels.iter())
            .chain(
                self.num_instances
                    .values()
                    .flat_map(|n| n.overrides.iter().filter_map(|o| o.lvl.as_ref())),
            )
    }

    /// [`Self::levels`], mutably (the restore repair's list indents).
    pub fn levels_mut(&mut self) -> impl Iterator<Item = &mut LvlDef> {
        self.abstract_nums
            .values_mut()
            .flat_map(|a| a.levels.iter_mut())
            .chain(
                self.num_instances
                    .values_mut()
                    .flat_map(|n| n.overrides.iter_mut().filter_map(|o| o.lvl.as_mut())),
            )
    }

    /// Resolve `(num_id, ilvl)` → effective `LvlDef`. Override wins
    /// over the abstract definition.
    pub fn level_for(&self, num_id: u32, ilvl: u8) -> Option<&LvlDef> {
        let num = self.num_instances.get(&num_id)?;
        if let Some(ovr) = num.lvl_override(ilvl)
            && let Some(lvl) = &ovr.lvl
        {
            return Some(lvl);
        }
        let abs = self.abstract_nums.get(&num.abstract_num_id)?;
        abs.level(ilvl)
    }

    /// `<w:start>` for `(num_id, ilvl)`, with `<w:startOverride>`
    /// taking priority.
    pub fn start_for(&self, num_id: u32, ilvl: u8) -> Option<i32> {
        let num = self.num_instances.get(&num_id)?;
        if let Some(ovr) = num.lvl_override(ilvl)
            && let Some(s) = ovr.start_override
        {
            return Some(s);
        }
        self.level_for(num_id, ilvl).map(|l| l.start)
    }

    /// Issue #689 — the list kind `num_id` renders as: its abstract
    /// definition's level 0 is a bullet ([`ListSynthesisKind::Bullet`])
    /// or a decimal counter ([`ListSynthesisKind::Number`]); `None` for
    /// an unknown num or any other format (letters, roman, none, …).
    /// This is what "the adjacent paragraph is in a list of the same
    /// kind" means for a list toggle.
    pub fn list_kind_of(&self, num_id: u32) -> Option<ListSynthesisKind> {
        let num = self.num_instances.get(&num_id)?;
        let abs = self.abstract_nums.get(&num.abstract_num_id)?;
        [ListSynthesisKind::Bullet, ListSynthesisKind::Number]
            .into_iter()
            .find(|kind| abstract_matches_kind(abs, *kind))
    }

    /// Issue #689 — mint a fresh `<w:num>` that starts a NEW list of
    /// `kind` (Word's rule: a list toggled on paragraphs that do not
    /// continue an adjacent list of the same kind starts its own count —
    /// numbering counters are kept per `numId`, so sharing one numId
    /// would continue another list's count).
    ///
    /// The num references the lowest-id `AbstractNum` whose levels ARE
    /// the stock hierarchy for `kind` (exact equality — an opened
    /// document's custom decimal list, with its own `lvlText`, indents or
    /// start values, is never borrowed), so repeated toggles never
    /// inflate the abstract definitions; only when none exists is a stock
    /// `AbstractNum` appended. The new num carries no overrides. Ids are
    /// chosen in sorted order (never by `HashMap` iteration), so the same
    /// command picks the same ids in the live session and in a recovery
    /// replay of it. Always sets `self.dirty`.
    pub fn start_new_list(&mut self, kind: ListSynthesisKind) -> u32 {
        let stock = stock_levels_for(kind);
        let abs_id = self
            .abstract_nums
            .iter()
            .filter(|(_, a)| a.levels == stock)
            .map(|(id, _)| *id)
            .min()
            .unwrap_or_else(|| {
                let id = self.next_abstract_id();
                self.abstract_nums.insert(
                    id,
                    AbstractNum {
                        id,
                        levels: stock.clone(),
                    },
                );
                id
            });
        let new_num_id = self.next_num_id();
        self.num_instances.insert(
            new_num_id,
            NumInstance {
                num_id: new_num_id,
                abstract_num_id: abs_id,
                overrides: Vec::new(),
            },
        );
        self.dirty = true;
        new_num_id
    }

    /// Issue #744 — do the lists `a` and `b` number the same way, so that
    /// "Continue numbering" may join one to the other: the same abstract
    /// definition, or the same [`Self::list_kind_of`] (two decimal lists,
    /// two bullet lists).
    pub fn same_list_kind(&self, a: u32, b: u32) -> bool {
        let abs = |n: u32| self.num_instances.get(&n).map(|i| i.abstract_num_id);
        if abs(a).is_some() && abs(a) == abs(b) {
            return true;
        }
        let kind = self.list_kind_of(a);
        kind.is_some() && kind == self.list_kind_of(b)
    }

    /// Issue #744 — Word's "Restart at 1": a fresh `<w:num>` over
    /// `num_id`'s abstract definition (its own level overrides kept) with
    /// a `<w:startOverride>` on every level, set to that level's start.
    /// Counters are kept per numId here, so the new num alone restarts
    /// the count; Word keeps them per abstract definition and restarts a
    /// num's level only through its start override (ECMA-376 §17.9.26),
    /// which is why every level carries one — the saved document numbers
    /// as the editor does. `None` for an unknown num. Sets `self.dirty`.
    pub fn restart_list(&mut self, num_id: u32) -> Option<u32> {
        let source = self.num_instances.get(&num_id)?.clone();
        let abs = self.abstract_nums.get(&source.abstract_num_id)?;
        let mut levels: Vec<u8> = abs.levels.iter().map(|l| l.ilvl).collect();
        levels.extend(source.overrides.iter().map(|o| o.ilvl));
        levels.sort_unstable();
        levels.dedup();
        let overrides = levels
            .into_iter()
            .map(|ilvl| LvlOverride {
                ilvl,
                start_override: Some(self.level_for(num_id, ilvl).map_or(1, |l| l.start)),
                lvl: source.lvl_override(ilvl).and_then(|o| o.lvl.clone()),
            })
            .collect();
        let new_num_id = self.next_num_id();
        self.num_instances.insert(
            new_num_id,
            NumInstance {
                num_id: new_num_id,
                abstract_num_id: source.abstract_num_id,
                overrides,
            },
        );
        self.dirty = true;
        Some(new_num_id)
    }

    /// Issue #768 — the distance one indent step moves an item at `ilvl`
    /// of `num_id` (twips): the gap between its level's text indent and
    /// the next level's (what a demotion would move it), else the
    /// previous level's, else a quarter inch.
    pub fn indent_step(&self, num_id: u32, ilvl: u8) -> i32 {
        let start = |l: u8| self.level_for(num_id, l).map(|d| d.indent.start_twips);
        let here = start(ilvl);
        let next = ilvl.checked_add(1).and_then(start);
        let prev = ilvl.checked_sub(1).and_then(start);
        match (here, next, prev) {
            (Some(h), Some(n), _) if n > h => n - h,
            (Some(h), _, Some(p)) if h > p => h - p,
            _ => 360,
        }
    }

    /// Issue #768 — Word's Tab on the FIRST item of a list: every level
    /// of `num_id` moves `delta` indent steps ([`Self::indent_step`] of
    /// the item's level `ilvl`), so the whole list shifts and each item
    /// keeps its level. A step left stops where some level's first line
    /// would cross the margin; every indent stays inside Word's 22 in.
    /// The list gets an abstract definition of its own first when another
    /// num shares its abstract (the stock one every toggled list borrows),
    /// so no other list moves. `false` when nothing moves. Sets
    /// `self.dirty` when something does.
    pub fn shift_list_indent(&mut self, num_id: u32, ilvl: u8, delta: i8) -> bool {
        let max = crate::point_bounds::MAX_POINT_FIELD_TWIPS;
        let Some(num) = self.num_instances.get(&num_id) else {
            return false;
        };
        let abs_id = num.abstract_num_id;
        let Some(abs) = self.abstract_nums.get(&abs_id) else {
            return false;
        };
        let levels: Vec<Indent> = abs
            .levels
            .iter()
            .map(|l| l.indent)
            .chain(
                num.overrides
                    .iter()
                    .filter_map(|o| o.lvl.as_ref().map(|l| l.indent)),
            )
            .collect();
        let mut shift = self.indent_step(num_id, ilvl) * i32::from(delta);
        if shift < 0 {
            /* The first line of a level starts at start − hanging +
            firstLine; none may leave the text area. */
            let room = levels
                .iter()
                .map(|i| i.start_twips - i.hanging_twips + i.first_line_twips)
                .min()
                .unwrap_or(0)
                .max(0);
            shift = shift.max(-room);
        } else {
            let room = levels
                .iter()
                .map(|i| max - i.start_twips)
                .min()
                .unwrap_or(0)
                .max(0);
            shift = shift.min(room);
        }
        if shift == 0 {
            return false;
        }
        let shared = self
            .num_instances
            .values()
            .any(|n| n.num_id != num_id && n.abstract_num_id == abs_id);
        let target = if shared {
            let id = self.next_abstract_id();
            let mut copy = abs.clone();
            copy.id = id;
            self.abstract_nums.insert(id, copy);
            if let Some(n) = self.num_instances.get_mut(&num_id) {
                n.abstract_num_id = id;
            }
            id
        } else {
            abs_id
        };
        let moved = |indent: &mut Indent| {
            indent.set_start((indent.start_twips + shift).clamp(-max, max));
        };
        if let Some(abs) = self.abstract_nums.get_mut(&target) {
            for lvl in &mut abs.levels {
                moved(&mut lvl.indent);
            }
        }
        if let Some(n) = self.num_instances.get_mut(&num_id) {
            for lvl in n.overrides.iter_mut().filter_map(|o| o.lvl.as_mut()) {
                moved(&mut lvl.indent);
            }
        }
        self.dirty = true;
        true
    }

    /// Smallest `u32` not present in `self.num_instances` (1-based —
    /// Word never uses `numId 0`).
    fn next_num_id(&self) -> u32 {
        let mut id = 1u32;
        while self.num_instances.contains_key(&id) {
            id = id.saturating_add(1);
        }
        id
    }

    /// Smallest `u32` not present in `self.abstract_nums` (0-based —
    /// Word's stock numbering.xml starts abstractNumId at 0).
    fn next_abstract_id(&self) -> u32 {
        let mut id = 0u32;
        while self.abstract_nums.contains_key(&id) {
            id = id.saturating_add(1);
        }
        id
    }
}

/// True when `abs` lists as `kind`: level 0 is a `Bullet` (bullet
/// lists) or a `Decimal` counter (numbered lists). Issue #689 — this is
/// only the list's KIND ([`NumberingDefinitions::list_kind_of`], "is the
/// adjacent paragraph's list a numbered one?"); which abstract a NEW
/// list borrows is decided by exact equality with the stock levels
/// ([`NumberingDefinitions::start_new_list`]).
fn abstract_matches_kind(abs: &AbstractNum, kind: ListSynthesisKind) -> bool {
    let Some(lvl0) = abs.level(0) else {
        return false;
    };
    match kind {
        ListSynthesisKind::Bullet => matches!(lvl0.num_fmt, NumFmt::Bullet),
        ListSynthesisKind::Number => matches!(lvl0.num_fmt, NumFmt::Decimal),
    }
}

/// Word's stock 9-level bullet / decimal hierarchies. Marker glyphs,
/// indents (twips), and `lvl_text` templates match the values
/// Word.exe stamps on a freshly-clicked "Bullet" / "Number" toolbar
/// button.
fn stock_levels_for(kind: ListSynthesisKind) -> Vec<LvlDef> {
    match kind {
        ListSynthesisKind::Bullet => stock_bullet_levels(),
        ListSynthesisKind::Number => stock_number_levels(),
    }
}

/// Word's stock bullet glyphs cycled across nine levels:
/// `• ◦ ▪ • ◦ ▪ • ◦ ▪`. Word actually uses Symbol-font codepoints; we
/// substitute Unicode equivalents so the engine renders without a
/// fancy private-use lookup.
fn stock_bullet_levels() -> Vec<LvlDef> {
    const GLYPHS: [&str; 9] = ["•", "◦", "▪", "•", "◦", "▪", "•", "◦", "▪"];
    (0..9u8)
        .map(|i| LvlDef {
            ilvl: i,
            start: 1,
            num_fmt: NumFmt::Bullet,
            lvl_text: GLYPHS[i as usize].to_string(),
            lvl_restart: None,
            /* Each level deepens by 360 twips (0.25 inch). */
            indent: Indent {
                start_twips: 720 + 360 * i32::from(i),
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            },
            marker_font: None,
        })
        .collect()
}

/// Word's stock decimal/letter/roman hierarchy: 1., a., i., 1., a.,
/// i., 1., a., i. Cycle matches Word's default ordered-list
/// outline.
fn stock_number_levels() -> Vec<LvlDef> {
    const FORMATS: [NumFmt; 9] = [
        NumFmt::Decimal,
        NumFmt::LowerLetter,
        NumFmt::LowerRoman,
        NumFmt::Decimal,
        NumFmt::LowerLetter,
        NumFmt::LowerRoman,
        NumFmt::Decimal,
        NumFmt::LowerLetter,
        NumFmt::LowerRoman,
    ];
    /* `lvl_text` per level — `%1.`, `%2.`, `%3.`, … with each
    placeholder pointing at its own level's counter. */
    (0..9u8)
        .map(|i| LvlDef {
            ilvl: i,
            start: 1,
            num_fmt: FORMATS[i as usize].clone(),
            lvl_text: format!("%{}.", i + 1),
            lvl_restart: None,
            indent: Indent {
                start_twips: 720 + 360 * i32::from(i),
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            },
            marker_font: None,
        })
        .collect()
}

/* ---------------------------------------------------------------- */
/* Marker resolution                                                */
/* ---------------------------------------------------------------- */

/// Render the marker string for one list paragraph given its
/// `(num_id, ilvl)` and the running counter state. Walks the level
/// template (`%1`/`%2`/...) substituting each placeholder with the
/// formatted counter at that ancestor level. Non-`%N` characters
/// (bullet glyphs, separators) pass through verbatim.
pub fn render_marker(
    defs: &NumberingDefinitions,
    num_id: u32,
    ilvl: u8,
    counters: &HashMap<(u32, u8), i32>,
) -> Option<String> {
    let lvl = defs.level_for(num_id, ilvl)?;
    let mut out = String::with_capacity(lvl.lvl_text.len() + 4);
    let mut chars = lvl.lvl_text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(&nxt) = chars.peek() else {
            out.push('%');
            continue;
        };
        let Some(n) = nxt.to_digit(10) else {
            out.push('%');
            continue;
        };
        if !(1..=9).contains(&n) {
            out.push('%');
            continue;
        }
        chars.next();
        let target_ilvl = (n - 1) as u8;
        let v = counters.get(&(num_id, target_ilvl)).copied().unwrap_or(0);
        let fmt = defs
            .level_for(num_id, target_ilvl)
            .map(|l| l.num_fmt.clone())
            .unwrap_or(NumFmt::Decimal);
        out.push_str(&format_counter(v, &fmt));
    }
    Some(marker_in_font(lvl.marker_font.as_deref(), out))
}

/// Issue #730 — a rendered marker as the level's font draws it: when
/// `font` is one of Word's symbol faces (Symbol, Wingdings, Wingdings 2 /
/// 3) every code of its page reads as the Unicode character it stands for
/// (`U+F0B7` in Symbol → `•`; `text_pipeline::symbol_fonts`, the ONE
/// table), any other face leaves the marker alone. Both marker resolvers
/// (this module's [`render_marker`] and `format-docx`'s
/// `numbering_resolver`) call it, so a marker is stamped
/// ([`crate::Paragraph::resolved_marker`]) already readable: layout, the
/// PDF structure tree and the text a reader copies all see `•`, while the
/// level's `lvlText` — the stored text — stays as the document wrote it.
pub fn marker_in_font(font: Option<&str>, marker: String) -> String {
    let Some(symbol_font) = font.and_then(SymbolFont::of_family) else {
        return marker;
    };
    match symbol_font.map_text(&marker) {
        std::borrow::Cow::Borrowed(_) => marker,
        std::borrow::Cow::Owned(mapped) => mapped,
    }
}

fn format_counter(n: i32, fmt: &NumFmt) -> String {
    match fmt {
        NumFmt::Decimal => n.to_string(),
        NumFmt::DecimalZero => format!("{n:02}"),
        NumFmt::LowerLetter => letter(n, false),
        NumFmt::UpperLetter => letter(n, true),
        NumFmt::LowerRoman => roman(n).to_lowercase(),
        NumFmt::UpperRoman => roman(n),
        NumFmt::Bullet => String::new(),
        NumFmt::None => String::new(),
        NumFmt::Other(_) => n.to_string(),
    }
}

fn letter(n: i32, upper: bool) -> String {
    if n <= 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut k = n;
    let base = if upper { b'A' } else { b'a' };
    while k > 0 {
        let r = (k - 1) % 26;
        out.insert(0, char::from(base + r as u8));
        k = (k - 1) / 26;
    }
    out
}

fn roman(n: i32) -> String {
    let n = n.clamp(1, 3999);
    const TBL: [(i32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    let mut k = n;
    for (val, sym) in TBL {
        while k >= val {
            out.push_str(sym);
            k -= val;
        }
    }
    out
}

/* ---------------------------------------------------------------- */
/* Whole-document marker resolver                                   */
/* ---------------------------------------------------------------- */

/// Sprint 13 (#12) — render `Paragraph::resolved_marker` for every
/// list paragraph in `paragraphs`, honouring outline-reset semantics
/// (visiting level `N` drops all counters at level `> N` for the
/// same `num_id`). Mirrors `format-docx::numbering_resolver` but
/// runs on the in-memory engine model so post-ToggleList mutations
/// refresh markers without re-traversing `other_entries`.
pub fn resolve_markers_in_place(
    paragraphs: &mut [&mut crate::Paragraph],
    defs: &NumberingDefinitions,
) {
    let items: Vec<Option<crate::ListItem>> = paragraphs.iter().map(|p| p.list_item).collect();
    let expected = compute_markers(&items, defs);
    for (para, (marker, indent)) in paragraphs.iter_mut().zip(expected) {
        para.resolved_marker = marker;
        para.resolved_list_indent = indent;
    }
}

/// Issue #50 — pure marker/indent computation for a document-ordered
/// sequence of paragraph list bindings. Returns one `(marker, indent)`
/// pair per input item (`(None, None)` for non-list items). Shared by
/// [`resolve_markers_in_place`] (stamps unconditionally on an owned
/// slice) and `DocumentTree::with_list_markers_refreshed` (diff-applies
/// so untouched paragraphs keep their `im::Vector` structural sharing).
///
/// The level's `<w:ind>` (start + hanging gutter) rides along with the
/// marker text: that geometry is what separates a visible, indented
/// list from a bullet glyph painted under the first text glyph. Layout
/// falls back to it when the paragraph carries no direct indent.
pub fn compute_markers(
    items: &[Option<crate::ListItem>],
    defs: &NumberingDefinitions,
) -> Vec<(Option<String>, Option<Indent>)> {
    let mut counters: HashMap<(u32, u8), i32> = HashMap::new();
    let mut max_seen_ilvl: HashMap<u32, u8> = HashMap::new();
    items
        .iter()
        .map(|item| {
            let Some(crate::ListItem { num_id, ilvl }) = *item else {
                return (None, None);
            };
            if let Some(&max) = max_seen_ilvl.get(&num_id) {
                for deeper in ilvl.saturating_add(1)..=max {
                    counters.remove(&(num_id, deeper));
                }
            }
            max_seen_ilvl
                .entry(num_id)
                .and_modify(|m| *m = (*m).max(ilvl))
                .or_insert(ilvl);
            match counters.get_mut(&(num_id, ilvl)) {
                /* Issue #422 — `<w:start w:val="2147483647"/>` is untrusted:
                saturate instead of overflowing on the next item. */
                Some(c) => *c = c.saturating_add(1),
                None => {
                    let start = defs.start_for(num_id, ilvl).unwrap_or(1);
                    counters.insert((num_id, ilvl), start);
                }
            }
            (
                render_marker(defs, num_id, ilvl, &counters),
                defs.level_for(num_id, ilvl).map(|l| l.indent),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_new_list_mints_a_num_and_reuses_the_stock_abstract() {
        let mut defs = NumberingDefinitions::default();
        let n1 = defs.start_new_list(ListSynthesisKind::Bullet);
        assert!(defs.dirty);
        assert_eq!((defs.abstract_nums.len(), defs.num_instances.len()), (1, 1));
        defs.dirty = false;
        /* Issue #689 — a second list is a second count: a NEW num ... */
        let n2 = defs.start_new_list(ListSynthesisKind::Bullet);
        assert_ne!(n1, n2, "a new list must not share the first list's numId");
        assert!(defs.dirty, "minting a num marks numbering dirty");
        /* ... over the SAME stock abstract (no abstract inflation). */
        assert_eq!(defs.abstract_nums.len(), 1);
        assert_eq!(
            defs.num_instances[&n1].abstract_num_id,
            defs.num_instances[&n2].abstract_num_id
        );
        assert_eq!(defs.list_kind_of(n2), Some(ListSynthesisKind::Bullet));
    }

    #[test]
    fn bullet_and_number_lists_use_their_own_stock_abstracts() {
        let mut defs = NumberingDefinitions::default();
        let bullet_id = defs.start_new_list(ListSynthesisKind::Bullet);
        let number_id = defs.start_new_list(ListSynthesisKind::Number);
        assert_ne!(bullet_id, number_id);
        assert_eq!(defs.abstract_nums.len(), 2);
        assert_eq!(
            defs.list_kind_of(bullet_id),
            Some(ListSynthesisKind::Bullet)
        );
        assert_eq!(
            defs.list_kind_of(number_id),
            Some(ListSynthesisKind::Number)
        );
        assert_eq!(defs.list_kind_of(99), None);
    }

    #[test]
    fn repeated_new_lists_never_inflate_the_abstracts() {
        let mut defs = NumberingDefinitions::default();
        for _ in 0..20 {
            defs.start_new_list(ListSynthesisKind::Bullet);
            defs.start_new_list(ListSynthesisKind::Number);
        }
        assert_eq!(defs.abstract_nums.len(), 2);
        assert_eq!(defs.num_instances.len(), 40);
    }

    /// Issue #689 — an opened document's decimal list with its own
    /// formatting (here `(1)` markers starting at 5) is never borrowed by a
    /// new list, and among several stock abstracts the LOWEST id wins,
    /// whatever order the `HashMap` iterates in.
    #[test]
    fn a_new_list_borrows_only_an_exact_stock_abstract_lowest_id_first() {
        let mut defs = NumberingDefinitions::default();
        let mut custom = stock_number_levels();
        custom[0].lvl_text = "(%1)".into();
        custom[0].start = 5;
        defs.abstract_nums.insert(
            0,
            AbstractNum {
                id: 0,
                levels: custom,
            },
        );
        defs.num_instances.insert(
            1,
            NumInstance {
                num_id: 1,
                abstract_num_id: 0,
                overrides: Vec::new(),
            },
        );
        let fresh = defs.start_new_list(ListSynthesisKind::Number);
        assert_ne!(fresh, 1, "the custom list's numId must not be reused");
        let abs = defs.num_instances[&fresh].abstract_num_id;
        assert_ne!(abs, 0, "the custom abstract must not be borrowed");
        assert_eq!(defs.abstract_nums[&abs].levels, stock_number_levels());

        for id in [9u32, 3, 7] {
            defs.abstract_nums.insert(
                id,
                AbstractNum {
                    id,
                    levels: stock_bullet_levels(),
                },
            );
        }
        for _ in 0..5 {
            let n = defs.start_new_list(ListSynthesisKind::Bullet);
            assert_eq!(defs.num_instances[&n].abstract_num_id, 3);
        }
    }

    #[test]
    fn stock_bullet_level_0_glyph() {
        let levels = stock_bullet_levels();
        assert_eq!(levels.len(), 9);
        assert_eq!(levels[0].num_fmt, NumFmt::Bullet);
        assert_eq!(levels[0].lvl_text, "•");
    }

    #[test]
    fn render_marker_decimal_substitutes() {
        let mut defs = NumberingDefinitions::default();
        defs.start_new_list(ListSynthesisKind::Number);
        let mut counters: HashMap<(u32, u8), i32> = HashMap::new();
        counters.insert((1, 0), 7);
        let m = render_marker(&defs, 1, 0, &counters).unwrap();
        assert_eq!(m, "7.");
    }

    #[test]
    fn render_marker_bullet_yields_glyph() {
        let mut defs = NumberingDefinitions::default();
        defs.start_new_list(ListSynthesisKind::Bullet);
        let counters: HashMap<(u32, u8), i32> = HashMap::new();
        let m = render_marker(&defs, 1, 0, &counters).unwrap();
        assert_eq!(m, "•");
    }
}
