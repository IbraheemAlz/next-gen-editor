//! Issue #947 — "Edit data": what a chart shows, told and changed; and
//! Insert > Chart.
//!
//! A chart is addressed like a picture (`Engine::resolve_story_image`). Its
//! part belongs to the document, not to the story it stands in, so the edit
//! is one of the whole document: one undo step, none when the chart says it
//! already. `format_docx::chart_edit` holds the rules and keeps the workbook
//! in step. A new chart goes where a picture does (`picture_insert`).

use crate::cell_paste::adopt_fragment;
use crate::picture_insert::landing_place;
use crate::put_in_place::OBJECT;
use crate::{BridgeBlockPath, Engine};
use crate::{bridge_to_engine_path, full_page_rect, ordered, to_bridge_pos};
use bridge::{AnnouncementPriority, ChartKind, ChartLegendPlace, ErrorKind, Event};
use engine::chart::LegendPosition;
use engine::html::HtmlAdoption;
use format_docx::chart_edit::{
    ChartChoice, ChartData, ChartEditError, MAX_ROWS, MAX_SERIES, SeriesData, chart_of, new_chart,
    with_chart,
};

/// A new chart is as large as Word's: 6 x 3.5 inches, 15.2 x 8.9 cm.
const NEW_CHART_EMU: (i64, i64) = (5_486_400, 3_200_400);

const KINDS: [(ChartKind, ChartChoice); 6] = [
    (ChartKind::Column, ChartChoice::Column),
    (ChartKind::Bar, ChartChoice::Bar),
    (ChartKind::Line, ChartChoice::Line),
    (ChartKind::Area, ChartChoice::Area),
    (ChartKind::Pie, ChartChoice::Pie),
    (ChartKind::Doughnut, ChartChoice::Doughnut),
];

const PLACES: [(ChartLegendPlace, LegendPosition); 5] = [
    (ChartLegendPlace::Bottom, LegendPosition::Bottom),
    (ChartLegendPlace::Top, LegendPosition::Top),
    (ChartLegendPlace::Left, LegendPosition::Left),
    (ChartLegendPlace::Right, LegendPosition::Right),
    (ChartLegendPlace::TopRight, LegendPosition::TopRight),
];

fn to_wire(data: ChartData) -> bridge::ChartData {
    let kind = |k| {
        KINDS
            .iter()
            .find(|(_, own)| *own == k)
            .map(|(wire, _)| *wire)
    };
    let place = |p| {
        PLACES
            .iter()
            .find(|(_, own)| *own == p)
            .map(|(wire, _)| *wire)
    };
    bridge::ChartData {
        kind: data.kind.and_then(kind),
        title: data.title,
        legend: data.legend.and_then(place),
        labels: data.labels,
        categories: data.categories,
        series: data
            .series
            .into_iter()
            .map(|s| bridge::ChartSeriesData {
                name: s.name,
                values: s.values,
                source: s.source.map(|i| i as u32),
            })
            .collect(),
    }
}

fn from_wire(data: bridge::ChartData) -> ChartData {
    let kind = |k| {
        KINDS
            .iter()
            .find(|(wire, _)| *wire == k)
            .map(|(_, own)| *own)
    };
    let place = |p| {
        PLACES
            .iter()
            .find(|(wire, _)| *wire == p)
            .map(|(_, own)| *own)
    };
    ChartData {
        kind: data.kind.and_then(kind),
        title: data.title.filter(|t| !t.trim().is_empty()),
        legend: data.legend.and_then(place),
        labels: data.labels,
        categories: data.categories,
        series: data
            .series
            .into_iter()
            .map(|s| SeriesData {
                name: s.name,
                values: s.values,
                source: s.source.map(|i| i as usize),
            })
            .collect(),
    }
}

/// Why the command `name` cannot make a chart say what it was given.
fn refusal(name: &str, why: ChartEditError) -> Event {
    let (kind, why) = match why {
        ChartEditError::Unknown => (
            ErrorKind::UnsupportedHere,
            "the numbers of this kind of chart cannot be changed here".to_owned(),
        ),
        ChartEditError::Locked => (
            ErrorKind::UnsupportedHere,
            "the numbers of this chart come from cells that cannot be changed here".to_owned(),
        ),
        ChartEditError::Size => (
            ErrorKind::OutOfRange,
            format!("a chart has 1 to {MAX_ROWS} rows and 1 to {MAX_SERIES} series"),
        ),
    };
    Event::error_kind(kind, format!("{name}: {why}"))
}

