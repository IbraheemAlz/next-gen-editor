//! Page setup by command: margins, paper, orientation, section direction,
//! vertical alignment and mirrored margins (`Command::SetPageSetup` and the
//! commands that set one of them alone), columns, and which sections they all
//! are for (issue #998).

use crate::{Engine, full_page_rect, ordered, to_bridge_pos, to_engine_pos};
use bridge::{
    AnnouncementPriority, BridgeColumn, ErrorKind, Event, LogicalPos, PageSetupScope,
    PageVerticalAlignment as Vertical, SectionPart, SelectionKind,
};
use engine::{
    PagePart, PageSetupChange, PageVAlign, PartPages, PartRefusal, Section, SectionScope,
    same_page_length as same,
};
use std::ops::RangeInclusive;

/// Issue #1080 — what Word's dialog calls each value.
const VERTICAL: [(Vertical, PageVAlign); 4] = [
    (Vertical::Top, PageVAlign::Top),
    (Vertical::Center, PageVAlign::Center),
    (Vertical::Justified, PageVAlign::Both),
    (Vertical::Bottom, PageVAlign::Bottom),
];

pub(crate) fn vertical_to_engine(v: Vertical) -> PageVAlign {
    let same = VERTICAL.iter().find(|(name, _)| *name == v);
    same.map_or_else(Default::default, |(_, v)| *v)
}

pub(crate) fn vertical_to_bridge(v: PageVAlign) -> Vertical {
    let same = VERTICAL.iter().find(|(_, value)| *value == v);
    same.map_or_else(Default::default, |(name, _)| *name)
}

impl Engine {
    /// The sections a page setup command changes: with `at` the one
    /// containing it, else every one the live selection touches (a caret:
    /// its own). While a header, a footer, a note or a text box is open, it
    /// is the section of its page: a place in there says nothing about the
    /// body. The journal keeps the selection a replay needs, so a command
    /// without a place replays on the same sections.
    pub(crate) fn section_scope(
        &self,
        command: &str,
        at: Option<LogicalPos>,
    ) -> Result<SectionScope, Box<Event>> {
        at.filter(|_| !self.story_active())
            .map(|at| to_engine_pos(at).into())
            .or_else(|| self.selection_scope())
            .ok_or_else(|| {
                Box::new(Event::error_kind(
                    ErrorKind::NoSelection,
                    format!("{command}: no caret (pass `at` or set a selection first)"),
                ))
            })
    }

    fn selection_scope(&self) -> Option<SectionScope> {
        if self.story_active() {
            let (block, _) = self.section_anchor_for_toggles();
            return Some(engine::LogicalPos::new(engine::BlockPath::top(block), 0).into());
        }
        let selection = self.settled_selection()?;
        let (from, to) = ordered(selection.anchor, selection.caret);
        Some(SectionScope::Range {
            from: to_engine_pos(from),
            to: to_engine_pos(to),
            with_end_mark: self.live_mark_selection().is_some(),
        })
    }

    /// The indices of `sections` a command without a place changes: what the
    /// menus and the dialog show. `own` is the caret's.
    pub(crate) fn selected_sections(
        &self,
        sections: &[Section],
        own: usize,
    ) -> RangeInclusive<usize> {
        let scope = self.selection_scope();
        let blocks = scope.map(|scope| self.undo.current().blocks_of_scope(&scope));
        let holds = |s: &Section| {
            blocks.is_some_and(|(first, last)| s.start_block <= last && first < s.end_block)
        };
        match (
            sections.iter().position(holds),
            sections.iter().rposition(holds),
        ) {
            (Some(first), Some(last)) => first..=last,
            _ => own..=own,
        }
    }

    /// `Command::SetPageSetup`: for sections there are, or for a part of the
    /// document that becomes sections of its own.
    pub(crate) fn do_apply_page_setup(
        &mut self,
        at: Option<LogicalPos>,
        apply_to: PageSetupScope,
        change: PageSetupChange,
    ) -> Event {
        const NAME: &str = "SetPageSetup";
        let scope = match apply_to {
            PageSetupScope::Selection => self.section_scope(NAME, at),
            PageSetupScope::WholeDocument => Ok(SectionScope::Document),
            PageSetupScope::ThisPointForward => {
                let from = match at {
                    Some(at) => Self::resolve_edit_pos_in(self.undo.current(), NAME, at),
                    None => self.live_range(NAME).map(|(from, _)| from),
                };
                let part = from.map(|from| PagePart::From(to_engine_pos(from)));
                return self.do_set_part_page_setup(NAME, part, &change);
            }
            PageSetupScope::SelectedText => {
                let part = self.live_range(NAME).map(|(from, to)| PagePart::Text {
                    from: to_engine_pos(from),
                    to: to_engine_pos(to),
                    with_end_mark: self.live_mark_selection().is_some(),
                });
                return self.do_set_part_page_setup(NAME, part, &change);
            }
        };
        self.do_set_page_setup(NAME, scope, change)
    }

