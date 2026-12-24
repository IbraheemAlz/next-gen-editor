//! Issue #1394 — the pictures of a colour face, unpacked within bounds.

use super::*;
use crate::FontError;
use crate::test_fonts::{emoji_faces, with_table};
use swash::FontRef;
use swash::scale::{ScaleContext, StrikeWith};

fn picture(width: u32, height: u32, color: png::ColorType) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(color);
    let samples = vec![0x40; (width * height) as usize * color.samples()];
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&samples).expect("pixels");
    writer.finish().expect("end");
    file
}

#[test]
fn a_picture_is_unpacked_up_to_a_size() {
    let rgba = png::ColorType::Rgba;
    assert!(unpacked(&picture(MAX_PICTURE_PX, 2, rgba)).is_some());
    assert_eq!(unpacked(&picture(MAX_PICTURE_PX + 1, 2, rgba)), None);
    assert_eq!(unpacked(&picture(2, MAX_PICTURE_PX + 1, rgba)), None);
    assert_eq!(unpacked(b"no picture"), None);
}

#[test]
fn a_picture_without_colours_or_clear_parts_is_one_as_well() {
    for (color, pixel) in [
        (png::ColorType::Grayscale, [0x40, 0x40, 0x40, 0xff]),
        (png::ColorType::GrayscaleAlpha, [0x40; 4]),
        (png::ColorType::Rgb, [0x40, 0x40, 0x40, 0xff]),
        (png::ColorType::Rgba, [0x40; 4]),
    ] {
        let read = unpacked(&picture(3, 2, color)).expect("a picture");
        assert_eq!((read.width, read.height), (3, 2));
        assert_eq!(read.rgba, pixel.repeat(6), "{color:?}");
    }
}

/// Liberation Sans with one picture, for the glyph 5.
fn pictured(file: &[u8]) -> Vec<u8> {
    let sans = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let mut face = sans.to_vec();
    let mut records = (12..).step_by(16);
    let last = records.find(|&at| &face[at..at + 4] == b"prep");
    let last = last.expect("its last table");
    face[last..last + 4].copy_from_slice(b"sbix");
    let glyphs = Face::parse(sans, 0).expect("a font").number_of_glyphs();
    let glyphs = u32::from(glyphs);
    let first = 4 + 4 * (glyphs + 1);
    let end = first + 8 + file.len() as u32;
    /* Version and flags; one set of pictures, at 12, for 100 px to the em. */
    let mut values = vec![1 << 16 | 1, 1, 12, 100 << 16 | 72];
    values.extend((0..=glyphs).map(|gid| if gid <= 5 { first } else { end }));
    /* It stands at the pen. */
    values.push(0);
    let mut table: Vec<u8> = values.into_iter().flat_map(u32::to_be_bytes).collect();
    table.extend(b"png ");
    table.extend(file);
    with_table(&face, b"sbix", &table)
}

/// Whoever brings such a face along hears that it cannot be used.
#[test]
fn a_face_with_a_giant_picture_is_not_taken() {
    let face = |file: &[u8]| LoadedFont::parse("f".to_string(), pictured(file));
    let fits = picture(MAX_PICTURE_PX, 2, png::ColorType::Rgba);
    let read = face(&fits).expect("a font");
    assert!(read.is_color() && read.color_bitmap(5).is_some());
    assert_eq!(read.color_bitmap(6), None);
    /* What it says of itself counts, whatever lies behind. */
    for side in [16, 20] {
        let mut file = fits.clone();
        file[side..side + 4].copy_from_slice(&40_000u32.to_be_bytes());
        assert!(matches!(face(&file), Err(FontError::Parse)), "{side}");
    }
}

/// The pixels are those the reader before this one gave.
#[test]
fn an_emoji_looks_as_it_did() {
    let mut seen = 0;
    for (id, bytes) in emoji_faces() {
        let font = LoadedFont::parse(id, bytes).expect("a font");
        let face = FontRef::from_index(font.data(), 0).expect("a face");
        for gid in (0..u16::MAX)
            .filter(|gid| font.color_glyph(*gid).is_some())
            .step_by(97)
        {
            let mut context = ScaleContext::new();
            let mut scaler = context.builder(face).build();
            let before = scaler.scale_color_bitmap(gid, StrikeWith::LargestSize);
            let before = before.expect("a picture");
            let now = font.color_bitmap(gid).expect("a picture");
            let size = (before.placement.width, before.placement.height);
            assert_eq!((now.width, now.height), size);
            assert!(now.rgba == before.data, "glyph {gid}");
            seen += 1;
        }
    }
    assert!(seen > 10, "{seen}");
}
