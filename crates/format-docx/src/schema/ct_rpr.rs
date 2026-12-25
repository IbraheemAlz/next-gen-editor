//! `CT_RPr` (run properties) — read-side helpers.
//!
//! Each `<w:r>`'s `<w:rPr>` element holds the run-level character formatting.
//! `apply_rpr` folds one child element into an accumulating `SpanStyle`. The
//! same helpers serve the paragraph-mark `<w:pPr>/<w:rPr>` (Phase 2) and
//! `styles.xml`'s `<w:style>/<w:rPr>` (Phase 3); kept here so the cascade
//! resolver can reuse them without depending on `parts::document`.

use crate::error::{DocxWarning, warn};
use crate::schema::ct_shd::read_shd;
use crate::schema::grab_bag::NamespaceScope;
use crate::schema::measure::describe;
use engine::text_ground::{AUTOMATIC, highlight_color};
use engine::{EmphasisMark, FontFamily, GrabBag, SpanStyle, UnderlineStyle, VertAlign};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// Issue #84 — `true` for every `<w:rPr>` child the model expresses (the
/// arms of [`apply_rpr`] plus `<w:rStyle>`, which the part parsers fold
/// through the character-style cascade). Everything else is captured
/// verbatim into the run's grab bag.
pub fn rpr_child_is_modeled(name: &[u8]) -> bool {
    matches!(
        name,
        b"w:rStyle"
            | b"w:rFonts"
            | b"w:b"
            | b"w:bCs"
            | b"w:i"
            | b"w:iCs"
            | b"w:caps"
            | b"w:smallCaps"
            | b"w:strike"
            | b"w:dstrike"
            | b"w:outline"
            | b"w:shadow"
            | b"w:emboss"
            | b"w:imprint"
            | b"w:bdr"
            | b"w:em"
            | b"w:vanish"
            | b"w:color"
            | b"w:spacing"
            | b"w:w"
            | b"w:position"
            | b"w:sz"
            | b"w:szCs"
            | b"w:highlight"
            | b"w:u"
            | b"w:shd"
            | b"w:vertAlign"
            | b"w:rtl"
    )
}

/// The unmodeled children that are read too: [`apply_rpr`] keeps a copy for
/// layout (hyphenation, issue #326; what a run asks of its font, issue #912),
/// the bytes ride the grab bag. They are the writer's only source, but for
/// kerning and ligatures a person set.
pub fn rpr_child_is_read(name: &[u8]) -> bool {
    matches!(
        name,
        b"w:lang"
            | b"w:kern"
            | b"w14:ligatures"
            | b"w14:numForm"
            | b"w14:numSpacing"
            | b"w14:stylisticSets"
            | b"w14:cntxtAlts"
    )
}

/// The sets a whole `<w14:stylisticSets>` names, whose children switch them on.
pub(crate) fn stylistic_sets(element: &[u8]) -> u32 {
    let mut reader = quick_xml::reader::Reader::from_reader(element);
    let mut buf = Vec::new();
    let mut ids: Vec<u32> = Vec::new();
    while let Ok(event) = reader.read_event_into(&mut buf) {
        use quick_xml::events::Event;
        match event {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w14:styleSet" => {
                let id = attr_val(&e, b"w14:id");
                let id: Option<u32> = id.and_then(|v| v.trim().parse().ok());
                let off = attr_val(&e, b"w14:val");
                let on = !matches!(off.as_deref(), Some("0" | "false" | "off"));
                let room = ids.len() < 64;
                ids.extend(id.filter(|_| on && room));
            }
            _ => {}
        }
        buf.clear();
    }
    engine::Typography::sets_of(ids.into_iter())
}

