//! Issue #82 — text wrap around floating objects.
//!
//! Three pieces, all pure functions of box geometry:
//!
//! 1. **Cutouts.** A positioned [`FloatBox`] on a page becomes a list of
//!    [`WrapCutout`]s — horizontal exclusion intervals per y-band — in the
//!    coordinate space of one paragraph box ([`cutouts_for_float`]).
//!    Square wrap is the bounding box plus the four wrap distances;
//!    tight / through wrap slices the `<wp:wrapPolygon>` into per-band
//!    slabs (falling back to the bounding box, reported, when the polygon
//!    is missing); top-and-bottom blocks the whole band; behind / in
//!    front (`WrapKind::None`) cuts nothing.
//! 2. **Segments.** [`segments_for_band`] turns the content box minus the
//!    cutouts intersecting a y-band into the available horizontal ranges
//!    ([`LineSegment`]s) — the model that unifies column bounds and float
//!    cutouts (a line is a *set of horizontal ranges*). The paragraph
//!    composer fills them in reading order.
//! 3. **The plan + convergence.** Object position depends on text flow
//!    (a float is placed against its anchor paragraph / line); text flow
//!    depends on object wrap. [`derive_plan`] reads a finished page list
//!    and produces the per-paragraph cutouts ([`WrapPlan`]) the *next*
//!    layout pass should use; [`WrapConvergence`] drives the
//!    anchor → position → wrap → reflow loop *around* the paginator to a
//!    fixpoint. Some documents have none: an object that reaches above its
//!    own paragraph makes the text there longer, which moves the paragraph
//!    and the object down, which makes the text short again (a turned
//!    picture does it easily). Such an object is HELD ([`WrapConvergence`]):
//!    it stays at the highest place it had on that page and all text keeps
//!    clear of it there, reported as [`DegradeReason::WrapOscillation`]. An
//!    object whose anchor then leaves the page is frozen: its cutouts are
//!    dropped and it paints in front of the text
//!    ([`DegradeReason::WrapObjectFrozen`]). A hard pass cap is the last
//!    backstop. Every escape paints something and drops no content.
//!
//! Documents without wrapping floats never enter the loop: the engine
//! runs one pass with an empty plan, exactly the pre-#82 pipeline.

use crate::boxes::{
    BesideBands, FloatAnchorRef, FloatBox, LayoutBlock, LineSegment, PageBox, ParagraphBox, Point,
    WrapSide,
};
use crate::dropped_letter;
use crate::paginate::beside_bands;
use crate::table_beside;
use crate::watchdog::{BlockFingerprint, DegradeReason, DegradeStage, LayoutDegradation, Watchdog};
use crate::wrap_through::openings;
use engine::WrapKind;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// One horizontal exclusion interval over a y-band, in
/// **paragraph-box-relative** px (x from the paragraph box's left edge,
/// y from the top of the *whole* paragraph — a split paragraph's tail
/// offsets its cutouts by the heights of the fragments before it, so one
/// plan entry describes the full paragraph). `x0 == -∞` / `x1 == +∞`
/// mark a band the text must skip entirely (top-and-bottom wrap, or a
/// one-sided wrap rule).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WrapCutout {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
}

impl WrapCutout {
    /// Issue #983 — in a plan: cut by the letter it stood beside, the
    /// paragraph has no room there. It goes to the next column or page
    /// ([`crate::Paginator::leave_letters`]); no band of it is cut.
    pub const MOVES_ON: Self = Self {
        x0: 0.0,
        x1: 0.0,
        y0: f32::MIN,
        y1: f32::MIN,
    };

    /// Issue #185 — no cutout: the tables that belong to this paragraph find
    /// no place beside the text, they stand in the flow in front of it.
    pub const TABLES_IN_FLOW: Self = Self {
        x0: 1.0,
        x1: 1.0,
        y0: f32::MIN,
        y1: f32::MIN,
    };

    /// Does this cutout touch the band `[y0, y1)`?
    pub fn intersects_band(&self, y0: f32, y1: f32) -> bool {
        self.y0 < y1 && self.y1 > y0
    }

    /// Issue #1283 — a strip narrower than `room` between the object and an
    /// edge of the column, which is `width` wide, stays empty.
    fn close_strips(&mut self, width: f32, room: f32) {
        if self.x1 <= 0.0 || self.x0 >= width {
            return;
        }
        if self.x0 < room {
            self.x0 = f32::NEG_INFINITY;
        }
        if width - self.x1 < room {
            self.x1 = f32::INFINITY;
        }
    }

    fn approx_eq(&self, o: &WrapCutout) -> bool {
        approx(self.x0, o.x0)
            && approx(self.x1, o.x1)
            && approx(self.y0, o.y0)
            && approx(self.y1, o.y1)
    }
}

/// Tolerance for "the plan did not change" — well under a device px.
const EPS: f32 = 0.01;

fn approx(a: f32, b: f32) -> bool {
    a == b || (a - b).abs() <= EPS
}

/// A segment narrower than this many nominal line heights is skipped by
/// the composer (a sliver next to a drop cap or behind an indent would
/// otherwise hold one or two letters per line).
pub const MIN_SEGMENT_LINE_HEIGHTS: f32 = 1.5;

/// Issue #1283 — how much of a line has to be free beside a floating object,
/// in points, for text to go there: Word's inch, as long documented (not
/// measured). Counted from the edge of the column, or from the next object.
pub const ROOM_BESIDE_PT: f32 = 72.0;

