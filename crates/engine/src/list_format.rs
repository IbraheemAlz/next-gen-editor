//! Issue #1221 — the bullet or the number format of a list, chosen: Word's
//! arrows beside the two list buttons, and (issue #1223) its schemes for all
//! levels at once.
//!
//! What a choice reaches is Word's (measured in Word for the web, 2026-12-24;
//! [`ListReach`]): a bare caret changes every item of its list, on that item's
//! level; a selection, however small, takes the items it touches out into a
//! list of their own, and the rest counts on as if they were not there. In
//! text that is no list the choice makes one
//! ([`DocumentTree::try_set_list_format`]).
//!
//! A list that changes as a whole goes to a fresh `<w:num>` over the definition
//! it had, with the levels that changed as that num's own
//! (`<w:lvlOverride><w:lvl>`, [`NumberingDefinitions::list_showing`]):
//!
//! - counts belong to the definition, so every number stays the one it was;
//! - other lists over that definition, or over the levels of a list style, do
//!   not change;
//! - the paragraphs name the new num, which review mode records (`pPrChange`),
//!   and rejecting it leads back to the old one, still as it was.
//!
//! The list buttons themselves are such a choice below the first level of a list
//! (issue #1478, [`DocumentTree::list_button_changes_list`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use crate::numbering::{
    ListSynthesisKind, LvlAlign, LvlDef, MAX_LEVEL, NumFmt, NumberingDefinitions, marker_in_font,
    stock_levels_for,
};
use crate::text_input::holds_no_text;
use crate::{
    BlockPath, DateLanguage, DocumentTree, Indent, ListItem, Paragraph, PathStep, SpanStyle,
};

/// The `w:format` pattern of the digits Arabic text is written with. Word has
/// no `ST_NumberFormat` for them (its own setting decides how `decimal` is
/// drawn, [MS-DOCX] 2.4 lists its patterns), so a file says it as every
/// pattern: `custom`, with `decimal` for whoever does not know it.
pub const ARABIC_DIGITS: &str = "١, ٢, ٣, ...";

const HOLLOW_BULLET: &str = "◦";

/// What stands in front of the items on one level of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListMarker {
    /// The same sign in front of each.
    Bullet { text: String },
    /// `before`, the item's number, `after`.
    Number {
        format: NumFmt,
        before: String,
        after: String,
    },
}

/// What a list is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListFormat {
    /// The marker of one level.
    Marker(ListMarker),
    /// Every level.
    Scheme(ListScheme),
}

/// One of the markers of a document's lists
/// ([`DocumentTree::list_markers_in_use`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListMarkerInUse {
    pub marker: ListMarker,
    /// What its first three items show.
    pub first: Vec<String>,
}

/// Which items of a list that has some among the chosen paragraphs change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListReach {
    /// All: a bare caret stands in it.
    List,
    /// The chosen ones: text is selected.
    Items,
}

/// The places the editor gives a marker: where it stands at the start of the
/// first line, and the room it has in front of the text (twips). A level that
/// has one of them gets the one of its new marker; a place somebody chose, or
/// a file brought, stays.
const PLACES: [(LvlAlign, i32); 3] = [
    (LvlAlign::Start, 360),
    /* Roman numerals grow away from the text, as in Word: behind `viii.` the
    text would else begin at the next tab stop. */
    (LvlAlign::End, 180),
    /* `(10)` */
    (LvlAlign::Start, 432),
];

impl ListMarker {
    /// The number `format` with `after` behind it.
    pub fn number(format: NumFmt, after: &str) -> Self {
        Self::Number {
            format,
            before: String::new(),
            after: after.to_owned(),
        }
    }

