//! Issue #398 - which characters the bytes of a `.txt` or `.html` file are.
//!
//! A text file does not say how it was written. [`text_of_file`] asks, in this
//! order and stopping at the first answer:
//!
//! 1. the byte order mark (UTF-8, UTF-16);
//! 2. the pattern UTF-16 leaves without one: every second byte is small;
//! 3. whether the bytes are valid UTF-8, which text of an older encoding is
//!    only by accident;
//! 4. a web page itself: `<meta charset>`, `<meta http-equiv>`, `<?xml?>`;
//! 5. whether most of it is UTF-8 all the same: one damaged letter or a file
//!    cut in the middle of one does not turn the rest into signs;
//! 6. the words ([`reads_as_arabic`]): the Arabic code page of Windows (1256)
//!    or the western one (1252), in which programs without Unicode wrote.
//!
//! What a save writes is always UTF-8.

use crate::html_tags::{attr, next_tag};

/// How far into a page its own word about its letters is looked for. Browsers
/// read 1024 bytes; Word writes its style definitions close in front of it.
const HEAD: usize = 64 * 1024;

/// The upper half of Windows-1256, the code page of Arabic Windows. French
/// small letters with accents stand where Windows-1252 has them.
const WINDOWS_1256: [u16; 128] = [
    0x20AC, 0x067E, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, // 80
    0x02C6, 0x2030, 0x0679, 0x2039, 0x0152, 0x0686, 0x0698, 0x0688, // 88
    0x06AF, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, // 90
    0x06A9, 0x2122, 0x0691, 0x203A, 0x0153, 0x200C, 0x200D, 0x06BA, // 98
    0x00A0, 0x060C, 0x00A2, 0x00A3, 0x00A4, 0x00A5, 0x00A6, 0x00A7, // A0
    0x00A8, 0x00A9, 0x06BE, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF, // A8
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, // B0
    0x00B8, 0x00B9, 0x061B, 0x00BB, 0x00BC, 0x00BD, 0x00BE, 0x061F, // B8
    0x06C1, 0x0621, 0x0622, 0x0623, 0x0624, 0x0625, 0x0626, 0x0627, // C0
    0x0628, 0x0629, 0x062A, 0x062B, 0x062C, 0x062D, 0x062E, 0x062F, // C8
    0x0630, 0x0631, 0x0632, 0x0633, 0x0634, 0x0635, 0x0636, 0x00D7, // D0
    0x0637, 0x0638, 0x0639, 0x063A, 0x0640, 0x0641, 0x0642, 0x0643, // D8
    0x00E0, 0x0644, 0x00E2, 0x0645, 0x0646, 0x0647, 0x0648, 0x00E7, // E0
    0x00E8, 0x00E9, 0x00EA, 0x00EB, 0x0649, 0x064A, 0x00EE, 0x00EF, // E8
    0x064B, 0x064C, 0x064D, 0x064E, 0x00F4, 0x064F, 0x0650, 0x00F7, // F0
    0x0651, 0x00F9, 0x0652, 0x00FB, 0x00FC, 0x200E, 0x200F, 0x06D2, // F8
];

/// 0x80 to 0x9F of Windows-1252; the rest of it is Unicode's. `\0`: none.
const WINDOWS_1252: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘',
    '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// The character of byte `b` in Windows-1252; `None`: it has none.
pub(crate) fn windows_1252(b: u8) -> Option<char> {
    match b {
        0x80..=0x9F => Some(WINDOWS_1252[usize::from(b - 0x80)]).filter(|c| *c != '\0'),
        _ => Some(char::from(b)),
    }
}

fn windows_1256(b: u8) -> char {
    match b.checked_sub(0x80) {
        Some(high) => char::from_u32(WINDOWS_1256[usize::from(high)].into()).unwrap_or('\u{FFFD}'),
        None => char::from(b),
    }
}

/// How a file is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Utf16 { big_endian: bool },
    Windows1252,
    Windows1256,
}

