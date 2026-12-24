//! Issue #848 — what Word's formatting keys do to a selection that no
//! existing range command said: each paragraph and each run moves from
//! where it IS.
//!
//! - [`DocumentTree::try_step_font_size`]: every run steps from its own
//!   size (Word: "If the selection contains more than one font size, each
//!   size is increased to the next available setting").
//! - [`DocumentTree::try_align_to`]: Ctrl+L / Ctrl+R name a SIDE of the
//!   page; the model stores the logical alignment, so the side is resolved
//!   per paragraph from its direction. The keys toggle:
//!   [`DocumentTree::align_key_back`].
//! - [`DocumentTree::try_step_indent`]: Ctrl+M / Ctrl+Shift+M move the
//!   start indent to the next / previous half-inch stop; a list item
//!   changes its level, as Tab at its start does (issue #768).
//! - [`DocumentTree::try_space_lines`]: Ctrl+1 / Ctrl+2 / Ctrl+5.
//!
//! All compare with what the paragraph SHOWS (style and table style
//! included), so a command that would change nothing visible changes
//! nothing at all (`None`: no undo step).

use crate::numbering::{ListSynthesisKind, NumFmt};
use crate::point_bounds::MAX_POINT_FIELD_TWIPS;
use crate::shown_paragraph::ShownParagraph;
use crate::table_style::CellCascades;
use crate::tracked_format::Looks;
use crate::{
    Alignment, Ask, BlockPath, DocumentTree, INDENT_STOP_TWIPS, Indent, LogicalPos,
    MAX_FONT_SIZE_PT, ParagraphPatch, RangeTarget, ReviewStamp, SpanStyle, mutate_format_in_top,
    order_positions,
};

/// The sizes of Word's font-size box: Ctrl+Shift+> / Ctrl+Shift+< walk it.
/// The UI's size list shows the same (`@nge/ui` `FontPickers`).
pub const FONT_SIZE_LIST: [f32; 16] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0,
];

/// The smallest size a step reaches, Word's.
const MIN_STEP_PT: f32 = 1.0;

/// One step of the font size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontSizeStep {
    /// Ctrl+Shift+>: the next size of [`FONT_SIZE_LIST`]; tens above it.
    Larger,
    /// Ctrl+Shift+<: the previous one; single points below the list.
    Smaller,
    /// Ctrl+].
    PointUp,
    /// Ctrl+[.
    PointDown,
}

impl FontSizeStep {
    /// The size one step from `pt`, inside Word's range.
    pub fn from(self, pt: f32) -> f32 {
        let last = FONT_SIZE_LIST[FONT_SIZE_LIST.len() - 1];
        let next = match self {
            Self::PointUp => pt + 1.0,
            Self::PointDown => pt - 1.0,
            Self::Larger => FONT_SIZE_LIST
                .iter()
                .copied()
                .find(|&s| s > pt)
                .unwrap_or_else(|| ((pt / 10.0).floor() + 1.0) * 10.0),
            Self::Smaller if pt > last => (((pt / 10.0).ceil() - 1.0) * 10.0).max(last),
            Self::Smaller => FONT_SIZE_LIST
                .iter()
                .rev()
                .copied()
                .find(|&s| s < pt)
                .unwrap_or(pt - 1.0),
        };
        match self {
            /* A step never goes the other way at the ends of the range. */
            Self::PointUp | Self::Larger => next.min(MAX_FONT_SIZE_PT).max(pt),
            Self::PointDown | Self::Smaller => next.max(MIN_STEP_PT).min(pt),
        }
    }

    /// The sizes of text that shows `look`, one step on, each script's from
    /// its own; a size at the end of the list is not named.
    pub fn sizes(self, look: &SpanStyle, defaults: &SpanStyle) -> SpanStyle {
        let step = |shown: Option<f32>, fallback: Option<f32>| {
            let pt = shown.or(fallback)?;
            Some(self.from(pt)).filter(|next| *next != pt)
        };
        SpanStyle {
            font_size: step(look.font_size, defaults.font_size),
            font_size_cs: step(look.font_size_cs, defaults.font_size_cs),
            ..SpanStyle::default()
        }
    }
}