    /// The two ends of the live selection, in document order.
    fn live_range(&self, command: &str) -> Result<(LogicalPos, LogicalPos), Box<Event>> {
        let selection = self.settled_selection();
        let range = selection.map(|s| ordered(s.anchor, s.caret));
        range.ok_or_else(|| {
            Box::new(Event::error_kind(
                ErrorKind::NoSelection,
                format!("{command}: no caret (pass `at` or set a selection first)"),
            ))
        })
    }

    /// Issue #1076 — the page setup of a part of the document, the breaks it
    /// needs included ([`engine::DocumentTree::try_set_page_setup_of`]), as
    /// one undo step.
    fn do_set_part_page_setup(
        &mut self,
        command: &str,
        part: Result<PagePart, Box<Event>>,
        change: &PageSetupChange,
    ) -> Event {
        let part = match part {
            Ok(part) => part,
            Err(e) => return *e,
        };
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let doc = self.undo.current();
        let (kind, text) = match doc.try_set_page_setup_of(&part, change, review) {
            Ok(None) => return self.selection_changed(),
            Ok(Some(pages)) => return self.commit_part_pages(pages),
            Err(PartRefusal::Nothing) => (ErrorKind::NoSelection, "no text is selected".into()),
            Err(PartRefusal::InTable) => (
                ErrorKind::InTableCell,
                "no section begins inside a table; place the caret outside it".into(),
            ),
            Err(PartRefusal::NoTextArea(room)) => (ErrorKind::OutOfRange, room.to_string()),
            Err(PartRefusal::Control(why)) => return self.refuse_control_edit(command, None, why),
        };
        Event::error_kind(kind, format!("{command}: {text}"))
    }

