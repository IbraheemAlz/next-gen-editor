//! Issue #1097 - which way up a photo is.
//!
//! A phone stores a photo the way its sensor lies and writes into the file how
//! it was held: the tag "Orientation" (0x0112) of the EXIF data (CIPA DC-008,
//! 4.6.4). A browser turns the picture by itself; Word and a PDF show the
//! pixels as they are stored. One rule for every part of the editor:
//!
//! - **The stored pixels are what a picture is.** A picture whose file has the
//!   mark and whose drawing has no turn is shown as stored, on the page as in
//!   the PDF. Whoever hands the file to a browser gives it a copy without the
//!   mark ([`stored_pixels`]) or tells it to leave the mark alone
//!   ([`browser_style`]).
//! - **A photo that is PUT IN gets the turn and the mirror its mark asks for as
//!   its framing** ([`upright_framing`]), so it stands upright everywhere and
//!   the file says it in `<a:xfrm rot>`.
//!
//! JPEG only: that is what cameras write. The scan reads headers, by their
//! declared lengths, and is bounded ([`MAX_SEGMENTS`], [`MAX_TAGS`]).

use crate::image_framing::{FULL_TURN, ImageFraming};
use std::borrow::Cow;

/// Segments of a JPEG looked at for the EXIF data. It stands first or second;
/// a colour profile in front of it can take up to 255.
const MAX_SEGMENTS: usize = 256;
/// Entries of the EXIF data's first directory looked at for the tag (real
/// files have a dozen or two, in ascending order).
const MAX_TAGS: usize = 512;

const TAG_ORIENTATION: u16 = 0x0112;
const TYPE_SHORT: u16 = 3;

/// The mark of a photo.
struct Mark {
    /// Where the low byte of its value stands in the file.
    at: usize,
    /// 1 (as stored) to 8.
    value: u8,
}

/// The mark of the JPEG `bytes`, when it has a usable one.
fn mark(bytes: &[u8]) -> Option<Mark> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2usize;
    for _ in 0..MAX_SEGMENTS {
        let head = bytes.get(at..at.checked_add(4)?)?;
        if head[0] != 0xFF {
            return None;
        }
        match head[1] {
            /* A fill byte; the markers without a length. */
            0xFF => at += 1,
            0x01 | 0xD0..=0xD7 => at += 2,
            /* The headers are over. */
            0xD9 | 0xDA => return None,
            marker => {
                let end = at
                    .checked_add(2)?
                    .checked_add(usize::from(u16::from_be_bytes([head[2], head[3]])))?;
                let exif = at + 4 + 6;
                if marker == 0xE1 && bytes.get(at + 4..exif) == Some(b"Exif\0\0") {
                    let (offset, value) = tag_in_tiff(bytes.get(exif..end)?)?;
                    return Some(Mark {
                        at: exif + offset,
                        value,
                    });
                }
                at = end.max(at + 4);
            }
        }
    }
    None
}

/// The tag in EXIF data, which is a TIFF file of its own: the offset of its
/// value's low byte and the value.
fn tag_in_tiff(tiff: &[u8]) -> Option<(usize, u8)> {
    let little = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let long = |at: usize| {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let directory = usize::try_from(long(4)?).ok()?;
    let entries = usize::from(short(directory)?).min(MAX_TAGS);
    for i in 0..entries {
        let entry = directory.checked_add(2 + i * 12)?;
        if short(entry)? != TAG_ORIENTATION {
            continue;
        }
        if short(entry + 2)? != TYPE_SHORT || long(entry + 4)? != 1 {
            return None;
        }
        let value = u8::try_from(short(entry + 8)?).ok()?;
        let low = entry + 8 + usize::from(!little);
        return (1..=8).contains(&value).then_some((low, value));
    }
    None
}

/// The framing that shows the picture `bytes` the right way up: a photo's
/// mark as a turn and a mirror (first the mirror, then the turn, clockwise),
/// nothing for every other picture.
pub fn upright_framing(bytes: &[u8]) -> ImageFraming {
    const QUARTER: i32 = FULL_TURN / 4;
    let (quarters, flip_h, flip_v) = match mark(bytes).map_or(1, |m| m.value) {
        2 => (0, true, false),
        3 => (2, false, false),
        4 => (0, false, true),
        5 => (3, true, false),
        6 => (1, false, false),
        7 => (1, true, false),
        8 => (3, false, false),
        _ => (0, false, false),
    };
    ImageFraming {
        rotation: quarters * QUARTER,
        flip_h,
        flip_v,
        ..ImageFraming::default()
    }
}

/// `true` when a browser would turn or mirror the picture `bytes` by itself.
fn turned_by_browsers(bytes: &[u8]) -> bool {
    mark(bytes).is_some_and(|m| m.value != 1)
}

/// The picture `bytes` for a browser, whose decoder then gives the pixels as
/// they are stored: a copy in which the mark says so, where a photo has another.
pub fn stored_pixels(bytes: &[u8]) -> Cow<'_, [u8]> {
    let Some(at) = mark(bytes).filter(|m| m.value != 1).map(|m| m.at) else {
        return Cow::Borrowed(bytes);
    };
    let mut copy = bytes.to_vec();
    if let Some(low) = copy.get_mut(at) {
        *low = 1;
    }
    Cow::Owned(copy)
}

