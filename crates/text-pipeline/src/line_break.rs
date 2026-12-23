//! Line break opportunities via `icu_segmenter::LineSegmenter`, and the
//! grapheme-cluster boundaries a forced (in-word) break may use.

use icu_segmenter::{GraphemeClusterSegmenter, LineSegmenter, LineSegmenterBorrowed};

thread_local! {
    /// The segmenter is built once and reused across every paragraph rather
    /// than reconstructed per call (Backlog #13 — incremental relayout). One
    /// segmenter handles any number of strings.
    static SEGMENTER: LineSegmenterBorrowed<'static> =
        LineSegmenter::new_auto(Default::default());
}

/// Returns the byte offsets where a line break is allowed.
///
/// The first offset is always 0 (start of string) and the last is `text.len()`
/// (end of string); per UAX #14, these are "line break opportunities" the
/// caller can use as break candidates.
pub fn break_opportunities(text: &str) -> Vec<usize> {
    SEGMENTER.with(|segmenter| segmenter.segment_str(text).collect())
}

/// Issue #703 — the extended grapheme-cluster boundaries of `text` (UAX
/// #29): never between a base letter and its combining marks (a haraka, a
/// shadda, an accent), inside a ZWJ sequence or a regional-indicator pair,
/// or before a variation selector. `0` and `text.len()` are included, in
/// ascending order, produced lazily (a caller may stop early). The only
/// positions a forced break inside an over-long word may take.
pub fn grapheme_boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    GraphemeClusterSegmenter::new().segment_str(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_boundaries_keep_marks_sequences_and_pairs_whole() {
        /* beh + fatha | meem + damma + shadda */
        let arabic = "\u{0628}\u{064E}\u{0645}\u{064F}\u{0651}";
        let all = |s: &str| grapheme_boundaries(s).collect::<Vec<_>>();
        assert_eq!(all(arabic), vec![0, 4, 10]);
        /* e + acute | a */
        assert_eq!(all("e\u{0301}a"), vec![0, 3, 4]);
        /* family ZWJ sequence | a flag */
        let zwj = "\u{1F468}\u{200D}\u{1F469}";
        let flag = "\u{1F1F8}\u{1F1E6}";
        let text = format!("{zwj}{flag}");
        assert_eq!(all(&text), vec![0, zwj.len(), text.len()]);
        assert_eq!(all(""), vec![0]);
    }
}
