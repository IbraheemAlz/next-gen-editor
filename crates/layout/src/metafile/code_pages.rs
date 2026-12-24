//! The bytes 0x80 to 0xFF of the Windows code pages a metafile writes its text
//! in: the ANSI records name a character set, not Unicode. Generated from the
//! Unicode Consortium's mappings (`cp125x` of Python's codecs); a byte without
//! a character is U+FFFD.

const CP1250: &str = "\
    €\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰Š‹ŚŤŽŹ\
    \u{fffd}‘’“”•–—\u{fffd}™š›śťžź\
    \u{a0}\u{2c7}\u{2d8}Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż\
    °±\u{2db}ł´µ¶·¸ąş»Ľ\u{2dd}ľż\
    ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎ\
    ĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢß\
    ŕáâăäĺćçčéęëěíîď\
    đńňóôőö÷řůúűüýţ\u{2d9}\
    ";
const CP1251: &str = "\
    ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏ\
    ђ‘’“”•–—\u{fffd}™љ›њќћџ\
    \u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї\
    °±Ііґµ¶·ё№є»јЅѕї\
    АБВГДЕЖЗИЙКЛМНОП\
    РСТУФХЦЧШЩЪЫЬЭЮЯ\
    абвгдежзийклмноп\
    рстуфхцчшщъыьэюя\
    ";
const CP1252: &str = "\
    €\u{fffd}‚ƒ„…†‡\u{2c6}‰Š‹Œ\u{fffd}Ž\u{fffd}\
    \u{fffd}‘’“”•–—\u{2dc}™š›œ\u{fffd}žŸ\
    \u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯\
    °±²³´µ¶·¸¹º»¼½¾¿\
    ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏ\
    ÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞß\
    àáâãäåæçèéêëìíîï\
    ðñòóôõö÷øùúûüýþÿ\
    ";
const CP1253: &str = "\
    €\u{fffd}‚ƒ„…†‡\u{fffd}‰\u{fffd}‹\u{fffd}\u{fffd}\u{fffd}\u{fffd}\
    \u{fffd}‘’“”•–—\u{fffd}™\u{fffd}›\u{fffd}\u{fffd}\u{fffd}\u{fffd}\
    \u{a0}΅Ά£¤¥¦§¨©\u{fffd}«¬\u{ad}®―\
    °±²³΄µ¶·ΈΉΊ»Ό½ΎΏ\
    ΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟ\
    ΠΡ\u{fffd}ΣΤΥΦΧΨΩΪΫάέήί\
    ΰαβγδεζηθικλμνξο\
    πρςστυφχψωϊϋόύώ\u{fffd}\
    ";
const CP1254: &str = "\
    €\u{fffd}‚ƒ„…†‡\u{2c6}‰Š‹Œ\u{fffd}\u{fffd}\u{fffd}\
    \u{fffd}‘’“”•–—\u{2dc}™š›œ\u{fffd}\u{fffd}Ÿ\
    \u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯\
    °±²³´µ¶·¸¹º»¼½¾¿\
    ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏ\
    ĞÑÒÓÔÕÖ×ØÙÚÛÜİŞß\
    àáâãäåæçèéêëìíîï\
    ğñòóôõö÷øùúûüışÿ\
    ";
const CP1255: &str = "\
    €\u{fffd}‚ƒ„…†‡\u{2c6}‰\u{fffd}‹\u{fffd}\u{fffd}\u{fffd}\u{fffd}\
    \u{fffd}‘’“”•–—\u{2dc}™\u{fffd}›\u{fffd}\u{fffd}\u{fffd}\u{fffd}\
    \u{a0}¡¢£\u{20aa}¥¦§¨©×«¬\u{ad}®¯\
    °±²³´µ¶·¸¹÷»¼½¾¿\
    \u{5b0}\u{5b1}\u{5b2}\u{5b3}\u{5b4}\u{5b5}\u{5b6}\u{5b7}\u{5b8}\u{5b9}\u{fffd}\u{5bb}\u{5bc}\u{5bd}\u{5be}\u{5bf}\
    \u{5c0}\u{5c1}\u{5c2}\u{5c3}\u{5f0}\u{5f1}\u{5f2}\u{5f3}\u{5f4}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\
    \u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4}\u{5d5}\u{5d6}\u{5d7}\u{5d8}\u{5d9}\u{5da}\u{5db}\u{5dc}\u{5dd}\u{5de}\u{5df}\
    \u{5e0}\u{5e1}\u{5e2}\u{5e3}\u{5e4}\u{5e5}\u{5e6}\u{5e7}\u{5e8}\u{5e9}\u{5ea}\u{fffd}\u{fffd}\u{200e}\u{200f}\u{fffd}\
    ";
