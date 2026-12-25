//! The settings of a paragraph: what it shows of them, and a change to them
//! (issues #815 / #863 the boxes of the ribbon, #1214 the paragraph dialog).
//!
//! A change stores the least that shows what was asked for, by the rule of
//! `direct_format`: nothing where the paragraph shows it already, no value of
//! its own where what lies beneath (its style; for the indents of a list item
//! its list) says the same, else its DIRECT value, an explicit zero or "off"
//! included (issue #623). What nobody asked about keeps coming from where it
//! came from.

use crate::direct_format::{Own, settled};
use crate::page_decor::{
    own_line_number_switch, paragraph_suppresses_line_numbers, replace_in_bag,
};
use crate::shown_paragraph::ShownParagraph;
use crate::table_style::CellCascades;
use crate::{
    AlignTo, Alignment, AutoSpacing, BlockPath, DocumentTree, Indent, LineHeight, LogicalPos,
    ParaProperties, Paragraph, Spacing, SpacingZero, StyleCascade, TextDirection,
    mutate_format_in_top, order_positions,
};

/// The outline level of body text (`<w:outlineLvl w:val="9"/>`).
pub const BODY_TEXT_LEVEL: u8 = 9;

/// What a paragraph shows of its settings, as it lays out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParagraphSettings {
    pub direction: TextDirection,
    pub alignment: Alignment,
    /// 0 to 8, or [`BODY_TEXT_LEVEL`].
    pub outline_level: u8,
    pub indent: Indent,
    /// The space above and below: automatic gaps resolved, its table style's
    /// counted (Word's "Table Grid" has none), what its neighbours make of it
    /// (the larger gap wins, contextual spacing) not. These are the numbers
    /// of Word's Spacing boxes.
    pub gaps: Spacing,
    pub line: LineHeight,
    pub contextual_spacing: bool,
    pub widow_control: bool,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub suppress_line_numbers: bool,
    pub suppress_auto_hyphens: bool,
}

impl ParagraphSettings {
    fn rtl(&self) -> bool {
        self.direction == TextDirection::Rtl
    }

    /// The side of the page its lines stand at (issue #1200).
    pub fn side(&self) -> AlignTo {
        AlignTo::of(self.alignment, self.rtl())
    }

    /// Its indents from the left and from the right margin (issue #1200): a
    /// side of the page is the start of one paragraph and the end of another.
    pub fn indents_by_side(&self) -> (i32, i32) {
        let (start, end) = (self.indent.start_twips, self.indent.end_twips);
        if self.rtl() {
            (end, start)
        } else {
            (start, end)
        }
    }
}

/// What becomes of one setting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ask<T> {
    /// It stays as it is.
    #[default]
    Leave,
    /// The paragraph gives up its own value: what lies beneath shows again.
    Beneath,
    /// This is what it shows afterwards.
    Is(T),
}

impl<T> From<Option<T>> for Ask<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Leave, Self::Is)
    }
}

impl<T: Copy + PartialEq> Ask<T> {
    /// What becomes of the paragraph's own value (`direct_format`). It shows
    /// `shown`, and would show `beneath` without one.
    fn settled(&self, shown: T, beneath: T) -> Own {
        match self {
            Self::Leave => Own::Stays,
            Self::Beneath => Own::Goes,
            Self::Is(value) => settled(value, &shown, &beneath),
        }
    }

    /// The paragraph's own value afterwards, which is `own` now.
    fn settle(self, own: Option<T>, shown: T, beneath: T) -> Option<T> {
        match (self.settled(shown, beneath), self) {
            (Own::Stays, _) => own,
            (Own::Is, Self::Is(value)) => Some(value),
            _ => None,
        }
    }
}

