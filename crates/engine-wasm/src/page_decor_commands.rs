//! Issue #865 — the page decoration a user sets: page borders
//! (`Command::SetPageBorders`), line numbers (`Command::SetLineNumbering`,
//! `Command::SuppressLineNumbers`), and their read-back for the menus.
//!
//! The section commands commit through `Engine::commit_page_setup` like
//! every other page setup (#812: nothing changed = no undo step). A tracked
//! section change is Word's `<w:sectPrChange>`, which the engine does not
//! write yet, so with review mode on they are refused by name
//! ([`Engine::refuse_untracked`]) instead of slipping past the reviewer.
//! The suppression is paragraph formatting and is recorded like the rest.

use crate::{Engine, bridge_path_to_engine, bridge_to_engine_stroke, ordered};
use bridge::{
    BlockPath, BorderColor, BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders,
    BridgeLineNumbering, ErrorKind, Event, LineNumberRestart, LineNumberingPatch, LogicalPos,
    LogicalRange, PageBorderPages, PageBorderSides, PageBordersPatch,
};

fn restart_to_engine(r: LineNumberRestart) -> engine::LineNumberRestart {
    match r {
        LineNumberRestart::EachPage => engine::LineNumberRestart::NewPage,
        LineNumberRestart::EachSection => engine::LineNumberRestart::NewSection,
        LineNumberRestart::Continuous => engine::LineNumberRestart::Continuous,
    }
}

pub(crate) fn line_numbering_to_bridge(n: engine::LineNumbering) -> BridgeLineNumbering {
    BridgeLineNumbering {
        restart: match n.restart {
            engine::LineNumberRestart::NewPage => LineNumberRestart::EachPage,
            engine::LineNumberRestart::NewSection => LineNumberRestart::EachSection,
            engine::LineNumberRestart::Continuous => LineNumberRestart::Continuous,
        },
        count_by: n.count_by,
        start_at: n.first_number(),
        distance_pt: n.distance_pt,
    }
}

fn pages_to_bridge(scope: engine::PageBorderScope) -> PageBorderPages {
    match scope {
        engine::PageBorderScope::Document => PageBorderPages::WholeDocument,
        engine::PageBorderScope::FirstPage => PageBorderPages::FirstPage,
        engine::PageBorderScope::AllButFirstPage => PageBorderPages::AllExceptFirstPage,
        engine::PageBorderScope::Section => PageBorderPages::ThisSection,
    }
}

fn pages_to_engine(pages: PageBorderPages) -> engine::PageBorderScope {
    match pages {
        PageBorderPages::WholeDocument => engine::PageBorderScope::Document,
        PageBorderPages::FirstPage => engine::PageBorderScope::FirstPage,
        PageBorderPages::AllExceptFirstPage => engine::PageBorderScope::AllButFirstPage,
        PageBorderPages::ThisSection => engine::PageBorderScope::Section,
    }
}

/// What the menu shows with the caret in section `idx`: the borders a
/// change starts from (`engine::PageBorders::in_scope`; `None` = no side has
/// a line) and the pages of the document that have them.
pub(crate) fn page_borders_of(
    sections: &[engine::Section],
    idx: usize,
) -> (Option<BridgeCellBorders>, PageBorderPages) {
    let all = || sections.iter().map(|s| s.page_borders.as_ref());
    let scope = engine::PageBorders::scope_of(all());
    let own = sections.get(idx).and_then(|s| s.page_borders.as_ref());
    let shown = engine::PageBorders::in_scope(own, all(), scope);
    (shown.map(page_borders_to_bridge), pages_to_bridge(scope))
}

/// The sides with a line.
fn page_borders_to_bridge(b: &engine::PageBorders) -> BridgeCellBorders {
    let line = |edge: &Option<engine::BorderStroke>| {
        edge.as_ref()
            .filter(|s| s.style != engine::BorderStyle::None)
            .map(crate::engine_stroke_to_bridge)
    };
    BridgeCellBorders {
        top: line(&b.top),
        left: line(&b.left),
        bottom: line(&b.bottom),
        right: line(&b.right),
    }
}

