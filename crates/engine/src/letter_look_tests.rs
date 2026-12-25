//! Issues #1208 / #912: the names of the lines under text, and how what is
//! drawn at letters folds.

use super::*;
use crate::GrabBag;

#[test]
fn every_kind_of_line_has_its_names_and_is_drawn() {
    for kind in UnderlineStyle::all() {
        assert_eq!(kind.kind().0, kind, "{kind:?} is in the table");
        assert_eq!(UnderlineStyle::from_token(kind.token()), kind);
        let (word, _) = kind.css_words();
        assert_eq!(UnderlineStyle::from_css_word(word), Some(kind));
        assert_eq!(UnderlineStyle::from_kul(kind.kind().2), kind);
        assert_eq!(kind.drawn().is_some(), kind.is_visible());
    }
    assert_eq!(UnderlineStyle::all().count(), 18);
    assert_eq!(UnderlineStyle::from_token("wiggle"), UnderlineStyle::Single);
    assert_eq!(UnderlineStyle::from_kul(0x05), UnderlineStyle::Single);
}

#[test]
fn a_mark_is_named_by_the_file_and_by_a_doc() {
    for (kcd, token) in ["none", "dot", "comma", "circle", "underDot"]
        .iter()
        .enumerate()
    {
        let mark = EmphasisMark::from_kcd(kcd as u8).unwrap();
        assert_eq!(mark.token(), *token);
        assert_eq!(EmphasisMark::from_token(token), Some(mark));
    }
    assert_eq!(EmphasisMark::from_kcd(5), None);
    assert_eq!(EmphasisMark::from_token("star"), None);
}

#[test]
fn a_colour_of_the_line_goes_with_its_theme() {
    let theme = |color: &str| {
        Some(Box::new(ThemeColorRef {
            color: color.into(),
            tint: None,
            shade: None,
        }))
    };
    let below = LetterLook {
        line_color: Some([1, 2, 3, 255]),
        line_color_theme: theme("accent1"),
        ..Default::default()
    };
    let red = LetterLook {
        line_color: Some([255, 0, 0, 255]),
        ..Default::default()
    };
    let out = below.clone().merged_with(red.clone());
    assert_eq!(
        (out.line_color, out.line_color_theme),
        (red.line_color, None)
    );
    let mark = LetterLook {
        emphasis: Some(EmphasisMark::Dot),
        ..Default::default()
    };
    let out = below.clone().merged_with(mark);
    assert_eq!(out.line_color_theme, below.line_color_theme);
    assert_eq!(out.beyond(&below).line_color, None);
}

#[test]
fn an_older_snapshot_finds_its_elements_in_the_bag() {
    let mut s = SpanStyle::default();
    for xml in [
        r#"<w:dstrike/>"#,
        r#"<w:outline w:val="0"/>"#,
        r#"<w:em w:val="underDot"/>"#,
        r#"<w:bdr w:val="double" w:sz="6" w:space="1" w:color="FF0000" w:shadow="1"/>"#,
        r#"<w:lang w:val="en-US"/>"#,
    ] {
        GrabBag::push_into(&mut s.grab_bag, xml.as_bytes().to_vec());
    }
    s.lift_letters();
    let l = &s.letters;
    assert_eq!((l.double_strike, l.outline), (Some(true), Some(false)));
    assert_eq!(l.emphasis, Some(EmphasisMark::UnderDot));
    let line = l.border.as_deref().unwrap();
    assert_eq!(
        (&line.style, line.size_eighth_pt),
        (&BorderStyle::Double, 6)
    );
    assert_eq!(
        (line.color, line.space_pt),
        (Some([255, 0, 0, 255]), Some(1))
    );
    assert!(line.shadow && !line.frame);
    let left = GrabBag::fragments_of(&s.grab_bag);
    assert_eq!(left, [br#"<w:lang w:val="en-US"/>"#.to_vec()]);
}

#[test]
fn one_line_through_text_takes_the_place_of_the_other() {
    let one = SpanStyle {
        strike: Some(true),
        ..Default::default()
    };
    assert_eq!(one.with_one_strike().letters.double_strike, Some(false));
    let mut two = SpanStyle::default();
    two.letters.double_strike = Some(true);
    assert_eq!(two.with_one_strike().strike, Some(false));
    let off = SpanStyle {
        strike: Some(false),
        ..Default::default()
    };
    assert_eq!(off.clone().with_one_strike(), off);
}