impl Encoding {
    /// The encoding a page calls `label`, as browsers read it
    /// (<https://encoding.spec.whatwg.org/>): the ones known here. A page
    /// that could be read so far is not in UTF-16, whatever it says.
    fn called(label: &str) -> Option<Self> {
        let label = label.trim().to_ascii_lowercase();
        Some(match label.as_str() {
            "windows-1256" | "cp1256" | "x-cp1256" => Encoding::Windows1256,
            "windows-1252" | "cp1252" | "x-cp1252" | "iso-8859-1" | "iso8859-1" | "iso_8859-1"
            | "latin1" | "us-ascii" | "ascii" => Encoding::Windows1252,
            l if l.starts_with("utf") || l.starts_with("unicode") => Encoding::Utf8,
            _ => return None,
        })
    }

    /// The text of `bytes`; what is no character becomes U+FFFD.
    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Encoding::Utf16 { big_endian } => {
                let unit = |c: &[u8]| {
                    let c = [c[0], c[1]];
                    if big_endian {
                        u16::from_be_bytes(c)
                    } else {
                        u16::from_le_bytes(c)
                    }
                };
                char::decode_utf16(bytes.chunks_exact(2).map(unit))
                    .map(|c| c.unwrap_or('\u{FFFD}'))
                    .collect()
            }
            Encoding::Windows1252 => bytes
                .iter()
                .map(|&b| windows_1252(b).unwrap_or('\u{FFFD}'))
                .collect(),
            Encoding::Windows1256 => bytes.iter().map(|&b| windows_1256(b)).collect(),
        }
    }
}

/// The text of a `.txt` file, or of a `.html` one (`page`). `named` reads an
/// encoding a page names and this module has no table for; `None`: nor does
/// it.
pub fn text_of_file(
    bytes: &[u8],
    page: bool,
    named: impl Fn(&str, &[u8]) -> Option<String>,
) -> String {
    let big_endian = |big_endian| Encoding::Utf16 { big_endian };
    for (mark, encoding) in [
        (&[0xEF, 0xBB, 0xBF][..], Encoding::Utf8),
        (&[0xFF, 0xFE], big_endian(false)),
        (&[0xFE, 0xFF], big_endian(true)),
    ] {
        if let Some(rest) = bytes.strip_prefix(mark) {
            return encoding.decode(rest);
        }
    }
    if let Some(encoding) = unmarked_utf16(bytes) {
        return encoding.decode(bytes);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    if let Some(label) = page.then(|| declared_charset(bytes)).flatten() {
        match Encoding::called(&label) {
            /* It is not, or the bytes would be valid. */
            Some(Encoding::Utf8) => {}
            Some(encoding) => return encoding.decode(bytes),
            None => {
                if let Some(text) = named(&label, bytes) {
                    return text;
                }
            }
        }
    }
    let encoding = if mostly_utf8(bytes) {
        Encoding::Utf8
    } else if reads_as_arabic(bytes) {
        Encoding::Windows1256
    } else {
        Encoding::Windows1252
    };
    encoding.decode(bytes)
}

/// UTF-16 without its mark. The letters of the scripts up to Arabic (U+07FF)
/// have a high byte below 8, and so has every space and line end of the
/// others; in an 8-bit text no byte is that small. A run of zeros (a file a
/// crash left behind) says nothing.
fn unmarked_utf16(bytes: &[u8]) -> Option<Encoding> {
    let (mut units, mut little, mut big) = (0usize, 0usize, 0usize);
    for pair in bytes.chunks_exact(2).filter(|p| *p != [0, 0]) {
        units += 1;
        little += usize::from(pair[1] < 8);
        big += usize::from(pair[0] < 8);
    }
    (little.max(big) * 2 > units).then_some(Encoding::Utf16 {
        big_endian: big > little,
    })
}

/// Whether more letters of `bytes` are whole in UTF-8 than broken.
fn mostly_utf8(bytes: &[u8]) -> bool {
    let (mut whole, mut broken) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        whole += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        broken += usize::from(!chunk.invalid().is_empty());
    }
    whole > broken
}

