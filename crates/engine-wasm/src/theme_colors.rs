//! Issue #938 — the colours of the document's theme: what a palette shows, and
//! giving one to the text or to the pages. The shell names a place of the
//! palette, never the colour; `engine::theme_palette` knows both.

use super::*;
use bridge::{ThemeColor, ThemeSlot, ThemeSwatch};

/// The palette's columns on the wire.
const SLOTS: [ThemeSlot; 10] = [
    ThemeSlot::Background1,
    ThemeSlot::Text1,
    ThemeSlot::Background2,
    ThemeSlot::Text2,
    ThemeSlot::Accent1,
    ThemeSlot::Accent2,
    ThemeSlot::Accent3,
    ThemeSlot::Accent4,
    ThemeSlot::Accent5,
    ThemeSlot::Accent6,
];

impl Engine {
    /// `Command::GetThemeColors`.
    pub(crate) fn do_get_theme_colors(&self) -> Event {
        let theme = self.undo.current().theme.as_deref();
        let palette = engine::theme_palette::palette(theme);
        let swatch = |(slot, shade, [r, g, b]): (usize, i8, [u8; 3])| ThemeSwatch {
            theme: ThemeColor {
                slot: SLOTS[slot],
                shade,
            },
            color: Color { r, g, b, a: 255 },
        };
        Event::ThemeColors {
            swatches: palette.into_iter().map(swatch).collect(),
        }
    }

    /// What `color` is in this document, and what its file says for it.
    pub(crate) fn theme_color(
        &self,
        color: ThemeColor,
    ) -> ([u8; 3], Option<engine::ThemeColorRef>) {
        let theme = self.undo.current().theme.as_deref();
        engine::theme_palette::palette_color(theme, color.slot as usize, color.shade)
    }

    /// `Command::SetTextThemeColor`.
    pub(crate) fn do_set_text_theme_color(&mut self, color: ThemeColor) -> Event {
        let ([r, g, b], reference) = self.theme_color(color);
        let patch = SpanStyle {
            color: Some([r, g, b, 255]),
            color_theme: reference.map(Box::new),
            ..Default::default()
        };
        self.format_text("SetTextThemeColor", None, patch, |range| {
            Event::FormattingChanged {
                range,
                attrs: resolved_attrs(&TextAttrsPatch::default(), 16.0),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `slot as usize` is the column the engine means.
    #[test]
    fn the_columns_are_the_engines() {
        assert_eq!(SLOTS.len(), engine::theme_palette::PALETTE_SLOTS.len());
        for (at, slot) in SLOTS.into_iter().enumerate() {
            assert_eq!(slot as usize, at);
            let name = engine::theme_palette::PALETTE_SLOTS[at];
            assert_eq!(format!("{slot:?}").to_lowercase(), name);
        }
    }
}
