//! Issues #1208 / #912: what is drawn at letters ([`LetterLook`]) in HTML, both
//! directions. Word's own words where it has some (`text-underline`,
//! `text-line-through`, `text-effect`), the web's beside them where a browser
//! draws the same. Issue #1485: from which size on pairs are kerned, and the
//! ligatures ([`Typography`]), in Word's words alone.

use crate::html::{color_to_hex, css_color_value, css_twips, twips_to_css_pt};
use crate::html_grid::parse_border;
use crate::html_run::Css;
use crate::html_table::border_css;
use crate::text_ground::AUTOMATIC;
use crate::{
    BorderStyle, DocumentTheme, EmphasisMark, LetterLook, Ligatures, MAX_FONT_SIZE_PT, SpanStyle,
    Typography, UnderlineStyle,
};

/// The declarations of the element `<u>` around text that looks like `s`.
pub(crate) fn underline_css(
    s: &SpanStyle,
    line: UnderlineStyle,
    theme: Option<&DocumentTheme>,
) -> Css {
    let mut own = Css::default();
    let color = s.resolve_line_color(theme).map(color_to_hex);
    let (word, web) = line.css_words();
    let plain = line == UnderlineStyle::Single;
    match (&color, plain) {
        (None, true) => return own,
        (None, false) => own.push("text-underline", word),
        (Some(c), true) => own.push("text-underline", c),
        (Some(c), false) => own.push("text-underline", &format!("{word} {c}")),
    }
    if !plain {
        own.push("text-decoration-style", web);
    }
    if let Some(c) = &color {
        own.push("text-decoration-color", c);
    }
    if line.drawn().is_some_and(|(_, heavy, _)| heavy) {
        own.push("text-decoration-thickness", ".12em");
    }
    own
}

/// What Word's `text-underline` says: a kind of line, a colour, or both.
pub(crate) fn read_underline(v: &str, s: &mut SpanStyle) {
    let mut line = None;
    for word in v.split_ascii_whitespace() {
        if let Some(kind) = UnderlineStyle::from_css_word(word) {
            line = Some(kind);
        } else if let Some(Some(c)) = css_color_value(word) {
            s.letters.line_color = Some(c);
        } else if line.is_none() {
            line = loose_line(word);
        }
    }
    s.underline = Some(line.unwrap_or(UnderlineStyle::Single));
}

/// A kind of line by a name that is not quite Word's.
fn loose_line(word: &str) -> Option<UnderlineStyle> {
    let word = word.to_ascii_lowercase();
    Some(match word.as_str() {
        _ if word.starts_with("wav") => UnderlineStyle::Wavy,
        _ if word.contains("dash") => UnderlineStyle::Dashed,
        _ if word.starts_with("dot") => UnderlineStyle::Dotted,
        _ => return None,
    })
}

/// The declarations of the `<span>` around text that looks like `l`: its box,
/// its emphasis marks and its effects. (The line through it is an element.)
pub(crate) fn push(l: &LetterLook, theme: Option<&DocumentTheme>, css: &mut Css) {
    if let Some(line) = l.box_line() {
        let line = line.clone().in_theme(theme);
        css.push("border", &border_css(&line, false));
        css.push("mso-border-alt", &border_css(&line, true));
        css.push("padding", "0");
    }
    let (mark, side) = match l.emphasis.unwrap_or_default() {
        EmphasisMark::None => ("", ""),
        EmphasisMark::Dot => ("filled dot", "over right"),
        EmphasisMark::Comma => ("filled sesame", "over right"),
        EmphasisMark::Circle => ("open circle", "over right"),
        EmphasisMark::UnderDot => ("filled dot", "under right"),
    };
    if !mark.is_empty() {
        css.push("text-emphasis", mark);
        css.push("text-emphasis-position", side);
    }
    let effects: Vec<&str> = EFFECTS
        .iter()
        .filter(|(_, of)| of(&mut l.clone()) == &Some(true))
        .map(|(word, _)| *word)
        .collect();
    if !effects.is_empty() {
        css.push("text-effect", &effects.join(" "));
    }
}

/// The kerning and the ligatures the text says; 0 pt and `none` switch them off.
pub(crate) fn push_typography(t: &Typography, css: &mut Css) {
    if let Some(half) = t.kern_from_half_pt {
        css.push("mso-font-kerning", &twips_to_css_pt(i32::from(half) * 10));
    }
    if let Some(kinds) = t.ligatures {
        css.push("mso-ligatures", &kinds.token().to_ascii_lowercase());
    }
}

