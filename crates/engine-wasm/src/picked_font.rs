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

    /// The id the shell knows `family` by: that of the loaded font which
    /// answers to its name (its regular file), else the family's own. Runs on
    /// every `SelectionChanged`: no font stack, nothing allocated.
    pub(crate) fn shell_font_id<'a>(&'a self, family: &'a EngineFontFamily) -> &'a str {
        let own = font_family_id(family);
        if self.fonts.contains_key(own) {
            return own;
        }
        let answers = |face: &LoadedFont| {
            let named = |n: &String| text_pipeline::same_family(n, family.display_name());
            face.family_names().iter().any(named)
        };
        self.fonts
            .iter()
            .filter(|(_, face)| answers(face))
            .min_by_key(|(id, face)| (face.is_bold(), face.is_italic(), id.as_str()))
            .map_or(own, |(id, _)| id)
    }

    /// `cmd` as the journal keeps it: the font it picks by name. A replay has
    /// no fonts to ask for it.
    pub(crate) fn with_named_font(&self, mut cmd: Command) -> Command {
        let font = match &mut cmd {
            Command::ApplyFormatting { attrs, .. } => &mut attrs.font_family,
            Command::SetDropCap { drop_cap, .. } => &mut drop_cap.font_family,
            Command::ModifyStyle { properties, .. } => match &mut properties.run_props {
                Some(run) => &mut run.font_family,
                None => return cmd,
            },
            _ => return cmd,
        };
        if let Some(family) = font.as_deref().and_then(|named| self.picked_family(named)) {
            *font = Some(family.display_name().to_string());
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
    }
}