/// The available horizontal ranges of the band `[y0, y1)` inside the
/// content box `[x0, x1)`, after subtracting every cutout that touches the
/// band. Sorted left → right; zero-width ranges dropped. An empty result
/// means the band is fully blocked (top-and-bottom wrap).
pub fn segments_for_band(
    x0: f32,
    x1: f32,
    cutouts: &[WrapCutout],
    y0: f32,
    y1: f32,
) -> Vec<LineSegment> {
    let mut blocked: Vec<(f32, f32)> = cutouts
        .iter()
        .filter(|c| c.intersects_band(y0, y1))
        .map(|c| (c.x0.max(x0), c.x1.min(x1)))
        .filter(|(a, b)| b > a)
        .collect();
    if blocked.is_empty() {
        return vec![LineSegment { x0, x1 }];
    }
    engine::sort::by(&mut blocked, |a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut cursor = x0;
    for (a, b) in blocked {
        if a > cursor {
            out.push(LineSegment { x0: cursor, x1: a });
        }
        cursor = cursor.max(b);
    }
    if cursor < x1 {
        out.push(LineSegment { x0: cursor, x1 });
    }
    out
}

/// The height a wrapped line is first tried with, from the paragraph's
/// nominal line height.
pub(crate) fn nominal_band(line_height: f32) -> f32 {
    if line_height > 0.5 { line_height } else { 12.0 }
}

/// Issue #870 — whether one of `cuts` meets a line of a paragraph that is
/// `whole` when it is laid out without them. When none does, it is laid out
/// with them like that too, and nobody has to do it again. `line_height` is
/// the paragraph's nominal one, `outside` how far its text may stand out of
/// its column on either side.
pub fn cuts_meet(
    cuts: &[WrapCutout],
    whole: &ParagraphBox,
    line_height: f32,
    outside: f32,
) -> bool {
    let band = nominal_band(line_height);
    let last = whole.lines.last();
    let bottom = last.map_or(0.0, |l| l.origin.y + l.height.max(band));
    let (left, right) = (-outside, whole.size.width + outside);
    cuts.iter()
        .any(|c| c.intersects_band(0.0, bottom) && c.x1 > left && c.x0 < right)
}

/// Where the band situation next changes below `y0`: the lowest bottom
/// edge among the cutouts intersecting `[y0, y1)`. `None` when no cutout
/// touches the band. Always `> y0`, so a composer that skips a blocked
/// band by jumping here makes strict progress.
pub fn next_band_edge(cutouts: &[WrapCutout], y0: f32, y1: f32) -> Option<f32> {
    cutouts
        .iter()
        .filter(|c| c.intersects_band(y0, y1))
        .map(|c| c.y1)
        .filter(|&e| e > y0)
        .min_by(|a, b| a.total_cmp(b))
}

/// Shape space of `<wp:wrapPolygon>`: `(21600, 21600)` is the object's
/// bottom-right corner (ECMA-376 §20.4.2.16).
const POLY_UNITS: f32 = 21600.0;

/// The cutouts one positioned float registers against a paragraph box
/// whose page-relative left edge is `para_x`, width `para_w`, and whose
/// (whole-paragraph) top is `para_top` — for a split paragraph's tail
/// the caller passes the tail's page top minus the head heights, so the
/// result is in whole-paragraph space. `slab_h` is the band height used
/// to slice a tight / through polygon (the paragraph's nominal line
/// height), `room` how much of a line text needs beside the object
/// ([`ROOM_BESIDE_PT`] in the page's units). `polygon_fallback` is set when a
/// tight / through object carried no usable polygon and the bounding box was
/// used instead.
pub fn cutouts_for_float(
    f: &FloatBox,
    para_x: f32,
    para_w: f32,
    para_top: f32,
    slab_h: f32,
    room: f32,
    polygon_fallback: &mut bool,
) -> Vec<WrapCutout> {
    if f.hidden || !f.wrap.cuts_text() {
        return Vec::new();
    }
    let w = &f.wrap;
    /* Object rect in paragraph space, expanded by the wrap distances. Issue
    #191 — of a turned picture, the bounding box of its frame: text wraps
    around what is painted (`<wp:effectExtent>` is "used to calculate the
    appropriate wrapping for wrap types without a wrapping polygon"). */
    let (at, size) = f.painted_rect();
    let ox0 = at.x - para_x;
    let ox1 = at.x + size.width - para_x;
    let oy0 = at.y - para_top;
    let oy1 = at.y + size.height - para_top;
    let (dl, dr, dt, db) = (
        w.dist_left.max(0.0),
        w.dist_right.max(0.0),
        w.dist_top.max(0.0),
        w.dist_bottom.max(0.0),
    );
    let mut out: Vec<WrapCutout> = Vec::new();
    match w.kind {
        WrapKind::None => return out,
        WrapKind::TopAndBottom => {
            out.push(WrapCutout {
                x0: f32::NEG_INFINITY,
                x1: f32::INFINITY,
                y0: oy0 - dt,
                y1: oy1 + db,
            });
            return out;
        }
        WrapKind::Square => out.push(WrapCutout {
            x0: ox0 - dl,
            x1: ox1 + dr,
            y0: oy0 - dt,
            y1: oy1 + db,
        }),
        WrapKind::Tight | WrapKind::Through => {
            match w.polygon.as_deref().filter(|p| p.len() >= 3) {
                Some(poly) => {
                    let mut sx = f.size.width / POLY_UNITS;
                    let mut sy = f.size.height / POLY_UNITS;
                    let turned = turned_polygon(f, poly, sx, sy);
                    let poly = match &turned {
                        Some(points) => {
                            (sx, sy) = (1.0, 1.0);
                            points.as_slice()
                        }
                        None => poly,
                    };
                    let slab = if slab_h > 0.5 { slab_h } else { 12.0 };
                    let mut y = oy0 - dt;
                    let end = oy1 + db;
                    /* Bounded: each slab advances `slab`; the object is
                    finite. The polygon is sampled at the slab clamped to
                    the object's own rows, so the distance bands above /
                    below the object take the extent of the nearest row. */
                    while y < end {
                        let y_next = (y + slab).min(end);
                        /* Issue #671 — so far out a slab is less than the
                        numbers can tell apart. */
                        if y_next <= y {
                            break;
                        }
                        let sample_lo = (y.max(oy0)).min(oy1);
                        let sample_hi = (y_next.min(oy1)).max(oy0);
                        let (lo, hi) = if sample_hi > sample_lo {
                            (sample_lo, sample_hi)
                        } else {
                            /* A pure distance band: sample the object row
                            it abuts (top row above, bottom row below). */
                            if y < oy0 {
                                (oy0, (oy0 + slab).min(oy1))
                            } else {
                                ((oy1 - slab).max(oy0), oy1)
                            }
                        };
                        if let Some((px0, px1)) = polygon_x_extent(poly, sx, sy, oy0, lo, hi) {
                            let open = match w.kind {
                                WrapKind::Through => openings(poly, (sx, sy), lo - oy0, hi - oy0),
                                _ => Vec::new(),
                            };
                            let mut from = px0;
                            for (to, next) in open.into_iter().chain([(px1, px1)]) {
                                out.push(WrapCutout {
                                    x0: ox0 + from - dl,
                                    x1: ox0 + to + dr,
                                    y0: y,
                                    y1: y_next,
                                });
                                from = next;
                            }
                        }
                        y = y_next;
                    }
                }
                None => {
                    *polygon_fallback = true;
                    out.push(WrapCutout {
                        x0: ox0 - dl,
                        x1: ox1 + dr,
                        y0: oy0 - dt,
                        y1: oy1 + db,
                    });
                }
            }
        }
    }
    /* Side rule. `Largest` compares the free widths beside the expanded
    object inside the paragraph box and blocks the smaller side. */
    let side = match w.side {
        WrapSide::Largest => {
            let left_gap = (ox0 - dl).max(0.0);
            let right_gap = (para_w - (ox1 + dr)).max(0.0);
            if left_gap >= right_gap {
                WrapSide::Left
            } else {
                WrapSide::Right
            }
        }
        s => s,
    };
    match side {
        WrapSide::Left => {
            /* Text only on the LEFT of the object: block everything to
            its right. */
            for c in &mut out {
                c.x1 = f32::INFINITY;
            }
        }
        WrapSide::Right => {
            for c in &mut out {
                c.x0 = f32::NEG_INFINITY;
            }
        }
        WrapSide::Both | WrapSide::Largest => {}
    }
    for c in &mut out {
        c.close_strips(para_w, room);
    }
    out
}

/// Issue #1430 — how many strips between two objects are closed for one
/// paragraph, and how many pairs are looked at. A strip is made for a PAIR, so
/// 4,000 small shapes at one height, 3 KB in the file, would be 4 million of
/// them for each paragraph of the page. Forty objects side by side, all closer
/// than an inch, stay below it; behind it some letters may stand between two
/// shapes where Word leaves the gap empty. No text is lost.
const MAX_STRIPS: usize = 1_024;
const MAX_PAIRS: usize = 65_536;

/// Issue #1283 — [`WrapCutout::close_strips`] between two objects: the strips
/// narrower than `room` that two of `cuts` leave between them, at most
/// [`MAX_STRIPS`]. The text begins at 0: what ends above it meets none of its
/// lines, and takes no strip away from what does.
fn strips_between(cuts: &[WrapCutout], room: f32) -> Vec<WrapCutout> {
    let mut by_top: Vec<&WrapCutout> = cuts.iter().filter(|c| c.y1 > 0.0).collect();
    engine::sort::by(&mut by_top, |a, b| a.y0.total_cmp(&b.y0));
    let mut out = Vec::new();
    let mut pairs = 0;
    for (i, a) in by_top.iter().enumerate() {
        let beside = by_top[i + 1..].iter().take_while(|b| b.y0 < a.y1);
        for b in beside {
            pairs += 1;
            if pairs > MAX_PAIRS || out.len() == MAX_STRIPS {
                return out;
            }
            let (x0, x1) = (a.x1.min(b.x1), a.x0.max(b.x0));
            if x1 > x0 && x1 - x0 < room {
                out.push(WrapCutout {
                    x0,
                    x1,
                    y0: b.y0,
                    y1: a.y1.min(b.y1),
                });
            }
        }
    }
    out
}

/// Issue #1360 — what cuts the lines of a part of a paragraph that begins
/// `from_row` down it: `own`, the paragraph's cutouts in a plan, and `more`,
/// which are in the space of the part's lines. `room`: [`ROOM_BESIDE_PT`] in
/// the page's units.
pub fn cuts_of_fragment(
    own: &[WrapCutout],
    from_row: f32,
    more: &[WrapCutout],
    room: f32,
) -> Vec<WrapCutout> {
    let own = own.iter().filter(|c| c.y1 > from_row).map(|c| WrapCutout {
        y0: c.y0 - from_row,
        y1: c.y1 - from_row,
        ..*c
    });
    let mut all: Vec<WrapCutout> = own.chain(more.iter().copied()).collect();
    let strips = strips_between(&all, room);
    all.extend(strips);
    all
}

/// Issue #191 — the wrap polygon of a turned or mirrored picture. Its
/// vertices are in the picture's own shape space, so they turn with it: each
/// goes through the mirror and the rotation about the frame's centre and comes
/// back in px from the top-left of [`FloatBox::painted_rect`]. `None` for an
/// upright picture (the vertices scale as they are).
fn turned_polygon(f: &FloatBox, poly: &[Point], sx: f32, sy: f32) -> Option<Vec<Point>> {
    if f.framing.is_upright() {
        return None;
    }
    let [a, b, c, d] = f.framing.matrix_y_down().map(|v| v as f32);
    let (at, _) = f.painted_rect();
    let (hw, hh) = (f.size.width / 2.0, f.size.height / 2.0);
    /* The frame's centre, from the painted rect's corner. */
    let (cx, cy) = (f.origin.x + hw - at.x, f.origin.y + hh - at.y);
    Some(
        poly.iter()
            .map(|p| {
                let (x, y) = (p.x * sx - hw, p.y * sy - hh);
                Point {
                    x: cx + a * x + c * y,
                    y: cy + b * x + d * y,
                }
            })
            .collect(),
    )
}

/// Horizontal extent `(min_x, max_x)` (object-relative px) of the polygon
/// clipped to the object-space row band `[lo, hi)` (paragraph-space y,
/// with `oy0` the object's top). `None` when no edge crosses the band.
fn polygon_x_extent(
    poly: &[Point],
    sx: f32,
    sy: f32,
    oy0: f32,
    lo: f32,
    hi: f32,
) -> Option<(f32, f32)> {
    let n = poly.len();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut hit = false;
    let band_lo = lo - oy0;
    let band_hi = hi - oy0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let (ax, ay) = (a.x * sx, a.y * sy);
        let (bx, by) = (b.x * sx, b.y * sy);
        /* Clip the segment's parameter range to the band. */
        let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
        let dy = by - ay;
        if dy.abs() < f32::EPSILON {
            if ay < band_lo || ay > band_hi {
                continue;
            }
        } else {
            let ta = (band_lo - ay) / dy;
            let tb = (band_hi - ay) / dy;
            let (tmin, tmax) = if ta < tb { (ta, tb) } else { (tb, ta) };
            t0 = t0.max(tmin);
            t1 = t1.min(tmax);
            if t0 > t1 {
                continue;
            }
        }
        for t in [t0, t1] {
            let x = ax + (bx - ax) * t;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            hit = true;
        }
    }
    hit.then_some((min_x, max_x))
}

