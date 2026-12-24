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
//! follower fits, uses its parts).
//!
//! # Breaks (issue #823)
//!
//! A page, column or row break does not close a box: as in Word, the part
//! above it has no bottom border and the part below it no top border, and
//! neither takes room there; the side lines run to the end of the text on
//! both sides. A group with a `w:between` rule keeps the rule's space above
//! the break and shows the rule under it. Whoever cuts says so
//! ([`ParagraphBorders::cut`]): the paragraph splitter for the two halves
//! of one paragraph, [`cut_apart`] for two members.
//!
//! # Paint
//!
//! [`paragraph_decor`] lowers the box at its FIRST member — every member's
//! shading (the spacing between two members included), then the edges over
//! the whole run — so the display list and the PDF draw the same thing. An
//! edge's inner side is exactly `w:space` from the text; a line the painter
//! must draw thicker than its nominal width (one device pixel at least)
//! grows outward, never onto the text.

use crate::border_paint::{
    BorderEdge, BorderPiece, BorderSide, BorderUnits, border_thickness, box_edge_pieces,
};
use crate::boxes::{LayoutBlock, ParagraphBox};
use engine::{BorderStroke, CellBorders, MAX_BORDER_SPACE_PT, Shade};
use text_pipeline::ShapingDirection;

/// How far the fill of a shaded paragraph without borders reaches outside
/// its text area on both sides, in points (issue #822, measured in Word) —
/// and the box beside a float outside the lines it shortens (issue #823).
const FILL_OUTSET_PT: f32 = 1.5;

/// A paragraph's `<w:shd>` fill (issue #822): from its left indent to its
/// right one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParagraphFill {
    pub shade: Shade,
    /// How far inside the paragraph box's left / right side the text area
    /// starts, in layout units ([`text_inset`]).
    pub inset: [f32; 2],
    /// [`line_insets`].
    pub lines: [[f32; 2]; 2],
    /// Layout units per point.
    pub scale: f32,
}

impl ParagraphFill {
    /// The fill of a paragraph laid out in `direction` with `indents`
    /// ([`text_inset`]).
    pub fn around_indents(
        shade: impl Into<Shade>,
        direction: ShapingDirection,
        indents: [f32; 4],
        scale: f32,
    ) -> Self {
        ParagraphFill {
            shade: shade.into(),
            inset: text_inset(direction, indents),
            lines: line_insets(direction, indents),
            scale,
        }
    }
}

/// How far inside its box's left / right side the text area of a paragraph
/// starts, laid out in `direction` with the indents `[start, end,
/// first_line, hanging]`: at the start indent — at a hanging first line when
/// that stands further out; a positive first-line indent lies inside it.
pub fn text_inset(
    direction: ShapingDirection,
    [start, end, first_line, hanging]: [f32; 4],
) -> [f32; 2] {
    let lead = start - hanging.max(0.0) + first_line.min(0.0);
    match direction {
        ShapingDirection::Ltr => [lead, end],
        ShapingDirection::Rtl => [end, lead],
    }
}

/// How much further in than the text area ([`text_inset`]) the paragraph's
/// first line and every later one starts, on its left / right side: a
/// first-line indent, a hanging one. What a float takes comes on top.
fn line_insets(
    direction: ShapingDirection,
    [_, _, first_line, hanging]: [f32; 4],
) -> [[f32; 2]; 2] {
    let later = hanging.max(0.0) - first_line.min(0.0);
    [first_line.max(0.0), later].map(|lead| match direction {
        ShapingDirection::Ltr => [lead, 0.0],
        ShapingDirection::Rtl => [0.0, lead],
    })
}

