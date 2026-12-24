//! Issue #648 — the room a paragraph's `<w:pBdr>` takes in the layout, and
//! the ONE box a run of identically bordered paragraphs paints.
//!
//! # Geometry
//!
//! A bordered [`ParagraphBox`] is its text plus the room of its top and
//! bottom borders: `w:space` between the text and the line, then the line's
//! own thickness. Its lines (and list marker) start [`ParagraphBorders::above`]
//! below the box's top, so everything that reads line origins — the
//! paginator, hit bands, caret and selection rects, floats, paint, PDF —
//! sees the room without knowing about borders. The left / right borders
//! take none: they stand `w:space` outside the text area (the paragraph's
//! indents, a hanging first line and a list marker included), in the
//! margin or the cell padding, and the text does not move.
//!
//! The text layout itself never depends on the borders, which is why the
//! paragraph LRU (`paragraph_layout_key`) keeps holding the bare box and
//! the room is added when the borders are stamped onto it
//! ([`ParagraphBox::set_borders`]).
//!
//! # Grouping
//!
//! ECMA-376 §17.3.1.5: adjoining paragraphs whose border sets are identical
//! are ONE box — no bottom / top border between them, the `w:between` rule
//! there instead when the set has one. Word (and both black-box oracles,
//! OnlyOffice Desktop and LibreOffice) also asks for the same indents, and
//! the spacing between two members lies inside the box. The `w:between`
//! rule keeps its `w:space` on both sides, below the paragraph spacing.
//!
//! Whether two paragraphs adjoin is a fact of the PLACEMENT (the same
//! column of the same page, the same cell), so whoever stacks blocks calls
//! [`join_stacked`] (the paginator, which must first see whether the
//! follower fits, uses its parts). A box is always closed where its run of
//! blocks ends: a paragraph or a group cut by a page, column or row break
//! closes on the one side and opens again on the other, and the splitters
//! reserve the closing room.
//!
//! # Paint
//!
//! [`paragraph_decor`] lowers the box at its FIRST member — every member's
//! shading (the spacing between two members included), then the edges over
//! the whole run — so the display list and the PDF draw the same thing. An
//! edge's inner side is exactly `w:space` from the text; a line the painter
//! must draw thicker than its nominal width (one device pixel at least)
//! grows outward, never onto the text.

use crate::border_paint::{BorderSide, BorderUnits, border_thickness};
use crate::boxes::{LayoutBlock, ParagraphBox};
use engine::{BorderStroke, CellBorders};
use text_pipeline::ShapingDirection;

/// The largest `w:space` of a border, in points (ECMA-376 `ST_PointMeasure`
/// on borders; Word's dialog stops at 31, like page borders).
const MAX_SPACE_PT: u16 = 31;

/// How a bordered paragraph continues the box of the block right above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderJoin {
    /// It opens a box of its own.
    #[default]
    None,
    /// The next member of a group: the `w:between` rule (if any) separates
    /// the two.
    Member,
    /// The next lines of the SAME paragraph (two fragments a column balance
    /// stacked again): nothing separates them.
    Fragment,
}

/// The `<w:pBdr>` of a laid-out paragraph and the room it takes there.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphBorders {
    /// The resolved strokes; `inside_h` is `<w:between>`.
    pub strokes: CellBorders,
    /// How far inside the paragraph box's left / right side the text area
    /// starts, in layout units: the resolved indents, less a hanging first
    /// line. Members of one group share it.
    pub inset: [f32; 2],
    /// Layout units per point.
    pub scale: f32,
    /// Room above the first line, inside the box.
    pub above: f32,
    /// Room below the last line, inside the box.
    pub below: f32,
    pub join: BorderJoin,
}

/// Does this edge draw anything?
fn paints(edge: &Option<BorderStroke>) -> Option<&BorderStroke> {
    edge.as_ref()
        .filter(|s| border_thickness(s, BorderUnits::PDF) > 0.0)
}