/// The per-paragraph cutout plan for one layout pass, keyed by
/// `ParagraphBox::source_paragraph_id` (stable across passes — the
/// engine assigns it in walk order). A paragraph absent from the plan
/// lays out at full width.
pub type WrapPlan = BTreeMap<u32, Vec<WrapCutout>>;

/// Two plans agree when every paragraph has the same cutouts within
/// [`EPS`] — the fixpoint test.
pub fn plans_equal(a: &WrapPlan, b: &WrapPlan) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|((ka, va), (kb, vb))| {
            ka == kb && va.len() == vb.len() && va.iter().zip(vb).all(|(x, y)| x.approx_eq(y))
        })
}

/// Identity of a float across passes: the anchor paragraph's source id
/// plus the sentinel byte. Header / footer anchors use the two reserved
/// ids below (bands are laid per page, never split).
pub type FloatKey = (u32, u32);
pub const HEADER_ANCHOR_ID: u32 = u32::MAX - 1;
pub const FOOTER_ANCHOR_ID: u32 = u32::MAX - 2;

/// The place of an anchor in its band as one number: its sentinel byte, and
/// which paragraph of the band that byte is in (two logos in two cells both
/// stand at byte 0).
fn band_spot(anchor: &FloatAnchorRef, at: u32) -> u32 {
    let (block, cell) = anchor.place();
    let cell = cell.map_or(0_u32, |c| {
        c.0.iter()
            .flat_map(|step| [step.row, step.col, step.inner])
            .fold(1, |n: u32, i| n.wrapping_mul(1_009).wrapping_add(i as u32))
    });
    at.wrapping_add((block as u32).wrapping_mul(0x9E37_79B1))
        .wrapping_add(cell.wrapping_mul(0x85EB_CA77))
}

/// Resolve a float's [`FloatKey`] on its page.
pub fn float_key(page: &PageBox, f: &FloatBox) -> Option<FloatKey> {
    Some(match f.anchor {
        FloatAnchorRef::Header { .. } => (HEADER_ANCHOR_ID, band_spot(&f.anchor, f.at)),
        FloatAnchorRef::Footer { .. } => (FOOTER_ANCHOR_ID, band_spot(&f.anchor, f.at)),
        FloatAnchorRef::Body { .. } => (f.anchor.paragraph_id(&page.blocks)?, f.at),
    })
}

/// What of `page` text runs around: its floating objects and the tables beside
/// the text (issue #185).
fn objects(page: &PageBox) -> impl Iterator<Item = &FloatBox> {
    let tables = page.decor.beside.iter().map(|t| &t.float);
    let all = page.floats.iter().chain(tables);
    all.filter(|f| f.wrap.cuts_text() && !f.hidden)
}

/// Read a finished page list and produce the plan the next pass should
/// lay out against. Only top-level paragraphs of the pages' flow are wrapped
/// (the text of a cell, a header or a text box flows around the objects of its
/// own story, issue #138: [`crate::story_wrap`]);
/// every float on a page — body, header or footer anchored — registers
/// against every body paragraph of that page, in that paragraph's own
/// (whole-paragraph) coordinate space. Floats in `frozen` register
/// nothing. Split paragraphs: fragment `j` of a paragraph shifts its
/// cutouts by the heights of fragments `0..j`, and cutouts are clipped
/// to the fragment's own rows on the side that faces another fragment
/// (a page-1 float must not cut rows that live on page 2). A dropped letter
/// cuts what runs beside it behind its own text (issue #983).
///
/// `slab_h` slices tight / through polygons; `notes` receives one
/// [`DegradeReason::WrapPolygonFallback`] per page whose tight / through
/// object lacked a polygon.
pub fn derive_plan(
    pages: &[PageBox],
    slab_h: f32,
    frozen: &BTreeSet<FloatKey>,
    notes: &mut Vec<LayoutDegradation>,
) -> WrapPlan {
    /* Issue #922 — most pages have no such float, most documents none. */
    let beside: HashSet<u32> = pages
        .iter()
        .filter(|page| !page.decor.letters.is_empty() || objects(page).next().is_some())
        .flat_map(|page| &page.blocks)
        .filter_map(LayoutBlock::as_paragraph)
        .map(|p| p.source_paragraph_id)
        .collect();
    if beside.is_empty() {
        return WrapPlan::new();
    }
    /* Pass 1 — fragment inventory per paragraph id, in page order. */
    let mut fragments: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
    for (pi, page) in pages.iter().enumerate() {
        for (bi, block) in page.blocks.iter().enumerate() {
            if let LayoutBlock::Paragraph(p) = block
                && p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID
                && beside.contains(&p.source_paragraph_id)
            {
                fragments
                    .entry(p.source_paragraph_id)
                    .or_default()
                    .push((pi, bi));
            }
        }
    }
    let mut plan: WrapPlan = BTreeMap::new();
    let mut ids: Vec<u32> = fragments.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let frags = &fragments[&id];
        let last = frags.len() - 1;
        let mut offset = 0.0_f32;
        let mut cuts: Vec<WrapCutout> = Vec::new();
        let mut letters: Vec<WrapCutout> = Vec::new();
        for (j, &(pi, bi)) in frags.iter().enumerate() {
            let page = &pages[pi];
            let LayoutBlock::Paragraph(p) = &page.blocks[bi] else {
                continue;
            };
            let para_x = page.margins.left + p.origin.x;
            /* Issue #648 — the space the lines are composed in: the text,
            without the room of the paragraph's borders. */
            let para_y = page.margins.top + p.origin.y + p.text_top();
            let frag_top = offset;
            let frag_bottom = offset + p.text_height();
            /* Its own rows alone. */
            let of_fragment = |mut c: WrapCutout| {
                if j > 0 {
                    c.y0 = c.y0.max(frag_top);
                }
                if j < last {
                    c.y1 = c.y1.min(frag_bottom);
                }
                (c.y1 > c.y0).then_some(c)
            };
            let beside = dropped_letter::cuts(page, bi).map(|mut c| {
                (c.y0, c.y1) = (c.y0 + offset, c.y1 + offset);
                c
            });
            letters.extend(beside.filter_map(of_fragment));
            /* Issue #1360 — it was laid out around those of the header and the
            footer when it was placed. */
            let went_around =
                p.flow.bands != BesideBands::Unasked && beside_bands::stand_there(page);
            let mut fallback = false;
            for f in objects(page) {
                if went_around && !matches!(f.anchor, FloatAnchorRef::Body { .. }) {
                    continue;
                }
                if let Some(key) = float_key(page, f)
                    && frozen.contains(&key)
                {
                    continue;
                }
                let around = cutouts_for_float(
                    f,
                    para_x,
                    p.size.width,
                    para_y - offset,
                    slab_h,
                    ROOM_BESIDE_PT * page.scale,
                    &mut fallback,
                );
                cuts.extend(around.into_iter().filter_map(of_fragment));
            }
            if fallback {
                notes.push(LayoutDegradation {
                    reason: DegradeReason::WrapPolygonFallback,
                    page: pi as u32,
                });
            }
            offset = frag_bottom;
        }
        let scale = pages[frags[0].0].scale;
        cuts.extend(strips_between(&cuts, ROOM_BESIDE_PT * scale));
        /* The inch is asked for beside objects, not beside a letter. */
        cuts.append(&mut letters);
        if !cuts.is_empty() {
            plan.insert(id, cuts);
        }
    }
    plan
}

