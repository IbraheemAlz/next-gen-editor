//! Issue #856 — DrawingML text (`<a:p>`: SmartArt, a locked canvas) as
//! paragraphs of the document model, for painting only.

use super::shape::font_scale;
use super::shape_color::ShapeTheme;
use super::shape_tree::Node;
use engine::{Alignment, Block, FontFamily, Paragraph, SpanStyle, StyleRun};

/// Characters one body may hold.
const MAX_TEXT: usize = 1 << 20;

/// The paragraphs of a `<dsp:txBody>` / `<a:txBody>`.
pub(crate) fn paragraphs(body: &Node, theme: &ShapeTheme) -> Vec<Block> {
    let scale = body.child("bodyPr").map_or(1.0, font_scale);
    let mut left = MAX_TEXT;
    body.children
        .iter()
        .filter(|c| c.is("p"))
        .map(|p| Block::Paragraph(paragraph(p, theme, scale, &mut left)))
        .collect()
}

fn paragraph(p: &Node, theme: &ShapeTheme, scale: f64, left: &mut usize) -> Paragraph {
    let mut out = Paragraph::default();
    let props = p.child("pPr");
    if let Some(props) = props {
        /* Left and right are sides of the box here, whatever way the text
        runs; the model's start and end turn with it. */
        let rtl = props.on("rtl");
        out.props.alignment = match props.attr("algn").as_deref() {
            Some("ctr") => Some(Alignment::Center),
            Some("just" | "thaiDist") => Some(Alignment::Justify),
            Some("dist") => Some(Alignment::Distribute),
            Some("justLow") => Some(Alignment::LowKashida),
            Some("r") if !rtl => Some(Alignment::End),
            None | Some("l") if rtl => Some(Alignment::End),
            _ => None,
        };
        if rtl {
            out.props.direction = Some(engine::TextDirection::Rtl);
        }
        let twips = |k: &str| (props.number(k).unwrap_or(0) / 635).clamp(-31_680, 31_680) as i32;
        out.props.indent.start_twips = twips("marL");
        let first = twips("indent");
        if first < 0 {
            out.props.indent.hanging_twips = -first;
        } else {
            out.props.indent.first_line_twips = first;
        }
        if let Some(bullet) = props.child("buChar").and_then(|b| b.attr("char")) {
            out.text.push_str(&bullet);
            out.text.push('\t');
        }
    }
    let base = props.and_then(|p| p.child("defRPr"));
    for r in &p.children {
        let text = if r.is("br") {
            "\u{2028}".to_string()
        } else if r.is("r") || r.is("fld") {
            r.child("t").map(|t| t.text.clone()).unwrap_or_default()
        } else {
            continue;
        };
        let text = engine::text_input::sanitize_input_text_lossy(&text);
        if text.is_empty() || text.len() > *left {
            continue;
        }
        *left -= text.len();
        let start = out.text.len() as u32;
        out.text.push_str(&text);
        out.spans.push(StyleRun {
            start,
            end: out.text.len() as u32,
            style: style(&[r.child("rPr"), base], theme, scale),
        });
    }
    /* DrawingML says which way a paragraph reads and nothing about its
    runs. */
    out.with_typed_marks()
}

fn style(levels: &[Option<&Node>], theme: &ShapeTheme, scale: f64) -> SpanStyle {
    let levels = || levels.iter().flatten();
    let attr = |k: &str| levels().find_map(|n| n.attr(k));
    let on = |k: &str| attr(k).map(|v| matches!(v.as_str(), "1" | "true"));
    let size = attr("sz")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        /* Hundredths of a point. */
        .map(|v| (v / 100.0 * scale).clamp(1.0, 400.0) as f32);
    let family = |script: &str| {
        levels()
            .find_map(|n| n.child(script))
            .and_then(|l| l.attr("typeface"))
            /* `+mn-lt`: the theme's body font, the default here too. */
            .filter(|f| !f.is_empty() && !f.starts_with('+'))
            .and_then(|f| FontFamily::from_display_name(&f))
    };
    let (bold, italic) = (on("b"), on("i"));
    /* One size, weight and slant for every script. */
    SpanStyle {
        font_size: size,
        font_size_cs: size,
        bold,
        bold_cs: bold,
        italic,
        italic_cs: italic,
        color: levels()
            .find_map(|n| n.child("solidFill"))
            .and_then(|f| theme.color(f, None)),
        font_family: family("latin"),
        font_family_cs: family("cs"),
        ..SpanStyle::default()
    }
}
