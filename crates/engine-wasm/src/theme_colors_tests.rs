//! Issue #938 — the palette is the document's: what `GetThemeColors` offers,
//! and a colour of the theme given to the text and to the pages, on the page,
//! in the file, in review mode and after an undo.

use super::*;
use crate::review_record_tests::{caret, check, done, open, p, parts, save};
use crate::story_tab_tests::apply;
use bridge::{ThemeColor, ThemeSlot, ThemeSwatch};
use format_docx::test_fixtures::{
    docx_with_body, theme_settings_xml, with_theme_parts, word_default_theme_xml,
};

/// Two paragraphs in a document whose theme has `accent` as its first accent.
fn themed(accent: &str) -> Vec<u8> {
    let theme = word_default_theme_xml().replace("4472C4", accent);
    let body = docx_with_body(&(p("first words") + &p("second")));
    with_theme_parts(&body, &theme, Some(&theme_settings_xml()))
}

const ACCENT: ThemeColor = ThemeColor {
    slot: ThemeSlot::Accent1,
    shade: 0,
};
const LIGHTER: ThemeColor = ThemeColor {
    shade: 80,
    ..ACCENT
};
const DARKER: ThemeColor = ThemeColor {
    shade: -25,
    ..ACCENT
};

fn palette(e: &mut Engine) -> Vec<ThemeSwatch> {
    match apply(e, Command::GetThemeColors) {
        Event::ThemeColors { swatches } => swatches,
        other => panic!("{other:?}"),
    }
}

/// What the palette shows for `theme`.
fn offered(e: &mut Engine, theme: ThemeColor) -> String {
    let swatches = palette(e);
    let c = swatches.iter().find(|s| s.theme == theme);
    let c = c.expect("offered").color;
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn select(e: &mut Engine, start: u32, end: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(0, start),
        end: bpos_top(0, end),
    };
    let caret = range.end.clone();
    apply(e, Command::SetSelection { range, caret });
}

fn color_text(color: ThemeColor) -> Command {
    Command::SetTextThemeColor { color }
}

fn color_pages(theme: ThemeColor) -> Command {
    Command::SetPageColor {
        color: None,
        theme: Some(theme),
    }
}

fn red_text() -> Command {
    let color = Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            color: Some(color),
            ..Default::default()
        },
    }
}

fn document(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

fn style(e: &Engine, offset: u32) -> SpanStyle {
    let p = e.undo.current().nth_paragraph(0).expect("a paragraph");
    p.style_at(offset)
}

#[test]
fn the_palette_is_the_documents() {
    let mut e = open(&themed("0B7A75"));
    assert_eq!(palette(&mut e).len(), 60);
    assert_eq!(offered(&mut e, ACCENT), "0B7A75");
    assert_eq!(offered(&mut open(&themed("4472C4")), ACCENT), "4472C4");
    /* One without a theme is offered Office's own. */
    let mut plain = open(&docx_with_body(&p("text")));
    assert_eq!(offered(&mut plain, ACCENT), "156082");
}

#[test]
fn text_refers_to_the_theme() {
    let mut e = open(&themed("4472C4"));
    let color = offered(&mut e, DARKER);
    let steps = e.undo.revision();
    select(&mut e, 0, 5);
    done(apply(&mut e, color_text(DARKER)));
    assert_eq!(e.undo.revision(), steps + 1);
    let [r, g, b, a] = style(&e, 0).color.expect("a colour");
    assert_eq!(format!("{r:02X}{g:02X}{b:02X} {a}"), format!("{color} 255"));
    assert_eq!(style(&e, 6).color, None);
    let spelled =
        format!("<w:color w:val=\"{color}\" w:themeColor=\"accent1\" w:themeShade=\"BF\"/>");
    let xml = document(&mut e);
    assert!(xml.contains(&spelled), "{xml}");
    let mut again = open(&save(&mut e));
    assert_eq!(style(&again, 0).color_theme, style(&e, 0).color_theme);
    assert_eq!(document(&mut again), xml);
    /* The same colour is no step, another one leaves the theme. */
    done(apply(&mut e, color_text(DARKER)));
    assert_eq!(e.undo.revision(), steps + 1);
    done(apply(&mut e, red_text()));
    assert_eq!(style(&e, 0).color_theme, None);
    assert!(!document(&mut e).contains("themeColor"));
    apply(&mut e, Command::Undo);
    assert_eq!(document(&mut e), xml);
}

/// A caret arms the colour for what is typed next.
#[test]
fn a_caret_types_on_in_the_themes_colour() {
    let mut e = open(&themed("4472C4"));
    caret(&mut e, 0, 5);
    done(apply(&mut e, color_text(LIGHTER)));
    let text = "!".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let typed = style(&e, 5).color_theme.expect("a reference");
    assert_eq!(typed.tint.as_deref(), Some("33"));
    assert_eq!(style(&e, 0).color_theme, None);
}

#[test]
fn a_coloured_text_is_recorded_and_taken_back() {
    check(&themed("4472C4"), &|e| {
        select(e, 0, 5);
        done(apply(e, color_text(DARKER)));
    });
}

#[test]
fn the_pages_refer_to_the_theme() {
    let source = themed("4472C4");
    let mut e = open(&source);
    let color = offered(&mut e, LIGHTER);
    let steps = e.undo.revision();
    done(apply(&mut e, color_pages(LIGHTER)));
    assert_eq!(e.undo.revision(), steps + 1);
    let spelled =
        format!("<w:background w:color=\"{color}\" w:themeColor=\"accent1\" w:themeTint=\"33\"/>");
    let xml = document(&mut e);
    assert!(xml.contains(&spelled), "{xml}");
    let mut again = open(&save(&mut e));
    let marks = again.page_marks_state().and_then(|m| m.color);
    let marks = marks.expect("a page colour");
    assert_eq!(
        format!("{:02X}{:02X}{:02X}", marks.r, marks.g, marks.b),
        color
    );
    assert_eq!(document(&mut again), xml);
    /* The same is no step; No Color takes all of it away. */
    done(apply(&mut e, color_pages(LIGHTER)));
    assert_eq!(e.undo.revision(), steps + 1);
    let none = Command::SetPageColor {
        color: None,
        theme: None,
    };
    done(apply(&mut e, none));
    assert!(!document(&mut e).contains("w:background"));
    assert_eq!(e.undo.current().settings.page_color_theme, None);
    /* What a document without a theme keeps is the colour itself. */
    let mut plain = open(&docx_with_body(&p("text")));
    done(apply(&mut plain, color_pages(ACCENT)));
    assert!(document(&mut plain).contains("<w:background w:color=\"156082\"/>"));
}
