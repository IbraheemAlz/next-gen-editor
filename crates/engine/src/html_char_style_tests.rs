//! Issue #1284 — text in a character style that is copied and pasted has the
//! same formatting of its own again, whatever kind it is, and nothing of what
//! its style gives it.

use crate::char_advanced::CharAdvanced;
use crate::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html};
use crate::text_ground::{AUTOMATIC, NO_COLOR};
use crate::{
    Block, CharacterStyle, DocumentTree, FontFamily, Ligatures, Paragraph, SpanStyle, StyleRun,
    Typography, UnderlineStyle, VertAlign,
};

/// A document with the character style "Loud", which gives `given`.
fn with_style(given: SpanStyle) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    let style = CharacterStyle {
        id: "Loud".into(),
        name: "Loud".into(),
        run: given,
        ..CharacterStyle::default()
    };
    doc.char_styles.insert(style.id.clone(), style);
    doc
}

/// `own` of `text` in the style, copied and pasted in `doc`.
fn pasted(doc: &DocumentTree, text: &str, own: &SpanStyle) -> SpanStyle {
    let p = Paragraph {
        text: text.into(),
        spans: std::iter::once(StyleRun {
            start: 0,
            end: text.len() as u32,
            style: own.clone(),
        })
        .collect(),
        ..Paragraph::default()
    };
    let html = to_clipboard_html(&[Block::Paragraph(p)], doc).html;
    let back = from_html_blocks_into(&html, &mut HtmlTarget::new(doc));
    let p = back[0].as_paragraph().expect("text");
    assert_eq!((back.len(), p.text.as_str()), (1, text), "{html}");
    assert_eq!(p.spans.len(), 1, "{html}");
    p.spans[0].style.clone()
}

fn loud() -> SpanStyle {
    SpanStyle {
        char_style: Some("Loud".into()),
        ..SpanStyle::default()
    }
}

fn typography((kern_from_half_pt, ligatures): (Option<u16>, Option<Ligatures>)) -> SpanStyle {
    SpanStyle {
        typography: Typography {
            kern_from_half_pt,
            ligatures,
            ..Typography::default()
        },
        ..loud()
    }
}

/// Every kind of formatting the markup has a word for, switched on.
fn on() -> Vec<SpanStyle> {
    let family = FontFamily::from_display_name;
    let advanced = |advanced| SpanStyle { advanced, ..loud() };
    let mut out = vec![
        SpanStyle {
            color: Some([192, 0, 0, 255]),
            ..loud()
        },
        SpanStyle {
            bg_color: Some([10, 20, 30, 255]),
            ..loud()
        },
        SpanStyle {
            highlight: Some([255, 255, 0, 255]),
            ..loud()
        },
        SpanStyle {
            font_family: family("Cambria"),
            ..loud()
        },
        SpanStyle {
            font_family_cs: family("Traditional Arabic"),
            ..loud()
        },
        SpanStyle {
            font_size: Some(11.5),
            ..loud()
        },
        SpanStyle {
            font_size_cs: Some(16.0),
            ..loud()
        },
        SpanStyle {
            bold: Some(true),
            ..loud()
        },
        SpanStyle {
            bold_cs: Some(true),
            ..loud()
        },
        SpanStyle {
            italic: Some(true),
            ..loud()
        },
        SpanStyle {
            italic_cs: Some(true),
            ..loud()
        },
        SpanStyle {
            underline: Some(UnderlineStyle::Wavy),
            ..loud()
        },
        SpanStyle {
            strike: Some(true),
            ..loud()
        },
        SpanStyle {
            caps: Some(true),
            ..loud()
        },
        SpanStyle {
            small_caps: Some(true),
            ..loud()
        },
        SpanStyle {
            vanish: Some(true),
            ..loud()
        },
        advanced(CharAdvanced {
            spacing_twips: Some(40),
            ..CharAdvanced::default()
        }),
        advanced(CharAdvanced {
            scale_pct: Some(150),
            ..CharAdvanced::default()
        }),
        advanced(CharAdvanced {
            position_half_pt: Some(-6),
            ..CharAdvanced::default()
        }),
    ];
    out.extend([(Some(28), None), (None, Some(Ligatures::ALL))].map(typography));
    out.extend(
        [VertAlign::Superscript, VertAlign::Subscript].map(|to| SpanStyle {
            vert_align: Some(to),
            ..loud()
        }),
    );
    out
}

#[test]
fn text_in_a_character_style_keeps_each_formatting_of_its_own() {
    let doc = with_style(SpanStyle {
        underline: Some(UnderlineStyle::Single),
        ..SpanStyle::default()
    });
    for text in ["Latin text", "\u{646}\u{635}"] {
        for own in on() {
            assert_eq!(pasted(&doc, text, &own), own, "{text}");
        }
        /* All of it at once; of two colours behind text the one that shows
        goes along, as for any other text. */
        let all = SpanStyle {
            bg_color: None,
            ..on().into_iter().fold(loud(), SpanStyle::merged_with)
        };
        assert_eq!(pasted(&doc, text, &all), all, "{text}");
    }
}

/// What a style switches on and the text switches off again stays off.
#[test]
fn what_the_text_takes_back_of_its_style_stays_back() {
    let given = on()
        .into_iter()
        .fold(SpanStyle::default(), SpanStyle::merged_with);
    let given = SpanStyle {
        char_style: None,
        bg_color: None,
        ..given
    };
    let doc = with_style(given);
    let none = CharAdvanced::default;
    let off = [
        SpanStyle {
            color: Some(AUTOMATIC),
            ..loud()
        },
        SpanStyle {
            highlight: Some(NO_COLOR),
            bg_color: Some(NO_COLOR),
            ..loud()
        },
        SpanStyle {
            bold: Some(false),
            ..loud()
        },
        SpanStyle {
            bold_cs: Some(false),
            ..loud()
        },
        SpanStyle {
            italic: Some(false),
            ..loud()
        },
        SpanStyle {
            italic_cs: Some(false),
            ..loud()
        },
        SpanStyle {
            underline: Some(UnderlineStyle::None),
            ..loud()
        },
        SpanStyle {
            strike: Some(false),
            ..loud()
        },
        SpanStyle {
            caps: Some(false),
            ..loud()
        },
        SpanStyle {
            small_caps: Some(false),
            ..loud()
        },
        SpanStyle {
            vanish: Some(false),
            ..loud()
        },
        SpanStyle {
            vert_align: Some(VertAlign::Baseline),
            ..loud()
        },
        SpanStyle {
            advanced: CharAdvanced {
                spacing_twips: Some(0),
                ..none()
            },
            ..loud()
        },
        SpanStyle {
            advanced: CharAdvanced {
                scale_pct: Some(100),
                ..none()
            },
            ..loud()
        },
        SpanStyle {
            advanced: CharAdvanced {
                position_half_pt: Some(0),
                ..none()
            },
            ..loud()
        },
        typography((Some(0), None)),
        typography((None, Some(Ligatures::NONE))),
    ];
    for text in ["Latin text", "\u{646}\u{635}"] {
        for own in &off {
            assert_eq!(pasted(&doc, text, own), *own, "{text}");
        }
        /* And what the style gives does not become the text's own. */
        assert_eq!(pasted(&doc, text, &loud()), loud(), "{text}");
    }
}
