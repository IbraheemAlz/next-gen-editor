//! Issue #801 — the character style of copied text, both directions.
//!
//! The clipboard markup spells what text LOOKS like (CSS, `<b>`, `<i>`, …),
//! its character style folded in, so every application shows it. The `<span>`
//! around it also says which style that is (`data-nge-character-style`) and
//! which of the values it spells are the text's OWN formatting
//! (`data-nge-own`). A paste into a document that knows the style — a Word
//! built-in every document does — takes those and the name, so the text
//! follows the style there; anywhere else the look stays, as direct
//! formatting, without a name.

use crate::html::{HtmlTarget, extract_attr, push_attr};
use crate::text_ground::NO_COLOR;
use crate::{DocumentTheme, SpanStyle, UnderlineStyle};

const STYLE: &str = "data-nge-character-style";
const OWN: &str = "data-nge-own";

/// The attributes of the `<span>` around text whose own formatting, `own`,
/// names a character style.
pub(crate) fn push_attrs(own: &SpanStyle, theme: Option<&DocumentTheme>, out: &mut String) {
    let Some(id) = own.char_style.as_deref() else {
        return;
    };
    let flag = |value: Option<bool>, on, off| value.map(|v| if v { on } else { off });
    let behind = own.shading(theme);
    let spelled = [
        own.resolve_color(theme).map(|_| "color"),
        behind.map(|_| "background"),
        (behind.is_none() && (own.highlight, own.bg_color) != (None, None))
            .then_some("no-background"),
        own.font_family.as_ref().map(|_| "font"),
        own.font_size.map(|_| "size"),
        flag(own.bold, "bold", "no-bold"),
        flag(own.italic, "italic", "no-italic"),
        flag(
            own.underline.map(UnderlineStyle::is_visible),
            "underline",
            "no-underline",
        ),
        flag(own.strike, "strike", "no-strike"),
    ];
    push_attr(out, STYLE, id);
    let own: Vec<&str> = spelled.into_iter().flatten().collect();
    if !own.is_empty() {
        push_attr(out, OWN, &own.join(" "));
    }
}

/// A `<span>` that puts its text in a character style the target knows.
#[derive(Clone, Debug)]
pub(crate) struct CharStyleSpan {
    /// The target's id for the style.
    id: String,
    /// `data-nge-own`.
    own: String,
}

impl CharStyleSpan {
    /// What the start tag `body` says; `None` when it names no style, or none
    /// the target knows.
    pub(crate) fn open(body: &str, target: &mut HtmlTarget<'_>) -> Option<Self> {
        let id = target.character_style(&extract_attr(body, STYLE)?)?;
        let own = extract_attr(body, OWN).unwrap_or_default();
        Some(CharStyleSpan { id, own })
    }

    /// The target's style `id` for text that keeps the rest of its look.
    pub(crate) fn over(id: String) -> Self {
        CharStyleSpan {
            id,
            own: "color background font size bold italic underline strike".into(),
        }
    }

    /// The formatting of text in the span that looks like `look`.
    pub(crate) fn formatting(&self, look: &SpanStyle) -> SpanStyle {
        let mut s = SpanStyle {
            char_style: Some(self.id.clone()),
            ..SpanStyle::default()
        };
        for value in self.own.split_ascii_whitespace() {
            match value {
                "color" => s.color = look.color,
                "background" => (s.highlight, s.bg_color) = (look.highlight, look.bg_color),
                "no-background" => s = s.with_color_behind(Some(NO_COLOR)),
                "font" => s.font_family.clone_from(&look.font_family),
                "size" => s.font_size = look.font_size,
                "bold" => s.bold = look.bold,
                "italic" => s.italic = look.italic,
                "underline" => s.underline = look.underline,
                "strike" => s.strike = look.strike,
                "no-bold" => s.bold = Some(false),
                "no-italic" => s.italic = Some(false),
                "no-underline" => s.underline = Some(UnderlineStyle::None),
                "no-strike" => s.strike = Some(false),
                _ => {}
            }
        }
        s.with_cs_twins()
    }
}