impl ParagraphBorders {
    /// The borders of one paragraph whose text area is `inset` inside its
    /// box, closed on both sides. `None` when no edge draws anything (an
    /// empty `<w:pBdr>`, or one that only says `none`).
    pub fn new(strokes: &CellBorders, inset: [f32; 2], scale: f32) -> Option<Box<Self>> {
        let visible = [
            &strokes.top,
            &strokes.left,
            &strokes.bottom,
            &strokes.right,
            &strokes.inside_h,
        ]
        .into_iter()
        .any(|e| paints(e).is_some());
        if !visible {
            return None;
        }
        let mut b = Box::new(Self {
            strokes: strokes.clone(),
            inset,
            scale,
            above: 0.0,
            below: 0.0,
            join: BorderJoin::None,
        });
        b.above = b.closed_above();
        b.below = b.closed_below();
        Some(b)
    }

    /// [`Self::new`] for a paragraph laid out in `direction` with the
    /// indents `[start, end, first_line, hanging]` (layout units): the text
    /// area starts at the start indent — at a hanging first line when that
    /// stands further out; a positive first-line indent lies inside it.
    pub fn around_indents(
        strokes: &CellBorders,
        direction: ShapingDirection,
        [start, end, first_line, hanging]: [f32; 4],
        scale: f32,
    ) -> Option<Box<Self>> {
        let lead = start - hanging.max(0.0) + first_line.min(0.0);
        let inset = match direction {
            ShapingDirection::Ltr => [lead, end],
            ShapingDirection::Rtl => [end, lead],
        };
        Self::new(strokes, inset, scale)
    }

    fn space(&self, s: &BorderStroke) -> f32 {
        f32::from(s.space_pt.unwrap_or(0).min(MAX_SPACE_PT)) * self.scale
    }

    fn thickness(&self, s: &BorderStroke) -> f32 {
        border_thickness(s, BorderUnits::layout(self.scale)) as f32
    }

    fn room(&self, edge: &Option<BorderStroke>) -> f32 {
        paints(edge).map_or(0.0, |s| self.space(s) + self.thickness(s))
    }

    /// Room above the text where the box opens.
    pub fn closed_above(&self) -> f32 {
        self.room(&self.strokes.top)
    }

    /// Room below the text where the box closes.
    pub fn closed_below(&self) -> f32 {
        self.room(&self.strokes.bottom)
    }

    /// Room (below the upper member, above the lower one) where `join`
    /// continues the box.
    fn joined_room(&self, join: BorderJoin) -> (f32, f32) {
        match (join, paints(&self.strokes.inside_h)) {
            (BorderJoin::Member, Some(s)) => {
                let space = self.space(s);
                (space, space + self.thickness(s))
            }
            _ => (0.0, 0.0),
        }
    }
}

impl ParagraphBox {
    /// Where the text (the first line's band) starts below the box's top.
    pub fn text_top(&self) -> f32 {
        self.borders.as_ref().map_or(0.0, |b| b.above)
    }

    /// The height of the text alone, without the borders' room.
    pub fn text_height(&self) -> f32 {
        self.size.height - self.borders.as_ref().map_or(0.0, |b| b.above + b.below)
    }

    /// The room a fragment of this paragraph needs under its last line to
    /// close its box.
    pub(crate) fn closing_room(&self) -> f32 {
        self.borders.as_ref().map_or(0.0, |b| b.closed_below())
    }

    /// Give this paragraph `borders` (replacing any it has): the box grows
    /// by their room and the lines move below the upper part of it.
    pub fn set_borders(&mut self, borders: Option<Box<ParagraphBorders>>) {
        let (above, below) = borders.as_ref().map_or((0.0, 0.0), |b| (b.above, b.below));
        let (had_above, had_below) = self
            .borders
            .as_ref()
            .map_or((0.0, 0.0), |b| (b.above, b.below));
        self.borders = borders;
        let dy = above - had_above;
        if dy != 0.0 {
            for l in &mut self.lines {
                l.origin.y += dy;
            }
            if let Some(m) = &mut self.marker {
                m.origin.y += dy;
            }
        }
        self.size.height += dy + (below - had_below);
    }

    /// Change the room of the borders this paragraph has.
    fn set_room(&mut self, above: f32, below: f32, join: BorderJoin) {
        if let Some(b) = &self.borders
            && (b.above, b.below, b.join) != (above, below, join)
        {
            let mut borders = b.clone();
            (borders.above, borders.below, borders.join) = (above, below, join);
            self.set_borders(Some(borders));
        }
    }

