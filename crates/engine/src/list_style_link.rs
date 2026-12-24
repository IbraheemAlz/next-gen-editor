//! Issue #887 — Word's list styles ("Define New List Style"). Word writes the
//! levels of such a style once, in a definition that says
//! `<w:styleLink w:val="X"/>`. A list in the style is a num over ANOTHER
//! definition, which only says `<w:numStyleLink w:val="X"/>`: it shows the
//! levels the numbering style `X` leads to, those of the num its `<w:numPr>`
//! names (ECMA-376 §17.9.21, §17.9.27).
//!
//! Levels are all it takes from there. It counts by itself (a count belongs
//! to the definition the item's own num names, [`crate::numbering::ListCounter`]),
//! and an edit of the list goes into its own num, never into the style's
//! definition.

use crate::numbering::{AbstractNum, LvlDef, MAX_LEVEL, NumInstance, NumberingDefinitions};

/// How many numbering styles in a row are followed. The standard knows one;
/// links that go round lead to no levels.
const MAX_STYLE_LINKS: usize = 8;

/// Where a level of a definition is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelPlace {
    /// In the `<w:lvlOverride>` of this num.
    Num(u32),
    /// In this definition.
    Definition(u32),
}

/// One step on the way to a definition's levels.
struct Step<'a> {
    /// The num of the numbering style that led here.
    num: Option<&'a NumInstance>,
    /// The definition arrived at, unless it leads on: then its own levels, if
    /// a file gives it any, are not the ones it shows.
    definition: Option<&'a AbstractNum>,
}

impl AbstractNum {
    /// Does it belong to a list style: hold its levels, or refer to it?
    pub(crate) fn is_of_a_style(&self) -> bool {
        self.style_link.is_some() || self.num_style_link.is_some()
    }
}

impl NumberingDefinitions {
    /// From definition `id` to the levels it shows. A link nothing answers to
    /// (no such style, or a style without a list) is none.
    fn steps(&self, id: u32) -> impl Iterator<Item = Step<'_>> {
        let mut next = Some((None, id));
        std::iter::from_fn(move || {
            let (num, id) = next.take()?;
            let definition = self.abstract_nums.get(&id)?;
            let style = definition.num_style_link.as_ref();
            let linked = style
                .and_then(|style| self.style_nums.get(style))
                .and_then(|num_id| self.num_instances.get(num_id));
            next = linked.map(|num| (Some(num), num.abstract_num_id));
            Some(Step {
                num,
                definition: Some(definition).filter(|_| linked.is_none()),
            })
        })
        .take(MAX_STYLE_LINKS)
    }

    /// Where level `ilvl` of definition `id` is written.
    pub fn level_place(&self, id: u32, ilvl: u8) -> Option<LevelPlace> {
        let holds = |num: &&NumInstance| num.lvl_override(ilvl).is_some_and(|o| o.lvl.is_some());
        self.steps(id).find_map(|step| {
            let own = step.definition.filter(|d| d.level(ilvl).is_some());
            step.num
                .filter(holds)
                .map(|num| LevelPlace::Num(num.num_id))
                .or_else(|| Some(LevelPlace::Definition(own?.id)))
        })
    }

    /// Level `ilvl` as definition `id` shows it.
    pub(crate) fn definition_level(&self, id: u32, ilvl: u8) -> Option<&LvlDef> {
        match self.level_place(id, ilvl)? {
            LevelPlace::Num(num) => self
                .num_instances
                .get(&num)?
                .lvl_override(ilvl)?
                .lvl
                .as_ref(),
            LevelPlace::Definition(id) => self.abstract_nums.get(&id)?.level(ilvl),
        }
    }

    /// The levels definition `id` shows, the first one first.
    pub(crate) fn definition_levels(&self, id: u32) -> impl Iterator<Item = &LvlDef> {
        (0..=MAX_LEVEL).filter_map(move |ilvl| self.definition_level(id, ilvl))
    }

    /// The level definition `id` COUNTS by: never the one of an override
    /// ([`Self::level_start`]).
    pub(crate) fn definition_counts_by(&self, id: u32, ilvl: u8) -> Option<&LvlDef> {
        self.steps(id).find_map(|step| step.definition?.level(ilvl))
    }

    /// The start the num of definition `id`'s list style gives level `ilvl`.
    pub(crate) fn style_start(&self, id: u32, ilvl: u8) -> Option<i32> {
        self.steps(id)
            .find_map(|step| step.num?.start_override(ilvl))
    }

    /// `definition` holding the levels it shows itself, for a part that has
    /// no list style to refer to.
    pub fn standalone(&self, definition: &AbstractNum) -> AbstractNum {
        if definition.num_style_link.is_none() {
            return AbstractNum {
                style_link: None,
                ..definition.clone()
            };
        }
        let level = |level: &LvlDef| LvlDef {
            start: self
                .style_start(definition.id, level.ilvl)
                .or_else(|| {
                    let counts = self.definition_counts_by(definition.id, level.ilvl)?;
                    Some(counts.start)
                })
                .unwrap_or(level.start),
            ..level.clone()
        };
        AbstractNum {
            id: definition.id,
            levels: self.definition_levels(definition.id).map(level).collect(),
            style_link: None,
            num_style_link: None,
        }
    }
}

#[cfg(test)]
#[path = "list_style_link_tests.rs"]
mod tests;
