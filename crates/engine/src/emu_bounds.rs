//! Issue #459 - the 22-inch bound on drawing extents and offsets.
//!
//! Word never lays out a shape larger than 22 in (20 116 800 EMU - DrawingML's
//! `ST_LineWidth` maximum), and since issue #407 the `.docx` reader clamps
//! every extent / offset it reads to that bound. This module is the model's
//! side of the same rule, shared by the reader (`format_docx::schema::
//! measure::MAX_EMU`), the command path (`Command::ResizeImage` /
//! `MoveImage`, `InsertImage`, `InsertTextBox` - engine-wasm) and the HTML
//! paste door, so one number decides what "too large" means.
//!
//! [`first_image_beyond_bound`] is the executable form of the rule for the
//! `rpc_command` fuzz target: no picture the document holds - body, table
//! cell, text box story at any depth - may carry an extent or a fixed
//! offset past the bound.

use crate::{
    Block, DocumentTree, FloatAnchor, FloatOffset, InlineKind, Paragraph, for_each_paragraph_nested,
};

/// Word's largest shape extent / offset: 22 in = 22 x 914 400 EMU
/// (20 116 800).
pub const MAX_DRAWING_EMU: i64 = 22 * 914_400;

/// A picture extent: at least 1 EMU (a zero-sized box has no handles and no
/// pixels), at most [`MAX_DRAWING_EMU`].
pub fn clamp_extent_emu(emu: i64) -> i64 {
    emu.clamp(1, MAX_DRAWING_EMU)
}

/// A fixed picture offset: within +-[`MAX_DRAWING_EMU`].
pub fn clamp_offset_emu(emu: i64) -> i64 {
    emu.clamp(-MAX_DRAWING_EMU, MAX_DRAWING_EMU)
}

/// Scale a natural `width x height` (EMU) down, keeping its aspect ratio,
/// until neither side passes [`MAX_DRAWING_EMU`]; a size already inside the
/// bound comes back unchanged. Each side stays at least 1 EMU when it was
/// positive.
pub fn fit_extent_within_bound(width: i64, height: i64) -> (i64, i64) {
    let longest = width.max(height);
    if longest <= MAX_DRAWING_EMU {
        return (width, height);
    }
    let scale = |side: i64| {
        if side <= 0 {
            side
        } else {
            ((i128::from(side) * i128::from(MAX_DRAWING_EMU)) / i128::from(longest)).max(1) as i64
        }
    };
    (scale(width), scale(height))
}

/// Text boxes nest at most this deep before the layout flattens them; the
/// scan below stops at the same kind of cap rather than trusting the tree.
const MAX_SCAN_DEPTH: u32 = 32;

/// The first picture in `doc` whose extent leaves `0..=`[`MAX_DRAWING_EMU`]
/// or whose fixed (`FloatOffset::Emu`) offset leaves +-the bound, described
/// for a failure message; `None` when every picture is inside it. Walks the
/// body, table cells at every depth and text-box stories.
///
/// Issue #679 — every drawing measure of every object, not only a
/// picture's: a text box's extent (`0..=`bound), insets (+-bound — a VML
/// `inset` may be negative) and outline width (`0..=`bound), and on any
/// floating object its fixed offsets, `simplePos` and wrap-polygon
/// vertices (+-bound) and its wrap distances (`0..=`bound) — the
/// `.docx` reader's `EMU_EXTENT` / `EMU_COORD` bounds, which
/// `DocumentTree::repair_bounds` also restores. Header, footer and note
/// stories are walked too. Issue #191 — and every picture's crop edges and
/// rotation ([`crate::ImageFraming::beyond_bound`]).
pub fn first_image_beyond_bound(doc: &DocumentTree) -> Option<String> {
    if let Some(why) = scan_blocks(doc.blocks.iter(), 0) {
        return Some(why);
    }
    let mut stories: Vec<(&String, &Vec<Block>)> =
        doc.headers.iter().chain(doc.footers.iter()).collect();
    crate::sort::by(&mut stories, |a, b| a.0.cmp(b.0));
    for (id, blocks) in stories {
        if let Some(why) = scan_blocks(blocks.iter(), 0) {
            return Some(format!("story {id}: {why}"));
        }
    }
    let mut notes: Vec<_> = doc
        .footnote_stories
        .iter()
        .chain(doc.endnote_stories.iter())
        .collect();
    crate::sort::by_key(&mut notes, |(id, _)| **id);
    for (id, note) in notes {
        if let Some(why) = scan_blocks(note.body.iter(), 0) {
            return Some(format!("note {id}: {why}"));
        }
    }
    None
}

