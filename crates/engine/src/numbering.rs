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
//! This module holds the model and the edits the list commands make to it
//! (a new list, a restarted one, a moved one); `list_count` (re-exported
//! here) counts the items and renders their markers. The `.docx` reader
//! (`format-docx`'s `parts::numbering`) parses `word/numbering.xml` into
//! these very types and stamps its markers through the same counter, so an
//! opened document and an edited one can never number apart (issue #803).
//!
//! Issue #689 — a list toggle (`DocumentTree::toggle_list_on_range`)
//! continues the list of an adjacent paragraph of the same kind, and
//! otherwise starts a NEW list ([`NumberingDefinitions::start_new_list`]).
//! Every choice is made in sorted-id order, never `HashMap` order, so a
//! replay picks the same ids.

pub use crate::list_count::{
    ListCounter, compute_markers, marker_in_font, render_marker, resolve_markers_in_place,
    resolve_story_markers,
};
pub use crate::list_look::{LvlAlign, LvlSuffix};
pub use crate::list_style_link::LevelPlace;
use crate::{
    DateLanguage, DocumentTree, Indent, ParaProperties, SpanStyle, TabStop, counter_format,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// `<w:numFmt w:val>` — a level's number / marker format. The ones the
/// list commands decide by have a variant; `Other` holds the token of any
/// other `ST_NumberFormat` value, so nothing is lost on a save.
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
    /// Issue #889 — `w:val="custom"`: the `w:format` pattern that shows the
    /// numbers (`001, 002, 003, ...`).
    Custom(String),
}

impl NumFmt {
    /// The format a `w:val` names.
    pub fn from_token(token: &str) -> Self {
        match token.trim() {
            "decimal" => Self::Decimal,
            "decimalZero" => Self::DecimalZero,
            "lowerLetter" => Self::LowerLetter,
            "upperLetter" => Self::UpperLetter,
            "lowerRoman" => Self::LowerRoman,
            "upperRoman" => Self::UpperRoman,
            "bullet" => Self::Bullet,
            "none" => Self::None,
            other => Self::Other(other.to_owned()),
        }
    }

    /// Its `w:val` (document text when [`Self::Other`]: escape it).
    pub fn token(&self) -> &str {
        match self {
            Self::Decimal => "decimal",
            Self::DecimalZero => "decimalZero",
            Self::LowerLetter => "lowerLetter",
            Self::UpperLetter => "upperLetter",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
            Self::Bullet => "bullet",
            Self::None => "none",
            Self::Other(token) => token,
            Self::Custom(_) => "custom",
        }
    }

    /// Issue #889 — whether its numbers depend on the language of the text.
    pub fn has_words(&self) -> bool {
        match self {
            Self::Other(token) => counter_format::has_words(token),
            Self::Custom(_) => true,
            _ => false,
        }
    }

    /// `n` in this format, by the ONE speller of every counter (issue #825,
    /// [`counter_format::spell`]), in the words of `language`
    /// ([`Self::has_words`]). Empty for the two formats with no number
    /// sequence.
    pub fn spell(&self, n: i32, language: DateLanguage) -> String {
        match self {
            Self::Custom(pattern) => counter_format::spell_pattern(pattern, n.into(), language),
            _ => counter_format::spell(self.token(), n.into(), language),
        }
    }
}

/// One `<w:lvl>` entry inside an `<w:abstractNum>`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct LvlDef {
    pub ilvl: u8,
    /// `<w:start>`: the level's first number.
    pub start: i32,
    pub num_fmt: NumFmt,
    /// `<w:lvlText>` — marker template with `%1`..`%9` counter refs.
    pub lvl_text: String,
    /// `<w:lvlRestart>`: 0 = the level never restarts, N = it restarts
    /// after an item of level N (one-based) or a shallower one; `None` =
    /// after any shallower one.
    pub lvl_restart: Option<u8>,
    /// Issue #803 — `<w:isLgl>`: every number the marker quotes is decimal
    /// (`II` + `2.1`), a `decimalZero` one excepted. Absent from snapshots
    /// while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_legal: bool,
    pub indent: Indent,
    /// Issue #730 — the face the level's marker is set in
    /// (`<w:lvl><w:rPr><w:rFonts>`: `w:ascii`, else `w:hAnsi` / `w:cs` /
    /// `w:eastAsia`). Word's default bullet is `lvlText` U+F0B7 with
    /// `Symbol`: the code means a bullet only through that face's code
    /// page, so [`marker_in_font`] reads it through the symbol-font table
    /// when the marker is stamped. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker_font: Option<String>,
    /// Issue #885 — `<w:suff>`: what stands between the number and the text.
    /// This and the three below are absent from snapshots while default.
    #[serde(skip_serializing_if = "LvlSuffix::is_default")]
    pub suffix: LvlSuffix,
    /// Issue #885 — `<w:lvlJc>`: which part of the number stands at the
    /// first line's start.
    #[serde(skip_serializing_if = "LvlAlign::is_default")]
    pub align: LvlAlign,
    /// Issue #885 — the level's own tab stops (`<w:pPr><w:tabs>`), which its
    /// items have beside their own (`Paragraph::tab_stops_with`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tab_stops: Vec<TabStop>,
    /// Issue #886 — the level's own `<w:rPr>`: what its numbers look like
    /// over the paragraph mark (`StyleCascade::marker_style`). The modelled
    /// properties only; anything else of it stays in the part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker_style: Option<Box<SpanStyle>>,
    /// Issue #1224 — `<w:pStyle>`: the paragraph style this level belongs to
    /// (`Heading1`), which names it in turn. Absent from snapshots while unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

