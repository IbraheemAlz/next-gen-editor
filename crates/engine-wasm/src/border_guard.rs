//! Issue #503 (residue) - the command-boundary range guard for a border
//! stroke's width.
//!
//! `BridgeBorderStroke.size_eighth_pt` is a `u16`, so `SetCellBorders` /
//! `SetParagraphBorders` took up to 8191 pt for a line (Word draws 1/4 pt
//! to 6 pt). The `.docx` reader and HTML paste CLAMP into that range
//! (`engine::border_bounds`); this guard is the command path's twin, run by
//! `Engine::apply_command` right after the point guard:
//!
//! | command | field | accepted |
//! | --- | --- | --- |
//! | `SetCellBorders` / `SetParagraphBorders` | `borders.{top,left,bottom,right,tl2br,tr2bl,between}.size_eighth_pt` | `2 ..= 96` for a drawn line, `0 ..= 96` for style `None` |
//! | the same two (issue #824) | `borders.*.space_pt` | `0 ..= 31`, what Word's dialog takes |
//! | `SetTableProperties` (issue #1023) | `patch.cells.borders.….size_eighth_pt` | the same |
//! | `ApplyFormatting`, `ApplyFormattingPatches`, `ModifyStyle` (issue #1208) | `effects.border.…`, the box around text | the same |
//! | `ModifyStyle` (issue #1375) | `properties.borders.lines.….{size_eighth_pt, space_pt}` | the same |
//! | `SetPageBorders` (issue #865) | `borders.size_eighth_pt` | the same, by `borders.style` |
//!
//! A value outside is refused with `Event::Error { kind: OutOfRange }`
//! naming the command, the field and the value; nothing is applied (the
//! #341 "error => no mutation" invariant).
//!
//! A NEW command field that carries a [`bridge::BridgeBorderStroke`] must be
//! added to [`first_refused`].

use bridge::{BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders, Command, ErrorKind, Event};
use engine::{BorderStyle, MAX_BORDER_SPACE_PT, border_size_in_bound, border_size_range};

/// A refused field: its name, value and the range it should have held.
struct Refused {
    field: String,
    value: u16,
    range: (u16, u16),
    /// The unit of the range and whose limits they are.
    limits: &'static str,
}

fn engine_style(style: &BridgeBorderStyle) -> BorderStyle {
    match style {
        BridgeBorderStyle::None => BorderStyle::None,
        _ => BorderStyle::Single,
    }
}

fn stroke(field: &str, s: &Option<BridgeBorderStroke>) -> Option<Refused> {
    let s = s.as_ref()?;
    width(field, &s.style, s.size_eighth_pt).or_else(|| {
        let value = s.space_pt.filter(|&pt| pt > MAX_BORDER_SPACE_PT)?;
        Some(Refused {
            field: format!("{field}.space_pt"),
            value,
            range: (0, MAX_BORDER_SPACE_PT),
            limits: "points, Word's limits for the distance from the text",
        })
    })
}

fn width(field: &str, style: &BridgeBorderStyle, value: u16) -> Option<Refused> {
    let style = engine_style(style);
    (!border_size_in_bound(&style, value)).then(|| Refused {
        field: format!("{field}.size_eighth_pt"),
        value,
        range: border_size_range(&style),
        limits: "eighths of a point, Word's border width limits",
    })
}

fn borders(base: &str, b: &BridgeCellBorders) -> Option<Refused> {
    stroke(&format!("{base}.top"), &b.top)
        .or_else(|| stroke(&format!("{base}.left"), &b.left))
        .or_else(|| stroke(&format!("{base}.bottom"), &b.bottom))
        .or_else(|| stroke(&format!("{base}.right"), &b.right))
        .or_else(|| stroke(&format!("{base}.tl2br"), &b.tl2br))
        .or_else(|| stroke(&format!("{base}.tr2bl"), &b.tr2bl))
        .or_else(|| stroke(&format!("{base}.between"), &b.between))
}

fn first_refused(cmd: &Command) -> Option<Refused> {
    match cmd {
        Command::SetCellBorders { borders: b, .. }
        | Command::SetParagraphBorders { borders: b, .. } => borders("borders", b),
        Command::SetTableProperties { patch, .. } => borders(
            "patch.cells.borders",
            patch.cells.as_ref()?.borders.as_ref()?,
        ),
        /* Issue #1375 — the lines around the paragraph; issue #1208 — the box
        around its text. */
        Command::ModifyStyle { properties: p, .. } => {
            let of = |field: &str, set: Option<&bridge::BridgeSpanStylePatch>| {
                stroke(field, &set?.effects.as_ref()?.border)
            };
            let lines = p.borders.as_ref();
            lines
                .and_then(|b| borders("properties.borders.lines", &b.lines))
                .or_else(|| of("properties.run_props.effects.border", p.run_props.as_ref()))
                .or_else(|| {
                    of(
                        "properties.complex_script.effects.border",
                        p.complex_script.as_deref(),
                    )
                })
        }
        /* Issue #1208 — the box around text. */
        Command::ApplyFormatting { attrs, .. } => {
            stroke("attrs.effects.border", &attrs.effects.as_ref()?.border)
        }
        Command::ApplyFormattingPatches { patches } => {
            patches.iter().enumerate().find_map(|(i, patch)| {
                let border = &patch.effects.as_ref()?.border;
                stroke(&format!("patches[{i}].effects.border"), border)
            })
        }
        Command::SetPageBorders { borders: b, .. } => b.size_eighth_pt.and_then(|size| {
            let drawn = BridgeBorderStyle::Single;
            width("borders", b.style.as_ref().unwrap_or(&drawn), size)
        }),
        _ => None,
    }
}

/// `Ok` when every border stroke width `cmd` carries is inside Word's
/// range; otherwise the typed `OutOfRange` reply (the dispatcher stamps the
/// wire name on it).
pub(crate) fn check_command(cmd: &Command) -> Result<(), Box<Event>> {
    match first_refused(cmd) {
        None => Ok(()),
        Some(r) => Err(Box::new(Event::error_kind(
            ErrorKind::OutOfRange,
            format!(
                "{}: {} {} is out of range ({}..={} {})",
                cmd.kind().name(),
                r.field,
                r.value,
                r.range.0,
                r.range.1,
                r.limits
            ),
        ))),
    }
}
