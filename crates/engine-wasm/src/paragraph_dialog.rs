//! The Paragraph dialog (issue #1214): what the selected paragraphs show of
//! their settings, and one change to all of them. What a paragraph shows and
//! what a change leaves in it is the model's (`engine::paragraph_settings`);
//! here are the wire's units and the fold over several paragraphs. The boxes
//! of the ribbon read the same fold (`SELECTION_CHANGED.paragraph_spacing`).

use bridge::{
    BridgeParagraphSpacing, LineDistance, ParagraphPropertiesPatch, ParagraphSetting,
    ParagraphValues,
};
use engine::{AlignTo, Ask, BODY_TEXT_LEVEL, ParagraphPatch, ParagraphSettings, TextDirection};

use super::*;

/// The wire's word for a side of the page.
fn bridge_side(side: AlignTo) -> BridgeAlignment {
    match side {
        AlignTo::Left => BridgeAlignment::Left,
        AlignTo::Center => BridgeAlignment::Center,
        AlignTo::Right => BridgeAlignment::Right,
        AlignTo::Justify => BridgeAlignment::Justify,
        AlignTo::Distribute => BridgeAlignment::Distribute,
        AlignTo::LowKashida => BridgeAlignment::LowKashida,
        AlignTo::MediumKashida => BridgeAlignment::MediumKashida,
        AlignTo::HighKashida => BridgeAlignment::HighKashida,
        AlignTo::Start => BridgeAlignment::Start,
        AlignTo::End => BridgeAlignment::End,
    }
}

fn pt(twips: i32) -> Option<f32> {
    Some(twips as f32 / 20.0)
}

fn twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

pub(crate) fn values_of(shown: ParagraphSettings) -> ParagraphValues {
    let (left, right) = shown.indents_by_side();
    ParagraphValues {
        align: Some(bridge_side(shown.side())),
        direction: Some(match shown.direction {
            TextDirection::Ltr => Direction::Ltr,
            TextDirection::Rtl => Direction::Rtl,
        }),
        outline_level: Some(match shown.outline_level {
            level @ 0..BODY_TEXT_LEVEL => level + 1,
            _ => 0,
        }),
        start_pt: pt(shown.indent.start_twips),
        end_pt: pt(shown.indent.end_twips),
        left_pt: pt(left),
        right_pt: pt(right),
        first_line_pt: pt(shown.indent.first_line()),
        before_pt: pt(shown.gaps.before_twips),
        after_pt: pt(shown.gaps.after_twips),
        line: Some(match shown.line {
            engine::LineHeight::Auto { twips } => LineDistance::Multiple {
                lines: twips as f32 / 240.0,
            },
            engine::LineHeight::AtLeast { twips } => LineDistance::AtLeast {
                pt: twips as f32 / 20.0,
            },
            engine::LineHeight::Exact { twips } => LineDistance::Exactly {
                pt: twips as f32 / 20.0,
            },
        }),
        contextual_spacing: Some(shown.contextual_spacing),
        widow_control: Some(shown.widow_control),
        keep_next: Some(shown.keep_next),
        keep_lines: Some(shown.keep_lines),
        page_break_before: Some(shown.page_break_before),
        suppress_line_numbers: Some(shown.suppress_line_numbers),
        suppress_hyphens: Some(shown.suppress_auto_hyphens),
    }
}

/// What two paragraphs have in common.
fn common(a: ParagraphValues, b: ParagraphValues) -> ParagraphValues {
    /* Exhaustive: a setting left out here would be shown as the first
    paragraph's for all of them. */
    macro_rules! same {
        ($($field:ident),+ $(,)?) => {{
            let ParagraphValues { $($field),+ } = a;
            ParagraphValues { $($field: $field.filter(|v| b.$field == Some(*v))),+ }
        }};
    }
    same!(
        align,
        direction,
        outline_level,
        start_pt,
        end_pt,
        left_pt,
        right_pt,
        first_line_pt,
        before_pt,
        after_pt,
        line,
        contextual_spacing,
        widow_control,
        keep_next,
        keep_lines,
        page_break_before,
        suppress_line_numbers,
        suppress_hyphens,
    )
}

/// What all of `each` show; a field is absent where they differ.
fn shown_by_all(each: impl Iterator<Item = ParagraphSettings>) -> ParagraphValues {
    each.map(values_of).reduce(common).unwrap_or_default()
}

/// The setting itself where the dialog says nothing else about it.
fn give_up<T>(ask: &mut Ask<T>) {
    if matches!(ask, Ask::Leave) {
        *ask = Ask::Beneath;
    }
}

