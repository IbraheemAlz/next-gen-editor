//! Issue #860 — the VML objects Word still writes for its own commands: the
//! text watermark of a header, the horizontal line and (issue #934) the
//! picture watermark.
//!
//! ```xml
//! <w:pict><v:shapetype id="_x0000_t136" …>…</v:shapetype>
//!   <v:shape id="PowerPlusWaterMarkObject1" type="#_x0000_t136" style="position:absolute;…"
//!            fillcolor="silver" stroked="f">
//!     <v:fill opacity=".5"/><v:textpath style="font-family:&quot;Calibri&quot;" string="DRAFT"/>
//!   </v:shape></w:pict>
//! <w:pict><v:rect style="width:0;height:1.5pt" o:hralign="center" o:hrstd="t" o:hr="t"
//!                 fillcolor="#a0a0a0" stroked="f"/></w:pict>
//! ```
//!
//! Exactly these two shapes are read; every other VML shape stays what the
//! general readers make of it, a picture watermark a picture with a name. The
//! object keeps its source element, and the writer uses it while it still says
//! what the model says ([`is_current`]).

use crate::parts::textbox::vml_color;
use crate::schema::drawing::vml_length_emu;
use crate::schema::measure::{EMU_COORD, css_length_emu, vml_angle};
use crate::schema::vml_patch::{self, Look};
use engine::horizontal_line::{HorizontalLine, HorizontalLineAlign, HorizontalLineWidth};
use engine::watermark::{
    MAX_WATERMARK_CHARS, PICTURE_WATERMARK_NAME, TEXT_WATERMARK_NAME, Watermark, as_watermark,
    watermark_anchor,
};
use engine::{
    EMU_PER_PT, FloatAlign, FloatAnchor, FloatOffset, HRelativeFrom, ImageFraming, InlineKind,
    InlineObject, VRelativeFrom,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// What a `<w:pict>` read as.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PageVml {
    Watermark(Watermark, Box<FloatAnchor>),
    Line(HorizontalLine),
}

fn attr(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.unescape_value().ok())
        .map(|v| v.into_owned())
}

fn on(v: Option<String>) -> bool {
    v.is_some_and(|v| matches!(v.trim(), "t" | "true" | "1"))
}

/// The declarations of a VML `style`, keys in lower case.
fn style_of(e: &BytesStart<'_>) -> Vec<(String, String)> {
    declarations(&attr(e, b"style").unwrap_or_default())
}

fn declarations(style: &str) -> Vec<(String, String)> {
    style
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect()
}

fn get<'a>(style: &'a [(String, String)], key: &str) -> Option<&'a str> {
    style
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn emu(style: &[(String, String)], key: &str) -> Option<i64> {
    vml_length_emu(get(style, key)?, || format!("v:shape/@style {key}"))
}

/// A `margin-left` / `margin-top`. Unlike a size it may be negative: a
/// letterhead starts in the page's corner, left of and above the text.
fn offset(style: &[(String, String)], key: &str) -> i64 {
    let name = || format!("v:shape/@style {key}");
    get(style, key)
        .and_then(|v| css_length_emu(v, EMU_PER_PT as f64, EMU_COORD, name))
        .unwrap_or(0)
}

/// `.5`, `50%` or `32768f` (65 536ths) as an alpha.
fn opacity(v: &str) -> Option<u8> {
    let v = v.trim();
    let n = if let Some(f) = v.strip_suffix('f') {
        f.trim().parse::<f32>().ok()? / 65_536.0
    } else if let Some(p) = v.strip_suffix('%') {
        p.trim().parse::<f32>().ok()? / 100.0
    } else {
        v.parse::<f32>().ok()?
    };
    n.is_finite()
        .then(|| (n.clamp(0.0, 1.0) * 255.0).round() as u8)
}

struct Shape {
    style: Vec<(String, String)>,
    color: [u8; 3],
    alpha: u8,
    /// Named like Word's own watermark.
    watermark: bool,
}