/// Issue #84 — rank of a `<w:rPr>` child in the `EG_RPrBase` listing
/// (ECMA-376 §17.3.2). The Transitional schema declares the group as an
/// unbounded choice, so any order validates; Word nonetheless writes the
/// listed order and `<w:rPrChange>` last, and the writer reproduces that
/// when it interleaves grab-bag fragments with the modeled children.
/// Unknown / foreign-namespace children rank just before the change
/// record.
pub fn rpr_child_rank(name: &[u8]) -> u16 {
    const ORDER: &[&[u8]] = &[
        b"w:rStyle",
        b"w:rFonts",
        b"w:b",
        b"w:bCs",
        b"w:i",
        b"w:iCs",
        b"w:caps",
        b"w:smallCaps",
        b"w:strike",
        b"w:dstrike",
        b"w:outline",
        b"w:shadow",
        b"w:emboss",
        b"w:imprint",
        b"w:noProof",
        b"w:snapToGrid",
        b"w:vanish",
        b"w:webHidden",
        b"w:color",
        b"w:spacing",
        b"w:w",
        b"w:kern",
        b"w:position",
        b"w:sz",
        b"w:szCs",
        b"w:highlight",
        b"w:u",
        b"w:effect",
        b"w:bdr",
        b"w:shd",
        b"w:fitText",
        b"w:vertAlign",
        b"w:rtl",
        b"w:cs",
        b"w:em",
        b"w:lang",
        b"w:eastAsianLayout",
        b"w:specVanish",
        b"w:oMath",
    ];
    schema_rank(ORDER, name, b"w:rPrChange")
}

/// Shared rank lookup: position in `order`, `u16::MAX` for the
/// change-tracking tail element, `u16::MAX - 1` for anything unknown (so
/// foreign-namespace extensions land after every schema child but before
/// the `*Change` record, matching Word's own layout).
pub(crate) fn schema_rank(order: &[&[u8]], name: &[u8], change_elem: &[u8]) -> u16 {
    if name == change_elem {
        return u16::MAX;
    }
    order
        .iter()
        .position(|n| *n == name)
        .map_or(u16::MAX - 1, |i| i as u16)
}

/// Issue #84 — fold the top-level children of a captured `<w:rPr>…</w:rPr>`
/// fragment into `style` through [`apply_rpr`]. Used for the
/// paragraph-mark run properties ([`mark_rpr_style`]): the whole element
/// rides the paragraph's grab bag for round-trip, while its modeled
/// children are the mark's style (issue #369 — the mark's only: they
/// never seed the paragraph's runs), the character style `<w:rStyle>` names
/// included (issue #801). Nested subtrees (`<w:rPrChange>`)
/// are skipped so the recorded *previous* formatting never overrides
/// the live one.
pub fn fold_rpr_fragment(fragment: &[u8], style: &mut SpanStyle) {
    let fold = |e: &BytesStart<'_>, style: &mut SpanStyle| match e.name().as_ref() {
        b"w:rStyle" => style.char_style = attr_val(e, b"w:val"),
        name => apply_rpr(name, e, style),
    };
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0u32;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if depth == 1 {
                    fold(&e, style);
                    let end = e.to_end().into_owned();
                    let mut skip = Vec::new();
                    if reader.read_to_end_into(end.name(), &mut skip).is_err() {
                        break;
                    }
                } else {
                    depth += 1;
                }
            }
            Ok(Event::Empty(e)) if depth == 1 => fold(&e, style),
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
}

/// Issue #293 — the paragraph mark's run properties
/// (`engine::Paragraph::mark_style`) a captured `<w:pPr>/<w:rPr>`
/// fragment spells: its top-level children folded through
/// [`apply_rpr`], the character style it names (issue #801), and, like the
/// look of a run, the unmodeled ones in the grab bag (issue #372). The reader
/// models the mark with it and the writer verifies the fragment against the
/// live mark with it, so the two can never disagree.
pub fn mark_rpr_style(fragment: &[u8]) -> SpanStyle {
    let mut style = SpanStyle::default();
    fold_rpr_fragment(fragment, &mut style);
    let fragments = unmodeled_rpr_children(fragment);
    style.grab_bag = (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments }));
    style
}