pub(crate) fn lowered(patch: ParagraphPropertiesPatch) -> ParagraphPatch {
    /* Exhaustive: a new setting does not compile until it goes somewhere. */
    let ParagraphPropertiesPatch { set, from_style } = patch;
    let ParagraphValues {
        align,
        direction,
        outline_level,
        start_pt,
        end_pt,
        left_pt,
        right_pt,
        first_line_pt,
        before_pt,
        after_pt,
        line,
        contextual_spacing,
        widow_control,
        keep_next,
        keep_lines,
        page_break_before,
        suppress_line_numbers,
        suppress_hyphens,
    } = set;
    let mut to = ParagraphPatch {
        direction: direction.map(engine_direction).into(),
        align: align.map(engine_side).into(),
        outline_level: outline_level
            .map(|level| level.checked_sub(1).unwrap_or(BODY_TEXT_LEVEL))
            .into(),
        start: start_pt.map(twips).into(),
        end: end_pt.map(twips).into(),
        left: left_pt.map(twips),
        right: right_pt.map(twips),
        first_line: first_line_pt.map(twips).into(),
        before: before_pt.map(twips).into(),
        after: after_pt.map(twips).into(),
        line: line
            .map(|line| match line {
                LineDistance::Multiple { lines } => engine::LineHeight::Auto {
                    twips: (lines * 240.0).round() as i32,
                },
                LineDistance::AtLeast { pt } => engine::LineHeight::AtLeast { twips: twips(pt) },
                LineDistance::Exactly { pt } => engine::LineHeight::Exact { twips: twips(pt) },
            })
            .into(),
        contextual_spacing: contextual_spacing.into(),
        widow_control: widow_control.into(),
        keep_next: keep_next.into(),
        keep_lines: keep_lines.into(),
        page_break_before: page_break_before.into(),
        suppress_line_numbers: suppress_line_numbers.into(),
        suppress_auto_hyphens: suppress_hyphens.into(),
    };
    for setting in from_style {
        match setting {
            ParagraphSetting::Align => give_up(&mut to.align),
            ParagraphSetting::Direction => give_up(&mut to.direction),
            ParagraphSetting::OutlineLevel => give_up(&mut to.outline_level),
            ParagraphSetting::StartIndent => give_up(&mut to.start),
            ParagraphSetting::EndIndent => give_up(&mut to.end),
            ParagraphSetting::FirstLine => give_up(&mut to.first_line),
            ParagraphSetting::SpaceBefore => give_up(&mut to.before),
            ParagraphSetting::SpaceAfter => give_up(&mut to.after),
            ParagraphSetting::LineDistance => give_up(&mut to.line),
            ParagraphSetting::ContextualSpacing => give_up(&mut to.contextual_spacing),
            ParagraphSetting::WidowControl => give_up(&mut to.widow_control),
            ParagraphSetting::KeepNext => give_up(&mut to.keep_next),
            ParagraphSetting::KeepLines => give_up(&mut to.keep_lines),
            ParagraphSetting::PageBreakBefore => give_up(&mut to.page_break_before),
            ParagraphSetting::SuppressLineNumbers => give_up(&mut to.suppress_line_numbers),
            ParagraphSetting::SuppressHyphens => give_up(&mut to.suppress_auto_hyphens),
        }
    }
    to
}

impl Engine {
    /// The paragraphs from `start` to `end` (the ones a paragraph command
    /// over them changes: a cell rectangle's, any depth), read once.
    fn paragraphs_show(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> (ParagraphValues, ParagraphValues) {
        let doc = &self.selection_doc();
        let paths = self.formatted_paragraphs_in(doc, start, end);
        (
            shown_by_all(doc.paragraph_settings(&paths)),
            shown_by_all(doc.paragraph_settings_beneath(&paths)),
        )
    }

    /// `SELECTION_CHANGED.paragraph_spacing`: the space before / after the
    /// paragraphs the range reaches, their line spacing, indents and side of
    /// the page (issue #815).
    pub(crate) fn paragraph_spacing_over(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> BridgeParagraphSpacing {
        let doc = &self.selection_doc();
        let paths = self.formatted_paragraphs_in(doc, start, end);
        let shown = shown_by_all(doc.paragraph_settings(&paths));
        BridgeParagraphSpacing {
            before_pt: shown.before_pt,
            after_pt: shown.after_pt,
            line: match shown.line {
                Some(LineDistance::Multiple { lines }) => Some(lines),
                _ => None,
            },
            start_pt: shown.start_pt,
            end_pt: shown.end_pt,
            align: shown.align,
            left_pt: shown.left_pt,
            right_pt: shown.right_pt,
        }
    }

    /// `Command::GetParagraphProperties`.
    pub(crate) fn do_get_paragraph_properties(&self) -> Event {
        let Some((start, end)) = self.live_span() else {
            return format_commands::no_selection("GetParagraphProperties");
        };
        let (values, style) = self.paragraphs_show(&start, &end);
        Event::ParagraphProperties { values, style }
    }

    /// `Command::SetParagraphProperties`.
    pub(crate) fn do_set_paragraph_properties(
        &mut self,
        range: BridgeLogicalRange,
        patch: ParagraphPropertiesPatch,
    ) -> Event {
        let patch = lowered(patch);
        let span = ordered(range.start, range.end);
        self.format_paragraphs(span, "Paragraph settings changed", |d, s, e| {
            d.try_set_paragraph_settings(s, e, &patch)
        })
    }

    /// `Command::SetAutoHyphenation` (issue #1215): the whole document's, so
    /// one step whatever is selected; no reviewer decides about it, as in
    /// Word.
    pub(crate) fn do_set_auto_hyphenation(&mut self, on: bool) -> Event {
        if self.undo.current().settings.auto_hyphenation == on {
            return self.selection_changed();
        }
        let mut doc = self.undo.current().clone();
        doc.settings.auto_hyphenation = on;
        self.push_edit(doc);
        let said = if on {
            "Automatic hyphenation on"
        } else {
            "Automatic hyphenation off"
        };
        let evt = self.page_marks_changed();
        if !matches!(evt, Event::Error { .. }) {
            self.announce(AnnouncementPriority::Polite, said);
        }
        evt
    }
}
