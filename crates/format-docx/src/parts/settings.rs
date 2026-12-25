//! `word/settings.xml` — the typed read of the settings the engine uses.
//!
//! The part itself rides the package passthrough byte-identical; this is
//! the ONE parse of it (the reader lifts these fields onto
//! `DocumentSettings`, the theme reader and the writer's settings patch,
//! `writer_settings_patch.rs`, re-use it). The writer changes the part
//! only where a toggle it owns differs from what this parse read.

use crate::error::DocxError;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default)]
pub struct SettingsPart {
    /// `<w:defaultTabStop w:val="N"/>` — twips. `None` when absent. Laid
    /// out through `DocumentSettings::default_tab_stop_twips` (issue #639).
    pub default_tab_stop_twips: Option<u32>,
    /// Issue #881 — `<w:decimalSymbol w:val=","/>`: the character in front of
    /// the document's decimals. `None` when absent or no single mark.
    pub decimal_symbol: Option<char>,
    /// `<w:evenAndOddHeaders/>` — Phase 2 audit. Toggle element; when
    /// `true`, even pages should render the `Even` header / footer
    /// slot instead of the `Default`. The paginator consumes this
    /// alongside each section's per-role header table.
    pub even_and_odd_headers: bool,
    /// Issue #354 — `<w:trackRevisions/>`: the document was saved with
    /// Track Changes on (seeds the engine's review mode on open).
    pub track_revisions: bool,
    /// Issue #354 — `<w:mirrorMargins/>`: left / right margins are
    /// inside / outside, swapped on even-numbered pages.
    pub mirror_margins: bool,
    /// Issue #1483 — `<w:ulTrailSpace/>` (a `<w:compat>` child).
    pub ul_trail_space: bool,
    /// Issue #603 — `<w:doNotExpandShiftReturn/>` (a `<w:compat>` child).
    pub do_not_expand_shift_return: bool,
    /// Issue #826 — `<w:doNotUseHTMLParagraphAutoSpacing/>` (a `<w:compat>`
    /// child): neighbouring paragraphs' spacing adds up and automatic gaps
    /// are off.
    pub no_html_auto_spacing: bool,
    /// Issue #610 — `<w:gutterAtTop/>`: the binding gutter widens the top
    /// margin, not a side one.
    pub gutter_at_top: bool,
    /// Issue #860 — `<w:displayBackgroundShape/>`: the page colour shows.
    pub display_background: bool,
    /// Issue #879 — the `w:val` of `<w:compat>`'s `<w:compatSetting
    /// w:name="compatibilityMode">`.
    pub compatibility_mode: Option<u32>,
    /// Issue #80 — document-level `<w:footnotePr>` (position, number
    /// format / start / restart).
    pub footnote_props: engine::NoteProps,
    /// Issue #80 — document-level `<w:endnotePr>`.
    pub endnote_props: engine::NoteProps,
    /// Issue #1263 — the `<w:footnote w:id>` in `<w:footnotePr>`: the stories
    /// of the notes part that are the separators.
    pub footnote_separators: Vec<i32>,
    /// The `<w:endnote w:id>` in `<w:endnotePr>`.
    pub endnote_separators: Vec<i32>,
    /// Issue #355 — `<w:themeFontLang>`: the languages whose scripts pick
    /// the theme's supplemental `<a:font script>` entries.
    pub theme_font_lang: engine::ThemeFontLang,
    /// Issue #355 — `<w:clrSchemeMapping>`: logical theme colour → scheme
    /// slot, attribute local name → value, verbatim.
    pub clr_scheme_mapping: engine::ColorSchemeMapping,
    /// Issue #326 — `<w:autoHyphenation/>`.
    pub auto_hyphenation: bool,
    /// Issue #326 — `<w:hyphenationZone w:val>`, twips.
    pub hyphenation_zone: Option<u32>,
    /// Issue #326 — `<w:consecutiveHyphenLimit w:val>`.
    pub consecutive_hyphen_limit: Option<u32>,
    /// Issue #326 — `<w:doNotHyphenateCaps/>`.
    pub do_not_hyphenate_caps: bool,
    /// Issue #345 — `<w:documentProtection>`, `None` when absent.
    pub protection: Option<engine::DocumentProtection>,
    /// `<w:removePersonalInformation/>`, `<w:removeDateAndTime/>`: what a save
    /// leaves out ([`crate::schema::personal_info`]).
    pub remove_personal_information: bool,
    pub remove_date_and_time: bool,
}