/// Issue #293 — the top-level children of a captured `<w:rPr>` fragment
/// the model has no field for (everything outside
/// [`apply_rpr`]'s arms and `<w:rStyle>`: `<w:lang>`, `<w:cs>`, foreign
/// extensions), verbatim, in source order, each with the namespaces the
/// `<w:rPr>` declares for it: it goes to a run, or to another mark. (The
/// `<w:rPrChange>` history of a mark is lifted out at read since issue #372
/// and re-injected by the writer.)
fn unmodeled_rpr_children(fragment: &[u8]) -> Vec<Vec<u8>> {
    let kept = |name: &[u8]| !rpr_child_is_modeled(name);
    let mut declared = NamespaceScope::default();
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut depth = 0u32;
    let mut out = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if depth == 1 => {
                let keep = kept(e.name().as_ref());
                let end = e.to_end().into_owned();
                let mut skip = Vec::new();
                if reader.read_to_end_into(end.name(), &mut skip).is_err() {
                    break;
                }
                if keep {
                    let stop = reader.buffer_position() as usize;
                    out.push(declared.bound(&fragment[start..stop]));
                }
            }
            Ok(Event::Start(e)) => {
                declared = NamespaceScope::from_root(&e);
                depth += 1;
            }
            Ok(Event::Empty(e)) if depth == 1 && kept(e.name().as_ref()) => {
                let stop = reader.buffer_position() as usize;
                out.push(declared.bound(&fragment[start..stop]));
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Value of attribute `key` on a start/empty tag, unescaped.
pub fn attr_val(e: &BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// A 6-hex-digit `RRGGBB` colour → opaque RGBA. `auto` / malformed → `None`.
pub fn parse_hex_color(v: &str) -> Option<[u8; 4]> {
    let v = v.trim();
    if v.len() != 6 {
        return None;
    }
    let d = |i: usize| u8::from_str_radix(v.get(i..i + 2)?, 16).ok();
    Some([d(0)?, d(2)?, d(4)?, 255])
}

/// The colour a `<w:color w:val>` says. `auto` is a value like any other (issue
/// #1070, ECMA-376 §17.3.2.6): it covers what a style gives.
fn text_color(v: &str) -> Option<[u8; 4]> {
    let auto = v.trim().eq_ignore_ascii_case("auto");
    parse_hex_color(v).or(auto.then_some(AUTOMATIC))
}

pub fn family_from_docx(name: &str) -> Option<FontFamily> {
    /* Issue #23 — resolve the three seed faces by name and preserve every
    other `<w:rFonts w:ascii>` value as a `Custom` face (verbatim display
    string + slugified resolution id), so a custom font both renders (when
    its id is loaded) and round-trips byte-identically. `None` only for an
    empty name, which then parks in `raw_font_family`. */
    FontFamily::from_display_name(name)
}

/// `<w:sz>` / `<w:szCs>` `w:val` (half-points) as points.
///
/// Issue #501 - clamped into what Word shows, `0.5..=1638` pt
/// ([`engine::clamp_font_size_pt`]: `w:val` 1..=3276, and 0 is shown like 1,
/// issue #1039) so a hostile `w:val="4294967295"` (2.1 billion pt) never
/// reaches layout; a clamped value is reported as
/// [`DocxWarning::MeasureClamped`] (in twips, like every measure; the source
/// bytes are kept).
fn half_points(e: &BytesStart) -> Option<f32> {
    let raw = attr_val(e, b"w:val")?;
    let half_pts = match raw.trim().parse::<u32>() {
        Ok(n) => n,
        /* A digit string past `u32` is a size, just an absurd one: clamp
        it like any other rather than dropping it unreported. */
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => u32::MAX,
        Err(_) => return None,
    };
    let pt = (half_pts as f32) / 2.0;
    let clamped = engine::clamp_font_size_pt(pt);
    if clamped != pt {
        warn(DocxWarning::MeasureClamped {
            attr: describe(e, b"w:val"),
            value: raw,
            twips: (f64::from(clamped) * 20.0).round() as i64,
        });
    }
    Some(clamped)
}

/// Issue #855 — the `w:val` of `<w:spacing>` / `<w:position>`: a signed
/// count of the unit a point has `per_pt` of, or a length with its unit
/// (`"1pt"`, ISO 29500 strict), inside what Word accepts.
fn char_measure(e: &BytesStart, per_pt: f64) -> Option<i32> {
    let raw = attr_val(e, b"w:val")?;
    let raw = raw.trim();
    let value = match raw.parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            let at = raw.find(|c: char| c.is_ascii_alphabetic())?;
            let (number, unit) = raw.split_at(at);
            let pt = match unit {
                "pt" => 1.0,
                "in" => 72.0,
                "cm" => 72.0 / 2.54,
                "mm" => 72.0 / 25.4,
                "pc" | "pi" => 12.0,
                _ => return None,
            };
            number.trim().parse::<f64>().ok()? * pt * per_pt
        }
    };
    let max = f64::from(engine::MAX_CHAR_OFFSET_PT) * per_pt;
    value
        .is_finite()
        .then(|| value.round().clamp(-max, max) as i32)
}

/// An OOXML toggle property: bare `<w:b/>` is on; `<w:b w:val="false"/>` off.
pub fn toggle_on(e: &BytesStart) -> bool {
    attr_val(e, b"w:val").is_none_or(|v| on_off(&v))
}

/// The ST_OnOff reading of an attribute that is there.
pub fn on_off(v: &str) -> bool {
    !matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "off")
}

