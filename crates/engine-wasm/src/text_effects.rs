//! Issues #857 / #855 — hidden text and the character spacing, scale and
//! position between the wire ([`bridge::TextEffects`], points and percent)
//! and the model ([`SpanStyle::vanish`], [`engine::CharAdvanced`], OOXML's
//! units).

use bridge::{TextEffects, TextEffectsPatch};
use engine::{CharAdvanced, SpanStyle};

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
    style
}

/// What a fully folded `style` shows.
pub(super) fn of(style: &SpanStyle) -> TextEffects {
    TextEffects {
        hidden: style.vanish.unwrap_or(false),
        spacing_pt: style.advanced.spacing_pt(),
        scale_pct: style.advanced.scale() * 100.0,
        position_pt: style.advanced.raise_pt(),
    }
}