/// `(key, page index, page-relative y)` of every wrapping float the text takes
/// along. An object of a header or footer has one key and one place on all its
/// pages: seen there again, it does not swing.
fn float_positions(pages: &[PageBox]) -> Vec<(FloatKey, usize, f32)> {
    let mut out = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        let goes_along = |f: &&FloatBox| matches!(f.anchor, FloatAnchorRef::Body { .. });
        for f in objects(page).filter(goes_along) {
            if let Some(key) = float_key(page, f) {
                out.push((key, pi, f.origin.y));
            }
        }
    }
    engine::sort::by_key(&mut out, |a| a.0);
    out
}

/// What the engine should do after a pass.
#[derive(Debug, Clone, PartialEq)]
pub enum WrapVerdict {
    /// The plan the pass was laid with reproduces itself: fixpoint.
    Converged,
    /// Lay out again with this plan.
    Continue(WrapPlan),
    /// The pass cap was hit; accept the pages as they are (reported).
    Capped,
}

/// The anchor → position → wrap → reflow loop's bookkeeping. One
/// instance per layout build; the engine calls [`Self::observe`] after
/// every pass and follows the verdict.
///
/// An object that will not come to rest is held in place. Two things show
/// it: it moved forward [`Self::DEFAULT_FORWARD_CAP`] times, or the whole
/// configuration has been seen before (an oscillation is no progress). Only
/// the FIRST object in document order that moved is held at a time: what
/// stands behind it moves because the text does, and finds its own place.
#[derive(Debug)]
pub struct WrapConvergence {
    pass: u32,
    max_passes: u32,
    forward_cap: u32,
    slab_h: f32,
    prev: HashMap<FloatKey, (usize, f32)>,
    forward_moves: HashMap<FloatKey, u32>,
    /// The highest place (page-relative y) an object has had on a page.
    highest: HashMap<(FloatKey, usize), f32>,
    /// Objects that stay at one y of one page, whatever their anchor does.
    held: BTreeMap<FloatKey, (usize, f32)>,
    frozen: BTreeSet<FloatKey>,
    /// Issue #185 — the paragraphs whose tables could not be held.
    in_flow: BTreeSet<u32>,
    /// Issue #983 — where the paragraphs beside a letter began in the last
    /// pass, and those with no room there once they are cut: whole they fit
    /// again, so they would come and go.
    beside: BTreeMap<u32, dropped_letter::Place>,
    moved_on: BTreeSet<u32>,
    watchdog: Watchdog,
}

impl WrapConvergence {
    /// Hard cap on layout passes (the baseline pass counts). The watchdog
    /// sees an A/B oscillation on its 3rd pass; a converging document needs
    /// 2–3, one with a held object about 5.
    pub const DEFAULT_MAX_PASSES: u32 = 8;
    /// Forward moves (down the flow, or onto a later page) an object may
    /// make before it is held.
    pub const DEFAULT_FORWARD_CAP: u32 = 3;

    pub fn new(slab_h: f32) -> Self {
        Self {
            pass: 0,
            max_passes: Self::DEFAULT_MAX_PASSES,
            forward_cap: Self::DEFAULT_FORWARD_CAP,
            slab_h,
            prev: HashMap::new(),
            forward_moves: HashMap::new(),
            highest: HashMap::new(),
            held: BTreeMap::new(),
            frozen: BTreeSet::new(),
            in_flow: BTreeSet::new(),
            beside: BTreeMap::new(),
            moved_on: BTreeSet::new(),
            watchdog: Watchdog::default(),
        }
    }

    pub fn with_limits(mut self, max_passes: u32, forward_cap: u32) -> Self {
        self.max_passes = max_passes.max(1);
        self.forward_cap = forward_cap.max(1);
        self
    }

    /// Test-only: turn every recovery into a hard failure.
    pub fn strict(mut self, on: bool) -> Self {
        self.watchdog = std::mem::take(&mut self.watchdog).strict(on);
        self
    }

    pub fn passes(&self) -> u32 {
        self.pass
    }

    pub fn frozen(&self) -> &BTreeSet<FloatKey> {
        &self.frozen
    }

    pub fn take_notes(&mut self) -> Vec<LayoutDegradation> {
        self.watchdog.take_notes()
    }

    /// Whether an object was held on any pass: where it stands on those pages
    /// is not where the flow put it.
    pub fn has_held(&self) -> bool {
        let mut notes = self.watchdog.notes().iter();
        notes.any(|n| n.reason == DegradeReason::WrapOscillation)
    }

    /// Put every held object back at its place. Its reference frame goes
    /// along, so the distance between the two stays what the document says
    /// and a later drag does not add the difference to it. An object whose
    /// anchor has left the page cannot be held: it is frozen.
    fn place_held(&mut self, pages: &mut [PageBox]) {
        if self.held.is_empty() {
            return;
        }
        let mut here: BTreeSet<FloatKey> = BTreeSet::new();
        for (pi, page) in pages.iter_mut().enumerate() {
            for fi in 0..page.floats.len() {
                let Some(key) = float_key(page, &page.floats[fi]) else {
                    continue;
                };
                if let Some(&(held_page, y)) = self.held.get(&key)
                    && held_page == pi
                {
                    let f = &mut page.floats[fi];
                    f.frame_origin.y += y - f.origin.y;
                    f.origin.y = y;
                    here.insert(key);
                }
            }
            for ti in 0..page.decor.beside.len() {
                let key = float_key(page, &page.decor.beside[ti].float);
                if let Some(key) = key
                    && let Some(&(held_page, y)) = self.held.get(&key)
                    && held_page == pi
                {
                    page.decor.beside[ti].float.origin.y = y;
                    here.insert(key);
                }
            }
            table_beside::stand_blocks(page);
        }
        let gone: Vec<(FloatKey, usize)> = self
            .held
            .iter()
            .filter(|(key, _)| !here.contains(key))
            .map(|(key, at)| (*key, at.0))
            .collect();
        for (key, page) in gone {
            self.held.remove(&key);
            /* A table in front of the text would hide it. */
            if table_beside::is_table(key.1) {
                self.in_flow.insert(key.0);
            } else {
                self.frozen.insert(key);
            }
            self.watchdog
                .note(DegradeReason::WrapObjectFrozen, page as u32);
        }
    }

