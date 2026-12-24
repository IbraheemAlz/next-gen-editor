//! Issue #859 — a document's charts in the engine: read back after a crash
//! recovery, named for a reader who cannot see them, and drawn.
//!
//! A chart is drawn while its paragraph is laid out, as one
//! [`layout::DrawingBox`] ([`chart_picture`], called by
//! `build_inline_object_infos`): the painters and the PDF export only ever
//! see paths and laid-out text. [`draw`] turns the [`engine::chart::ChartSpec`]
//! into those items, [`scale`] holds the arithmetic of the axes.

use super::*;
use engine::chart::{ChartSpec, ChartTable};

mod draw;
mod scale;

/// Rebuild [`DocumentTree::charts`] of a restored history from the package it
/// re-attached and the charts a paste brought (`DocumentTree::media`): every
/// part any step shows is read once and shared. A history whose package was
/// lost keeps its chart objects, which then paint as labelled frames.
pub(crate) fn restore_charts(history: &mut [DocumentTree]) {
    let mut parts = std::collections::BTreeSet::new();
    for d in history.iter() {
        d.chart_parts(&mut parts);
    }
    if parts.is_empty() {
        return;
    }
    let package = history.iter().find_map(|d| d.source_package.clone());
    let theme = history.iter().find_map(|d| d.theme.clone());
    /* A part name is never given twice in one history (`ObjectPaster`). */
    let mut pasted = std::collections::HashMap::new();
    for part in &parts {
        if let Some(blob) = history.iter().find_map(|d| d.media.get(part)) {
            pasted.insert(part.clone(), blob.data.clone());
        }
    }
    let table = format_docx::parts::chart::read_chart_table(
        &parts,
        |name| {
            let package = package.as_ref().and_then(|p| p.entry(name));
            package.or_else(|| pasted.get(name).map(|data| &data[..]))
        },
        theme.as_deref(),
    );
    for d in history {
        d.charts.clone_from(&table);
    }
}

/// What a chart object is called for someone who cannot see it ("Column
/// chart: Sales"); `None` for an object that is no chart.
pub(crate) fn chart_description(
    kind: &engine::InlineKind,
    charts: Option<&ChartTable>,
) -> Option<String> {
    let part = kind.chart_part()?;
    Some(match charts.and_then(|c| c.get(part)) {
        Some(spec) => spec.description(),
        None => ChartSpec::default().description(),
    })
}

/// The layout caches' key of the chart `kind` shows: 0 = no chart, or one no
/// part describes.
pub(crate) fn chart_key(kind: &engine::InlineKind, charts: Option<&ChartTable>) -> u64 {
    kind.chart_part()
        .and_then(|p| charts?.get(p))
        .map_or(0, |spec| spec.key)
}

/// The drawing a chart object paints, `size` px large at `scale` px per
/// point; `None` for an object that is no chart.
pub(crate) fn chart_picture(
    kind: &engine::InlineKind,
    size: layout::Size,
    scale: f32,
    fonts: &FontStack,
    charts: Option<&ChartTable>,
) -> Option<layout::InlinePicture> {
    let part = kind.chart_part()?;
    let unknown;
    let spec: &ChartSpec = match charts.and_then(|c| c.get(part)) {
        Some(spec) => spec,
        None => {
            unknown = ChartSpec::default();
            &unknown
        }
    };
    Some(layout::InlinePicture::Drawing(draw::drawn(
        spec, size, scale, fonts,
    )))
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chart_axes_tests.rs"]
mod axes_tests;
#[cfg(test)]
#[path = "chart_looks_tests.rs"]
mod looks_tests;