    /// The marker `level` shows; `None` for one that is not of this kind: no
    /// marker, or one with the number of another level in it (`1.1`).
    pub fn of(level: &LvlDef) -> Option<Self> {
        if level.num_fmt == NumFmt::Bullet {
            let face = level.marker_font.as_deref();
            /* Word's hollow bullet is the letter o of a typewriter. */
            let text = if level.lvl_text == "o" && face == Some("Courier New") {
                HOLLOW_BULLET.to_owned()
            } else {
                marker_in_font(face, level.lvl_text.clone())
            };
            return (!text.is_empty()).then_some(Self::Bullet { text });
        }
        if level.num_fmt == NumFmt::None || level.is_legal {
            return None;
        }
        let (before, after) = level.lvl_text.split_once(&own_number(level.ilvl))?;
        let marker = Self::Number {
            format: level.num_fmt.clone(),
            before: before.to_owned(),
            after: after.to_owned(),
        };
        (!marker.quotes_a_level()).then_some(marker)
    }

    /// Does `text` quote the number of a level (`%1`)?
    pub fn quotes(text: &str) -> bool {
        let mut pairs = text.as_bytes().windows(2);
        pairs.any(|pair| pair[0] == b'%' && (b'1'..=b'9').contains(&pair[1]))
    }

    /// Does the text around the number?
    pub fn quotes_a_level(&self) -> bool {
        matches!(self, Self::Number { before, after, .. }
            if Self::quotes(before) || Self::quotes(after))
    }

    /// What stands in front of item `n` of a list in `language`.
    fn spelled(&self, n: i32, language: DateLanguage) -> String {
        match self {
            Self::Bullet { text } => text.clone(),
            Self::Number {
                format,
                before,
                after,
            } => format!("{before}{}{after}", format.spell(n, language)),
        }
    }

    fn place(&self) -> (LvlAlign, i32) {
        match self {
            Self::Number {
                format: NumFmt::LowerRoman | NumFmt::UpperRoman,
                ..
            } => PLACES[1],
            Self::Number { before, .. } if !before.is_empty() => PLACES[2],
            _ => PLACES[0],
        }
    }

    /// `level` with this marker in front of its items. Its colour and size
    /// stay; the face does not, or a number would be drawn with the signs of
    /// Word's symbol font.
    fn on(&self, level: &LvlDef) -> LvlDef {
        let mut out = level.clone();
        match self {
            Self::Bullet { text } => {
                out.num_fmt = NumFmt::Bullet;
                out.lvl_text.clone_from(text);
            }
            Self::Number {
                format,
                before,
                after,
            } => {
                out.num_fmt = format.clone();
                out.lvl_text = format!("{before}{}{after}", own_number(level.ilvl));
            }
        }
        out.is_legal = false;
        out.marker_font = None;
        out.marker_style = level.marker_style.as_deref().and_then(|look| {
            let look = SpanStyle {
                font_family: None,
                font_family_cs: None,
                raw_font_family: None,
                font_theme: None,
                font_bindings: None,
                ..look.clone()
            };
            (look != SpanStyle::default()).then(|| Box::new(look))
        });
        if PLACES.contains(&(level.align, level.indent.hanging_twips)) {
            let (align, room) = self.place();
            out.align = align;
            out.indent.set_hanging(room);
        }
        out
    }

    fn kind(&self) -> ListSynthesisKind {
        match self {
            Self::Bullet { .. } => ListSynthesisKind::Bullet,
            Self::Number { .. } => ListSynthesisKind::Number,
        }
    }

    /// What the list button of `kind` puts in front of an item: `•`, `1.`, and
    /// in front of `arabic` text `١.`
    pub fn of_button(kind: ListSynthesisKind, arabic: bool) -> Self {
        match kind {
            ListSynthesisKind::Bullet => Self::Bullet { text: "•".into() },
            ListSynthesisKind::Number if arabic => {
                Self::number(NumFmt::Custom(ARABIC_DIGITS.to_owned()), ".")
            }
            ListSynthesisKind::Number => Self::number(NumFmt::Decimal, "."),
        }
    }

    /// Do its numbers belong to Arabic text?
    fn is_arabic(&self) -> bool {
        match self {
            Self::Number {
                format: NumFmt::Other(token),
                ..
            } => matches!(token.as_str(), "arabicAlpha" | "arabicAbjad"),
            Self::Number {
                format: NumFmt::Custom(pattern),
                ..
            } => pattern == ARABIC_DIGITS,
            _ => false,
        }
    }

