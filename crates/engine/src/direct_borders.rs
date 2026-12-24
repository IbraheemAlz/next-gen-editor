//! Issue #432 — paragraph borders set by a command are DIRECT formatting.
//!
//! `SetParagraphBorders` (the paragraph border dialog) used to overwrite
//! the paragraph's resolved `props.borders` only. The next cascade
//! (`ApplyStyle`, `ModifyStyle`, the #395 per-edge recomputation) rebuilt
//! `props` from the style chain ∪ `direct_overrides`, which knew nothing of
//! the user's borders, so they vanished — and with them the `<w:pBdr>` a
//! save would have written. Now the command stores what it means in
//! `direct_overrides` (the paragraph's own `<w:pBdr>`) and the shown
//! borders are the cascade's answer, like every other paragraph command.
//!
//! Issue #864 — a table cell's borders (`SetCellBorders`) follow the same
//! rule over what the table and its style draw ([`cell_borders_showing`]).

use crate::{
    BorderSpelling, BorderStroke, BorderStyle, CellBorders, DocumentTheme, ParaProperties,
    Paragraph, StyleCascade, TextDirection,
};

/// The outer edges the border command carries, as (get, set) on
/// [`CellBorders`], with the `w:space` (points) Word's own border dialog
/// gives a new edge — 1 above / below the text, 4 beside it (issue #648:
/// the space is laid out now, and without one a new border would sit right
/// against the glyphs). `inside_h` (`<w:between>`) / `inside_v` are not part of
/// the command: the paragraph keeps its own.
type Edge = (
    fn(&CellBorders) -> &Option<BorderStroke>,
    fn(&mut CellBorders) -> &mut Option<BorderStroke>,
    u16,
);

const OUTER_EDGES: [Edge; 4] = [
    (|b| &b.top, |b| &mut b.top, 1),
    (|b| &b.left, |b| &mut b.left, 4),
    (|b| &b.bottom, |b| &mut b.bottom, 1),
    (|b| &b.right, |b| &mut b.right, 4),
];

/// An edge that paints something (`None` / a `nil` or `none` stroke does
/// not).
pub(crate) fn is_drawn(edge: &Option<BorderStroke>) -> bool {
    edge.as_ref().is_some_and(|s| s.style != BorderStyle::None)
}

/// The style an edge reads back with over the border command's wire: the
/// four drawable styles it names, everything else as "none"
/// (`engine-wasm` `engine_stroke_to_bridge` folds an unmodelled `Other`
/// style into the wire's `None`).
fn wire_style(s: &BorderStroke) -> Option<&BorderStyle> {
    match s.style {
        BorderStyle::Single | BorderStyle::Double | BorderStyle::Dotted | BorderStyle::Dashed => {
            Some(&s.style)
        }
        BorderStyle::None | BorderStyle::Other(_) => None,
    }
}

/// Two edges look the same at the precision the border command carries:
/// style ([`wire_style`]), width and colour (`w:space` / `w:shadow` /
/// `w:frame` are not on the wire). Two edges that paint nothing are equal
/// whatever they are.
fn same_look(a: &Option<BorderStroke>, b: &Option<BorderStroke>) -> bool {
    let key = |e: &Option<BorderStroke>| {
        e.as_ref()
            .and_then(|s| wire_style(s).map(|style| (style.clone(), s.size_eighth_pt, s.color)))
    };
    key(a) == key(b)
}

/// The explicit "no border" a paragraph or a cell writes to remove an edge
/// its style draws (`<w:bottom w:val="none" w:sz="0"/>`).
fn removal() -> BorderStroke {
    BorderStroke {
        style: BorderStyle::None,
        size_eighth_pt: 0,
        ..BorderStroke::default()
    }
}

/// The direct edge that makes one edge look like `want`: `own` is what it
/// says now, `shown` how it looks, `inherited` how it would look without a
/// direct edge. `new_space`: the `w:space` of an edge drawn where none was.
/// The command names colours as they are seen in `theme`; a restyled line
/// whose colour stays keeps the colour of the theme it names (issue #1060).
fn direct_edge(
    want: &Option<BorderStroke>,
    own: &Option<BorderStroke>,
    shown: &Option<BorderStroke>,
    inherited: &Option<BorderStroke>,
    new_space: Option<u16>,
    theme: Option<&DocumentTheme>,
) -> Option<BorderStroke> {
    let seen = |edge: &Option<BorderStroke>| edge.clone().map(|s| s.in_theme(theme));
    if same_look(want, &seen(shown)) {
        own.clone()
    } else if same_look(want, &seen(inherited)) {
        None
    } else if is_drawn(want) {
        /* The command carries no `w:space`: a restyled edge keeps the one
        it had. */
        let space = if is_drawn(shown) {
            shown.as_ref().and_then(|s| s.space_pt)
        } else {
            new_space
        };
        want.clone().map(|s| {
            let names_it = |had: &&BorderStroke| {
                had.color_theme.is_some() && (*had).clone().in_theme(theme).color == s.color
            };
            let named = own.iter().chain(shown).find(names_it);
            BorderStroke {
                space_pt: s.space_pt.or(space),
                color: named.map_or(s.color, |had| had.color),
                color_theme: named.and_then(|had| had.color_theme.clone()),
                ..s
            }
        })
    } else {
        Some(removal())
    }
}

