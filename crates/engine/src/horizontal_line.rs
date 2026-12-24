//! Issue #860 — Word's horizontal line: `<w:pict><v:rect o:hr="t"/></w:pict>`,
//! an in-line object as wide as its text line, with one flat bar in it.

use crate::html::{css_background_color, css_length_to_twips};
use crate::html_css::value_of;
use crate::image_natural::EMU_PER_TWIP;
use serde::{Deserialize, Serialize};

/// How wide the bar is.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HorizontalLineWidth {
    /// The whole text line.
    #[default]
    Full,
    /// Thousandths of the text line (`o:hrpct`).
    PerMille(u32),
    /// A length of its own (`o:hrpct="0"` with a width in the style).
    Emu(i64),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HorizontalLineAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct HorizontalLine {
    pub width: HorizontalLineWidth,
    pub height_emu: i64,
    /// Where a bar narrower than the text line stands.
    pub align: HorizontalLineAlign,
    pub color: [u8; 3],
}

impl Default for HorizontalLine {
    /// What Word's "Horizontal Line" inserts: 1.5 pt, grey, full width.
    fn default() -> Self {
        Self {
            width: HorizontalLineWidth::Full,
            height_emu: 19_050,
            align: HorizontalLineAlign::Center,
            color: [0xA0, 0xA0, 0xA0],
        }
    }
}

impl HorizontalLine {
    /// `(x, width)` of the bar in a text line `line` px wide, at `scale` px
    /// per point.
    pub fn bar(&self, line: f32, scale: f32) -> (f32, f32) {
        let width = match self.width {
            HorizontalLineWidth::Full => line,
            HorizontalLineWidth::PerMille(n) => line * n.min(1000) as f32 / 1000.0,
            HorizontalLineWidth::Emu(emu) => (crate::emu_to_pt(emu) * scale).clamp(0.0, line),
        };
        let room = (line - width).max(0.0);
        let x = match self.align {
            HorizontalLineAlign::Left => 0.0,
            HorizontalLineAlign::Center => room / 2.0,
            HorizontalLineAlign::Right => room,
        };
        (x, width)
    }
}

impl crate::DocumentTree {
    /// Put `line` at `pos`, as an object of its paragraph; `review` marks it
    /// as inserted by `(author, date)`. The position right after it comes
    /// back. `None` when `pos` addresses no paragraph.
    pub fn insert_horizontal_line_at(
        &self,
        pos: &crate::LogicalPos,
        line: HorizontalLine,
        review: Option<(&str, &str)>,
    ) -> Option<(Self, crate::LogicalPos)> {
        const SENTINEL_LEN: u32 = '\u{FFFC}'.len_utf8() as u32;
        let before = self.paragraph_at_path(&pos.path)?;
        let at = before.snap_offset(pos.offset);
        let mut out = self.clone();
        let mut edit = None;
        let mut kind = Some(crate::InlineKind::HorizontalLine(line));
        let _ = crate::mutate_paragraph_in_top(&mut out.blocks, &pos.path, |p| {
            if let Some(kind) = kind.take() {
                edit = Some(crate::splice_inline_object(p, at, kind));
            }
            if let Some((author, date)) = review {
                crate::tracked::record_insertion(
                    p,
                    &before.revisions,
                    at,
                    SENTINEL_LEN,
                    author,
                    date,
                );
            }
        });
        out.remap_text_edit_record(&pos.path, edit?);
        let after = crate::LogicalPos {
            path: pos.path.clone(),
            offset: at + SENTINEL_LEN,
        };
        Some((out, after))
    }
}

/// The attribute our own copies carry, beside what every reader of HTML
/// understands: `<width>;<height EMU>;<align>;<rrggbb>`.
const DATA: &str = "data-nge-line";

impl HorizontalLine {
    /// The `<hr>` of the line; `own`: with the attribute a paste of ours reads,
    /// which nothing in a file has.
    pub fn to_html(&self, own: bool) -> String {
        let [r, g, b] = self.color;
        let (data, width) = match self.width {
            HorizontalLineWidth::Full => ("full".to_string(), "100%".to_string()),
            HorizontalLineWidth::PerMille(n) => {
                (format!("p{n}"), format!("{}%", n.min(1000) as f32 / 10.0))
            }
            HorizontalLineWidth::Emu(e) => (format!("e{e}"), format!("{}pt", crate::emu_to_pt(e))),
        };
        let align = match self.align {
            HorizontalLineAlign::Left => "left",
            HorizontalLineAlign::Center => "center",
            HorizontalLineAlign::Right => "right",
        };
        let high = self.height_emu;
        let own = match own {
            true => format!(" {DATA}=\"{data};{high};{align};{r:02x}{g:02x}{b:02x}\""),
            false => String::new(),
        };
        format!(
            "<hr align=\"{align}\" style=\"width:{width};height:{}pt;border:0;\
background-color:#{r:02x}{g:02x}{b:02x}\"{own}/>",
            crate::emu_to_pt(high),
        )
    }