    /// The levels of a new list whose items show this marker, in the places
    /// the list button gives them, with its markers on the deeper ones or
    /// those of Arabic text: the button's list goes `١.` `أ.` `١)` `أ)`.
    pub(crate) fn levels(&self) -> Vec<LvlDef> {
        let mut levels = stock_levels_for(self.kind());
        if self.is_arabic() {
            let mut scheme = ListScheme::Arabic.levels();
            if *self == Self::of_button(ListSynthesisKind::Number, true) {
                /* Its fifth and sixth, `١.` and `أ.`, in front. */
                scheme[..6].rotate_right(2);
            }
            for (level, own) in levels.iter_mut().zip(scheme) {
                if let Some(marker) = Self::of(&own) {
                    *level = marker.on(level);
                }
            }
        }
        levels[0] = self.on(&levels[0]);
        levels
    }
}

/// `%1` for level 0.
fn own_number(ilvl: u8) -> String {
    format!("%{}", ilvl + 1)
}

/// The markers of all nine levels of a list: the three lists with several
/// levels Word for the web offers in both menus, and two for Arabic text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScheme {
    /// `1.` `1.1.` `1.1.1.`
    Outline,
    /// `1)` `a)` `i)`
    Brackets,
    /// `❖` `➢` `▪`
    Signs,
    /// `١.` `١.١.` `١.١.١.`
    ArabicOutline,
    /// `١)` `أ)` `(١)`
    Arabic,
}

impl ListScheme {
    pub const ALL: [Self; 5] = [
        Self::Outline,
        Self::Brackets,
        Self::Signs,
        Self::ArabicOutline,
        Self::Arabic,
    ];

    /// Its levels, the first one first, in the places Word gives them.
    pub fn levels(self) -> Vec<LvlDef> {
        let digits = || NumFmt::Custom(ARABIC_DIGITS.to_owned());
        let letters = || NumFmt::Other("arabicAlpha".to_owned());
        let (letter, roman) = (|| NumFmt::LowerLetter, || NumFmt::LowerRoman);
        let number = |format, before: &str, after: &str| ListMarker::Number {
            format,
            before: before.to_owned(),
            after: after.to_owned(),
        };
        let markers: [ListMarker; 9] = match self {
            Self::Outline => return outline(&NumFmt::Decimal),
            Self::ArabicOutline => return outline(&digits()),
            Self::Signs => {
                ["❖", "➢", "▪", "•", "♦", "➢", "▪", "•", "♦"].map(|text| ListMarker::Bullet {
                    text: text.to_owned(),
                })
            }
            Self::Brackets => [
                number(NumFmt::Decimal, "", ")"),
                number(letter(), "", ")"),
                number(roman(), "", ")"),
                number(NumFmt::Decimal, "(", ")"),
                number(letter(), "(", ")"),
                number(roman(), "(", ")"),
                number(NumFmt::Decimal, "", "."),
                number(letter(), "", "."),
                number(roman(), "", "."),
            ],
            Self::Arabic => [
                number(digits(), "", ")"),
                number(letters(), "", ")"),
                number(digits(), "(", ")"),
                number(letters(), "(", ")"),
                number(digits(), "", "."),
                number(letters(), "", "."),
                number(digits(), "", " -"),
                number(letters(), "", " -"),
                number(digits(), "", ")"),
            ],
        };
        (0..)
            .zip(markers)
            .map(|(ilvl, marker)| {
                let mut indent = Indent::default();
                indent.set_start(360 * (i32::from(ilvl) + 1));
                indent.set_hanging(360);
                let mut level = marker.on(&LvlDef {
                    ilvl,
                    ..LvlDef::default()
                });
                level.indent = indent;
                level
            })
            .collect()
    }

    /// The scheme `level` answers with the levels of: `None` when it is none
    /// of them. Where the numbers stand does not matter.
    pub fn of<'a>(level: impl Fn(u8) -> Option<&'a LvlDef>) -> Option<Self> {
        Self::ALL.into_iter().find(|scheme| {
            scheme.levels().iter().all(|own| {
                level(own.ilvl).is_some_and(|l| same_marker(l, own) && l.is_legal == own.is_legal)
            })
        })
    }
}

