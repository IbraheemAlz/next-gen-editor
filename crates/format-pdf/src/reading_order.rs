//! Issue #1321 — what a marked sequence of a tagged file says, in the order it
//! is read.
//!
//! The codes of a page stand in the file as they are painted, from left to
//! right: a right-to-left line stands there from its end, letter by letter. A
//! reader of the PAGE turns such a line round itself (issue #797) and needs it
//! that way: another order inside a line, or a mark in it, costs Firefox every
//! space between the words and Chrome the vowel signs. A reader of the
//! STRUCTURE TREE (a screen reader in Acrobat, a converter) takes the codes of a
//! sequence as they stand (ISO 32000-1 §14.8.2.3), so the tree has to say it:
//! where the text is painted in another order than it is read, the element has
//! it as its `/ActualText` (§14.9.4). No content stream changes for it.

/// The text of the open marked sequence, cluster by cluster as it is painted.
#[derive(Default)]
pub(crate) struct Painted {
    text: String,
    /// For each cluster where it is read, and where its text ends.
    clusters: Vec<([u32; 2], usize)>,
    /// A cluster's own codes stand from its end.
    split: bool,
}

/// The text of a marked sequence in the order it is read.
#[derive(Default)]
pub(crate) struct Reading {
    pub(crate) text: String,
    /// It is painted in another order.
    pub(crate) turned: bool,
}

/// A tab, a break of a line, a column or a page.
pub(crate) fn reads_as_space(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

impl Painted {
    /// A cluster that says `text` was painted. `at` is its place in the
    /// source, then in the text its run shows instead (a field's value); `split`
    /// that its own codes stand from its end. A tab or a break reads as a
    /// space, a soft hyphen or the place of an object as nothing.
    pub(crate) fn add(&mut self, at: [u32; 2], text: &str, split: bool) {
        let from = self.text.len();
        self.text.extend(text.chars().filter_map(|c| match c {
            '\u{AD}' | '\u{FFFC}' => None,
            c => Some(if reads_as_space(c) { ' ' } else { c }),
        }));
        if self.text.len() > from {
            self.clusters.push((at, self.text.len()));
            self.split |= split;
        }
    }

    /// The sequence is done: its text in the order it is read, and nothing is
    /// left for the next one.
    pub(crate) fn take(&mut self) -> Reading {
        let painted = std::mem::take(&mut self.text);
        let clusters = std::mem::take(&mut self.clusters);
        let split = std::mem::take(&mut self.split);
        if clusters.is_sorted_by_key(|(at, _)| *at) {
            return Reading {
                text: painted,
                turned: split,
            };
        }
        let mut from = 0;
        let mut pieces: Vec<([u32; 2], &str)> = clusters
            .iter()
            .map(|&(at, to)| (at, &painted[std::mem::replace(&mut from, to)..to]))
            .collect();
        engine::sort::by_key(&mut pieces, |(at, _)| *at);
        let text: String = pieces.iter().map(|(_, piece)| *piece).collect();
        Reading {
            turned: split || text != painted,
            text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(clusters: &[(u32, &str)]) -> (String, bool) {
        let mut painted = Painted::default();
        for &(at, text) in clusters {
            painted.add([at, at], text, false);
        }
        let Reading { text, turned } = painted.take();
        (text, turned)
    }

    #[test]
    fn a_right_to_left_line_is_read_from_its_beginning() {
        /* «في 25 يوم», painted from its end. */
        let line = [
            (11, "م"),
            (9, "و"),
            (7, "ي"),
            (6, " "),
            (4, "2"),
            (5, "5"),
            (3, " "),
            (2, "ي"),
            (0, "ف"),
        ];
        assert_eq!(read(&line), ("في 25 يوم".into(), true));
    }

    #[test]
    fn what_is_painted_as_it_is_read_is_not_turned() {
        assert_eq!(
            read(&[(0, "a"), (1, "b\t"), (3, "c")]),
            ("ab c".into(), false)
        );
        assert_eq!(read(&[]), (String::new(), false));
        /* The same letters whichever way. */
        assert_eq!(read(&[(1, "."), (0, ".")]), ("..".into(), false));
    }

    /// The characters of a field's value share the few places the document has
    /// for them: their places in the value count.
    #[test]
    fn a_field_is_read_from_the_beginning_of_its_value() {
        let mut painted = Painted::default();
        for (in_value, letter) in [(4, "ج"), (2, "ب"), (0, "أ")] {
            painted.add([7, in_value], letter, false);
        }
        painted.add([3, 3], "و", false);
        assert_eq!(painted.take().text, "وأبج");
        assert_eq!(painted.take().text, "", "nothing is left over");
    }

    /// One letter with its vowel sign, or the two of لا, in several codes.
    #[test]
    fn a_cluster_of_several_codes_is_turned_by_itself() {
        let mut painted = Painted::default();
        painted.add([0, 0], "لا", true);
        let Reading { text, turned } = painted.take();
        assert_eq!((text.as_str(), turned), ("لا", true));
        assert!(!painted.take().turned);
    }
}
