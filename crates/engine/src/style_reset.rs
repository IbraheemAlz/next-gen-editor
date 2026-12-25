//! Issue #747 — applying a paragraph style resets the paragraph's text to
//! the style (Word for the web; Google Docs agrees): DIRECT character
//! formatting that covers most of the paragraph is removed so the style
//! shows, while emphasis on part of it (a bold word inside) survives.
//!
//! Word's rule, per formatting property: the property is removed from the
//! whole paragraph — every run and the paragraph MARK — when the characters
//! that carry it directly are MORE than half of the paragraph's characters,
//! the mark counted as one (so an empty paragraph's mark decides alone, and
//! `Gal` typed at 28 pt into a new paragraph, mark included, loses its
//! 28 pt; Enter after it then types at the style's size, issue #747's steps).
//!
//! The properties are the visible character formatting a paragraph style
//! sets: size, bold, italic (each with its complex-script twin, one
//! property for Latin and Arabic text alike), underline, strikethrough,
//! colour (with its theme binding), the font (every slot: name, theme
//! binding, complex-script name), caps, small caps, super / subscript, the
//! character spacing, scale and position (issue #855), what is drawn at the
//! letters (issue #1208), kerning and ligatures (issue #912).
//! Never touched: the colours behind the text (Word keeps a highlight), the
//! language, the grab bag (`<w:rtl/>`, `<w:cs/>`, unmodeled children) and
//! the CHARACTER STYLE a run names: what that gives the text is no direct
//! formatting (a span does not hold it, issue #801), so it neither counts
//! nor goes; the direct formatting beside it does both.

use crate::{Paragraph, SpanStyle};

/// One property of [`Paragraph::reset_direct_formatting_for_style`]: does
/// a span style carry it directly, and remove it.
struct Property {
    carried: fn(&SpanStyle) -> bool,
    clear: fn(&mut SpanStyle),
}

const PROPERTIES: &[Property] = &[
    Property {
        carried: |s| s.font_size.is_some() || s.font_size_cs.is_some(),
        clear: |s| {
            s.font_size = None;
            s.font_size_cs = None;
        },
    },
    Property {
        carried: |s| s.bold.is_some() || s.bold_cs.is_some(),
        clear: |s| {
            s.bold = None;
            s.bold_cs = None;
        },
    },
    Property {
        carried: |s| s.italic.is_some() || s.italic_cs.is_some(),
        clear: |s| {
            s.italic = None;
            s.italic_cs = None;
        },
    },
    Property {
        carried: |s| s.underline.is_some(),
        /* Its colour goes with it: no element would say it. */
        clear: |s| {
            s.underline = None;
            s.letters.line_color = None;
            s.letters.line_color_theme = None;
        },
    },
    Property {
        carried: |s| s.strike.is_some(),
        clear: |s| s.strike = None,
    },
    /* Issues #1208 / #912 — what is drawn at the letters. */
    Property {
        carried: |s| s.letters.double_strike.is_some(),
        clear: |s| s.letters.double_strike = None,
    },
    Property {
        carried: |s| s.letters.says_line_color(),
        clear: |s| {
            s.letters.line_color = None;
            s.letters.line_color_theme = None;
        },
    },
    Property {
        carried: |s| s.letters.border.is_some(),
        clear: |s| s.letters.border = None,
    },
    Property {
        carried: |s| s.letters.emphasis.is_some(),
        clear: |s| s.letters.emphasis = None,
    },
    Property {
        carried: |s| s.letters.outline.is_some(),
        clear: |s| s.letters.outline = None,
    },
    Property {
        carried: |s| s.letters.shadow.is_some(),
        clear: |s| s.letters.shadow = None,
    },
    Property {
        carried: |s| s.letters.emboss.is_some(),
        clear: |s| s.letters.emboss = None,
    },
    Property {
        carried: |s| s.letters.imprint.is_some(),
        clear: |s| s.letters.imprint = None,
    },
    Property {
        carried: |s| s.typography.kern_from_half_pt.is_some(),
        clear: |s| {
            s.typography.kern_from_half_pt = None;
            s.drop_stale_typography();
        },
    },
    Property {
        carried: |s| s.typography.ligatures.is_some(),
        clear: |s| {
            s.typography.ligatures = None;
            s.drop_stale_typography();
        },
    },
    Property {
        carried: |s| s.advanced.spacing_twips.is_some(),
        clear: |s| s.advanced.spacing_twips = None,
    },
    Property {
        carried: |s| s.advanced.scale_pct.is_some(),
        clear: |s| s.advanced.scale_pct = None,
    },
    Property {
        carried: |s| s.advanced.position_half_pt.is_some(),
        clear: |s| s.advanced.position_half_pt = None,
    },
    Property {
        carried: SpanStyle::says_color,
        clear: |s| {
            s.color = None;
            s.color_theme = None;
        },
    },
    Property {
        carried: |s| {
            s.font_family.is_some()
                || s.raw_font_family.is_some()
                || s.font_theme.is_some()
                || s.font_bindings.is_some()
                || s.font_family_cs.is_some()
        },
        clear: |s| {
            s.font_family = None;
            s.raw_font_family = None;
            s.font_theme = None;
            s.font_bindings = None;
            s.font_family_cs = None;
        },
    },
    Property {
        carried: |s| s.caps.is_some(),
        clear: |s| s.caps = None,
    },
    Property {
        carried: |s| s.small_caps.is_some(),
        clear: |s| s.small_caps = None,
    },
    Property {
        carried: |s| s.vert_align.is_some(),
        clear: |s| s.vert_align = None,
    },
];

impl Paragraph {
    /// Issue #747 — the paragraph as applying a paragraph style leaves it:
    /// every property the module docs list that MORE than half of its
    /// characters (the mark counted as one) carry directly is removed
    /// from every run and from the mark. A paragraph with no such
    /// property is returned unchanged (not even marked dirty).
    pub fn reset_direct_formatting_for_style(&self) -> Paragraph {
        let chars_in = |lo: u32, hi: u32| {
            self.text
                .get(lo as usize..hi as usize)
                .map_or(0, |t| t.chars().count())
        };
        let total = self.text.chars().count() + 1;
        let mark = self.mark_style.as_deref();
        let cleared: Vec<&Property> = PROPERTIES
            .iter()
            .filter(|p| {
                let in_text: usize = self
                    .spans
                    .iter()
                    .filter(|r| (p.carried)(&r.style))
                    .map(|r| chars_in(r.start, r.end))
                    .sum();
                let on_mark = usize::from(mark.is_some_and(|m| (p.carried)(m)));
                (in_text + on_mark) * 2 > total
            })
            .collect();
        if cleared.is_empty() {
            return self.clone();
        }
        let strip = |mut style: SpanStyle| {
            for p in &cleared {
                (p.clear)(&mut style);
            }
            style
        };
        let mut out = self.restyle_with(0, self.text.len() as u32, strip);
        /* The mark stays MODELED (`Some`, possibly empty): `None` would hand
        the truth back to the source `<w:rPr>` bytes, which still spell
        what was just removed; the writer regenerates a modeled mark and
        drops an empty one. */
        if let Some(m) = out.mark_style.as_deref().cloned() {
            out.mark_style = Some(Box::new(strip(m)));
        }
        out.dirty = true;
        out
    }
}
