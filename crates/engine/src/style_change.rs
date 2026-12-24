//! What a style says, and a change of it: the dialog that edits a style
//! (issue #1348) is the Paragraph and the Font dialog for a definition.
//!
//! A style shows more than it says itself: what the styles it is based on and
//! the document's defaults say shows through. A paragraph setting is changed by
//! the rule of [`ParagraphPatch`], with the style it is based on underneath: a
//! value that one gives already is left to it, so it goes on following it.

use crate::{
    AutoSpacing, BordersPatch, DocumentTree, ParaProperties, Paragraph, ParagraphPatch,
    ParagraphSettings, ParagraphStyle, SpanStyle, StyleCascade, StyleRefusal, TabStopPatch,
    char_styles,
};

/// A change of a style's definition; what is absent stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleChange {
    /// Laid over its paragraph properties.
    pub para: Option<ParaProperties>,
    /// The settings of its paragraphs, by the module's rule.
    pub settings: ParagraphPatch,
    /// Exactly the tab stops its paragraphs are to show (issue #1375).
    pub tab_stops: Option<Vec<TabStopPatch>>,
    /// The lines around its paragraphs, by the rule of a paragraph's own.
    pub borders: Option<BordersPatch>,
    /// Laid over its text formatting.
    pub run: Option<SpanStyle>,
    /// `Some(None)`: it is based on no style.
    pub based_on: Option<Option<String>>,
    /// The style of the paragraph behind one of its own; a character style has
    /// none.
    pub next: Option<String>,
    pub name: Option<String>,
}

impl DocumentTree {
    /// Issue #1262 — the style `style_id` names, of paragraphs or of characters,
    /// and this document with it defined: Word's own can be looked at and changed
    /// before anything is in them. One that nothing changes about stays out.
    pub fn with_style_defined(&self, style_id: &str) -> Result<(Self, String), StyleRefusal> {
        let mut doc = self.clone();
        if doc.styles.contains_key(style_id) || doc.char_styles.contains_key(style_id) {
            return Ok((doc, style_id.to_owned()));
        }
        let of_paragraphs = doc.paragraph_style_for(style_id);
        let id = of_paragraphs.or_else(|_| doc.character_style_for(style_id))?;
        Ok((doc, id))
    }

    /// What a paragraph in the paragraph style `style_id` shows of its
    /// settings.
    pub fn style_settings(&self, style_id: &str) -> Option<ParagraphSettings> {
        Some(self.paragraphs_of(self.styles.get(style_id)?).0)
    }

    /// What a paragraph in the paragraph style `style_id` has from its styles
    /// and the document's defaults: its tab stops, its lines.
    pub fn style_paragraph_look(&self, style_id: &str) -> Option<ParaProperties> {
        let cascade = self.style_cascade();
        let look = || cascade.para(&self.style_defaults, Some(style_id));
        self.styles.contains_key(style_id).then(look)
    }

    /// What text in the style `style_id`, of a paragraph or of characters,
    /// looks like. A character style's bold counts as bold: that it would make
    /// the words of a bold heading upright is the heading's affair.
    pub fn style_text_look(&self, style_id: &str) -> Option<SpanStyle> {
        if self.styles.contains_key(style_id) {
            return Some(self.resolve_text_style(Some(style_id), None));
        }
        let says = self.character_style_says(style_id)?;
        let body = self.style_cascade().run(&self.style_run_defaults, None);
        Some(body.merged_with(says))
    }

    /// What the character style `style_id` and those it is based on say. Text
    /// in it has all the rest from its paragraph.
    pub fn character_style_says(&self, style_id: &str) -> Option<SpanStyle> {
        char_styles::fold_character_style(&self.char_styles, style_id).map(|says| says.into_owned())
    }

    /// What a paragraph shows whose style is `def`, and its automatic gaps.
    fn paragraphs_of(&self, def: &ParagraphStyle) -> (ParagraphSettings, AutoSpacing) {
        let mut doc = self.clone();
        doc.styles.insert(def.id.clone(), def.clone());
        let mut para = doc.new_paragraph_in_style(Some(def.id.clone()));
        let level = (para.list_item).and_then(|at| doc.numbering.level_for(at.num_id, at.ilvl));
        para.resolved_list_indent = level.map(|level| level.indent);
        doc.settings_beneath(doc.style_cascade(), &para)
    }

    /// The paragraph properties of `def` after `patch`.
    fn settled_in(&self, def: &ParagraphStyle, patch: &ParagraphPatch) -> ParaProperties {
        let (shown, _) = self.paragraphs_of(def);
        let bare = ParagraphStyle {
            para: ParaProperties {
                list_item: def.para.list_item,
                ..ParaProperties::default()
            },
            ..def.clone()
        };
        let (beneath, auto) = self.paragraphs_of(&bare);
        ParaProperties {
            /* A definition says all of it in fields. */
            grab_bag: def.para.grab_bag.clone(),
            ..patch.over(&def.para, &shown, (&beneath, auto))
        }
    }

