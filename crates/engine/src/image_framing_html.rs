//! Issue #191 - a cropped, turned or mirrored picture as HTML.
//!
//! The picture's bytes travel whole (another application may want the
//! part that is cut away), so the frame is drawn AROUND the `<img>`: an
//! `inline-block` the size of the frame that clips it, with the whole picture
//! placed inside so that only the crop window shows; a turned frame sits in
//! an outer box the size of its bounding box - what the text flows around.
//!
//! The `<img>` itself always carries the WHOLE picture's proportions
//! (`width` / `height` and the inline style): a reader that drops the
//! wrappers or their CSS shows an uncropped, upright picture - never a
//! distorted one.
//!
//! [`FramedImg::data_attrs`] / [`framing_from_attrs`] are the lossless pair of our
//! own clipboard: a paste restores the exact model values.

use crate::image_framing::{ImageCrop, ImageFraming};

/// EMU per CSS pixel (96 dpi).
const EMU_PER_CSS_PX: f64 = 9_525.0;

/// The markup around one framed picture's `<img>` ([`FramedImg::new`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FramedImg {
    /// The wrapper start tags, before the `<img>`.
    pub open: String,
    /// The `<img>`'s `width` / `height` attributes: the whole picture's size
    /// in CSS px, held to Word's 22 in.
    pub width_px: i64,
    pub height_px: i64,
    /// The `<img>`'s inline style.
    pub style: String,
    /// The wrapper end tags.
    pub close: &'static str,
}

/// A CSS px length with at most two decimals and no trailing zeros.
fn px(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}px", if s == "-0" { "0" } else { s })
}

/// Word's washout ([`crate::washed_out`]) as a CSS filter: over the inverted
/// picture, so that what its second step cuts off is white.
const WASHOUT_STYLE: &str = ";filter:invert(1) brightness(.24838) contrast(1.20784) invert(1)";

impl FramedImg {
    /// The markup of a picture `width_emu x height_emu` framed by `framing`,
    /// whose frame has these `corners` (`border-radius`, issue #869); `None` for
    /// an upright, whole picture (a plain `<img>`).
    pub fn new(
        framing: &ImageFraming,
        width_emu: i64,
        height_emu: i64,
        corners: Option<&str>,
    ) -> Option<Self> {
        if framing.is_identity() {
            return None;
        }
        let (w, h) = (
            width_emu.max(1) as f64 / EMU_PER_CSS_PX,
            height_emu.max(1) as f64 / EMU_PER_CSS_PX,
        );
        /* A crop that leaves nothing keeps its (empty) frame: the picture
        rides along hidden. */
        let shown = framing.crop.picture_rect();
        let [x, y, pw, ph] = shown.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let (pw, ph) = (pw * w, ph * h);
        let mut style = format!(
            "position:absolute;left:{};top:{};width:{};height:{};max-width:none",
            px(x * w),
            px(y * h),
            px(pw),
            px(ph)
        );
        if shown.is_none() {
            style.push_str(";visibility:hidden");
        }
        if framing.washout {
            style.push_str(WASHOUT_STYLE);
        }
        let (width_px, height_px) = crate::fit_extent_within_bound(
            (pw * EMU_PER_CSS_PX).round() as i64,
            (ph * EMU_PER_CSS_PX).round() as i64,
        );
        let whole_px = |emu: i64| ((emu as f64 / EMU_PER_CSS_PX).round() as i64).max(1);
        let mut frame = format!("width:{};height:{};overflow:hidden", px(w), px(h));
        if let Some(corners) = corners {
            frame.push_str(";border-radius:");
            frame.push_str(corners);
        }
        let (open, close) = if framing.is_upright() {
            (
                format!("<span style=\"display:inline-block;position:relative;{frame}\">"),
                "</span>",
            )
        } else {
            let (bw, bh) = framing.bounds(w, h);
            /* CSS applies the rightmost function first: mirror, then turn. */
            let mut transform = String::new();
            if framing.rotation != 0 {
                transform.push_str(&format!("rotate({}deg)", framing.degrees()));
            }
            if framing.flip_h || framing.flip_v {
                if !transform.is_empty() {
                    transform.push(' ');
                }
                let sign = |flip: bool| if flip { "-1" } else { "1" };
                transform.push_str(&format!(
                    "scale({},{})",
                    sign(framing.flip_h),
                    sign(framing.flip_v)
                ));
            }
            (
                format!(
                    "<span style=\"display:inline-block;position:relative;width:{};height:{}\">\
                     <span style=\"position:absolute;left:{};top:{};{frame};transform:{transform}\">",
                    px(bw),
                    px(bh),
                    px((bw - w) / 2.0),
                    px((bh - h) / 2.0),
                ),
                "</span></span>",
            )
        };
        Some(Self {
            open,
            width_px: whole_px(width_px),
            height_px: whole_px(height_px),
            style,
            close,
        })
    }

