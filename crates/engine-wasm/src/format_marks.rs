//! Issue #1261 — the formatting marks on the pages of the screen: the switch,
//! what the breaks are called, and which paragraph of a page ends a section.
//!
//! Where a mark stands and what it looks like is [`layout::format_marks`]'s;
//! this module hands the painter one [`MarkSheet`] per page. **View state and
//! nothing else:** no undo step, no part of the document or of a layout key; the
//! shell tells every engine anew (`setupEngine`). An export lays out and paints
//! on its own and never asks here.
//!
//! Issue #910 — as in Word, hidden text shows with the marks, and by a switch of
//! its own without them. That does lay out anew, where the document hides
//! something ([`Engine::show_hidden_as_told`]), and an edit made meanwhile went
//! by it: so the switch stands in the crash log, and in a recovery snapshot.

use super::*;
use crate::lazy_nav::top_block_of;
use crate::page_facts::new_name;
use layout::{BreakKind, BreakNames, MarkSheet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A longer name is cut: it stands on one dotted line.
const MAX_NAME_CHARS: usize = 80;

/// The size of the names, in points.
const NAME_PT: f32 = 8.0;

/// The switch and what it needs to paint.
#[derive(Default)]
pub(crate) struct FormatMarks {
    on: bool,
    /// Hidden text shows while they are off too.
    hidden_text: bool,
    /// What the breaks are called, by [`BreakKind::ALL`].
    words: [String; BreakKind::ALL.len()],
    /// The words as lines of letters, for one zoom and one set of faces.
    names: RefCell<Option<Named>>,
}

impl FormatMarks {
    /// Whether the screen shows hidden text.
    pub(crate) fn shows_hidden_text(&self) -> bool {
        self.on || self.hidden_text
    }

    /// As the session that is restored had it, until the shell says what this
    /// one has.
    pub(crate) fn restore_hidden_text(&mut self, shown: bool) {
        self.hidden_text = shown;
    }
}

struct Named {
    scale: u32,
    faces: u64,
    lines: Rc<BreakNames>,
    /// Names these very lines, for the pages painted with them.
    stamp: u64,
}

/// What the marks of one paint need besides the pages.
pub(crate) struct ShownMarks {
    names: Rc<BreakNames>,
    stamp: u64,
    /// The top-level block each section but the last one ends with, in order,
    /// and how the next one starts.
    ends: Vec<(u32, BreakKind)>,
}

impl ShownMarks {
    /// The sheet of `page`, whose blocks stand at `paths`.
    pub(crate) fn sheet<'a>(
        &'a self,
        page: &'a PageBox,
        paths: &[EngineBlockPath],
    ) -> MarkSheet<'a> {
        let ends_at = |path: &EngineBlockPath| {
            let block = top_block_of(path).filter(|_| path.steps.len() == 1)?;
            let i = self.ends.binary_search_by_key(&block, |&(b, _)| b).ok()?;
            Some(self.ends[i].1)
        };
        let blocks = page.blocks.iter().zip(paths);
        MarkSheet {
            names: &self.names,
            sections: blocks
                .filter_map(|(block, path)| Some((block.as_paragraph()?, ends_at(path)?)))
                .collect(),
        }
    }

    /// The name of the page `stamp` painted with `sheet`: another one than
    /// without marks, and than with other marks.
    pub(crate) fn stamp(&self, stamp: u64, sheet: &MarkSheet<'_>) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (stamp, self.stamp).hash(&mut h);
        for (_, kind) in &sheet.sections {
            kind.hash(&mut h);
        }
        h.finish()
    }
}

impl Engine {
    /// `Command::SetFormattingMarks`. The layout stays as it is, but for hidden
    /// text: the canvases on show are painted again, and no others.
    pub(crate) fn do_set_formatting_marks(
        &mut self,
        on: bool,
        names: bridge::FormattingMarkNames,
        hidden_text: bool,
    ) -> Event {
        let bridge::FormattingMarkNames {
            page,
            column,
            section_next_page,
            section_continuous,
            section_even_page,
            section_odd_page,
        } = names;
        /* By `BreakKind::ALL`. */
        let words = [
            page,
            column,
            section_next_page,
            section_continuous,
            section_even_page,
            section_odd_page,
        ]
        .map(|name| name.chars().take(MAX_NAME_CHARS).collect::<String>());
        let turned = self.format_marks.on != on;
        let text_turned = self.format_marks.hidden_text != hidden_text;
        let renamed = self.format_marks.words != words;
        if renamed {
            self.format_marks.words = words;
            self.format_marks.names.replace(None);
        }
        if !turned && !text_turned && !(renamed && on) {
            return self.marks_answer();
        }
        self.format_marks.on = on;
        self.format_marks.hidden_text = hidden_text;
        self.show_hidden_as_told();
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        let said = match (turned, text_turned) {
            (true, _) if on => Some("Formatting marks shown"),
            (true, _) => Some("Formatting marks hidden"),
            (false, true) if hidden_text => Some("Hidden text shown"),
            (false, true) => Some("Hidden text not shown"),
            (false, false) => None,
        };
        if let Some(said) = said.filter(|_| self.layout_cfg.is_some()) {
            self.announce(AnnouncementPriority::Polite, said);
        }
        self.marks_answer()
    }

