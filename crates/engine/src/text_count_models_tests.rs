//! The word counter links the language models only, not the 2.0 MB Chinese /
//! Japanese dictionary: its answer for every script it asks about is the
//! answer of the segmenter that has both.

use super::*;
use icu_segmenter::WordSegmenter;
use icu_segmenter::options::WordBreakInvariantOptions;

fn with_every_dictionary(text: &str) -> u32 {
    WordSegmenter::new_auto(WordBreakInvariantOptions::default())
        .segment_str(text)
        .iter_with_word_type()
        .filter(|(_, ty)| ty.is_word_like())
        .count() as u32
}

#[test]
fn unspaced_scripts_count_as_with_every_dictionary() {
    for (text, at_least) in [
        ("สวัสดีชาวโลกทุกสองสัปดาห์", 4),
        ("ພາສາລາວເປັນພາສາທີ່ມີວັນນະຍຸດ", 4),
        ("မြန်မာဘာသာစကားသည်ရုံးသုံးဘာသာစကားဖြစ်သည်", 4),
        ("ភាសាខ្មែរគឺជាភាសាផ្លូវការ", 3),
        ("ก", 1),
        ("๑๒๓", 1),
    ] {
        assert!(text.chars().all(is_unspaced_script), "{text}");
        assert_eq!(
            dictionary_words(text),
            with_every_dictionary(text),
            "{text}"
        );
        assert!(dictionary_words(text) >= at_least, "{text}");
    }
}

/// What the dictionary would be for never reaches it: a word each.
#[test]
fn ideographs_and_kana_count_one_each_without_a_dictionary() {
    let count = |text: &str| crate::DocumentTree::from_text(text).word_count();
    assert_eq!(count("世界"), 2);
    assert_eq!(count("こんにちは世界"), 7);
    assert_eq!(count("สวัสดี世界"), 3);
}
