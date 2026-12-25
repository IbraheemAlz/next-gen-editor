use super::*;
use crate::{MarkerRole, SourceMarker, SourceMarkup};

/// The bytes in front of a word: what `rubyPr` and `rt` hold is given.
fn opener(look: &str, rt: &str) -> Vec<u8> {
    format!(
        "<w:r w:rsidR=\"00A0\"><w:rPr><w:rFonts w:hint=\"eastAsia\"/></w:rPr><w:ruby>\
         <w:rubyPr>{look}</w:rubyPr><w:rt>{rt}</w:rt><w:rubyBase>"
    )
    .into_bytes()
}

fn small(text: &str) -> String {
    format!("<w:r><w:rPr><w:sz w:val=\"10\"/></w:rPr><w:t>{text}</w:t></w:r>")
}

fn read(look: &str, rt: &str) -> PhoneticGuide {
    PhoneticGuide::read(&opener(look, rt)).expect("a guide")
}

#[test]
fn a_guide_says_its_text_and_how_it_stands() {
    let look = "<w:rubyAlign w:val=\"distributeSpace\"/><w:hps w:val=\"10\"/>\
                <w:hpsRaise w:val=\"18\"/><w:hpsBaseText w:val=\"21\"/><w:lid w:val=\"ja-JP\"/>";
    let guide = read(look, &small("とう"));
    assert_eq!(guide.text(), "とう");
    assert_eq!(guide.runs[0].rpr, b"<w:rPr><w:sz w:val=\"10\"/></w:rPr>");
    assert_eq!(guide.align, GuideAlign::DistributeSpace);
    assert_eq!(guide.size_pt, Some(5.0));
    assert_eq!(guide.raise_pt, Some(9.0));
    assert_eq!(guide.base_pt, Some(10.5));
    assert_eq!(guide.lang.as_deref(), Some("ja-JP"));
}

#[test]
fn every_alignment_is_read_by_its_name() {
    for (name, align) in GuideAlign::NAMES {
        let look = format!("<w:rubyAlign w:val=\"{name}\"/>");
        assert_eq!(read(&look, "").align, align);
        assert_eq!(align.name(), name);
    }
    assert_eq!(
        read("<w:rubyAlign w:val=\"up\"/>", "").align,
        GuideAlign::Center
    );
    assert_eq!(read("", "").align, GuideAlign::Center);
}

#[test]
fn measures_carry_units_and_nonsense_is_no_measure() {
    let size = |v: &str| read(&format!("<w:hps w:val=\"{v}\"/>"), "").size_pt;
    let raise = |v: &str| read(&format!("<w:hpsRaise w:val=\"{v}\"/>"), "").raise_pt;
    assert_eq!(size("6pt"), Some(6.0));
    assert_eq!(size(" 11 "), Some(5.5));
    assert_eq!(size("1in"), Some(72.0));
    assert_eq!(raise("0"), Some(0.0));
    for none in ["0", "-4", "NaN", "inf", "", "6em", "1e9", "x"] {
        assert_eq!(size(none), None, "{none}");
    }
    for none in ["-4", "NaN", "inf", ""] {
        assert_eq!(raise(none), None, "{none}");
    }
    assert_eq!(size("999999999"), Some(MAX_FONT_SIZE_PT));
    assert_eq!(raise("99999999999"), Some(MAX_FONT_SIZE_PT));
}

/// The runs in the order they stand in, each with its look; what a change
/// takes away is not shown, what one puts in is.
#[test]
fn the_small_text_is_that_of_its_runs() {
    let rt = format!(
        "{}<w:r><w:t xml:space=\"preserve\"> b&amp;c</w:t><w:tab/><w:noBreakHyphen/></w:r>\
         <w:del w:id=\"1\"><w:r><w:delText>gone</w:delText></w:r><w:r><w:t>gone</w:t></w:r></w:del>\
         <w:ins w:id=\"2\">{}</w:ins><w:bookmarkStart w:id=\"3\" w:name=\"x\"/>\
         <w:r><w:rPr><w:rPrChange><w:rPr><w:t>no</w:t></w:rPr></w:rPrChange></w:rPr></w:r>",
        small("a"),
        small("in"),
    );
    let guide = read("", &rt);
    assert_eq!(guide.text(), "a b&c \u{2011}in");
    assert_eq!(guide.runs.len(), 3);
    assert!(guide.runs[1].rpr.is_empty());
    assert_eq!(guide.runs[2].rpr, guide.runs[0].rpr);
}