    /// The paragraph properties of `def` after `edit`, a command for paragraphs:
    /// over what lies beneath a definition, it is what a paragraph says itself.
    fn edited_as_paragraph(
        &self,
        def: &ParagraphStyle,
        edit: impl FnOnce(&StyleCascade<'_>, &mut Paragraph),
    ) -> ParaProperties {
        let mut beneath = self.clone();
        let bare = ParagraphStyle {
            para: ParaProperties::default(),
            ..def.clone()
        };
        beneath.styles.insert(def.id.clone(), bare);
        let cascade = beneath.style_cascade();
        let mut para = Paragraph {
            style_id: Some(def.id.clone()),
            props: cascade.resolve(&self.style_defaults, Some(&def.id), &def.para),
            direct_overrides: def.para.clone(),
            ..Paragraph::default()
        };
        edit(&cascade, &mut para);
        para.direct_overrides
    }

    /// The style `style_id`, of paragraphs or of characters, after `change`,
    /// wherever the document uses it. `None` when its definition says all of it
    /// already (issue #812).
    pub fn try_change_style(
        &self,
        style_id: &str,
        mut change: StyleChange,
    ) -> Result<Option<Self>, StyleRefusal> {
        let doc = self.settled_change(style_id, &mut change)?;
        if let Some(run) = &mut change.run {
            self.name_line_of_color(style_id, run);
        }
        Ok(match doc.styles.contains_key(style_id) {
            true => doc.change_paragraph_style(style_id, change),
            false => doc.try_modify_char_style(style_id, change.run, change.based_on, change.name),
        })
    }

    /// `<w:u>` says a colour beside a kind of line: a style that takes a colour
    /// and has the line from the style it is based on says that line too.
    fn name_line_of_color(&self, style_id: &str, run: &mut SpanStyle) {
        let own = match self.styles.get(style_id) {
            Some(style) => Some(&style.run),
            None => self.char_styles.get(style_id).map(|s| &s.run),
        };
        let silent = own.is_some_and(|own| own.underline.is_none());
        if run.letters.says_line_color() && run.underline.is_none() && silent {
            let shown = self.style_text_look(style_id).and_then(|s| s.underline);
            run.underline = shown.or(Some(crate::UnderlineStyle::None));
        }
    }

    fn change_paragraph_style(&self, style_id: &str, change: StyleChange) -> Option<Self> {
        let current = self.styles.get(style_id)?;
        let mut def = current.clone();
        if let Some(parent) = change.based_on {
            def.based_on = parent;
        }
        if let Some(next) = change.next {
            def.next = Some(next);
        }
        if let Some(name) = change.name {
            def.name = name;
        }
        if let Some(para) = change.para {
            def.para = def.para.merged_with(para);
        }
        if change.settings != ParagraphPatch::default() {
            def.para = self.settled_in(&def, &change.settings);
        }
        if let Some(stops) = change.tab_stops {
            def.para = self.edited_as_paragraph(&def, |cascade, para| {
                cascade.set_tab_stops(para, &self.style_defaults, &stops);
            });
        }
        if let Some(patch) = change.borders {
            let BordersPatch {
                lines,
                edges,
                shadows,
            } = &patch;
            let (defaults, theme) = (&self.style_defaults, self.theme.as_deref());
            def.para = self.edited_as_paragraph(&def, |cascade, para| {
                cascade.set_direct_borders(para, defaults, lines, *edges, *shadows, theme);
            });
        }
        if let Some(run) = change.run.clone() {
            def.run = def.run.merged_with(run);
        }
        if def == *current {
            return None;
        }
        /* Issue #801 — the two halves of a linked style have the same run
        formatting: the character half takes the change too, and goes along to
        another base (issue #1399). */
        let mut char_styles = self.char_styles.clone();
        let moved = def.based_on != current.based_on;
        if (change.run.is_some() || moved)
            && let Some(half) = def.link.as_deref().and_then(|l| char_styles.get_mut(l))
        {
            if let Some(run) = change.run {
                half.run = half.run.clone().merged_with(run);
            }
            if moved {
                let (beneath, says) = self.beneath_half(def.based_on.as_deref());
                half.based_on = beneath;
                half.run = says.merged_with(def.run.clone());
            }
        }
        let mut next = Self {
            char_styles,
            styles_dirty: true,
            ..self.clone()
        };
        next.styles.insert(style_id.to_string(), def);
        next.renew_halves_over(style_id, self);
        Some(next.with_styles_applied())
    }
}

#[cfg(test)]
#[path = "style_change_tests.rs"]
mod tests;
