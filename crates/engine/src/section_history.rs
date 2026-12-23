//! Issue #715 — where a section went when ONE history step swapped the
//! tree.
//!
//! Sections have no stable id: a section is the run of top-level blocks
//! its terminating `<w:sectPr>` closes ([`crate::Paragraph::section_end`],
//! or [`crate::DocumentTree::body_section`] for the last one), so a block
//! index into it shifts with every paragraph a body edit adds or removes
//! in front of it. A consumer that holds on to a section across an Undo /
//! Redo (the open header / footer story) re-addresses it through
//! [`section_after_history_step`] instead of re-reading its old block
//! index against the restored tree.

use crate::{Section, SectionProps};

/// The index in `after` of section `idx` of `before`, where `before` and
/// `after` are [`crate::DocumentTree::effective_sections`] of two trees
/// ONE history step apart. The step is matched as one splice of the
/// section list:
///
/// - the same section count → the same index: the step kept every break
///   (the block indices may have moved, the sections did not — a history
///   step never moves a break, clipboard fragments carry none);
/// - otherwise the longest common prefix and suffix of the two lists,
///   compared by their properties, bracket the spliced run: a section in
///   front of it keeps its index, one behind it keeps its distance from
///   the END, and one inside it maps onto the replacement run at the same
///   relative index (its last section when the run shrank). When the run
///   vanished (the step removed the section's own break) it maps onto the
///   section that now follows the run: the blocks of a section whose break
///   is gone belong to the section whose break now ends them.
///
/// Sections with equal properties are interchangeable for every consumer
/// (they resolve the same header / footer parts and the same geometry), so
/// matching by properties never picks a section that reads differently
/// from the one a block-exact diff would.
pub fn section_after_history_step(before: &[Section], after: &[Section], idx: usize) -> usize {
    let (n_before, n_after) = (before.len(), after.len());
    if n_before == 0 || n_after == 0 {
        return 0;
    }
    let idx = idx.min(n_before.saturating_sub(1));
    if n_before == n_after {
        return idx;
    }
    let same = |a: &Section, b: &Section| SectionProps::from(a) == SectionProps::from(b);
    let shorter = n_before.min(n_after);
    let prefix = (0..shorter)
        .take_while(|&i| same(&before[i], &after[i]))
        .count();
    let suffix = (0..shorter - prefix)
        .take_while(|&i| same(&before[n_before - 1 - i], &after[n_after - 1 - i]))
        .count();
    if idx < prefix {
        return idx;
    }
    if idx >= n_before - suffix {
        /* `idx >= n_before - suffix >= n_before - n_after + prefix`, so
        the subtraction cannot underflow. */
        return idx + n_after - n_before;
    }
    let replacement = n_after - suffix - prefix;
    if replacement == 0 {
        return prefix.min(n_after - 1);
    }
    prefix + (idx - prefix).min(replacement - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HeaderFooterRefs, SectionType};

    fn section(tag: &str) -> Section {
        Section {
            header_refs: HeaderFooterRefs {
                default: Some(tag.into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn list(tags: &[&str]) -> Vec<Section> {
        tags.iter().map(|t| section(t)).collect()
    }

    #[test]
    fn an_unchanged_count_keeps_the_index() {
        /* A body edit (merge / split / text) or a property change (relink
        undo): every break survives, the index is the identity. */
        let before = list(&["a", "b", "c"]);
        let mut after = list(&["a", "b", "c"]);
        after[1].title_pg = true;
        for i in 0..3 {
            assert_eq!(section_after_history_step(&before, &after, i), i);
        }
    }

    #[test]
    fn a_break_removed_in_front_keeps_the_distance_from_the_end() {
        /* Undo of a section break inserted in the FIRST section: [a, a', b]
        → [a, b]; the user's `b` was index 2, is now 1. */
        let mut split = section("a");
        split.section_type = SectionType::Continuous;
        split.header_refs = HeaderFooterRefs::default();
        let before = vec![section("a"), split, section("b")];
        let after = list(&["a", "b"]);
        assert_eq!(section_after_history_step(&before, &after, 2), 1);
        assert_eq!(section_after_history_step(&before, &after, 0), 0);
        /* …and the redo maps back. */
        assert_eq!(section_after_history_step(&after, &before, 1), 2);
        assert_eq!(section_after_history_step(&after, &before, 0), 0);
    }

    #[test]
    fn a_break_added_behind_keeps_the_index() {
        let before = list(&["a", "b"]);
        let after = list(&["a", "b", "x"]);
        assert_eq!(section_after_history_step(&before, &after, 0), 0);
        assert_eq!(section_after_history_step(&before, &after, 1), 1);
    }

    #[test]
    fn a_removed_section_maps_onto_the_section_that_now_ends_its_blocks() {
        /* [a, gone, c] → [a, c]: the blocks of `gone` joined `c`. */
        let before = list(&["a", "gone", "c"]);
        let after = list(&["a", "c"]);
        assert_eq!(section_after_history_step(&before, &after, 1), 1);
        /* The removed section was the last one: its blocks now end with
        the new last section. */
        let before = list(&["a", "gone"]);
        let after = list(&["a2"]);
        assert_eq!(section_after_history_step(&before, &after, 1), 0);
        assert_eq!(section_after_history_step(&before, &after, 0), 0);
    }

    #[test]
    fn a_replaced_run_maps_by_relative_index() {
        let before = list(&["a", "x", "y", "z", "e"]);
        let after = list(&["a", "p", "q", "e"]);
        assert_eq!(section_after_history_step(&before, &after, 1), 1);
        assert_eq!(section_after_history_step(&before, &after, 2), 2);
        assert_eq!(section_after_history_step(&before, &after, 3), 2);
        assert_eq!(section_after_history_step(&before, &after, 4), 3);
    }

    #[test]
    fn identical_neighbours_stay_in_range() {
        /* Every section reads the same: any answer is equivalent, but it
        must be a real index. */
        let before = list(&["a", "a", "a"]);
        let after = list(&["a", "a"]);
        for i in 0..3 {
            assert!(section_after_history_step(&before, &after, i) < 2);
        }
        let after = list(&["a", "a", "a", "a"]);
        for i in 0..3 {
            assert!(section_after_history_step(&before, &after, i) < 4);
        }
        assert_eq!(section_after_history_step(&before, &[], 2), 0);
        assert_eq!(section_after_history_step(&[], &before, 5), 0);
    }
}
