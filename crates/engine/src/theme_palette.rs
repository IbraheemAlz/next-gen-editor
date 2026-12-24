//! Issue #938 — the theme colours a palette offers: ten colours of the
//! document's theme, each with the five shades Word shows under it.
//!
//! What a palette's place means is a [`ThemeColorRef`], the same reference a
//! file spells (`w:themeColor` + `w:themeTint` / `w:themeShade`), so the
//! colour on the button, the one on the page and the one in the file come out
//! of one resolution ([`DocumentTheme::resolve_color`]).

use crate::builtin_table_styles::builtin_table_swatches;
use crate::theme::{DocumentTheme, ThemeColorRef, apply_theme_shade, apply_theme_tint};

/// The columns of a palette, in Word's order, as `ST_ThemeColor` names them.
pub const PALETTE_SLOTS: [&str; 10] = [
    "background1",
    "text1",
    "background2",
    "text2",
    "accent1",
    "accent2",
    "accent3",
    "accent4",
    "accent5",
    "accent6",
];

/// The two pairs of background and text of Office's own theme.
const OFFICE_PAIRS: [[u8; 3]; 4] = [
    [0xFF, 0xFF, 0xFF],
    [0x00, 0x00, 0x00],
    [0xE8, 0xE8, 0xE8],
    [0x0E, 0x28, 0x41],
];

/// The colour of column `slot` where the document has no theme that says it:
/// the current Office theme's.
fn office(slot: usize) -> [u8; 3] {
    let accent = || {
        let [r, g, b, _] = *builtin_table_swatches(None).get(slot - OFFICE_PAIRS.len() + 1)?;
        Some([r, g, b])
    };
    let pair = OFFICE_PAIRS.get(slot).copied();
    pair.or_else(accent).unwrap_or_default()
}

/// The shades under a colour, from the top, in percent: lighter above zero,
/// darker below. Which five they are depends on how light the colour is.
fn shades([r, g, b]: [u8; 3]) -> [i8; 5] {
    /* Twice the HSL lightness: 0 ..= 510. */
    match u16::from(r.max(g).max(b)) + u16::from(r.min(g).min(b)) {
        0 => [50, 35, 25, 15, 5],
        1..102 => [90, 75, 50, 25, 10],
        102..=408 => [80, 60, 40, -25, -50],
        409..510 => [-10, -25, -50, -75, -90],
        _ => [-5, -15, -25, -35, -50],
    }
}

/// `percent` lighter (or, below zero, darker) as the byte `w:themeTint` /
/// `w:themeShade` holds: what is left of the colour.
fn left_of(percent: i8) -> u8 {
    let left = 100 - u32::from(percent.unsigned_abs().min(100));
    ((left * 255 + 50) / 100) as u8
}

/// The colour `percent` lighter or darker than column `slot`, and what a file
/// says for it: `None` where the document has no theme to refer to.
pub fn palette_color(
    theme: Option<&DocumentTheme>,
    slot: usize,
    percent: i8,
) -> ([u8; 3], Option<ThemeColorRef>) {
    let slot = slot.min(PALETTE_SLOTS.len() - 1);
    let left = left_of(percent);
    let hex = |on: bool| on.then(|| format!("{left:02X}"));
    let reference = ThemeColorRef {
        color: PALETTE_SLOTS[slot].to_owned(),
        tint: hex(percent > 0),
        shade: hex(percent < 0),
    };
    if let Some([r, g, b, _]) = theme.and_then(|t| t.resolve_color(&reference)) {
        return ([r, g, b], Some(reference));
    }
    let base = office(slot);
    let color = match percent {
        0 => base,
        1.. => apply_theme_tint(base, left),
        _ => apply_theme_shade(base, left),
    };
    (color, None)
}

