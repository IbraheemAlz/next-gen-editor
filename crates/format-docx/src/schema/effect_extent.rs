//! Issues #945 / #1276 - the room an object needs beyond its extent.
//!
//! `<wp:effectExtent>` (ECMA-376 20.4.2.6) says for each edge of a drawing what
//! it takes past its extent: a border, a shadow, a turned corner. The line an
//! object stands in and the text beside a floating one keep that clear. Word
//! takes the four numbers as they stand, for pictures and shapes alike, and
//! works none of them out: a border the file gives no room reaches over its
//! neighbours, and room that nothing fills stays empty (measured in Word for
//! the web, #945). So the layout asks the source too ([`effect_extent`]).
//!
//! An object the user turned or resized says what it will say once it is
//! saved: the writer ([`super::drawing_patch`]) and the page exchange the
//! turn's share by one rule ([`exchanged`]).

use engine::{ImageFraming, InlineKind, InlineObject};

use super::drawing_patch::{framing_of, taken};
use super::drawing_places::{attr, with_attr};
use super::measure::{EMU_COORD, EMU_EXTENT, Measure, MeasureSpec, angle_of, emu};

/// The edges in the order Word writes them: left, top, right, bottom.
pub(super) const EDGES: [&str; 4] = ["l", "t", "r", "b"];

/// What markup says of the four edges, in EMU; `None` where it says nothing.
pub(super) type Edges = [Option<i64>; 4];

/// How an object stands: its size, and how far it is turned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stand {
    pub size: (i64, i64),
    pub rotation: i32,
}

impl Stand {
    fn turn(self) -> ImageFraming {
        ImageFraming {
            rotation: self.rotation,
            ..Default::default()
        }
    }

    /// What the turned object reaches past its box: `(left = right, top =
    /// bottom)`, as Word writes it.
    pub fn share(self) -> (i64, i64) {
        self.turn().effect_extent_emu(self.size.0, self.size.1)
    }

    /// The same past the extent as the file spells it, also of an object that
    /// lies on its side ([`ImageFraming::upright_effect_extent_emu`]).
    fn upright_share(self) -> (i64, i64) {
        self.turn()
            .upright_effect_extent_emu(self.size.0, self.size.1)
    }

    /// [`Self::share`] of a shape with an outline `line` EMU wide around it.
    fn outlined_share(self, line: i64) -> (i64, i64) {
        let reach = 2 * outline_reach(line);
        let (turn, (w, h)) = (self.turn(), self.size);
        let ink = turn.bounds_emu(w.saturating_add(reach), h.saturating_add(reach));
        let boxed = turn.line_box(w, h);
        let past = |ink: i64, boxed: i64| (ink.saturating_sub(boxed) / 2).max(0);
        (past(ink.0, boxed.0), past(ink.1, boxed.1))
    }
}

/// Issue #1447 - what the outline of a shape asks for past its extent. Half of
/// it lies there, but Word wrote less: 1.5 pt for a line of 3.5 pt, 2.5 pt for
/// one of 6 pt. A GUESS that fits these two files, all that was measured: steps
/// of half a point, one less than would hold it, so nothing for a 1 pt line.
fn outline_reach(line: i64) -> i64 {
    const STEP: i64 = 6_350;
    let steps = (line.max(0) / 2 + STEP - 1) / STEP;
    (steps - 1).max(0) * STEP
}

