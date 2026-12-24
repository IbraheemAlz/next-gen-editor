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
//! rule over what the table and its style draw (`cell_look`).
//!
//! Issues #657 / #824 — a command says which edges it is about
//! ([`BorderEdges`]), the line between two paragraphs (`<w:between>`)
//! included; every other edge stays exactly as it was.

use crate::{
    BlockPath, BorderSpelling, BorderStroke, BorderStyle, CellBorders, DocumentTheme, DocumentTree,
    ParaProperties, Paragraph, StyleCascade, TextDirection,
};

/// Issue #657 — some of the edges a border command can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderEdges {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
    /// `<w:between>`: paragraphs only.
    pub between: bool,
}

impl BorderEdges {
    /// The four sides.
    pub const SIDES: BorderEdges = BorderEdges {
        top: true,
        left: true,
        bottom: true,
        right: true,
        between: false,
    };
}

/// What a border command asks of a paragraph: its edges `edges` look like
/// `lines` (the sides of the page), with or without a shadow on the edges
/// `shadows` (issue #1170).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BordersPatch {
    pub lines: CellBorders,
    pub edges: BorderEdges,
    pub shadows: BorderEdges,
}

/// An edge the border command carries: its place on [`CellBorders`] and in
/// [`BorderEdges`], and the `w:space` (points) Word's own border dialog
/// gives a new one — 1 above / below the text, 4 beside it (issue #648:
/// the space is laid out now, and without one a new border would sit right
/// against the glyphs).
struct Edge {
    get: fn(&CellBorders) -> &Option<BorderStroke>,
    set: fn(&mut CellBorders) -> &mut Option<BorderStroke>,
    named: fn(&mut BorderEdges) -> &mut bool,
    space: u16,
}

const EDGES: [Edge; 5] = [
    Edge {
        get: |b| &b.top,
        set: |b| &mut b.top,
        named: |e| &mut e.top,
        space: 1,
    },
    Edge {
        get: |b| &b.left,
        set: |b| &mut b.left,
        named: |e| &mut e.left,
        space: 4,
    },
    Edge {
        get: |b| &b.bottom,
        set: |b| &mut b.bottom,
        named: |e| &mut e.bottom,
        space: 1,
    },
    Edge {
        get: |b| &b.right,
        set: |b| &mut b.right,
        named: |e| &mut e.right,
        space: 4,
    },
    Edge {
        get: |b| &b.inside_h,
        set: |b| &mut b.inside_h,
        named: |e| &mut e.between,
        space: 1,
    },
];

/// An edge that paints something (`None` / a `nil` or `none` stroke does
/// not).
pub(crate) fn is_drawn(edge: &Option<BorderStroke>) -> bool {
    edge.as_ref().is_some_and(|s| s.style != BorderStyle::None)
}

fn drawn(edge: &Option<BorderStroke>) -> Option<&BorderStroke> {
    edge.as_ref().filter(|_| is_drawn(edge))
}

/// The distance from the text; one nobody wrote is none.
fn space(edge: &Option<BorderStroke>) -> u16 {
    drawn(edge).and_then(|s| s.space_pt).unwrap_or(0)
}

/// Two edges have the same line. Two edges that paint nothing are equal
/// whatever they are.
pub(crate) fn same_line(a: &Option<BorderStroke>, b: &Option<BorderStroke>) -> bool {
    let key = |s: &BorderStroke| (s.style.token().to_owned(), s.size_eighth_pt, s.color);
    drawn(a).map(key) == drawn(b).map(key)
}

/// Two edges both have a shadow, a 3-D line, or neither.
fn same_effect(a: &Option<BorderStroke>, b: &Option<BorderStroke>) -> bool {
    let key = |s: &BorderStroke| (s.shadow, s.frame);
    drawn(a).map(key) == drawn(b).map(key)
}

/// Two edges have the same line at the same distance from the text.
fn same_look(a: &Option<BorderStroke>, b: &Option<BorderStroke>) -> bool {
    same_line(a, b) && space(a) == space(b) && same_effect(a, b)
}

/// The explicit "no border" a paragraph or a cell writes to remove an edge
/// its style draws (`<w:bottom w:val="none" w:sz="0"/>`).
pub(crate) fn removal() -> BorderStroke {
    BorderStroke {
        style: BorderStyle::None,
        size_eighth_pt: 0,
        ..BorderStroke::default()
    }
}