/// The watermark or the line `fragment` (one `<w:pict>`) is.
pub(crate) fn read(fragment: &[u8]) -> Option<PageVml> {
    if !fragment.starts_with(b"<w:pict") {
        return None;
    }
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut shape: Option<Shape> = None;
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Eof => return None,
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                b"v:rect" if on(attr(&e, b"o:hr")) => return Some(PageVml::Line(line(&e))),
                b"v:shape" => {
                    let c = attr(&e, b"fillcolor").and_then(|c| vml_color(&c));
                    let [r, g, b, _] = c.unwrap_or([255, 255, 255, 255]);
                    shape = Some(Shape {
                        style: style_of(&e),
                        color: [r, g, b],
                        alpha: 255,
                        watermark: attr(&e, b"id")
                            .is_some_and(|id| id.contains(TEXT_WATERMARK_NAME)),
                    });
                }
                b"v:fill" => {
                    if let (Some(s), Some(a)) = (
                        &mut shape,
                        attr(&e, b"opacity").as_deref().and_then(opacity),
                    ) {
                        s.alpha = a;
                    }
                }
                b"v:textpath" => {
                    if let (Some(s), Some(text)) = (&shape, attr(&e, b"string")) {
                        return watermark(fragment, s, &text, &style_of(&e));
                    }
                }
                _ => {}
            },
            Event::End(e) if e.name().as_ref() == b"v:shape" => shape = None,
            _ => {}
        }
        buf.clear();
    }
}

fn watermark(fragment: &[u8], s: &Shape, text: &str, font: &[(String, String)]) -> Option<PageVml> {
    /* A WordArt shape that flows with the text is no watermark. */
    let absolute = get(&s.style, "position").is_some_and(|p| p.eq_ignore_ascii_case("absolute"));
    let (w, h) = (emu(&s.style, "width")?, emu(&s.style, "height")?);
    if !absolute || w <= 0 || h <= 0 || text.trim().is_empty() {
        return None;
    }
    let [r, g, b] = s.color;
    let bold = get(font, "font-weight").is_some_and(|v| v.eq_ignore_ascii_case("bold"));
    let italic = get(font, "font-style").is_some_and(|v| v.eq_ignore_ascii_case("italic"));
    let w = Watermark {
        text: text.chars().take(MAX_WATERMARK_CHARS).collect(),
        font: get(font, "font-family")
            .map(|f| f.trim_matches(['"', '\'']).to_string())
            .unwrap_or_default(),
        bold,
        italic,
        color: [r, g, b, s.alpha],
        width_emu: w,
        height_emu: h,
        rotation: get(&s.style, "rotation")
            .map(|v| vml_angle(v, || "v:shape/@style rotation".to_string()))
            .unwrap_or(0),
        word_art: !s.watermark,
    };
    /* WordArt stands anywhere, and text can run around it. */
    let placed = vml_patch::look(fragment, (0, 0)).filter(|_| w.word_art);
    let placed = placed.and_then(|look| look.anchor);
    let anchor = placed.unwrap_or_else(|| Box::new(anchor(&s.style)));
    Some(PageVml::Watermark(w, anchor))
}

/// Issue #934 - where the absolutely placed VML picture with this `style`
/// attribute stands.
pub(crate) fn picture_anchor(style: &str) -> FloatAnchor {
    anchor(&declarations(style))
}