/// Where the lines of a paragraph go: Ctrl+L / E / R / J say it as seen on
/// the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignTo {
    Left,
    Center,
    Right,
    Justify,
    /// The side the text of the paragraph starts on ...
    Start,
    /// ... and the other one.
    End,
    Distribute,
    LowKashida,
    MediumKashida,
    HighKashida,
}

impl AlignTo {
    /// The logical alignment this is in a paragraph of that direction.
    pub fn in_paragraph(self, rtl: bool) -> Alignment {
        match (self, rtl) {
            (Self::Start, _) | (Self::Left, false) | (Self::Right, true) => Alignment::Start,
            (Self::End, _) | (Self::Right, false) | (Self::Left, true) => Alignment::End,
            (Self::Center, _) => Alignment::Center,
            (Self::Justify, _) => Alignment::Justify,
            (Self::Distribute, _) => Alignment::Distribute,
            (Self::LowKashida, _) => Alignment::LowKashida,
            (Self::MediumKashida, _) => Alignment::MediumKashida,
            (Self::HighKashida, _) => Alignment::HighKashida,
        }
    }

    /// The alignment `align`, whatever side of the page that is.
    pub(crate) fn logical(align: Alignment) -> Self {
        match align {
            Alignment::Start => Self::Start,
            Alignment::End => Self::End,
            Alignment::Center => Self::Center,
            Alignment::Justify => Self::Justify,
            Alignment::Distribute => Self::Distribute,
            Alignment::LowKashida => Self::LowKashida,
            Alignment::MediumKashida => Self::MediumKashida,
            Alignment::HighKashida => Self::HighKashida,
        }
    }

    /// The side of the page the lines of a paragraph aligned so stand at.
    pub(crate) fn of(align: Alignment, rtl: bool) -> Self {
        match (align, rtl) {
            (Alignment::Start, false) | (Alignment::End, true) => Self::Left,
            (Alignment::End, false) | (Alignment::Start, true) => Self::Right,
            (align, _) => Self::logical(align),
        }
    }
}

impl DocumentTree {
    /// Issue #848 — align every paragraph of the range to `to`.
    pub fn try_align_to(&self, start: LogicalPos, end: LogicalPos, to: AlignTo) -> Option<Self> {
        let patch = ParagraphPatch {
            align: Ask::Is(to),
            ..ParagraphPatch::default()
        };
        self.try_set_paragraph_settings(start, end, &patch)
    }

    /// Issue #848 — the alignment keys toggle, as in Word for the web (read
    /// from its saved files, 2026-12-24). `Some`: every paragraph of
    /// `targets` shows `to` already, so the key takes it back, and this is
    /// what they become: their start side, or justified when `to` is that
    /// side itself (the first paragraph's direction decides). `None`: the key
    /// aligns ([`Self::try_align_to`]).
    pub fn align_key_back(&self, targets: &[RangeTarget], to: AlignTo) -> Option<Alignment> {
        let mut places = CellCascades::of(self);
        let mut back = None;
        for t in self.paragraph_targets(targets) {
            let para = self.paragraph_at_path(&t.path)?;
            let shown = ShownParagraph::over(places.at(&t.path), &self.style_defaults, para);
            let align = to.in_paragraph(shown.rtl);
            if shown.props.alignment.unwrap_or(Alignment::Start) != align {
                return None;
            }
            back = back.or(Some(match align {
                Alignment::Start => Alignment::Justify,
                _ => Alignment::Start,
            }));
        }
        back
    }

    /// Issue #848 — `multiple` lines of spacing (1, 1.5, 2) in every
    /// paragraph of the range.
    pub fn try_space_lines(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        multiple: f32,
    ) -> Option<Self> {
        self.try_set_line_spacing(start, end, multiple)
    }

    /// Issue #848 — one indent step in (`more`) or out for every paragraph
    /// of the range (module docs). A caret in the first item of its list
    /// moves the whole list, as Tab does.
    pub fn try_step_indent(&self, start: LogicalPos, end: LogicalPos, more: bool) -> Option<Self> {
        if start == end && self.step_moves_list(&start.path, more) {
            return self.shift_list_indent_at(&start.path, if more { 1 } else { -1 });
        }
        self.try_step_items(start, end, more)
    }