/// The direct edge that makes one edge look like `want`: `own` is what it
/// says now, `shown` how it looks, `inherited` how it would look without a
/// direct edge. What `want` does not say (`w:space`, when it is `None`;
/// `w:shadow` and `w:frame`, unless `says_shadow`) stays as shown, and an
/// edge drawn where none was takes the inherited space, else `new_space`.
/// `want` names its colour as it is seen in `theme`; a line whose colour stays
/// keeps the colour of the theme it names (issue #1060).
pub(crate) fn direct_edge(
    want: &Option<BorderStroke>,
    own: &Option<BorderStroke>,
    shown: &Option<BorderStroke>,
    inherited: &Option<BorderStroke>,
    new_space: Option<u16>,
    says_shadow: bool,
    theme: Option<&DocumentTheme>,
) -> Option<BorderStroke> {
    let seen = |edge: &Option<BorderStroke>| edge.clone().map(|s| s.in_theme(theme));
    let next = drawn(want).cloned().map(|want| {
        let now = drawn(shown);
        let before = now.or_else(|| drawn(inherited));
        let names_it = |had: &&BorderStroke| {
            had.color_theme.is_some() && (*had).clone().in_theme(theme).color == want.color
        };
        let named = own.iter().chain(shown).find(names_it);
        let line = BorderStroke {
            space_pt: want
                .space_pt
                .or_else(|| before.map_or(new_space, |s| s.space_pt)),
            shadow: if says_shadow {
                want.shadow
            } else {
                now.is_some_and(|s| s.shadow)
            },
            /* Neither Word's "Box" nor its "Shadow" is its "3-D". */
            frame: !says_shadow && now.is_some_and(|s| s.frame),
            ..want.clone()
        };
        let stored = BorderStroke {
            color: named.map_or(want.color, |had| had.color),
            color_theme: named.and_then(|had| had.color_theme.clone()),
            ..line.clone()
        };
        (line, stored)
    });
    let (next, stored) = next.unzip();
    if same_look(&next, &seen(shown)) {
        own.clone()
    } else if same_look(&next, &seen(inherited)) {
        None
    } else {
        stored.or_else(|| Some(removal()))
    }
}

impl ParaProperties {
    /// Issue #431 — only the borders a level must say itself: the edges it
    /// `said`, and those that are not what `inherited` gives. `self` is
    /// resolved, right-to-left when `rtl`: every level's logical edges turn
    /// to that direction before they are compared.
    pub fn leave_inherited_borders(
        &mut self,
        said: &ParaProperties,
        inherited: &ParaProperties,
        rtl: bool,
    ) {
        let turned = |level: &ParaProperties| {
            let level = level.clone().oriented_borders(rtl);
            level.borders.unwrap_or_default()
        };
        let Some(shown) = self.borders.as_mut() else {
            return;
        };
        let (said, inherited) = (turned(said), turned(inherited));
        /* Exhaustive: a new edge is left out here or does not compile. */
        let CellBorders {
            top,
            left,
            bottom,
            right,
            inside_h,
            inside_v,
            tl2br,
            tr2bl,
        } = shown;
        for (edge, own, below) in [
            (top, said.top, inherited.top),
            (left, said.left, inherited.left),
            (bottom, said.bottom, inherited.bottom),
            (right, said.right, inherited.right),
            (inside_h, said.inside_h, inherited.inside_h),
            (inside_v, said.inside_v, inherited.inside_v),
            (tl2br, said.tl2br, inherited.tl2br),
            (tr2bl, said.tr2bl, inherited.tr2bl),
        ] {
            if own.is_none() && *edge == below {
                *edge = None;
            }
        }
        if *shown == CellBorders::default() {
            self.borders = None;
            self.border_spelling = BorderSpelling::default();
        }
    }
}

/// Issue #657 — the edges several paragraphs do not show alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BordersApart {
    /// Some have another line there, or none.
    pub lines: BorderEdges,
    /// They stand at several distances from the text.
    pub spaces: BorderEdges,
    /// Some have a shadow or a 3-D line there (issue #1170).
    pub effects: BorderEdges,
}