/// `mso-font-kerning` in half points; `None` for what is no size of a font.
fn kerning(v: &str) -> Option<u16> {
    let half = (css_twips(v)? / 10.0).round();
    (half <= f64::from(MAX_FONT_SIZE_PT) * 2.0).then_some(half as u16)
}

type Flag = fn(&mut LetterLook) -> &mut Option<bool>;

/// The effects by Word's words for them.
const EFFECTS: [(&str, Flag); 4] = [
    ("outline", |l| &mut l.outline),
    ("shadow", |l| &mut l.shadow),
    ("emboss", |l| &mut l.emboss),
    ("engrave", |l| &mut l.imprint),
];

/// Read one declaration of an element in the text; `false`: it is about
/// something else.
pub(crate) fn read(property: &str, v: &str, s: &mut SpanStyle) -> bool {
    let l = &mut s.letters;
    let has = |word: &str| {
        v.split_ascii_whitespace()
            .any(|w| w.eq_ignore_ascii_case(word))
    };
    match property {
        "text-decoration-color" => match css_color_value(v) {
            Some(Some(c)) => l.line_color = Some(c),
            Some(None) if l.line_color.is_some() => l.line_color = Some(AUTOMATIC),
            _ => {}
        },
        "border" | "mso-border-alt" => {
            if let Some(line) = parse_border(v).filter(|b| b.style != BorderStyle::None) {
                l.border = Some(Box::new(line));
            }
        }
        "text-emphasis"
        | "text-emphasis-style"
        | "-webkit-text-emphasis"
        | "-webkit-text-emphasis-style" => {
            l.emphasis = if has("dot") {
                Some(EmphasisMark::Dot)
            } else if has("sesame") {
                Some(EmphasisMark::Comma)
            } else if has("circle") || has("double-circle") {
                Some(EmphasisMark::Circle)
            } else if has("none") {
                None
            } else {
                l.emphasis
            };
        }
        "text-emphasis-position" | "-webkit-text-emphasis-position" => {
            if has("under") && l.emphasis == Some(EmphasisMark::Dot) {
                l.emphasis = Some(EmphasisMark::UnderDot);
            }
        }
        "text-effect" => {
            for (word, of) in EFFECTS {
                if has(word) {
                    *of(l) = Some(true);
                }
            }
        }
        "mso-font-kerning" => {
            let own = &mut s.typography.kern_from_half_pt;
            *own = kerning(v).or(*own);
        }
        "mso-ligatures" => {
            let kinds = Ligatures::from_token(v);
            if kinds.token().eq_ignore_ascii_case(v.trim()) {
                s.typography.ligatures = Some(kinds);
            }
        }
        _ => return false,
    }
    true
}

/// Whether a look has something: `None` when it does not say.
type Says = fn(&LetterLook) -> Option<bool>;

/// What of `own` the words of `html_char_style` name: on, off.
pub(crate) const OWN_WORDS: [(&str, &str, Says); 8] = [
    ("line-color", "", |l| l.says_line_color().then_some(true)),
    ("double-strike", "no-double-strike", |l| l.double_strike),
    ("border", "no-border", |l| {
        l.border.as_ref().map(|_| l.box_line().is_some())
    }),
    ("emphasis", "no-emphasis", |l| {
        l.emphasis.map(|mark| mark != EmphasisMark::None)
    }),
    ("outline", "no-outline", |l| l.outline),
    ("shadow", "no-shadow", |l| l.shadow),
    ("emboss", "no-emboss", |l| l.emboss),
    ("engrave", "no-engrave", |l| l.imprint),
];

/// Give `own` what `word` names of a text that looks like `look`; `false`: it
/// names something else.
pub(crate) fn own_word(word: &str, look: &LetterLook, own: &mut LetterLook) -> bool {
    match word {
        "line-color" => own.line_color = look.line_color,
        "double-strike" => own.double_strike = look.double_strike,
        "no-double-strike" => own.double_strike = Some(false),
        "border" => own.border.clone_from(&look.border),
        "no-border" => own.border = Some(Box::new(crate::no_border())),
        "emphasis" => own.emphasis = look.emphasis,
        "no-emphasis" => own.emphasis = Some(EmphasisMark::None),
        _ => {
            let (name, on) = match word.strip_prefix("no-") {
                Some(name) => (name, false),
                None => (word, true),
            };
            let Some((_, of)) = EFFECTS.iter().find(|(effect, _)| *effect == name) else {
                return false;
            };
            *of(own) = Some(on);
        }
    }
    true
}

#[cfg(test)]
#[path = "html_letters_tests.rs"]
mod tests;