    /// Hold `key` at the highest place it had on page `pi`, and look at the
    /// rest anew: what moved because of it is no sign of anything.
    fn hold(&mut self, key: FloatKey, pi: usize, pages: &mut [PageBox]) {
        let Some(&y) = self.highest.get(&(key, pi)) else {
            return;
        };
        self.held.insert(key, (pi, y));
        self.watchdog
            .note(DegradeReason::WrapOscillation, pi as u32);
        self.watchdog.begin_block();
        self.forward_moves.clear();
        self.place_held(pages);
    }

    /// [`derive_plan`] of these pages; one polygon report per page, not one
    /// per pass.
    fn plan_of(&mut self, pages: &[PageBox]) -> WrapPlan {
        let mut notes = Vec::new();
        let mut plan = derive_plan(pages, self.slab_h, &self.frozen, &mut notes);
        for n in notes {
            if !self.watchdog.notes().contains(&n) {
                self.watchdog.note(n.reason, n.page);
            }
        }
        let before = std::mem::replace(&mut self.beside, dropped_letter::beside(pages));
        for (id, place) in before {
            if !self.beside.contains_key(&id)
                && dropped_letter::begins(pages, id).is_some_and(|now| now != place)
            {
                self.moved_on.insert(id);
            }
        }
        for &id in &self.moved_on {
            plan.entry(id).or_default().push(WrapCutout::MOVES_ON);
        }
        for &id in &self.in_flow {
            plan.entry(id).or_default().push(WrapCutout::TABLES_IN_FLOW);
        }
        plan
    }

    /// Feed the pages of a pass laid out against `current`. Held objects are
    /// put in their place on them.
    pub fn observe(&mut self, pages: &mut [PageBox], current: &WrapPlan) -> WrapVerdict {
        self.pass += 1;
        self.place_held(pages);
        let mut positions = float_positions(pages);
        for &(key, pi, y) in &positions {
            let top = self.highest.entry((key, pi)).or_insert(y);
            *top = top.min(y);
        }

        /* Rule 1 — an object that keeps moving forward. */
        let mut pushing = None;
        for &(key, pi, y) in &positions {
            let Some(&(ppi, py)) = self.prev.get(&key) else {
                continue;
            };
            let forward = pi > ppi || (pi == ppi && y > py + EPS);
            if forward && !self.frozen.contains(&key) {
                let n = self.forward_moves.entry(key).or_insert(0);
                *n += 1;
                if *n >= self.forward_cap {
                    pushing = pushing.or(Some((key, pi)));
                }
            }
        }
        if let Some((key, pi)) = pushing {
            self.hold(key, pi, pages);
            positions = float_positions(pages);
        }

        /* Fixpoint test first — a converged pass must not be counted as
        churn. */
        let mut next = self.plan_of(pages);
        if plans_equal(&next, current) {
            self.prev = positions.into_iter().map(|(k, p, y)| (k, (p, y))).collect();
            return WrapVerdict::Converged;
        }

        /* Rule 2 — the same places seen again are an oscillation. */
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (key, pi, y) in &positions {
            key.hash(&mut h);
            pi.hash(&mut h);
            y.to_bits().hash(&mut h);
        }
        let fp = BlockFingerprint {
            units: h.finish(),
            is_table: false,
            fresh: true,
        };
        if !positions.is_empty() && self.watchdog.observe(fp) >= DegradeStage::DropOptional {
            let moved = positions.iter().find(|(key, pi, y)| {
                !self.frozen.contains(key)
                    && self
                        .prev
                        .get(key)
                        .is_none_or(|&(ppi, py)| ppi != *pi || !approx(py, *y))
            });
            if let Some(&(key, pi, _)) = moved {
                self.hold(key, pi, pages);
                positions = float_positions(pages);
                next = self.plan_of(pages);
            }
        }
        self.prev = positions.into_iter().map(|(k, p, y)| (k, (p, y))).collect();

        if self.pass >= self.max_passes {
            let page = pages.len().saturating_sub(1) as u32;
            self.watchdog.note(DegradeReason::WrapOscillation, page);
            return WrapVerdict::Capped;
        }
        WrapVerdict::Continue(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{FloatWrap, HeaderRole, LineBox, Size};
    use crate::page::Margins;
    use text_pipeline::{Alignment, ShapingDirection};

    fn cut(x0: f32, x1: f32, y0: f32, y1: f32) -> WrapCutout {
        WrapCutout { x0, x1, y0, y1 }
    }

    /// The tests of an object's outline let text into every strip.
    const NO_ROOM: f32 = 0.0;

    #[test]
    fn band_without_cutouts_is_one_full_segment() {
        let s = segments_for_band(0.0, 400.0, &[], 0.0, 16.0);
        assert_eq!(s, vec![LineSegment { x0: 0.0, x1: 400.0 }]);
        /* A cutout that misses the band changes nothing. */
        let s = segments_for_band(0.0, 400.0, &[cut(100.0, 200.0, 50.0, 90.0)], 0.0, 16.0);
        assert_eq!(s, vec![LineSegment { x0: 0.0, x1: 400.0 }]);
    }

    #[test]
    fn cutout_splits_band_into_left_and_right_ranges() {
        let s = segments_for_band(0.0, 400.0, &[cut(100.0, 200.0, 0.0, 40.0)], 10.0, 26.0);
        assert_eq!(
            s,
            vec![
                LineSegment { x0: 0.0, x1: 100.0 },
                LineSegment {
                    x0: 200.0,
                    x1: 400.0
                }
            ]
        );
        /* Overlapping cutouts merge; one flush with the left edge yields a
        single right-hand range. */
        let s = segments_for_band(
            0.0,
            400.0,
            &[cut(-20.0, 120.0, 0.0, 40.0), cut(100.0, 150.0, 0.0, 40.0)],
            0.0,
            16.0,
        );
        assert_eq!(
            s,
            vec![LineSegment {
                x0: 150.0,
                x1: 400.0
            }]
        );
    }

    #[test]
    fn full_width_cutout_blocks_the_band_and_reports_its_edge() {
        let c = [cut(f32::NEG_INFINITY, f32::INFINITY, 10.0, 60.0)];
        assert!(segments_for_band(0.0, 400.0, &c, 20.0, 36.0).is_empty());
        assert_eq!(next_band_edge(&c, 20.0, 36.0), Some(60.0));
        assert_eq!(next_band_edge(&c, 70.0, 86.0), None);
    }

    fn float_at(x: f32, y: f32, w: f32, h: f32, wrap: FloatWrap) -> FloatBox {
        FloatBox {
            origin: Point { x, y },
            size: Size {
                width: w,
                height: h,
            },
            framing: engine::ImageFraming::default(),
            rel_id: "r".into(),
            at: 1,
            anchor: FloatAnchorRef::Body {
                block: 0,
                cell: None,
            },
            z_order: 0,
            behind_doc: false,
            hidden: false,
            frame_origin: Point::default(),
            wrap,
            text_box: None,
            drawing: None,
        }
    }

    fn wrap(kind: WrapKind) -> FloatWrap {
        FloatWrap {
            kind,
            side: WrapSide::Both,
            dist_top: 2.0,
            dist_bottom: 3.0,
            dist_left: 4.0,
            dist_right: 5.0,
            polygon: None,
        }
    }

    #[test]
    fn square_cutout_is_the_box_plus_distances_in_paragraph_space() {
        let f = float_at(150.0, 220.0, 100.0, 50.0, wrap(WrapKind::Square));
        let mut fb = false;
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!(c, vec![cut(46.0, 155.0, 18.0, 73.0)]);
        assert!(!fb);
    }

    /// Issue #1283 — text goes beside an object where an inch is left for it:
    /// a narrower strip belongs to the object, on either side, and an object
    /// outside the column takes none of it.
    #[test]
    fn a_strip_narrower_than_an_inch_stays_empty() {
        let mut w = wrap(WrapKind::Square);
        (w.dist_left, w.dist_right) = (0.0, 0.0);
        let sides = |x: f32| {
            let f = float_at(x, 0.0, 100.0, 50.0, w.clone());
            let c = cutouts_for_float(&f, 0.0, 400.0, 0.0, 16.0, 72.0, &mut false);
            (c[0].x0, c[0].x1)
        };
        let (all_left, all_right) = (f32::NEG_INFINITY, f32::INFINITY);
        assert_eq!(sides(150.0), (150.0, 250.0));
        assert_eq!(sides(72.0), (72.0, 172.0));
        assert_eq!(sides(71.0), (all_left, 171.0));
        assert_eq!(sides(228.0), (228.0, 328.0));
        assert_eq!(sides(229.0), (229.0, all_right));
        assert_eq!(sides(-120.0), (-120.0, -20.0));
        assert_eq!(sides(410.0), (410.0, 510.0));
        /* No side has the room in a narrow column. */
        let f = float_at(60.0, 0.0, 40.0, 50.0, w);
        let c = cutouts_for_float(&f, 0.0, 150.0, 0.0, 16.0, 72.0, &mut false);
        assert_eq!((c[0].x0, c[0].x1), (all_left, all_right));
    }

    /// Issue #1430 — many objects at one height: a strip for each pair would
    /// be 500,000 for every paragraph.
    #[test]
    fn many_objects_at_one_height_close_some_strips() {
        let cuts: Vec<WrapCutout> = (0..1_000)
            .map(|i| {
                let x0 = if i % 2 == 0 { 100.0 } else { 150.0 };
                WrapCutout {
                    x0,
                    x1: x0 + 10.0,
                    y0: 0.0,
                    y1: 600.0,
                }
            })
            .collect();
        assert_eq!(strips_between(&cuts, 72.0).len(), MAX_STRIPS);
    }

    /// Issue #1430 — a drawing made of a hundred loose pieces further up on the
    /// page has more strips than a paragraph may close. The one between the two
    /// pictures beside the paragraph is closed all the same.
    #[test]
    fn objects_above_the_text_take_no_strip_from_it() {
        let piece = |i: usize| {
            let x0 = if i % 2 == 0 { 100.0 } else { 150.0 };
            cut(x0, x0 + 10.0, -300.0, -20.0)
        };
        let mut cuts: Vec<WrapCutout> = (0..100).map(piece).collect();
        cuts.push(cut(80.0, 180.0, 0.0, 40.0));
        cuts.push(cut(210.0, 300.0, 0.0, 40.0));
        let strips = strips_between(&cuts, 72.0);
        assert_eq!(strips, vec![cut(180.0, 210.0, 0.0, 40.0)]);
    }

    #[test]
    fn a_strip_between_two_objects_needs_the_inch_too() {
        let two = |gap: f32| {
            [
                cut(80.0, 180.0, 0.0, 40.0),
                cut(180.0 + gap, 300.0 + gap, 20.0, 90.0),
            ]
        };
        assert_eq!(
            strips_between(&two(30.0), 72.0),
            vec![cut(180.0, 210.0, 20.0, 40.0)]
        );
        assert!(strips_between(&two(80.0), 72.0).is_empty());
        assert!(strips_between(&two(-10.0), 72.0).is_empty());
        /* One below the other. */
        let apart = [cut(80.0, 180.0, 0.0, 40.0), cut(200.0, 300.0, 40.0, 90.0)];
        assert!(strips_between(&apart, 72.0).is_empty());
    }

    /// Issue #191 — text wraps around what a turned picture covers: a
    /// 100 x 50 frame on its side is 50 wide and 100 tall about the same
    /// centre (200, 245).
    #[test]
    fn a_turned_picture_cuts_its_bounding_box() {
        let mut f = float_at(150.0, 220.0, 100.0, 50.0, wrap(WrapKind::Square));
        f.framing.rotation = 90 * 60_000;
        let mut fb = false;
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!(c, vec![cut(71.0, 130.0, -7.0, 98.0)]);
        f.wrap.kind = WrapKind::TopAndBottom;
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!((c[0].y0, c[0].y1), (-7.0, 98.0));
        assert!(!fb);
    }

    /// Issue #191 — a wrap polygon is in the picture's own shape space and
    /// turns with it: the downward triangle of
    /// `tight_polygon_slices_per_band_following_the_shape` points LEFT after a
    /// quarter turn and UP after a half one (or a vertical mirror).
    #[test]
    fn a_turned_picture_turns_its_wrap_polygon() {
        let mut w = wrap(WrapKind::Tight);
        (w.dist_left, w.dist_right, w.dist_top, w.dist_bottom) = (0.0, 0.0, 0.0, 0.0);
        w.polygon = Some(vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 21600.0, y: 0.0 },
            Point {
                x: 10800.0,
                y: 21600.0,
            },
        ]);
        let slabs = |framing: engine::ImageFraming| {
            let mut f = float_at(100.0, 0.0, 100.0, 100.0, w.clone());
            f.framing = framing;
            let mut fb = false;
            let c = cutouts_for_float(&f, 0.0, 400.0, 0.0, 25.0, NO_ROOM, &mut fb);
            assert!(!fb);
            assert_eq!(c.len(), 4);
            c.iter()
                .map(|k| (k.x0.round(), k.x1.round()))
                .collect::<Vec<_>>()
        };
        let turned = |degrees: i32| engine::ImageFraming {
            rotation: degrees * 60_000,
            ..Default::default()
        };
        /* The base is the right edge, the tip the middle of the left one. */
        assert_eq!(
            slabs(turned(90)),
            [
                (150.0, 200.0),
                (100.0, 200.0),
                (100.0, 200.0),
                (150.0, 200.0)
            ]
        );
        let up = [
            (138.0, 163.0),
            (125.0, 175.0),
            (113.0, 188.0),
            (100.0, 200.0),
        ];
        assert_eq!(slabs(turned(180)), up);
        assert_eq!(
            slabs(engine::ImageFraming {
                flip_v: true,
                ..Default::default()
            }),
            up
        );
    }