impl Default for LvlDef {
    fn default() -> Self {
        Self {
            ilvl: 0,
            start: 1,
            num_fmt: NumFmt::Decimal,
            lvl_text: String::new(),
            lvl_restart: None,
            is_legal: false,
            indent: Indent::default(),
            marker_font: None,
            suffix: LvlSuffix::default(),
            align: LvlAlign::default(),
            tab_stops: Vec::new(),
            marker_style: None,
            style: None,
        }
    }
}

impl LvlDef {
    /// Issue #803 — does the level start anew after an item of the
    /// shallower level `used`? Every one of them, unless `<w:lvlRestart>`
    /// names a shallower limit (one-based; 0 = never). A value that is no
    /// shallower level is ignored.
    pub fn restarts_after(&self, used: u8) -> bool {
        used < self
            .lvl_restart
            .filter(|&limit| limit <= self.ilvl)
            .unwrap_or(self.ilvl)
    }

    /// Bullets or numbers; `None` for a level that shows neither.
    pub(crate) fn kind(&self) -> Option<ListSynthesisKind> {
        match self.num_fmt {
            NumFmt::Bullet => Some(ListSynthesisKind::Bullet),
            NumFmt::None => None,
            _ => Some(ListSynthesisKind::Number),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct AbstractNum {
    pub id: u32,
    pub levels: Vec<LvlDef>,
    /// Issue #887 — `<w:styleLink>`: the numbering style (Word's "list
    /// style") these are the levels of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_link: Option<String>,
    /// Issue #887 — `<w:numStyleLink>`: the numbering style whose levels this
    /// definition shows; it has none of its own (`list_style_link`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_style_link: Option<String>,
}

impl AbstractNum {
    pub fn new(id: u32, levels: Vec<LvlDef>) -> Self {
        Self {
            id,
            levels,
            ..Self::default()
        }
    }

    pub fn level(&self, ilvl: u8) -> Option<&LvlDef> {
        self.levels.iter().find(|l| l.ilvl == ilvl)
    }
}

/// The deepest list level. A `<w:lvlOverride>` for another one is not
/// written: Word refuses the part (MS-OI29500 §17.9.6).
pub(crate) const MAX_LEVEL: u8 = 8;

/// `<w:lvlOverride>` — what one num changes about one level of its
/// abstract definition.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LvlOverride {
    pub ilvl: u8,
    /// `<w:startOverride>`: where the num's list starts the level.
    pub start_override: Option<i32>,
    /// `<w:lvl>`: the level as the num's items show it (format, text,
    /// indents, marker face). Its `start` and `lvl_restart` are Word's to
    /// ignore, and [`ListCounter`] does.
    pub lvl: Option<LvlDef>,
    /// Issue #765 — the num `lvl` was copied from, in a num the editor
    /// minted ([`NumberingDefinitions::restart_list`]). A save writes what
    /// the model does not hold (alignment, suffix, the marker's own
    /// formatting) from that num's `<w:lvl>` in the source part; without
    /// one, from the abstract definition's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lvl_from: Option<u32>,
}

/// `<w:num w:numId>` — paragraph-referenced instance binding a numId
/// to an abstractNumId (plus optional per-level overrides).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct NumInstance {
    pub num_id: u32,
    pub abstract_num_id: u32,
    pub overrides: Vec<LvlOverride>,
}

impl NumInstance {
    pub fn lvl_override(&self, ilvl: u8) -> Option<&LvlOverride> {
        self.overrides.iter().find(|o| o.ilvl == ilvl)
    }

    /// Its `<w:startOverride>` for level `ilvl`.
    pub fn start_override(&self, ilvl: u8) -> Option<i32> {
        self.lvl_override(ilvl)?.start_override
    }