/// The `<w:drawing>` of a shape whose outline was `was` EMU wide and is `now`
/// wide (0 = none), with the outline's share exchanged: what the file asks for
/// beyond it (a shadow) stays. `None` when nothing changes.
pub(crate) fn with_outline(drawing: &str, was: i64, now: i64) -> Option<String> {
    if !drawing.starts_with("<w:drawing") {
        return None;
    }
    let (stand, edges) = said(drawing.as_bytes())?;
    let (before, after) = (stand.outlined_share(was), stand.outlined_share(now));
    if before == after {
        return None;
    }
    let four = |(h, v): (i64, i64)| [h, v, h, v];
    let (before, after) = (four(before), four(after));
    let says: [i64; 4] = core::array::from_fn(|edge| {
        let rest = edges[edge].unwrap_or(0).saturating_sub(before[edge]);
        rest.max(0).saturating_add(after[edge])
    });
    let head = drawing.split("<a:graphicData").next()?;
    let head = head.split("<wp:wrap").next()?;
    let mut out = drawing.to_string();
    if let Some(tag) = tag_of(head, "<wp:effectExtent") {
        let new = EDGES
            .iter()
            .zip(says)
            .fold(tag.to_string(), |tag, (edge, v)| {
                with_attr(&tag, edge, &v.to_string())
            });
        let at = head.find(tag)?;
        out.replace_range(at..at + tag.len(), &new);
        return Some(out);
    }
    if says == [0; 4] {
        return None;
    }
    /* Optional, right behind the extent. */
    let extent = tag_of(head, "<wp:extent")?;
    let mut at = head.find(extent)? + extent.len();
    if !extent.ends_with("/>") {
        const CLOSE: &str = "</wp:extent>";
        at += head.get(at..)?.find(CLOSE)? + CLOSE.len();
    }
    let [l, t, r, b] = says;
    out.insert_str(
        at,
        &format!("<wp:effectExtent l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>"),
    );
    Some(out)
}

/// Word's files are a line's width (1.5 pt) short of the turn's share here and
/// there.
const SLACK: i64 = 19_050;

/// Whether `said` counts the share of an object on its side from the extent as
/// the file spells it: a picture 2 in wide and 1 in high then says half an inch
/// above and below, where Word says nothing. This editor wrote such files until
/// issue #1276.
fn counts_from_the_extent(said: &Edges, stand: Stand) -> bool {
    let (upright, share) = (stand.upright_share(), stand.share());
    [(0, upright.0, share.0), (1, upright.1, share.1)]
        .into_iter()
        .any(|(edge, upright, share)| {
            upright - share > 2 * SLACK
                && [said[edge], said[edge + 2]]
                    .iter()
                    .all(|v| v.unwrap_or(0) >= upright - SLACK)
        })
}

/// What the edges say of an object that stood like `was` and stands like `now`:
/// the turn's share is exchanged, what an effect (a shadow) adds on top stays.
/// While the angle stays, an edge a producer left at 0 although the turned
/// object reaches past it stays 0, and the share is counted as it was.
pub(super) fn exchanged(said: Edges, was: Stand, now: Stand) -> Edges {
    let turned = was.rotation != now.rotation;
    let (before, after) = match counts_from_the_extent(&said, was) {
        true if turned => (was.upright_share(), now.share()),
        true => (was.upright_share(), now.upright_share()),
        false => (was.share(), now.share()),
    };
    if before == after {
        return said;
    }
    let four = |(h, v): (i64, i64)| [h, v, h, v];
    let (before, after) = (four(before), four(after));
    core::array::from_fn(|edge| {
        let (before, after) = (before[edge], after[edge]);
        let rest = match said[edge] {
            Some(0) | None if !turned && before > 0 => return said[edge],
            /* A new turn starts from what the old one did not account for. */
            Some(v) if turned => v.saturating_sub(before).max(0),
            Some(v) => v.saturating_sub(before),
            None if turned => 0,
            None => return None,
        };
        Some(rest.saturating_add(after).max(0))
    })
}

/// A length of a tag, bounded like every drawing measure.
fn length(tag: &str, name: &str, spec: MeasureSpec) -> Option<i64> {
    match emu(attr(tag, name)?, spec) {
        Measure::Ok(v) | Measure::Clamped(v) => Some(v.round() as i64),
        Measure::Invalid => None,
    }
}

/// The four edges a `<wp:effectExtent>` tag names.
pub(super) fn edges_of(tag: &str) -> Edges {
    EDGES.map(|edge| length(tag, edge, EMU_COORD))
}