    #[test]
    fn none_hidden_and_top_and_bottom_kinds() {
        let mut fb = false;
        let none = float_at(0.0, 0.0, 10.0, 10.0, wrap(WrapKind::None));
        assert!(cutouts_for_float(&none, 0.0, 400.0, 0.0, 16.0, NO_ROOM, &mut fb).is_empty());
        let mut hidden = float_at(0.0, 0.0, 10.0, 10.0, wrap(WrapKind::Square));
        hidden.hidden = true;
        assert!(cutouts_for_float(&hidden, 0.0, 400.0, 0.0, 16.0, NO_ROOM, &mut fb).is_empty());
        let tb = float_at(150.0, 220.0, 100.0, 50.0, wrap(WrapKind::TopAndBottom));
        let c = cutouts_for_float(&tb, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].x0, f32::NEG_INFINITY);
        assert_eq!(c[0].x1, f32::INFINITY);
        assert_eq!((c[0].y0, c[0].y1), (18.0, 73.0));
    }

    #[test]
    fn side_rules_block_one_side() {
        let mut fb = false;
        let mut w = wrap(WrapKind::Square);
        w.side = WrapSide::Left;
        let f = float_at(150.0, 220.0, 100.0, 50.0, w.clone());
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!((c[0].x0, c[0].x1), (46.0, f32::INFINITY));
        w.side = WrapSide::Right;
        let f = float_at(150.0, 220.0, 100.0, 50.0, w.clone());
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!((c[0].x0, c[0].x1), (f32::NEG_INFINITY, 155.0));
        /* Largest: the object sits near the left edge → the right side
        is larger → the left sliver is blocked. */
        w.side = WrapSide::Largest;
        let f = float_at(150.0, 220.0, 100.0, 50.0, w);
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert_eq!((c[0].x0, c[0].x1), (f32::NEG_INFINITY, 155.0));
    }

    #[test]
    fn tight_without_polygon_falls_back_to_square_and_reports() {
        let mut fb = false;
        let f = float_at(150.0, 220.0, 100.0, 50.0, wrap(WrapKind::Tight));
        let c = cutouts_for_float(&f, 100.0, 400.0, 200.0, 16.0, NO_ROOM, &mut fb);
        assert!(fb, "missing polygon is reported");
        assert_eq!(c, vec![cut(46.0, 155.0, 18.0, 73.0)]);
    }

    #[test]
    fn tight_polygon_slices_per_band_following_the_shape() {
        /* A downward-pointing triangle: full width at the top, a point at
        the bottom centre. Lower slabs must be narrower than upper ones. */
        let mut w = wrap(WrapKind::Tight);
        w.dist_left = 0.0;
        w.dist_right = 0.0;
        w.dist_top = 0.0;
        w.dist_bottom = 0.0;
        w.polygon = Some(vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 21600.0, y: 0.0 },
            Point {
                x: 10800.0,
                y: 21600.0,
            },
        ]);
        let f = float_at(100.0, 0.0, 100.0, 100.0, w);
        let mut fb = false;
        let c = cutouts_for_float(&f, 0.0, 400.0, 0.0, 25.0, NO_ROOM, &mut fb);
        assert!(!fb);
        assert_eq!(c.len(), 4, "100 px object / 25 px slabs");
        let widths: Vec<f32> = c.iter().map(|k| k.x1 - k.x0).collect();
        assert!((widths[0] - 100.0).abs() < 0.01, "top slab spans the base");
        assert!(widths[0] > widths[1] && widths[1] > widths[2] && widths[2] > widths[3]);
        assert!((widths[3] - 25.0).abs() < 0.01, "bottom slab is the tip");
        /* Every slab stays centred on the apex. */
        for k in &c {
            assert!(((k.x0 + k.x1) / 2.0 - 150.0).abs() < 0.01);
        }
    }

    /* ---- plan derivation + convergence ---- */

    fn para(id: u32, y: f32, h: f32, lines: usize) -> LayoutBlock {
        LayoutBlock::Paragraph(ParagraphBox {
            origin: Point { x: 0.0, y },
            size: Size {
                width: 400.0,
                height: h,
            },
            lines: (0..lines)
                .map(|i| LineBox {
                    origin: Point {
                        x: 0.0,
                        y: i as f32 * 16.0,
                    },
                    baseline: 12.0,
                    height: 16.0,
                    spare: 0.0,
                    width: 400.0,
                    runs: Default::default(),
                    alignment: Alignment::Start,
                    source_start: 0,
                    segments: Vec::new(),
                    segment: 0,
                    hyphen: crate::boxes::LineHyphen::None,
                })
                .collect(),
            direction: ShapingDirection::Ltr,
            marker: None,
            source_paragraph_id: id,
            fields: Vec::new(),
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: crate::boxes::ParaFlow::default(),
            review_mark: None,
            source: None,
        })
    }

    fn page(blocks: Vec<LayoutBlock>, floats: Vec<FloatBox>) -> PageBox {
        PageBox {
            size: Size {
                width: 600.0,
                height: 800.0,
            },
            margins: Margins::uniform(50.0),
            scale: 1.0,
            blocks,
            header: None,
            footer: None,
            header_offset: 20.0,
            footer_offset: 20.0,
            footnotes: crate::NoteBand::default(),
            endnotes: crate::NoteBand::default(),
            hf_role: HeaderRole::Default,
            page_number: 1,
            floats,
            decor: Default::default(),
        }
    }

    #[test]
    fn plan_registers_page_floats_against_every_body_paragraph() {
        let mut w = wrap(WrapKind::Square);
        w.dist_left = 0.0;
        w.dist_right = 0.0;
        w.dist_top = 0.0;
        w.dist_bottom = 0.0;
        /* Float anchored in paragraph 1 (block 1), page-relative
        (200, 130) 80×40; paragraph 0 at content y 0 (page 50), paragraph
        1 at content y 64 (page 114). */
        let mut f = float_at(200.0, 130.0, 80.0, 40.0, w);
        f.anchor = FloatAnchorRef::Body {
            block: 1,
            cell: None,
        };
        let pages = vec![page(
            vec![para(7, 0.0, 64.0, 4), para(9, 64.0, 64.0, 4)],
            vec![f],
        )];
        let mut notes = Vec::new();
        let plan = derive_plan(&pages, 16.0, &BTreeSet::new(), &mut notes);
        assert!(notes.is_empty());
        assert_eq!(plan.len(), 2, "both paragraphs see the float");
        /* Paragraph 7: x from 200 − 50 = 150 to 230; y from 130 − 50 = 80
        to 120 (below its own 64 px — harmless, the composer ignores it). */
        assert_eq!(plan[&7], vec![cut(150.0, 230.0, 80.0, 120.0)]);
        /* Paragraph 9: y from 130 − 114 = 16 to 56. */
        assert_eq!(plan[&9], vec![cut(150.0, 230.0, 16.0, 56.0)]);
        /* Frozen float registers nothing. */
        let frozen: BTreeSet<FloatKey> = [(9u32, 1u32)].into_iter().collect();
        let plan = derive_plan(&pages, 16.0, &frozen, &mut notes);
        assert!(plan.is_empty());
    }

    /// Issue #648 — the lines are composed without the borders' room, so
    /// the plan is relative to the text: the same float cuts a bordered
    /// paragraph `space + width` higher in ITS space than a bare one.
    #[test]
    fn a_bordered_paragraphs_cutouts_are_relative_to_its_text() {
        let mut w = wrap(WrapKind::Square);
        (w.dist_left, w.dist_right, w.dist_top, w.dist_bottom) = (0.0, 0.0, 0.0, 0.0);
        let mut f = float_at(200.0, 90.0, 80.0, 40.0, w);
        f.anchor = FloatAnchorRef::Body {
            block: 0,
            cell: None,
        };
        let mut block = para(5, 0.0, 64.0, 4);
        if let LayoutBlock::Paragraph(p) = &mut block {
            let edge = Some(engine::BorderStroke {
                style: engine::BorderStyle::Single,
                size_eighth_pt: 16,
                space_pt: Some(8),
                ..Default::default()
            });
            let strokes = engine::CellBorders {
                top: edge,
                ..Default::default()
            };
            p.set_borders(crate::ParagraphBorders::new(&strokes, [0.0; 2], 1.0));
        }
        let mut notes = Vec::new();
        let plan = derive_plan(
            &[page(vec![block], vec![f])],
            16.0,
            &BTreeSet::new(),
            &mut notes,
        );
        /* Page y 90 - margin 50 - 10 of border = 30. */
        assert_eq!(plan[&5], vec![cut(150.0, 230.0, 30.0, 70.0)]);
    }

    #[test]
    fn split_paragraph_tail_offsets_and_clips_its_cutouts() {
        let mut w = wrap(WrapKind::Square);
        w.dist_left = 0.0;
        w.dist_right = 0.0;
        w.dist_top = 0.0;
        w.dist_bottom = 0.0;
        /* Paragraph 3: head (3 lines, 48 px) at the bottom of page 0, tail
        (2 lines, 32 px) at the top of page 1. A float on page 1 at
        page-relative y 60 (content y 10) cuts the tail: in
        whole-paragraph space that is 48 + 10 = 58. A float on page 0
        extending below the head's bottom is clipped to the head. */
        let mut f1 = float_at(200.0, 60.0, 80.0, 40.0, w.clone());
        f1.anchor = FloatAnchorRef::Body {
            block: 0,
            cell: None,
        };
        let f0 = float_at(200.0, 50.0 + 700.0 + 40.0, 80.0, 40.0, w);
        let pages = vec![
            page(vec![para(3, 700.0, 48.0, 3)], vec![f0]),
            page(vec![para(3, 0.0, 32.0, 2)], vec![f1]),
        ];
        let mut notes = Vec::new();
        let plan = derive_plan(&pages, 16.0, &BTreeSet::new(), &mut notes);
        let cuts = &plan[&3];
        assert_eq!(cuts.len(), 2);
        /* Page-0 float: y 40..80 in head space, clipped at the head's
        bottom (48). */
        assert_eq!(cuts[0], cut(150.0, 230.0, 40.0, 48.0));
        /* Page-1 float: 58..98 in whole-paragraph space, floor at the
        tail's top (48) — already above it. */
        assert_eq!(cuts[1], cut(150.0, 230.0, 58.0, 98.0));
    }

    #[test]
    fn convergence_stops_when_the_plan_reproduces_itself() {
        let mut f = float_at(200.0, 130.0, 80.0, 40.0, wrap(WrapKind::Square));
        f.anchor = FloatAnchorRef::Body {
            block: 0,
            cell: None,
        };
        let mut pages = vec![page(vec![para(1, 0.0, 64.0, 4)], vec![f])];
        let mut conv = WrapConvergence::new(16.0).strict(true);
        let plan0 = WrapPlan::new();
        let v = conv.observe(&mut pages, &plan0);
        let WrapVerdict::Continue(plan1) = v else {
            panic!("first pass must ask for a wrapped pass: {v:?}");
        };
        assert_eq!(plan1.len(), 1);
        /* Same pages again (the float did not move): fixpoint. */
        assert_eq!(conv.observe(&mut pages, &plan1), WrapVerdict::Converged);
        assert_eq!(conv.passes(), 2);
        assert!(conv.take_notes().is_empty());
    }

    /// Drive the loop over pages that alternate whatever the plan says.
    fn alternate(
        a: &[PageBox],
        b: &[PageBox],
    ) -> (Vec<PageBox>, WrapPlan, WrapConvergence, WrapVerdict) {
        let mut conv = WrapConvergence::new(16.0);
        let mut plan = WrapPlan::new();
        loop {
            let mut pages = if conv.passes().is_multiple_of(2) {
                a
            } else {
                b
            }
            .to_vec();
            match conv.observe(&mut pages, &plan) {
                WrapVerdict::Continue(next) => plan = next,
                end => return (pages, plan, conv, end),
            }
            assert!(conv.passes() <= 20, "must terminate");
        }
    }

    fn page_with_float_at(y: f32) -> PageBox {
        let mut f = float_at(200.0, y, 80.0, 40.0, wrap(WrapKind::Square));
        f.frame_origin.y = y - 10.0;
        f.anchor = FloatAnchorRef::Body {
            block: 0,
            cell: None,
        };
        page(vec![para(1, 0.0, 64.0, 4)], vec![f])
    }

    /// The oscillation the issue names: an object that pushes its own
    /// anchor forward and follows it. It is held at the higher of its two
    /// places, text keeps clear of it there, and its reference frame moves
    /// with it.
    #[test]
    fn an_oscillating_float_is_held_at_its_highest_place() {
        let (a, b) = ([page_with_float_at(130.0)], [page_with_float_at(146.0)]);
        for (a, b) in [(&a, &b), (&b, &a)] {
            let (pages, plan, mut conv, end) = alternate(a, b);
            assert_eq!(end, WrapVerdict::Converged);
            assert!(conv.passes() <= 4, "{} passes", conv.passes());
            assert!(conv.frozen().is_empty(), "nothing lost its wrap");
            let f = &pages[0].floats[0];
            assert_eq!((f.origin.y, f.frame_origin.y), (130.0, 120.0));
            /* 130 - 50 (margin) - 2 .. + 40 + 3. */
            assert_eq!(plan[&1], vec![cut(146.0, 235.0, 78.0, 123.0)]);
            let reasons: Vec<_> = conv.take_notes().iter().map(|n| n.reason).collect();
            assert_eq!(reasons, [DegradeReason::WrapOscillation]);
        }
    }

    /// An object cannot be held on a page its anchor leaves: it loses its
    /// wrap, once, and is reported.
    #[test]
    fn an_oscillation_between_two_pages_freezes_the_object() {
        let empty = page(vec![para(2, 0.0, 64.0, 4)], vec![]);
        let a = [page_with_float_at(130.0), empty.clone()];
        let b = [empty, page_with_float_at(60.0)];
        let (_, plan, mut conv, end) = alternate(&a, &b);
        assert_eq!(end, WrapVerdict::Converged);
        assert!(conv.passes() <= WrapConvergence::DEFAULT_MAX_PASSES);
        assert_eq!(conv.frozen().len(), 1);
        assert!(plan.is_empty(), "a frozen object registers nothing");
        assert!(
            conv.take_notes()
                .iter()
                .any(|n| n.reason == DegradeReason::WrapObjectFrozen)
        );
    }

    /// Two objects that swing together: only the first is held, the second
    /// moves because the text does.
    #[test]
    fn what_stands_behind_a_held_object_is_not_held() {
        let two = |y: f32| {
            let mut p = page_with_float_at(y);
            p.blocks.push(para(2, 300.0 + y, 64.0, 4));
            let mut f = float_at(200.0, 300.0 + y, 80.0, 40.0, wrap(WrapKind::Square));
            f.anchor = FloatAnchorRef::Body {
                block: 1,
                cell: None,
            };
            p.floats.push(f);
            [p]
        };
        let (a, b) = (two(130.0), two(146.0));
        let mut conv = WrapConvergence::new(16.0);
        let mut plan = WrapPlan::new();
        for pages in [&a, &b, &a, &b, &b] {
            let mut pages = pages.to_vec();
            match conv.observe(&mut pages, &plan) {
                WrapVerdict::Continue(next) => plan = next,
                end => {
                    assert_eq!(end, WrapVerdict::Converged);
                    let at: Vec<f32> = pages[0].floats.iter().map(|f| f.origin.y).collect();
                    assert_eq!(at, [130.0, 446.0], "the second stays with its text");
                    assert_eq!(conv.take_notes().len(), 1);
                    return;
                }
            }
        }
        panic!("the loop must converge");
    }

    /// An object that moves on and on without ever repeating a place is held
    /// after a few steps, where it began.
    #[test]
    fn a_float_that_keeps_moving_on_is_held_where_it_began() {
        let mut conv = WrapConvergence::new(16.0);
        let mut plan = WrapPlan::new();
        for i in 0..10 {
            let mut pages = [page_with_float_at(130.0 + 16.0 * i as f32)];
            match conv.observe(&mut pages, &plan) {
                WrapVerdict::Continue(next) => plan = next,
                end => {
                    assert_eq!(end, WrapVerdict::Converged);
                    assert_eq!(pages[0].floats[0].origin.y, 130.0);
                    return;
                }
            }
        }
        panic!("the loop must converge");
    }

    #[test]
    fn pass_cap_is_the_last_backstop() {
        /* Positions that never repeat and never move forward: a float
        drifting UP each pass defeats both the forward cap and the
        churn fingerprint, so the hard cap must end it. */
        let mut conv = WrapConvergence::new(16.0).with_limits(3, 2);
        let mut plan = WrapPlan::new();
        let mut y = 300.0;
        let mut verdicts = Vec::new();
        for _ in 0..3 {
            let mut f = float_at(200.0, y, 80.0, 40.0, wrap(WrapKind::Square));
            f.anchor = FloatAnchorRef::Body {
                block: 0,
                cell: None,
            };
            let mut pages = vec![page(vec![para(1, 0.0, 64.0, 4)], vec![f])];
            let v = conv.observe(&mut pages, &plan);
            if let WrapVerdict::Continue(n) = &v {
                plan = n.clone();
            }
            verdicts.push(v);
            y -= 16.0;
        }
        assert_eq!(verdicts.last(), Some(&WrapVerdict::Capped));
        assert!(
            conv.take_notes()
                .iter()
                .any(|n| n.reason == DegradeReason::WrapOscillation)
        );
    }

    #[test]
    fn float_key_resolves_body_cell_and_band_anchors() {
        let mut f = float_at(0.0, 0.0, 1.0, 1.0, wrap(WrapKind::Square));
        let pg = page(vec![para(42, 0.0, 16.0, 1)], vec![]);
        assert_eq!(float_key(&pg, &f), Some((42, 1)));
        f.anchor = FloatAnchorRef::Header {
            block: 0,
            cell: None,
        };
        assert_eq!(float_key(&pg, &f), Some((HEADER_ANCHOR_ID, 1)));
        f.anchor = FloatAnchorRef::Footer {
            block: 0,
            cell: None,
        };
        assert_eq!(float_key(&pg, &f), Some((FOOTER_ANCHOR_ID, 1)));
        f.anchor = FloatAnchorRef::Body {
            block: 5,
            cell: None,
        };
        assert_eq!(float_key(&pg, &f), None, "dangling block index");
    }
}