/// Issue #864 — the `<w:tcBorders>` with which a cell shows exactly the
/// outer edges `want`: `own` is what it has, `shown` / `inherited` its edges
/// with and without that ([`crate::table_style::resolve_cell_borders`]). An
/// edge cleared where the table or its style draws one is an explicit
/// removal, an edge left as it looks keeps what the cell had.
pub(crate) fn cell_borders_showing(
    want: &CellBorders,
    own: Option<&CellBorders>,
    shown: &CellBorders,
    inherited: &CellBorders,
    theme: Option<&DocumentTheme>,
) -> Option<CellBorders> {
    let had = own.cloned().unwrap_or_default();
    let mut next = had.clone();
    for (get, set, _) in OUTER_EDGES {
        *set(&mut next) = direct_edge(
            get(want),
            get(&had),
            get(shown),
            get(inherited),
            None,
            theme,
        );
    }
    if next == had {
        return own.cloned();
    }
    (next != CellBorders::default()).then_some(next)
}

impl StyleCascade<'_> {
    /// Issue #432 — make `para` show exactly `visible`'s outer edges (top /
    /// left / bottom / right, the physical sides of the paragraph as laid
    /// out; `None` = no border on any side) through its DIRECT `<w:pBdr>`
    /// (`direct_overrides.borders`), then re-derive the shown borders from
    /// the cascade ([`Self::resolve`]) — so a later restyle keeps them and
    /// the writer has them to write. Per edge:
    ///
    /// - an edge that looks as it does now ([`same_look`]: the dialog was
    ///   pre-filled with it and the user left it alone) keeps exactly what
    ///   the paragraph had — its own stroke with its `w:space` / `w:shadow`
    ///   / `w:frame`, or none (it inherits);
    /// - an edge set to what the style chain draws there inherits it (no
    ///   direct edge);
    /// - any other drawn edge becomes direct, with the `w:space` the edge
    ///   it replaces had (a new edge: Word's default);
    /// - an edge cleared where the style chain draws one gets the explicit
    ///   removal Word writes (`w:val="none"`), else nothing.
    ///
    /// The `<w:between>` / inside edges stay the paragraph's own. A logical
    /// `<w:start>` / `<w:end>` spelling (issue #352) is kept on the side it
    /// describes while that side still has a direct edge.
    pub fn set_direct_borders(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        visible: Option<&CellBorders>,
        theme: Option<&DocumentTheme>,
    ) {
        let style_id = para.style_id.as_deref();
        /* Borders never move the direction: the final one is known. */
        let rtl = self
            .resolve(style_defaults, style_id, &para.direct_overrides)
            .direction
            == Some(TextDirection::Rtl);
        let inherited = {
            let without = ParaProperties {
                borders: None,
                border_spelling: BorderSpelling::default(),
                ..para.direct_overrides.clone()
            };
            self.resolve(style_defaults, style_id, &without)
                .borders
                .unwrap_or_default()
        };
        /* The paragraph's own edges, turned to the final orientation. */
        let own = para.direct_overrides.clone().oriented_borders(rtl);
        let own_edges = own.borders.clone().unwrap_or_default();
        let shown = para.props.borders.clone().unwrap_or_default();
        let want = visible.cloned().unwrap_or_default();
        let mut next = CellBorders {
            inside_h: own_edges.inside_h.clone(),
            inside_v: own_edges.inside_v.clone(),
            ..CellBorders::default()
        };
        for (get, set, default_space) in OUTER_EDGES {
            *set(&mut next) = direct_edge(
                get(&want),
                get(&own_edges),
                get(&shown),
                get(&inherited),
                Some(default_space),
                theme,
            );
        }
        /* A logical `<w:start>` / `<w:end>` spelling is kept on a side that
        still has an edge — while the direct level's own direction is the
        final one, so the edges need no turning (a logical edge sits in
        the slot ITS level's direction names). Otherwise the edges are
        stored physically: one slot cannot hold a logical edge and the
        physical edge of the side it would turn onto. */
        let (lead, trail) = if rtl {
            (&next.right, &next.left)
        } else {
            (&next.left, &next.right)
        };
        let own_rtl = para.direct_overrides.direction == Some(TextDirection::Rtl);
        let spelling = if own_rtl == rtl {
            BorderSpelling {
                start: own.border_spelling.start && lead.is_some(),
                end: own.border_spelling.end && trail.is_some(),
            }
        } else {
            BorderSpelling::default()
        };
        let empty = [
            &next.top,
            &next.left,
            &next.bottom,
            &next.right,
            &next.inside_h,
            &next.inside_v,
        ]
        .iter()
        .all(|e| e.is_none());
        (
            para.direct_overrides.borders,
            para.direct_overrides.border_spelling,
        ) = if empty {
            (None, BorderSpelling::default())
        } else {
            (Some(next), spelling)
        };
        let resolved = self.resolve(style_defaults, style_id, &para.direct_overrides);
        para.props.borders = resolved.borders;
        para.props.border_spelling = resolved.border_spelling;
    }
}