/// The first `name` tag of `text` and what stands behind it; none of an element
/// whose name goes on.
fn split_tag<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    text.match_indices(name).find_map(|(at, _)| {
        let from = &text[at..];
        let ends = from[name.len()..].starts_with(|c: char| c.is_whitespace() || "/>".contains(c));
        let end = from.find('>').filter(|_| ends)?;
        Some(from.split_at(end + 1))
    })
}

fn tag_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    split_tag(text, name).map(|(tag, _)| tag)
}

/// How far the object in a `<a:graphicData>` (its bytes from there on) is
/// turned: the transform in its own properties, not one of a member.
fn rotation_of(graphic: &str) -> i32 {
    let object = graphic.split_once('>').map_or("", |(_, x)| x.trim_start());
    let own = [
        ("<pic:pic", "<pic:spPr"),
        ("<wps:wsp", "<wps:spPr"),
        ("<wpg:wgp", "<wpg:grpSpPr"),
    ];
    let transform = own
        .iter()
        .find(|(name, _)| object.starts_with(name))
        .and_then(|(_, properties)| {
            let (tag, inside) = split_tag(object, properties)?;
            let first = inside.trim_start();
            let open = !tag.ends_with("/>") && first.starts_with("<a:xfrm");
            open.then(|| tag_of(first, "<a:xfrm")).flatten()
        });
    transform
        .and_then(|tag| attr(tag, "rot"))
        .map_or(0, angle_of)
}

/// How the markup of a `<w:drawing>` says its object stands, and its edges.
/// Read from the few tags that say it: a line asks for every object on it.
pub(super) fn said(drawing: &[u8]) -> Option<(Stand, Edges)> {
    let text = core::str::from_utf8(drawing).ok()?;
    let (head, graphic) = text.split_once("<a:graphicData").unwrap_or((text, ""));
    /* A wrap element may have edges of its own, which are the wrap's. */
    let head = head.split("<wp:wrap").next().unwrap_or(head);
    let extent = tag_of(head, "<wp:extent");
    let side = |name| extent.and_then(|tag| length(tag, name, EMU_EXTENT));
    let stand = Stand {
        size: (side("cx").unwrap_or(0), side("cy").unwrap_or(0)),
        rotation: rotation_of(graphic),
    };
    let edges = tag_of(head, "<wp:effectExtent").map_or([None; 4], edges_of);
    Some((stand, edges))
}

/// Issue #1276 - the room `obj` takes past its extent on the left, at the top,
/// on the right and at the bottom, in EMU: what a file saved now says of it.
/// VML has no word on it; a turned VML picture has what its corners need.
pub fn effect_extent(obj: &InlineObject) -> [i64; 4] {
    let (size, src) = match &obj.kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } => ((*width_emu, *height_emu), obj.source_xml.as_deref()),
        InlineKind::TextBox {
            width_emu,
            height_emu,
            story,
        } => (
            (*width_emu, *height_emu),
            story.source_xml.as_deref().map(str::as_bytes),
        ),
        _ => return [0; 4],
    };
    let turn = framing_of(obj).map(|f| f.rotation);
    let stand = |unsaid: i32| Stand {
        size,
        rotation: turn.unwrap_or(unsaid),
    };
    let says = match src {
        None => own_share(stand(0)),
        Some(src) => {
            let bytes = taken(src).and_then(|at| src.get(at)).unwrap_or_default();
            match bytes.starts_with(b"<w:drawing").then(|| said(bytes)) {
                Some(Some((was, edges))) => exchanged(edges, was, stand(was.rotation)),
                _ if obj.drawing.is_none() => own_share(stand(0)),
                _ => [None; 4],
            }
        }
    };
    says.map(|edge| edge.unwrap_or(0).clamp(0, engine::MAX_DRAWING_EMU))
}

/// The edges of an object nothing but its turn needs room for.
fn own_share(stand: Stand) -> Edges {
    let (h, v) = stand.share();
    [h, v, h, v].map(Some)
}