fn same_marker(a: &LvlDef, b: &LvlDef) -> bool {
    a.num_fmt == b.num_fmt && a.lvl_text == b.lvl_text
}

/// `1.`, `1.1.`, `1.1.1.`: every number with those of the levels above it in
/// front. The places are those of Word's own scheme, the room grows with the
/// number.
fn outline(format: &NumFmt) -> Vec<LvlDef> {
    const LEFT: [i32; 9] = [360, 792, 1224, 1728, 2232, 2736, 3240, 3744, 4320];
    const ROOM: [i32; 9] = [360, 432, 504, 648, 792, 936, 1080, 1224, 1440];
    (0..=MAX_LEVEL)
        .map(|ilvl| {
            let numbers: Vec<String> = (0..=ilvl).map(own_number).collect();
            let mut indent = Indent::default();
            indent.set_start(LEFT[usize::from(ilvl)]);
            indent.set_hanging(ROOM[usize::from(ilvl)]);
            LvlDef {
                ilvl,
                num_fmt: format.clone(),
                lvl_text: numbers.join(".") + ".",
                indent,
                ..LvlDef::default()
            }
        })
        .collect()
}

impl ListFormat {
    /// The levels of a new list in this format.
    fn levels(&self) -> Vec<LvlDef> {
        match self {
            Self::Marker(marker) => marker.levels(),
            Self::Scheme(scheme) => scheme.levels(),
        }
    }

    /// What changes in a list that shows `level` and has items on the levels
    /// `used` chosen: a marker is the one of the outermost of them, and a
    /// deeper one that is of the other kind gets the list button's of this
    /// kind, or that of Arabic text. A level that shows it already is left
    /// alone.
    fn changes<'a>(
        &self,
        used: &BTreeSet<u8>,
        level: impl Fn(u8) -> Option<&'a LvlDef>,
    ) -> Vec<LvlDef> {
        match self {
            Self::Marker(marker) => {
                let stock = marker.levels();
                let changed = used.iter().filter_map(|&ilvl| {
                    let shown = level(ilvl)?;
                    if Some(&ilvl) == used.first() {
                        return (ListMarker::of(shown).as_ref() != Some(marker))
                            .then(|| marker.on(shown));
                    }
                    let is_bullet = shown.num_fmt == NumFmt::Bullet;
                    let own = stock.get(usize::from(ilvl)).and_then(ListMarker::of)?;
                    (is_bullet != (marker.kind() == ListSynthesisKind::Bullet))
                        .then(|| own.on(shown))
                });
                changed.collect()
            }
            Self::Scheme(scheme) => {
                let own = scheme.levels().into_iter().map(|own| {
                    let shown = level(own.ilvl);
                    LvlDef {
                        start: shown.map_or(own.start, |shown| shown.start),
                        style: shown.and_then(|shown| shown.style.clone()),
                        ..own
                    }
                });
                own.filter(|own| level(own.ilvl) != Some(own)).collect()
            }
        }
    }
}

impl ListFormat {
    /// The levels of a list for items that leave the list `num_id` on the
    /// levels `used`: those it has there, changed, each from 1.
    fn on_the_levels_of(
        &self,
        defs: &NumberingDefinitions,
        num_id: u32,
        used: &BTreeSet<u8>,
    ) -> Vec<LvlDef> {
        let mut levels: Vec<LvlDef> = (0..=MAX_LEVEL)
            .filter_map(|ilvl| defs.level_for(num_id, ilvl).cloned())
            .collect();
        let changed = self.changes(used, |ilvl| defs.level_for(num_id, ilvl));
        for level in &mut levels {
            if let Some(own) = changed.iter().find(|own| own.ilvl == level.ilvl) {
                *level = own.clone();
            }
            level.start = 1;
            /* Its items are in it by themselves, whatever their style. */
            level.style = None;
        }
        levels
    }
}