/// The word and its small text struck out together.
#[test]
fn the_small_text_of_a_deleted_word_is_read() {
    let rt = "<w:r><w:delText xml:space=\"preserve\">up </w:delText></w:r>";
    assert_eq!(read("", rt).text(), "up ");
}

/// What the small text, one line of letters, has no place for.
#[test]
fn a_small_text_is_one_line() {
    let guide = read("", &small("a\nb\u{2028}c\u{FFFC}d\u{1}e"));
    assert_eq!(guide.text(), "a b c d e");
}

#[test]
fn a_small_text_without_end_is_cut() {
    let guide = read("", &small(&"ل".repeat(100_000)));
    assert_eq!(guide.text().chars().count(), MOST_GUIDE_CHARS);
    /* So many runs, and elements inside each other, are read in one pass. */
    let guide = read("", &small("a").repeat(100_000));
    assert_eq!(guide.text().len(), MOST_GUIDE_CHARS);
    let deep = "<w:smartTag>".repeat(100_000);
    assert_eq!(read("", &format!("{deep}{}", small("a"))).text(), "a");
}

/// Bytes that end anywhere are read as far as they go.
#[test]
fn a_guide_that_is_cut_off_is_read_without_harm() {
    let whole = opener("<w:hps w:val=\"10\"/>", &small("ab"));
    for end in 0..whole.len() {
        let _ = PhoneticGuide::read(&whole[..end]);
    }
    assert_eq!(PhoneticGuide::read(b"<w:sdt><w:ruby/>"), None);
    assert_eq!(PhoneticGuide::read(b"<w:r><w:t>x</w:t></w:r>"), None);
    assert_eq!(PhoneticGuide::read(b"<w:rubyBase>"), None);
}

/// `text` with a guide over each of `words`, the id of its wrapper with it.
fn guided(text: &str, words: &[(u32, u32)]) -> Paragraph {
    let mut ends: Vec<(u32, bool, SourceMarker)> = Vec::new();
    for (k, &(start, end)) in words.iter().enumerate() {
        let id = k as u32;
        let open = MarkerRole::Open {
            id,
            close_xml: CLOSE.to_vec(),
        };
        for (at, role, xml) in [
            (start, open, opener("", &small(&format!("s{k}")))),
            (end, MarkerRole::Close { id }, CLOSE.to_vec()),
        ] {
            let opens = matches!(role, MarkerRole::Open { .. });
            let mk = SourceMarker {
                at,
                xml,
                role,
                ..SourceMarker::default()
            };
            ends.push((at, opens, mk));
        }
    }
    ends.sort_by_key(|(at, opens, _)| (*at, *opens));
    Paragraph {
        text: text.into(),
        source_markup: Some(Box::new(SourceMarkup {
            markers: ends.into_iter().map(|(_, _, mk)| mk).collect(),
            text_len: text.len() as u32,
            ..SourceMarkup::default()
        })),
        ..Paragraph::default()
    }
}

#[test]
fn a_paragraph_knows_its_guided_words() {
    let p = guided("one two six", &[(4, 7), (8, 11), (0, 3)]);
    let words: Vec<_> = p
        .guided_words()
        .into_iter()
        .map(|(word, xml)| (word, PhoneticGuide::read(xml).expect("a guide").text()))
        .collect();
    let expected = [(0..3, "s2"), (4..7, "s0"), (8..11, "s1")];
    assert_eq!(words, expected.map(|(w, t)| (w, t.to_string())));
    assert!(Paragraph::default().guided_words().is_empty());
}

