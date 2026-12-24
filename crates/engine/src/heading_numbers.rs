//! Issue #1224 — headings that number themselves: `1`, `1.1`, `1.1.1`, or
//! `Chapter 1` with `1.1` under it.
//!
//! In the file it is Word's: the levels of ONE definition name the heading
//! styles (`<w:lvl><w:pStyle w:val="Heading1"/>`, [`LvlDef::style`]) and each
//! style names its level (`<w:numPr>`). So a paragraph has its number the
//! moment it is a heading, and the headings themselves say nothing of it.
//!
//! What follows where a level belongs to a style:
//!
//! - a list key that changes the level changes the style
//!   ([`DocumentTree::style_of_level`]): Tab in front of a Heading 1 makes it a
//!   Heading 2, it never numbers one like the other;
//! - a format chosen for the whole list goes to the styles, not to each
//!   heading ([`DocumentTree::with_styles_rebound`]);
//! - "None" on ONE heading is Word's `numId` 0, and stays when the headings
//!   are numbered another way.
//!
//! A change of a style is no tracked change, as everywhere
//! ([`DocumentTree::try_modify_style`]); what a heading itself loses is.

use std::collections::BTreeSet;

use crate::numbering::{LvlDef, LvlSuffix, MAX_LEVEL, NumFmt};
use crate::{
    ARABIC_DIGITS, BlockPath, DocumentTree, ListItem, NumPr, Paragraph,
    mutate_changed_paragraphs_in_top, visit_rendered_paragraphs,
};

/// How the headings number themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingNumbers {
    /// What stands in front of the number of a Heading 1 (`Chapter`, `الفصل`),
    /// and of no other. Empty: nothing.
    pub word: String,
    /// In the digits Arabic text is written with.
    pub arabic_digits: bool,
}

/// What the headings of a document show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadingNumbering {
    /// No heading style has a number.
    Off,
    /// One of the editor's.
    Own(HeadingNumbers),
    /// The document's own.
    Other,
}

impl HeadingNumbers {
    /// The level for the headings of `style`, in the places of Word's own.
    fn level(&self, ilvl: u8, style: Option<String>) -> LvlDef {
        let mut level = LvlDef {
            ilvl,
            num_fmt: if self.arabic_digits {
                NumFmt::Custom(ARABIC_DIGITS.to_owned())
            } else {
                NumFmt::Decimal
            },
            style,
            ..LvlDef::default()
        };
        if ilvl == 0 && !self.word.is_empty() {
            level.lvl_text = format!("{} %1", self.word);
            level.suffix = LvlSuffix::Space;
            return level;
        }
        let numbers: Vec<String> = (1..=ilvl + 1).map(|n| format!("%{n}")).collect();
        level.lvl_text = numbers.join(".");
        let room = 432 + 144 * i32::from(ilvl);
        level.indent.set_start(room);
        level.indent.set_hanging(room);
        level
    }
}

impl DocumentTree {
    /// The document's styles for Heading 1 to 9; `None` for one it does not
    /// have.
    fn heading_styles(&self) -> Vec<Option<String>> {
        (1..=MAX_LEVEL + 1)
            .map(|level| {
                let (_, id) = self.with_style_for(&format!("Heading{level}"));
                self.styles.contains_key(&id).then_some(id)
            })
            .collect()
    }

    /// The list the style `id` puts its paragraphs in.
    fn list_of_style(&self, id: &str) -> Option<ListItem> {
        let cascade = self.style_cascade();
        cascade.para(&self.style_defaults, Some(id)).list_binding()
    }