/// The palette of a document, row by row: `(column, percent, colour)`, the
/// theme's ten colours first.
pub fn palette(theme: Option<&DocumentTheme>) -> Vec<(usize, i8, [u8; 3])> {
    let columns: Vec<[i8; 5]> = (0..PALETTE_SLOTS.len())
        .map(|slot| shades(palette_color(theme, slot, 0).0))
        .collect();
    (0..=5)
        .flat_map(|row: usize| {
            columns.iter().enumerate().map(move |(slot, shades)| {
                let percent = row.checked_sub(1).map_or(0, |at| shades[at]);
                (slot, percent, palette_color(theme, slot, percent).0)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SchemeColor;

    fn hex([r, g, b]: [u8; 3]) -> String {
        format!("{r:02X}{g:02X}{b:02X}")
    }

    fn column(theme: Option<&DocumentTheme>, slot: usize) -> String {
        let cells = palette(theme).into_iter().filter(|(s, ..)| *s == slot);
        let cells: Vec<String> = cells.map(|(_, p, c)| format!("{p}:{}", hex(c))).collect();
        cells.join(" ")
    }

    /// The colours of the theme Word had before 2023, as its own palette
    /// shows them (issue #860 read them off Word for the web).
    fn older_office() -> DocumentTheme {
        let mut theme = DocumentTheme::default();
        for (slot, rgb) in [
            (SchemeColor::Light1, [0xFF, 0xFF, 0xFF]),
            (SchemeColor::Dark1, [0, 0, 0]),
            (SchemeColor::Light2, [0xE7, 0xE6, 0xE6]),
            (SchemeColor::Dark2, [0x44, 0x54, 0x6A]),
            (SchemeColor::Accent1, [0x44, 0x72, 0xC4]),
            (SchemeColor::Accent4, [0xFF, 0xC0, 0x00]),
        ] {
            theme.colors.set(slot, rgb);
        }
        theme
    }

    #[test]
    fn the_shades_are_words() {
        let theme = older_office();
        let theme = Some(&theme);
        assert_eq!(
            column(theme, 0),
            "0:FFFFFF -5:F2F2F2 -15:D9D9D9 -25:BFBFBF -35:A6A6A6 -50:808080"
        );
        assert_eq!(
            column(theme, 1),
            "0:000000 50:7F7F7F 35:595959 25:404040 15:262626 5:0D0D0D"
        );
        assert_eq!(
            column(theme, 2),
            "0:E7E6E6 -10:D0CECE -25:AEAAAA -50:767171 -75:3B3838 -90:171717"
        );
        assert_eq!(
            column(theme, 7),
            "0:FFC000 80:FFF2CC 60:FFE599 40:FFD966 -25:BF8F00 -50:806000"
        );
        /* A dark blue has none lighter than itself by five percent, and
        nothing darker: Word's middle set. */
        let mut dark = older_office();
        dark.colors.set(SchemeColor::Accent2, [0x0E, 0x28, 0x41]);
        let percents: Vec<i8> = palette(Some(&dark))
            .into_iter()
            .filter(|(slot, ..)| *slot == 5)
            .map(|(_, percent, _)| percent)
            .collect();
        assert_eq!(percents, [0, 90, 75, 50, 25, 10]);
    }

    /// The document's theme decides; what it leaves out, and a document
    /// without one, shows Office's, and there is nothing to refer to.
    #[test]
    fn a_slot_the_theme_lacks_is_offices() {
        let theme = older_office();
        let (color, reference) = palette_color(Some(&theme), 7, 80);
        assert_eq!(hex(color), "FFF2CC");
        let reference = reference.expect("a reference");
        assert_eq!(
            (reference.color.as_str(), reference.tint.as_deref()),
            ("accent4", Some("33"))
        );
        assert_eq!(reference.shade, None);
        let darker = palette_color(Some(&theme), 7, -25).1.expect("a reference");
        assert_eq!((darker.tint, darker.shade.as_deref()), (None, Some("BF")));

        let (missing, reference) = palette_color(Some(&theme), 8, 0);
        assert_eq!((hex(missing), reference), ("A02B93".into(), None));
        assert_eq!(palette(None).len(), 60);
        let row: Vec<String> = palette(None)[..10].iter().map(|c| hex(c.2)).collect();
        assert_eq!(
            row.join(" "),
            "FFFFFF 000000 E8E8E8 0E2841 156082 E97132 196B24 0F9ED5 A02B93 4EA72E"
        );
        assert!((0..10).all(|slot| palette_color(None, slot, -50).1.is_none()));
        /* A place nothing offers is held inside the palette. */
        assert_eq!(palette_color(None, 99, 127).0, [0xFF; 3]);
    }
}