    /// The line of an `<hr>`, and whether it is one of ours (which stands
    /// inside its paragraph). Every other `<hr>` is Word's stock line, with
    /// the width and the side it asks for, or a bar where it is given a height
    /// and a colour (an exported file's).
    pub fn from_html(attr: impl Fn(&str) -> Option<String>) -> (Self, bool) {
        if let Some(own) = attr(DATA).as_deref().and_then(Self::from_data) {
            return (own, true);
        }
        let mut line = Self::default();
        let css = attr("style").unwrap_or_default();
        let emu = |v: &str| {
            let twips = css_length_to_twips(v).filter(|twips| *twips > 0)?;
            Some((i64::from(twips) * EMU_PER_TWIP).min(crate::MAX_DRAWING_EMU))
        };
        let width = value_of(&css, "width").map(str::to_owned);
        let width = width.or_else(|| attr("width")).unwrap_or_default();
        let part = width.trim().strip_suffix('%');
        if let Some(p) = part.and_then(|w| w.trim().parse::<f32>().ok()) {
            if p > 0.0 && p < 100.0 {
                line.width = HorizontalLineWidth::PerMille((p * 10.0).round() as u32);
            }
        } else if let Some(emu) = value_of(&css, "width").and_then(emu) {
            line.width = HorizontalLineWidth::Emu(emu);
        }
        if let Some(height) = value_of(&css, "height").and_then(emu)
            && let Some([r, g, b, _]) =
                value_of(&css, "background-color").and_then(css_background_color)
        {
            line.height_emu = height;
            line.color = [r, g, b];
        }
        if let Some(a) = attr("align").as_deref().and_then(parse_align) {
            line.align = a;
        }
        (line, false)
    }

    fn from_data(v: &str) -> Option<Self> {
        let mut parts = v.split(';');
        let width = parts.next()?;
        let height: i64 = parts.next()?.parse().ok()?;
        let align = parse_align(parts.next()?)?;
        let rgb = u32::from_str_radix(parts.next().filter(|c| c.len() == 6)?, 16).ok()?;
        let width = match width {
            "full" => HorizontalLineWidth::Full,
            w if w.starts_with('p') => {
                HorizontalLineWidth::PerMille(w[1..].parse::<u32>().ok()?.min(1000))
            }
            w if w.starts_with('e') => HorizontalLineWidth::Emu(
                w[1..].parse::<i64>().ok()?.clamp(0, crate::MAX_DRAWING_EMU),
            ),
            _ => return None,
        };
        let [_, r, g, b] = rgb.to_be_bytes();
        Some(Self {
            width,
            height_emu: height.clamp(0, crate::MAX_DRAWING_EMU),
            align,
            color: [r, g, b],
        })
    }
}

fn parse_align(v: &str) -> Option<HorizontalLineAlign> {
    match v.trim().to_ascii_lowercase().as_str() {
        "left" => Some(HorizontalLineAlign::Left),
        "center" => Some(HorizontalLineAlign::Center),
        "right" => Some(HorizontalLineAlign::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /* The widths measured in Word's page rendering (issue #860). */
    #[test]
    fn the_bar_stands_where_word_draws_it() {
        let line = |width, align| HorizontalLine {
            width,
            align,
            ..Default::default()
        };
        use HorizontalLineAlign::*;
        use HorizontalLineWidth::*;
        assert_eq!(line(Full, Right).bar(451.0, 1.0), (0.0, 451.0));
        assert_eq!(line(PerMille(500), Left).bar(400.0, 1.0), (0.0, 200.0));
        assert_eq!(line(PerMille(500), Center).bar(400.0, 1.0), (100.0, 200.0));
        assert_eq!(line(PerMille(500), Right).bar(400.0, 1.0), (200.0, 200.0));
        let pts = Emu(200 * crate::EMU_PER_PT);
        assert_eq!(line(pts, Center).bar(800.0, 2.0), (200.0, 400.0));
        assert_eq!(line(pts, Left).bar(100.0, 1.0), (0.0, 100.0));
    }

    /* Issue #860 — copied as `<hr>`, pasted as the same line; another
    page's `<hr>` is a paragraph of its own. */
    #[test]
    fn a_line_crosses_the_clipboard() {
        let ours = HorizontalLine {
            width: HorizontalLineWidth::PerMille(500),
            height_emu: 38_100,
            align: HorizontalLineAlign::Right,
            color: [0xC0, 0, 0x10],
        };
        let html = format!("<p>before{}after</p>", ours.to_html(true));
        let read = |html: &str| {
            let paras = crate::html::from_html(html);
            let lines = |p: &crate::Paragraph| -> Vec<HorizontalLine> {
                p.inline_objects
                    .iter()
                    .filter_map(|o| match &o.kind {
                        crate::InlineKind::HorizontalLine(l) => Some(l.clone()),
                        _ => None,
                    })
                    .collect()
            };
            paras
                .iter()
                .map(|p| (p.text.clone(), lines(p)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(&html),
            [("before\u{FFFC}after".to_string(), vec![ours.clone()])]
        );
        /* A file has no word of ours: the line is one of its own there. */
        for width in [ours.width, HorizontalLineWidth::Emu(1_270_000)] {
            let line = HorizontalLine {
                width,
                ..ours.clone()
            };
            let html = line.to_html(false);
            assert!(!html.contains("data-nge"), "{html}");
            assert_eq!(
                read(&format!("<div>{html}</div>")),
                [("\u{FFFC}".to_string(), vec![line])]
            );
        }
        let half = HorizontalLine {
            width: HorizontalLineWidth::PerMille(500),
            align: HorizontalLineAlign::Left,
            ..Default::default()
        };
        assert_eq!(
            read("<p>a</p><hr width=\"50%\" align=left><p>b</p>"),
            [
                ("a".to_string(), vec![]),
                ("\u{FFFC}".to_string(), vec![half]),
                ("b".to_string(), vec![]),
            ]
        );
    }
}