/// What a page says about its own encoding: `<meta charset>`, `<meta
/// http-equiv="Content-Type" content="…; charset=…">`, else the `encoding` of
/// an XML declaration.
fn declared_charset(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(HEAD)];
    /* Markup is ASCII; whatever the letters are, none of them becomes one. */
    let head: String = head.iter().copied().map(char::from).collect();
    let mut at = 0;
    while let Some(tag) = next_tag(&head, at) {
        at = tag.after;
        if tag.name == "body" {
            break;
        }
        if tag.name != "meta" {
            continue;
        }
        if let Some(charset) = attr(tag.body, "charset") {
            return Some(charset.into_owned());
        }
        let says_type = attr(tag.body, "http-equiv")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("content-type"));
        let charset = attr(tag.body, "content")
            .filter(|_| says_type)
            .and_then(|content| parameter(&content, "charset"));
        if charset.is_some() {
            return charset;
        }
    }
    let declaration = head.trim_start().strip_prefix("<?xml")?;
    parameter(&declaration[..declaration.find('>')?], "encoding")
}

/// The value behind `name=` in `text`, quoted or not.
fn parameter(text: &str, name: &str) -> Option<String> {
    let at = text.to_ascii_lowercase().find(name)? + name.len();
    let value = text[at..].trim_start().strip_prefix('=')?.trim_start();
    let end = |c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'' | ';' | '?');
    let value = value.trim_start_matches(['"', '\'']).split(end).next()?;
    (!value.is_empty()).then(|| value.to_owned())
}

/// What a byte is to the word it stands in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// A letter in both code pages: ASCII, and the French small letters.
    Latin,
    /// A letter of Arabic script in 1256, something else in 1252.
    Arabic,
    /// A mark of the direction or of joining in 1256, `ý`, `þ`, `ž` in 1252.
    Mark,
    /// Between two words.
    Gap,
}

fn sign(b: u8) -> Sign {
    let c = windows_1256(b);
    match c {
        '\u{0621}'..='\u{0652}' | '\u{0679}'..='\u{06D2}' => Sign::Arabic,
        '\u{200C}'..='\u{200F}' => Sign::Mark,
        _ if c.is_alphabetic() => Sign::Latin,
        _ => Sign::Gap,
    }
}

/// Whether the words of `bytes` are Arabic ones in Windows-1256 rather than
/// western ones in Windows-1252.
///
/// The two have the same bytes, so only the words tell: an Arabic one holds
/// nothing but Arabic letters, a western one has its few accents among plain
/// letters. `España` is a letter of one script inside a word of the other and
/// speaks for 1252; `ãÑÍÈÇ` is nobody's western word and speaks for 1256.
/// Letters that are the same in both (`déjà`) say nothing, nor does one that
/// stands alone (`à`, `ó`, `å`) unless the text has no western letter at all.
fn reads_as_arabic(bytes: &[u8]) -> bool {
    let (mut arabic, mut western) = (0usize, 0usize);
    /* Single Arabic letters, which of them, and whether a plain one is there. */
    let (mut alone, mut latin) = ([false; 256], false);
    for word in bytes.split(|&b| sign(b) == Sign::Gap) {
        let has = |s: Sign| word.iter().any(|&b| sign(b) == s);
        latin |= has(Sign::Latin);
        if has(Sign::Latin) {
            western += usize::from(has(Sign::Arabic) || has(Sign::Mark));
        } else if let [letter] = word {
            alone[usize::from(*letter)] |= has(Sign::Arabic);
        } else {
            arabic += usize::from(is_arabic_word(word));
        }
    }
    if arabic == 0 && western == 0 {
        return !latin && alone.iter().filter(|a| **a).count() > 1;
    }
    arabic > western
}

/// Whether `word`, Arabic letters in Windows-1256, can be a word: two letters
/// at least, no vowel mark and none of `ة ؤ ى` in front, `ة` only at the end.
fn is_arabic_word(word: &[u8]) -> bool {
    const TEH_MARBUTA: char = '\u{0629}';
    let vowel = |c: char| ('\u{064B}'..='\u{0652}').contains(&c);
    let signs = word.iter().filter(|&&b| sign(b) == Sign::Arabic);
    let (mut letters, mut ended) = (0, false);
    for c in signs.map(|&b| windows_1256(b)) {
        if vowel(c) && letters > 0 {
            continue;
        }
        let begins = !vowel(c) && !matches!(c, TEH_MARBUTA | '\u{0624}' | '\u{0649}');
        if ended || (letters == 0 && !begins) {
            return false;
        }
        letters += 1;
        ended = c == TEH_MARBUTA;
    }
    letters > 1
}