/// The schema allows three (CT_FtnDocProps, CT_EdnDocProps).
const MAX_NAMED_SEPARATORS: usize = 8;

/// Issue #345 — lift `<w:documentProtection>`'s attributes (both the
/// transitional `w:hash` / `w:salt` / `w:cryptSpinCount` /
/// `w:cryptAlgorithmSid` family and the strict `w:hashValue` /
/// `w:saltValue` / `w:spinCount` / `w:algorithmName` one; the strict
/// spelling wins when a writer emits both).
fn document_protection(
    attrs: quick_xml::events::attributes::Attributes<'_>,
) -> engine::DocumentProtection {
    let mut p = engine::DocumentProtection::default();
    let mut sid: Option<String> = None;
    let mut name: Option<String> = None;
    let mut strict_hash: Option<String> = None;
    let mut strict_salt: Option<String> = None;
    let mut strict_spin: Option<u32> = None;
    for a in attrs.flatten() {
        let Ok(v) = a.unescape_value() else { continue };
        let v = v.into_owned();
        match a.key.as_ref() {
            b"w:edit" => p.edit = engine::ProtectionEdit::from_ooxml(v.trim()),
            b"w:enforcement" => {
                p.enforcement =
                    matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on")
            }
            b"w:hash" => p.hash = Some(v),
            b"w:salt" => p.salt = Some(v),
            b"w:cryptSpinCount" => p.spin_count = v.trim().parse().ok(),
            b"w:cryptAlgorithmSid" => sid = Some(v),
            b"w:hashValue" => strict_hash = Some(v),
            b"w:saltValue" => strict_salt = Some(v),
            b"w:spinCount" => strict_spin = v.trim().parse().ok(),
            b"w:algorithmName" => name = Some(v),
            _ => {}
        }
    }
    p.hash = strict_hash.or(p.hash);
    p.salt = strict_salt.or(p.salt);
    p.spin_count = strict_spin.or(p.spin_count);
    p.algorithm = name.or_else(|| sid.map(|s| engine::protection::crypt_algorithm_sid_name(&s)));
    p
}

/// Decode an OOXML toggle attribute (`w:val` "false" / "0" / "off"
/// → off; anything else / absent → on). Mirrors the `toggle_on`
/// helper in `ct_rpr` so behaviour stays consistent without the
/// schema module dependency.
fn toggle_attr(attrs: quick_xml::events::attributes::Attributes<'_>) -> bool {
    attrs
        .flatten()
        .find(|a| a.key.as_ref() == b"w:val")
        .and_then(|a| a.unescape_value().ok())
        .is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "off"))
}

/// Issue #640 — whether the element `name`, `depth` levels below the root, is
/// a setting: a child of the root, where the writer's patch looks for it too,
/// or one of `<w:compat>`'s.
fn is_setting(name: &[u8], depth: usize, in_compat: bool) -> bool {
    let of_compat = matches!(
        name,
        b"w:compatSetting"
            | b"w:ulTrailSpace"
            | b"w:doNotExpandShiftReturn"
            | b"w:doNotUseHTMLParagraphAutoSpacing"
    );
    depth == 1 || depth == 2 && in_compat && of_compat
}

