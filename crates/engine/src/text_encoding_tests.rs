//! Issue #398 - text files in the encodings people have.

use crate::text_encoding::text_of_file;

/// `text` as a program without Unicode saved it. The upper half of the code
/// page is read back out of the reader, whose table the tests below pin.
fn written(text: &str, page: &str) -> Vec<u8> {
    let head = format!("<meta charset={page}>").into_bytes();
    let table: Vec<char> = (0x80..=0xFF_u8)
        .map(|b| {
            let bytes = [&head[..], &[b, b'x']].concat();
            let text = text_of_file(&bytes, true, |_, _| None);
            text.chars().nth(head.len()).expect("a character")
        })
        .collect();
    let byte = |c: char| match u8::try_from(c) {
        Ok(b) if b.is_ascii() => b,
        _ => {
            let at = table.iter().position(|t| *t == c);
            0x80 + at.unwrap_or_else(|| panic!("{c:?} is not in {page}")) as u8
        }
    };
    text.chars().map(byte).collect()
}

fn read(bytes: &[u8]) -> String {
    text_of_file(bytes, false, |_, _| None)
}

fn read_page(bytes: &[u8]) -> String {
    text_of_file(bytes, true, |_, _| None)
}

#[test]
fn an_arabic_windows_file_is_read_as_arabic() {
    for text in [
        "مرحبا بالعالم",
        "السلام عليكم ورحمة الله وبركاته،\r\nأما بعد؛ فهل وصلتكم الرسالة؟",
        "بِسْمِ اللَّهِ الرَّحْمَنِ الرَّحِيمِ",
        "يُرجى تحميل الـPDF من الموقع www.example.com قبل 24/12/2026",
        "The word مرحبا means hello.",
        "Le mot « مدرسة » veut dire école, déjà vu à l'été.",
        "قائمة:\r\n1- كتاب\r\n2- قلم",
        "أ\r\nب\r\nت\r\n",
        "این یک کتاب است و گل زرد",
    ] {
        /* The Persian yeh is no letter of the code page. */
        let text = text.replace('\u{6CC}', "\u{64A}");
        assert_eq!(read(&written(&text, "windows-1256")), text);
    }
}

#[test]
fn a_western_windows_file_is_read_as_western() {
    for text in [
        "Le cœur a ses raisons que la raison ne connaît point : à l'été, l'École fermée.",
        "ÉTÉ À LA PLAGE\r\nÇà et là, où l'on est, Noël…",
        "¿Qué tal, señor? ¡Año nuevo, España!",
        "Größe, Übung, Straße, Ärger, süß",
        "Não há ação sem coração: órgãos, 1º, 2ª, à noite",
        "Smörgåsbord på en ö i Åre",
        "Það er æð á því, og þú ert ó svo góður",
        "Þú fékkst '%s' í gegnum Bluetooth",
        "She said “it’s 5 € – no more”…",
        "caf\u{e9} au lait",
        "5 \u{c5}",
        "x \u{d6}",
    ] {
        assert_eq!(read(&written(text, "windows-1252")), text);
    }
}

#[test]
fn unicode_is_recognised_with_and_without_its_mark() {
    let text = "سلام، world\r\nEnd – 12";
    let units = |big: bool| -> Vec<u8> {
        let unit = |u: u16| {
            if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        };
        text.encode_utf16().flat_map(unit).collect()
    };
    for bytes in [
        text.as_bytes().to_vec(),
        [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        units(false),
        units(true),
        [&[0xFF, 0xFE][..], &units(false)].concat(),
        [&[0xFE, 0xFF][..], &units(true)].concat(),
    ] {
        assert_eq!(read(&bytes), text, "{:02X?}", &bytes[..6]);
        assert_eq!(read_page(&bytes), text);
    }
    /* A word alone: Arabic letters in UTF-16 are valid UTF-8 too. */
    assert_eq!(
        read(&[0x33, 0x06, 0x44, 0x06, 0x27, 0x06, 0x45, 0x06]),
        "سلام"
    );
    /* Zeros a crash left behind are not UTF-16. */
    let torn = [b"a log line\n".as_slice(), &[0; 64]].concat();
    assert!(read(&torn).starts_with("a log line\n"));
    assert_eq!(read(b""), "");
    assert_eq!(read(b"a"), "a");
}

#[test]
fn a_damaged_letter_does_not_turn_the_rest_into_signs() {
    let whole = "مرحبا بالعالم, déjà vu";
    let cut = &whole.as_bytes()[..whole.len() - "j\u{e0} vu".len() - 1];
    assert_eq!(read(cut), "مرحبا بالعالم, d\u{FFFD}");
    let mut hurt = whole.as_bytes().to_vec();
    hurt[1] = b' ';
    let read = read(&hurt);
    assert!(read.ends_with("رحبا بالعالم, déjà vu"), "{read}");
}

/// Every spelling of the same fact, and what a page says about itself wins
/// over a guess.
#[test]
fn a_page_says_how_it_is_written() {
    let one = written("ة é ", "windows-1256");
    for (head, letters) in [
        ("<meta charset=\"windows-1256\">", "ة é "),
        ("<META CHARSET=Windows-1256>", "ة é "),
        (
            "<html xmlns:o=\"x\"><head><meta http-equiv=Content-Type \
             content=\"text/html; charset=windows-1256\">",
            "ة é ",
        ),
        (
            "<!-- <meta charset=utf-8> --><script>'<meta charset=x>'</script>\
             <meta name=charset content='charset=x'><meta content='text/html;charset=cp1256' \
             http-equiv='content-type'>",
            "ة é ",
        ),
        (
            "<?xml version=\"1.0\" encoding='windows-1256'?><html>",
            "ة é ",
        ),
        ("<meta charset=iso-8859-1>", "É é "),
        /* What it says is not so, or nobody knows it: the words decide. */
        ("<meta charset=utf-8>", "É é "),
        ("<meta charset=utf-16>", "É é "),
        ("<meta charset=\"\">", "É é "),
        ("<meta charset=x-nobody>", "É é "),
        ("<p>x<body><meta charset=windows-1256>", "É é "),
    ] {
        let bytes = [head.as_bytes(), &one].concat();
        let read = read_page(&bytes);
        assert_eq!(read.strip_prefix(head), Some(letters), "{head}");
    }
    /* A text file about pages is no page. */
    let bytes = [b"<meta charset=windows-1256>x", &one[..]].concat();
    assert!(read(&bytes).ends_with("xÉ é "));
}

#[test]
fn another_encoding_is_read_by_whoever_knows_it() {
    let bytes = b"<meta charset=KOI8-R>\xF0\xD2\xC9";
    let named = |label: &str, bytes: &[u8]| {
        assert_eq!(bytes.last(), Some(&0xC9));
        (label == "KOI8-R").then(|| "При".to_owned())
    };
    assert_eq!(text_of_file(bytes, true, named), "При");
}