/// A change to the settings of paragraphs; lengths in twips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphPatch {
    /// Without an `align` beside it the alignment to the start or the end of
    /// the text stays, so a paragraph that turns around changes sides.
    pub direction: Ask<TextDirection>,
    /// A side of the page, in the direction the paragraph has afterwards.
    pub align: Ask<AlignTo>,
    pub outline_level: Ask<u8>,
    pub start: Ask<i32>,
    pub end: Ask<i32>,
    /// The indents by the sides of the page; they win over the two above.
    pub left: Option<i32>,
    pub right: Option<i32>,
    /// The first line, seen from the others: further in, or (below 0) out.
    pub first_line: Ask<i32>,
    pub before: Ask<i32>,
    pub after: Ask<i32>,
    pub line: Ask<LineHeight>,
    pub contextual_spacing: Ask<bool>,
    pub widow_control: Ask<bool>,
    pub keep_next: Ask<bool>,
    pub keep_lines: Ask<bool>,
    pub page_break_before: Ask<bool>,
    pub suppress_line_numbers: Ask<bool>,
    pub suppress_auto_hyphens: Ask<bool>,
}

impl ParagraphPatch {
    /// The own properties of a paragraph after this change. It has `own` now
    /// and shows `shown`; `beneath` is what it would show without them, and
    /// `auto` the automatic gaps of that.
    pub(crate) fn over(
        &self,
        own: &ParaProperties,
        shown: &ParagraphSettings,
        (beneath, auto): (&ParagraphSettings, AutoSpacing),
    ) -> ParaProperties {
        let mut to = own.clone();
        to.direction = (self.direction).settle(own.direction, shown.direction, beneath.direction);
        let rtl = to.direction.unwrap_or(beneath.direction) == TextDirection::Rtl;
        let align = match self.align {
            Ask::Leave => Ask::Leave,
            Ask::Beneath => Ask::Beneath,
            Ask::Is(side) => Ask::Is(side.in_paragraph(rtl)),
        };
        to.alignment = align.settle(own.alignment, shown.alignment, beneath.alignment);
        to.indent = self.indent_over(own.indent, rtl, shown.indent, beneath.indent);

        /* A number switches the automatic gap beneath it off, as Word does
        (issue #818). */
        type Gap = (Option<i32>, Option<bool>);
        let gap = |ask: Ask<i32>, own: Gap, shown: i32, beneath: i32, auto: bool| match (
            ask.settled(shown, beneath),
            ask,
        ) {
            (Own::Stays, _) => own,
            (Own::Is, Ask::Is(twips)) => (Some(twips), auto.then_some(false)),
            _ => (None, None),
        };
        let before = own.names_space_before().then_some(own.spacing.before_twips);
        let after = own.names_space_after().then_some(own.spacing.after_twips);
        let before = gap(
            self.before,
            (before, own.auto_spacing.before),
            shown.gaps.before_twips,
            beneath.gaps.before_twips,
            auto.before_on(),
        );
        let after = gap(
            self.after,
            (after, own.auto_spacing.after),
            shown.gaps.after_twips,
            beneath.gaps.after_twips,
            auto.after_on(),
        );
        (to.spacing, to.spacing_zero) = (Spacing::default(), SpacingZero::default());
        if let Some(twips) = before.0 {
            to.set_space_before(twips);
        }
        if let Some(twips) = after.0 {
            to.set_space_after(twips);
        }
        to.auto_spacing = AutoSpacing {
            before: before.1,
            after: after.1,
        };
        to.line_height = self.line.settle(own.line_height, shown.line, beneath.line);

        macro_rules! settle {
            ($($own:ident),+) => {
                $(to.$own = self.$own.settle(own.$own, shown.$own, beneath.$own);)+
            };
        }
        settle!(keep_next, keep_lines, page_break_before);
        settle!(contextual_spacing, widow_control, suppress_auto_hyphens);
        settle!(outline_level);
        let numbers = own_line_number_switch(own);
        to.suppress_line_numbers = (self.suppress_line_numbers).settle(
            numbers,
            shown.suppress_line_numbers,
            beneath.suppress_line_numbers,
        );

        /* The writer takes these five from the grab bag (format-docx
        `ppr_child_is_read_only`), so the element goes with the value. */
        for (name, was, now) in [
            (
                "w:contextualSpacing",
                own.contextual_spacing,
                to.contextual_spacing,
            ),
            ("w:widowControl", own.widow_control, to.widow_control),
            (
                "w:suppressAutoHyphens",
                own.suppress_auto_hyphens,
                to.suppress_auto_hyphens,
            ),
            ("w:suppressLineNumbers", numbers, to.suppress_line_numbers),
        ] {
            if was != now {
                let element = now.map(|on| {
                    let off = if on { "" } else { " w:val=\"0\"" };
                    format!("<{name}{off}/>")
                });
                replace_in_bag(&mut to.grab_bag, name, element.as_deref());
            }
        }
        if own.outline_level != to.outline_level {
            let element = (to.outline_level).map(|l| format!("<w:outlineLvl w:val=\"{l}\"/>"));
            replace_in_bag(&mut to.grab_bag, "w:outlineLvl", element.as_deref());
        }
        to
    }