/// Fold one `<w:rPr>` child element into the run's accumulating style.
pub fn apply_rpr(name: &[u8], e: &BytesStart, style: &mut SpanStyle) {
    match name {
        b"w:b" => style.bold = Some(toggle_on(e)),
        /* Issue #104 — the complex-script twins Word bolds / italicizes
        Arabic, Hebrew, Thai, … text by. */
        b"w:bCs" => style.bold_cs = Some(toggle_on(e)),
        b"w:i" => style.italic = Some(toggle_on(e)),
        b"w:iCs" => style.italic_cs = Some(toggle_on(e)),
        b"w:strike" => style.strike = Some(toggle_on(e)),
        /* Issues #1208 / #912 — what is drawn at the letters. */
        b"w:dstrike" => style.letters.double_strike = Some(toggle_on(e)),
        b"w:outline" => style.letters.outline = Some(toggle_on(e)),
        b"w:shadow" => style.letters.shadow = Some(toggle_on(e)),
        b"w:emboss" => style.letters.emboss = Some(toggle_on(e)),
        b"w:imprint" => style.letters.imprint = Some(toggle_on(e)),
        b"w:bdr" => {
            style.letters.border = crate::schema::ct_pbdr::parse_pbdr_stroke(e).map(Box::new);
        }
        b"w:em" => {
            let mark = attr_val(e, b"w:val").and_then(|v| EmphasisMark::from_token(&v));
            style.letters.emphasis = mark;
        }
        b"w:caps" => style.caps = Some(toggle_on(e)),
        b"w:smallCaps" => style.small_caps = Some(toggle_on(e)),
        /* Issue #857 — hidden text. `<w:webHidden/>` (hidden in the web
        layout only: Word puts it on a TOC's page numbers) and
        `<w:specVanish/>` (a style separator's mark, always beside
        `<w:vanish/>`) hide nothing here and ride the grab bag. */
        b"w:vanish" => style.vanish = Some(toggle_on(e)),
        /* Issue #852 — right-to-left text (`<w:cs/>` rides the grab bag). */
        b"w:rtl" => style.rtl = Some(toggle_on(e)),
        /* Issue #855 — character spacing, scale, position. */
        b"w:spacing" => {
            if let Some(v) = char_measure(e, 20.0) {
                style.advanced.spacing_twips = Some(v);
            }
        }
        b"w:position" => {
            if let Some(v) = char_measure(e, 2.0) {
                style.advanced.position_half_pt = Some(v);
            }
        }
        b"w:w" => {
            /* A percentage, spelled `150` or `150%`. */
            let raw = attr_val(e, b"w:val");
            let pct = raw
                .as_deref()
                .and_then(|v| v.trim().trim_end_matches('%').parse::<f64>().ok());
            if let Some(v) = pct.and_then(engine::said_char_scale) {
                style.advanced.scale_pct = Some(v);
            }
        }
        b"w:vertAlign" => {
            /* Audit gap A.M1 — `<w:vertAlign w:val="superscript|subscript|
            baseline"/>`. Unknown values collapse to `Baseline` (defensive). */
            style.vert_align = Some(match attr_val(e, b"w:val").as_deref().map(str::trim) {
                Some("superscript") => VertAlign::Superscript,
                Some("subscript") => VertAlign::Subscript,
                _ => VertAlign::Baseline,
            });
        }
        b"w:u" => {
            /* `<w:u/>` (no `w:val`) → single. `<w:u w:val="none"/>` → none,
            preserved so it can override an inherited underline. A kind
            nobody knows is a single line. */
            let kind = attr_val(e, b"w:val").map(|v| UnderlineStyle::from_token(&v));
            style.underline = Some(kind.unwrap_or(UnderlineStyle::Single));
            /* Issue #1208 — its own colour. */
            if let Some(color) = attr_val(e, b"w:color") {
                style.letters.line_color = text_color(&color);
            }
            style.letters.line_color_theme = crate::parts::theme::theme_color_ref(e);
        }
        b"w:color" => {
            style.color = attr_val(e, b"w:val").and_then(|v| text_color(&v));
            /* Issue #355 — the theme colour layout resolves through. */
            style.color_theme = crate::parts::theme::theme_color_ref(e);
        }
        b"w:highlight" => {
            style.highlight = attr_val(e, b"w:val").and_then(|v| highlight_color(&v));
        }
        b"w:shd" => {
            let (fill, pattern) = read_shd(e);
            /* `nil` says nothing: a style's shading shows through it
            (measured in Word for the web, 2026-12-24). */
            let pattern = pattern.filter(|p| fill.is_some() || p.val != "nil");
            (style.bg_color, style.bg_pattern) = (fill, pattern.map(Box::new));
        }
        b"w:rFonts" => {
            /* Audit gap A.M2 — accept ANY font name, not just the
            three the engine has loaded. Resolved names hit
            `font_family`; unresolved names park in `raw_font_family`
            so the writer round-trips them verbatim (Word reopens with
            the original face the author chose). The Latin theme
            attributes (`asciiTheme` / `hAnsiTheme`) still park in the
            legacy single-slot `font_theme`; every slot's binding rides
            `font_bindings` (issue #355), which the writer prefers. */
            let name = attr_val(e, b"w:ascii").or_else(|| attr_val(e, b"w:hAnsi"));
            let own = name.as_deref().and_then(family_from_docx);
            if let Some(n) = name {
                match own.clone() {
                    Some(fam) => style.font_family = Some(fam),
                    None => style.raw_font_family = Some(n),
                }
            }
            let theme = attr_val(e, b"w:asciiTheme").or_else(|| attr_val(e, b"w:hAnsiTheme"));
            if let Some(t) = theme {
                style.font_theme = Some(t);
            }
            /* Issue #249 — the complex-script slot stays apart: an
            Arabic run naming `w:ascii="Times New Roman"
            w:cs="Simplified Arabic"` shapes its Latin with the first and
            its Arabic with the second (`w:cs` alone no longer becomes the
            Latin face either). Of `w:hint` only `eastAsia` is read, with
            the bindings (issue #1235) — the writer carries the other values
            over from the source element. */
            let cs_family = attr_val(e, b"w:cs").and_then(|n| family_from_docx(&n));
            let cs_modeled = cs_family.is_some();
            if let Some(fam) = cs_family {
                style.font_family_cs = Some(fam);
            }
            /* Issue #355 — the per-slot bindings layout resolves through
            (name vs theme reference per ascii / hAnsi / eastAsia / cs);
            `w:cstheme` lives only here, on the `cs` slot. */
            style.font_bindings = crate::parts::theme::rfonts_bindings(e, own.as_ref(), cs_modeled);
        }
        /* `<w:sz w:val="N"/>` and `<w:szCs w:val="N"/>` — N is half-points
        (Word's native encoding; `w:val="24"` = 12 pt). `w:sz` sizes the
        Latin (ASCII + high-ANSI) characters, `w:szCs` the complex-script
        ones (Arabic, Hebrew, Thai, …). Issue #359 — two slots: Arabic
        documents routinely carry `w:sz="22" w:szCs="28"` on one run, and
        folding both into one size laid the Latin text out at 14 pt. */
        b"w:sz" => {
            if let Some(pt) = half_points(e) {
                style.font_size = Some(pt);
            }
        }
        b"w:szCs" => {
            if let Some(pt) = half_points(e) {
                style.font_size_cs = Some(pt);
            }
        }
        /* Issue #326 — READ-ONLY: `<w:lang>` stays an unmodeled child
        (`rpr_child_is_modeled`), so the element of a run rides the grab bag
        and is never regenerated; the typed copy feeds hyphenation, cascades
        through docDefaults → styles → runs, and is what a style says that was
        changed or made here (#1375). */
        b"w:lang" => {
            let attr = |k: &[u8]| attr_val(e, k).filter(|v| !v.trim().is_empty());
            let lang = engine::Lang {
                val: attr(b"w:val"),
                bidi: attr(b"w:bidi"),
                east_asia: attr(b"w:eastAsia"),
            };
            style.lang = (lang != engine::Lang::default()).then(|| Box::new(lang));
        }
        /* Issue #912 — READ-ONLY, the same way. */
        b"w:kern" => {
            if let Some(from) = char_measure(e, 2.0) {
                style.typography.kern_from_half_pt = Some(from.max(0) as u16);
            }
        }
        b"w14:ligatures" => {
            let kinds = attr_val(e, b"w14:val").unwrap_or_default();
            style.typography.ligatures = Some(engine::Ligatures::from_token(&kinds));
        }
        b"w14:numForm" => {
            style.typography.lining_digits = match attr_val(e, b"w14:val").as_deref() {
                Some("lining") => Some(true),
                Some("oldStyle") => Some(false),
                _ => None,
            };
        }
        b"w14:numSpacing" => {
            style.typography.tabular_digits = match attr_val(e, b"w14:val").as_deref() {
                Some("tabular") => Some(true),
                Some("proportional") => Some(false),
                _ => None,
            };
        }
        b"w14:cntxtAlts" => {
            let off = attr_val(e, b"w14:val");
            let on = !matches!(off.as_deref(), Some("0" | "false" | "off"));
            style.typography.contextual_shapes = Some(on);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #84 — the rank table is the EG_RPrBase listing (+ `rPrChange`
    /// last); every writer-emitted child has a rank, unknowns sort
    /// before the change record.
    #[test]
    fn rpr_ranks_follow_eg_rpr_base_listing() {
        let seq: [&[u8]; 14] = [
            b"w:rStyle",
            b"w:rFonts",
            b"w:b",
            b"w:i",
            b"w:caps",
            b"w:smallCaps",
            b"w:strike",
            b"w:noProof",
            b"w:color",
            b"w:sz",
            b"w:szCs",
            b"w:u",
            b"w:shd",
            b"w:vertAlign",
        ];
        for w in seq.windows(2) {
            assert!(rpr_child_rank(w[0]) < rpr_child_rank(w[1]));
        }
        assert!(rpr_child_rank(b"w:vertAlign") < rpr_child_rank(b"w:lang"));
        assert!(rpr_child_rank(b"w:lang") < rpr_child_rank(b"w:eastAsianLayout"));
        assert!(rpr_child_rank(b"w:eastAsianLayout") < rpr_child_rank(b"w14:glow"));
        assert!(rpr_child_rank(b"w14:glow") < rpr_child_rank(b"w:rPrChange"));
        assert!(rpr_child_is_modeled(b"w:highlight"));
        assert!(rpr_child_is_modeled(b"w:rStyle"));
        assert!(rpr_child_is_modeled(b"w:bCs"));
        assert!(rpr_child_is_modeled(b"w:iCs"));
        for read in [&b"w:lang"[..], b"w:kern", b"w14:ligatures"] {
            assert!(rpr_child_is_read(read) && !rpr_child_is_modeled(read));
        }
    }

    /// Issue #84 — folding a captured paragraph-mark `<w:rPr>` applies
    /// its top-level modeled children and skips nested history.
    #[test]
    fn fold_rpr_fragment_applies_top_level_children_only() {
        let frag = br#"<w:rPr><w:b/><w:sz w:val="28"/><w:rPrChange w:id="1"><w:rPr><w:i/><w:sz w:val="48"/></w:rPr></w:rPrChange></w:rPr>"#;
        let mut style = SpanStyle::default();
        fold_rpr_fragment(frag, &mut style);
        assert_eq!(style.bold, Some(true));
        assert_eq!(style.font_size, Some(14.0));
        assert_eq!(style.italic, None, "nested rPrChange must not apply");
        let mut empty = SpanStyle::default();
        fold_rpr_fragment(b"<w:rPr/>", &mut empty);
        assert_eq!(empty, SpanStyle::default());
    }

    /// Issues #293 / #372 — a mark `<w:rPr>` is read like a run's: the modeled
    /// style (issue #801: its `<w:rStyle>` too), the unmodeled children
    /// verbatim in the bag (nested `<w:rPrChange>` content never folds).
    #[test]
    fn mark_rpr_splits_into_modeled_style_and_unmodeled_children() {
        let frag = br#"<w:rPr><w:rStyle w:val="Strong"/><w:b/><w:lang w:val="en-GB"/><w:sz w:val="20"/><w:rPrChange w:id="1" w:author="A"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr>"#;
        let style = mark_rpr_style(frag);
        assert_eq!(style.bold, Some(true));
        assert_eq!(style.font_size, Some(10.0));
        assert_eq!(style.italic, None, "history never folds");
        assert_eq!(style.char_style.as_deref(), Some("Strong"));
        let kept: Vec<String> = GrabBag::fragments_of(&style.grab_bag)
            .iter()
            .map(|c| String::from_utf8(c.clone()).unwrap())
            .collect();
        assert_eq!(
            kept,
            vec![
                r#"<w:lang w:val="en-GB"/>"#.to_string(),
                r#"<w:rPrChange w:id="1" w:author="A"><w:rPr><w:i/></w:rPr></w:rPrChange>"#
                    .to_string(),
            ]
        );
        assert_eq!(mark_rpr_style(b"<w:rPr/>"), SpanStyle::default());

        /* What the element declares goes along with a child that uses it. */
        let own =
            br#"<w:rPr xmlns:w14="urn:14" xmlns:x="urn:x"><w14:glow w14:rad="1"/><w:cs/></w:rPr>"#;
        assert_eq!(
            GrabBag::fragments_of(&mark_rpr_style(own).grab_bag),
            [
                br#"<w14:glow xmlns:w14="urn:14" w14:rad="1"/>"#.to_vec(),
                b"<w:cs/>".to_vec()
            ]
        );
    }
}