fn patch_to_engine(patch: PageBordersPatch) -> engine::PageBordersPatch {
    let PageBordersPatch {
        sides,
        style,
        size_eighth_pt,
        color,
    } = patch;
    let sides = match style {
        /* A line that draws nothing: no page border. */
        Some(BridgeBorderStyle::None) => Some(PageBorderSides::default()),
        _ => sides,
    };
    engine::PageBordersPatch {
        sides: sides.map(|s| engine::BorderSides {
            top: s.top,
            left: s.left,
            bottom: s.bottom,
            right: s.right,
        }),
        style: style.map(|style| {
            bridge_to_engine_stroke(BridgeBorderStroke {
                style,
                ..Default::default()
            })
            .style
        }),
        size_eighth_pt,
        color: color.map(|c| match c {
            BorderColor::Automatic => None,
            BorderColor::Rgb(c) => Some([c.r, c.g, c.b, c.a]),
        }),
    }
}

impl Engine {
    /// The refusal of a command whose change review mode would have to
    /// record and cannot (`what` completes "… cannot be tracked yet").
    pub(crate) fn refuse_untracked(&self, what: &str) -> Option<Event> {
        self.tracking_changes.then(|| {
            Event::error_kind(
                ErrorKind::CannotTrackChange,
                format!("{what} cannot be tracked yet; turn off Track Changes to make this change"),
            )
        })
    }

    /// `Command::SetPageBorders`.
    pub(crate) fn do_set_page_borders(
        &mut self,
        at: Option<LogicalPos>,
        borders: PageBordersPatch,
        pages: PageBorderPages,
    ) -> Event {
        let scope = match self.section_scope("SetPageBorders", at) {
            Ok(scope) => scope,
            Err(e) => return *e,
        };
        let new_doc = self.undo.current().try_set_page_borders_at(
            scope,
            &patch_to_engine(borders),
            pages_to_engine(pages),
        );
        self.commit_section_decor(new_doc, "SetPageBorders: a page border")
    }

    /// `Command::SetLineNumbering`.
    pub(crate) fn do_set_line_numbering(
        &mut self,
        at: Option<LogicalPos>,
        numbering: Option<LineNumberingPatch>,
    ) -> Event {
        let scope = match self.section_scope("SetLineNumbering", at) {
            Ok(scope) => scope,
            Err(e) => return *e,
        };
        let patch = numbering.map(|n| engine::LineNumberingPatch {
            restart: n.restart.map(restart_to_engine),
            count_by: n.count_by,
            start_at: n.start_at,
            distance_pt: n.distance_pt,
        });
        let new_doc = self.undo.current().try_set_line_numbering_at(scope, patch);
        self.commit_section_decor(new_doc, "SetLineNumbering: a section's line numbers")
    }

    /// A change of nothing is nothing to track; any other is refused in
    /// review mode.
    pub(crate) fn commit_section_decor(
        &mut self,
        new_doc: Option<engine::DocumentTree>,
        what: &str,
    ) -> Event {
        if new_doc.is_some()
            && let Some(refused) = self.refuse_untracked(what)
        {
            return refused;
        }
        self.commit_page_setup(new_doc)
    }

    /// `Command::SuppressLineNumbers` — body only (a header, a note or a
    /// text box has no line numbers).
    pub(crate) fn do_suppress_line_numbers(
        &mut self,
        range: LogicalRange,
        suppress: bool,
    ) -> Event {
        let (start, end) = ordered(range.start, range.end);
        let new_doc = self.fold_changed_pieces(&start, &end, |d, s, e| {
            d.try_suppress_line_numbers(s, e, suppress)
        });
        self.commit_page_setup(new_doc)
    }

    /// `SelectionChanged.line_numbers_suppressed`.
    pub(crate) fn line_numbers_suppressed_at(&self, path: &BlockPath) -> bool {
        self.with_selection_doc(|d| {
            d.paragraph_at_path(&bridge_path_to_engine(path))
                .is_some_and(|p| engine::page_decor::paragraph_suppresses_line_numbers(&p.props))
        })
    }
}
