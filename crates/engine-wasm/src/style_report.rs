//! What a style says, for the dialog that edits it (issue #1348): the look of
//! its text and the settings of its paragraphs, with what it has from the
//! styles it is based on and from the document (`engine::style_change`). One of
//! Word's own that nothing is in yet says what it will look like (issue #1262).

use super::*;

impl Engine {
    /// `Command::GetStyleProperties`.
    pub(crate) fn do_get_style_properties(&self, style_id: &str) -> Event {
        let defined = self.undo.current().with_style_defined(style_id);
        let (doc, style_id) = match &defined {
            Ok((doc, id)) => (doc, id.as_str()),
            Err(_) => (self.undo.current(), style_id),
        };
        let theme = doc.theme.as_deref();
        let paragraph = doc.styles.get(style_id).map(|s| (&s.name, &s.run));
        let own = paragraph.or_else(|| doc.char_styles.get(style_id).map(|s| (&s.name, &s.run)));
        let (Some((name, own)), Some(full)) = (own, doc.style_text_look(style_id)) else {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                format!("GetStyleProperties: unknown style id {style_id}"),
            );
        };
        let paragraphs = doc.style_paragraph_look(style_id);
        let beneath = paragraphs.as_ref().and_then(|look| look.shading);
        let ground = full.fill(theme).or(beneath).or_else(|| page_ground(doc));
        let speaks = |slot| {
            let language = full.language(slot, theme.map(|t| &t.font_lang));
            language.to_owned()
        };
        let language_cs = speaks(engine::LangSlot::ComplexScript);
        let look = CaretStyle {
            language: speaks(engine::LangSlot::Latin),
            direct: own.clone(),
            full,
            char_style: None,
            complex: false,
            script_hint: "Arab",
            automatic_color: automatic_text_color(ground),
        };
        let slots = self.font_slots_of(&look);
        let mut slot_formats = slots.formats;
        let silent = doc.character_style_says(style_id).map(|says| {
            let nameless = |class| says.resolve_font(theme, class, Some("Arab")).is_none();
            let speechless = |slot| says.lang.as_deref().and_then(|l| l.of(slot)).is_none();
            slot_formats.latin.mixed = Some(bridge::BridgeSlotMixed {
                font_family: nameless(engine::FontClass::Latin),
                font_size: says.font_size.is_none(),
                bold: says.bold.is_none(),
                italic: says.italic.is_none(),
            });
            slot_formats.complex_script.mixed = Some(bridge::BridgeSlotMixed {
                font_family: nameless(engine::FontClass::ComplexScript),
                font_size: says.font_size_cs.is_none(),
                bold: says.bold_cs.is_none(),
                italic: says.italic_cs.is_none(),
            });
            bridge::StyleSilence {
                color: !says.says_color(),
                hidden: says.vanish.is_none(),
                spacing: says.advanced.spacing_twips.is_none(),
                scale: says.advanced.scale_pct.is_none(),
                position: says.advanced.position_half_pt.is_none(),
                underline: says.underline.is_none(),
                strike: says.strike.is_none(),
                caps: says.caps.is_none(),
                small_caps: says.small_caps.is_none(),
                script: says.vert_align.is_none(),
                behind: says.highlight.is_none() && says.bg_color.is_none(),
                double_strike: says.letters.double_strike.is_none(),
                underline_color: !says.letters.says_line_color(),
                emphasis: says.letters.emphasis.is_none(),
                kerning: says.typography.kern_from_half_pt.is_none(),
                ligatures: says.typography.ligatures.is_none(),
                language: speechless(engine::LangSlot::Latin),
                language_cs: speechless(engine::LangSlot::ComplexScript),
            }
        });
        let named = |id: &str| {
            let of_paragraphs = doc.styles.get(id).map(|s| &s.name);
            let name = of_paragraphs.or_else(|| Some(&doc.char_styles.get(id)?.name))?;
            Some(bridge::NamedStyle {
                id: id.to_owned(),
                name: engine::style_gallery::style_display_name(id, name),
            })
        };
        let heirs = doc.heirs_of_style(style_id);
        Event::StyleProperties {
            style: bridge::StyleReport {
                id: style_id.to_owned(),
                name: engine::style_gallery::style_display_name(style_id, name),
                own: doc.is_own_style(style_id),
                attrs: self.text_attrs_of(&look),
                slot_formats,
                font_latin: slots.resolved_latin,
                font_cs: slots.resolved_cs,
                font_source: slots.sources,
                language_cs,
                paragraph: doc
                    .style_settings(style_id)
                    .map(paragraph_dialog::values_of),
                tab_stops: paragraphs
                    .as_ref()
                    .map_or_else(Vec::new, |look| tab_wire::shown(&look.tab_stops)),
                borders: paragraphs.and_then(|look| look.borders).map(|lines| {
                    let apart = engine::BordersApart::default();
                    border_wire::paragraph_borders_to_bridge(&lines.in_theme(theme), apart)
                }),
                based_on: doc.base_of_style(style_id).and_then(named),
                next: doc.style_behind(style_id).and_then(named),
                heirs: heirs.into_iter().map(str::to_owned).collect(),
                silent,
            },
        }
    }

    /// The formatting a style takes from `patch`: both script sets of it, like
    /// direct formatting (issue #359), unless it names one (issue #430).
    pub(crate) fn style_run_patch(&self, patch: &bridge::BridgeSpanStylePatch) -> SpanStyle {
        let (family, slot) = self.picked_font(patch.font_family.as_deref(), patch.font_slot);
        let run = SpanStyle {
            bold: patch.bold,
            italic: patch.italic,
            underline: patch.underline.map(bridge_to_engine_underline),
            strike: patch.strike,
            font_size: patch.font_size,
            color: patch.color.map(|c| text_color([c.r, c.g, c.b, c.a])),
            font_family: family,
            caps: patch.caps,
            small_caps: patch.small_caps,
            vert_align: patch.script.map(vert_align_of),
            lang: patch.language.as_deref().and_then(text_language::named),
            ..SpanStyle::default()
        };
        let run = text_effects::with_patch(run, patch.effects)
            .with_color_behind(patch.bg_color.map(|c| [c.r, c.g, c.b, c.a]))
            .with_one_strike();
        picked_font::into_font_slot(run, slot)
    }
}