    /// Its override of level `ilvl`; an empty one is added, in level
    /// order, when it has none.
    pub(crate) fn override_entry(&mut self, ilvl: u8) -> &mut LvlOverride {
        let overrides = &mut self.overrides;
        let at = overrides
            .iter()
            .position(|o| o.ilvl == ilvl)
            .unwrap_or_else(|| {
                let at = overrides
                    .iter()
                    .position(|o| o.ilvl > ilvl)
                    .unwrap_or(overrides.len());
                let empty = LvlOverride {
                    ilvl,
                    ..LvlOverride::default()
                };
                overrides.insert(at, empty);
                at
            });
        &mut self.overrides[at]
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

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct NumberingDefinitions {
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub abstract_nums: HashMap<u32, AbstractNum>,
    #[serde(serialize_with = "crate::snapshot::ser_sorted_map")]
    pub num_instances: HashMap<u32, NumInstance>,
    /// Issue #746 — the numIds the opened document's paragraphs or styles
    /// name while no `<w:num>` defines them (a damaged package). They show
    /// no marker, and must not start to because a new list was given their
    /// id: [`Self::next_num_id`] skips them.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub undefined_nums: BTreeSet<u32>,
    /// Issue #887 — the num each numbering style of the document names
    /// (`<w:style w:type="numbering">`, its `<w:numPr>`), by style id: where
    /// a [`AbstractNum::num_style_link`] leads.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_nums: BTreeMap<String, u32>,
    /// Sprint 13 (#12) — `true` once an edit added or changed a definition
    /// ([`Self::start_new_list`], [`Self::restart_list`],
    /// [`Self::shift_list_indent`]). While `false` the writer keeps the
    /// source `numbering.xml` without looking at it; when `true` it writes
    /// what differs from the source part (issue #765) — nothing, when no
    /// paragraph uses what was added (issue #746). A toggle that joins an
    /// existing list leaves the store (and this flag) untouched.
    pub dirty: bool,
}

/// Serde for the store behind its `Arc` (the workspace builds serde without
/// its `rc` feature): encoded as the store itself, so every snapshot format
/// stays as it was.
pub mod shared {
    use super::{Arc, NumberingDefinitions};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        store: &Arc<NumberingDefinitions>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        store.as_ref().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<NumberingDefinitions>, D::Error> {
        NumberingDefinitions::deserialize(deserializer).map(Arc::new)
    }
}

impl NumberingDefinitions {
    /// Issue #889 — whether a level writes numbers in words, which are
    /// another text in another language.
    pub fn has_words(&self) -> bool {
        self.levels().any(|level| level.num_fmt.has_words())
    }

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
        num.lvl_override(ilvl)
            .and_then(|o| o.lvl.as_ref())
            .or_else(|| self.definition_level(num.abstract_num_id, ilvl))
    }

    /// Issue #803 — the definition level `ilvl` of `num_id` COUNTS by: the
    /// abstract definition's. Word ignores the `<w:start>` and the
    /// `<w:lvlRestart>` of an overriding `<w:lvl>` (MS-OI29500 §17.9.25 b,
    /// §17.9.10 b), which only stands in for a level the abstract lacks.
    fn counting_level(&self, num_id: u32, ilvl: u8) -> Option<&LvlDef> {
        let num = self.num_instances.get(&num_id)?;
        self.definition_counts_by(num.abstract_num_id, ilvl)
            .or_else(|| self.level_for(num_id, ilvl))
    }

    /// Issue #803 — where level `ilvl` of `num_id`'s list starts when no
    /// start override of its own says otherwise (1 for a level nothing
    /// defines); a list style's num may (#887).
    pub fn level_start(&self, num_id: u32, ilvl: u8) -> i32 {
        let num = self.num_instances.get(&num_id);
        num.and_then(|n| self.style_start(n.abstract_num_id, ilvl))
            .or_else(|| Some(self.counting_level(num_id, ilvl)?.start))
            .unwrap_or(1)
    }

    /// Issue #803 — does level `ilvl` of `num_id`'s list start anew after an
    /// item of the shallower level `used` ([`LvlDef::restarts_after`])?
    pub fn level_restarts_after(&self, num_id: u32, ilvl: u8, used: u8) -> bool {
        self.counting_level(num_id, ilvl)
            .map_or(used < ilvl, |l| l.restarts_after(used))
    }

    /// Issue #689 — the list kind `num_id` renders as: its level 0 is a
    /// bullet ([`ListSynthesisKind::Bullet`]) or a number
    /// ([`ListSynthesisKind::Number`]), since issue #1221 in any format; one
    /// with words around it (`Article I.`) is no list a button makes, and
    /// `None` like an unknown num. This is what "the adjacent paragraph is in
    /// a list of the same kind" means for a list toggle.
    pub fn list_kind_of(&self, num_id: u32) -> Option<ListSynthesisKind> {
        let level = self.level_for(num_id, 0)?;
        match level.num_fmt {
            NumFmt::Bullet => Some(ListSynthesisKind::Bullet),
            NumFmt::Decimal => Some(ListSynthesisKind::Number),
            NumFmt::None => None,
            _ if level.lvl_text.contains(char::is_alphabetic) => None,
            _ => Some(ListSynthesisKind::Number),
        }
    }

    /// Issue #689 — mint a fresh `<w:num>` that starts a NEW list of
    /// `kind` (Word's rule: a list toggled on paragraphs that do not
    /// continue an adjacent list of the same kind starts its own count).
    ///
    /// Issue #803 — a numbered list gets an `<w:abstractNum>` of its own
    /// (the stock levels), as Word for the web writes one. Counts belong to
    /// the abstract definition, so a second list over the first one's
    /// continued it in Word (`4, 5` where the editor showed `1, 2`); a
    /// start override on the new num would restart the count for it, but
    /// then every LATER item of the first list would go on from the second
    /// one. Two definitions are two counts, whatever is edited later. A
    /// bullet has no number to share: bullet lists reference the lowest-id
    /// abstract whose levels ARE the stock bullets (exact equality — an
    /// opened document's own bullets are never borrowed), appended when
    /// there is none. What no paragraph uses is not saved
    /// ([`Self::for_save`]), so toggling a list on and off costs nothing.
    ///
    /// Ids are chosen in sorted order (never by `HashMap` iteration), so
    /// the same command picks the same ids in the live session and in a
    /// recovery replay of it. Always sets `self.dirty`.
    pub fn start_new_list(&mut self, kind: ListSynthesisKind) -> u32 {
        self.start_list_of(stock_levels_for(kind))
    }

    /// [`Self::start_new_list`] with levels of its own (issues #1063 / #1221).
    pub(crate) fn start_list_of(&mut self, levels: Vec<LvlDef>) -> u32 {
        let counts = levels.iter().any(|l| l.num_fmt != NumFmt::Bullet);
        let borrowed = (!counts)
            .then(|| {
                let alike = |a: &AbstractNum| a.levels == levels && !a.is_of_a_style();
                let ids = self.abstract_nums.iter().filter(|(_, a)| alike(a));
                ids.map(|(id, _)| *id).min()
            })
            .flatten();
        match borrowed {
            Some(id) => self.add_num(id, Vec::new()),
            None => self.start_own_list(levels),
        }
    }

    /// [`Self::start_list_of`] for the list of a style (issue #1301): its
    /// definition is nobody else's, however alike they are.
    pub(crate) fn start_own_list(&mut self, levels: Vec<LvlDef>) -> u32 {
        let id = self.next_abstract_id();
        self.abstract_nums.insert(id, AbstractNum::new(id, levels));
        self.add_num(id, Vec::new())
    }

    /// The levels of `num_id`'s list, none of them a style's.
    pub(crate) fn levels_of_nobody(&self, num_id: u32) -> Vec<LvlDef> {
        let levels = (0..=MAX_LEVEL).filter_map(|l| self.level_for(num_id, l));
        let nobody_s = |level: &LvlDef| LvlDef {
            style: None,
            ..level.clone()
        };
        levels.map(nobody_s).collect()
    }

    /// A fresh `<w:num>` over `abstract_num_id`. Sets `self.dirty`.
    pub(crate) fn add_num(&mut self, abstract_num_id: u32, overrides: Vec<LvlOverride>) -> u32 {
        let num_id = self.next_num_id();
        self.num_instances.insert(
            num_id,
            NumInstance {
                num_id,
                abstract_num_id,
                overrides,
            },
        );
        self.dirty = true;
        num_id
    }

    /// Every level a definition or a num has of its own.
    pub(crate) fn levels_anywhere(&self) -> impl Iterator<Item = &LvlDef> {
        let of_definitions = self.abstract_nums.values().flat_map(|a| &a.levels);
        let nums = self.num_instances.values().flat_map(|n| &n.overrides);
        of_definitions.chain(nums.filter_map(|o| o.lvl.as_ref()))
    }

    /// [`Self::levels_anywhere`], to be changed.
    pub(crate) fn levels_anywhere_mut(&mut self) -> impl Iterator<Item = &mut LvlDef> {
        let of_definitions = self.abstract_nums.values_mut().flat_map(|a| &mut a.levels);
        let nums = self
            .num_instances
            .values_mut()
            .flat_map(|n| &mut n.overrides);
        of_definitions.chain(nums.filter_map(|o| o.lvl.as_mut()))
    }

    /// Issue #1398 — level `ilvl` of `num_id`'s list belongs to the paragraph
    /// style `style`, and no other level does. Word reads on which level a
    /// style stands off the list (`<w:lvl><w:pStyle>`), never off the style's
    /// own `<w:ilvl>` (ECMA-376 §17.3.1.19), and keeps that with the
    /// definition, so there it goes, and into a level the num has itself.
    /// Answers the num the style is in: a level that is another style's stays
    /// it, and `style` gets a list of its own that looks the same.
    pub(crate) fn give_level(&mut self, num_id: u32, ilvl: u8, style: &str) -> u32 {
        let owner = self.level_for(num_id, ilvl).and_then(|l| l.style.as_ref());
        let num_id = match owner.is_some_and(|owner| owner != style) {
            true => self.start_list_of(self.levels_of_nobody(num_id)),
            false => num_id,
        };
        let definition = self.num_instances.get(&num_id).map(|n| n.abstract_num_id);
        let place = definition.and_then(|id| self.level_place(id, ilvl));
        let settle = |level: &mut LvlDef, its: bool| {
            if its && level.style.is_none() {
                level.style = Some(style.to_owned());
            } else if !its && level.style.as_deref() == Some(style) {
                level.style = None;
            }
        };
        for (id, definition) in &mut self.abstract_nums {
            let here = place == Some(LevelPlace::Definition(*id));
            for level in &mut definition.levels {
                settle(level, here && level.ilvl == ilvl);
            }
        }
        for (id, num) in &mut self.num_instances {
            let here = *id == num_id || place == Some(LevelPlace::Num(*id));
            for o in &mut num.overrides {
                if let Some(level) = &mut o.lvl {
                    settle(level, here && o.ilvl == ilvl);
                }
            }
        }
        self.dirty = true;
        num_id
    }

    /// Issue #803 — do the nums `a` and `b` share one count (the same
    /// abstract definition)?
    pub fn count_together(&self, a: u32, b: u32) -> bool {
        let abs = |n: u32| self.num_instances.get(&n).map(|i| i.abstract_num_id);
        abs(a).is_some() && abs(a) == abs(b)
    }

    /// Issue #744 — do the lists `a` and `b` number the same way, so that
    /// "Continue numbering" may join one to the other: the same abstract
    /// definition, or a level 0 in the same format (two decimal lists, two
    /// bullet lists, two of small letters).
    pub fn same_list_kind(&self, a: u32, b: u32) -> bool {
        let format = |num_id| {
            self.list_kind_of(num_id)?;
            Some(&self.level_for(num_id, 0)?.num_fmt)
        };
        self.count_together(a, b) || (format(a).is_some() && format(a) == format(b))
    }

    /// Issue #744 — Word's "Restart at 1" on an item at level `ilvl` of
    /// `num_id`: a fresh `<w:num>` over the same abstract definition, its
    /// level overrides kept, with a `<w:startOverride>` — the only thing
    /// that restarts a num's count (ECMA-376 §17.9.26, [`ListCounter`]) —
    /// on that level and every deeper one, set to the level's own start.
    /// The levels above keep counting: a nested item's restart leaves the
    /// outer list alone, whichever way a reader spends an override.
    ///
    /// The abstract stays the list's: every later item of it moves to the
    /// new num (`DocumentTree::restart_numbering_at`), so nothing goes on
    /// from the new count by accident. `None` for an unknown num. Sets
    /// `self.dirty`.
    pub fn restart_list(&mut self, num_id: u32, ilvl: u8) -> Option<u32> {
        let source = self.num_instances.get(&num_id)?;
        let abs = self.abstract_nums.get(&source.abstract_num_id)?;
        let overrides = (0..=MAX_LEVEL)
            .filter(|&level| {
                source.lvl_override(level).is_some()
                    || self.definition_level(abs.id, level).is_some()
            })
            .map(|level| {
                let own = source.lvl_override(level).filter(|o| o.lvl.is_some());
                LvlOverride {
                    ilvl: level,
                    start_override: if level < ilvl {
                        source.start_override(level)
                    } else {
                        Some(self.level_start(num_id, level))
                    },
                    lvl: own.and_then(|o| o.lvl.clone()),
                    lvl_from: own.map(|o| o.lvl_from.unwrap_or(num_id)),
                }
            })
            .filter(|o| o.start_override.is_some() || o.lvl.is_some())
            .collect();
        Some(self.add_num(source.abstract_num_id, overrides))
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
    ///
    /// Issue #803 — only that list moves, and it keeps counting where it
    /// did: when another num shares its abstract definition, or the levels
    /// are a numbering style's (#887), the moved levels become the num's own
    /// (`<w:lvlOverride><w:lvl>`); an abstract definition of its own would
    /// take the num out of the shared count. (The num a list style itself
    /// names takes the lists of the style along.)
    /// `false` when nothing moves. Sets `self.dirty` when something does.
    pub fn shift_list_indent(&mut self, num_id: u32, ilvl: u8, delta: i8) -> bool {
        let max = crate::point_bounds::MAX_POINT_FIELD_TWIPS;
        let Some(num) = self.num_instances.get(&num_id) else {
            return false;
        };
        let abs_id = num.abstract_num_id;
        let levels: Vec<Indent> = self
            .definition_levels(abs_id)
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
        let definition = self.abstract_nums.get(&abs_id);
        let shared = definition.is_some_and(AbstractNum::is_of_a_style)
            || self
                .num_instances
                .values()
                .any(|n| n.num_id != num_id && n.abstract_num_id == abs_id);
        let shown: Vec<LvlDef> = self.definition_levels(abs_id).cloned().collect();
        let (Some(abs), Some(num)) = (
            self.abstract_nums.get_mut(&abs_id),
            self.num_instances.get_mut(&num_id),
        ) else {
            return false;
        };
        if shared {
            for level in shown {
                num.override_entry(level.ilvl).lvl.get_or_insert(level);
            }
        }
        let own = num.overrides.iter_mut().filter_map(|o| o.lvl.as_mut());
        let of_the_abstract = abs.levels.iter_mut().filter(|_| !shared);
        for level in own.chain(of_the_abstract) {
            let start = level.indent.start_twips + shift;
            level.indent.set_start(start.clamp(-max, max));
        }
        self.dirty = true;
        true
    }

    /// Issue #888 — the first item of `num_id` at level `ilvl` gets the
    /// number `first` (`<w:startOverride>`).
    pub fn start_list_at(&mut self, num_id: u32, ilvl: u8, first: i32) {
        if let Some(num) = self.num_instances.get_mut(&num_id) {
            num.override_entry(ilvl).start_override = Some(first);
            self.dirty = true;
        }
    }

    /// [`Self::restart_list`] with `first` for the item's own level.
    pub fn restart_list_at(&mut self, num_id: u32, ilvl: u8, first: i32) -> Option<u32> {
        let id = self.restart_list(num_id, ilvl)?;
        self.start_list_at(id, ilvl, first);
        Some(id)
    }

    /// Issues #888 / #1063 — `level` in the definition of `num_id`, a list
    /// just made: every list over it, its restarts, shows the change. Bullets
    /// may stand in the definition of another list
    /// ([`Self::start_new_list`]) and get their own first.
    pub(crate) fn set_level(&mut self, num_id: u32, level: LvlDef) {
        let Some(id) = self.num_instances.get(&num_id).map(|n| n.abstract_num_id) else {
            return;
        };
        let Some(definition) = self.abstract_nums.get(&id) else {
            return;
        };
        let bullets = definition
            .levels
            .iter()
            .all(|l| l.num_fmt == NumFmt::Bullet);
        let mut others = self.num_instances.values().filter(|n| n.num_id != num_id);
        let mut own = id;
        if bullets && others.any(|n| n.abstract_num_id == id) {
            own = self.next_abstract_id();
            let levels = definition.levels.clone();
            self.abstract_nums
                .insert(own, AbstractNum::new(own, levels));
            if let Some(num) = self.num_instances.get_mut(&num_id) {
                num.abstract_num_id = own;
            }
        }
        let levels = self.abstract_nums.get_mut(&own).into_iter();
        let mut levels = levels.flat_map(|a| a.levels.iter_mut());
        if let Some(at) = levels.find(|l| l.ilvl == level.ilvl) {
            *at = level;
            self.dirty = true;
        }
    }

    /// Does level `ilvl` of `num_id` count (`false`: bullets)? `None` for a
    /// level the document does not define.
    pub fn is_numbered(&self, num_id: u32, ilvl: u8) -> Option<bool> {
        Some(self.level_for(num_id, ilvl)?.num_fmt != NumFmt::Bullet)
    }

    /// The smallest numId nothing defines ([`Self::num_instances`]) or
    /// names ([`Self::undefined_nums`]). 1-based: `numId` 0 is "no list".
    fn next_num_id(&self) -> u32 {
        (1..=u32::MAX)
            .find(|id| !self.num_instances.contains_key(id) && !self.undefined_nums.contains(id))
            .unwrap_or(u32::MAX)
    }

    /// The smallest abstractNumId nothing defines and no num names (a
    /// damaged part's num over a missing definition shows no marker, and
    /// must not start to). 0-based, as Word's stock numbering.xml.
    fn next_abstract_id(&self) -> u32 {
        let nums = self.num_instances.values();
        let named: BTreeSet<u32> = nums.map(|n| n.abstract_num_id).collect();
        (0..=u32::MAX)
            .find(|id| !self.abstract_nums.contains_key(id) && !named.contains(id))
            .unwrap_or(u32::MAX)
    }

    /// Issue #746 — the definitions a save writes: every one of `source`
    /// (what the package's own `numbering.xml` says; `None` without one)
    /// and, of those the editor added, the nums in `referenced`
    /// ([`crate::DocumentTree::referenced_num_ids`]) with the abstract
    /// definitions they use. A definition the source already has is never
    /// dropped, used or not.
    pub fn for_save(&self, source: Option<&Self>, referenced: &BTreeSet<u32>) -> Self {
        let in_source = |id: &u32| source.is_some_and(|s| s.num_instances.contains_key(id));
        let num_instances: HashMap<u32, NumInstance> = self
            .num_instances
            .iter()
            .filter(|(id, _)| in_source(id) || referenced.contains(id))
            .map(|(id, num)| (*id, num.clone()))
            .collect();
        let used: BTreeSet<u32> = num_instances.values().map(|n| n.abstract_num_id).collect();
        let abstract_nums = self
            .abstract_nums
            .iter()
            .filter(|(id, _)| {
                used.contains(id) || source.is_some_and(|s| s.abstract_nums.contains_key(id))
            })
            .map(|(id, abs)| (*id, abs.clone()))
            .collect();
        Self {
            abstract_nums,
            num_instances,
            undefined_nums: self.undefined_nums.clone(),
            style_nums: self.style_nums.clone(),
            dirty: self.dirty,
        }
    }
}

impl DocumentTree {
    /// The list definitions, to change (copied first when another tree —
    /// an undo step — still shares them).
    pub fn numbering_mut(&mut self) -> &mut NumberingDefinitions {
        Arc::make_mut(&mut self.numbering)
    }

    /// Issue #746 — every numId the document names: by a paragraph anywhere
    /// in it (the list it shows, its direct `<w:numPr>`, the one a tracked
    /// property change recorded — rejecting it brings that list back), a
    /// paragraph or table style, or the document defaults. `0`, "no list",
    /// is not one.
    pub fn referenced_num_ids(&self) -> BTreeSet<u32> {
        let mut ids = BTreeSet::new();
        let of_props = |p: &ParaProperties| p.list_item.and_then(|n| n.num_id);
        self.for_each_paragraph_anywhere(&mut |p| {
            ids.extend(p.list_item.map(|li| li.num_id));
            ids.extend(of_props(&p.props));
            ids.extend(of_props(&p.direct_overrides));
            if let Some(change) = p.props_change() {
                ids.extend(change.list_item.map(|li| li.num_id));
                ids.extend(of_props(&change.props));
            }
        });
        ids.extend(of_props(&self.style_defaults));
        ids.extend(self.styles.values().filter_map(|s| of_props(&s.para)));
        let parts = self.table_styles.values().flat_map(|s| s.parts.values());
        ids.extend(parts.filter_map(|part| of_props(&part.para)));
        ids.remove(&0);
        ids
    }
}

/// Word's stock 9-level bullet / decimal hierarchies. Marker glyphs,
/// indents (twips), and `lvl_text` templates match the values
/// Word.exe stamps on a freshly-clicked "Bullet" / "Number" toolbar
/// button.
pub(crate) fn stock_levels_for(kind: ListSynthesisKind) -> Vec<LvlDef> {
    match kind {
        ListSynthesisKind::Bullet => stock_bullet_levels(),
        ListSynthesisKind::Number => stock_number_levels(),
    }
}

/// Level `ilvl` of a new list.
pub(crate) fn stock_level(kind: ListSynthesisKind, ilvl: u8) -> LvlDef {
    let mut levels = stock_levels_for(kind);
    levels.swap_remove(usize::from(ilvl.min(MAX_LEVEL)))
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
            /* Each level deepens by 360 twips (0.25 inch). */
            indent: Indent {
                start_twips: 720 + 360 * i32::from(i),
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            },
            ..LvlDef::default()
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
            indent: Indent {
                start_twips: 720 + 360 * i32::from(i),
                end_twips: 0,
                first_line_twips: 0,
                hanging_twips: 360,
                ..Default::default()
            },
            ..LvlDef::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The markers of `seq`, `(numId, ilvl)` in document order.
    fn markers(defs: &NumberingDefinitions, seq: &[(u32, u8)]) -> String {
        let items: Vec<_> = seq
            .iter()
            .map(|&(num_id, ilvl)| Some(crate::ListItem { num_id, ilvl }))
            .collect();
        crate::list_count::compute_item_markers(&items, defs)
            .into_iter()
            .map(|(marker, _)| marker.unwrap_or_else(|| "-".into()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Issue #803 — a new numbered list is a count of its own whatever comes
    /// after it: its num references an abstract definition no other num does.
    #[test]
    fn a_new_numbered_list_gets_an_abstract_of_its_own() {
        let mut defs = NumberingDefinitions::default();
        let a = defs.start_new_list(ListSynthesisKind::Number);
        assert!(defs.dirty);
        defs.dirty = false;
        let b = defs.start_new_list(ListSynthesisKind::Number);
        assert!(defs.dirty, "minting a num marks numbering dirty");
        assert_ne!(a, b, "a new list must not share the first list's numId");
        assert_ne!(
            defs.num_instances[&a].abstract_num_id, defs.num_instances[&b].abstract_num_id,
            "Word counts per abstract definition"
        );
        for id in [a, b] {
            assert!(defs.num_instances[&id].overrides.is_empty());
            assert_eq!(defs.list_kind_of(id), Some(ListSynthesisKind::Number));
        }
        /* The first list goes on counting after the second one. */
        assert_eq!(
            markers(&defs, &[(a, 0), (a, 0), (b, 0), (b, 1), (a, 0), (b, 0)]),
            "1. 2. 1. a. 3. 2."
        );
        /* A num over a definition the part lacks stays without a marker. */
        let lost = defs.add_num(2, Vec::new());
        let c = defs.start_new_list(ListSynthesisKind::Number);
        assert_eq!(markers(&defs, &[(c, 0), (lost, 0), (c, 0)]), "1. - 2.");
    }

    /// Bullets have no number to share: every bullet list references one
    /// stock abstract, each by a num of its own (issue #689).
    #[test]
    fn new_bullet_lists_share_the_stock_abstract() {
        let mut defs = NumberingDefinitions::default();
        let nums: BTreeSet<u32> = (0..20)
            .map(|_| defs.start_new_list(ListSynthesisKind::Bullet))
            .collect();
        assert_eq!((nums.len(), defs.abstract_nums.len()), (20, 1));
        for id in &nums {
            assert_eq!(defs.list_kind_of(*id), Some(ListSynthesisKind::Bullet));
        }
        assert_eq!(defs.list_kind_of(99), None);
    }

    /// Issue #689 — an opened document's own definitions are never borrowed
    /// by a new list, and among several stock bullet abstracts the LOWEST id
    /// wins, whatever order the `HashMap` iterates in.
    #[test]
    fn a_new_list_never_borrows_a_documents_own_definition() {
        let mut defs = NumberingDefinitions::default();
        let mut custom = stock_bullet_levels();
        custom[0].lvl_text = "-".into();
        for (id, levels) in [
            (0, stock_number_levels()),
            (1, custom),
            (9, stock_bullet_levels()),
            (3, stock_bullet_levels()),
            (7, stock_bullet_levels()),
        ] {
            defs.abstract_nums.insert(id, AbstractNum::new(id, levels));
        }
        let number = defs.start_new_list(ListSynthesisKind::Number);
        let abs = defs.num_instances[&number].abstract_num_id;
        assert_eq!(abs, 2, "the lowest free id, not the document's list");
        assert_eq!(defs.abstract_nums[&abs].levels, stock_number_levels());
        for _ in 0..5 {
            let n = defs.start_new_list(ListSynthesisKind::Bullet);
            assert_eq!(defs.num_instances[&n].abstract_num_id, 3);
        }
    }

    /// Issue #746 — an id the document names without defining it is never
    /// given to a new list: its dangling paragraphs would join that list.
    #[test]
    fn a_new_num_skips_the_ids_a_document_names_but_does_not_define() {
        let mut defs = NumberingDefinitions {
            undefined_nums: [1, 3].into(),
            ..NumberingDefinitions::default()
        };
        let ids: Vec<u32> = (0..3)
            .map(|_| defs.start_new_list(ListSynthesisKind::Number))
            .collect();
        assert_eq!(ids, [2, 4, 5]);
    }

    /// Issue #746 — a save writes every definition of the source part and,
    /// of the editor's, the referenced nums with their abstracts.
    #[test]
    fn a_save_writes_the_source_and_what_the_document_uses() {
        let mut source = NumberingDefinitions::default();
        let unused = source.start_new_list(ListSynthesisKind::Number);
        source
            .abstract_nums
            .insert(40, AbstractNum::new(40, Vec::new()));
        let mut live = source.clone();
        let kept = live.start_new_list(ListSynthesisKind::Number);
        let dropped = live.start_new_list(ListSynthesisKind::Number);
        let restarted = live.restart_list(unused, 0).expect("a known list");
        let saved = live.for_save(Some(&source), &[kept, restarted, 77].into());
        let ids = |m: &HashMap<u32, NumInstance>| m.keys().copied().collect::<BTreeSet<_>>();
        assert_eq!(ids(&saved.num_instances), [unused, kept, restarted].into());
        assert!(saved.abstract_nums.contains_key(&40), "a source row stays");
        assert!(
            !saved
                .abstract_nums
                .contains_key(&live.num_instances[&dropped].abstract_num_id),
            "an abstract only a dropped num used goes with it"
        );
        assert_eq!(saved.abstract_nums.len(), source.abstract_nums.len() + 1);
        /* A package without the part keeps nothing but what is used. */
        let fresh = live.for_save(None, &BTreeSet::new());
        assert!(fresh.num_instances.is_empty() && fresh.abstract_nums.is_empty());
        /* Nothing the editor added is used: the source, exactly. */
        let back = live.for_save(Some(&source), &BTreeSet::new());
        assert_eq!(back.num_instances, source.num_instances);
        assert_eq!(back.abstract_nums, source.abstract_nums);
    }

    /// Issue #803 — a restarted list starts every level at the level's own
    /// start: the abstract's, not the one of an overriding `<w:lvl>`.
    #[test]
    fn a_restart_overrides_every_level_with_its_own_start() {
        let mut defs = NumberingDefinitions::default();
        let list = defs.start_new_list(ListSynthesisKind::Number);
        let abs = defs.num_instances[&list].abstract_num_id;
        defs.abstract_nums.get_mut(&abs).unwrap().levels[0].start = 5;
        let shown = LvlDef {
            start: 9,
            lvl_text: "(%1)".into(),
            ..stock_number_levels()[0].clone()
        };
        defs.num_instances
            .get_mut(&list)
            .unwrap()
            .override_entry(0)
            .lvl = Some(shown.clone());
        let again = defs.restart_list(list, 0).expect("a known list");
        let num = defs.num_instances[&again].clone();
        assert_eq!(num.abstract_num_id, abs, "a restart stays in the list");
        assert_eq!(
            num.overrides
                .iter()
                .map(|o| (o.ilvl, o.start_override))
                .collect::<Vec<_>>(),
            (0..9)
                .map(|l| (l, Some(if l == 0 { 5 } else { 1 })))
                .collect::<Vec<_>>()
        );
        assert_eq!(num.overrides[0].lvl, Some(shown), "and keeps its look");
        assert_eq!(num.overrides[0].lvl_from, Some(list));
        assert!(num.overrides[1..].iter().all(|o| o.lvl_from.is_none()));
        let third = defs.clone().restart_list(again, 0).expect("a known list");
        let mut twice = defs.clone();
        assert_eq!(twice.restart_list(again, 0), Some(third));
        assert_eq!(
            twice.num_instances[&third].overrides[0].lvl_from,
            Some(list),
            "a restart of a restart names the num the level is written in"
        );
        assert_eq!(
            markers(&defs, &[(list, 0), (list, 0), (again, 0), (again, 1)]),
            "(5) (6) (5) a."
        );
        assert_eq!(defs.restart_list(99, 0), None);
    }

    /// Issue #744 — "Restart" on a nested item restarts its level and the
    /// deeper ones: the new num carries no start override for the levels
    /// above (its source's own are kept), which go on counting.
    #[test]
    fn restarting_a_nested_item_leaves_the_outer_levels_alone() {
        let mut defs = NumberingDefinitions::default();
        let list = defs.start_new_list(ListSynthesisKind::Number);
        let nested = defs.restart_list(list, 1).expect("a known list");
        let starts = |d: &NumberingDefinitions, n: u32| -> Vec<(u8, Option<i32>)> {
            d.num_instances[&n]
                .overrides
                .iter()
                .map(|o| (o.ilvl, o.start_override))
                .collect()
        };
        assert_eq!(
            starts(&defs, nested),
            (1..9).map(|l| (l, Some(1))).collect::<Vec<_>>()
        );
        assert_eq!(
            markers(
                &defs,
                &[
                    (list, 0),
                    (list, 1),
                    (list, 1),
                    (nested, 1),
                    (nested, 1),
                    (nested, 0),
                    (nested, 1)
                ]
            ),
            "1. a. b. a. b. 2. a."
        );
        let five = &mut defs.num_instances.get_mut(&list).unwrap().overrides;
        five.push(LvlOverride {
            start_override: Some(5),
            ..LvlOverride::default()
        });
        let again = defs.restart_list(list, 1).expect("a known list");
        assert_eq!(starts(&defs, again)[..2], [(0, Some(5)), (1, Some(1))]);
        assert_eq!(
            markers(&defs, &[(list, 0), (list, 1), (again, 1), (again, 0)]),
            "5. a. a. 6."
        );
    }

    /// Issue #803 — moving one of two lists over a shared definition moves
    /// that list alone and leaves both counts where they were.
    #[test]
    fn shifting_a_list_over_a_shared_abstract_leaves_the_other_and_the_count() {
        let mut defs = NumberingDefinitions::default();
        let a = defs.start_new_list(ListSynthesisKind::Number);
        let b = defs.restart_list(a, 0).expect("a known list");
        let seq = [(a, 0), (a, 0), (b, 0), (b, 1), (a, 0)];
        let before = markers(&defs, &seq);
        let indents = |d: &NumberingDefinitions, n: u32| -> Vec<i32> {
            (0..9)
                .map(|l| d.level_for(n, l).unwrap().indent.start_twips)
                .collect()
        };
        let (a_was, b_was) = (indents(&defs, a), indents(&defs, b));
        assert!(defs.shift_list_indent(b, 0, 1));
        assert_eq!(indents(&defs, a), a_was);
        assert_eq!(
            indents(&defs, b),
            b_was.iter().map(|i| i + 360).collect::<Vec<_>>()
        );
        assert_eq!(markers(&defs, &seq), before);
        assert_eq!(
            defs.num_instances[&a].abstract_num_id, defs.num_instances[&b].abstract_num_id,
            "an abstract of its own would take the list out of the count"
        );
        /* The num's start overrides stay beside the moved levels. */
        assert!(
            defs.num_instances[&b]
                .overrides
                .iter()
                .all(|o| o.start_override == Some(1) && o.lvl.is_some())
        );
        /* A list alone on its abstract moves the abstract. */
        let c = defs.start_new_list(ListSynthesisKind::Number);
        assert!(defs.shift_list_indent(c, 0, 1));
        assert!(defs.num_instances[&c].overrides.is_empty());
        assert_eq!(indents(&defs, c)[0], 1080);
    }

    #[test]
    fn stock_bullet_level_0_glyph() {
        let levels = stock_bullet_levels();
        assert_eq!(levels.len(), 9);
        assert_eq!(levels[0].num_fmt, NumFmt::Bullet);
        assert_eq!(levels[0].lvl_text, "•");
    }

    /// Issue #803 — the additive `is_legal` costs a snapshot nothing while
    /// off, and one written before it decodes.
    #[test]
    fn the_new_fields_are_absent_from_a_snapshot_while_unset() {
        let mut defs = NumberingDefinitions::default();
        defs.start_new_list(ListSynthesisKind::Number);
        let bytes = rmp_serde::to_vec_named(&defs).expect("encode");
        for field in ["is_legal", "undefined_nums"] {
            assert!(
                !bytes.windows(field.len()).any(|w| w == field.as_bytes()),
                "{field}"
            );
        }
        let back: NumberingDefinitions = rmp_serde::from_slice(&bytes).expect("decode");
        assert_eq!(back, defs);
    }
}