    /// Issue #1480 — in a file that does not say its look
    /// ([`DocumentTree::look_is_assumed`]) the paragraph itself (`own`, after
    /// this change) says what was asked for of the two settings that are
    /// assumed of it: the lines and the space below.
    fn say_assumed(&self, own: &mut ParaProperties) {
        if let Ask::Is(line) = self.line {
            own.line_height = Some(line);
        }
        if let Ask::Is(twips) = self.after
            && own.auto_spacing.after != Some(true)
        {
            own.set_space_after(twips);
        }
    }

    fn indent_over(&self, own: Indent, rtl: bool, shown: Indent, beneath: Indent) -> Indent {
        let (at_start, at_end) = if rtl {
            (self.right, self.left)
        } else {
            (self.left, self.right)
        };
        let start = at_start.map_or(self.start, Ask::Is).settle(
            own.names_start().then_some(own.start_twips),
            shown.start_twips,
            beneath.start_twips,
        );
        let end = at_end.map_or(self.end, Ask::Is).settle(
            own.names_end().then_some(own.end_twips),
            shown.end_twips,
            beneath.end_twips,
        );
        let first = self.first_line.settle(
            own.names_first_line().then_some(own.first_line()),
            shown.first_line(),
            beneath.first_line(),
        );
        let mut to = Indent::default();
        if let Some(twips) = start {
            to.set_start(twips);
        }
        if let Some(twips) = end {
            to.set_end(twips);
        }
        if let Some(twips) = first {
            to.set_first_line_to(twips);
        }
        to
    }
}

/// Points to twips.
fn twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

impl DocumentTree {
    /// Change the settings of every paragraph the range reaches (module
    /// docs). `None` when no paragraph changes: no undo step.
    pub fn try_set_paragraph_settings(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        patch: &ParagraphPatch,
    ) -> Option<Self> {
        self.try_change_settings(start, end, &mut |_, _| *patch)
    }