impl Engine {
    /// The part of the chart anchored at `(path, at)` of `story`.
    fn chart_at(
        &self,
        name: &str,
        path: BridgeBlockPath,
        at: u32,
        story: &[bridge::TextBoxHop],
    ) -> Result<String, Box<Event>> {
        let path = bridge_to_engine_path(path);
        let (_, io) = self.resolve_story_image(name, story, &path, at)?;
        let part = io.as_ref().and_then(|io| io.kind.chart_part());
        part.map(str::to_string).ok_or_else(|| {
            let message = format!("{name}: no chart at that address");
            Box::new(Event::error_kind(ErrorKind::NoSuchTarget, message))
        })
    }

    /// `Command::GetChart`.
    pub(crate) fn do_get_chart(
        &self,
        path: BridgeBlockPath,
        at: u32,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        let part = match self.chart_at("GetChart", path, at, story) {
            Ok(part) => part,
            Err(e) => return *e,
        };
        let now = chart_of(self.undo.current(), &part);
        Event::ChartData {
            locked: now.as_ref().is_some_and(|now| now.locked),
            data: now.map(|now| to_wire(now.data)),
        }
    }

    /// `Command::SetChart`.
    pub(crate) fn do_set_chart(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        data: bridge::ChartData,
        story: &[bridge::TextBoxHop],
    ) -> Event {
        const NAME: &str = "SetChart";
        let part = match self.chart_at(NAME, path, at, story) {
            Ok(part) => part,
            Err(e) => return *e,
        };
        let doc = match with_chart(self.undo.current(), &part, &from_wire(data)) {
            Ok(Some(doc)) => doc,
            Ok(None) => return self.selection_changed(),
            Err(why) => return refusal(NAME, why),
        };
        self.push_edit(doc);
        self.invalidate_layout_snapshot();
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.announce(AnnouncementPriority::Polite, "Chart data changed");
        self.selection_changed()
    }

    /// `Command::InsertChart`.
    pub(crate) fn do_insert_chart(&mut self, data: bridge::ChartData) -> Event {
        const NAME: &str = "InsertChart";
        let refused = |kind, why: &str| Event::error_kind(kind, format!("{NAME}: {why}"));
        let Some(sel) = self.settled_selection() else {
            return refused(ErrorKind::NoSelection, "no caret (set a selection first)");
        };
        let (start, end) = ordered(sel.anchor, sel.caret);
        /* A story's tree on its page: a chart is made to fit there. */
        let doc = self.with_selection_page(engine::DocumentTree::clone);
        let mut place = match self.cleared_place(NAME, &doc, (&start, end), OBJECT) {
            Ok(place) => place,
            Err(e) => return *e,
        };
        let pos = landing_place(&mut place.base, place.at);
        place.at = to_bridge_pos(pos.clone());
        let room = place.base.text_area_at(&pos.path);
        let (w, h) = NEW_CHART_EMU;
        let size = engine::shrink_to_fit(w, h, room.width_emu, room.page_height_emu);
        /* The names of its files are free in the whole document: a story's
        tree does not know the package. */
        let whole = self.undo.current();
        let new = new_chart(whole, &from_wire(data), size, whole.next_drawing_id());
        let new = match new {
            Ok(new) => new,
            Err(why) => return refusal(NAME, why),
        };
        let files = HtmlAdoption {
            media: new.parts,
            charts: new.charts,
            ..HtmlAdoption::default()
        };
        let _no_notes = adopt_fragment(&mut place.base, files);
        let Some((tree, _)) = place.base.insert_object_at(&pos, new.object) else {
            let why = "the caret does not address a paragraph";
            return refused(ErrorKind::NotInParagraph, why);
        };
        let base = place.base.clone();
        let armed = self.pending_format.clone();
        let tree = self.settled_in_place(tree, &doc, place, OBJECT.len(), armed);
        self.commit_new_object(tree, &base, to_bridge_pos(pos), "Chart inserted")
    }
}
