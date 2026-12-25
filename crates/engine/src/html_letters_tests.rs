//! Issues #1208 / #912: what is drawn at letters goes to the clipboard and
//! comes back.

use super::*;
use crate::html_run::RunLook;
use crate::html_run::{WrittenRun, push_run};
use crate::{BorderStroke, html_css::declarations};

fn written(look: &SpanStyle) -> String {
    let mut out = String::new();
    let run = WrittenRun {
        look,
        own: None,
        page: false,
        theme: None,
        clears: &[],
    };
    push_run("word", (0, 4), run, &mut out);
    out
}

/// The look at the text of `html`, elements in elements.
fn read_back(html: &str) -> SpanStyle {
    let mut look = RunLook::default();
    for tag in html.split('<').skip(1).take_while(|t| !t.starts_with('/')) {
        let body = tag.split('>').next().unwrap();
        let name = body.split(' ').next().unwrap();
        let css = crate::html::extract_attr(body, "style").unwrap_or_default();
        assert_eq!(
            declarations(&css).count(),
            css.matches(';').count(),
            "{css}"
        );
        look.enter(name, body, &css, false);
    }
    look.style
}

fn with(set: impl FnOnce(&mut SpanStyle)) -> SpanStyle {
    let mut s = SpanStyle::default();
    set(&mut s);
    s
}

#[test]
fn every_look_of_letters_comes_back() {
    let mut looks: Vec<SpanStyle> = UnderlineStyle::all()
        .map(|line| with(|s| s.underline = Some(line)))
        .collect();
    looks.push(with(|s| {
        s.underline = Some(UnderlineStyle::Wavy);
        s.letters.line_color = Some([255, 0, 0, 255]);
    }));
    looks.push(with(|s| {
        s.underline = Some(UnderlineStyle::Single);
        s.letters.line_color = Some([0, 0, 255, 255]);
    }));
    looks.push(with(|s| s.letters.double_strike = Some(true)));
    looks.push(with(|s| {
        s.underline = Some(UnderlineStyle::Single);
        s.letters.double_strike = Some(true);
    }));
    looks.push(with(|s| {
        s.underline = Some(UnderlineStyle::Double);
        s.strike = Some(true);
    }));
    for (style, size) in [("single", 4), ("double", 6), ("dotted", 12)] {
        looks.push(with(|s| {
            s.letters.border = Some(Box::new(BorderStroke {
                style: BorderStyle::from_token(style),
                size_eighth_pt: size,
                color: Some([0, 128, 0, 255]),
                ..Default::default()
            }));
        }));
    }
    for mark in ["dot", "comma", "circle", "underDot"] {
        looks.push(with(|s| {
            s.letters.emphasis = EmphasisMark::from_token(mark)
        }));
    }
    looks.push(with(|s| {
        s.letters.outline = Some(true);
        s.letters.shadow = Some(true);
    }));
    for (half, kinds) in [
        (28, Ligatures::HISTORICAL),
        (29, Ligatures::USUAL),
        (2, Ligatures::ALL),
        (3276, Ligatures::USUAL.with(Ligatures::DISCRETIONAL, true)),
        (0, Ligatures::NONE),
    ] {
        looks.push(with(|s| {
            s.typography.kern_from_half_pt = Some(half);
            s.typography.ligatures = Some(kinds);
        }));
    }
    looks.push(with(|s| s.typography.kern_from_half_pt = Some(24)));
    looks.push(with(|s| s.letters.emboss = Some(true)));
    looks.push(with(|s| s.letters.imprint = Some(true)));
    for look in looks {
        let html = written(&look);
        assert_eq!(read_back(&html), look, "{html}");
    }
}