    /// Make `pages` the document; what is selected stays selected.
    fn commit_part_pages(&mut self, pages: PartPages) -> Event {
        let moved = |pos: &LogicalPos, ends: bool| {
            to_bridge_pos(pages.moved(&to_engine_pos(pos.clone()), ends))
        };
        let marked = self.live_mark_selection().is_some();
        let selection = self.selection.clone().map(|mut s| {
            let (from, to) = ordered(s.anchor.clone(), s.caret.clone());
            let ends = |pos: &LogicalPos| from != to && *pos == to;
            (s.anchor, s.caret) = (
                moved(&s.anchor, ends(&s.anchor)),
                moved(&s.caret, ends(&s.caret)),
            );
            if let SelectionKind::TableCells { table_path, .. } = &mut s.kind {
                let path = std::mem::take(table_path);
                *table_path = moved(&LogicalPos { path, offset: 0 }, false).path;
            }
            s
        });
        let breaks = pages.break_count();
        let on_a_page = self.laid_out_caret().is_some();
        self.push_edit(pages.doc);
        self.selection = selection;
        if marked {
            self.note_selection_includes_its_mark();
        }
        match breaks {
            0 => {}
            1 => self.announce(
                AnnouncementPriority::Polite,
                "Section break (next page) inserted",
            ),
            _ => self.announce(
                AnnouncementPriority::Polite,
                "Section breaks (next page) inserted",
            ),
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        /* Issue #1332 — the part begins on a page of its own, and on its paper
        the caret's line can stand below the pages laid out so far. */
        let caret = self.selection.as_ref().map(|s| s.caret.clone());
        if let Some(caret) = caret.filter(|_| on_a_page)
            && let Err(e) = self.lazy_nav_reach_pos(&caret)
        {
            return *e;
        }
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// Issues #874 / #610 — `Command::SetPageSetup`, and the commands that
    /// set one part of it alone (`SetPageMargins`, `SetPageOrientation`,
    /// `SetSectionDirection`): every part named is made together, or none.
    /// `command` is the wire name a refusal starts with.
    ///
    /// Issue #503 - what no single field shows (the guard bounded each
    /// margin to 0..=1584): the pair on one axis must leave at least 0.1 in
    /// of text area on EVERY changed section's page as it will lie, its
    /// binding gutter (#610) included.
    pub(crate) fn do_set_page_setup(
        &mut self,
        command: &str,
        scope: Result<SectionScope, Box<Event>>,
        change: PageSetupChange,
    ) -> Event {
        let scope = match scope {
            Ok(scope) => scope,
            Err(e) => return *e,
        };
        match self.undo.current().try_set_page_setup_at(scope, &change) {
            Ok(new_doc) => self.commit_page_setup(new_doc),
            Err(no_room) => {
                Event::error_kind(ErrorKind::OutOfRange, format!("{command}: {no_room}"))
            }
        }
    }

    /// `Command::SetColumns` (Sprint 2 UI Edition) — set the multi-column
    /// layout of its sections via
    /// [`engine::DocumentTree::try_set_section_columns_at`] and re-flow.
    /// Issue #705 — a `cols` list makes them columns of their own widths,
    /// fitted to each section's text width; `separator` is Word's "Line
    /// between" (`None` = as it is).
    pub(crate) fn do_set_columns(
        &mut self,
        at: Option<LogicalPos>,
        count: u8,
        gutter_pt: f32,
        cols: Vec<BridgeColumn>,
        separator: Option<bool>,
    ) -> Event {
        let spec = if cols.is_empty() {
            engine::ColumnSpec::equal(count, gutter_pt)
        } else {
            let cols = cols
                .into_iter()
                .map(|c| engine::ColumnDef {
                    width_pt: c.width_pt,
                    space_pt: c.space_pt,
                })
                .collect();
            engine::ColumnSpec::uneven(cols, gutter_pt)
        };
        let scope = match self.section_scope("SetColumns", at) {
            Ok(scope) => scope,
            Err(e) => return *e,
        };
        let new_doc = self
            .undo
            .current()
            .try_set_section_columns_at(scope, spec, separator);
        self.commit_page_setup(new_doc)
    }
}

/// What `sections` do not agree on (`BridgeSectionGeometry.mixed`).
pub(crate) fn mixed_parts(sections: &[Section]) -> Vec<SectionPart> {
    type Agree = fn(&Section, &Section) -> bool;
    const PARTS: [(SectionPart, Agree); 11] = [
        (SectionPart::PaperSize, |a, b| {
            let sides = |s: &Section| {
                let (w, h) = (s.geometry.width, s.geometry.height);
                (w.min(h), w.max(h))
            };
            let (a, b) = (sides(a), sides(b));
            same(a.0, b.0) && same(a.1, b.1)
        }),
        (SectionPart::Orientation, |a, b| {
            let landscape = |s: &Section| s.geometry.width > s.geometry.height;
            landscape(a) == landscape(b)
        }),
        /* An exact margin (#872) shows as the distance it is. */
        (SectionPart::MarginTop, |a, b| {
            same(a.geometry.margin_top.abs(), b.geometry.margin_top.abs())
        }),
        (SectionPart::MarginRight, |a, b| {
            same(a.geometry.margin_right, b.geometry.margin_right)
        }),
        (SectionPart::MarginBottom, |a, b| {
            same(
                a.geometry.margin_bottom.abs(),
                b.geometry.margin_bottom.abs(),
            )
        }),
        (SectionPart::MarginLeft, |a, b| {
            same(a.geometry.margin_left, b.geometry.margin_left)
        }),
        (SectionPart::Direction, |a, b| a.bidi == b.bidi),
        (SectionPart::Columns, |a, b| {
            let (a, b) = (&a.columns, &b.columns);
            let widths = a.cols.iter().zip(&b.cols);
            a.column_count() == b.column_count()
                && a.has_explicit_widths() == b.has_explicit_widths()
                && a.separator == b.separator
                && (!a.is_multi() || same(a.gutter_pt, b.gutter_pt))
                && widths
                    .into_iter()
                    .all(|(a, b)| same(a.width_pt, b.width_pt) && same(a.space_pt, b.space_pt))
        }),
        (SectionPart::LineNumbering, |a, b| {
            a.line_numbering == b.line_numbering
        }),
        (SectionPart::PageBorders, |a, b| {
            a.page_borders == b.page_borders
        }),
        (SectionPart::VerticalAlignment, |a, b| {
            a.v_align == b.v_align
        }),
    ];
    let Some((first, rest)) = sections.split_first() else {
        return Vec::new();
    };
    PARTS
        .iter()
        .filter(|(_, agree)| rest.iter().any(|s| !agree(first, s)))
        .map(|&(part, _)| part)
        .collect()
}
