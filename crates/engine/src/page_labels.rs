//! The page each part of the text is on, as its number shows there: what a
//! `PAGEREF` field and a table of contents print. The layout fills it in,
//! page by page.

use std::collections::HashMap;

use crate::{BlockPath, LogicalPos};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageLabels {
    /// Per paragraph, the byte each of its parts starts at with its page.
    parts: HashMap<BlockPath, Vec<(u32, String)>>,
}

impl PageLabels {
    /// From the byte `from` on, the paragraph at `path` stands on the page
    /// `label`. What is shown again (a repeated table header) stays on the
    /// first page it was on.
    pub fn add(&mut self, path: &BlockPath, from: u32, label: &str) {
        let parts = self.parts.entry(path.clone()).or_default();
        if parts.last().is_none_or(|(start, _)| *start < from) {
            parts.push((from, label.to_owned()));
        }
    }

    /// The page the character behind `at` is on.
    pub fn at(&self, at: &LogicalPos) -> Option<&str> {
        let parts = self.parts.get(&at.path)?;
        let part = parts.iter().rev().find(|(from, _)| *from <= at.offset);
        part.or(parts.first()).map(|(_, label)| label.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_on_the_page_its_part_of_the_paragraph_is_on() {
        let path = BlockPath::top(3);
        let mut labels = PageLabels::default();
        labels.add(&path, 0, "ii");
        labels.add(&path, 40, "iii");
        /* A header row that is repeated. */
        labels.add(&path, 0, "iv");
        for (offset, page) in [(0, "ii"), (39, "ii"), (40, "iii"), (900, "iii")] {
            let at = LogicalPos::new(path.clone(), offset);
            assert_eq!(labels.at(&at), Some(page), "{offset}");
        }
        assert_eq!(labels.at(&LogicalPos::new(BlockPath::top(4), 0)), None);
    }
}