/// How a bordered paragraph continues the box of the block right above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderJoin {
    /// It opens a box of its own.
    #[default]
    None,
    /// The next member of a group: the `w:between` rule (if any) separates
    /// the two.
    Member,
    /// The next lines of the SAME paragraph (two pieces of it in one of the
    /// balanced columns): nothing separates them.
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
    /// [`line_insets`].
    pub lines: [[f32; 2]; 2],
    /// Layout units per point.
    pub scale: f32,
    /// Room above the first line, inside the box.
    pub above: f32,
    /// Room below the last line, inside the box.
    pub below: f32,
    pub join: BorderJoin,
    /// Issue #823 — how the box goes on past a page, column or row break
    /// right above / right below this paragraph: it stays open there.
    /// `None`: it starts / ends here.
    pub cut: [BorderJoin; 2],
    /// Issue #923 — the next paragraph of the flow is the next member of
    /// the box. Under this one or behind a break, the box does not close
    /// here: the paginator keeps no room for that when it fits the last line.
    pub goes_on: bool,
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
            lines: [[0.0; 2]; 2],
            scale,
            above: 0.0,
            below: 0.0,
            join: BorderJoin::None,
            cut: [BorderJoin::None; 2],
            goes_on: false,
        });
        b.above = b.top_room();
        b.below = b.bottom_room();
        Some(b)
    }

    /// [`Self::new`] for a paragraph laid out in `direction` with
    /// `indents` ([`text_inset`]).
    pub fn around_indents(
        strokes: &CellBorders,
        direction: ShapingDirection,
        indents: [f32; 4],
        scale: f32,
    ) -> Option<Box<Self>> {
        let mut b = Self::new(strokes, text_inset(direction, indents), scale)?;
        b.lines = line_insets(direction, indents);
        Some(b)
    }

    /// Whether two adjoining paragraphs with these borders are one box: the
    /// same strokes around the same text area.
    pub fn one_box_with(&self, next: &ParagraphBorders) -> bool {
        let near = |i: usize| (self.inset[i] - next.inset[i]).abs() < 0.01;
        self.strokes == next.strokes && near(0) && near(1)
    }

    fn space(&self, s: &BorderStroke) -> f32 {
        f32::from(s.space_pt.unwrap_or(0).min(MAX_BORDER_SPACE_PT)) * self.scale
    }

    fn thickness(&self, s: &BorderStroke) -> f32 {
        border_thickness(s, BorderUnits::layout(self.scale)) as f32
    }

    fn room(&self, edge: &Option<BorderStroke>) -> f32 {
        paints(edge).map_or(0.0, |s| self.space(s) + self.thickness(s))
    }

    /// Room above the text when the box continues no block above it: its
    /// top border's, or what a break leaves of it.
    pub fn top_room(&self) -> f32 {
        match self.cut[0] {
            BorderJoin::None => self.room(&self.strokes.top),
            join => self.joined_room(join).1,
        }
    }

    /// Room below the text when no block continues the box: its bottom
    /// border's, or what a break leaves of it.
    pub fn bottom_room(&self) -> f32 {
        match self.cut[1] {
            BorderJoin::None => self.room(&self.strokes.bottom),
            join => self.joined_room(join).0,
        }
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

    /// The room this paragraph's box needs under its last line. A cut above
    /// that line needs none (issue #823), nor does a box that goes on below
    /// but for its `w:between` rule's space.
    pub(crate) fn closing_room(&self) -> f32 {
        self.borders.as_ref().map_or(0.0, |b| {
            if b.goes_on {
                b.below.min(b.joined_room(BorderJoin::Member).0)
            } else {
                b.below
            }
        })
    }

    /// The extra space under the last line that may hang over the end of a
    /// page ([`crate::boxes::LineBox::spare`]): a border below it goes along.
    pub(crate) fn hangs(&self) -> f32 {
        self.lines.last().map_or(0.0, |line| line.spare)
    }

    /// Issue #823 — cut this box off at its top (`side` 0) or bottom (1):
    /// `join` is how it goes on past the break there.
    pub(crate) fn set_cut(&mut self, side: usize, join: BorderJoin) {
        if let Some(b) = &self.borders
            && b.cut[side] != join
        {
            let mut borders = b.clone();
            borders.cut[side] = join;
            if side == 0 {
                borders.above = borders.top_room();
                borders.join = BorderJoin::None;
            } else {
                borders.below = borders.bottom_room();
            }
            self.set_borders(Some(borders));
        }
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
                m.line.origin.y += dy;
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
            let (above, below, join) = (b.above, b.bottom_room(), b.join);
            self.set_room(above, below, join);
        }
    }

    /// Open a box of its own above this paragraph (it continues nothing).
    pub(crate) fn open_above(&mut self) {
        if let Some(b) = &self.borders {
            let (above, below) = (b.top_room(), b.below);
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
    let same_box = a.one_box_with(b) && (p.size.width - n.size.width).abs() < 0.01;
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

/// `block` with a box of its own, whatever it was joined to — or cut from —
/// where it comes from. Half a paragraph stays open where it was cut.
pub(crate) fn detach(block: &mut LayoutBlock) {
    if let LayoutBlock::Paragraph(p) = block {
        let cut = p.borders.as_ref().map_or_else(Default::default, |b| b.cut);
        for (side, join) in cut.into_iter().enumerate() {
            if join == BorderJoin::Member {
                p.set_cut(side, BorderJoin::None);
            }
        }
        p.open_above();
        p.close_below();
    }
}

/// Issue #823 — `next` opens the column, page or row part after the one
/// `prev` ends: is it the next member of `prev`'s box? Then that box stays
/// open above it. ([`cut_below`] is `prev`'s half, once `next` is placed.)
/// The lower half of a cut paragraph is no member and is open already: a
/// note's paragraphs have no source id for [`border_join`] to tell it by.
pub(crate) fn cut_above(prev: &LayoutBlock, next: &mut LayoutBlock) {
    if border_join(prev, next) == BorderJoin::Member
        && let LayoutBlock::Paragraph(p) = next
        && p.borders
            .as_ref()
            .is_some_and(|b| b.cut[0] == BorderJoin::None)
    {
        p.set_cut(0, BorderJoin::Member);
    }
}

/// `prev` ends a part and `next`, a member of its box ([`cut_above`]) or
/// not, opens the one after it.
pub(crate) fn cut_below(prev: &mut LayoutBlock, next: &LayoutBlock) {
    let goes_on = next
        .as_paragraph()
        .and_then(|n| n.borders.as_ref())
        .is_some_and(|b| b.cut[0] == BorderJoin::Member);
    if goes_on && let LayoutBlock::Paragraph(p) = prev {
        p.set_cut(1, BorderJoin::Member);
    }
}

/// Both halves at once: `prev` ends a part, `next` opens the one after it.
/// A box they share stays open on both sides, else each has its own.
pub(crate) fn cut_apart(prev: Option<&mut LayoutBlock>, next: &mut LayoutBlock) {
    open_above(next);
    if let Some(prev) = prev {
        cut_above(prev, next);
        close_below(prev);
        cut_below(prev, next);
    }
}

/// How a block's box is joined to the one above it, and cut at its top and
/// its bottom.
pub(crate) type BoxState = (BorderJoin, [BorderJoin; 2]);

pub(crate) fn state_of(block: &LayoutBlock) -> BoxState {
    match block {
        LayoutBlock::Paragraph(p) => p.borders.as_ref().map(|b| (b.join, b.cut)),
        LayoutBlock::Table(_) => None,
    }
    .unwrap_or_default()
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

/// How much `block` grows when no block continues its box.
pub(crate) fn closing_delta(block: &LayoutBlock) -> f32 {
    match block {
        LayoutBlock::Paragraph(p) => p
            .borders
            .as_ref()
            .map_or(0.0, |b| b.bottom_room() - b.below),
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
/// or cell, hidden paragraphs left out: [`LayoutBlock::last_shown`]; `None`
/// for the first one). `y` is where `next` goes when the two share no
/// border box: `prev`'s bottom edge plus the spacing between them. Joins
/// their boxes when they do, and returns where `next`'s top lands. The
/// caller sets the origin.
pub fn join_stacked(prev: Option<&mut LayoutBlock>, next: &mut LayoutBlock, y: f32) -> f32 {
    let (_, [cut, _]) = state_of(next);
    detach(next);
    let Some(prev) = prev else {
        /* The rest of a note that is cut once more: its first part opens
        inside the box it opened in before. */
        if let LayoutBlock::Paragraph(p) = next {
            p.set_cut(0, cut);
        }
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

/// One painted edge of a paragraph box, a [`BorderEdge`] in the space the
/// blocks' origins live in.
#[derive(Debug, Clone, PartialEq)]
pub struct DecorEdge {
    pub stroke: BorderStroke,
    pub side: BorderSide,
    pub line: [f32; 4],
    /// The strokes it closes a corner with at its start and its end.
    pub meets: [Option<BorderStroke>; 2],
    /// Issue #1170 — the side of the paragraph its reading ends on, where the
    /// box has its shadow.
    pub trail: BorderSide,
}

impl DecorEdge {
    /// Its pieces, moved by `(dx, dy)`.
    pub fn pieces(
        &self,
        [dx, dy]: [f32; 2],
        units: BorderUnits,
        emit: &mut dyn FnMut(BorderPiece),
    ) {
        let [x0, y0, x1, y1] = self.line;
        let edge = BorderEdge {
            stroke: &self.stroke,
            side: self.side,
            line: [x0 + dx, y0 + dy, x1 + dx, y1 + dy],
            meets: [self.meets[0].as_ref(), self.meets[1].as_ref()],
        };
        box_edge_pieces(edge, self.trail, units, emit);
    }
}

/// What a paragraph paints around its text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParagraphDecor {
    /// `<w:shd>` fills under the edges, each over its `[x0, y0, x1, y1]`
    /// ([`crate::shade_fill`]).
    pub fills: Vec<([f32; 4], Shade)>,
    pub edges: Vec<DecorEdge>,
    /// Issue #880 — the lines of the paragraph's bar tab stops, over the
    /// fills and under the text.
    pub bars: Vec<DecorEdge>,
}

impl ParagraphDecor {
    /// Its box moved between `top` and `bottom` ([`crate::seen_in_cell`]), at
    /// most by what the painter's `units` rounded: the line that stood out
    /// moves in, and the side lines and the shading end there.
    pub fn seen_between(&mut self, [top, bottom]: [f32; 2], units: BorderUnits) {
        for (side, sign, limit, k) in [
            (BorderSide::Top, -1.0, top, 1),
            (BorderSide::Bottom, 1.0, bottom, 3),
        ] {
            let Some(e) = self.edges.iter().find(|e| e.side == side) else {
                continue;
            };
            let at = e.line[k];
            let half = border_thickness(&e.stroke, units) as f32 / 2.0;
            let out = (at + sign * half - limit) * sign;
            if out > 0.0 && out <= half + 1.0 {
                let lines = self.edges.iter_mut().map(|e| &mut e.line);
                let fills = self.fills.iter_mut().map(|(area, _)| area);
                for y in lines.chain(fills).flat_map(|l| {
                    let [_, y0, _, y1] = l;
                    [y0, y1]
                }) {
                    if *y == at {
                        *y -= sign * out;
                    }
                }
            }
        }
    }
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
        if let (Some(f), Some(rect)) = (head.shading, lone_fill(blocks, i, clip)) {
            Steps::of(&[head], f.scale).fill(rect, f.shade, &mut out.fills);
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
            .filter(|b| !b.is_collapsed())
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
            .map(|m| (m.line.origin.x, m.line.origin.x + m.line.width))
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
        /* 0.01: a border flush with the cell edge still fits. */
        let fits = |x: f32| limit.is_none_or(|edge| (x - edge) * out_sign <= 0.01);
        match (line, limit) {
            (_, Some(edge)) if !fits(outer) => (None, edge),
            (Some(mut s), _) => {
                /* Nor does its shadow go over the cell edge (issue #1170). */
                s.shadow &= fits(outer + out_sign * thick(&s));
                (Some(s), at)
            }
            (None, _) => (None, at),
        }
    };
    let (left, x_l) = side(&b.strokes.left, text_l, -1.0, clip.map(|c| c.0));
    let (right, x_r) = side(&b.strokes.right, text_r, 1.0, clip.map(|c| c.1));
    let text_top = head.origin.y + head.text_top();
    let end = last.origin.y + last.size.height;
    let text_bottom = end - last.borders.as_ref().map_or(0.0, |b| b.below);
    /* Issue #823 — at a break the box stays open: no line there, the side
    lines run to the end of what the part holds. */
    let open_below = last
        .borders
        .as_ref()
        .is_some_and(|b| b.cut[1] != BorderJoin::None);
    let (top, y_t) = if b.cut[0] == BorderJoin::None {
        side(&b.strokes.top, text_top, -1.0, None)
    } else {
        (None, head.origin.y)
    };
    let (bottom, y_b) = if open_below {
        (None, end)
    } else {
        side(&b.strokes.bottom, text_bottom, 1.0, None)
    };

    let steps = Steps::of(&members, b.scale);
    for (k, p) in members.iter().enumerate() {
        let Some(ParagraphFill { shade, .. }) = p.shading else {
            continue;
        };
        let y0 = if k == 0 { y_t } else { p.origin.y };
        let y1 = members.get(k + 1).map_or(y_b, |n| n.origin.y);
        steps.fill([x_l, y0, x_r, y1], shade, &mut out.fills);
    }

    let trail = match head.direction {
        ShapingDirection::Ltr => BorderSide::Right,
        ShapingDirection::Rtl => BorderSide::Left,
    };
    let mut push = |s: &BorderStroke, side, line, meets: [&Option<BorderStroke>; 2]| {
        out.edges.push(DecorEdge {
            stroke: s.clone(),
            side,
            line,
            meets: meets.map(Clone::clone),
            trail,
        });
    };
    /* A line across the box at `y`, with the side lines it meets; beside a
    float it starts at the text and meets none. */
    let sides = [&left, &right];
    let across = |y: f32| {
        let cut = steps.at(y);
        let meets = [0, 1].map(|i: usize| if cut[i].is_some() { &None } else { sides[i] });
        let line = [cut[0].unwrap_or(x_l), y, cut[1].unwrap_or(x_r), y];
        (line, meets)
    };
    if let Some(s) = &top {
        let (line, meets) = across(y_t);
        push(s, BorderSide::Top, line, meets);
    }
    for (i, side, stroke, x) in [
        (0, BorderSide::Left, &left, x_l),
        (1, BorderSide::Right, &right, x_r),
    ] {
        let Some(s) = stroke else { continue };
        for (y0, y1) in steps.uncut(i, y_t, y_b) {
            let meets = [
                if y0 == y_t { &top } else { &None },
                if y1 == y_b { &bottom } else { &None },
            ];
            push(s, side, [x, y0, x, y1], meets);
        }
    }
    if let Some(s) = &bottom {
        let (line, meets) = across(y_b);
        push(s, BorderSide::Bottom, line, meets);
    }
    if let Some(s) = paints(&b.strokes.inside_h) {
        for p in &members {
            if p.borders
                .as_ref()
                .is_some_and(|b| b.join == BorderJoin::Member || b.cut[0] == BorderJoin::Member)
            {
                let y = p.origin.y + p.text_top() - centre_off(s);
                push(s, BorderSide::Top, across(y).0, [&None, &None]);
            }
        }
    }
    out
}

/// Issue #823 — how a box follows the lines a float shortens: from each `y`
/// down, where its left and right side stand when lines beside a float pull
/// them in (`None`: at the box's own side line, or fill edge). No step: no
/// float beside it.
#[derive(Default)]
struct Steps(Vec<(f32, [Option<f32>; 2])>);

impl Steps {
    /// The steps of the stacked `members`.
    fn of(members: &[&ParagraphBox], scale: f32) -> Steps {
        let out = FILL_OUTSET_PT * scale;
        let mut steps: Vec<(f32, [Option<f32>; 2])> = Vec::new();
        for p in members {
            /* Where the first line and the later ones run without a float. */
            let (inset, lines) = match (&p.borders, &p.shading) {
                (Some(b), _) => (b.inset, b.lines),
                (None, Some(f)) => (f.inset, f.lines),
                (None, None) => continue,
            };
            for (i, l) in p.lines.iter().enumerate() {
                let own = lines[usize::from(i > 0 || l.source_start > 0)];
                let cut = match (l.segments.first(), l.segments.last()) {
                    (Some(a), Some(b)) => [
                        (a.x0 > inset[0] + own[0] + 0.01).then_some(p.origin.x + a.x0 - out),
                        (b.x1 < p.size.width - inset[1] - own[1] - 0.01)
                            .then_some(p.origin.x + b.x1 + out),
                    ],
                    _ => [None, None],
                };
                if steps.last().is_none_or(|(_, last)| *last != cut) {
                    steps.push((p.origin.y + l.origin.y, cut));
                }
            }
        }
        if steps.iter().all(|(_, cut)| *cut == [None, None]) {
            steps.clear();
        }
        Steps(steps)
    }

    /// The sides at `y`: those of the last step at or above it (above the
    /// first line: the first one's).
    fn at(&self, y: f32) -> [Option<f32>; 2] {
        self.0
            .iter()
            .rev()
            .find(|(top, _)| *top <= y)
            .or(self.0.first())
            .map_or([None, None], |(_, cut)| *cut)
    }

    /// The stretches of `y0..y1` where side `i` is not pulled in.
    fn uncut(&self, i: usize, y0: f32, y1: f32) -> Vec<(f32, f32)> {
        if self.0.is_empty() {
            return vec![(y0, y1)];
        }
        let mut out: Vec<(f32, f32)> = Vec::new();
        for (k, (top, cut)) in self.0.iter().enumerate() {
            let from = if k == 0 { y0 } else { *top };
            let to = self.0.get(k + 1).map_or(y1, |n| n.0);
            if cut[i].is_some() || to <= from {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.1 == from => last.1 = to,
                _ => out.push((from, to)),
            }
        }
        out
    }

    /// `rect`, following the steps.
    fn fill(&self, [x0, y0, x1, y1]: [f32; 4], shade: Shade, out: &mut Vec<([f32; 4], Shade)>) {
        if self.0.is_empty() {
            out.push(([x0, y0, x1, y1], shade));
            return;
        }
        for (k, (top, cut)) in self.0.iter().enumerate() {
            let from = if k == 0 { y0 } else { top.max(y0) };
            let to = self.0.get(k + 1).map_or(y1, |n| n.0.min(y1));
            if to > from {
                let (l, r) = (cut[0].unwrap_or(x0), cut[1].unwrap_or(x1));
                out.push(([l, from, r, to], shade));
            }
        }
    }
}

/// Issue #822 — what `blocks[i]`, a shaded paragraph without borders, fills:
/// from indent to indent. The spacing down to a shaded paragraph with the
/// same indents right under it is filled too, in THIS paragraph's colour;
/// under any other neighbour it stays bare. A hidden paragraph between the
/// two (issue #857) is no neighbour.
fn lone_fill(blocks: &[LayoutBlock], i: usize, clip: Option<(f32, f32)>) -> Option<[f32; 4]> {
    let p = blocks.get(i)?.as_paragraph()?;
    let f = p.shading?;
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let out = FILL_OUTSET_PT * f.scale;
    let mut x0 = p.origin.x + f.inset[0] - out;
    let mut x1 = p.origin.x + p.size.width - f.inset[1] + out;
    if let Some((left, right)) = clip {
        (x0, x1) = (x0.max(left), x1.min(right));
    }
    let mut y1 = p.origin.y + p.size.height;
    let below = blocks[i + 1..].iter().find(|b| !b.is_collapsed());
    if let Some(LayoutBlock::Paragraph(n)) = below
        && n.borders.is_none()
        && let Some(g) = n.shading
        && near(n.origin.x, p.origin.x)
        && near(n.size.width, p.size.width)
        && near(g.inset[0], f.inset[0])
        && near(g.inset[1], f.inset[1])
    {
        /* Never upward: the next column starts at the top again. */
        y1 = y1.max(n.origin.y);
    }
    (x1 > x0).then_some([x0, p.origin.y, x1, y1])
}

#[cfg(test)]
#[path = "para_border_tests.rs"]
mod tests;