impl NumberingDefinitions {
    /// A fresh num that goes on counting where `num_id` does — over the same
    /// definition, with its start overrides — and shows `levels` instead of
    /// the ones it had. For the list whose items all go over to it. `None` for
    /// an unknown num.
    ///
    /// Issue #1478 — bullets have no count to go on with, and all lists of them
    /// that are made here share one definition: numbers in it would follow those
    /// of another list. So the first ones get a definition of their own there, and
    /// start at 1.
    fn list_showing(&mut self, num_id: u32, levels: Vec<LvlDef>) -> Option<u32> {
        let mut num = self.num_instances.get(&num_id)?.clone();
        let counts = |l: &LvlDef| l.kind() == Some(ListSynthesisKind::Number);
        let mut others = self.num_instances.values().filter(|n| n.num_id != num_id);
        let shared = others.any(|n| n.abstract_num_id == num.abstract_num_id);
        let mut all: Vec<LvlDef> = (0..=MAX_LEVEL)
            .filter_map(|ilvl| self.level_for(num_id, ilvl).cloned())
            .collect();
        let bullets = !all.iter().any(|l| counts(l) || l.style.is_some());
        if shared && bullets && levels.iter().any(counts) {
            all.retain(|had| levels.iter().all(|l| l.ilvl != had.ilvl));
            all.extend(levels.into_iter().map(|l| LvlDef { start: 1, ..l }));
            all.sort_by_key(|l| l.ilvl);
            return Some(self.start_own_list(all));
        }
        for own in num.overrides.iter_mut().filter(|o| o.lvl.is_some()) {
            own.lvl_from.get_or_insert(num_id);
        }
        for level in levels.into_iter().filter(|l| l.ilvl <= MAX_LEVEL) {
            let own = num.override_entry(level.ilvl);
            own.lvl = Some(level);
        }
        Some(self.add_num(num.abstract_num_id, num.overrides))
    }

    /// A fresh list like `num_id`, with the levels the Numbering button makes for
    /// `arabic` text, or for any other: what its numbers begin with and where
    /// they stand is the same. `None` where the levels are not still those it
    /// made for the other of the two.
    fn button_list_for(&mut self, num_id: u32, arabic: bool) -> Option<u32> {
        let num = self.num_instances.get(&num_id)?;
        let had = &self.abstract_nums.get(&num.abstract_num_id)?.levels;
        let of_button = |arabic| ListMarker::of_button(ListSynthesisKind::Number, arabic).levels();
        let (was, now) = (of_button(!arabic), of_button(arabic));
        let untouched = |(had, was): (&LvlDef, &LvlDef)| {
            let (start, indent) = (was.start, was.indent);
            *was == LvlDef {
                start,
                indent,
                ..had.clone()
            }
        };
        if num.overrides.iter().any(|own| own.lvl.is_some())
            || had.len() != was.len()
            || !had.iter().zip(&was).all(untouched)
        {
            return None;
        }
        let moved = |((had, was), mut now): ((&LvlDef, &LvlDef), LvlDef)| {
            let by = had.indent.start_twips - was.indent.start_twips;
            now.indent.set_start(now.indent.start_twips + by);
            now.start = had.start;
            now
        };
        let levels = had.iter().zip(&was).zip(now).map(moved).collect();
        let starts = num.overrides.clone();
        let fresh = self.start_own_list(levels);
        self.num_instances.get_mut(&fresh)?.overrides = starts;
        Some(fresh)
    }
}