    /// Close the box under this paragraph (nothing continues it below).
    pub(crate) fn close_below(&mut self) {
        if let Some(b) = &self.borders {
            let (above, below, join) = (b.above, b.closed_below(), b.join);
            self.set_room(above, below, join);
        }
    }

    /// Open a box of its own above this paragraph (it continues nothing).
    pub(crate) fn open_above(&mut self) {
        if let Some(b) = &self.borders {
            let (above, below) = (b.closed_above(), b.below);
            self.set_room(above, below, BorderJoin::None);
        }
    }
}

/// How `next`, stacked right under `prev`, continues its border box.
pub(crate) fn border_join(prev: &LayoutBlock, next: &LayoutBlock) -> BorderJoin {
    let (LayoutBlock::Paragraph(p), LayoutBlock::Paragraph(n)) = (prev, next) else {
        return BorderJoin::None;
    };
    let (Some(a), Some(b)) = (&p.borders, &n.borders) else {
        return BorderJoin::None;
    };
    let near = |x: f32, y: f32| (x - y).abs() < 0.01;
    let same_box = a.strokes == b.strokes
        && near(a.inset[0], b.inset[0])
        && near(a.inset[1], b.inset[1])
        && near(p.size.width, n.size.width);
    if !same_box {
        BorderJoin::None
    } else if p.source_paragraph_id == n.source_paragraph_id
        && p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID
    {
        BorderJoin::Fragment
    } else {
        BorderJoin::Member
    }
}

/// `block` with a closed box of its own, whatever it was joined to where
/// it comes from.
pub(crate) fn detach(block: &mut LayoutBlock) {
    if let LayoutBlock::Paragraph(p) = block {
        p.open_above();
        p.close_below();
    }
}

/// How `block` continues the box above it.
pub(crate) fn join_of(block: &LayoutBlock) -> BorderJoin {
    match block {
        LayoutBlock::Paragraph(p) => p.borders.as_ref().map_or(BorderJoin::None, |b| b.join),
        LayoutBlock::Table(_) => BorderJoin::None,
    }
}

/// Close the box under `block` (nothing continues it below).
pub(crate) fn close_below(block: &mut LayoutBlock) {
    if let LayoutBlock::Paragraph(p) = block {
        p.close_below();
    }
}

/// Open a box of its own above `block` (it continues nothing).
pub(crate) fn open_above(block: &mut LayoutBlock) {
    if let LayoutBlock::Paragraph(p) = block {
        p.open_above();
    }
}

/// The two halves of one join, applied separately by the paginator (the
/// follower is measured before it is known to fit): `next`, opened above,
/// continues a box (nothing changes without a join).
pub(crate) fn join_above(next: &mut LayoutBlock, join: BorderJoin) {
    if join == BorderJoin::None {
        return;
    }
    if let LayoutBlock::Paragraph(p) = next
        && let Some(b) = &p.borders
    {
        let (above, below) = (b.joined_room(join).1, b.below);
        p.set_room(above, below, join);
    }
}

/// How much room `prev`, closed below, gives back when `join` continues it.
pub(crate) fn reclaimed_room(prev: &LayoutBlock, join: BorderJoin) -> f32 {
    match prev {
        LayoutBlock::Paragraph(p) if join != BorderJoin::None => p
            .borders
            .as_ref()
            .map_or(0.0, |b| b.below - b.joined_room(join).0),
        _ => 0.0,
    }
}

/// How much shorter `next`, opened above, gets when it continues a box with
/// `join`.
pub(crate) fn joined_saving(next: &LayoutBlock, join: BorderJoin) -> f32 {
    match next {
        LayoutBlock::Paragraph(p) if join != BorderJoin::None => p
            .borders
            .as_ref()
            .map_or(0.0, |b| b.above - b.joined_room(join).1),
        _ => 0.0,
    }
}

/// How much `block` grows when the box under it closes.
pub(crate) fn closing_delta(block: &LayoutBlock) -> f32 {
    match block {
        LayoutBlock::Paragraph(p) => p
            .borders
            .as_ref()
            .map_or(0.0, |b| b.closed_below() - b.below),
        LayoutBlock::Table(_) => 0.0,
    }
}