fn scan_blocks<'a>(blocks: impl IntoIterator<Item = &'a Block>, depth: u32) -> Option<String> {
    let mut found = None;
    for_each_paragraph_nested(blocks, &mut |path, para| {
        if found.is_none() {
            found = scan_paragraph(para, depth).map(|why| format!("{path:?}: {why}"));
        }
    });
    found
}

/// `v` within `lo..=hi`, else a message naming `what`.
fn emu_in(what: &str, v: i64, lo: i64, hi: i64) -> Option<String> {
    (!(lo..=hi).contains(&v)).then(|| format!("{what} {v} is outside {lo}..={hi}"))
}

/// Issue #679 — a floating object's placement measures.
fn scan_anchor(kind: &str, a: &FloatAnchor) -> Option<String> {
    let m = MAX_DRAWING_EMU;
    for (name, offset) in [
        ("position_h", a.position_h.offset),
        ("position_v", a.position_v.offset),
    ] {
        if let FloatOffset::Emu(v) = offset
            && v.unsigned_abs() > m as u64
        {
            return Some(format!("{kind} {name} offset {v} is outside +-{m}"));
        }
    }
    [
        ("simple_pos_x_emu", a.simple_pos_x_emu, -m),
        ("simple_pos_y_emu", a.simple_pos_y_emu, -m),
        ("dist_top_emu", a.dist_top_emu, 0),
        ("dist_bottom_emu", a.dist_bottom_emu, 0),
        ("dist_left_emu", a.dist_left_emu, 0),
        ("dist_right_emu", a.dist_right_emu, 0),
    ]
    .into_iter()
    .chain(
        a.wrap_polygon
            .iter()
            .flatten()
            .flat_map(|&(x, y)| [("wrap polygon x", x, -m), ("wrap polygon y", y, -m)]),
    )
    .find_map(|(name, v, lo)| emu_in(&format!("{kind} {name}"), v, lo, m))
}