impl DocumentTree {
    /// Issue #657 — what a border dialog over the paragraphs at `paths` shows
    /// as mixed.
    pub fn borders_apart(&self, paths: &[BlockPath]) -> BordersApart {
        const ALL: BorderEdges = BorderEdges {
            between: true,
            ..BorderEdges::SIDES
        };
        let bare = CellBorders::default();
        let mut each = paths.iter().filter_map(|path| {
            let para = self.paragraph_at_path(path)?;
            Some(para.props.borders.as_ref().unwrap_or(&bare))
        });
        let mut apart = BordersApart::default();
        let Some(first) = each.next() else {
            return apart;
        };
        let theme = self.theme.as_deref();
        let seen = |edge: &Option<BorderStroke>| edge.clone().map(|s| s.in_theme(theme));
        for next in each {
            for Edge { get, named, .. } in EDGES {
                let (a, b) = (get(first), get(next));
                *named(&mut apart.lines) |= !same_line(&seen(a), &seen(b));
                *named(&mut apart.spaces) |= space(a) != space(b);
                *named(&mut apart.effects) |= !same_effect(a, b);
            }
            if apart.lines == ALL {
                break;
            }
        }
        apart
    }
}
impl StyleCascade<'_> {
    /// Issue #432 — make `para` show exactly `visible` on its edges `edges`
    /// (the physical sides of the paragraph as laid out), with or without a
    /// shadow on its edges `shadows` (issue #1170), through its DIRECT
    /// `<w:pBdr>` (`direct_overrides.borders`), then re-derive the shown
    /// borders from the cascade ([`Self::resolve`]) — so a later restyle
    /// keeps them and the writer has them to write. Every other edge stays
    /// the paragraph's own (issue #657). Per edge:
    ///
    /// - an edge that looks as it does now ([`same_look`]: the dialog was
    ///   pre-filled with it and the user left it alone) keeps exactly what
    ///   the paragraph had — its own stroke, or none (it inherits);
    /// - an edge set to what the style chain draws there inherits it (no
    ///   direct edge);
    /// - any other drawn edge becomes direct, with the `w:space` the edge
    ///   it replaces had when `visible` names none (a new edge: Word's
    ///   default);
    /// - an edge cleared where the style chain draws one gets the explicit
    ///   removal Word writes (`w:val="none"`), else nothing.
    ///
    /// A logical `<w:start>` / `<w:end>` spelling (issue #352) is kept on the
    /// side it describes while that side still has a direct edge.
    pub fn set_direct_borders(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        visible: &CellBorders,
        mut edges: BorderEdges,
        mut shadows: BorderEdges,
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
        /* The paragraph's own edges, turned to the final orientation when the
        command is about a side. */
        let own_rtl = para.direct_overrides.direction == Some(TextDirection::Rtl);
        let turned = if edges.left || edges.right {
            rtl
        } else {
            own_rtl
        };
        let own = para.direct_overrides.clone().oriented_borders(turned);
        let own_edges = own.borders.clone().unwrap_or_default();
        let shown = para.props.borders.clone().unwrap_or_default();
        let mut next = own_edges.clone();
        for Edge {
            get,
            set,
            named,
            space,
        } in EDGES
        {
            if *named(&mut edges) {
                *set(&mut next) = direct_edge(
                    get(visible),
                    get(&own_edges),
                    get(&shown),
                    get(&inherited),
                    Some(space),
                    *named(&mut shadows),
                    theme,
                );
            }
        }
        /* A logical `<w:start>` / `<w:end>` spelling is kept on a side that
        still has an edge. It sits in the slot ITS level's direction names:
        when the edges were turned to an inherited `<w:bidi/>` they are stored
        turned back (issue #431), or physically when a side line is a physical
        one: one slot cannot hold a logical edge and the physical edge of the
        side it would turn onto. */
        let (lead, trail) = if turned {
            (&next.right, &next.left)
        } else {
            (&next.left, &next.right)
        };
        let mut spelling = BorderSpelling {
            start: own.border_spelling.start && lead.is_some(),
            end: own.border_spelling.end && trail.is_some(),
        };
        if own_rtl != turned {
            if spelling.start == lead.is_some() && spelling.end == trail.is_some() {
                std::mem::swap(&mut next.left, &mut next.right);
            } else {
                spelling = BorderSpelling::default();
            }
        }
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