/// `prev` is continued by a follower joined with `join`.
pub(crate) fn join_below(prev: &mut LayoutBlock, join: BorderJoin) {
    if join == BorderJoin::None {
        return;
    }
    if let LayoutBlock::Paragraph(p) = prev
        && let Some(b) = &p.borders
    {
        let (above, below, own) = (b.above, b.joined_room(join).0, b.join);
        p.set_room(above, below, own);
    }
}

/// Stack `next` under `prev` (the block right above it in the same column
/// or cell; `None` for the first one). `y` is where `next` goes when the
/// two share no border box: `prev`'s bottom edge plus the spacing between
/// them. Joins their boxes when they do, and returns where `next`'s top
/// lands. The caller sets the origin.
pub fn join_stacked(prev: Option<&mut LayoutBlock>, next: &mut LayoutBlock, y: f32) -> f32 {
    detach(next);
    let Some(prev) = prev else {
        return y;
    };
    let join = border_join(prev, next);
    if join == BorderJoin::None {
        return y;
    }
    let y = y - reclaimed_room(prev, join);
    join_below(prev, join);
    join_above(next, join);
    y
}

/// One painted edge of a paragraph box: `line` is `[x0, y0, x1, y1]` for
/// [`crate::border_pieces`], in the space the blocks' origins live in.
#[derive(Debug, Clone, PartialEq)]
pub struct DecorEdge {
    pub stroke: BorderStroke,
    pub side: BorderSide,
    pub line: [f32; 4],
}

/// What a paragraph paints around its text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParagraphDecor {
    /// `<w:shd>` fills, `([x0, y0, x1, y1], rgba)`, under the edges.
    pub fills: Vec<([f32; 4], [u8; 4])>,
    pub edges: Vec<DecorEdge>,
    /// Issue #880 — the lines of the paragraph's bar tab stops, over the
    /// fills and under the text.
    pub bars: Vec<DecorEdge>,
}

/// The decorations of `blocks[i]`: its shading and, when it opens a border
/// box, the box of the whole run of blocks joined to it with every
/// member's shading; the lines of its bar tab stops (issue #880). Empty for a
/// table and for a plain paragraph; a member whose box an earlier block
/// already painted has its bars only.
///
/// `units` are the painter's. `clip` is the horizontal extent the box may
/// paint in, in the blocks' space (a table cell's border box): a left /
/// right line that does not fit inside it is not drawn, and the box ends at
/// the cell edge there.
pub fn paragraph_decor(
    blocks: &[LayoutBlock],
    i: usize,
    units: BorderUnits,
    clip: Option<(f32, f32)>,
) -> ParagraphDecor {
    ParagraphDecor {
        bars: crate::bar_tabs::bar_lines(blocks, i, units, clip),
        ..box_decor(blocks, i, units, clip)
    }
}