const CP1256: &str = "\
    €\u{67e}‚ƒ„…†‡\u{2c6}‰\u{679}‹Œ\u{686}\u{698}\u{688}\
    \u{6af}‘’“”•–—\u{6a9}™\u{691}›œ\u{200c}\u{200d}\u{6ba}\
    \u{a0}\u{60c}¢£¤¥¦§¨©\u{6be}«¬\u{ad}®¯\
    °±²³´µ¶·¸¹\u{61b}»¼½¾\u{61f}\
    \u{6c1}\u{621}\u{622}\u{623}\u{624}\u{625}\u{626}\u{627}\u{628}\u{629}\u{62a}\u{62b}\u{62c}\u{62d}\u{62e}\u{62f}\
    \u{630}\u{631}\u{632}\u{633}\u{634}\u{635}\u{636}×\u{637}\u{638}\u{639}\u{63a}\u{640}\u{641}\u{642}\u{643}\
    à\u{644}â\u{645}\u{646}\u{647}\u{648}çèéêë\u{649}\u{64a}îï\
    \u{64b}\u{64c}\u{64d}\u{64e}ô\u{64f}\u{650}÷\u{651}ù\u{652}ûü\u{200e}\u{200f}\u{6d2}\
    ";
const CP1257: &str = "\
    €\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰\u{fffd}‹\u{fffd}¨\u{2c7}¸\
    \u{fffd}‘’“”•–—\u{fffd}™\u{fffd}›\u{fffd}¯\u{2db}\u{fffd}\
    \u{a0}\u{fffd}¢£¤\u{fffd}¦§Ø©Ŗ«¬\u{ad}®Æ\
    °±²³´µ¶·ø¹ŗ»¼½¾æ\
    ĄĮĀĆÄÅĘĒČÉŹĖĢĶĪĻ\
    ŠŃŅÓŌÕÖ×ŲŁŚŪÜŻŽß\
    ąįāćäåęēčéźėģķīļ\
    šńņóōõö÷ųłśūüżž\u{2d9}\
    ";

/// The code page of a character set (`lfCharSet`, [MS-WMF] 2.1.1.5); the
/// East Asian ones, which take two bytes for a character, are not read.
fn page(charset: u8) -> Option<&'static str> {
    Some(match charset {
        /* ANSI, the system's own, the drawing characters of old consoles. */
        0 | 1 | 77 | 255 => CP1252,
        161 => CP1253,
        162 => CP1254,
        163 => CP1252,
        177 => CP1255,
        178 => CP1256,
        186 => CP1257,
        204 => CP1251,
        238 => CP1250,
        _ => return None,
    })
}

/// The bytes of a symbol font: [`text_pipeline::symbol_fonts`] and every
/// symbol face address them as `U+F000 + byte`.
pub(super) const SYMBOL: u8 = 2;

/// The text `bytes` stand for in a font of `charset`.
pub(super) fn text(bytes: &[u8], charset: u8) -> String {
    let page = page(charset);
    bytes
        .iter()
        /* Strings are often stored with their closing zero. */
        .filter(|b| **b != 0)
        .map(|&b| match (charset, b) {
            (SYMBOL, 0x20..) => char::from_u32(0xF000 + u32::from(b)).unwrap_or('\u{fffd}'),
            (_, ..0x80) => char::from(b),
            _ => page
                .and_then(|p| p.chars().nth(usize::from(b) - 0x80))
                .unwrap_or('\u{fffd}'),
        })
        .collect()
}
