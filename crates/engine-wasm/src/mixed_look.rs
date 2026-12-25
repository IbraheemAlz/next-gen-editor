//! What the characters of a selection do not agree on: the toolbar's blank
//! boxes and undecided buttons (`AttrsMixed`, issues #773 / #857), the Font
//! dialog's scale, spacing and position (the same, issue #1344) and, issue
//! #430, its sections, script slot by script slot (`BridgeSlotMixed`).

use super::*;

/// See the module.
#[derive(Default)]
pub(crate) struct Mixed {
    /// Each run read in the slot its text shows.
    pub(crate) shown: bridge::AttrsMixed,
    /// Every run read in this slot, whether its text shows it or not: a write
    /// to the slot replaces it in all of them.
    pub(crate) latin: bridge::BridgeSlotMixed,
    pub(crate) complex_script: bridge::BridgeSlotMixed,
}

impl Mixed {
    /// `formats` of the first character, with what the others do not share.
    pub(crate) fn marked_in(
        &self,
        mut formats: bridge::BridgeSlotFormats,
    ) -> bridge::BridgeSlotFormats {
        let some = |m: bridge::BridgeSlotMixed| (m != Default::default()).then_some(m);
        formats.latin.mixed = some(self.latin);
        formats.complex_script.mixed = some(self.complex_script);
        formats
    }
}

/// What a run has in one script slot.
#[derive(Clone)]
struct Face {
    size: f32,
    family: Option<EngineFontFamily>,
    bold: bool,
    italic: bool,
}

/// The first run's face and what the runs after it have otherwise.
#[derive(Default)]
struct Slot {
    first: Option<Face>,
    mixed: bridge::BridgeSlotMixed,
}

impl Slot {
    fn read(&mut self, face: &Face) {
        let first = self.first.get_or_insert_with(|| face.clone());
        /* By id: one family may be spelled in two ways. */
        let id = |f: &Face| f.family.as_ref().map(|f| font_family_id(f).to_owned());
        let mixed = &mut self.mixed;
        mixed.font_family |= first.family != face.family && id(first) != id(face);
        mixed.font_size |= first.size != face.size;
        mixed.bold |= first.bold != face.bold;
        mixed.italic |= first.italic != face.italic;
    }
}

/// What was read so far: of the text that shows, or of the hidden text.
#[derive(Default)]
struct Seen {
    /// The first run's toggles, its underline, and its scale, spacing and
    /// position.
    first: Option<(RangeFlags, engine::UnderlineStyle, bridge::TextEffects)>,
    mixed: bridge::AttrsMixed,
    /// Latin and complex-script: of the runs whose text shows the slot, of all.
    shown: [Slot; 2],
    all: [Slot; 2],
    /// Issue #1154 — the language of the first run of each, as `shown`.
    languages: [Option<Option<String>>; 2],
}

impl Seen {
    fn read(&mut self, full: &SpanStyle, faces: &[Face; 2], theme: Option<&engine::DocumentTheme>) {
        let shows = usize::from(full.forces_complex_script());
        let flags = RangeFlags::of(&full.clone().shown_set());
        let line = full.underline.unwrap_or(engine::UnderlineStyle::None);
        let effects = text_effects::of(full, theme);
        let (first, first_line, first_effects) = *self.first.get_or_insert((flags, line, effects));
        let part = |on: fn(&RangeFlags) -> bool| on(&first) != on(&flags);
        let also = |to: &mut Option<bool>, on: fn(&RangeFlags) -> bool| {
            if part(on) {
                *to = Some(true);
            }
        };
        let mixed = &mut self.mixed;
        mixed.bold |= part(|f| f.bold);
        mixed.italic |= part(|f| f.italic);
        mixed.underline |= first_line != line;
        mixed.strike |= part(|f| f.strike);
        also(&mut mixed.superscript, |f| f.superscript);
        also(&mut mixed.subscript, |f| f.subscript);
        also(&mut mixed.caps, |f| f.caps);
        also(&mut mixed.small_caps, |f| f.small_caps);
        /* Issue #1344 — text that says nothing has 100 % and 0 pt. */
        let differs = |to: &mut Option<bool>, of: fn(&bridge::TextEffects) -> f32| {
            if of(&first_effects) != of(&effects) {
                *to = Some(true);
            }
        };
        differs(&mut mixed.scale, |e| e.scale_pct);
        differs(&mut mixed.spacing, |e| e.spacing_pt);
        differs(&mut mixed.position, |e| e.position_pt);
        differs(&mut mixed.kerning, |e| e.kerning_from_pt);
        for (to, differ) in [
            (
                &mut mixed.double_strike,
                first_effects.double_strike != effects.double_strike,
            ),
            (
                &mut mixed.underline_color,
                first_effects.underline_color != effects.underline_color,
            ),
            (
                &mut mixed.emphasis,
                first_effects.emphasis != effects.emphasis,
            ),
            (
                &mut mixed.ligatures,
                first_effects.ligatures != effects.ligatures,
            ),
        ] {
            if differ {
                *to = Some(true);
            }
        }
        self.shown[shows].read(&faces[shows]);
        let slot = [engine::LangSlot::Latin, engine::LangSlot::ComplexScript][shows];
        let language = full.lang.as_deref().and_then(|l| l.of(slot));
        let first = self.languages[shows].get_or_insert_with(|| language.map(str::to_owned));
        if first.as_deref() != language {
            self.mixed.language = Some(true);
        }
        self.all[0].read(&faces[0]);
        self.all[1].read(&faces[1]);
    }

