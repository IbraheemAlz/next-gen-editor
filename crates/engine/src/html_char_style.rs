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
use crate::html_letters::{self, OWN_WORDS};
use crate::text_ground::NO_COLOR;
use crate::{DocumentTheme, SpanStyle, UnderlineStyle, VertAlign};

const STYLE: &str = "data-nge-character-style";
const OWN: &str = "data-nge-own";

/// The attributes of the `<span>` around text whose own formatting, `own`,
/// names a character style.
pub(crate) fn push_attrs(own: &SpanStyle, theme: Option<&DocumentTheme>, out: &mut String) {
    let Some(id) = own.char_style.as_deref() else {
        return;
    };
    push_attr(out, STYLE, id);
    let words: Vec<&str> = own_words(own, theme).into_iter().flatten().collect();
    if !words.is_empty() {
        push_attr(out, OWN, &words.join(" "));
    }
}

/// What of the look of the text is `own`, in the words of [`OWN`]: every value
/// the markup can say has one (issue #1284), `-cs` for the half that Arabic and
/// Hebrew letters show. [`CharStyleSpan::formatting`] reads them.
fn own_words(own: &SpanStyle, theme: Option<&DocumentTheme>) -> [Option<&'static str>; 30] {
    let SpanStyle {
        char_style: _,
        /* `says_color` and `shading` know how these go together. */
        color: _,
        color_theme: _,
        bg_color,
        bg_pattern: _,
        highlight,
        font_family,
        font_family_cs,
        raw_font_family,
        font_size,
        font_size_cs,
        bold,
        bold_cs,
        italic,
        italic_cs,
        underline,
        strike,
        caps,
        small_caps,
        vanish,
        vert_align,
        advanced,
        letters,
        typography,
        /* The markup has no word for the rest. */
        rtl: _,
        font_theme: _,
        font_bindings: _,
        grab_bag: _,
        lang: _,
    } = own;
    let flag = |value: Option<bool>, on, off| value.map(|v| if v { on } else { off });
    let behind = own.shading(theme);
    let says_behind = (*highlight, *bg_color) != (None, None);
    let drawn = OWN_WORDS.map(|(on, off, of)| flag(of(letters), on, off));
    let [
        line_color,
        double,
        boxed,
        mark,
        outline,
        shadow,
        emboss,
        engrave,
    ] = drawn;
    [
        own.says_color().then_some("color"),
        behind.map(|_| "background"),
        (behind.is_none() && says_behind).then_some("no-background"),
        (font_family.is_some() || raw_font_family.is_some()).then_some("font"),
        font_family_cs.as_ref().map(|_| "font-cs"),
        font_size.map(|_| "size"),
        font_size_cs.map(|_| "size-cs"),
        flag(*bold, "bold", "no-bold"),
        flag(*bold_cs, "bold-cs", "no-bold-cs"),
        flag(*italic, "italic", "no-italic"),
        flag(*italic_cs, "italic-cs", "no-italic-cs"),
        flag(
            underline.map(UnderlineStyle::is_visible),
            "underline",
            "no-underline",
        ),
        flag(*strike, "strike", "no-strike"),
        flag(*caps, "caps", "no-caps"),
        flag(*small_caps, "small-caps", "no-small-caps"),
        flag(*vanish, "hidden", "shown"),
        vert_align.map(|to| match to {
            VertAlign::Superscript => "superscript",
            VertAlign::Subscript => "subscript",
            VertAlign::Baseline => "baseline",
        }),
        advanced.spacing_twips.map(|_| "spacing"),
        advanced.scale_pct.map(|_| "scale"),
        advanced.position_half_pt.map(|_| "position"),
        line_color,
        double,
        boxed,
        mark,
        outline,
        shadow,
        emboss,
        engrave,
        typography.kern_from_half_pt.map(|_| "kerning"),
        typography.ligatures.map(|_| "ligatures"),
    ]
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
            own: "color background font font-cs size size-cs bold bold-cs italic italic-cs \
                  underline strike hidden"
                .into(),
        }
    }

    /// The formatting of text in the span that looks like `look`.
    pub(crate) fn formatting(&self, look: &SpanStyle) -> SpanStyle {
        let mut s = SpanStyle {
            char_style: Some(self.id.clone()),
            ..SpanStyle::default()
        };
        for word in self.own.split_ascii_whitespace() {
            match word {
                "color" => s.color = look.color,
                "background" => (s.highlight, s.bg_color) = (look.highlight, look.bg_color),
                "no-background" => s = s.with_color_behind(Some(NO_COLOR)),
                "font" => s.font_family.clone_from(&look.font_family),
                "font-cs" => s.font_family_cs.clone_from(&look.font_family_cs),
                "size" => s.font_size = look.font_size,
                "size-cs" => s.font_size_cs = look.font_size_cs,
                "bold" => s.bold = look.bold,
                "bold-cs" => s.bold_cs = look.bold_cs,
                "italic" => s.italic = look.italic,
                "italic-cs" => s.italic_cs = look.italic_cs,
                "underline" => s.underline = look.underline,
                "strike" => s.strike = look.strike,
                "caps" => s.caps = look.caps,
                "small-caps" => s.small_caps = look.small_caps,
                "hidden" => s.vanish = look.vanish,
                "superscript" | "subscript" => s.vert_align = look.vert_align,
                "spacing" => s.advanced.spacing_twips = look.advanced.spacing_twips,
                "scale" => s.advanced.scale_pct = look.advanced.scale_pct,
                "position" => s.advanced.position_half_pt = look.advanced.position_half_pt,
                "kerning" => s.typography.kern_from_half_pt = look.typography.kern_from_half_pt,
                "ligatures" => s.typography.ligatures = look.typography.ligatures,
                "no-bold" => s.bold = Some(false),
                "no-bold-cs" => s.bold_cs = Some(false),
                "no-italic" => s.italic = Some(false),
                "no-italic-cs" => s.italic_cs = Some(false),
                "no-underline" => s.underline = Some(UnderlineStyle::None),
                "no-strike" => s.strike = Some(false),
                "no-caps" => s.caps = Some(false),
                "no-small-caps" => s.small_caps = Some(false),
                "shown" => s.vanish = Some(false),
                "baseline" => s.vert_align = Some(VertAlign::Baseline),
                word => {
                    html_letters::own_word(word, &look.letters, &mut s.letters);
                }
            }
        }
        s
    }
}

#[cfg(test)]
#[path = "html_char_style_tests.rs"]
mod tests;