    /// ` data-nge-crop="l t r b" data-nge-rotation="N" data-nge-flip="h v"` -
    /// each only when set, in the model's own units.
    pub fn data_attrs(framing: &ImageFraming) -> String {
        let mut out = String::new();
        let c = &framing.crop;
        if !c.is_none() {
            out.push_str(&format!(
                " data-nge-crop=\"{} {} {} {}\"",
                c.left, c.top, c.right, c.bottom
            ));
        }
        if framing.rotation != 0 {
            out.push_str(&format!(" data-nge-rotation=\"{}\"", framing.rotation));
        }
        if framing.washout {
            out.push_str(" data-nge-washout=\"1\"");
        }
        let flip = match (framing.flip_h, framing.flip_v) {
            (true, true) => "h v",
            (true, false) => "h",
            (false, true) => "v",
            (false, false) => return out,
        };
        out.push_str(&format!(" data-nge-flip=\"{flip}\""));
        out
    }
}

/// The framing [`FramedImg::data_attrs`] wrote, read through `attr` (an
/// attribute lookup on the `<img>`). Pasted markup is untrusted: a crop that
/// is not four whole numbers is no crop, an angle that is no whole number no
/// rotation, and every value is held to its bound.
pub(crate) fn framing_from_attrs(attr: impl Fn(&str) -> Option<String>) -> ImageFraming {
    let crop = attr("data-nge-crop")
        .and_then(|v| {
            let mut edges = v
                .split_ascii_whitespace()
                .map(|e| e.parse::<i64>().ok().map(ImageCrop::clamp_edge));
            let mut next = || edges.next().flatten();
            let crop = ImageCrop {
                left: next()?,
                top: next()?,
                right: next()?,
                bottom: next()?,
            };
            edges.next().is_none().then_some(crop)
        })
        .unwrap_or_default();
    let rotation = attr("data-nge-rotation")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map_or(0, ImageFraming::normalize_rotation);
    let flip = attr("data-nge-flip").unwrap_or_default();
    let flips = |axis: &str| flip.split_ascii_whitespace().any(|f| f == axis);
    ImageFraming {
        crop,
        rotation,
        flip_h: flips("h"),
        flip_v: flips("v"),
        washout: attr("data-nge-washout").as_deref() == Some("1"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PX: i64 = 9_525;

    fn framing(crop: [i32; 4], degrees: i32, flip_h: bool) -> ImageFraming {
        ImageFraming {
            crop: ImageCrop {
                left: crop[0],
                top: crop[1],
                right: crop[2],
                bottom: crop[3],
            },
            rotation: degrees * 60_000,
            flip_h,
            flip_v: false,
            washout: false,
        }
    }

    /// Issue #1033 — a browser shows the colours of Word: what the steps of the
    /// filter do to a channel (Filter Effects, 5: each one cut to 0..1).
    #[test]
    fn the_filter_of_a_washed_out_picture_is_the_washout() {
        let step = |name: &str| -> f32 {
            let from = WASHOUT_STYLE.find(name).expect("the step") + name.len() + 1;
            let number = WASHOUT_STYLE[from..].split(')').next();
            number.and_then(|n| n.parse().ok()).expect("a number")
        };
        let (darker, contrast) = (step("brightness"), step("contrast"));
        for v in 0..=255u8 {
            let ink = (1.0 - f32::from(v) / 255.0) * darker;
            let ink = (ink * contrast + 0.5 - 0.5 * contrast).clamp(0.0, 1.0);
            let shown = (1.0 - ink) * 255.0;
            let want = f32::from(crate::washed_out(v));
            assert!((shown - want).abs() < 1.05, "{v}: {shown} for {want}");
        }
    }

    #[test]
    fn an_upright_whole_picture_needs_no_wrapper() {
        assert_eq!(FramedImg::new(&ImageFraming::default(), PX, PX, None), None);
        assert_eq!(FramedImg::data_attrs(&ImageFraming::default()), "");
    }

    /// 25 % off each side of a 200 x 100 px frame: the whole picture is 400 px
    /// wide, moved 100 px to the left, and the `<img>` keeps ITS proportions.
    #[test]
    fn a_crop_clips_the_whole_picture_placed_in_its_frame() {
        let f = framing([25_000, 0, 25_000, 0], 0, false);
        let m = FramedImg::new(&f, 200 * PX, 100 * PX, None).expect("framed");
        assert_eq!(
            m.open,
            "<span style=\"display:inline-block;position:relative;width:200px;height:100px;\
             overflow:hidden\">"
        );
        assert_eq!((m.width_px, m.height_px), (400, 100));
        assert_eq!(
            m.style,
            "position:absolute;left:-100px;top:0px;width:400px;height:100px;max-width:none"
        );
        assert_eq!(m.close, "</span>");
        assert_eq!(
            FramedImg::data_attrs(&f),
            " data-nge-crop=\"25000 0 25000 0\""
        );
    }

    /// A turned picture sits in a box the size of its bounding box; the
    /// mirror comes after the turn in CSS order (applied before it).
    #[test]
    fn a_turned_picture_sits_in_its_bounding_box() {
        let f = framing([0; 4], 90, true);
        let m = FramedImg::new(&f, 200 * PX, 100 * PX, None).expect("framed");
        assert_eq!(
            m.open,
            "<span style=\"display:inline-block;position:relative;width:100px;height:200px\">\
             <span style=\"position:absolute;left:-50px;top:50px;width:200px;height:100px;\
             overflow:hidden;transform:rotate(90deg) scale(-1,1)\">"
        );
        assert_eq!((m.width_px, m.height_px), (200, 100));
        assert_eq!(m.close, "</span></span>");
        assert_eq!(
            FramedImg::data_attrs(&f),
            " data-nge-rotation=\"5400000\" data-nge-flip=\"h\""
        );
    }

    #[test]
    fn a_crop_that_leaves_nothing_hides_the_picture_and_keeps_its_frame() {
        let f = framing([60_000, 0, 60_000, 0], 0, false);
        let m = FramedImg::new(&f, 200 * PX, 100 * PX, None).expect("framed");
        assert!(m.style.ends_with(";visibility:hidden"), "{}", m.style);
        assert_eq!((m.width_px, m.height_px), (200, 100));
        /* A sliver's whole picture is huge: the attributes stay at 22 in
        with its proportions (400 000 : 100), at least 1 px. */
        let f = framing([99_950, 0, 0, 0], 0, false);
        let m = FramedImg::new(&f, 200 * PX, 100 * PX, None).expect("framed");
        assert_eq!((m.width_px, m.height_px), (2_112, 1));
    }

    #[test]
    fn the_data_attributes_round_trip_and_hostile_ones_are_held() {
        for f in [
            framing([25_000, -10_000, 0, 5], 0, false),
            framing([0; 4], 33, true),
            ImageFraming {
                rotation: 1,
                flip_h: true,
                flip_v: true,
                ..Default::default()
            },
        ] {
            let attrs = FramedImg::data_attrs(&f);
            let read = framing_from_attrs(|name| {
                let at = attrs.find(&format!(" {name}=\""))? + name.len() + 3;
                attrs[at..].split('"').next().map(str::to_string)
            });
            assert_eq!(read, f, "{attrs}");
        }
        let hostile = |crop: &'static str, rot: &'static str| {
            framing_from_attrs(move |name| match name {
                "data-nge-crop" => Some(crop.to_string()),
                "data-nge-rotation" => Some(rot.to_string()),
                _ => None,
            })
        };
        assert!(hostile("1 2 3", "NaN").is_identity());
        assert!(hostile("1 2 3 4 5", "1e9").is_identity());
        let f = hostile("9223372036854775807 0 -9223372036854775808 0", "-60000");
        assert_eq!(f.beyond_bound(), None);
        assert_eq!(f.rotation, 359 * 60_000);
    }
}