pub fn parse_settings_xml(xml: &[u8]) -> Result<SettingsPart, DocxError> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut out = SettingsPart::default();
    let mut buf = Vec::new();
    /* Issue #80 — which `<w:footnotePr>` / `<w:endnotePr>` container is
    open; leaf children fold into the scoped props. */
    let mut note_scope: Option<engine::NoteKind> = None;
    let mut depth = 0usize;
    let mut in_compat = false;
    loop {
        let evt = reader.read_event_into(&mut buf)?;
        let counts = match &evt {
            Event::Start(e) | Event::Empty(e) => {
                note_scope.is_some() || is_setting(e.name().as_ref(), depth, in_compat)
            }
            _ => true,
        };
        match &evt {
            Event::Start(e) => {
                in_compat |= depth == 1 && e.name().as_ref() == b"w:compat";
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                in_compat &= depth > 1;
            }
            _ => {}
        }
        match evt {
            Event::Start(_) | Event::Empty(_) if !counts => {}
            Event::Start(e) if e.name().as_ref() == b"w:footnotePr" => {
                note_scope = Some(engine::NoteKind::Footnote);
            }
            Event::Start(e) if e.name().as_ref() == b"w:endnotePr" => {
                note_scope = Some(engine::NoteKind::Endnote);
            }
            Event::End(e) if matches!(e.name().as_ref(), b"w:footnotePr" | b"w:endnotePr") => {
                note_scope = None;
            }
            Event::Empty(e) | Event::Start(e) if note_scope.is_some() => {
                let (props, named, separator): (_, _, &[u8]) = match note_scope {
                    Some(engine::NoteKind::Footnote) => (
                        &mut out.footnote_props,
                        &mut out.footnote_separators,
                        b"w:footnote",
                    ),
                    _ => (
                        &mut out.endnote_props,
                        &mut out.endnote_separators,
                        b"w:endnote",
                    ),
                };
                let name = e.name();
                if name.as_ref() != separator {
                    crate::parts::footnotes::apply_note_pr_child(name.as_ref(), &e, props);
                } else if named.len() < MAX_NAMED_SEPARATORS {
                    let id = e.attributes().flatten().find(|a| a.key.as_ref() == b"w:id");
                    let id = id.and_then(|a| a.unescape_value().ok()?.trim().parse::<i32>().ok());
                    named.extend(id);
                }
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:defaultTabStop" => {
                /* Issue #407 — `ST_TwipsMeasure` through the measure
                reader (NaN / negative rejected and reported, clamped). */
                out.default_tab_stop_twips = crate::schema::measure::attr_measure_twips(
                    &e,
                    b"w:val",
                    crate::schema::measure::TWIPS,
                )
                .and_then(|t| u32::try_from(t).ok());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:decimalSymbol" => {
                out.decimal_symbol = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == b"w:val")
                    .and_then(|a| a.unescape_value().ok())
                    .and_then(|v| engine::decimal_sign::decimal_symbol_from(&v));
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:documentProtection" => {
                out.protection = Some(document_protection(e.attributes()));
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:evenAndOddHeaders" => {
                out.even_and_odd_headers = toggle_attr(e.attributes());
            }
            /* Issue #354 — the review toggle and mirrored margins. */
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:trackRevisions" => {
                out.track_revisions = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:mirrorMargins" => {
                out.mirror_margins = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:ulTrailSpace" => {
                out.ul_trail_space = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"w:doNotExpandShiftReturn" =>
            {
                out.do_not_expand_shift_return = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"w:doNotUseHTMLParagraphAutoSpacing" =>
            {
                out.no_html_auto_spacing = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:compatSetting" => {
                let attr = |name: &[u8]| {
                    let found = e.attributes().flatten().find(|a| a.key.as_ref() == name);
                    found.and_then(|a| Some(a.unescape_value().ok()?.into_owned()))
                };
                if attr(b"w:name").is_some_and(|n| n == "compatibilityMode") {
                    out.compatibility_mode = attr(b"w:val").and_then(|v| v.trim().parse().ok());
                }
            }
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"w:removePersonalInformation" =>
            {
                out.remove_personal_information = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:removeDateAndTime" => {
                out.remove_date_and_time = toggle_attr(e.attributes());
            }
            /* Issue #610 — where the binding gutter goes. */
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:gutterAtTop" => {
                out.gutter_at_top = toggle_attr(e.attributes());
            }
            /* Issue #860 — whether the page colour shows. */
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"w:displayBackgroundShape" =>
            {
                out.display_background = toggle_attr(e.attributes());
            }
            /* Issue #326 — the hyphenation settings. */
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:autoHyphenation" => {
                out.auto_hyphenation = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:doNotHyphenateCaps" => {
                out.do_not_hyphenate_caps = toggle_attr(e.attributes());
            }
            Event::Empty(e) | Event::Start(e)
                if matches!(
                    e.name().as_ref(),
                    b"w:hyphenationZone" | b"w:consecutiveHyphenLimit"
                ) =>
            {
                let val = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == b"w:val")
                    .and_then(|a| a.unescape_value().ok())
                    .and_then(|v| v.trim().parse::<u32>().ok());
                if e.name().as_ref() == b"w:hyphenationZone" {
                    out.hyphenation_zone = val;
                } else {
                    out.consecutive_hyphen_limit = val;
                }
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:themeFontLang" => {
                for a in e.attributes().flatten() {
                    let Ok(v) = a.unescape_value() else { continue };
                    let v = Some(v.into_owned()).filter(|v| !v.trim().is_empty());
                    match a.key.as_ref() {
                        b"w:val" => out.theme_font_lang.latin = v,
                        b"w:eastAsia" => out.theme_font_lang.east_asia = v,
                        b"w:bidi" => out.theme_font_lang.bidi = v,
                        _ => {}
                    }
                }
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"w:clrSchemeMapping" => {
                for a in e.attributes().flatten() {
                    let key = a.key.as_ref();
                    if let Some(local) = key.strip_prefix(b"w:")
                        && let Ok(v) = a.unescape_value()
                    {
                        out.clr_scheme_mapping
                            .entries
                            .insert(String::from_utf8_lossy(local).into_owned(), v.into_owned());
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #345 — both attribute families, `w:enforcement` spellings,
    /// an unknown `w:edit`.
    #[test]
    fn reads_document_protection() {
        let wrap = |el: &str| {
            format!(
                r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{el}</w:settings>"#
            )
        };
        let word = wrap(
            r#"<w:documentProtection w:edit="readOnly" w:enforcement="1" w:cryptProviderType="rsaFull" w:cryptAlgorithmClass="hash" w:cryptAlgorithmType="typeAny" w:cryptAlgorithmSid="4" w:cryptSpinCount="50000" w:hash="4X8p6kGAJoqQumimmzU4VbNkKjY=" w:salt="GgJHVEzkGgBKZq4k8fEPbA=="/>"#,
        );
        let p = parse_settings_xml(word.as_bytes())
            .unwrap()
            .protection
            .unwrap();
        assert_eq!(p.edit, Some(engine::ProtectionEdit::ReadOnly));
        assert!(p.enforcement);
        assert_eq!(p.hash.as_deref(), Some("4X8p6kGAJoqQumimmzU4VbNkKjY="));
        assert_eq!(p.salt.as_deref(), Some("GgJHVEzkGgBKZq4k8fEPbA=="));
        assert_eq!(p.spin_count, Some(50000));
        assert_eq!(p.algorithm.as_deref(), Some("SHA-1"));
        assert_eq!(p.enforced_mode(), Some(engine::ProtectionEdit::ReadOnly));
        assert!(p.has_password());

        let strict = wrap(
            r#"<w:documentProtection w:edit="forms" w:enforcement="true" w:algorithmName="SHA-512" w:hashValue="aGFzaA==" w:saltValue="c2FsdA==" w:spinCount="100000"/>"#,
        );
        let p = parse_settings_xml(strict.as_bytes())
            .unwrap()
            .protection
            .unwrap();
        assert_eq!(p.enforced_mode(), Some(engine::ProtectionEdit::Forms));
        assert_eq!(p.algorithm.as_deref(), Some("SHA-512"));
        assert_eq!(p.spin_count, Some(100000));
        assert_eq!(p.hash.as_deref(), Some("aGFzaA=="));

        let off = wrap(r#"<w:documentProtection w:edit="comments" w:enforcement="0"/>"#);
        let p = parse_settings_xml(off.as_bytes())
            .unwrap()
            .protection
            .unwrap();
        assert_eq!(p.edit, Some(engine::ProtectionEdit::Comments));
        assert_eq!(p.enforced_mode(), None);
        assert!(!p.has_password());

        let unknown = wrap(r#"<w:documentProtection w:edit="sometimes" w:enforcement="1"/>"#);
        let p = parse_settings_xml(unknown.as_bytes())
            .unwrap()
            .protection
            .unwrap();
        assert_eq!(p.edit, None);
        assert_eq!(p.enforced_mode(), None);

        assert!(
            parse_settings_xml(wrap("").as_bytes())
                .unwrap()
                .protection
                .is_none()
        );
    }

    /// Issue #355 — the two theme-selection settings Word writes.
    #[test]
    fn reads_theme_font_lang_and_colour_mapping() {
        let xml = concat!(
            r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:themeFontLang w:val="en-US" w:eastAsia="" w:bidi="ar-SA"/>"#,
            r#"<w:clrSchemeMapping w:bg1="light1" w:t1="dark1" w:bg2="light2" w:t2="dark2" "#,
            r#"w:accent1="accent1" w:hyperlink="hyperlink"/></w:settings>"#,
        );
        let s = parse_settings_xml(xml.as_bytes()).expect("parse");
        assert_eq!(s.theme_font_lang.latin.as_deref(), Some("en-US"));
        assert_eq!(s.theme_font_lang.east_asia, None, "empty = absent");
        assert_eq!(s.theme_font_lang.bidi.as_deref(), Some("ar-SA"));
        assert_eq!(s.clr_scheme_mapping.entries["t1"], "dark1");
        assert_eq!(s.clr_scheme_mapping.entries["hyperlink"], "hyperlink");
        assert_eq!(s.clr_scheme_mapping.entries.len(), 6);
    }

    /// Issue #1483 — it counts inside `<w:compat>` only.
    #[test]
    fn reads_whether_a_blank_at_the_end_of_a_line_is_underlined() {
        let read = |children: &str| {
            let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
            let xml = format!(r#"<w:settings xmlns:w="{ns}">{children}</w:settings>"#);
            let part = parse_settings_xml(xml.as_bytes()).expect("parse");
            part.ul_trail_space
        };
        assert!(read("<w:compat><w:ulTrailSpace/></w:compat>"));
        assert!(!read(r#"<w:compat><w:ulTrailSpace w:val="0"/></w:compat>"#));
        assert!(!read("<w:compat><w:doNotExpandShiftReturn/></w:compat>"));
        assert!(!read("<w:rsids><w:ulTrailSpace/></w:rsids>"));
    }

    /// Issue #603 — a `<w:compat>` child, off unless the document names it.
    #[test]
    fn reads_the_shift_return_compat_switch() {
        let read = |el: &str| {
            parse_settings_xml(
                format!(
                    r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:compat>{el}</w:compat></w:settings>"#
                )
                .as_bytes(),
            )
            .expect("parse")
            .do_not_expand_shift_return
        };
        assert!(read("<w:doNotExpandShiftReturn/>"));
        assert!(read(r#"<w:doNotExpandShiftReturn w:val="1"/>"#));
        assert!(!read(r#"<w:doNotExpandShiftReturn w:val="0"/>"#));
        assert!(!read("<w:ulTrailSpace/>"));
    }

    /// Issue #879 — `<w:compatSetting w:name="compatibilityMode">` among its
    /// siblings; a value that is no number names no mode.
    #[test]
    fn reads_the_compatibility_mode() {
        let read = |el: &str| {
            parse_settings_xml(
                format!(
                    r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:compat>{el}</w:compat></w:settings>"#
                )
                .as_bytes(),
            )
            .expect("parse")
            .compatibility_mode
        };
        let setting = |name: &str, val: &str| {
            format!(
                r#"<w:compatSetting w:name="{name}" w:uri="http://schemas.microsoft.com/office/word" w:val="{val}"/>"#
            )
        };
        let mode = |val: &str| setting("compatibilityMode", val);
        assert_eq!(read(&mode("15")), Some(15));
        let other = setting("overrideTableStyleFontSizeAndJustification", "1");
        assert_eq!(read(&format!("{}{other}", mode("14"))), Some(14));
        assert_eq!(read(&other), None);
        assert_eq!(read(&mode("new")), None);
        assert_eq!(read(""), None);
    }

    /// Issue #354 — `<w:trackRevisions/>` / `<w:mirrorMargins/>`, every
    /// toggle spelling.
    #[test]
    fn reads_track_revisions_and_mirror_margins() {
        let wrap = |el: &str| {
            parse_settings_xml(
                format!(
                    r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{el}</w:settings>"#
                )
                .as_bytes(),
            )
            .expect("parse")
        };
        let on = wrap("<w:mirrorMargins/><w:trackRevisions/>");
        assert!(on.track_revisions && on.mirror_margins);
        let on = wrap(r#"<w:mirrorMargins w:val="1"/><w:trackRevisions w:val="true"/>"#);
        assert!(on.track_revisions && on.mirror_margins);
        let off = wrap(r#"<w:mirrorMargins w:val="0"/><w:trackRevisions w:val="false"/>"#);
        assert!(!off.track_revisions && !off.mirror_margins);
        let absent = wrap("<w:evenAndOddHeaders/>");
        assert!(!absent.track_revisions && !absent.mirror_margins);
        assert!(absent.even_and_odd_headers);
    }

    /// Issue #326 — the hyphenation settings Word writes.
    #[test]
    fn reads_the_hyphenation_settings() {
        let xml = concat!(
            r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:autoHyphenation/><w:consecutiveHyphenLimit w:val="2"/>"#,
            r#"<w:hyphenationZone w:val="425"/><w:doNotHyphenateCaps/></w:settings>"#,
        );
        let s = parse_settings_xml(xml.as_bytes()).expect("parse");
        assert!(s.auto_hyphenation && s.do_not_hyphenate_caps);
        assert_eq!(s.hyphenation_zone, Some(425));
        assert_eq!(s.consecutive_hyphen_limit, Some(2));
        let off = parse_settings_xml(
            br#"<w:settings xmlns:w="x"><w:autoHyphenation w:val="false"/></w:settings>"#,
        )
        .expect("parse");
        assert!(!off.auto_hyphenation);
        assert_eq!(off.hyphenation_zone, None);
    }
}