/// The shading and the border box part of [`paragraph_decor`].
fn box_decor(
    blocks: &[LayoutBlock],
    i: usize,
    units: BorderUnits,
    clip: Option<(f32, f32)>,
) -> ParagraphDecor {
    let mut out = ParagraphDecor::default();
    let Some(LayoutBlock::Paragraph(head)) = blocks.get(i) else {
        return out;
    };
    let Some(b) = &head.borders else {
        /* Shading alone: the paragraph's own rect. */
        if let Some(rgba) = head.shading {
            let (o, s) = (head.origin, head.size);
            out.fills
                .push(([o.x, o.y, o.x + s.width, o.y + s.height], rgba));
        }
        return out;
    };
    if b.join != BorderJoin::None {
        return out;
    }
    let mut members: Vec<&ParagraphBox> = vec![head];
    members.extend(
        blocks[i + 1..]
            .iter()
            .map_while(LayoutBlock::as_paragraph)
            .take_while(|p| {
                p.borders
                    .as_ref()
                    .is_some_and(|b| b.join != BorderJoin::None)
            }),
    );
    let last = members[members.len() - 1];

    /* Painted thickness and the text-side offset of one edge. */
    let thick = |s: &BorderStroke| border_thickness(s, units) as f32;
    let centre_off = |s: &BorderStroke| b.space(s) + thick(s) / 2.0;

    /* A marker may stand further out than the indents (no hanging room):
    the box still goes around it. */
    let ink = |p: &ParagraphBox| {
        p.marker
            .as_ref()
            .map(|m| (m.origin.x, m.origin.x + m.width))
    };
    let text_l = members
        .iter()
        .filter_map(|p| ink(p))
        .fold(b.inset[0], |x, (l, _)| x.min(l))
        + head.origin.x;
    let text_r = members
        .iter()
        .filter_map(|p| ink(p))
        .fold(head.size.width - b.inset[1], |x, (_, r)| x.max(r))
        + head.origin.x;

    /* The four centre lines; `None` where no line is drawn (then the
    second value is where the box ends). */
    let side = |edge: &Option<BorderStroke>, text: f32, out_sign: f32, limit: Option<f32>| {
        let line = paints(edge).cloned();
        let at = line
            .as_ref()
            .map_or(text, |s| text + out_sign * centre_off(s));
        let outer = line.as_ref().map_or(at, |s| at + out_sign * thick(s) / 2.0);
        match limit {
            /* 0.01: a border flush with the cell edge still fits. */
            Some(edge) if (outer - edge) * out_sign > 0.01 => (None, edge),
            _ => (line, at),
        }
    };
    let (left, x_l) = side(&b.strokes.left, text_l, -1.0, clip.map(|c| c.0));
    let (right, x_r) = side(&b.strokes.right, text_r, 1.0, clip.map(|c| c.1));
    let text_top = head.origin.y + head.text_top();
    let text_bottom =
        last.origin.y + last.size.height - last.borders.as_ref().map_or(0.0, |b| b.below);
    let (top, y_t) = side(&b.strokes.top, text_top, -1.0, None);
    let (bottom, y_b) = side(&b.strokes.bottom, text_bottom, 1.0, None);

    for (k, p) in members.iter().enumerate() {
        let Some(rgba) = p.shading else { continue };
        let y0 = if k == 0 { y_t } else { p.origin.y };
        let y1 = members.get(k + 1).map_or(y_b, |n| n.origin.y);
        out.fills.push(([x_l, y0, x_r, y1], rgba));
    }

    /* `border_pieces` runs a line half its thickness past each end, to
    close the corner with the line it meets there; where it meets none it
    starts that much further in. */
    let mut push = |s: &BorderStroke, side: BorderSide, line: [f32; 4], meets: [bool; 2]| {
        let half = thick(s) / 2.0;
        let [mut x0, mut y0, mut x1, mut y1] = line;
        let horizontal = matches!(side, BorderSide::Top | BorderSide::Bottom);
        let (a, z) = if horizontal {
            (&mut x0, &mut x1)
        } else {
            (&mut y0, &mut y1)
        };
        if !meets[0] {
            *a += half;
        }
        if !meets[1] {
            *z -= half;
        }
        if *z > *a {
            out.edges.push(DecorEdge {
                stroke: s.clone(),
                side,
                line: [x0, y0, x1, y1],
            });
        }
    };
    let across = [left.is_some(), right.is_some()];
    let down = [top.is_some(), bottom.is_some()];
    if let Some(s) = &top {
        push(s, BorderSide::Top, [x_l, y_t, x_r, y_t], across);
    }
    if let Some(s) = &left {
        push(s, BorderSide::Left, [x_l, y_t, x_l, y_b], down);
    }
    if let Some(s) = &right {
        push(s, BorderSide::Right, [x_r, y_t, x_r, y_b], down);
    }
    if let Some(s) = &bottom {
        push(s, BorderSide::Bottom, [x_l, y_b, x_r, y_b], across);
    }
    if let Some(s) = paints(&b.strokes.inside_h) {
        for p in &members[1..] {
            if p.borders
                .as_ref()
                .is_some_and(|b| b.join == BorderJoin::Member)
            {
                let y = p.origin.y + p.text_top() - centre_off(s);
                push(s, BorderSide::Top, [x_l, y, x_r, y], [false, false]);
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "para_border_tests.rs"]
mod tests;