/// What the style of an `<img>` with the picture `bytes` has to say, so that a
/// browser shows the stored pixels.
pub fn browser_style(bytes: &[u8]) -> Option<&'static str> {
    turned_by_browsers(bytes).then_some("image-orientation:none")
}

impl ImageFraming {
    /// `true` when the frame lies on its side: a quarter turn either way. What
    /// is seen is then as wide as the frame is high.
    pub fn on_its_side(&self) -> bool {
        self.rotation.rem_euclid(FULL_TURN / 2) == FULL_TURN / 4
    }

    /// The width and height of a frame as they are seen, or of what is seen as
    /// the frame has them: the two change places when it lies on its side.
    pub fn seen_sides<T>(&self, (width, height): (T, T)) -> (T, T) {
        if self.on_its_side() {
            (height, width)
        } else {
            (width, height)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::{HtmlTarget, from_html_blocks_into};
    use crate::{Block, DocumentTree, ImageBlob, InlineKind};

    /// The head of a photo of 400 x 300 stored pixels: a JPEG with EXIF data
    /// that says `value`.
    fn photo(value: u16, little: bool) -> Vec<u8> {
        let short = |v: u16| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let long = |v: u32| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let mut tiff = if little { *b"II*\0" } else { *b"MM\0*" }.to_vec();
        tiff.extend(long(8));
        tiff.extend(short(2));
        /* The camera's maker (ASCII) in front of it. */
        tiff.extend(short(0x010F));
        tiff.extend(short(2));
        tiff.extend(long(4));
        tiff.extend(*b"Cam\0");
        tiff.extend(short(TAG_ORIENTATION));
        tiff.extend(short(TYPE_SHORT));
        tiff.extend(long(1));
        tiff.extend(short(value));
        tiff.extend(short(0));
        tiff.extend(long(0));
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 16];
        b.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        b.extend_from_slice(&[0xFF, 0xE1]);
        b.extend_from_slice(&(2 + 6 + tiff.len() as u16).to_be_bytes());
        b.extend_from_slice(b"Exif\0\0");
        b.extend(tiff);
        b.extend_from_slice(&[
            0xFF, 0xC0, 0x00, 11, 8, 0x01, 0x2C, 0x01, 0x90, 1, 1, 0x11, 0,
        ]);
        b.extend_from_slice(&[0xFF, 0xDA, 0x00, 2]);
        b
    }

    /// CIPA DC-008, 4.6.4 "Orientation": where the stored picture's first row
    /// and first column are when the photo is upright.
    #[test]
    fn every_way_to_hold_a_camera_becomes_its_turn_and_mirror() {
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Side {
            Top,
            Bottom,
            Left,
            Right,
        }
        use Side::*;
        let side = |v: (f64, f64)| match (v.0.round() as i32, v.1.round() as i32) {
            (0, -1) => Top,
            (0, 1) => Bottom,
            (-1, 0) => Left,
            (1, 0) => Right,
            other => panic!("no side: {other:?}"),
        };
        for (value, row, column) in [
            (1, Top, Left),
            (2, Top, Right),
            (3, Bottom, Right),
            (4, Bottom, Left),
            (5, Left, Top),
            (6, Right, Top),
            (7, Right, Bottom),
            (8, Left, Bottom),
        ] {
            for little in [true, false] {
                let framing = upright_framing(&photo(value, little));
                let [a, b, c, d] = framing.matrix_y_down();
                let seen = |x: f64, y: f64| side((a * x + c * y, b * x + d * y));
                assert_eq!((seen(0.0, -1.0), seen(-1.0, 0.0)), (row, column), "{value}");
                assert_eq!(framing.on_its_side(), value >= 5, "{value}");
                assert!(framing.crop.is_none() && !framing.washout);
            }
            /* The three a camera writes, as the file will say them. */
            let turn = upright_framing(&photo(value, true)).rotation;
            match value {
                3 => assert_eq!(turn, 10_800_000),
                6 => assert_eq!(turn, 5_400_000),
                8 => assert_eq!(turn, 16_200_000),
                _ => {}
            }
        }
    }

    #[test]
    fn a_browser_gets_the_photo_without_its_mark() {
        for little in [true, false] {
            let bytes = photo(6, little);
            let copy = stored_pixels(&bytes);
            assert_eq!(copy, photo(1, little), "only the mark differs");
            assert_eq!(browser_style(&bytes), Some("image-orientation:none"));
            assert_eq!(browser_style(&copy), None);
        }
        let plain = photo(1, true);
        assert_eq!(stored_pixels(&plain), plain);
    }

    #[test]
    fn what_is_no_mark_turns_nothing() {
        let mut png = vec![0x89, b'P', b'N', b'G'];
        png.extend(photo(6, true));
        let mut long_type = photo(6, true);
        let at = mark(&long_type).unwrap().at;
        long_type[at - 6] = 4;
        for bytes in [
            Vec::new(),
            png,
            photo(0, true),
            photo(9, false),
            photo(0x0106, true),
            long_type,
        ] {
            assert!(upright_framing(&bytes).is_identity(), "{bytes:?}");
            assert_eq!(stored_pixels(&bytes), bytes);
            assert_eq!(browser_style(&bytes), None);
        }
    }

    #[test]
    fn a_hostile_head_ends_the_scan() {
        /* Every prefix, and every single byte replaced. */
        for little in [true, false] {
            let bytes = photo(6, little);
            for end in 0..bytes.len() {
                let _ = upright_framing(&bytes[..end]);
            }
            for i in 0..bytes.len() {
                for with in [0x00, 0x01, 0x7F, 0xFF] {
                    let mut b = bytes.clone();
                    b[i] = with;
                    let framing = upright_framing(&b);
                    assert_eq!(framing.beyond_bound(), None);
                    assert_eq!(stored_pixels(&b).len(), b.len());
                }
            }
        }
        /* A directory of 65 535 entries, segments of no length, fill bytes. */
        let mut many = photo(6, true);
        let count = many.windows(2).position(|w| w == [2, 0]).unwrap();
        many[count..count + 2].copy_from_slice(&[0xFF, 0xFF]);
        let _ = upright_framing(&many);
        let mut empty = vec![0xFF, 0xD8];
        empty.extend([0xFF, 0xE1, 0, 0].repeat(5_000));
        assert!(upright_framing(&empty).is_identity());
        assert!(upright_framing(&[&[0xFF, 0xD8][..], &[0xFF; 5_000][..]].concat()).is_identity());
    }

    #[test]
    fn sides_change_places_on_a_quarter_turn_only() {
        let at = |degrees: i32| ImageFraming {
            rotation: degrees * 60_000,
            ..Default::default()
        };
        assert_eq!(at(0).seen_sides((4, 3)), (4, 3));
        assert_eq!(at(90).seen_sides((4, 3)), (3, 4));
        assert_eq!(at(180).seen_sides((4, 3)), (4, 3));
        assert_eq!(at(270).seen_sides((4, 3)), (3, 4));
        assert_eq!(at(45).seen_sides((4, 3)), (4, 3));
    }

    /// What an `<img>` with the photo becomes: its frame in CSS px and its
    /// framing. `css` and `attrs` are what the page says about it.
    fn pasted(value: u16, attrs: &str) -> ((i64, i64), ImageFraming) {
        let mut src = String::new();
        crate::base64::encode_into(&photo(value, true), &mut src);
        let html = format!("<p>a<img src=\"data:image/jpeg;base64,{src}\" {attrs}></p>");
        let doc = DocumentTree::from_text("x");
        let mut target = HtmlTarget::new(&doc);
        let blocks = from_html_blocks_into(&html, &mut target);
        let Some(Block::Paragraph(p)) = blocks.first() else {
            panic!("no paragraph: {blocks:?}");
        };
        match &p.inline_objects[0].kind {
            InlineKind::Image {
                width_emu,
                height_emu,
                framing,
                ..
            } => ((width_emu / 9_525, height_emu / 9_525), *framing),
            other => panic!("no picture: {other:?}"),
        }
    }

    /// A photo of a web page: the browser showed it upright and gave its sizes
    /// as it was seen; the frame is the stored picture's.
    #[test]
    fn a_pasted_photo_stands_as_the_page_showed_it() {
        let held = upright_framing(&photo(6, true));
        assert_eq!(pasted(6, ""), ((400, 300), held));
        assert_eq!(pasted(6, "width=\"150\""), ((200, 150), held));
        assert_eq!(
            pasted(6, "style=\"width:150px;height:200px\""),
            ((200, 150), held)
        );
        /* 180 degrees and a mirror: the sides stay. */
        let upside_down = upright_framing(&photo(3, true));
        assert_eq!(
            pasted(3, "width=\"200\" height=\"150\""),
            ((200, 150), upside_down)
        );
        /* A page that shows it as stored, and a picture without a mark. */
        let stored = "style=\"image-orientation: none; width: 200px\"";
        assert_eq!(pasted(6, stored), ((200, 150), ImageFraming::default()));
        assert_eq!(
            pasted(1, "width=\"200\""),
            ((200, 150), ImageFraming::default())
        );
    }

    /// Our own copy: the frame and the turn it has here, whatever the mark
    /// says, and markup no browser turns a second time.
    #[test]
    fn a_copied_photo_keeps_the_turn_it_has() {
        let blob = ImageBlob {
            content_type: "image/jpeg".into(),
            data: photo(6, true).into(),
        };
        let at = crate::LogicalPos::new(crate::BlockPath::top(0), 0);
        let doc =
            DocumentTree::from_text("x").insert_inline_image_at(at, blob, 400 * 9_525, 300 * 9_525);
        let html = |doc: &DocumentTree| {
            let blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
            crate::html::to_clipboard_html(&blocks, doc).html
        };
        let read = |html: &str| {
            let other = DocumentTree::from_text("y");
            let mut target = HtmlTarget::new(&other);
            let blocks = from_html_blocks_into(html, &mut target);
            let kind = blocks[0].as_paragraph().unwrap().inline_objects[0]
                .kind
                .clone();
            match kind {
                InlineKind::Image {
                    width_emu,
                    height_emu,
                    framing,
                    ..
                } => ((width_emu / 9_525, height_emu / 9_525), framing),
                other => panic!("no picture: {other:?}"),
            }
        };
        let copied = html(&doc);
        assert!(
            copied.contains("max-width:none;image-orientation:none"),
            "{copied}"
        );
        assert_eq!(
            read(&copied),
            ((400, 300), upright_framing(&photo(6, true)))
        );
        /* Turned back by the user: it stays as it is. */
        let mut turned = doc.clone();
        let mut p = turned.blocks[0].as_paragraph().unwrap().clone();
        if let InlineKind::Image { framing, .. } = &mut p.inline_objects[0].kind {
            *framing = ImageFraming::default();
        }
        turned.blocks.set(0, Block::Paragraph(p));
        let copied = html(&turned);
        assert!(
            copied.contains(" style=\"image-orientation:none\""),
            "{copied}"
        );
        assert_eq!(read(&copied), ((400, 300), ImageFraming::default()));
    }
}