    fn told(self) -> Mixed {
        let [latin, complex] = self.shown.map(|slot| slot.mixed);
        let [all_latin, all_complex] = self.all.map(|slot| slot.mixed);
        Mixed {
            /* The toggles compare across the runs; the size and the family
            compare within ONE slot: Arabic text at its `w:szCs` 14 pt beside
            Latin text at 11 pt is not a mixed size, each slot is uniform (the
            box shows the first character's, as for a caret). */
            shown: bridge::AttrsMixed {
                font_size: latin.font_size || complex.font_size,
                font_family: latin.font_family || complex.font_family,
                ..self.mixed
            },
            latin: all_latin,
            complex_script: all_complex,
        }
    }
}

impl Engine {
    /// What the characters of `[start, end)` do not agree on; nothing for a
    /// caret. It reads every paragraph the selection reaches (issue #509:
    /// across cells, rows, a body -> table boundary, nested tables and, for a
    /// `TABLE_CELLS` selection, exactly its rectangle:
    /// [`Self::format_targets_in`]), an empty one whose mark the range covers
    /// by its mark. Issue #773 — every run goes through the ONE text-style
    /// fold (#558), as in [`Self::range_flags`] and the caret read-back.
    /// `script_hint` as in [`CaretStyle`].
    pub(crate) fn attrs_mixed_over(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        script_hint: &str,
    ) -> Mixed {
        if start == end {
            return Mixed::default();
        }
        /* Phase 3 (#39) — story-aware: paths resolve against the story
        tree while a header/footer is being edited. */
        let doc = &self.selection_doc();
        let styles = doc.style_cascade();
        let theme = self.undo.current().theme.as_deref();
        let default_size = self.layout_cfg.as_ref().map_or(16.0, |c| c.px_size);
        let face = |s: &SpanStyle, class, hint, size: Option<f32>, bold, italic| Face {
            size: size.unwrap_or(default_size),
            family: s.resolve_font(theme, class, hint).map(|r| r.family),
            bold: bold == Some(true),
            italic: italic == Some(true),
        };
        /* What shows and, apart from it, the hidden text (issue #857): that
        one has a say only where nothing else is selected. */
        let mut seen: [Seen; 2] = Default::default();
        let mut last = None;
        let mut read = |full: SpanStyle| {
            if last.as_ref() == Some(&full) {
                return;
            }
            let faces = [
                face(
                    &full,
                    engine::FontClass::Latin,
                    None,
                    full.font_size,
                    full.bold,
                    full.italic,
                ),
                face(
                    &full,
                    engine::FontClass::ComplexScript,
                    Some(script_hint),
                    full.font_size_cs,
                    full.bold_cs,
                    full.italic_cs,
                ),
            ];
            seen[usize::from(full.vanish == Some(true))].read(&full, &faces, theme);
            last = Some(full);
        };
        for t in self.format_targets_in(doc, start, end) {
            let Some(p) = doc.paragraph_at_path(&t.path) else {
                continue;
            };
            /* Issue #356 — a table cell's style layer included. */
            let base = doc.run_cascade_at(&t.path, p.style_id.as_deref());
            sample_paragraph_segments(p, t.lo, t.hi, &mut |raw| {
                read(styles.text_style(&base, Some(&raw)));
            });
            if t.mark && p.text.is_empty() {
                read(styles.text_style(&base, p.mark_style.as_deref()));
            }
        }
        let [shown, hidden] = seen;
        if shown.first.is_none() {
            return hidden.told();
        }
        let partly_hidden = hidden.first.is_some();
        let mut mixed = shown.told();
        mixed.shown.hidden = partly_hidden.then_some(true);
        mixed
    }
}
