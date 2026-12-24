//! What stands in front of the items of a copied list (issue #1063): how a
//! level counts, the text around its number (`a)`, `(1)`, `1.2`), where it
//! starts, the bullet and the face it is drawn in.
//!
//! Word says it for every level of a list in the style sheet of the copy
//! (`@list l0:level1 { mso-level-number-format: alpha-lower; mso-level-text:
//! "%1\)"; mso-level-start-at: 4 }`; what is Word's default is left out).
//! Word for the web says it on each item (`data-leveltext`, `data-font`), and
//! our own copies do the same ([`push_level_look`]).
//!
//! It is somebody else's text: its length is bounded, a number of a deeper
//! level is no text of a level, and a bullet no face here can draw stays the
//! one of a new list.

use crate::html::{css_font_family, escape_attr_into, find_ci};
use crate::html_css::{declarations, split_block, without_comments};
use crate::html_tags::attr;
use crate::list_count::marker_in_font;
use crate::numbering::{ListSynthesisKind, LvlDef, NumFmt, stock_level};
use crate::text_input::sanitize_input_line;
use crate::{FontFamily, SpanStyle};
use std::collections::HashMap;
use text_pipeline::SymbolFont;

/// The longest text in front of an item that is read, in characters: Word's
/// own dialog takes fewer.
const MAX_TEXT: usize = 64;

/// The longest list of fonts looked at, in bytes. An item repeats the look of
/// its list, so neither may be of any length.
const MAX_FACES: usize = 256;

/// The highest number Word lets a list start at.
const MAX_START: i32 = 32_767;

/// Levels read from the sheets of one copy: more lists than Word has room for.
const MAX_LEVELS: usize = 9 * 2_048;

/// Word's levels by the number of the list in the sheet and that of the level
/// in it (from one).
pub(crate) type SheetLevels = HashMap<(u32, u8), LevelLook>;

/// A level as its source shows it; `None`: the source does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LevelLook {
    pub(crate) format: Option<NumFmt>,
    /// Short and without control characters ([`clean`]).
    text: Option<String>,
    start: Option<i32>,
    /// The face a bullet is drawn in: in a symbol font its text is a code.
    face: Option<FontFamily>,
}

impl LevelLook {
    /// What the start tag `body` of a list or of an item says.
    pub(crate) fn of_tag(body: &str) -> Self {
        LevelLook {
            text: attr(body, "data-leveltext").and_then(|text| clean(&text)),
            face: attr(body, "data-font").and_then(|face| first_face(&face)),
            ..LevelLook::default()
        }
    }

    /// What Word for the web says of level `ilvl`. A text that has numbers
    /// and not the level's own would show another one (which level its `%1`
    /// means is not measured).
    pub(crate) fn of_web_level(mut self, ilvl: u8) -> Self {
        let own = format!("%{}", ilvl + 1);
        let counts = |text: &String| !text.contains('%') || text.contains(&own);
        self.text = self.text.filter(counts);
        self
    }

    /// This look, and what it leaves open from `outer`.
    pub(crate) fn within(&self, outer: &LevelLook) -> LevelLook {
        let own = self.text.is_some();
        LevelLook {
            format: self.format.clone().or_else(|| outer.format.clone()),
            text: self.text.clone().or_else(|| outer.text.clone()),
            start: self.start.or(outer.start),
            face: if own { &self.face } else { &outer.face }.clone(),
        }
    }

    /// Level `ilvl` of a new list with this look; `kind` when the source does
    /// not say whether it counts.
    pub(crate) fn level(&self, ilvl: u8, kind: ListSynthesisKind) -> LvlDef {
        let kind = match &self.format {
            Some(NumFmt::Bullet) => ListSynthesisKind::Bullet,
            Some(_) => ListSynthesisKind::Number,
            None => kind,
        };
        self.on(stock_level(kind, ilvl))
    }

    /// `level` with this look on it.
    pub(crate) fn on(&self, mut level: LvlDef) -> LvlDef {
        if let Some(format) = &self.format {
            level.num_fmt = format.clone();
        }
        level.start = self.start.unwrap_or(level.start);
        let Some(text) = &self.text else {
            return level;
        };
        if level.num_fmt == NumFmt::Bullet {
            let face = self.face.as_ref().map(FontFamily::display_name);
            let shown = marker_in_font(face, text.clone());
            let no_face_draws = |c| matches!(c, '\u{E000}'..='\u{F8FF}');
            if shown == level.lvl_text || shown.trim().is_empty() || shown.contains(no_face_draws) {
                return level;
            }
            level.lvl_text.clone_from(text);
            level.marker_font = face.map(str::to_owned);
            let plain = |face: &&FontFamily| SymbolFont::of_family(face.display_name()).is_none();
            level.marker_style = self.face.as_ref().filter(plain).map(|face| {
                Box::new(SpanStyle {
                    font_family: Some(face.clone()),
                    ..SpanStyle::default()
                })
            });
        } else if quotes_only(text, level.ilvl) {
            level.lvl_text.clone_from(text);
        }
        level
    }
}

/// A text a level can have, or `None`.
fn clean(text: &str) -> Option<String> {
    let text = sanitize_input_line(text).ok()?;
    (text.chars().count() <= MAX_TEXT).then(|| text.into_owned())
}