/// Issue #1485 — in the names Word has for them, and from its own copies.
#[test]
fn the_kerning_and_the_ligatures_are_said_as_word_says_them() {
    let look = with(|s| {
        s.typography.kern_from_half_pt = Some(28);
        s.typography.ligatures = Some(Ligatures::USUAL);
    });
    let html = written(&look);
    assert!(html.contains("mso-font-kerning:14pt;"), "{html}");
    let ligatures = "mso-ligatures:standardcontextual;";
    assert!(html.contains(ligatures), "{html}");
    assert_eq!(written(&SpanStyle::default()), "word");

    let word = "<span style='mso-font-kerning:14.0pt;mso-ligatures:standardcontextual;'>";
    assert_eq!(read_back(word), look);
    for nonsense in [
        "mso-font-kerning:1639pt;",
        "mso-font-kerning:-14pt;",
        "mso-font-kerning:auto;",
        "mso-ligatures:fancy;",
        "mso-ligatures:nonstandard;",
        "mso-ligatures:;",
    ] {
        let html = format!("<span style='{nonsense}'>");
        assert_eq!(read_back(&html), SpanStyle::default(), "{nonsense}");
    }
}

/// "Off" says something where the place has it on, and nothing else.
#[test]
fn text_without_kerning_stays_so_only_where_the_place_has_it() {
    let html = "<p>a <span style='mso-font-kerning:0pt;mso-ligatures:none'>b</span></p>";
    let pasted = |of: Typography| {
        let mut doc = crate::DocumentTree::from_text("");
        doc.style_run_defaults.typography = of;
        let mut target = crate::html::HtmlTarget::new(&doc);
        let blocks = crate::html::from_html_blocks_into(html, &mut target);
        let p = blocks[0].as_paragraph().expect("text");
        p.spans.iter().map(|run| run.style.typography).next()
    };
    assert_eq!(pasted(Typography::OF_SILENCE), None);
    let on = Typography {
        kern_from_half_pt: Some(2),
        ligatures: Some(Ligatures::USUAL),
        ..Typography::default()
    };
    for place in [on, Typography::default()] {
        assert_eq!(pasted(place), Some(Typography::OF_SILENCE));
    }
}

#[test]
fn a_page_of_the_web_says_the_same_in_its_own_words() {
    let css = |css: &str| {
        let mut look = RunLook::default();
        look.enter("span", "span", css, false);
        look.style
    };
    let s = css("text-decoration: underline wavy red");
    assert_eq!(s.underline, Some(UnderlineStyle::Wavy));
    assert_eq!(s.letters.line_color, Some([255, 0, 0, 255]));
    let s = css("text-decoration: line-through; text-decoration-style: double");
    assert_eq!((s.strike, s.letters.double_strike), (None, Some(true)));
    let s = css("border: 1px solid #ff0000");
    assert_eq!(s.letters.border.unwrap().color, Some([255, 0, 0, 255]));
    let s = css("border: 0px none rgb(0, 0, 0)");
    assert_eq!(s.letters, LetterLook::default());
    let s = css("text-emphasis: filled dot; text-emphasis-position: under right");
    assert_eq!(s.letters.emphasis, Some(EmphasisMark::UnderDot));
}

#[test]
fn a_style_of_letters_keeps_what_the_text_says_itself() {
    let words: Vec<_> = OWN_WORDS
        .iter()
        .flat_map(|(on, off, _)| [*on, *off])
        .collect();
    let mut look = LetterLook {
        line_color: Some([1, 2, 3, 255]),
        double_strike: Some(true),
        emphasis: Some(EmphasisMark::Dot),
        outline: Some(true),
        shadow: Some(true),
        emboss: Some(true),
        imprint: Some(true),
        ..Default::default()
    };
    look.border = Some(Box::default());
    for word in words.into_iter().filter(|w| !w.is_empty()) {
        let mut own = LetterLook::default();
        assert!(own_word(word, &look, &mut own), "{word}");
        assert!(!own.is_unset(), "{word}");
    }
    assert!(!own_word("bold", &look, &mut LetterLook::default()));
}