    /// How the headings number themselves.
    pub fn heading_numbering(&self) -> HeadingNumbering {
        let list_of = |id: Option<String>| self.list_of_style(&id?);
        let bound: Vec<Option<ListItem>> = self.heading_styles().into_iter().map(list_of).collect();
        if bound.iter().all(Option::is_none) {
            return HeadingNumbering::Off;
        }
        let own = || {
            let num_id = bound.first().copied().flatten()?.num_id;
            let level = |ilvl| self.numbering.level_for(num_id, ilvl);
            let word = level(0)?.lvl_text.strip_suffix("%1")?;
            let own = HeadingNumbers {
                word: word.trim_end().to_owned(),
                arabic_digits: level(0)?.num_fmt != NumFmt::Decimal,
            };
            (0..)
                .zip(&bound)
                .all(|(ilvl, bound)| {
                    let shown = level(ilvl).is_some_and(|l| {
                        let own = own.level(ilvl, None);
                        l.num_fmt == own.num_fmt && l.lvl_text == own.lvl_text && !l.is_legal
                    });
                    shown && *bound == Some(ListItem { num_id, ilvl })
                })
                .then_some(own)
        };
        own().map_or(HeadingNumbering::Other, HeadingNumbering::Own)
    }

    /// Number the headings, all of them and those to come, or take the numbers
    /// off (`None`). Heading 1 to 9 go together. `None` when it is so already.
    ///
    /// A heading that is in a list by its own formatting goes over to the
    /// numbers of its style; one whose number somebody took off keeps none.
    pub fn try_set_heading_numbers(&self, numbers: Option<&HeadingNumbers>) -> Option<Self> {
        let old: BTreeSet<u32> = self
            .heading_styles()
            .into_iter()
            .filter_map(|id| Some(self.list_of_style(&id?)?.num_id))
            .collect();
        let styled = match (numbers, self.heading_numbering()) {
            (Some(numbers), now) if now == HeadingNumbering::Own(numbers.clone()) => None,
            (Some(numbers), _) => Some(self.with_headings_numbered(numbers)),
            (None, HeadingNumbering::Off) => return None,
            (None, _) => Some(self.without_heading_numbers()),
        };
        let changed = styled.is_some();
        let styled = styled.unwrap_or_else(|| self.clone());
        /* The headings with a list of their own. Without numbers those that
        count with the ones that went: a heading somebody made a bullet stays
        one. */
        let headings: BTreeSet<String> = styled.heading_styles().into_iter().flatten().collect();
        let goes = |p: &Paragraph| {
            let of_a_heading = p.style_id.as_ref().is_some_and(|id| headings.contains(id));
            let own = p.direct_overrides.list_item.and(p.list_item);
            let counts = |num_id| {
                let together = |old: &u32| self.numbering.count_together(*old, num_id);
                numbers.is_some() || old.iter().any(together)
            };
            of_a_heading && own.is_some_and(|item| counts(item.num_id))
        };
        let mut paths = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |steps, p| {
            if goes(p) {
                paths.push(BlockPath {
                    steps: steps.to_vec(),
                });
            }
        });
        if paths.is_empty() {
            return changed.then_some(styled);
        }
        let cascade = styled.style_cascade();
        let mut blocks = styled.blocks.clone();
        mutate_changed_paragraphs_in_top(&mut blocks, &paths, |_, para| {
            para.direct_overrides.list_item = None;
            cascade.recompute(para, &styled.style_defaults);
            true
        });
        Some(styled.with_blocks(blocks).with_list_markers_refreshed())
    }

    fn with_headings_numbered(&self, numbers: &HeadingNumbers) -> Self {
        let mut next = self.clone();
        next.unlink_heading_levels();
        let mut ids = Vec::new();
        for (ilvl, had) in (0..).zip(self.heading_styles()) {
            let (with, id) = next.with_style_for(&format!("Heading{}", ilvl + 1));
            next = with;
            /* A deep one the document did not have stays out of the style menu
            until the one above it is used, as Word has it. */
            if had.is_none()
                && ilvl > 2
                && let Some(style) = next.styles.get_mut(&id)
            {
                style.gallery.semi_hidden = true;
            }
            ids.push(id);
        }
        let levels = (0..).zip(&ids);
        let levels = levels.map(|(ilvl, id)| numbers.level(ilvl, Some(id.clone())));
        let num_id = next.numbering_mut().start_list_of(levels.collect());
        /* "TOC Heading" looks like a Heading 1 and is none: it would be the
        first chapter. */
        let like_a_heading: Vec<String> = {
            let cascade = next.style_cascade();
            let on_one = |id: &str| cascade.chain(Some(id)).iter().any(|s| ids.contains(&s.id));
            let others = next.styles.values().filter(|s| !ids.contains(&s.id));
            others
                .filter(|s| s.para.list_item.is_none() && on_one(&s.id))
                .filter(|s| next.style_heading_level(Some(&s.id)).is_none())
                .map(|s| s.id.clone())
                .collect()
        };
        let items = (0..)
            .zip(&ids)
            .map(|(ilvl, id)| (id, ListItem { num_id, ilvl }.into()));
        let none = like_a_heading.iter().map(|id| (id, NumPr::NO_LIST));
        for (id, own) in items.chain(none) {
            if let Some(style) = next.styles.get_mut(id) {
                style.para.list_item = Some(own);
            }
        }
        next.styles_dirty = true;
        next.with_styles_applied()
    }

    /// No level belongs to a heading style any more: a style belongs to one.
    fn unlink_heading_levels(&mut self) {
        let ids: BTreeSet<String> = self.heading_styles().into_iter().flatten().collect();
        let linked = |l: &LvlDef| l.style.as_ref().is_some_and(|id| ids.contains(id));
        if self.numbering.levels_anywhere().any(linked) {
            for level in self
                .numbering_mut()
                .levels_anywhere_mut()
                .filter(|l| linked(l))
            {
                level.style = None;
            }
            self.numbering_mut().dirty = true;
        }
    }

    fn without_heading_numbers(&self) -> Self {
        let mut next = self.clone();
        next.unlink_heading_levels();
        for id in self.heading_styles().into_iter().flatten() {
            if let Some(style) = next.styles.get_mut(&id) {
                style.para.list_item = None;
            }
            /* One it has from the style it is based on. */
            if next.list_of_style(&id).is_some()
                && let Some(style) = next.styles.get_mut(&id)
            {
                style.para.list_item = Some(NumPr::NO_LIST);
            }
        }
        next.styles_dirty = true;
        next.with_styles_applied()
    }

    /// The style level `ilvl` of the list of `para` belongs to, when the level
    /// it is on now belongs to ITS style, as those of the headings do. A
    /// heading may name its list itself, Word writes that too.
    pub(crate) fn style_of_level(&self, para: &Paragraph, ilvl: u8) -> Option<&str> {
        let ListItem { num_id, ilvl: now } = para.list_item?;
        let style = |ilvl| self.numbering.level_for(num_id, ilvl)?.style.as_deref();
        if style(now)? != para.style_id.as_deref()? {
            return None;
        }
        style(ilvl).filter(|id| self.styles.contains_key(*id))
    }

    /// Does the level of the paragraph at `path` belong to its style?
    pub(crate) fn has_level_of_its_style(&self, path: &BlockPath) -> bool {
        let para = self.paragraph_at_path(path);
        para.is_some_and(|p| {
            let now = p.list_item.map_or(0, |item| item.ilvl);
            self.style_of_level(p, now).is_some()
        })
    }

    /// The styles the levels of the list `from` belong to, in the list `to`
    /// from now on. `None` when there are none, or no paragraph is in the list
    /// because of its style: items that name it themselves take none along.
    pub(crate) fn with_styles_rebound(&self, from: u32, to: u32) -> Option<Self> {
        let mut by_style = false;
        self.for_each_paragraph_anywhere(&mut |p| {
            let own = p.direct_overrides.list_item.and_then(|own| own.num_id);
            by_style |= own.is_none() && p.list_item.is_some_and(|item| item.num_id == from);
        });
        if !by_style {
            return None;
        }
        let mut next = self.clone();
        let mut any = false;
        let levels = (0..=MAX_LEVEL).filter_map(|ilvl| self.numbering.level_for(from, ilvl));
        for id in levels.filter_map(|level| level.style.as_ref()) {
            let in_it = |own: &NumPr| own.num_id == Some(from);
            if self
                .styles
                .get(id)
                .is_some_and(|s| s.para.list_item.as_ref().is_some_and(in_it))
                && let Some(own) = next
                    .styles
                    .get_mut(id)
                    .and_then(|s| s.para.list_item.as_mut())
            {
                own.num_id = Some(to);
                any = true;
            }
        }
        next.styles_dirty |= any;
        any.then(|| next.with_styles_applied())
    }
}
