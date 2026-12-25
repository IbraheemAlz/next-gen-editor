//! Issues #631 / #632 / #1306 — fonts that go into a PDF whole, fonts that
//! cannot go at all, and what the file calls the user's own.

use super::cff_test_font::{cff_from_truetype, cid_keyed};
use super::test_support::{
    content_streams, embedded_font_names, extracted_text, text_blocks, to_unicode_cmaps,
};
use super::text_map_tests::{Para, export, page};
use super::*;
use std::sync::Arc;
use text_pipeline::test_fonts::patched;

const SANS: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
/// `fsType`: "No subsetting".
const WHOLE: [u8; 2] = 0x0100u16.to_be_bytes();

fn stack_of(id: &str, data: Vec<u8>) -> FontStack {
    let face = LoadedFont::parse(id.into(), data).expect("a font");
    FontStack::from_faces([(id.to_string(), Arc::new(face))].into(), id)
}

#[test]
fn the_codes_of_a_whole_font_are_what_a_reader_looks_up() {
    let named = cff_from_truetype(SANS, "NGE Synth Sans");
    for by_glyph in [SANS, &named] {
        assert!(matches!(GlyphCodes::whole(by_glyph), GlyphCodes::Identity));
    }
    let mut codes = GlyphCodes::whole(&cid_keyed(&named, 100));
    assert_eq!(codes.code_for_show(0), 0);
    assert_eq!(codes.code_for_show(1), 101);
    assert_eq!(codes.code_for_show(40), 140);
    assert_eq!(codes.code_for_show(u16::MAX), 0, "no such glyph");
    let map = BTreeMap::from([(0, vec!['?']), (1, vec!['a']), (40, vec!['b'])]);
    assert_eq!(
        codes.rekey_unicode(Some(&map)),
        Some(BTreeMap::from([(101, vec!['a']), (140, vec!['b'])]))
    );
}

/// Before, the codes were the glyph ids: a reader showed other letters.
#[test]
fn a_whole_cid_keyed_font_shows_its_own_letters_at_their_widths() {
    const TEXT: &str = "Hamburg wins";
    let otf = cid_keyed(&cff_from_truetype(SANS, "NGE Synth Sans"), 100);
    let stack = stack_of("synth", patched(&otf, b"OS/2", 8, &WHOLE));
    let face = stack.face("synth").expect("face");
    let para = Para {
        face: "synth",
        ..Para::ltr(TEXT)
    };
    let paras = [para];
    let page = page(&stack, &paras);
    for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::A2u] {
        let pdf = export(&page, &stack, &paras, profile);
        assert_eq!(embedded_font_names(&pdf), ["synth"], "whole: no subset tag");
        assert_eq!(extracted_text(&pdf).concat().trim(), TEXT, "{profile:?}");
        let gid = |c| face.glyph_id(c).expect("glyph");
        let cids: Vec<u16> = TEXT.chars().map(|c| gid(c) + 100).collect();
        let shown = content_streams(&pdf);
        let shown: Vec<u16> = shown
            .iter()
            .flat_map(|s| text_blocks(s))
            .flatten()
            .collect();
        assert_eq!(shown, cids, "{profile:?}");
        assert_eq!(to_unicode_cmaps(&pdf)[0].get(&cids[0]).unwrap(), "H");
        let body = String::from_utf8_lossy(&pdf);
        let widths = body
            .split("/W [0 [")
            .nth(1)
            .and_then(|w| w.split(']').next());
        let widths: Vec<f32> = widths
            .expect("/W")
            .split_whitespace()
            .map(|w| w.parse().expect("a width"))
            .collect();
        let want = face.widths_em1000()[usize::from(gid('H'))];
        assert!((widths[usize::from(cids[0])] - want).abs() < 0.1);
    }
}

#[test]
fn a_font_without_outlines_a_pdf_knows_is_known_beforehand() {
    let cff = cff_from_truetype(SANS, "NGE Synth Sans");
    let can = |data: &[u8]| {
        let face = LoadedFont::parse("f".into(), data.to_vec()).expect("a font");
        can_embed(&face)
    };
    assert!(can(SANS) && can(&cff));
    /* The table of a variable font with cubic outlines, which hold nothing a
    reader finds. */
    let at = cff.windows(4).position(|w| w == b"CFF ").expect("a record");
    let mut cff2 = cff;
    cff2[at + 3] = b'2';
    assert!(!can(&cff2));
}

/// A reader's list of the fonts in the file is what a print shop checks.
#[test]
fn the_users_own_font_stands_in_the_file_by_its_name() {
    let font = |id: &str, family: &str, bold, italic| {
        LoadedFont::parse(id.into(), SANS.to_vec())
            .expect("a font")
            .listed_as(vec![family.into()], bold, italic)
    };
    let name = |id: &str, face: &LoadedFont| listed_name(id, face);
    assert_eq!(name("house", &font("house", "House", true, false)), "house");
    let own = font("own:1", "House & Co", false, false);
    assert_eq!(name("own:1", &own), "House&Co");
    let own = font("doc:House", "House", true, true);
    assert_eq!(name("doc:House", &own), "House-BoldItalic");
    /* No name of a PDF/A file has more than 127 bytes. */
    let own = font("doc:x", &"خط".repeat(900), true, true);
    let long = name("doc:x", &own);
    assert!(long.len() + "ABCDEF+".len() <= 127, "{}", long.len());
}