fn anchor(style: &[(String, String)]) -> FloatAnchor {
    let mut a = watermark_anchor();
    a.position_h.relative_from = match get(style, "mso-position-horizontal-relative") {
        Some("margin") => HRelativeFrom::Margin,
        Some("page") => HRelativeFrom::Page,
        Some("char") => HRelativeFrom::Character,
        _ => HRelativeFrom::Column,
    };
    a.position_h.offset = match get(style, "mso-position-horizontal") {
        Some("left") => FloatOffset::Align(FloatAlign::Left),
        Some("center") => FloatOffset::Align(FloatAlign::Center),
        Some("right") => FloatOffset::Align(FloatAlign::Right),
        Some("inside") => FloatOffset::Align(FloatAlign::Inside),
        Some("outside") => FloatOffset::Align(FloatAlign::Outside),
        _ => FloatOffset::Emu(offset(style, "margin-left")),
    };
    a.position_v.relative_from = match get(style, "mso-position-vertical-relative") {
        Some("margin") => VRelativeFrom::Margin,
        Some("page") => VRelativeFrom::Page,
        Some("line") => VRelativeFrom::Line,
        _ => VRelativeFrom::Paragraph,
    };
    a.position_v.offset = match get(style, "mso-position-vertical") {
        Some("top") => FloatOffset::Align(FloatAlign::Top),
        Some("center") => FloatOffset::Align(FloatAlign::Center),
        Some("bottom") => FloatOffset::Align(FloatAlign::Bottom),
        Some("inside") => FloatOffset::Align(FloatAlign::Inside),
        Some("outside") => FloatOffset::Align(FloatAlign::Outside),
        _ => FloatOffset::Emu(offset(style, "margin-top")),
    };
    /* A shape in front of the text says so with a positive z-index. */
    a.behind_doc =
        get(style, "z-index").is_none_or(|z| z.parse::<i64>().is_ok_and(|z| z < 0) || z == "auto");
    a
}

/// Word's own reading of the width (issue #860): the percentage when there
/// is one, the width of the style only beside `o:hrpct="0"`, else the whole
/// line.
fn line(e: &BytesStart<'_>) -> HorizontalLine {
    let style = style_of(e);
    let stock = HorizontalLine::default();
    let pct = attr(e, b"o:hrpct").and_then(|v| v.trim().parse::<f32>().ok());
    let width = match pct {
        Some(p) if p > 0.0 => HorizontalLineWidth::PerMille(p.min(1000.0).round() as u32),
        Some(_) => match emu(&style, "width").filter(|w| *w > 0) {
            Some(w) => HorizontalLineWidth::Emu(w),
            None => HorizontalLineWidth::Full,
        },
        None => HorizontalLineWidth::Full,
    };
    HorizontalLine {
        width,
        height_emu: emu(&style, "height")
            .filter(|h| *h > 0)
            .unwrap_or(stock.height_emu),
        align: match attr(e, b"o:hralign").as_deref().map(str::trim) {
            Some("center") => HorizontalLineAlign::Center,
            Some("right") => HorizontalLineAlign::Right,
            _ => HorizontalLineAlign::Left,
        },
        color: attr(e, b"fillcolor")
            .and_then(|c| vml_color(&c))
            .map_or(stock.color, |[r, g, b, _]| [r, g, b]),
    }
}

/// `true` when `source` still says what `obj` is.
pub(crate) fn is_current(obj: &InlineObject, source: &[u8]) -> bool {
    match (read(source), &obj.kind) {
        (Some(PageVml::Watermark(w, a)), InlineKind::Watermark(live)) => {
            w == **live && obj.anchor.as_deref() == Some(&*a)
        }
        (Some(PageVml::Line(l)), InlineKind::HorizontalLine(live)) => l == *live,
        _ => false,
    }
}

const NS: &str = concat!(
    " xmlns:v=\"urn:schemas-microsoft-com:vml\"",
    " xmlns:o=\"urn:schemas-microsoft-com:office:office\"",
    " xmlns:w10=\"urn:schemas-microsoft-com:office:word\"",
);