    /// ... and which caret does.
    pub fn step_moves_list(&self, path: &BlockPath, more: bool) -> bool {
        let item = self.paragraph_at_path(path).and_then(|p| p.list_item);
        self.level_key_moves_list(path) && (more || item.is_some_and(|i| i.ilvl == 0))
    }

    /// [`Self::try_step_indent`] of the paragraphs, each for itself: what
    /// their list says of its levels stays as it is.
    pub fn try_step_items(&self, start: LogicalPos, end: LogicalPos, more: bool) -> Option<Self> {
        let (start, end) = order_positions(start, end);
        let delta = if more { 1 } else { -1 };
        let listed = self.try_change_list_level_on_range(start.clone(), end.clone(), delta);
        let doc = listed.as_ref().unwrap_or(self);
        let indented = doc.try_change_settings(start, end, &mut |para, shown| ParagraphPatch {
            start: match para.list_item {
                Some(_) => Ask::Leave,
                None => Ask::Is(indent_stop(&shown.indent, more)),
            },
            ..ParagraphPatch::default()
        });
        indented.or(listed)
    }

    /// Issue #848 — does every paragraph of `targets` already show a list
    /// marker of `kind` (a list key then takes the list away)?
    pub fn shows_list(&self, targets: &[RangeTarget], kind: ListSynthesisKind) -> bool {
        self.shown_list_kind(targets) == Some(kind)
    }

    /// Issue #863 — the kind of list every paragraph of `targets` shows a
    /// marker of; `None` when one shows none, or another.
    pub fn shown_list_kind(&self, targets: &[RangeTarget]) -> Option<ListSynthesisKind> {
        let targets = self.paragraph_targets(targets);
        let mut kinds = targets.iter().map(|t| {
            let item = self.paragraph_at_path(&t.path)?.list_item?;
            match self.numbering.level_for(item.num_id, item.ilvl)?.num_fmt {
                NumFmt::Bullet => Some(ListSynthesisKind::Bullet),
                NumFmt::None => None,
                _ => Some(ListSynthesisKind::Number),
            }
        });
        let first = kinds.next()??;
        kinds.all(|kind| kind == Some(first)).then_some(first)
    }

    /// Issue #848 — one font-size step for the characters (and covered
    /// marks) of `targets`, each run from its own size. `defaults`: the size
    /// text no level sizes is laid out at. Recorded as `review` says.
    pub fn try_step_font_size(
        &self,
        targets: &[RangeTarget],
        step: FontSizeStep,
        defaults: &SpanStyle,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        let paths: Vec<BlockPath> = targets.iter().map(|t| t.path.clone()).collect();
        let mut looks = Looks::of(self);
        let mut blocks = self.blocks.clone();
        mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let target = &targets[k];
            let look = looks.at(&target.path, para.style_id.as_deref());
            let stepped = |own: SpanStyle| {
                let sizes = step.sizes(&look.of(&own), defaults);
                look.set_by_hand(own, &sizes)
            };
            if target.lo < target.hi {
                *para = para.restyle_pieces(target.lo, target.hi, &[], |_, own| stepped(own));
            }
            if target.mark {
                let own = para.mark_style.as_deref().cloned().unwrap_or_default();
                para.mark_style = para.mark_from(stepped(own));
            }
        })
        .then(|| {
            self.with_blocks(blocks)
                .settle_format_changes(self, targets, review)
        })
    }
}

/// The start indent one half-inch stop on from `indent`'s; out never past
/// the point where the first line meets the margin.
pub(crate) fn indent_stop(indent: &Indent, more: bool) -> i32 {
    let at = indent.start_twips;
    if more {
        let next = (at.div_euclid(INDENT_STOP_TWIPS) + 1) * INDENT_STOP_TWIPS;
        return next.min(MAX_POINT_FIELD_TWIPS).max(at);
    }
    let floor = (indent.hanging_twips - indent.first_line_twips).max(0);
    let previous = (at - 1).div_euclid(INDENT_STOP_TWIPS) * INDENT_STOP_TWIPS;
    previous.max(floor).min(at)
}