    /// [`Self::try_set_paragraph_settings`], the change asked for paragraph by
    /// paragraph, of what it shows.
    pub(crate) fn try_change_settings(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        change: &mut dyn FnMut(&Paragraph, &ParagraphSettings) -> ParagraphPatch,
    ) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        let paths = self.range_paragraph_paths(&start, &end);
        let cascade = self.style_cascade();
        let mut places = CellCascades::of(self);
        let mut blocks = self.blocks.clone();
        let assumed = self.look_is_assumed();
        let mut turned = Vec::new();
        let changed = mutate_format_in_top(&mut blocks, &paths, |i, para| {
            let here = places.at(&paths[i]);
            let shown = self.settings_of(here, para);
            let (beneath, auto) = self.settings_beneath(here, para);
            let patch = change(para, &shown);
            let mut own = patch.over(&para.direct_overrides, &shown, (&beneath, auto));
            if assumed {
                patch.say_assumed(&mut own);
            }
            /* In a line without text the first letter decides the direction
            when nothing says it (issue #731), so there it is said. */
            if let Ask::Is(direction) = patch.direction
                && para.props.direction.is_none()
                && crate::text_input::holds_no_text(&para.text)
            {
                own.direction = Some(direction);
            }
            if own != para.direct_overrides {
                if own.direction != para.direct_overrides.direction {
                    turned.push(paths[i].clone());
                }
                para.direct_overrides = own;
                cascade.recompute(para, &self.style_defaults);
            }
        });
        let doc = changed.then(|| self.with_blocks(blocks))?;
        if turned.is_empty() {
            return Some(doc);
        }
        /* The digits of a list are those of its text, and a number in words is
        in the paragraph's language, which the direction decides (issue #889). */
        Some(
            doc.with_button_lists_turned(&turned)
                .with_list_markers_refreshed(),
        )
    }

    /// Set the space before / after (points; `None` leaves that gap as it is)
    /// of every paragraph the range reaches.
    pub fn try_set_paragraph_spacing(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        before_pt: Option<f32>,
        after_pt: Option<f32>,
    ) -> Option<Self> {
        let patch = ParagraphPatch {
            before: before_pt.map(twips).into(),
            after: after_pt.map(twips).into(),
            ..ParagraphPatch::default()
        };
        self.try_set_paragraph_settings(start, end, &patch)
    }

    /// What the paragraphs at `paths` show, each read once.
    pub fn paragraph_settings<'a>(
        &'a self,
        paths: &'a [BlockPath],
    ) -> impl Iterator<Item = ParagraphSettings> + 'a {
        let mut places = CellCascades::of(self);
        paths.iter().filter_map(move |path| {
            Some(self.settings_of(places.at(path), self.paragraph_at_path(path)?))
        })
    }

    /// What the paragraphs at `paths` would show without values of their own.
    pub fn paragraph_settings_beneath<'a>(
        &'a self,
        paths: &'a [BlockPath],
    ) -> impl Iterator<Item = ParagraphSettings> + 'a {
        let mut places = CellCascades::of(self);
        paths.iter().filter_map(move |path| {
            let para = self.paragraph_at_path(path)?;
            Some(self.settings_beneath(places.at(path), para).0)
        })
    }

    /// What `para` shows over the cascade of its place.
    fn settings_of(&self, here: StyleCascade<'_>, para: &Paragraph) -> ParagraphSettings {
        let shown = ShownParagraph::over(here, &self.style_defaults, para);
        let beneath = para.indent_beneath(shown.props.indent);
        let indent = para.direct_overrides.indent.over(beneath);
        self.settings_in(&shown.props, indent, shown.rtl)
    }

    /// ... and without values of its own, with the automatic gaps of that.
    pub(crate) fn settings_beneath(
        &self,
        here: StyleCascade<'_>,
        para: &Paragraph,
    ) -> (ParagraphSettings, AutoSpacing) {
        let style = para.style_id.as_deref();
        let props = here.para(&self.style_defaults, style);
        let rtl = here.direction(style) == Some(TextDirection::Rtl);
        let indent = para.indent_beneath(props.indent);
        (self.settings_in(&props, indent, rtl), props.auto_spacing)
    }

    fn settings_in(&self, props: &ParaProperties, indent: Indent, rtl: bool) -> ParagraphSettings {
        ParagraphSettings {
            direction: if rtl {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            },
            alignment: props.alignment.unwrap_or(Alignment::Start),
            outline_level: props.outline_level.unwrap_or(BODY_TEXT_LEVEL),
            indent,
            gaps: props.gaps_twips(self.settings.no_html_auto_spacing),
            line: props.line_height.unwrap_or(LineHeight::SINGLE),
            contextual_spacing: props.contextual_spacing == Some(true),
            widow_control: props.widow_control_on(self.settings.widow_control_default),
            keep_next: props.keep_next_on(),
            keep_lines: props.keep_lines_on(),
            page_break_before: props.page_break_before_on(),
            suppress_line_numbers: paragraph_suppresses_line_numbers(props),
            suppress_auto_hyphens: props.suppress_auto_hyphens == Some(true),
        }
    }
}

#[cfg(test)]
#[path = "paragraph_settings_tests.rs"]
mod tests;
