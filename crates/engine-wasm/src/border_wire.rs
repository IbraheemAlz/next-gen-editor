//! Issues #657 / #824 — a border between the wire and the model, both ways.
//!
//! Every line style of `ST_Border` has a name on the wire, so an edge the
//! document draws is never reported as "no line". What has none is a picture
//! border ([`BridgeBorderStyle::Art`]): it can be read, not asked for, and a
//! command that names it leaves that edge as it is.

use bridge::{BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders};
use engine::{
    BorderEdges, BorderLine, BorderStroke, BorderStyle, BordersApart, BordersPatch, CellBorders,
    MAX_BORDER_SPACE_PT,
};
use serde::Deserialize;
use serde::de::{IntoDeserializer, value::Error};

/// The model's style for one of the wire. A variant's name is the token of
/// the file but for its first letter: there is no second table to keep.
pub(crate) fn style_to_engine(style: BridgeBorderStyle) -> BorderStyle {
    let mut token = format!("{style:?}");
    if let Some(first) = token.get_mut(..1) {
        first.make_ascii_lowercase();
    }
    BorderStyle::from_token(&token)
}

fn style_to_bridge(style: &BorderStyle) -> BridgeBorderStyle {
    if style.line() == BorderLine::Art {
        return BridgeBorderStyle::Art;
    }
    let mut name = style.token().to_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let name = IntoDeserializer::<Error>::into_deserializer(name.as_str());
    BridgeBorderStyle::deserialize(name).unwrap_or(BridgeBorderStyle::Art)
}

pub(crate) fn stroke_to_engine(s: BridgeBorderStroke) -> BorderStroke {
    BorderStroke {
        style: style_to_engine(s.style),
        size_eighth_pt: s.size_eighth_pt,
        color: s.color.map(|c| [c.r, c.g, c.b, c.a]),
        space_pt: s.space_pt,
        shadow: s.shadow == Some(true),
        ..BorderStroke::default()
    }
}

/// Issue #1170 — the edges of `b` that say whether they have a shadow.
pub(crate) fn said_shadows(b: &BridgeCellBorders) -> BorderEdges {
    let said = |s: &Option<BridgeBorderStroke>| s.as_ref().is_some_and(|s| s.shadow.is_some());
    BorderEdges {
        top: said(&b.top),
        left: said(&b.left),
        bottom: said(&b.bottom),
        right: said(&b.right),
        between: said(&b.between),
    }
}

/// What a border command asks for and the edges it is about: the ones it
/// names, else the four sides and the line between two paragraphs when there
/// is one.
pub(crate) fn borders_to_engine(
    b: BridgeCellBorders,
    edges: Option<bridge::BorderEdges>,
) -> (CellBorders, BorderEdges) {
    let named = edges.map_or(
        BorderEdges {
            between: b.between.is_some(),
            ..BorderEdges::SIDES
        },
        |e| BorderEdges {
            top: e.top,
            left: e.left,
            bottom: e.bottom,
            right: e.right,
            between: e.between,
        },
    );
    let asked = |named: bool, s: &Option<BridgeBorderStroke>| {
        named && s.as_ref().is_none_or(|s| s.style != BridgeBorderStyle::Art)
    };
    let edges = BorderEdges {
        top: asked(named.top, &b.top),
        left: asked(named.left, &b.left),
        bottom: asked(named.bottom, &b.bottom),
        right: asked(named.right, &b.right),
        between: asked(named.between, &b.between),
    };
    let inside_h = b.between.clone().map(stroke_to_engine);
    let across = lines_to_engine(b.clone());
    let borders = CellBorders {
        top: b.top.map(stroke_to_engine),
        left: b.left.map(stroke_to_engine),
        bottom: b.bottom.map(stroke_to_engine),
        right: b.right.map(stroke_to_engine),
        inside_h,
        ..across
    };
    (borders, edges)
}

/// Issue #1375 — the lines a style's paragraphs are to have.
pub(crate) fn style_borders(patch: bridge::ParagraphBordersPatch) -> BordersPatch {
    let shadows = said_shadows(&patch.lines);
    let (lines, edges) = borders_to_engine(patch.lines, Some(patch.edges));
    BordersPatch {
        lines,
        edges,
        shadows,
    }
}

/// Issue #1067 — the lines a change of several cells names. One without a
/// value stays as every cell has it, and so does one of a style that cannot be
/// asked for; one of style `None` is taken away.
pub(crate) fn lines_to_engine(b: BridgeCellBorders) -> CellBorders {
    let line = |s: Option<BridgeBorderStroke>| {
        s.filter(|s| s.style != BridgeBorderStyle::Art)
            .map(stroke_to_engine)
    };
    CellBorders {
        top: line(b.top),
        left: line(b.left),
        bottom: line(b.bottom),
        right: line(b.right),
        tl2br: line(b.tl2br),
        tr2bl: line(b.tr2bl),
        ..CellBorders::default()
    }
}