    /// Before the first page there is no caret to tell of.
    fn marks_answer(&mut self) -> Event {
        if self.layout_cfg.is_none() {
            return Event::Pong;
        }
        self.selection_changed()
    }

    /// The marks to paint; `None` while they are off.
    pub(crate) fn shown_marks(&self) -> Option<ShownMarks> {
        if !self.format_marks.on {
            return None;
        }
        let (names, stamp) = self.break_names();
        let kind_of = |s: &engine::Section| match s.section_type {
            engine::SectionType::NextPage => BreakKind::NextPage,
            engine::SectionType::Continuous => BreakKind::Continuous,
            engine::SectionType::EvenPage => BreakKind::EvenPage,
            engine::SectionType::OddPage => BreakKind::OddPage,
        };
        let ends = self.with_cached_sections(|sections| {
            let next = sections.iter().skip(1);
            next.filter_map(|s| Some((s.start_block.checked_sub(1)?, kind_of(s))))
                .collect()
        });
        Some(ShownMarks { names, stamp, ends })
    }

    /// The names of the breaks at this zoom, in the faces that are loaded.
    fn break_names(&self) -> (Rc<BreakNames>, u64) {
        let scale = self.scale();
        let primary = self.layout_cfg.as_ref().map(|c| c.font_id.as_str());
        let fonts = self.font_stack(primary.unwrap_or_default());
        let faces = fonts.fingerprint();
        let mut kept = self.format_marks.names.borrow_mut();
        if let Some(n) = kept.as_ref()
            && (n.scale, n.faces) == (scale.to_bits(), faces)
        {
            return (n.lines.clone(), n.stamp);
        }
        let line = |i: usize| name_line(&self.format_marks.words[i], NAME_PT * scale, &fonts);
        let named = Named {
            scale: scale.to_bits(),
            faces,
            lines: Rc::new(BreakNames(std::array::from_fn(line))),
            stamp: new_name(),
        };
        let out = (named.lines.clone(), named.stamp);
        *kept = Some(named);
        out
    }

    /// A break that can be seen can be removed: on the line that a page break
    /// ends the caret stands in FRONT of the break, never behind it, where
    /// Delete would eat the first letter of the next page. (The other breaks
    /// are in no line, or are the end of their paragraph.) `hint` says whether
    /// `pos` is the end of that line or the start of the next.
    pub(crate) fn in_front_of_page_break(
        &self,
        pos: BridgeLogicalPos,
        hint: LineHint,
    ) -> (BridgeLogicalPos, LineHint) {
        /* In a cell, a note or a band the character breaks no page. */
        if hint != LineHint::Preceding
            || pos.path.steps.len() != 1
            || self.active_story != StoryTarget::Body
        {
            return (pos, hint);
        }
        let path = bridge_to_engine_path(pos.path.clone());
        let doc = self.undo.current();
        let front = doc.paragraph_at_path(&path).and_then(|p| {
            let shown = CaretWalk::of(doc).text(&path)?;
            let end = shown.out_of_hidden(pos.offset, SeamSide::Before);
            let front = p.text.get(..end as usize)?;
            Some(front.strip_suffix(engine::text_input::PAGE_BREAK)?.len() as u32)
        });
        match front {
            Some(offset) => (BridgeLogicalPos { offset, ..pos }, LineHint::Following),
            None => (pos, hint),
        }
    }

    /// Where a drag to `pos` ends. A press behind the letters of such a line
    /// that slips a little is still a click: it does not take the break in, or
    /// the next letter would replace it.
    pub(crate) fn dragged_to(
        &self,
        pos: BridgeLogicalPos,
        hint: LineHint,
    ) -> (BridgeLogicalPos, LineHint) {
        let front = self.in_front_of_page_break(pos.clone(), hint);
        match &self.selection {
            Some(s) if s.anchor == front.0 => front,
            _ => (pos, hint),
        }
    }
}

/// `word` as a line of small letters; `None` for no word.
fn name_line(word: &str, px: f32, fonts: &FontStack) -> Option<layout::LineBox> {
    if word.trim().is_empty() {
        return None;
    }
    let span = StyleSpan {
        start: 0,
        end: word.len() as u32,
        px_size: px,
        color: layout::format_marks::NAME_COLOR,
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    };
    let base_direction = match text_pipeline::first_strong_direction(word) {
        Some(ShapingDirection::Rtl) => ShapingDirection::Rtl,
        _ => ShapingDirection::Ltr,
    };
    let name = layout::layout_paragraph(ParagraphConfig {
        text: word,
        fonts,
        inline_objects: &[],
        spans: &[span],
        base_direction,
        max_width: 1.0e6,
        line_height: px,
        line_height_exact: false,
        /* From the left edge of its room, whichever way it reads. */
        alignment: match base_direction {
            ShapingDirection::Rtl => Alignment::End,
            _ => Alignment::Start,
        },
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: px,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    });
    name.lines.into_iter().next()
}

/// The last paragraph a reader sees in the cell of `blocks` ends it.
pub(crate) fn end_the_cell(blocks: &mut [LayoutBlock]) {
    let shown = |b: &&mut LayoutBlock| match b {
        LayoutBlock::Paragraph(p) => !p.lines.is_empty(),
        _ => true,
    };
    if let Some(LayoutBlock::Paragraph(last)) = blocks.iter_mut().rev().find(shown) {
        last.flow.ends_cell = true;
    }
}
