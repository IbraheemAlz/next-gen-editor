//! Issue #1250 — where a level key (Tab, Shift+Tab, Ctrl+M, the indent
//! buttons) leads when the list of the item has no level there.
//!
//! Word keeps one list for each of its styles "List Bullet", "List Bullet 2",
//! "List Number" …, and it has ONE level. The next level is the next of these
//! styles. Where the document has none, the item stays on its level, so it
//! keeps its mark, and stands one indent step further in. An item is never put
//! on a level its list does not have: nothing would stand in front of it.

use crate::format_steps::indent_stop;
use crate::numbering::MAX_LEVEL;
use crate::{BlockPath, DocumentTree, ListItem, Paragraph, ParagraphStyle};

/// The styles of Word that are one level deeper each: "List Bullet", "List
/// Bullet 2" to "List Bullet 5".
const FAMILIES: [&str; 2] = ["listbullet", "listnumber"];
const LAST_OF_FAMILY: u8 = 5;

/// What a level key does to a paragraph.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LevelStep<'a> {
    Stays,
    /// It goes to this level of its list.
    Level(u8),
    /// It goes into this style, whose list is the next one.
    Style(&'a str),
    /// It starts here (twips): its list has no further level.
    Indent(i32),
}

/// Which of the [`FAMILIES`] `style` is in, and its place there, from one.
fn place_in_family(style: &ParagraphStyle) -> Option<(&'static str, u8)> {
    let place = |text: &str| {
        let text: String = text.split_whitespace().collect();
        let text = text.to_ascii_lowercase();
        FAMILIES.iter().find_map(|&family| {
            let place = match text.strip_prefix(family)? {
                "" => 1,
                n => n
                    .parse()
                    .ok()
                    .filter(|n| (2..=LAST_OF_FAMILY).contains(n))?,
            };
            Some((family, place))
        })
    };
    /* Word writes the name in English in every language, the id not. */
    place(&style.name).or_else(|| place(&style.id))
}

impl DocumentTree {
    /// Does Shift+Tab do anything to the item at `path`? Where it does not, a
    /// table has the key.
    pub fn item_steps_back(&self, path: &BlockPath) -> bool {
        let para = self.paragraph_at_path(path);
        para.is_some_and(|p| self.level_step(p, -1) != LevelStep::Stays)
    }

    /// Is the item `para` in a style with one of its family beside it? A level
    /// key changes its style then, at the first item of the list too.
    pub(crate) fn has_list_style_beside(&self, para: &Paragraph) -> bool {
        let beside = |item| [1, -1].map(|delta| self.list_style_beside(para, item, delta));
        let beside = para.list_item.map(beside);
        beside.is_some_and(|styles| styles.iter().any(Option::is_some))
    }

    /// What `delta` levels more (or, below zero, fewer) are for `para`.
    pub(crate) fn level_step(&self, para: &Paragraph, delta: i8) -> LevelStep<'_> {
        let Some(item) = para.list_item.filter(|_| delta != 0) else {
            return LevelStep::Stays;
        };
        let from = |ilvl: u8| (i16::from(ilvl) + i16::from(delta)).clamp(0, MAX_LEVEL.into()) as u8;
        let moved_to = |ilvl: u8| match ilvl == item.ilvl {
            true => LevelStep::Stays,
            false => LevelStep::Level(ilvl),
        };
        let has = |ilvl: u8| self.numbering.level_for(item.num_id, ilvl).is_some();
        let last_until = |ilvl: u8| (0..=ilvl).rev().find(|&l| has(l));
        /* A list nobody defines shows nothing on any level. */
        let Some(now) = last_until(item.ilvl) else {
            return moved_to(from(item.ilvl));
        };
        let next = (now + 1..=MAX_LEVEL).find(|&l| has(l));
        let beside = || self.list_style_beside(para, ListItem { ilvl: now, ..item }, delta);
        if delta < 0 {
            let own = self
                .step_back(para)
                .filter(|_| next.is_none() && now < MAX_LEVEL);
            if let Some(start) = own {
                return LevelStep::Indent(start);
            }
            if item.ilvl > 0 {
                let above = from(item.ilvl);
                return moved_to(last_until(above).unwrap_or(above));
            }
            return beside().map_or(LevelStep::Stays, LevelStep::Style);
        }
        if let Some(next) = next {
            return LevelStep::Level(last_until(from(now)).unwrap_or(next).max(next));
        }
        match beside() {
            Some(style) => LevelStep::Style(style),
            None if now == MAX_LEVEL || now != item.ilvl => moved_to(now),
            None => LevelStep::Indent(indent_stop(&para.shown_indent(), true)),
        }
    }

    /// The start indent of the item `para` one step back, when it has one of its
    /// own that stands further in than its list does.
    fn step_back(&self, para: &Paragraph) -> Option<i32> {
        let cascade = self.style_cascade();
        let style = cascade.para(&self.style_defaults, para.style_id.as_deref());
        let of_list = para.indent_beneath(style.indent).start_twips;
        let shown = para.shown_indent();
        (shown.start_twips > of_list).then(|| indent_stop(&shown, false).max(of_list))
    }

    /// The style `delta` places from the one of `para` in Word's family of list
    /// styles, or the nearest on the way there: one the document has, with a
    /// mark of its own. `None` where `item` is not what its own style makes of
    /// it.
    fn list_style_beside(&self, para: &Paragraph, item: ListItem, delta: i8) -> Option<&str> {
        let own = para.style_id.as_deref()?;
        if self.list_of_style(own) != Some(item) {
            return None;
        }
        let (family, place) = place_in_family(self.styles.get(own)?)?;
        let style_at = |place: u8| {
            let there = |s: &&ParagraphStyle| place_in_family(s) == Some((family, place));
            let id = self.styles.values().filter(there).map(|s| s.id.as_str());
            id.min().filter(|id| {
                self.list_of_style(id)
                    .is_some_and(|l| self.numbering.level_for(l.num_id, l.ilvl).is_some())
            })
        };
        let far = delta.unsigned_abs().min(LAST_OF_FAMILY);
        (1..=far).rev().find_map(|n| {
            let place = match delta > 0 {
                true => place + n,
                false => place.checked_sub(n)?,
            };
            style_at(place)
        })
    }
}

#[cfg(test)]
#[path = "list_levels_tests.rs"]
mod tests;
