//! What the Font dialog sets beside size, face and colour (issues #857 / #855
//! / #1208 / #912), between the wire ([`bridge::TextEffects`], points and
//! percent) and the model ([`SpanStyle::vanish`], [`engine::CharAdvanced`],
//! [`engine::LetterLook`], [`engine::Typography`], OOXML's units), and from
//! the model to what the layout draws at the letters.

use crate::border_wire::{boxed_stroke, stroke_to_engine};
use bridge::{Color, TextEffects, TextEffectsPatch};
use engine::{CharAdvanced, DocumentTheme, LetterLook, SpanStyle, Typography};

/// A word per kind of mark, on both sides of the wire.
macro_rules! mark_maps {
    ($($mark:ident)*) => {
        fn mark_to_engine(mark: bridge::EmphasisMark) -> engine::EmphasisMark {
            match mark {
                $(bridge::EmphasisMark::$mark => engine::EmphasisMark::$mark,)*
            }
        }

        fn mark_to_bridge(mark: engine::EmphasisMark) -> bridge::EmphasisMark {
            match mark {
                $(engine::EmphasisMark::$mark => bridge::EmphasisMark::$mark,)*
            }
        }
    };
}
mark_maps!(None Dot Comma Circle UnderDot);

/// The largest size `<w:kern>` can name ([`engine::MAX_FONT_SIZE_PT`]).
const MAX_KERN_HALF_PT: f32 = 2.0 * engine::MAX_FONT_SIZE_PT;

fn ligatures_to_engine(l: bridge::Ligatures) -> engine::Ligatures {
    use engine::Ligatures as L;
    L::NONE
        .with(L::STANDARD, l.standard)
        .with(L::CONTEXTUAL, l.contextual)
        .with(L::HISTORICAL, l.historical)
        .with(L::DISCRETIONAL, l.discretional)
}

fn ligatures_to_bridge(l: engine::Ligatures) -> bridge::Ligatures {
    use engine::Ligatures as L;
    bridge::Ligatures {
        standard: l.has(L::STANDARD),
        contextual: l.has(L::CONTEXTUAL),
        historical: l.has(L::HISTORICAL),
        discretional: l.has(L::DISCRETIONAL),
    }
}

/// `style` with what `patch` sets, held inside Word's range.
pub(super) fn with_patch(mut style: SpanStyle, patch: Option<TextEffectsPatch>) -> SpanStyle {
    let Some(patch) = patch else {
        return style;
    };
    let units = |v: Option<f32>, per: f32| v.map(|v| (v * per).round() as i32);
    style.vanish = patch.hidden;
    style.advanced = CharAdvanced {
        spacing_twips: units(patch.spacing_pt, 20.0),
        scale_pct: units(patch.scale_pct, 1.0).map(|v| v.clamp(1, i32::from(u16::MAX)) as u16),
        position_half_pt: units(patch.position_pt, 2.0),
    }
    .clamped();
    style.letters = LetterLook {
        line_color: patch.underline_color.map(|c| [c.r, c.g, c.b, c.a]),
        line_color_theme: None,
        double_strike: patch.double_strike,
        border: patch.border.map(|line| Box::new(stroke_to_engine(line))),
        emphasis: patch.emphasis.map(mark_to_engine),
        outline: patch.outline,
        shadow: patch.shadow,
        emboss: patch.emboss,
        imprint: patch.imprint,
    };
    let from = patch.kerning_from_pt;
    style.typography = Typography {
        kern_from_half_pt: from.map(|pt| (pt * 2.0).round().clamp(0.0, MAX_KERN_HALF_PT) as u16),
        ligatures: patch.ligatures.map(ligatures_to_engine),
        ..Typography::default()
    };
    style
}

/// What a fully folded `style` shows.
pub(super) fn of(style: &SpanStyle, theme: Option<&DocumentTheme>) -> TextEffects {
    let (look, letters) = (&style.typography, &style.letters);
    let on = |flag: Option<bool>| flag == Some(true);
    let border = letters.box_line().map(|line| line.clone().in_theme(theme));
    TextEffects {
        hidden: on(style.vanish),
        spacing_pt: style.advanced.spacing_pt(),
        scale_pct: style.advanced.scale() * 100.0,
        position_pt: style.advanced.raise_pt(),
        double_strike: on(letters.double_strike),
        underline_color: style
            .resolve_line_color(theme)
            .map(|[r, g, b, a]| Color { r, g, b, a }),
        outline: on(letters.outline),
        shadow: on(letters.shadow),
        emboss: on(letters.emboss),
        imprint: on(letters.imprint),
        border: boxed_stroke(&border),
        emphasis: mark_to_bridge(letters.emphasis.unwrap_or_default()),
        kerning_from_pt: f32::from(look.kern_from_half_pt.unwrap_or(2)) / 2.0,
        ligatures: ligatures_to_bridge(look.ligatures.unwrap_or(engine::Ligatures::USUAL)),
    }
}

/// What is drawn at the letters of a run in `style`.
/// `scale`: layout px per point.
pub(super) fn letters(
    style: &SpanStyle,
    theme: Option<&DocumentTheme>,
    scale: f32,
) -> layout::LetterFx {
    let look = &style.letters;
    if look.is_unset() {
        return layout::LetterFx::default();
    }
    let line = look.box_line().map(|line| line.clone().in_theme(theme));
    layout::LetterFx {
        line_color: style.resolve_line_color(theme),
        double_strike: look.double_strike == Some(true),
        border: line
            .as_ref()
            .and_then(|line| layout::TextBorder::of(line, scale)),
        mark: look.emphasis.unwrap_or_default(),
        effect: look.effect(),
        ..layout::LetterFx::default()
    }
}
