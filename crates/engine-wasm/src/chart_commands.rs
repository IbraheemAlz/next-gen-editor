//! Issue #947 — "Edit data": what a chart shows, told and changed.
//!
//! A chart is addressed like a picture (`Engine::resolve_story_image`). Its
//! part belongs to the document, not to the story it stands in, so the edit
//! is one of the whole document: one undo step, none when the chart says it
//! already. `format_docx::chart_edit` holds the rules and keeps the workbook
//! in step.

use crate::{BridgeBlockPath, Engine, bridge_to_engine_path, full_page_rect};
use bridge::{ChartKind, ChartLegendPlace, ErrorKind, Event};
use engine::chart::LegendPosition;
use format_docx::chart_edit::{
    ChartChoice, ChartData, ChartEditError, MAX_ROWS, MAX_SERIES, SeriesData, chart_of, with_chart,
};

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
        let refused = |kind, why: &str| Event::error_kind(kind, format!("{NAME}: {why}"));
        let doc = match with_chart(self.undo.current(), &part, &from_wire(data)) {
            Ok(Some(doc)) => doc,
            Ok(None) => return self.selection_changed(),
            Err(ChartEditError::Unknown) => {
                let why = "the numbers of this kind of chart cannot be changed here";
                return refused(ErrorKind::UnsupportedHere, why);
            }
            Err(ChartEditError::Locked) => {
                let why = "the numbers of this chart come from cells that cannot be changed here";
                return refused(ErrorKind::UnsupportedHere, why);
            }
            Err(ChartEditError::Size) => {
                let why = format!("a chart has 1 to {MAX_ROWS} rows and 1 to {MAX_SERIES} series");
                return refused(ErrorKind::OutOfRange, &why);
            }
        };
        self.push_edit(doc);
        self.layout_cache.get_mut().clear();
        self.invalidate_layout_snapshot();
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }
}
