//! `<w:shd>` (ECMA-376 §17.3.5): the ONE reader and the ONE writer of the
//! element, for runs, paragraphs, cells and the parts of a table style. The
//! model holds what the element says; what that paints is `engine::Shade`
//! (issue #1060).

use crate::parts::theme::theme_ref;
use crate::schema::ct_rpr::{attr_val, parse_hex_color};
use crate::writer::push_escaped_attr;
use engine::text_ground::NO_COLOR;
use engine::{ShadingPattern, ThemeColorRef};
use quick_xml::events::BytesStart;

/// The fill of a `<w:shd>`, and what it says beyond a plain one. `clear` over
/// an `auto` fill is Word's "no colour" ([`NO_COLOR`], issue #955); an element
/// that names neither fill nor pattern says nothing.
pub fn read_shd(e: &BytesStart<'_>) -> (Option<[u8; 4]>, Option<ShadingPattern>) {
    let color = |name: &[u8]| attr_val(e, name).and_then(|v| parse_hex_color(&v));
    let is_auto =
        |name: &[u8]| attr_val(e, name).is_some_and(|v| v.trim().eq_ignore_ascii_case("auto"));
    let val = attr_val(e, b"w:val").map(|v| v.trim().to_owned());
    let pattern = ShadingPattern {
        val: val.filter(|v| !v.is_empty()).unwrap_or("clear".to_owned()),
        color: color(b"w:color"),
        color_theme: theme_ref(e, [b"w:themeColor", b"w:themeTint", b"w:themeShade"]),
        fill_theme: theme_ref(e, [b"w:themeFill", b"w:themeFillTint", b"w:themeFillShade"]),
    };
    let no_fill = pattern.val == "clear" && pattern.fill_theme.is_none() && is_auto(b"w:fill");
    let fill = color(b"w:fill").or_else(|| no_fill.then_some(NO_COLOR));
    (fill, (!pattern.is_plain()).then_some(pattern))
}

/// The element for `fill` and `pattern`, its attributes in Word's order;
/// `None` when they say nothing.
pub fn shd_xml(fill: Option<[u8; 4]>, pattern: Option<&ShadingPattern>) -> Option<String> {
    if fill.is_none() && pattern.is_none() {
        return None;
    }
    let plain = ShadingPattern {
        val: "clear".to_owned(),
        ..ShadingPattern::default()
    };
    let p = pattern.unwrap_or(&plain);
    let mut out = String::from("<w:shd");
    let hex = |c: Option<[u8; 4]>| match c {
        Some([r, g, b, alpha]) if alpha != 0 => format!("{r:02X}{g:02X}{b:02X}"),
        _ => "auto".to_owned(),
    };
    push_attr("w:val", &p.val, &mut out);
    push_attr("w:color", &hex(p.color), &mut out);
    let color = p.color_theme.as_deref();
    push_theme_ref(color, ["Color", "Tint", "Shade"], &mut out);
    push_attr("w:fill", &hex(fill), &mut out);
    let fill = p.fill_theme.as_deref();
    push_theme_ref(fill, ["Fill", "FillTint", "FillShade"], &mut out);
    out.push_str("/>");
    Some(out)
}

fn push_attr(name: &str, value: &str, out: &mut String) {
    out.push_str(&format!(" {name}=\""));
    push_escaped_attr(value, out);
    out.push('"');
}

/// The attributes of a colour of the theme, called `w:theme` + `names`.
pub fn push_theme_ref(r: Option<&ThemeColorRef>, names: [&str; 3], out: &mut String) {
    let Some(ThemeColorRef { color, tint, shade }) = r else {
        return;
    };
    let values = [Some(color), tint.as_ref(), shade.as_ref()];
    for (name, value) in names.into_iter().zip(values) {
        if let Some(value) = value {
            push_attr(&format!("w:theme{name}"), value, out);
        }
    }
}
