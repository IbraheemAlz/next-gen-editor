//! Issue #1221 — the bullet or the number format of a list, chosen: Word's
//! arrows beside the two list buttons, and (issue #1223) its schemes for all
//! levels at once.
//!
//! What a choice reaches is Word's: every item of the list the caret is in, on
//! that item's level; in text that is no list it makes one
//! ([`DocumentTree::try_set_list_format`]).
//!
//! The list goes to a fresh `<w:num>` over the definition it had, with the
//! levels that changed as that num's own (`<w:lvlOverride><w:lvl>`,
//! [`NumberingDefinitions::list_showing`]):
//!
//! - counts belong to the definition, so every number stays the one it was;
//! - other lists over that definition, or over the levels of a list style, do
//!   not change;
//! - the paragraphs name the new num, which review mode records (`pPrChange`),
//!   and rejecting it leads back to the old one, still as it was.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::numbering::{
    ListSynthesisKind, LvlAlign, LvlDef, MAX_LEVEL, NumFmt, NumberingDefinitions, marker_in_font,
    stock_levels_for,
};
use crate::{BlockPath, DocumentTree, Indent, SpanStyle};

/// The `w:format` pattern of the digits Arabic text is written with. Word has
/// no `ST_NumberFormat` for them (its own setting decides how `decimal` is
/// drawn, [MS-DOCX] 2.4 lists its patterns), so a file says it as every
/// pattern: `custom`, with `decimal` for whoever does not know it.
pub const ARABIC_DIGITS: &str = "١, ٢, ٣, ...";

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
            let text = marker_in_font(level.marker_font.as_deref(), level.lvl_text.clone());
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

    /// Does the text around the number quote a level's (`%1`)?
    pub fn quotes_a_level(&self) -> bool {
        let quotes = |text: &str| {
            let mut pairs = text.as_bytes().windows(2);
            pairs.any(|pair| pair[0] == b'%' && (b'1'..=b'9').contains(&pair[1]))
        };
        matches!(self, Self::Number { before, after, .. } if quotes(before) || quotes(after))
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

    /// The levels of a new list whose items show this marker; the ones inside
    /// it have those the list button gives.
    fn levels(&self) -> Vec<LvlDef> {
        let mut levels = if self.is_arabic() {
            ListScheme::Arabic.levels()
        } else {
            stock_levels_for(self.kind())
        };
        levels[0] = self.on(&levels[0]);
        levels
    }
}

/// `%1` for level 0.
fn own_number(ilvl: u8) -> String {
    format!("%{}", ilvl + 1)
}

/// The markers of all nine levels of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScheme {
    /// `1.` `a.` `i.`: what the list button gives.
    Letters,
    /// `1)` `a)` `i)`
    Brackets,
    /// `1` `1.1` `1.1.1`
    Outline,
    /// `I.` `A.` `1.`
    Roman,
    /// `١.` `أ.` `١)`
    Arabic,
    /// `١` `١.١` `١.١.١`
    ArabicOutline,
}

impl ListScheme {
    pub const ALL: [Self; 6] = [
        Self::Letters,
        Self::Brackets,
        Self::Outline,
        Self::Roman,
        Self::Arabic,
        Self::ArabicOutline,
    ];