/// The text path shape type of a watermark, as Word declares it.
const TEXT_PATH_TYPE: &str = concat!(
    r##"<v:shapetype id="_x0000_t136" coordsize="21600,21600" o:spt="136" adj="10800" "##,
    r##"path="m@7,l@8,m@5,21600l@6,21600e"><v:formulas><v:f eqn="sum #0 0 10800"/>"##,
    r##"<v:f eqn="prod #0 2 1"/><v:f eqn="sum 21600 0 @1"/><v:f eqn="sum 0 0 @2"/>"##,
    r##"<v:f eqn="sum 21600 0 @3"/><v:f eqn="if @0 @3 0"/><v:f eqn="if @0 21600 @1"/>"##,
    r##"<v:f eqn="if @0 0 @2"/><v:f eqn="if @0 @4 21600"/><v:f eqn="mid @5 @6"/>"##,
    r##"<v:f eqn="mid @8 @5"/><v:f eqn="mid @7 @8"/><v:f eqn="mid @6 @7"/>"##,
    r##"<v:f eqn="sum @6 0 @5"/></v:formulas><v:path textpathok="t" o:connecttype="custom" "##,
    r##"o:connectlocs="@9,0;@10,10800;@11,21600;@12,10800" o:connectangles="270,180,90,0"/>"##,
    r##"<v:textpath on="t" fitshape="t"/><v:handles><v:h position="#0,bottomRight" "##,
    r##"xrange="6629,14971"/></v:handles><o:lock v:ext="edit" text="t" shapetype="t"/>"##,
    r##"</v:shapetype>"##,
);