impl DocumentTree {
    /// Issue #1221 — give the paragraphs `paths` (document order) the list
    /// format `format`:
    ///
    /// - of a list with items among them those change that `reach` says, on
    ///   the level of the outermost of the chosen ones
    ///   ([`ListFormat::changes`]);
    /// - a paragraph in no list, and an item that leaves its list, joins the
    ///   list in front of it, among them or behind it that shows this format,
    ///   else starts a new one — which one is the list button's rule
    ///   (`list_to_join`).
    ///
    /// `None` when all of it is so already.
    pub fn try_set_list_format(
        &self,
        paths: &[BlockPath],
        format: &ListFormat,
        reach: ListReach,
    ) -> Option<Self> {
        let mut lists: BTreeMap<u32, BTreeSet<u8>> = BTreeMap::new();
        for path in paths {
            if let Some(item) = self.shown_item(path) {
                lists.entry(item.num_id).or_default().insert(item.ilvl);
            }
        }
        let shows = |defs: &NumberingDefinitions, num_id: u32, used: &BTreeSet<u8>| {
            let level = |ilvl| defs.level_for(num_id, ilvl);
            used.iter().all(|ilvl| level(*ilvl).is_some()) && format.changes(used, level).is_empty()
        };
        lists.retain(|num_id, used| !shows(&self.numbering, *num_id, used));
        /* The items that leave their lists, and the levels of these. */
        let split: BTreeMap<u32, BTreeSet<u8>> = match reach {
            ListReach::List => BTreeMap::new(),
            ListReach::Items => {
                let stay = self.lists_with_items_beside(paths);
                let split = lists.iter().filter(|(num_id, _)| stay.contains(num_id));
                split.map(|(n, used)| (*n, used.clone())).collect()
            }
        };
        lists.retain(|num_id, _| !split.contains_key(num_id));
        let mut changed: Option<Self> = None;
        for (num_id, used) in lists {
            let doc = changed.as_ref().unwrap_or(self);
            let levels = format.changes(&used, |ilvl| doc.numbering.level_for(num_id, ilvl));
            let mut numbering = doc.numbering.clone();
            let fresh = Arc::make_mut(&mut numbering).list_showing(num_id, levels)?;
            let mut next = doc.with_list_rebound(num_id, fresh)?;
            next.numbering = numbering;
            changed = Some(next);
        }
        /* Everything else goes into one list. */
        let mut used: BTreeSet<u8> = split.values().flatten().copied().collect();
        let mut from = None;
        let mut loose = Vec::new();
        for path in paths {
            match self.shown_item(path) {
                None => {
                    used.insert(0);
                }
                Some(item) if split.contains_key(&item.num_id) => {
                    from = from.or(Some(item.num_id));
                }
                Some(_) => continue,
            }
            loose.push(path.clone());
        }
        if !loose.is_empty() {
            let doc = changed.as_ref().unwrap_or(self);
            let mut numbering = doc.numbering.clone();
            let joins = doc.list_to_join(paths, |num_id| shows(&doc.numbering, num_id, &used));
            let num_id = joins.unwrap_or_else(|| {
                let levels = match from {
                    Some(old) => format.on_the_levels_of(&doc.numbering, old, &used),
                    None => format.levels(),
                };
                Arc::make_mut(&mut numbering).start_list_of(levels)
            });
            if let Some(next) = doc.bound_to_list(&loose, num_id, numbering) {
                return Some(next);
            }
        }
        changed.map(Self::with_list_markers_refreshed)
    }

    /// What the list button of `kind` puts in front of the paragraphs `paths`.
    /// The first of them with text says whether it is Arabic. The owner's choice
    /// (2026-12-25): Word for the web begins every list with `1.`
    pub fn button_marker(&self, paths: &[BlockPath], kind: ListSynthesisKind) -> ListMarker {
        let has_text = |path: &&BlockPath| {
            let p = self.paragraph_at_path(path);
            p.is_some_and(|p| !holds_no_text(&p.text))
        };
        let first = paths.iter().find(has_text).or(paths.first());
        let arabic = first.is_some_and(|path| self.counts_in_arabic(path));
        ListMarker::of_button(kind, arabic)
    }