/// The lines several cells share, the other way round: no value where they
/// differ, or where a picture border stands, which a tool can only leave
/// alone.
pub(crate) fn shared_lines_to_bridge(b: &CellBorders) -> BridgeCellBorders {
    let line = |e: &Option<BorderStroke>| {
        let s = e.as_ref()?;
        let style = style_to_bridge(&s.style);
        (style != BridgeBorderStyle::Art).then(|| BridgeBorderStroke {
            style,
            size_eighth_pt: s.size_eighth_pt,
            color: s.color.map(crate::rgba_to_bridge_color),
            space_pt: None,
            shadow: None,
        })
    };
    BridgeCellBorders {
        top: line(&b.top),
        left: line(&b.left),
        bottom: line(&b.bottom),
        right: line(&b.right),
        tl2br: line(&b.tl2br),
        tr2bl: line(&b.tr2bl),
        between: None,
    }
}

/// An edge as a border tool shows it: an explicit `none` (a removal) is no
/// line.
pub(crate) fn painted_stroke(edge: &Option<BorderStroke>) -> Option<BridgeBorderStroke> {
    let s = edge.as_ref().filter(|s| s.style != BorderStyle::None)?;
    Some(BridgeBorderStroke {
        style: style_to_bridge(&s.style),
        size_eighth_pt: s.size_eighth_pt,
        color: s.color.map(crate::rgba_to_bridge_color),
        space_pt: None,
        shadow: None,
    })
}

/// Issue #1170 — [`painted_stroke`] of a paragraph's or a page's box, which
/// can have a shadow; nothing is said of a 3-D line.
pub(crate) fn boxed_stroke(edge: &Option<BorderStroke>) -> Option<BridgeBorderStroke> {
    let shadow = edge.as_ref().filter(|s| !s.frame).map(|s| s.shadow);
    painted_stroke(edge).map(|s| BridgeBorderStroke { shadow, ..s })
}

/// The lines a cell has, the two across it included.
pub(crate) fn cell_borders_to_bridge(b: &CellBorders) -> BridgeCellBorders {
    BridgeCellBorders {
        top: painted_stroke(&b.top),
        left: painted_stroke(&b.left),
        bottom: painted_stroke(&b.bottom),
        right: painted_stroke(&b.right),
        tl2br: painted_stroke(&b.tl2br),
        tr2bl: painted_stroke(&b.tr2bl),
        between: None,
    }
}

/// The edges of a paragraph that have a line, each with its distance from
/// the text as it is laid out and its shadow — but for the edges `apart`,
/// where the selected paragraphs have several.
pub(crate) fn paragraph_borders_to_bridge(
    b: &CellBorders,
    apart: BordersApart,
) -> BridgeCellBorders {
    let BordersApart {
        spaces, effects, ..
    } = apart;
    let edge = |e: &Option<BorderStroke>, spaces: bool, effects: bool| {
        let space = e.as_ref()?.space_pt.unwrap_or(0).min(MAX_BORDER_SPACE_PT);
        boxed_stroke(e).map(|s| BridgeBorderStroke {
            space_pt: (!spaces).then_some(space),
            shadow: s.shadow.filter(|_| !effects),
            ..s
        })
    };
    BridgeCellBorders {
        top: edge(&b.top, spaces.top, effects.top),
        left: edge(&b.left, spaces.left, effects.left),
        bottom: edge(&b.bottom, spaces.bottom, effects.bottom),
        right: edge(&b.right, spaces.right, effects.right),
        between: edge(&b.inside_h, spaces.between, effects.between),
        ..BridgeCellBorders::default()
    }
}

/// The edges whose line the selected paragraphs do not share, if there are
/// any.
pub(crate) fn lines_apart(apart: BordersApart) -> Option<bridge::BorderEdges> {
    let e = apart.lines;
    (e != BorderEdges::default()).then_some(bridge::BorderEdges {
        top: e.top,
        left: e.left,
        bottom: e.bottom,
        right: e.right,
        between: e.between,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every line style of the standard goes over the wire and comes back;
    /// a picture border is named as one.
    #[test]
    fn every_line_style_has_a_name_on_the_wire() {
        for token in BorderLine::tokens() {
            let style = BorderStyle::from_token(token);
            let wire = style_to_bridge(&style);
            assert_ne!(wire, BridgeBorderStyle::Art, "{token}");
            assert_eq!(style_to_engine(wire), style, "{token}");
        }
        for art in ["apples", "", "é", "thin thick"] {
            let wire = style_to_bridge(&BorderStyle::from_token(art));
            assert_eq!(wire, BridgeBorderStyle::Art, "{art}");
        }
    }
}