fn pt(emu: i64) -> String {
    let v = emu as f64 / engine::EMU_PER_PT as f64;
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn escaped(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    crate::writer::push_escaped_attr(v, &mut out);
    out
}

/// The `<w:pict>` of an object that has no current source element. `id` is
/// what keeps the shapes of one package apart. `None` for any other kind.
pub(crate) fn element(obj: &InlineObject, id: u32) -> Option<String> {
    match &obj.kind {
        InlineKind::Watermark(w) if w.word_art => {
            /* The same where it stands. */
            let stock = watermark_element(w, id);
            let was = vml_patch::look(stock.as_bytes(), (w.width_emu, w.height_emu));
            let placed = was.and_then(|was| {
                let now = Look {
                    anchor: obj.anchor.clone(),
                    ..was.clone()
                };
                vml_patch::patch(&stock, &was, &now)
            });
            Some(placed.unwrap_or(stock))
        }
        InlineKind::Watermark(w) => Some(watermark_element(w, id)),
        InlineKind::HorizontalLine(l) => Some(line_element(l, id)),
        _ => None,
    }
}

/// A watermark in the middle of the margins (the only place Word puts one).
fn watermark_element(w: &Watermark, id: u32) -> String {
    let [r, g, b, a] = w.color;
    let rotation = match w.rotation {
        0 => String::new(),
        n => format!("rotation:{};", pt_free(f64::from(n) / 60_000.0)),
    };
    let fill = if a == 255 {
        String::new()
    } else {
        format!(
            "<v:fill opacity=\"{}\"/>",
            pt_free((f64::from(a) / 255.0 * 100.0).round() / 100.0)
        )
    };
    let name = if w.word_art {
        "WordArt"
    } else {
        TEXT_WATERMARK_NAME
    };
    let mut font = format!("font-family:\"{}\";font-size:1pt", w.font);
    if w.bold {
        font.push_str(";font-weight:bold");
    }
    if w.italic {
        font.push_str(";font-style:italic");
    }
    format!(
        "<w:pict{NS}>{TEXT_PATH_TYPE}{} fillcolor=\"#{r:02x}{g:02x}{b:02x}\" stroked=\"f\">\
{fill}<v:textpath style=\"{}\" string=\"{}\"/>{IN_THE_MARGINS}</v:shape></w:pict>",
        shape_head(name, id, 136, (w.width_emu, w.height_emu), &rotation),
        escaped(&font),
        escaped(&w.text),
    )
}

/// The start tag of a watermark's shape in the middle of the margins, up to
/// the attributes of its kind.
fn shape_head(name: &str, id: u32, spt: u32, (w, h): (i64, i64), turn: &str) -> String {
    format!(
        "<v:shape id=\"{name}{id}\" o:spid=\"_x0000_s{}\" type=\"#_x0000_t{spt}\" \
style=\"position:absolute;margin-left:0;margin-top:0;width:{}pt;height:{}pt;{turn}\
z-index:-251658240;mso-position-horizontal:center;mso-position-horizontal-relative:margin;\
mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\"",
        2048 + id,
        pt(w),
        pt(h),
    )
}

const IN_THE_MARGINS: &str = "<w10:wrap anchorx=\"margin\" anchory=\"margin\"/>";

/// The shape type of a picture, as Word declares it.
pub(crate) const PICTURE_TYPE: &str = concat!(
    r##"<v:shapetype id="_x0000_t75" coordsize="21600,21600" o:spt="75" o:preferrelative="t" "##,
    r##"path="m@4@5l@4@11@9@11@9@5xe" filled="f" stroked="f"><v:stroke joinstyle="miter"/>"##,
    r##"<v:formulas><v:f eqn="if lineDrawn pixelLineWidth 0"/><v:f eqn="sum @0 1 0"/>"##,
    r##"<v:f eqn="sum 0 0 @1"/><v:f eqn="prod @2 1 2"/><v:f eqn="prod @3 21600 pixelWidth"/>"##,
    r##"<v:f eqn="prod @3 21600 pixelHeight"/><v:f eqn="sum @0 0 1"/><v:f eqn="prod @6 1 2"/>"##,
    r##"<v:f eqn="prod @7 21600 pixelWidth"/><v:f eqn="sum @8 21600 0"/>"##,
    r##"<v:f eqn="prod @7 21600 pixelHeight"/><v:f eqn="sum @10 21600 0"/></v:formulas>"##,
    r##"<v:path o:extrusionok="f" gradientshapeok="t" o:connecttype="rect"/>"##,
    r##"<o:lock v:ext="edit" aspectratio="t"/></v:shapetype>"##,
);

/// Issue #934 — the `<w:pict>` of a picture watermark made here. `None` for
/// any other picture, and for one that says more than Word's own does (it was
/// moved, turned, cropped or described): that one is written as a drawing,
/// under the same name.
pub(crate) fn picture_watermark(obj: &InlineObject, id: impl FnOnce() -> u32) -> Option<String> {
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        framing,
        ..
    } = &obj.kind
    else {
        return None;
    };
    as_watermark(obj).filter(|_| obj.source_xml.is_none())?;
    let place = FloatAnchor {
        doc_pr_xml: obj.anchor.as_ref()?.doc_pr_xml.clone(),
        ..watermark_anchor()
    };
    let look = ImageFraming {
        washout: framing.washout,
        ..Default::default()
    };
    let described = |a: engine::AltText| !a.text.is_empty() || a.decorative == Some(true);
    if obj.anchor.as_deref() != Some(&place)
        || *framing != look
        || obj.alt_text().is_some_and(described)
    {
        return None;
    }
    let pale = if framing.washout {
        " gain=\"19661f\" blacklevel=\"22938f\""
    } else {
        ""
    };
    Some(format!(
        "<w:pict{NS}>{PICTURE_TYPE}{}><v:imagedata r:id=\"{}\" o:title=\"\"{pale}/>\
{IN_THE_MARGINS}</v:shape></w:pict>",
        shape_head(
            PICTURE_WATERMARK_NAME,
            id(),
            75,
            (*width_emu, *height_emu),
            ""
        ),
        escaped(rel_id),
    ))
}

fn pt_free(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn line_element(l: &HorizontalLine, id: u32) -> String {
    let [r, g, b] = l.color;
    let (width, pct) = match l.width {
        HorizontalLineWidth::Full => ("0".to_string(), String::new()),
        HorizontalLineWidth::PerMille(n) => ("0".to_string(), format!(" o:hrpct=\"{n}\"")),
        HorizontalLineWidth::Emu(e) => (format!("{}pt", pt(e)), " o:hrpct=\"0\"".to_string()),
    };
    let align = match l.align {
        HorizontalLineAlign::Left => "",
        HorizontalLineAlign::Center => " o:hralign=\"center\"",
        HorizontalLineAlign::Right => " o:hralign=\"right\"",
    };
    format!(
        "<w:pict{NS}><v:rect id=\"_x0000_i{}\" style=\"width:{width};height:{}pt\"{pct}{align} \
o:hrstd=\"t\" o:hr=\"t\" fillcolor=\"#{r:02x}{g:02x}{b:02x}\" stroked=\"f\"/></w:pict>",
        1024 + id,
        pt(l.height_emu),
    )
}