    /// The paragraphs `turned` read the other way now: a list all of whose items
    /// are among them, still as the Numbering button made it, gets the numbers
    /// the button gives it now. So a list begun on an empty line is Arabic with
    /// the first letter typed (issue #731), not only from the next line on.
    pub(crate) fn with_button_lists_turned(self, turned: &[BlockPath]) -> Self {
        let mut lists: BTreeMap<u32, Vec<BlockPath>> = BTreeMap::new();
        for path in turned {
            if let Some(item) = self.shown_item(path) {
                lists.entry(item.num_id).or_default().push(path.clone());
            }
        }
        let mut beside = None;
        lists.into_iter().fold(self, |doc, (num_id, items)| {
            let arabic = doc
                .button_marker(&items, ListSynthesisKind::Number)
                .is_arabic();
            let mut numbering = doc.numbering.clone();
            let Some(fresh) = Arc::make_mut(&mut numbering).button_list_for(num_id, arabic) else {
                return doc;
            };
            let beside = beside.get_or_insert_with(|| doc.lists_with_items_beside(turned));
            let mut beside = beside.iter();
            if beside.any(|other| doc.numbering.count_together(*other, num_id)) {
                return doc;
            }
            match doc.with_list_rebound(num_id, fresh) {
                Some(next) => Self { numbering, ..next },
                None => doc,
            }
        })
    }

    /// Issue #1478 — whether the list button of `kind` changes the list the
    /// paragraphs `paths` are in ([`Self::button_marker`], chosen as from the
    /// menu beside the button) instead of making one of them: where all of them
    /// stand below the first level. One level out is then the item in front of
    /// them again. Not where the levels are those of styles: one heading that
    /// gets a bullet takes no other along. Nor behind an item of another list of
    /// that kind: they go on with that one, as anywhere.
    pub fn list_button_changes_list(&self, paths: &[BlockPath], kind: ListSynthesisKind) -> bool {
        let of_a_style = |num_id| {
            let mut levels = (0..=MAX_LEVEL).filter_map(|l| self.numbering.level_for(num_id, l));
            levels.any(|level| level.style.is_some())
        };
        let below = |path| {
            let item = self.shown_item(path);
            item.is_some_and(|item| item.ilvl > 0 && !of_a_style(item.num_id))
        };
        let Some(first) = paths.first() else {
            return false;
        };
        if !paths.iter().all(below) {
            return false;
        }
        let items = self.rendered_list_bindings();
        let at = items.iter().position(|(path, _)| path == first);
        let front = at.and_then(|at| items[..at].last()?.1);
        let own = self.shown_item(first).map(|item| item.num_id);
        front.is_none_or(|item| {
            Some(item.num_id) == own || self.numbering.list_kind_of(item.num_id) != Some(kind)
        })
    }

    /// The item the paragraph at `path` is; `None` for one of a list nothing
    /// defines too: it shows no marker.
    fn shown_item(&self, path: &BlockPath) -> Option<ListItem> {
        let item = self.paragraph_at_path(path)?.list_item?;
        let level = self.numbering.level_for(item.num_id, item.ilvl);
        level.is_some().then_some(item)
    }

    /// The lists with items that are not among `paths`.
    fn lists_with_items_beside(&self, paths: &[BlockPath]) -> HashSet<u32> {
        let chosen: HashSet<&[PathStep]> = paths.iter().map(|p| p.steps.as_slice()).collect();
        let mut out = HashSet::new();
        crate::visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |at, p| {
            if let Some(item) = p.list_item
                && !chosen.contains(at)
            {
                out.insert(item.num_id);
            }
        });
        out
    }

    /// The bullets and number formats of the document's lists, each once, in
    /// the order a reader meets them; not more than `most`. The body first,
    /// then the headers, footers and notes.
    pub fn list_markers_in_use(&self, most: usize) -> Vec<ListMarkerInUse> {
        let mut levels = HashSet::new();
        let mut out: Vec<ListMarkerInUse> = Vec::new();
        for (_, blocks) in self.stories() {
            crate::for_each_paragraph_nested(blocks, &mut |_, p: &Paragraph| {
                let Some(item) = p.list_item.filter(|_| out.len() < most) else {
                    return;
                };
                if !levels.insert((item.num_id, item.ilvl)) {
                    return;
                }
                let level = self.numbering.level_for(item.num_id, item.ilvl);
                if let Some(marker) = level.and_then(ListMarker::of)
                    && !out.iter().any(|used| used.marker == marker)
                {
                    let language = self.marker_language(p);
                    let first = (1..=3).map(|n| marker.spelled(n, language)).collect();
                    out.push(ListMarkerInUse { marker, first });
                }
            });
        }
        out
    }
}