    /// Its levels, the first one first.
    pub fn levels(self) -> Vec<LvlDef> {
        let decimal = || NumFmt::Decimal;
        let digits = || NumFmt::Custom(ARABIC_DIGITS.to_owned());
        let letters = || NumFmt::Other("arabicAlpha".to_owned());
        let (letter, roman) = (|| NumFmt::LowerLetter, || NumFmt::LowerRoman);
        let markers: [(NumFmt, &str, &str); 9] = match self {
            Self::Letters => return stock_levels_for(ListSynthesisKind::Number),
            Self::Outline => return outline(&decimal()),
            Self::ArabicOutline => return outline(&digits()),
            Self::Brackets => [
                (decimal(), "", ")"),
                (letter(), "", ")"),
                (roman(), "", ")"),
                (decimal(), "(", ")"),
                (letter(), "(", ")"),
                (roman(), "(", ")"),
                (decimal(), "", "."),
                (letter(), "", "."),
                (roman(), "", "."),
            ],
            Self::Roman => [
                (NumFmt::UpperRoman, "", "."),
                (NumFmt::UpperLetter, "", "."),
                (decimal(), "", "."),
                (letter(), "", ")"),
                (decimal(), "(", ")"),
                (letter(), "(", ")"),
                (roman(), "(", ")"),
                (letter(), "(", ")"),
                (roman(), "(", ")"),
            ],
            Self::Arabic => [
                (digits(), "", "."),
                (letters(), "", "."),
                (digits(), "", ")"),
                (letters(), "", ")"),
                (digits(), "(", ")"),
                (letters(), "(", ")"),
                (digits(), "", " -"),
                (letters(), "", " -"),
                (digits(), "", "."),
            ],
        };
        let stock = stock_levels_for(ListSynthesisKind::Number);
        let levels = markers.into_iter().zip(&stock);
        levels
            .map(|((format, before, after), level)| {
                let marker = ListMarker::Number {
                    format,
                    before: before.to_owned(),
                    after: after.to_owned(),
                };
                marker.on(level)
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

/// `1`, `1.1`, `1.1.1`: every number with those of the levels above it in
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
                lvl_text: numbers.join("."),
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
    /// kind. A level that shows it already is left alone.
    fn changes<'a>(
        &self,
        used: &BTreeSet<u8>,
        level: impl Fn(u8) -> Option<&'a LvlDef>,
    ) -> Vec<LvlDef> {
        match self {
            Self::Marker(marker) => {
                let stock = stock_levels_for(marker.kind());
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
                let own = scheme.levels().into_iter().map(|own| LvlDef {
                    start: level(own.ilvl).map_or(own.start, |shown| shown.start),
                    ..own
                });
                own.filter(|own| level(own.ilvl) != Some(own)).collect()
            }
        }
    }
}

impl NumberingDefinitions {
    /// A fresh num that goes on counting where `num_id` does — over the same
    /// definition, with its start overrides — and shows `levels` instead of
    /// the ones it had. For the list whose items all go over to it. `None` for
    /// an unknown num.
    fn list_showing(&mut self, num_id: u32, levels: Vec<LvlDef>) -> Option<u32> {
        let mut num = self.num_instances.get(&num_id)?.clone();
        for own in num.overrides.iter_mut().filter(|o| o.lvl.is_some()) {
            own.lvl_from.get_or_insert(num_id);
        }
        for level in levels.into_iter().filter(|l| l.ilvl <= MAX_LEVEL) {
            let own = num.override_entry(level.ilvl);
            own.lvl = Some(level);
        }
        Some(self.add_num(num.abstract_num_id, num.overrides))
    }
}

impl DocumentTree {
    /// Issue #1221 — give the paragraphs `paths` (document order) the list
    /// format `format`:
    ///
    /// - a list with items among them changes, all of it, on the level of the
    ///   outermost of those items ([`ListFormat::changes`]);
    /// - a paragraph in no list joins the list in front of it, among them or
    ///   behind it that shows this format, else starts a new one — which one
    ///   is the list button's rule (`list_to_join`).
    ///
    /// `None` when all of it is so already.
    pub fn try_set_list_format(&self, paths: &[BlockPath], format: &ListFormat) -> Option<Self> {
        let mut lists: BTreeMap<u32, BTreeSet<u8>> = BTreeMap::new();
        let mut plain = Vec::new();
        for path in paths {
            let item = self.paragraph_at_path(path)?.list_item;
            /* An item of a list nothing defines shows no marker. */
            match item.filter(|i| self.numbering.level_for(i.num_id, i.ilvl).is_some()) {
                Some(item) => {
                    lists.entry(item.num_id).or_default().insert(item.ilvl);
                }
                None => plain.push(path.clone()),
            }
        }
        let mut changed: Option<Self> = None;
        for (num_id, used) in lists {
            let doc = changed.as_ref().unwrap_or(self);
            let levels = format.changes(&used, |ilvl| doc.numbering.level_for(num_id, ilvl));
            if levels.is_empty() {
                continue;
            }
            let mut numbering = doc.numbering.clone();
            let fresh = Arc::make_mut(&mut numbering).list_showing(num_id, levels)?;
            let mut next = doc.with_list_rebound(num_id, fresh)?;
            next.numbering = numbering;
            changed = Some(next);
        }
        if !plain.is_empty() {
            let doc = changed.as_ref().unwrap_or(self);
            let shows = |num_id: u32| {
                let level = |ilvl| doc.numbering.level_for(num_id, ilvl);
                format.changes(&BTreeSet::from([0]), level).is_empty() && level(0).is_some()
            };
            let mut numbering = doc.numbering.clone();
            let num_id = doc
                .list_to_join(paths, shows)
                .unwrap_or_else(|| Arc::make_mut(&mut numbering).start_list_of(format.levels()));
            if let Some(next) = doc.bound_to_list(&plain, num_id, numbering) {
                return Some(next);
            }
        }
        changed.map(Self::with_list_markers_refreshed)
    }
}
