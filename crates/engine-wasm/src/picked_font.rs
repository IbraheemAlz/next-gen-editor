//! Issue #430 — one font, one family: what a command means by the font id or
//! name it carries, and by which id the shell is told of a font.
//!
//! The document holds the NAME of a font (`w:rFonts` has nothing else), and a
//! family's id is derived from it, so a font picked by its id, picked by its
//! name and read back from a saved file is one family. A host may load a font
//! under any id: the loaded font says its own name on the way in, and on the
//! way out the shell gets the id it loaded it under.

use super::*;

impl Engine {
    /// The family `named` stands for: the id of a loaded font or, loaded or
    /// not, an id or a name ([`EngineFontFamily::from_id`]).
    pub(crate) fn picked_family(&self, named: &str) -> Option<EngineFontFamily> {
        let named = named.trim();
        self.fonts
            .get(named)
            .and_then(|face| EngineFontFamily::from_display_name(face.family_name()?))
            .or_else(|| EngineFontFamily::from_id(named))
    }

    /// The font a command names and the slots it goes to: a loaded one with
    /// East Asian letters is that text's font too (issue #415).
    pub(crate) fn picked_font(
        &self,
        named: Option<&str>,
        slot: Option<bridge::FontSlot>,
    ) -> (Option<EngineFontFamily>, Option<bridge::FontSlot>) {
        let family = named.and_then(|named| self.picked_family(named));
        let face = family.as_ref().and_then(|f| {
            self.fonts
                .get(font_family_id(f))
                .or_else(|| Some(self.face_named(f)?.1))
        });
        let slot = match slot {
            None | Some(bridge::FontSlot::Both)
                if face.is_some_and(|f| f.has_east_asian_letters()) =>
            {
                Some(bridge::FontSlot::All)
            }
            slot => slot,
        };
        (family, slot)
    }

    /// The id the shell knows `family` by: that of the loaded font which
    /// answers to its name (its regular file), else the family's own. Runs on
    /// every `SelectionChanged`: no font stack, nothing allocated.
    pub(crate) fn shell_font_id<'a>(&'a self, family: &'a EngineFontFamily) -> &'a str {
        let own = font_family_id(family);
        if self.fonts.contains_key(own) {
            return own;
        }
        /* Issue #1306 — the document's own faces and the user's have a name
        for the shell, no id; nor has a weight in the file of another (#1479). */
        self.face_named(family)
            .filter(|(id, face)| !text_pipeline::serves_its_name(id) && face.style_of().is_none())
            .map_or(own, |(id, _)| id.as_str())
    }

    /// The loaded font that answers to the name of `family`: the editor's
    /// before any other, its regular file.
    fn face_named(&self, family: &EngineFontFamily) -> Option<(&String, &Arc<LoadedFont>)> {
        let answers = |face: &LoadedFont| {
            let named = |n: &String| text_pipeline::same_family(n, family.display_name());
            face.family_names().iter().any(named)
        };
        let faces = self.fonts.iter().filter(|(_, face)| answers(face));
        faces.min_by_key(|(id, face)| {
            let own = text_pipeline::serves_its_name(id);
            (own, face.is_bold(), face.is_italic(), id.as_str())
        })
    }

    /// `cmd` as the journal keeps it: the fonts it picks by name. A replay has
    /// no fonts to ask for them.
    pub(crate) fn with_named_font(&self, mut cmd: Command) -> Command {
        let name = |font: &mut Option<String>, slot: Option<&mut Option<bridge::FontSlot>>| {
            let (family, slots) =
                self.picked_font(font.as_deref(), slot.as_deref().copied().flatten());
            if let Some(family) = family {
                *font = Some(family.display_name().to_string());
            }
            if let Some(slot) = slot {
                *slot = slots;
            }
        };
        match &mut cmd {
            Command::ApplyFormatting { attrs, .. } => {
                name(&mut attrs.font_family, Some(&mut attrs.font_slot));
            }
            Command::ApplyFormattingPatches { patches } => {
                for attrs in patches {
                    name(&mut attrs.font_family, Some(&mut attrs.font_slot));
                }
            }
            Command::SetDropCap { drop_cap, .. } => name(&mut drop_cap.font_family, None),
            Command::ModifyStyle { properties, .. } => {
                let sets = [
                    properties.run_props.as_mut(),
                    properties.complex_script.as_deref_mut(),
                ];
                for run in sets.into_iter().flatten() {
                    name(&mut run.font_family, Some(&mut run.font_slot));
                }
            }
            _ => {}
        }
        cmd
    }
}

/// `patch` (each value in its Latin slot) in the script slots a command names:
/// both without one, as Word's ribbon does (issue #359).
pub(crate) fn into_font_slot(patch: SpanStyle, slot: Option<bridge::FontSlot>) -> SpanStyle {
    match slot.unwrap_or_default() {
        bridge::FontSlot::Both => patch.with_cs_twins(),
        bridge::FontSlot::Latin => patch,
        bridge::FontSlot::ComplexScript => patch.into_cs_only(),
        bridge::FontSlot::All => patch.with_cs_twins().with_east_asian_font(),
    }
}