fn first_face(css: &str) -> Option<FontFamily> {
    (css.len() <= MAX_FACES).then(|| css_font_family(css))?
}

/// Whether `text` quotes at most nine numbers (`%1` … `%9`) and none of a
/// level below `ilvl` ([MS-DOC] LVL: neither can be stored).
fn quotes_only(text: &str, ilvl: u8) -> bool {
    let pairs = text.as_bytes().windows(2);
    let mut quoted = pairs.filter(|p| p[0] == b'%' && matches!(p[1], b'1'..=b'9'));
    quoted.clone().count() <= 9 && quoted.all(|p| p[1] - b'1' <= ilvl)
}

/// ` data-leveltext="%1)"` for the list element of a level `level` that is
/// not as in a new list: what HTML has no words for.
pub fn push_level_look(level: &LvlDef, out: &mut String) {
    let stock = |kind| stock_level(kind, level.ilvl.min(8)).lvl_text;
    let face = level.marker_font.as_deref();
    let known = match level.num_fmt {
        NumFmt::Bullet => {
            let shown = marker_in_font(face, level.lvl_text.clone());
            shown == stock(ListSynthesisKind::Bullet)
        }
        _ => level.lvl_text == stock(ListSynthesisKind::Number),
    };
    if known {
        return;
    }
    out.push_str(" data-leveltext=\"");
    escape_attr_into(&level.lvl_text, out);
    out.push('"');
    if let Some(face) = face.filter(|_| level.num_fmt == NumFmt::Bullet) {
        out.push_str(" data-font=\"");
        escape_attr_into(face, out);
        out.push('"');
    }
}

/// Issue #749 — the levels of Word's lists, as the `<style>` sheets of a copy
/// declare them. A level no rule is for is numbered.
pub(crate) fn sheet_levels(sheets: &[&str]) -> SheetLevels {
    let mut levels = SheetLevels::new();
    let word = sheets.iter().filter(|css| find_ci(css, "@list").is_some());
    for css in word.map(|css| without_comments(css)) {
        let mut rest = css.as_str();
        while let Some(at) = find_ci(rest, "@list") {
            rest = &rest[at + "@list".len()..];
            let Some(open) = rest.find('{') else {
                break;
            };
            /* `l0:level1` — a list-wide rule (`l0`) says nothing of a level. */
            let named = rest[..open].trim().to_ascii_lowercase();
            let (block, behind) = split_block(&rest[open + 1..]);
            rest = behind;
            if levels.len() < MAX_LEVELS
                && let Some(at) = named_level(&named)
            {
                levels.insert(at, declared_look(block));
            }
        }
    }
    levels
}

/// `l0:level1`: the list's number and the level's.
fn named_level(selector: &str) -> Option<(u32, u8)> {
    let (list, level) = selector.split_once(':')?;
    let list = list.trim().strip_prefix('l')?.parse().ok()?;
    let level = level.trim().strip_prefix("level")?.parse().ok()?;
    Some((list, level))
}

fn declared_look(block: &str) -> LevelLook {
    let mut look = LevelLook {
        /* Word leaves its default, decimal, out. */
        format: Some(NumFmt::Decimal),
        ..LevelLook::default()
    };
    for (name, value) in declarations(block) {
        match name.as_ref() {
            "mso-level-number-format" => look.format = number_format(value),
            "mso-level-text" => look.text = clean(&css_text(value)),
            "mso-level-start-at" => {
                let start: Option<i32> = value.parse().ok();
                look.start = start.map(|n| n.clamp(0, MAX_START));
            }
            "font-family" => look.face = first_face(value),
            _ => {}
        }
    }
    look
}

/// A name of `mso-level-number-format`; `None` for one that has no format
/// here.
fn number_format(name: &str) -> Option<NumFmt> {
    let token = match name.to_ascii_lowercase().as_str() {
        "arabic" => "decimal",
        "arabic-leading-zero" => "decimalZero",
        "bullet" | "image" => "bullet",
        "alpha-lower" => "lowerLetter",
        "alpha-upper" => "upperLetter",
        "roman-lower" => "lowerRoman",
        "roman-upper" => "upperRoman",
        "arabic-abjad" => "arabicAbjad",
        "arabic-alpha" => "arabicAlpha",
        "none" => "none",
        _ => return None,
    };
    Some(NumFmt::from_token(token))
}

/// The text a CSS value stands for: a string's or a bare word's, with its
/// escapes read (`\F0B7`, `"%1\)"`).
fn css_text(value: &str) -> String {
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
    let inner = quote.and_then(|q| value.strip_prefix(q)?.strip_suffix(q));
    let mut chars = inner.unwrap_or(value).chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0;
        let mut digits = 0;
        while digits < 6
            && let Some(digit) = chars.peek().and_then(|c| c.to_digit(16))
        {
            code = code * 16 + digit;
            digits += 1;
            chars.next();
        }
        if digits == 0 {
            out.extend(chars.next());
            continue;
        }
        chars.next_if(char::is_ascii_whitespace);
        out.extend(char::from_u32(code));
    }
    out
}

#[cfg(test)]
#[path = "html_list_level_tests.rs"]
mod tests;