fn scan_paragraph(para: &Paragraph, depth: u32) -> Option<String> {
    let m = MAX_DRAWING_EMU;
    for io in &para.inline_objects {
        let kind = match &io.kind {
            InlineKind::Image { .. } => "image",
            InlineKind::TextBox { .. } => "text box",
            _ => "object",
        };
        if let Some(why) = io.anchor.as_deref().and_then(|a| scan_anchor(kind, a)) {
            return Some(why);
        }
        /* Issue #1338 — the border of a picture. */
        if let Some(look) = &io.look
            && crate::drawing::Shape::clone(look).repair_bounds() > 0
        {
            return Some("the look of a picture is outside the bound".to_string());
        }
        /* Issue #856 — the shapes the object is drawn from. */
        if let Some(d) = &io.drawing {
            if let Some(why) = d.first_beyond_bound() {
                return Some(why);
            }
            for story in d.stories() {
                if depth < MAX_SCAN_DEPTH
                    && let Some(why) = scan_blocks(story.body.iter(), depth + 1)
                {
                    return Some(why);
                }
            }
        }
        match &io.kind {
            InlineKind::Image {
                width_emu,
                height_emu,
                framing,
                ..
            } => {
                for (name, v) in [("width_emu", *width_emu), ("height_emu", *height_emu)] {
                    if !(0..=m).contains(&v) {
                        return Some(format!("image {name} {v} is outside 0..={m}"));
                    }
                }
                /* Issue #191 — crop edges and rotation. */
                if let Some(why) = framing.beyond_bound() {
                    return Some(format!("image {why}"));
                }
            }
            InlineKind::TextBox {
                width_emu,
                height_emu,
                story,
            } => {
                let found = [
                    ("width_emu", *width_emu, 0),
                    ("height_emu", *height_emu, 0),
                    ("inset_left_emu", story.inset_left_emu, -m),
                    ("inset_top_emu", story.inset_top_emu, -m),
                    ("inset_right_emu", story.inset_right_emu, -m),
                    ("inset_bottom_emu", story.inset_bottom_emu, -m),
                ]
                .into_iter()
                .chain(
                    story
                        .outline
                        .iter()
                        .map(|o| ("outline width_emu", o.width_emu, 0)),
                )
                .find_map(|(name, v, lo)| emu_in(&format!("text box {name}"), v, lo, m));
                if found.is_some() {
                    return found;
                }
                if depth < MAX_SCAN_DEPTH
                    && let Some(why) = scan_blocks(story.body.iter(), depth + 1)
                {
                    return Some(why);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_is_22_inches() {
        assert_eq!(MAX_DRAWING_EMU, 20_116_800);
    }

    #[test]
    fn clamps_hold_at_the_edges() {
        assert_eq!(clamp_extent_emu(i64::MIN), 1);
        assert_eq!(clamp_extent_emu(0), 1);
        assert_eq!(clamp_extent_emu(MAX_DRAWING_EMU), MAX_DRAWING_EMU);
        assert_eq!(clamp_extent_emu(MAX_DRAWING_EMU + 1), MAX_DRAWING_EMU);
        assert_eq!(clamp_extent_emu(i64::MAX), MAX_DRAWING_EMU);
        assert_eq!(clamp_offset_emu(i64::MIN), -MAX_DRAWING_EMU);
        assert_eq!(clamp_offset_emu(-MAX_DRAWING_EMU - 1), -MAX_DRAWING_EMU);
        assert_eq!(clamp_offset_emu(-MAX_DRAWING_EMU), -MAX_DRAWING_EMU);
        assert_eq!(clamp_offset_emu(0), 0);
        assert_eq!(clamp_offset_emu(i64::MAX), MAX_DRAWING_EMU);
    }

    /// Issue #191 - a crop edge or a rotation outside its range is reported
    /// wherever the picture stands; the edges of the ranges are inside.
    #[test]
    fn a_picture_framing_outside_its_range_is_reported() {
        use crate::{ImageCrop, ImageFraming, InlineObject, MAX_CROP, MIN_CROP};
        let doc = |framing: ImageFraming| {
            let mut p = Paragraph {
                text: "\u{FFFC}".into(),
                ..Default::default()
            };
            p.inline_objects.push(InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "r".into(),
                    width_emu: 914_400,
                    height_emu: 914_400,
                    media_key: None,
                    framing,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            });
            let mut doc = DocumentTree::from_blocks([Block::Paragraph(Paragraph::default())]);
            doc.headers.insert("rId7".into(), vec![Block::Paragraph(p)]);
            doc
        };
        let crop = |top: i32| ImageFraming {
            crop: ImageCrop {
                top,
                ..Default::default()
            },
            ..Default::default()
        };
        let turned = |rotation: i32| ImageFraming {
            rotation,
            ..Default::default()
        };
        let one_turn = 360 * 60_000;
        for held in [
            crop(MIN_CROP),
            crop(MAX_CROP),
            turned(0),
            turned(one_turn - 1),
        ] {
            assert_eq!(first_image_beyond_bound(&doc(held)), None, "{held:?}");
        }
        for (outside, what) in [
            (crop(MIN_CROP - 1), "crop top"),
            (crop(MAX_CROP + 1), "crop top"),
            (turned(-1), "rotation"),
            (turned(one_turn), "rotation"),
        ] {
            let why = first_image_beyond_bound(&doc(outside)).expect("reported");
            assert!(
                why.starts_with("story rId7") && why.contains(what),
                "{outside:?}: {why}"
            );
        }
    }

    #[test]
    fn fitting_keeps_the_aspect_ratio_and_leaves_small_sizes_alone() {
        assert_eq!(
            fit_extent_within_bound(914_400, 457_200),
            (914_400, 457_200)
        );
        assert_eq!(
            fit_extent_within_bound(MAX_DRAWING_EMU, 1),
            (MAX_DRAWING_EMU, 1)
        );
        /* 2x the bound wide, 1x tall: both halve. */
        let (w, h) = fit_extent_within_bound(2 * MAX_DRAWING_EMU, MAX_DRAWING_EMU);
        assert_eq!((w, h), (MAX_DRAWING_EMU, MAX_DRAWING_EMU / 2));
        /* Extreme aspect: the short side stays a visible 1 EMU, never 0. */
        let (w, h) = fit_extent_within_bound(i64::MAX, 3);
        assert_eq!((w, h), (MAX_DRAWING_EMU, 1));
        let (w, h) = fit_extent_within_bound(0, 0);
        assert_eq!((w, h), (0, 0));
    }
}