#[test]
fn a_guide_in_the_word_of_another_is_none_and_so_is_one_without_a_word() {
    let p = guided("one two six", &[(0, 7), (4, 7), (8, 8)]);
    let words: Vec<_> = p.guided_words().into_iter().map(|(w, _)| w).collect();
    assert!(matches!(&words[..], [only] if *only == (0..7)), "{words:?}");
}

#[test]
fn offsets_that_are_stale_say_nothing() {
    let mut p = guided("one two", &[(0, 3)]);
    assert_eq!(p.guided_words().len(), 1);
    p.text.push('x');
    assert!(p.guided_words().is_empty());
}

/// What is written for a guide is what is read from it, in the sizes Word gives
/// a guide.
#[test]
fn a_new_guide_says_everything_the_schema_asks_for() {
    let guide = PhoneticGuide::over("a<b & c", 12.0);
    let bytes = guide.open_xml();
    assert_eq!(
        String::from_utf8(bytes.clone()).expect("text"),
        "<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"12\"/>\
         <w:hpsRaise w:val=\"22\"/><w:hpsBaseText w:val=\"24\"/><w:lid w:val=\"en-US\"/>\
         </w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val=\"12\"/><w:szCs w:val=\"12\"/></w:rPr>\
         <w:t xml:space=\"preserve\">a&lt;b &amp; c</w:t></w:r></w:rt><w:rubyBase>"
    );
    let read = PhoneticGuide::read(&bytes).expect("a guide");
    assert_eq!(read.text(), "a<b & c");
    assert_eq!((read.size_pt, read.raise_pt), (Some(6.0), Some(11.0)));
    assert_eq!(read.open_xml(), bytes, "and again");
    /* Word: 10.5 -> 5 and 9; 11 -> 5.5 and 10. */
    let sizes = |pt| {
        let guide = PhoneticGuide::over("", pt);
        (guide.size_pt, guide.raise_pt, guide.base_pt)
    };
    assert_eq!(sizes(10.5), (Some(5.0), Some(9.0), Some(10.5)));
    assert_eq!(sizes(11.0), (Some(5.5), Some(10.0), Some(11.0)));
    assert_eq!(sizes(0.0).1, Some(0.0));
    for (small, lang) in [
        ("\u{304B}\u{3093}", "ja-JP"),
        ("\u{3105}", "zh-TW"),
        ("\u{D55C}", "ko-KR"),
        ("\u{0643}\u{062A}", "ar-SA"),
        ("k\u{101}n", "en-US"),
    ] {
        let guide = PhoneticGuide::over(small, 12.0);
        assert_eq!(guide.lang.as_deref(), Some(lang));
    }
}

/// Nothing a small text holds ends its element or its line.
#[test]
fn a_new_guide_is_one_line_of_text_a_file_can_hold() {
    let guide = PhoneticGuide::over("a\n\u{0}b\u{FFFE}\u{2028}c\"'\u{FFFC}", 12.0);
    let text = guide.text();
    assert!(
        !text.chars().any(|c| breaks_a_line(c) || c == '\u{FFFE}'),
        "{text:?}"
    );
    let read = PhoneticGuide::read(&guide.open_xml()).expect("a guide");
    assert_eq!(read.text(), text);
    let long = PhoneticGuide::over(&"x".repeat(5_000), 12.0);
    assert_eq!(long.text().len(), MOST_GUIDE_CHARS);
    let hostile = PhoneticGuide {
        lang: Some("\"/><w:x".into()),
        size_pt: Some(f32::INFINITY),
        raise_pt: Some(f32::NAN),
        ..guide
    };
    let read = PhoneticGuide::read(&hostile.open_xml()).expect("a guide");
    assert_eq!(read.lang.as_deref(), Some("\"/><w:x"));
    assert_eq!(read.text(), text);
}
